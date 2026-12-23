//! The title's `Sleep`, passed to the host with the call's place in the
//! title noted for the frame's waits (`larp_gpu::framewaits`): its
//! polls sleep where its render thread ends a frame and where one of its
//! pools has run out, and only the place tells those apart.
//!
//! `LARP_CS_SPIN_FLOOR` opts into bounded probes before a low-spin title
//! critical section's normal blocking enter (Tequila v0.5.1; off by default).
#![allow(non_snake_case)]

use crate::{HleModule, hle_export, runtime};

/// `Sleep(ms)`: the return address is the place, and it is on the stack
/// only here, before any frame of ours.
#[unsafe(naked)]
extern "system" fn Sleep(_ms: u32) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym sleep_from)
}

/// `Sleep(ms)` called from `caller`.
extern "system" fn sleep_from(ms: u32, caller: usize) {
    // An offset past the image's end is a caller above the title, and
    // reads as one.
    let place = runtime::main_image().and_then(|base| caller.checked_sub(base)).unwrap_or(0);
    // SAFETY: plain wait.
    larp_gpu::framewaits::title_sleep(place, ms, || unsafe { windows_sys::Win32::System::Threading::Sleep(ms) });
}

// Optional spin before a title critical section's normal blocking enter
// (Tequila v0.5.1, LARP_CS_SPIN_FLOOR; opt-in, off by default). The process
// keeps the title's requested initialization count and flags. The override
// is applied only after HostPolicy permits the import, so a denied DLL stays
// denied and the import keeps host provenance.
pub mod spin_floor {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
    use windows_sys::Win32::System::Threading::{
        CRITICAL_SECTION, EnterCriticalSection, GetCurrentProcess, GetProcessAffinityMask,
        TryEnterCriticalSection,
    };

    // The eight busy SysDependency workers, title-main, and one render or
    // housekeeping thread. Reserve eight recorders during overlap.
    const UPDATE_RESERVE: u32 = 10;
    const MAX_FLOOR: u32 = 16_384;
    static FLOOR: AtomicU32 = AtomicU32::new(0);
    static AVAILABLE: AtomicU32 = AtomicU32::new(0);
    const RECORDERS: u32 = 8;

    fn has_headroom(logical: u32) -> bool {
        logical > UPDATE_RESERVE.saturating_add(RECORDERS)
    }

    pub(super) fn configure() {
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(configure_once);
    }

    fn configure_once() {
        let Some(raw) = std::env::var_os("LARP_CS_SPIN_FLOOR") else {
            return;
        };
        let Some(floor) = raw
            .to_str()
            .and_then(|value| value.trim().parse::<u32>().ok())
            .filter(|&value| value <= MAX_FLOOR)
        else {
            tracing::warn!(
                value = %raw.to_string_lossy(),
                "LARP_CS_SPIN_FLOOR requires an integer from 0 through {MAX_FLOOR}"
            );
            return;
        };
        if floor == 0 {
            return;
        }
        let (mut mask, mut system) = (0, 0);
        // SAFETY: both outputs are writable masks for this process.
        if unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut mask, &mut system) } == 0 {
            return;
        }
        let logical = mask
            .count_ones()
            .min(crate::modules::placement::effective_title_threads() as u32);
        if !has_headroom(logical) {
            tracing::info!(
                logical_processors = logical,
                "title critical-section spin floor inactive: not enough logical processors beyond update + recorder reserve"
            );
            return;
        }
        AVAILABLE.store(logical, Relaxed);
        let floor = larp_gpu::cpus::pause_calibrated_spins(floor);
        FLOOR.store(floor, Relaxed);
        tracing::info!(
            floor,
            logical_processors = logical,
            "title critical-section spin floor configured"
        );
    }

    fn allowed(
        floor: u32,
        original: u32,
        available: u32,
        recorders: u32,
        render_active: bool,
    ) -> u32 {
        if original <= 1
            && available > UPDATE_RESERVE.saturating_add(if render_active { recorders } else { 0 })
        {
            floor
        } else {
            0
        }
    }

    /// Extra probes for a guest lock with an original spin setting of zero or one.
    fn budget(original: u32) -> u32 {
        let floor = FLOOR.load(Relaxed);
        if floor == 0 || original > 1 {
            return 0;
        }
        // Causeway has no run-phase detour: reserve all eight recorders.
        allowed(floor, original, AVAILABLE.load(Relaxed), RECORDERS, true)
    }

    /// Apply only after HostPolicy permits the underlying import, preserving
    /// host provenance.
    pub fn enter_override(dll: &str, symbol: &larp_pe::ImportSymbol) -> Option<usize> {
        if FLOOR.load(Relaxed) == 0 {
            return None;
        }
        let larp_pe::ImportSymbol::Name { name, .. } = symbol else {
            return None;
        };
        if name != "EnterCriticalSection" {
            return None;
        }
        let dll = dll.to_ascii_lowercase();
        (matches!(dll.as_str(), "kernel32.dll" | "kernelbase.dll")
            || dll.starts_with("api-ms-win-core-synch-"))
        .then_some(enter as *const () as usize)
    }

    unsafe extern "system" fn enter(lock: *mut CRITICAL_SECTION) {
        // Windows publishes SpinCount in the CRITICAL_SECTION layout. Only use
        // raw zero and one, leaving platform-specific flags and dynamic counts
        // to Windows. TryEnterCriticalSection preserves recursive acquisition.
        // SAFETY: the caller passes an initialized, naturally aligned critical section.
        let original = unsafe {
            std::sync::atomic::AtomicUsize::from_ptr(&raw mut (*lock).SpinCount).load(Relaxed)
        };
        let probes = budget(u32::try_from(original).unwrap_or(u32::MAX));
        if probes != 0 {
            let last_error = unsafe { GetLastError() };
            // One initial try catches uncontended and recursive entry. Only
            // poll the Windows owner field after contention, leaving the owner
            // free to write its cache line and release the section.
            let owner =
                unsafe { std::sync::atomic::AtomicPtr::from_ptr(&raw mut (*lock).OwningThread) };
            if unsafe { TryEnterCriticalSection(lock) } != 0 {
                unsafe { SetLastError(last_error) };
                return;
            }
            for _ in 0..probes {
                if owner.load(Relaxed).is_null() && unsafe { TryEnterCriticalSection(lock) } != 0 {
                    unsafe { SetLastError(last_error) };
                    return;
                }
                std::hint::spin_loop();
            }
            unsafe { SetLastError(last_error) };
        }
        unsafe { EnterCriticalSection(lock) };
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn enter_override_respects_host_policy_and_guest_recursion() {
            configure();
            use crate::{HleResolver, HostPolicy, ImportResolver, Provenance, Resolution};
            use larp_pe::ImportSymbol;
            use windows_sys::Win32::System::Threading::{
                DeleteCriticalSection, InitializeCriticalSectionAndSpinCount, LeaveCriticalSection,
            };

            let symbol = ImportSymbol::Name {
                hint: 0,
                name: "EnterCriticalSection".into(),
            };
            let denied = HleResolver::new(HostPolicy::none());
            assert!(matches!(
                denied.resolve("kernel32.dll", &symbol),
                Resolution::Missing
            ));
            let resolver = HleResolver::default();
            let Resolution::Found {
                address,
                provenance: Provenance::Host,
            } = resolver.resolve("KERNEL32.DLL", &symbol)
            else {
                panic!("missing host critical section");
            };
            let enabled = FLOOR.load(Relaxed) != 0;
            let replacement = enter_override("KERNEL32.DLL", &symbol);
            assert_eq!(replacement.is_some(), enabled);
            assert_eq!(
                replacement.unwrap_or(address) == enter as *const () as usize,
                enabled
            );
            assert_eq!(
                enter_override("api-ms-win-core-synch-l1-2-0.dll", &symbol).is_some(),
                enabled
            );
            assert!(enter_override("other.dll", &symbol).is_none());
            assert!(enter_override("kernelbase.dll", &ImportSymbol::Ordinal(1)).is_none());

            // SAFETY: this thread initializes, recursively enters and balances
            // both acquisitions before destroying its private critical section.
            unsafe {
                let mut lock = CRITICAL_SECTION::default();
                assert_ne!(InitializeCriticalSectionAndSpinCount(&raw mut lock, 0), 0);
                let original = lock.SpinCount;
                enter(&raw mut lock);
                enter(&raw mut lock);
                assert_eq!(lock.RecursionCount, 2);
                assert_eq!(lock.SpinCount, original);
                LeaveCriticalSection(&raw mut lock);
                LeaveCriticalSection(&raw mut lock);
                DeleteCriticalSection(&raw mut lock);
            }
        }

        #[test]
        fn floor_respects_guest_setting_and_recorder_headroom() {
            assert_eq!(allowed(1500, 0, 16, 8, false), 1500);
            assert_eq!(allowed(1500, 1, 16, 5, true), 1500);
            assert_eq!(allowed(1500, 0, 16, 6, true), 0);
            assert_eq!(allowed(1500, 0, 10, 1, false), 0);
            assert_eq!(allowed(1500, 2, 24, 8, false), 0);
            assert_eq!(allowed(0, 0, 16, 1, true), 0);
            assert!(!has_headroom(18));
            assert!(has_headroom(19));
        }
    }
}

pub(crate) fn module() -> HleModule {
    spin_floor::configure();
    HleModule {
        name: "waits",
        dlls: &["kernel32.dll", "kernelbase.dll", "api-ms-win-core-synch-*"],
        exports: vec![hle_export!(Sleep)],
    }
}
