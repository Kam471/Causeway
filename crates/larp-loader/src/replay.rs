//! A title function run again for threads the title was not built for.
//!
//! The title keeps a copy of its render state per recording thread ("slot")
//! and its state setters have two ways through them: on a recording thread
//! (a flag byte in the thread's TLS block is 1) a setter changes that
//! thread's slot, found by an index byte beside the flag; on any other
//! thread it changes every slot, with code written out for the slots the
//! build has. Slots added behind the title's back are reached by the first
//! way and not by the second.
//!
//! So each such function is detoured to a thunk. On a recording thread the
//! thunk is a jump to the function. Elsewhere it first calls the function
//! once for every added slot with the thread's TLS bytes saying "recording
//! thread, that slot", so the function does for the added slot what it is
//! about to do for the title's own, by its own code; then, with the bytes
//! as they were, it calls it as the title did, last, so that what the
//! function leaves in the calling thread's own state is what the title
//! leaves there. Functions the function calls meanwhile see the same bytes
//! and follow. A detoured function entered while another one's call is
//! under way on the thread (flag 0) is not run again by itself: the outer
//! one's added runs went through it, once per slot.
//!
//! Some setters store to the calling thread's slot only and mark every
//! slot dirty. Those are not run again: the thunk sets their dirty bits in
//! the added slots' words after the call.
//!
//! What must hold of a function for this to be the same as a longer loop in
//! it is the caller's to know: that it does nothing else that a repeat with
//! the same arguments would change.
//!
//! The thunk passes on rcx, rdx, r8, r9, r10, xmm0 to xmm3 and eight
//! stack arguments, afresh for each run, and returns the last run's rax and
//! xmm0.

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use iced_x86::{Decoder, DecoderOptions, FlowControl};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect};

use crate::detour::{DetourError, detour};

/// The most slots that can be added.
pub const MAX_ADDED: usize = 16;

/// Where the thread's TLS array holds the title's block (the index by 8),
/// and the offsets in the block of the flag and the index bytes.
static TLS_SLOT: AtomicUsize = AtomicUsize::new(0);
static FLAG_AT: AtomicUsize = AtomicUsize::new(0);
static INDEX_AT: AtomicUsize = AtomicUsize::new(0);
/// The index byte of each added slot's thread, and how many there are.
static ADDED: [AtomicU8; MAX_ADDED] = [const { AtomicU8::new(0) }; MAX_ADDED];
static ADDED_COUNT: AtomicUsize = AtomicUsize::new(0);
/// Calls that were run again (diagnostics).
#[cfg(feature = "diagnostics")]
static REPLAYED: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Detoured functions under way on this thread with the flag 0, and the
    /// index byte the thread had before its first added run.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    static INDEX_WAS: Cell<u8> = const { Cell::new(0) };
    /// The thread's two bytes are an added slot's now.
    static FAKED: Cell<bool> = const { Cell::new(false) };
}

/// Where the three rows of the slots' dirty words are (a word per slot).
static DIRTY_ROWS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

/// Whether a dirty setter takes the fast thunk (`LARP_REPLAY_DIRTY_FAST`,
/// default on; `0` or `off`, trimmed, restores the old full thunk for it).
fn dirty_fast_from(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|v| v.to_str())
        .map(str::trim)
        .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"))
}

fn replay_dirty_fast() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = dirty_fast_from(std::env::var_os("LARP_REPLAY_DIRTY_FAST").as_deref());
        tracing::info!(on, "replay: dirty setters use the fast thunk unless off (LARP_REPLAY_DIRTY_FAST=0 restores the full thunk)");
        on
    })
}

/// A detoured function: what runs it as it was. The thunk reads this at +0.
#[repr(C)]
struct Entry {
    original: AtomicUsize,
    /// Not 0: the function is not run again; these bits are set in the
    /// added slots' dirty words after it instead (off a recording thread it
    /// stores to the first slot only and marks every slot).
    dirty: u32,
}

/// The calling thread's block of the title's static TLS.
fn block() -> usize {
    let array: usize;
    // SAFETY: reads the TEB's pointer to the calling thread's TLS array.
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    // SAFETY: the array has a slot for every TLS index of the process.
    unsafe { ((array + TLS_SLOT.load(Ordering::Relaxed)) as *const usize).read() }
}

/// Called by the thunk with the flag 0, before the function's first run:
/// how many more runs follow it.
extern "C" fn begin(entry: *const Entry) -> u32 {
    // SAFETY: an entry of `replay_install`, never freed.
    if unsafe { (*entry).dirty } != 0 {
        // Not a call under way in the sense of the others: what it calls
        // is run again as if called by itself.
        return 0;
    }
    let depth = DEPTH.get();
    DEPTH.set(depth + 1);
    if depth > 0 {
        return 0;
    }
    ADDED_COUNT.load(Ordering::Relaxed) as u32
}

/// Before each added run (`left` of them still to make, this one counted):
/// the thread's bytes say it records for that slot.
extern "C" fn pass(_entry: *const Entry, left: u32) {
    let count = ADDED_COUNT.load(Ordering::Relaxed);
    let Some(slot) = count.checked_sub(left as usize) else { return };
    let block = block();
    // SAFETY: the title's TLS block of this thread, which a thread running
    // title code has, at the offsets of the title's two bytes.
    unsafe {
        let index = (block + INDEX_AT.load(Ordering::Relaxed)) as *mut u8;
        if slot == 0 {
            INDEX_WAS.set(index.read());
            FAKED.set(true);
            #[cfg(feature = "diagnostics")]
            REPLAYED.fetch_add(1, Ordering::Relaxed);
        }
        index.write(ADDED[slot].load(Ordering::Relaxed));
        ((block + FLAG_AT.load(Ordering::Relaxed)) as *mut u8).write(1);
    }
}

/// After the added runs, before the function runs as the title called it
/// (last, so what it leaves in the calling thread's own state is what the
/// title left there): the thread's two bytes as they were.
extern "C" fn restore(_entry: *const Entry) {
    if !FAKED.replace(false) {
        return;
    }
    let block = block();
    // SAFETY: as in `pass`.
    unsafe {
        ((block + INDEX_AT.load(Ordering::Relaxed)) as *mut u8).write(INDEX_WAS.get());
        ((block + FLAG_AT.load(Ordering::Relaxed)) as *mut u8).write(0);
    }
}

extern "C" fn end(entry: *const Entry) {
    // SAFETY: an entry of `replay_install`, never freed.
    let dirty = unsafe { (*entry).dirty };
    if dirty == 0 {
        DEPTH.set(DEPTH.get() - 1);
        return;
    }
    for added in &ADDED[..ADDED_COUNT.load(Ordering::Acquire)] {
        let slot = added.load(Ordering::Relaxed) as usize + 1;
        for row in &DIRTY_ROWS {
            // SAFETY: a dirty word of an added slot, in memory the caller
            // of `replay_dirty` keeps for good; its thread clears bits in
            // it meanwhile.
            unsafe { (*((row.load(Ordering::Relaxed) + slot * 4) as *const std::sync::atomic::AtomicU32)).fetch_or(dirty, Ordering::Relaxed) };
        }
    }
}

/// Ends a call of a dirty setter that took the fast thunk (vodka 24c529a):
/// it never changed DEPTH or the TLS bytes, so it only sets the dirty bits
/// in the added slots' words.
extern "C" fn end_dirty(entry: *const Entry) {
    // SAFETY: an entry of `replay_install`, never freed.
    let dirty = unsafe { (*entry).dirty };
    for added in &ADDED[..ADDED_COUNT.load(Ordering::Acquire)] {
        let slot = added.load(Ordering::Relaxed) as usize + 1;
        for row in &DIRTY_ROWS {
            // SAFETY: as in `end`.
            unsafe { (*((row.load(Ordering::Relaxed) + slot * 4) as *const std::sync::atomic::AtomicU32)).fetch_or(dirty, Ordering::Relaxed) };
        }
    }
}

/// One run of the function at [rbx] with the arguments the thunk saved.
macro_rules! run {
    () => {
        "
        lea rsi, [rbp + 0x30]
        lea rdi, [rsp + 0x20]
        mov ecx, 8
        rep movsq
        mov rcx, [rsp + 0x80]
        mov rdx, [rsp + 0x88]
        mov r8, [rsp + 0x90]
        mov r9, [rsp + 0x98]
        mov r10, [rsp + 0xA0]
        movaps xmm0, [rsp + 0xB0]
        movaps xmm1, [rsp + 0xC0]
        movaps xmm2, [rsp + 0xD0]
        movaps xmm3, [rsp + 0xE0]
        call qword ptr [rbx]
        "
    };
}

// Recording threads run the original function directly in both thunks.
macro_rules! recording_jump {
    () => {
        "
        mov rax, gs:[0x58]
        add rax, [rip + {tls_slot}]
        mov rax, [rax]
        add rax, [rip + {flag_at}]
        cmp byte ptr [rax], 0
        je 2f
        jmp qword ptr [r11]
    2:
        "
    };
}

// In: r11 = the function's `Entry`; everything else as the function's
// caller left it. rax and r11 carry nothing between functions in the
// title's calling convention.
std::arch::global_asm!(
    concat!(
        "
        .globl larp_replay_thunk
        .def larp_replay_thunk; .scl 2; .type 32; .endef
        .seh_proc larp_replay_thunk
    larp_replay_thunk:
        mov rax, gs:[0x58]
        add rax, [rip + {tls_slot}]
        mov rax, [rax]
        add rax, [rip + {flag_at}]
        cmp byte ptr [rax], 0
        je 2f
        jmp qword ptr [r11]
    2:
        push rbp
        .seh_pushreg rbp
        mov rbp, rsp
        .seh_setframe rbp, 0
        push rbx
        .seh_pushreg rbx
        push rsi
        .seh_pushreg rsi
        push rdi
        .seh_pushreg rdi
        push r12
        .seh_pushreg r12
        sub rsp, 0x100
        .seh_stackalloc 0x100
        .seh_endprologue
        mov [rsp + 0x80], rcx
        mov [rsp + 0x88], rdx
        mov [rsp + 0x90], r8
        mov [rsp + 0x98], r9
        mov [rsp + 0xA0], r10
        movaps [rsp + 0xB0], xmm0
        movaps [rsp + 0xC0], xmm1
        movaps [rsp + 0xD0], xmm2
        movaps [rsp + 0xE0], xmm3
        mov rbx, r11
        mov rcx, rbx
        call {begin}
        mov r12d, eax
    3:
        test r12d, r12d
        jz 4f
        mov rcx, rbx
        mov edx, r12d
        call {pass}
        ",
        run!(),
        "
        dec r12d
        jmp 3b
    4:
        mov rcx, rbx
        call {restore}
        ",
        run!(),
        "
        mov [rsp + 0xA8], rax
        movaps [rsp + 0xF0], xmm0
        mov rcx, rbx
        call {end}
        mov rax, [rsp + 0xA8]
        movaps xmm0, [rsp + 0xF0]
        add rsp, 0x100
        pop r12
        pop rdi
        pop rsi
        pop rbx
        pop rbp
        ret
        .seh_endproc
        "
    ),
    tls_slot = sym TLS_SLOT,
    flag_at = sym FLAG_AT,
    begin = sym begin,
    pass = sym pass,
    restore = sym restore,
    end = sym end,
);

// A dirty setter runs just once, without changing DEPTH or the TLS bytes.
// Its nested setters can still replay. Keep the register arguments live and
// forward the eight stack arguments into the new Win64 call frame using
// volatile xmm4/5. The entry sits above those arguments, outside shadow space.
// (vodka 24c529a; `LARP_REPLAY_DIRTY_FAST=0` sends dirty setters back through
// `larp_replay_thunk`, which is kept unchanged for that rollback.)
std::arch::global_asm!(
    concat!(
        "
        .globl larp_replay_dirty_thunk
        .def larp_replay_dirty_thunk; .scl 2; .type 32; .endef
        .seh_proc larp_replay_dirty_thunk
    larp_replay_dirty_thunk:
        ",
        recording_jump!(),
        "
        sub rsp, 0x68
        .seh_stackalloc 0x68
        .seh_endprologue
        mov [rsp + 0x60], r11
        movaps xmm4, [rsp + 0x90]
        movaps xmm5, [rsp + 0xA0]
        movaps [rsp + 0x20], xmm4
        movaps [rsp + 0x30], xmm5
        movaps xmm4, [rsp + 0xB0]
        movaps xmm5, [rsp + 0xC0]
        movaps [rsp + 0x40], xmm4
        movaps [rsp + 0x50], xmm5
        call qword ptr [r11]
        mov [rsp + 0x20], rax
        movaps [rsp + 0x30], xmm0
        mov rcx, [rsp + 0x60]
        call {end_dirty}
        mov rax, [rsp + 0x20]
        movaps xmm0, [rsp + 0x30]
        add rsp, 0x68
        ret
        .seh_endproc
        "
    ),
    tls_slot = sym TLS_SLOT,
    flag_at = sym FLAG_AT,
    end_dirty = sym end_dirty,
);

unsafe extern "C" {
    fn larp_replay_thunk();
    fn larp_replay_dirty_thunk();
}

/// The first whole instructions of the function at `target`, five bytes or
/// more, with the offsets of the 32-bit fields that are relative to the
/// instruction's end (RIP-relative operands, direct calls): what a detour
/// displaces. `None` if they hold a branch, or if code of the function up
/// to `end` branches into them.
///
/// # Safety
/// `[target, end)` is mapped code that starts at an instruction.
unsafe fn displaced(target: usize, end: usize) -> Option<(Vec<u8>, Vec<usize>)> {
    // SAFETY: by contract.
    let code = unsafe { std::slice::from_raw_parts(target as *const u8, end - target) };
    let mut decoder = Decoder::with_ip(64, code, target as u64, DecoderOptions::NONE);
    let mut len = 0;
    let mut relative = Vec::new();
    while len < 5 {
        let ins = decoder.decode();
        if ins.is_invalid() {
            return None;
        }
        let offsets = decoder.get_constant_offsets(&ins);
        match ins.flow_control() {
            FlowControl::Next => {
                if ins.is_ip_rel_memory_operand() {
                    if offsets.displacement_size() != 4 {
                        return None;
                    }
                    relative.push(len + offsets.displacement_offset());
                }
            }
            // `call rel32`: its field is aimed like a RIP-relative one.
            FlowControl::Call if ins.len() == 5 && code[len] == 0xE8 => relative.push(len + 1),
            _ => return None,
        }
        len += ins.len();
    }
    while decoder.can_decode() {
        let ins = decoder.decode();
        if ins.is_invalid() {
            break;
        }
        if matches!(ins.flow_control(), FlowControl::ConditionalBranch | FlowControl::UnconditionalBranch) {
            let to = ins.near_branch_target() as usize;
            if to > target && to < target + len {
                return None;
            }
        }
    }
    Some((code[..len].to_vec(), relative))
}

/// [`detour`] with the displaced instructions found by decoding the function
/// `[target, end)`: refused if its first five bytes hold a branch or are
/// branched into.
///
/// # Safety
/// As [`detour`]; `[target, end)` is a whole function of mapped code.
pub unsafe fn detour_found(target: usize, end: usize, hook: usize, original: &AtomicUsize) -> Result<(), DetourError> {
    // SAFETY: by contract.
    unsafe {
        match displaced(target, end) {
            Some((bytes, relative)) => detour(target, &bytes, &relative, hook, original),
            None => Err(DetourError::OtherCode(target)),
        }
    }
}

/// Says which TLS bytes the thunk and its helpers read: the title's TLS
/// index, and the offsets of the flag and the index bytes in its block.
pub fn replay_bytes(tls_index: u32, flag_at: usize, index_at: usize) {
    TLS_SLOT.store(tls_index as usize * 8, Ordering::Relaxed);
    FLAG_AT.store(flag_at, Ordering::Relaxed);
    INDEX_AT.store(index_at, Ordering::Relaxed);
}

/// The index bytes of the added slots' threads: from now on a detoured
/// function called off the recording threads runs once more for each.
pub fn replay_for(index_bytes: &[u8]) {
    let count = index_bytes.len().min(MAX_ADDED);
    for (slot, &byte) in ADDED.iter().zip(&index_bytes[..count]) {
        slot.store(byte, Ordering::Relaxed);
    }
    ADDED_COUNT.store(count, Ordering::Release);
}

/// Says where the three rows of the slots' dirty words are.
pub fn replay_dirty(rows: [usize; 3]) {
    for (to, row) in DIRTY_ROWS.iter().zip(rows) {
        to.store(row, Ordering::Relaxed);
    }
}

/// Calls run again since the process started, or zero without diagnostics.
pub fn replayed() -> usize {
    #[cfg(feature = "diagnostics")]
    {
        REPLAYED.load(Ordering::Relaxed)
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        0
    }
}

/// One stub per function: `mov r11, entry; mov rax, thunk; jmp rax`.
const STUB: usize = 24;

/// The stub bytes for `entry`, which jump to `thunk` with r11 = `entry`.
fn stub_code(entry: *const Entry, thunk: unsafe extern "C" fn()) -> [u8; STUB] {
    let mut code = [0xCCu8; STUB];
    code[..2].copy_from_slice(&[0x49, 0xBB]);
    code[2..10].copy_from_slice(&(entry as u64).to_le_bytes());
    code[10..12].copy_from_slice(&[0x48, 0xB8]);
    code[12..20].copy_from_slice(&(thunk as *const () as u64).to_le_bytes());
    code[20..22].copy_from_slice(&[0xFF, 0xE0]);
    code
}

/// Detours each function of `functions` (its start, its end, and the dirty
/// bits it sets in the added slots instead of running again, or 0) to the
/// replay thunk. Returns the ones that could not be detoured, with why.
/// [`replay_bytes`] is called first.
///
/// # Safety
/// Each range is a whole function of mapped title code; no title code runs
/// yet.
pub unsafe fn replay_install(functions: &[(usize, usize, u32)]) -> Vec<(usize, DetourError)> {
    let entries: &'static [Entry] = Vec::leak(functions.iter().map(|&(.., dirty)| Entry { original: AtomicUsize::new(0), dirty }).collect());
    let bytes = (functions.len() * STUB).max(1);
    // SAFETY: a fresh allocation of ours.
    let stubs = unsafe { VirtualAlloc(std::ptr::null(), bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
    let mut failed = Vec::new();
    if stubs == 0 {
        return functions.iter().map(|&(target, ..)| (target, DetourError::NoRoom(target))).collect();
    }
    for (i, entry) in entries.iter().enumerate() {
        let code = stub_code(entry as *const Entry, entry.thunk());
        // SAFETY: inside the allocation above, still writable.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), (stubs + i * STUB) as *mut u8, STUB) };
    }
    let mut old = 0u32;
    // SAFETY: the allocation above.
    unsafe { VirtualProtect(stubs as *const _, bytes, PAGE_EXECUTE_READ, &mut old) };
    crate::callhook::flush_new_code(stubs as *const _, bytes);
    for (i, &(target, end, _)) in functions.iter().enumerate() {
        // SAFETY: a whole function of mapped code, by contract; the detour
        // displaces whole instructions with no branch among them and none
        // into them, found by decoding.
        let placed = unsafe {
            match displaced(target, end) {
                Some((bytes, relative)) => detour(target, &bytes, &relative, stubs + i * STUB, &entries[i].original),
                None => Err(DetourError::OtherCode(target)),
            }
        };
        if let Err(e) = placed {
            failed.push((target, e));
        }
    }
    failed
}

impl Entry {
    fn thunk(&self) -> unsafe extern "C" fn() {
        self.thunk_with(replay_dirty_fast())
    }

    /// The thunk for this entry with the fast path on or off: a full entry
    /// always takes the full thunk; a dirty entry takes the dirty thunk only
    /// with the fast path on, and otherwise the old full thunk (rollback).
    fn thunk_with(&self, dirty_fast: bool) -> unsafe extern "C" fn() {
        if self.dirty == 0 || !dirty_fast { larp_replay_thunk } else { larp_replay_dirty_thunk }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::ffi::OsStr;
    use std::sync::atomic::AtomicU32;

    thread_local! {
        static FLAG: Cell<u8> = const { Cell::new(0) };
        static INDEX: Cell<u8> = const { Cell::new(3) };
        static CALLS: RefCell<Vec<(u8, u8, u32)>> = const { RefCell::new(Vec::new()) };
    }

    // Stand in for an installed stub. Let the compiler lay out a real Win64
    // call, including a floating point argument and all eight stack words.
    #[unsafe(naked)]
    unsafe extern "C" fn invoke(
        _: *const Entry, _: unsafe extern "C" fn(), _: f64, _: u64,
        _: u64, _: u64, _: u64, _: u64, _: u64, _: u64, _: u64, _: u64,
    ) -> f64 {
        std::arch::naked_asm!("mov r11, rcx", "jmp rdx");
    }

    extern "C" fn setter(
        _: *const Entry, _: unsafe extern "C" fn(), value: f64, n: u64,
        a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64,
    ) -> f64 {
        CALLS.with_borrow_mut(|calls| calls.push((FLAG.get(), INDEX.get(), DEPTH.get())));
        if [n, a, b, c, d, e, f, g, h] == [4, 5, 6, 7, 8, 9, 10, 11, 12] { value } else { -1.0 }
    }

    #[test]
    fn dirty_and_full_thunks_forward_arguments_and_respect_recording_slots() {
        // Use the test executable's own static TLS block (slot zero).
        let base = block();
        replay_bytes(0, FLAG.with(|v| v.as_ptr() as usize - base), INDEX.with(|v| v.as_ptr() as usize - base));
        let rows = [const { [const { AtomicU32::new(1) }; 9] }; 3];
        replay_dirty(std::array::from_fn(|i| rows[i].as_ptr() as usize));
        replay_for(&[5, 7]);
        let call = |dirty| {
            let entry = Entry { original: AtomicUsize::new(setter as *const () as usize), dirty };
            // The fast path is pinned on here so the test does not depend on
            // a LARP_REPLAY_DIRTY_FAST value in the host environment; the
            // rollback path below pins it off.
            // SAFETY: invoke and setter have matching signatures, and the
            // entry, TLS and rows remain live until the thunk returns.
            let result = unsafe { invoke(&entry, entry.thunk_with(true), 2.5, 4, 5, 6, 7, 8, 9, 10, 11, 12) };
            assert_eq!(result, 2.5);
            CALLS.take()
        };
        FLAG.set(1);
        assert_eq!(call(4), [(1, 3, 0)]);
        FLAG.set(0);
        assert_eq!(call(2), [(0, 3, 0)]);
        for row in &rows {
            assert_eq!(row.each_ref().map(|v| v.load(Ordering::Relaxed)), [1, 1, 1, 1, 1, 1, 3, 1, 3]);
        }
        assert_eq!(call(0), [(1, 5, 1), (1, 7, 1), (0, 3, 1)]);
        assert_eq!(DEPTH.get(), 0);
        assert_eq!(replayed(), usize::from(cfg!(feature = "diagnostics")));
        // Rollback: with the fast path off a dirty entry takes the unchanged
        // full thunk, runs once, sets its bits and leaves DEPTH alone.
        FLAG.set(0);
        let legacy = Entry { original: AtomicUsize::new(setter as *const () as usize), dirty: 8 };
        let thunk = legacy.thunk_with(false);
        assert_eq!(thunk as *const () as u64, larp_replay_thunk as *const () as u64);
        // SAFETY: as in the calls above.
        let result = unsafe { invoke(&legacy, thunk, 2.5, 4, 5, 6, 7, 8, 9, 10, 11, 12) };
        assert_eq!(result, 2.5);
        assert_eq!(CALLS.take(), [(0, 3, 0)]);
        for row in &rows {
            assert_eq!(row.each_ref().map(|v| v.load(Ordering::Relaxed)), [1, 1, 1, 1, 1, 1, 3 | 8, 1, 3 | 8]);
        }
        assert_eq!(DEPTH.get(), 0);
        replay_for(&[]);
        replay_dirty([0; 3]);
        replay_bytes(0, 0, 0);
    }

    #[test]
    fn dirty_fast_switch_is_on_unless_zero_or_off() {
        assert!(dirty_fast_from(None));
        for v in ["1", "on", "", "true", "yes", "2"] {
            assert!(dirty_fast_from(Some(OsStr::new(v))), "{v:?} should keep the fast thunk on");
        }
        for v in ["0", "off", "OFF", "Off", "0 ", " 0", "off ", "\t0\r\n"] {
            assert!(!dirty_fast_from(Some(OsStr::new(v))), "{v:?} should restore the full thunk");
        }
    }

    #[test]
    fn thunk_selection_and_stub_bytes_follow_the_dirty_flag_and_switch() {
        let entry = |dirty| Entry { original: AtomicUsize::new(0), dirty };
        let full = larp_replay_thunk as *const () as u64;
        let fast = larp_replay_dirty_thunk as *const () as u64;
        let clean = entry(0);
        let dirty = entry(4);
        assert_eq!(clean.thunk_with(true) as *const () as u64, full);
        assert_eq!(clean.thunk_with(false) as *const () as u64, full);
        assert_eq!(dirty.thunk_with(true) as *const () as u64, fast);
        assert_eq!(dirty.thunk_with(false) as *const () as u64, full);
        for (bits, fast_on, expected) in [(0, true, full), (0, false, full), (4, true, fast), (4, false, full)] {
            let e = entry(bits);
            let code = stub_code(&e as *const Entry, e.thunk_with(fast_on));
            assert_eq!(&code[..2], &[0x49, 0xBB]);
            assert_eq!(u64::from_le_bytes(code[2..10].try_into().unwrap()), &e as *const Entry as u64);
            assert_eq!(&code[10..12], &[0x48, 0xB8]);
            assert_eq!(u64::from_le_bytes(code[12..20].try_into().unwrap()), expected);
            assert_eq!(&code[20..22], &[0xFF, 0xE0]);
            assert!(code[22..].iter().all(|&b| b == 0xCC));
        }
    }
}
