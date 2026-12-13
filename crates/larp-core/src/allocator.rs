//! Rust global allocator selector (`mimalloc` by default, or the OS heap with
//! `LARP_HEAP=system`).
//!
//! Profiling across recording/submit/DirectStorage workers showed ~14–15% of
//! CPU samples spent contending on Windows's process heap lock. `mimalloc`
//! gives every thread lock-free local free lists while keeping the title's own
//! Win32 `HeapAlloc` allocations completely untouched.

use std::alloc::{GlobalAlloc, Layout};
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

#[cfg(test)]
mod tests {
    use super::*;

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
