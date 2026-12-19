//! Rust global allocator selector (`mimalloc` by default, or the OS heap with
//! `LARP_HEAP=system`).
//!
//! Profiling across recording/submit/DirectStorage workers showed ~14–15% of
//! CPU samples spent contending on Windows's process heap lock. `mimalloc`
//! gives every thread lock-free local free lists while keeping the title's own
//! Win32 `HeapAlloc` allocations completely untouched.

use std::alloc::{GlobalAlloc, Layout};
#[cfg(windows)]
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// Decided at the first allocation without allocating (reads `LARP_HEAP` into
/// a stack buffer) and never changes for the lifetime of the process.
#[cfg(windows)]
pub fn use_mimalloc() -> bool {
    static WHICH: AtomicU8 = AtomicU8::new(0);
    match WHICH.load(Relaxed) {
        1 => false,
        2 => true,
        _ => {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetEnvironmentVariableW(name: *const u16, buffer: *mut u16, size: u32) -> u32;
            }
            const NAME: [u16; 10] = {
                let text = b"LARP_HEAP\0";
                let mut wide = [0u16; 10];
                let mut i = 0;
                while i < text.len() {
                    wide[i] = text[i] as u16;
                    i += 1;
                }
                wide
            };
            let mut value = [0u16; 16];
            // SAFETY: NUL-terminated UTF-16 name and valid stack buffer.
            let n = unsafe { GetEnvironmentVariableW(NAME.as_ptr(), value.as_mut_ptr(), value.len() as u32) } as usize;
            let system = n == 6
                && value[..6]
                    .iter()
                    .zip(b"system")
                    .all(|(&w, &b)| w == u16::from(b) || w == u16::from(b.to_ascii_uppercase()));
            WHICH.store(if system { 1 } else { 2 }, Relaxed);
            !system
        }
    }
}

#[cfg(not(windows))]
pub fn use_mimalloc() -> bool {
    true
}

/// Allocator dispatching to `mimalloc::MiMalloc` or `std::alloc::System`.
pub struct LarpAlloc;

// SAFETY: Every call forwards unchanged to the single allocator selected once
// for the entire lifetime of the process by `use_mimalloc()`.
unsafe impl GlobalAlloc for LarpAlloc {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe {
            if use_mimalloc() {
                mimalloc::MiMalloc.alloc(layout)
            } else {
                std::alloc::System.alloc(layout)
            }
        }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe {
            if use_mimalloc() {
                mimalloc::MiMalloc.alloc_zeroed(layout)
            } else {
                std::alloc::System.alloc_zeroed(layout)
            }
        }
    }

    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe {
            if use_mimalloc() {
                mimalloc::MiMalloc.dealloc(ptr, layout);
            } else {
                std::alloc::System.dealloc(ptr, layout);
            }
        }
    }

    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        unsafe {
            if use_mimalloc() {
                mimalloc::MiMalloc.realloc(ptr, layout, new_size)
            } else {
                std::alloc::System.realloc(ptr, layout, new_size)
            }
        }
    }
}

/// Non-blocking return of retired/abandoned `mimalloc` segments back to OS
/// commit (`mi_collect(false)`). Safe to call periodically on a report thread.
pub fn collect() {
    if !use_mimalloc() {
        return;
    }
    unsafe extern "C" {
        fn mi_collect(force: bool);
    }
    // SAFETY: `mimalloc` links `libmimalloc-sys`; `mi_collect(false)` does not
    // take exclusive global locks.
    unsafe { mi_collect(false) };
}

/// `LARP_MIMALLOC_PURGE` (default `2000`; `0` or `off` leaves `mimalloc`'s own 10 ms alone): how many
/// milliseconds `mimalloc` waits before it hands freed pages back to Windows, for the heap and for its
/// arenas alike. Its default gives pages back (decommit) after 10 ms and takes them again (commit, a
/// page fault each) when a thread allocates next, which the frame's worker threads do over and over; a
/// longer delay keeps them. A number from `1` to `600000` is that many milliseconds, `-1` never gives
/// pages back. Idea from Dagorhir's `mimalloc_opt` (no code taken: its terms are AGPL-3.0); the value
/// is not its code constant, which differs from its documented one. An explicit `MIMALLOC_PURGE_DELAY`
/// in the environment wins.
pub fn purge_delay_ms(value: Option<&str>) -> Option<i64> {
    match value.map(str::trim) {
        None | Some("") => Some(2000),
        Some(v) if v == "0" || v.eq_ignore_ascii_case("off") => None,
        Some(v) => v.parse::<i64>().ok().filter(|n| (-1..=600_000).contains(n) && *n != 0).or(Some(2000)),
    }
}

/// Applies [`purge_delay_ms`] to `mimalloc` (call once, early in `main`). The value read: `None` if
/// nothing was changed.
pub fn tune_purge() -> Option<i64> {
    if !use_mimalloc() || std::env::var_os("MIMALLOC_PURGE_DELAY").is_some() {
        return None;
    }
    let delay = purge_delay_ms(std::env::var("LARP_MIMALLOC_PURGE").ok().as_deref())?;
    // `mi_option_purge_delay` and `mi_option_arena_purge_mult` of `libmimalloc-sys` 0.1.49 (v2).
    const PURGE_DELAY: i32 = 15;
    const ARENA_PURGE_MULT: i32 = 24;
    unsafe extern "C" {
        fn mi_option_set(option: i32, value: std::ffi::c_long);
        fn mi_option_get(option: i32) -> std::ffi::c_long;
    }
    // SAFETY: `mimalloc` links `libmimalloc-sys`; options are plain statics read at each purge.
    unsafe {
        mi_option_set(PURGE_DELAY, delay as std::ffi::c_long);
        mi_option_set(ARENA_PURGE_MULT, 1);
        Some(i64::from(mi_option_get(PURGE_DELAY)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_purge_delay_follows_the_switch() {
        assert_eq!(purge_delay_ms(None), Some(2000));
        assert_eq!(purge_delay_ms(Some("")), Some(2000));
        assert_eq!(purge_delay_ms(Some("0")), None);
        assert_eq!(purge_delay_ms(Some(" OFF ")), None);
        assert_eq!(purge_delay_ms(Some("500")), Some(500));
        assert_eq!(purge_delay_ms(Some("-1")), Some(-1));
        assert_eq!(purge_delay_ms(Some("600001")), Some(2000));
        assert_eq!(purge_delay_ms(Some("soon")), Some(2000));
    }

    #[test]
    fn alloc_realloc_dealloc_round_trip() {
        let layout = Layout::from_size_align(256, 16).unwrap();
        // SAFETY: the layout is non-zero; the block is freed with the layout it was made (and moved) with.
        unsafe {
            let at = LarpAlloc.alloc_zeroed(layout);
            assert!(!at.is_null());
            assert!(std::slice::from_raw_parts(at, 256).iter().all(|&b| b == 0));
            at.write(7);
            let moved = LarpAlloc.realloc(at, layout, 4096);
            assert!(!moved.is_null());
            assert_eq!(moved.read(), 7);
            LarpAlloc.dealloc(moved, Layout::from_size_align(4096, 16).unwrap());
        }
    }
}
