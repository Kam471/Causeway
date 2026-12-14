//! WDDM video-memory residency priorities (`ID3D12Device1::SetResidencyPriority`),
//! `LARP_RESIDENCY_PRIORITY`.
//!
//! Ported from `Androtim/MiniXS` 5cdc5e8 (`residency.rs`, GPL-3.0-or-later), which took it from
//! larpcity/larp PR 1450 and 7bf7cd8. Named `residprio` here: `residency` is the rig's async
//! resident paging.
//!
//! By default every heap and committed resource has WDDM's `NORMAL` priority, so under memory
//! pressure render targets and frame generation surfaces can be paged out as readily as cold
//! streamed textures. Four tiers inside D3D12's guaranteed range (`LOW` to `HIGH`; `MAXIMUM` is
//! avoided):
//! - `Critical` (`HIGH`): committed render targets and depth textures and their twins, the alias
//!   pool's heaps, frame generation and sharpening surfaces, card-local buffer heaps.
//! - `Elevated` (between `NORMAL` and `HIGH`): shader-writable committed textures and buffers,
//!   CPU-visible card memory.
//! - untouched `NORMAL`: read-only streamed textures, trimmed first.
//! - `Low`: system-memory upload, read-back and shared staging.
//!
//! `SetResidencyPriority` is only called on committed resources or on the owning heap, never on
//! placed resources. `LARP_RESIDENCY_PRIORITY=0` or `off` turns it all off;
//! `LARP_RESIDENCY_ALIAS_POOL=0` leaves the alias pool's heaps alone (needs the first on).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use windows::Win32::Foundation::{E_NOINTERFACE, E_NOTIMPL};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESIDENCY_PRIORITY, D3D12_RESIDENCY_PRIORITY_HIGH, D3D12_RESIDENCY_PRIORITY_LOW, ID3D12Device,
    ID3D12Device1, ID3D12Heap, ID3D12Pageable, ID3D12Resource,
};
use windows::core::Interface;

/// Midway between `NORMAL` (0x7800_0000) and `HIGH` (0xA001_0000).
const PRIORITY_ELEVATED: D3D12_RESIDENCY_PRIORITY = D3D12_RESIDENCY_PRIORITY(0x9000_0000_u32 as i32);

/// The tier of a committed resource or heap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Priority {
    Critical,
    Elevated,
    Low,
}

impl Priority {
    #[inline]
    pub(crate) const fn raw(self) -> D3D12_RESIDENCY_PRIORITY {
        match self {
            Self::Critical => D3D12_RESIDENCY_PRIORITY_HIGH,
            Self::Elevated => PRIORITY_ELEVATED,
            Self::Low => D3D12_RESIDENCY_PRIORITY_LOW,
        }
    }

    #[inline]
    const fn bucket(self) -> usize {
        match self {
            Self::Critical => 0,
            Self::Elevated => 1,
            Self::Low => 2,
        }
    }
}

/// Calls that took, by tier (`[Critical, Elevated, Low]`), and failures.
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Cleared once when the runtime has no `ID3D12Device1` or no `SetResidencyPriority`.
static SUPPORTED: AtomicBool = AtomicBool::new(true);

fn flag_on(value: Option<&std::ffi::OsStr>) -> bool {
    value.and_then(|v| v.to_str()).map(str::trim).is_none_or(|v| {
        v != "0" && !v.eq_ignore_ascii_case("off") && !v.eq_ignore_ascii_case("false") && !v.eq_ignore_ascii_case("no")
    })
}

/// Whether the tiers are applied (`LARP_RESIDENCY_PRIORITY`, default on).
#[inline]
pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = flag_on(std::env::var_os("LARP_RESIDENCY_PRIORITY").as_deref());
        tracing::info!(on, "residency: WDDM tiered residency priorities (LARP_RESIDENCY_PRIORITY)");
        on
    })
}

/// Whether the alias pool's heaps take [`Priority::Critical`] (`LARP_RESIDENCY_ALIAS_POOL`,
/// default on; needs [`enabled`]).
pub(crate) fn alias_pool() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = enabled() && flag_on(std::env::var_os("LARP_RESIDENCY_ALIAS_POOL").as_deref());
        tracing::info!(on, "residency: the alias pool's heaps at the render targets' priority (LARP_RESIDENCY_ALIAS_POOL)");
        on
    })
}

/// The tier for a committed texture's `D3D12_RESOURCE_FLAGS`, or `None` to leave a read-only
/// texture at `NORMAL`. Bits: 0x1 render target, 0x2 depth stencil, 0x4 unordered access.
#[inline]
pub(crate) const fn for_texture_flags(flags: u32) -> Option<Priority> {
    const ALLOW_RENDER_TARGET: u32 = 1;
    const ALLOW_DEPTH_STENCIL: u32 = 2;
    const ALLOW_UNORDERED_ACCESS: u32 = 4;
    if flags & (ALLOW_RENDER_TARGET | ALLOW_DEPTH_STENCIL) != 0 {
        Some(Priority::Critical)
    } else if flags & ALLOW_UNORDERED_ACCESS != 0 {
        Some(Priority::Elevated)
    } else {
        None
    }
}

/// Sets the priority of a **committed** resource (a placed one takes its heap's: [`set_heap`]).
pub(crate) fn set_resource(device: &ID3D12Device, resource: &ID3D12Resource, priority: Priority) {
    if !enabled() || !SUPPORTED.load(Ordering::Relaxed) {
        return;
    }
    if let Ok(pageable) = resource.cast::<ID3D12Pageable>() {
        set_pageable(device, &pageable, priority);
    }
}

/// Sets the priority of a heap (every resource placed in it).
pub(crate) fn set_heap(device: &ID3D12Device, heap: &ID3D12Heap, priority: Priority) {
    if !enabled() || !SUPPORTED.load(Ordering::Relaxed) {
        return;
    }
    if let Ok(pageable) = heap.cast::<ID3D12Pageable>() {
        set_pageable(device, &pageable, priority);
    }
}

fn set_pageable(device: &ID3D12Device, pageable: &ID3D12Pageable, priority: Priority) {
    let Ok(device1) = device.cast::<ID3D12Device1>() else {
        if SUPPORTED.swap(false, Ordering::Relaxed) {
            tracing::info!("residency: ID3D12Device1 unavailable; leaving default residency priorities");
        }
        return;
    };
    let objects = [Some(pageable.clone())];
    let priorities = [priority.raw()];
    // SAFETY: one live pageable and one priority, in arrays of one.
    let result = unsafe { device1.SetResidencyPriority(1, objects.as_ptr(), priorities.as_ptr()) };
    match result {
        Ok(()) => {
            COUNTS[priority.bucket()].fetch_add(1, Ordering::Relaxed);
        }
        Err(e) if e.code() == E_NOTIMPL || e.code() == E_NOINTERFACE => {
            if SUPPORTED.swap(false, Ordering::Relaxed) {
                tracing::info!(error = %e, "residency: SetResidencyPriority unsupported; leaving default priorities");
            }
        }
        Err(e) => {
            COUNTS[3].fetch_add(1, Ordering::Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                tracing::debug!(error = %e, ?priority, "residency: SetResidencyPriority failed (said once)");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESIDENCY_PRIORITY_MAXIMUM, D3D12_RESIDENCY_PRIORITY_MINIMUM, D3D12_RESIDENCY_PRIORITY_NORMAL,
    };

    use super::{COUNTS, Priority, flag_on, for_texture_flags};

    #[test]
    fn the_switch_is_on_unless_turned_off() {
        assert!(flag_on(None));
        for on in ["", "1", "on", "ON", "true", "Yes", " 1 "] {
            assert!(flag_on(Some(OsStr::new(on))), "{on:?}");
        }
        for off in ["0", "off", "OFF", "false", "no", " 0 ", "off\r\n"] {
            assert!(!flag_on(Some(OsStr::new(off))), "{off:?}");
        }
    }

    #[test]
    fn tiers_stay_inside_the_guaranteed_range() {
        let u = |p: windows::Win32::Graphics::Direct3D12::D3D12_RESIDENCY_PRIORITY| p.0 as u32;
        assert!(u(D3D12_RESIDENCY_PRIORITY_MINIMUM) < u(Priority::Low.raw()));
        assert!(u(Priority::Low.raw()) < u(D3D12_RESIDENCY_PRIORITY_NORMAL));
        assert!(u(D3D12_RESIDENCY_PRIORITY_NORMAL) < u(Priority::Elevated.raw()));
        assert!(u(Priority::Elevated.raw()) < u(Priority::Critical.raw()));
        assert!(u(Priority::Critical.raw()) < u(D3D12_RESIDENCY_PRIORITY_MAXIMUM));
        assert_eq!(COUNTS.len(), 4);
    }

    #[test]
    fn texture_flags_pick_the_tier() {
        assert_eq!(for_texture_flags(0), None);
        assert_eq!(for_texture_flags(0x8), None);
        assert_eq!(for_texture_flags(0x1), Some(Priority::Critical));
        assert_eq!(for_texture_flags(0x2 | 0x4), Some(Priority::Critical));
        assert_eq!(for_texture_flags(0x4), Some(Priority::Elevated));
    }
}
