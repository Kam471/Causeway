//! Static TLS of an executable mapped as a DLL.
//!
//! An exe always gets TLS index 0, so title code reaches its thread-local
//! block as `mov r64, gs:[0x58]` (the thread's TLS array) followed by
//! `[r64]`, without reading `_tls_index`. Mapped as a DLL, the image gets
//! another index. Every such load is turned into a call to a thunk that
//! yields `&array[index]` instead, and the image's `_tls_index` (which CRT
//! code does read, and adds to the array pointer) is set to 0.

use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

use anyhow::{Result, bail};
use larp_pe::ImageInfo;
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_READWRITE,
    VirtualAlloc, VirtualProtect,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const TLS64_ADDRESS_OF_INDEX: usize = 16;
/// `mov r64, gs:[0x58]` is `65 REX 8B ModRM 25 58 00 00 00`.
const LOAD_LEN: usize = 9;
const THUNK_SIZE: usize = 32;

/// The TLS index the OS gave the title's image (`u32::MAX`: none yet).
static TITLE_INDEX: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);

static REWRITES: Mutex<Vec<Rewrite>> = Mutex::new(Vec::new());

/// One run of title code [`redirect`] changed: the bytes it found at `at` and the bytes it wrote there
/// (ported from LMB v0.8.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rewrite {
    pub at: usize,
    pub original: Box<[u8]>,
    pub written: Box<[u8]>,
}

/// The runs where `now` differs from `orig` (both mapped at `at`), runs closer than one load apart joined into one
/// (ported from LMB v0.8.1; this fork has no dirty-page scan, the sites are short).
pub fn rewrites_between(at: usize, orig: &[u8], now: &[u8]) -> Vec<Rewrite> {
    assert_eq!(orig.len(), now.len());
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, (&before, &after)) in orig.iter().zip(now).enumerate() {
        if before == after {
            continue;
        }
        match runs.last_mut() {
            Some(run) if i - run.1 < LOAD_LEN => run.1 = i + 1,
            _ => runs.push((i, i + 1)),
        }
    }
    runs.into_iter()
        .map(|(start, end)| Rewrite { at: at + start, original: orig[start..end].into(), written: now[start..end].into() })
        .collect()
}

/// `live` (mapped at `at`) with every run of the sorted `log` whose written bytes still stand put back to its original bytes
/// (ported from LMB v0.8.1).
pub fn before_rewrites(at: usize, live: &[u8], log: &[Rewrite]) -> Vec<u8> {
    let end = at + live.len();
    let mut view = live.to_vec();
    let first = log.partition_point(|r| r.at + r.written.len() <= at);
    for r in log[first..].iter().take_while(|r| r.at < end) {
        let (lo, hi) = (r.at.max(at), (r.at + r.written.len()).min(end));
        let (logged, here) = (lo - r.at..hi - r.at, lo - at..hi - at);
        if live[here.clone()] == r.written[logged.clone()] {
            view[here].copy_from_slice(&r.original[logged]);
        }
    }
    view
}

/// The title's code at `at` as its image held it before [`redirect`] rewrote its TLS loads, read from the `live` bytes there
/// (ported from LMB v0.8.1).
pub fn title_code_before_tls(at: usize, live: &[u8]) -> Vec<u8> {
    before_rewrites(at, live, &REWRITES.lock().unwrap_or_else(PoisonError::into_inner))
}

fn record_rewrites(mut log: Vec<Rewrite>) {
    log.sort_unstable_by_key(|r| r.at);
    *REWRITES.lock().unwrap_or_else(PoisonError::into_inner) = log;
}

/// Rewrites every `mov r64, gs:[0x58]` in `code` (mapped at `at`) as a call into `thunks`, as the zero-index redirect does,
/// and returns the loads patched with the runs it changed (ported from LMB v0.8.1).
pub fn redirect_loads(code: &mut [u8], at: usize, thunks: usize) -> Result<(usize, Vec<Rewrite>)> {
    let orig = code.to_vec();
    let patched = patch(code, at, thunks);
    Ok((patched, rewrites_between(at, &orig, code)))
}

/// The slot of the thread's TLS array that holds the title's static TLS
/// block (`gs:[0x58]` then `[index]`): what the title's `[gs:58h][0]`
/// reads once its loads are redirected. `None` before the image is mapped,
/// or if it has no static TLS.
pub fn title_tls_index() -> Option<u32> {
    let index = TITLE_INDEX.load(std::sync::atomic::Ordering::Relaxed);
    (index != u32::MAX).then_some(index)
}

/// Wine uses the *current* value of AddressOfIndex to free the module's
/// slot (ntdll/loader.c, free_tls_slot). Returning zero there discards
/// the host's TLS template. The next new thread can then crash before
/// reaching user code. Keep the original per image, independent of the
/// diagnostic TITLE_INDEX and of any later change to the image header.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Redirect {
    cell: usize,
    index: u32,
}

impl Redirect {
    /// # Safety
    /// The original image and its writable TLS index are still mapped,
    /// all of its threads have stopped and its callbacks have detached.
    pub(crate) unsafe fn restore(self) {
        use std::sync::atomic::Ordering::Relaxed;
        // SAFETY: the same writable cell that redirect changed to zero.
        unsafe { (self.cell as *mut u32).write(self.index) };
        let _ = TITLE_INDEX.compare_exchange(self.index, u32::MAX, Relaxed, Relaxed);
    }
}

/// Redirects the image's TLS-array loads if the OS gave it an index other
/// than 0. Return the slot to restore when unmapping this executable.
///
/// # Safety
/// `base` is the image `info` describes, mapped and not yet running.
pub(crate) unsafe fn redirect(base: usize, info: &ImageInfo) -> Result<Option<Redirect>> {
    record_rewrites(Vec::new());
    let Some(tls) = &info.tls else { return Ok(None) };
    // SAFETY: the TLS directory and the index it points to are in the image;
    // the OS relocated the pointer and wrote the index.
    let index_at = unsafe {
        ((base + tls.directory_rva as usize + TLS64_ADDRESS_OF_INDEX) as *const usize).read()
    } as *mut u32;
    // SAFETY: as above.
    let index = unsafe { index_at.read() };
    TITLE_INDEX.store(index, std::sync::atomic::Ordering::Relaxed);
    if index == 0 {
        return Ok(None);
    }
    let thunks = thunks(near(base, info.size_of_image as usize)?, index)?;
    let mut patched = 0;
    let mut log = Vec::new();
    for section in info
        .sections
        .iter()
        .filter(|s| s.characteristics & SCN_MEM_EXECUTE != 0)
    {
        let start = base + section.rva as usize;
        let len = section.virtual_size as usize;
        let mut old = 0;
        // SAFETY: the section is part of the mapped image.
        if unsafe { VirtualProtect(start as _, len, PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
            bail!(
                "VirtualProtect(code) failed: {}",
                std::io::Error::last_os_error()
            );
        }
        // SAFETY: writable now, and no title code runs yet.
        let code = unsafe { std::slice::from_raw_parts_mut(start as *mut u8, len) };
        let orig = code.to_vec();
        patched += patch(code, start, thunks);
        log.extend(rewrites_between(start, &orig, code));
        // SAFETY: restoring the protection we changed; flushing our own code.
        unsafe {
            VirtualProtect(start as _, len, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), start as _, len);
        }
    }
    // SAFETY: see `index_at`; `.data` is writable.
    unsafe { index_at.write(0) };
    record_rewrites(log);
    tracing::debug!(index, patched, "static TLS: redirected");
    Ok(Some(Redirect { cell: index_at as usize, index }))
}

/// Rewrites each `mov r64, gs:[0x58]` in `code` (at address `at`) as
/// `call thunks[r]; nop4`. `thunks` must be within 2 GiB of `code`.
fn patch(code: &mut [u8], at: usize, thunks: usize) -> usize {
    let mut count = 0;
    let mut i = 0;
    while i + LOAD_LEN <= code.len() {
        let c = &code[i..i + LOAD_LEN];
        let rex = c[1];
        let reg = usize::from((c[3] >> 3) & 7) | if rex & 4 != 0 { 8 } else { 0 };
        // shortcut: a byte match, not a decode. In the title all
        // 53,246 hits are instruction starts and none is missed (checked
        // against a full disassembly); decode .text if a title shows one.
        if c[0] == 0x65
            && (rex == 0x48 || rex == 0x4C)
            && c[2] == 0x8B
            && c[3] & 0xC7 == 0x04
            && c[4..] == [0x25, 0x58, 0, 0, 0]
            && reg != 4
        {
            let rel = (thunks + reg * THUNK_SIZE) as i64 - (at + i + 5) as i64;
            code[i] = 0xE8;
            code[i + 1..i + 5].copy_from_slice(&(rel as i32).to_le_bytes());
            code[i + 5..i + 9].copy_from_slice(&[0x0F, 0x1F, 0x40, 0x00]);
            count += 1;
            i += LOAD_LEN;
        } else {
            i += 1;
        }
    }
    count
}

/// Fills `block` with one thunk per register: `mov r, gs:[0x58];
/// lea r, [r + index * 8]; ret` (flags untouched, like the load it replaces).
fn thunks(block: *mut u8, index: u32) -> Result<usize> {
    let disp = (index * 8).to_le_bytes();
    for reg in 0..16u8 {
        let (r, low) = (reg >> 3, reg & 7);
        let mut code = vec![0x65, 0x48 | r << 2, 0x8B, low << 3 | 4, 0x25, 0x58, 0, 0, 0];
        code.extend([0x48 | r << 2 | r, 0x8D, 0x80 | low << 3 | low]);
        if low == 4 {
            code.push(0x24); // SIB: [r12 + disp32]
        }
        code.extend(disp);
        code.push(0xC3);
        // SAFETY: `block` holds 16 thunks and is still writable.
        unsafe {
            std::ptr::copy_nonoverlapping(
                code.as_ptr(),
                block.add(usize::from(reg) * THUNK_SIZE),
                code.len(),
            )
        };
    }
    let mut old = 0;
    // SAFETY: `block` is our allocation of one page.
    if unsafe { VirtualProtect(block as _, 4096, PAGE_EXECUTE_READ, &mut old) } == 0 {
        bail!(
            "VirtualProtect(TLS thunks) failed: {}",
            std::io::Error::last_os_error()
        );
    }
    crate::callhook::flush_new_code(block as _, 4096);
    Ok(block as usize)
}

/// One writable page within `rel32` reach of `[base, base + size)`. Leaked:
/// title code calls into it for the life of the process (these thunks, and
/// the blocks of `crate::detour`).
pub(crate) fn near(base: usize, size: usize) -> Result<*mut u8> {
    near_block(base, size, 4096)
}

/// `len` writable, zeroed bytes within `rel32` reach of `[base, base +
/// size)`, leaked like [`near`]'s page.
pub(crate) fn near_block(base: usize, size: usize, len: usize) -> Result<*mut u8> {
    const GRANULE: usize = 0x1_0000;
    // The search spans 1 GiB each side, so every call site stays in reach.
    if size >= 1 << 30 {
        bail!("image too large for a page of ours within rel32 reach");
    }
    let above = (base + size).next_multiple_of(GRANULE);
    for k in 0..(1usize << 14) {
        for hint in [
            base.checked_sub(len.next_multiple_of(GRANULE) + k * GRANULE),
            Some(above + k * GRANULE),
        ] {
            let Some(hint) = hint else { continue };
            // SAFETY: a fresh allocation at a free address, or null.
            let p = unsafe {
                VirtualAlloc(
                    hint as *const c_void,
                    len,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                )
            };
            if !p.is_null() {
                return Ok(p.cast());
            }
            // At the commit limit every other address fails the same way:
            // said at once, not as a full search's "no free page". With the
            // switch off the search goes on exactly as before.
            if larp_core::commit::survive_on() {
                let error = std::io::Error::last_os_error();
                if larp_core::commit::is_commitment_limit(&error) {
                    larp_core::commit::record_failure(
                        larp_core::commit::Subsystem::TlsNear,
                        hint,
                        len,
                        larp_core::commit::ERROR_COMMITMENT_LIMIT,
                    );
                    bail!(
                        "{}",
                        larp_core::commit::format_limit_message(
                            "a code page near the title's image",
                            len,
                            &error,
                            larp_core::commit::system_commit_mib(),
                        )
                        .trim_end()
                    );
                }
            }
        }
    }
    bail!("no free page near the image")
}

#[cfg(test)]
mod unload_tests {
    use super::*;

    #[test]
    fn restore_the_assigned_slot_of_each_mapping_separately() {
        let mut a = 0u32;
        let mut b = 0u32;
        let first = Redirect { cell: (&raw mut a) as usize, index: 7 };
        let second = Redirect { cell: (&raw mut b) as usize, index: 9 };
        // SAFETY: distinct live, writable cells on the calling thread.
        unsafe { second.restore() };
        assert_eq!((a, b), (0, 9));
        // SAFETY: as above.
        unsafe { first.restore() };
        assert_eq!((a, b), (7, 9));
    }
}
