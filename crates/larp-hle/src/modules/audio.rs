//! The console's audio hardware (`AcpHal.dll`):
//!
//! * the APU heap: host memory with 32-bit device addresses;
//! * SHAPE context arrays allocated from it;
//! * the audio coprocessor's command and message queues, where every
//!   command completes at once and is acknowledged as the hardware would;
//! * the XMA decoder: enabled XMA contexts are decoded on a thread of ours
//!   into their output rings, like the hardware does.
//!
//! SHAPE's other units (rate conversion, EQ, filters, mixing through
//! flowgraphs) are not emulated, so voices that need them stay silent.
//! Mixed audio leaves through the host's WASAPI, which titles and
//! middleware reach through COM like on PC. fmod's console build sets up
//! the coprocessor inside `System_Create` and waits there for its first
//! command to be acknowledged; the title uses only XMA contexts.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::alloc::Layout;
mod pcm;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

use super::xasync::E_INVALIDARG;
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleModule, hle_export};

/// With this module's trace log (diagnostics builds): logs once a second
/// what a `Sleep(1)` takes in this process (the title's millisecond waits
/// get the same).
#[cfg(feature = "diagnostics")]
pub fn timing_probe() {
    if !tracing::enabled!(tracing::Level::TRACE) {
        return;
    }
    let _ = std::thread::Builder::new().name("larp timing probe".into()).spawn(|| {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let at = Instant::now();
            // SAFETY: plain wait.
            unsafe { windows_sys::Win32::System::Threading::Sleep(1) };
            let ms = at.elapsed().as_secs_f32() * 1000.0;
            tracing::trace!(ms, "Sleep(1): took");
        }
    });
}

const E_FAIL: HRESULT = 0x8000_4005_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `LARP_APU_RETAIN` (from larpcity PR #1955, HolyRoses): keep APU streams
/// and XMA sample buffers across activation/deactivation cycles instead
/// of freeing and remaking them each time. On unless `0`/`off` (trimmed,
/// any case); off restores the old behaviour exactly (fresh stream on
/// activate, dropped on deactivate; XMA buffers made eagerly with the
/// context array and kept across releases). Read once.
pub(crate) fn apu_retain_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| apu_retain_value_on(std::env::var("LARP_APU_RETAIN").ok().as_deref()))
}

fn apu_retain_value_on(value: Option<&str>) -> bool {
    value.map_or(true, |v| {
        let v = v.trim();
        v != "0" && !v.eq_ignore_ascii_case("off")
    })
}

// The APU heap.

struct Block {
    size: usize,
    apu: u32,
    layout: Layout,
    /// From the non-cached part of the heap (`ApuAlloc` flag 2).
    non_cached: bool,
    /// Held in the process's working set (`LARP_AUDIO_LOCK`).
    locked: bool,
}

struct Heap {
    /// By host address.
    blocks: BTreeMap<usize, Block>,
    /// Host address by device address.
    by_apu: BTreeMap<u32, usize>,
    /// Free device address ranges, start to end, merged with neighbours.
    free: BTreeMap<u32, u32>,
    /// Set by `ApuCreateHeap` or the first allocation: the heap exists.
    created: bool,
    /// The sizes `ApuCreateHeap` was given: cached, non-cached.
    sizes: [u32; 2],
}

static HEAP: Mutex<Heap> = Mutex::new(Heap {
    blocks: BTreeMap::new(),
    by_apu: BTreeMap::new(),
    free: BTreeMap::new(),
    created: false,
    sizes: [0; 2],
});

/// Device addresses start above 0, which means "none" to titles.
const APU_BASE: u32 = 0x0001_0000;

impl Heap {
    /// First fit in the free ranges.
    fn take(&mut self, size: u32, align: u32) -> Option<u32> {
        if self.free.is_empty() && !self.created {
            self.free.insert(APU_BASE, u32::MAX);
        }
        self.created = true;
        let (start, end, apu) = self.free.iter().find_map(|(&start, &end)| {
            let apu = start.checked_next_multiple_of(align)?;
            (apu.checked_add(size)? <= end).then_some((start, end, apu))
        })?;
        self.free.remove(&start);
        if start < apu {
            self.free.insert(start, apu);
        }
        if apu + size < end {
            self.free.insert(apu + size, end);
        }
        Some(apu)
    }

    fn give_back(&mut self, mut start: u32, mut end: u32) {
        if let Some((&before, &before_end)) = self.free.range(..start).next_back()
            && before_end == start
        {
            self.free.remove(&before);
            start = before;
        }
        if let Some(after_end) = self.free.remove(&end) {
            end = after_end;
        }
        self.free.insert(start, end);
    }
}

/// Zeroed host memory and its device address.
fn heap_alloc(size: usize, align: usize, non_cached: bool) -> Option<(*mut u8, u32)> {
    let layout = Layout::from_size_align(size.max(1), align.max(16)).ok()?;
    let mut heap = lock(&HEAP);
    let apu = heap.take(u32::try_from(layout.size()).ok()?, align as u32)?;
    // SAFETY: non-zero size.
    let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
    if ptr.is_null() {
        heap.give_back(apu, apu + layout.size() as u32);
        return None;
    }
    let locked = lock_audio_pages(ptr, layout.size());
    heap.blocks
        .insert(ptr as usize, Block { size, apu, layout, non_cached, locked });
    heap.by_apu.insert(apu, ptr as usize);
    // The big ones are named in the log: they are the title's audio memory
    // given out of our allocator, which the memory line counts as ours.
    if size >= 32 << 20 {
        tracing::debug!(mb = size >> 20, at = ?ptr, "audio memory: given to the title from our allocator");
    }
    Some((ptr, apu))
}

fn heap_free(ptr: *mut u8) {
    let mut heap = lock(&HEAP);
    let Some(block) = heap.blocks.remove(&(ptr as usize)) else {
        return;
    };
    heap.by_apu.remove(&block.apu);
    heap.give_back(block.apu, block.apu + block.layout.size() as u32);
    drop(heap);
    if block.locked {
        unlock_audio_pages(ptr, block.layout.size());
    }
    // SAFETY: allocated by `heap_alloc` with this layout.
    unsafe { std::alloc::dealloc(ptr, block.layout) };
}

/// An opt-in `LARP_*` switch: set (`1`, `on`, `true`) means on; unset, `0`,
/// `off` or `false` means off.
fn env_switch_on(name: &str) -> bool {
    match std::env::var(name) {
        Ok(v) => {
            let v = v.trim();
            !v.is_empty()
                && v != "0"
                && !v.eq_ignore_ascii_case("off")
                && !v.eq_ignore_ascii_case("false")
        }
        Err(_) => false,
    }
}

/// Whether a `LARP_*` switch, given as the environment would return it, is on.
#[cfg(test)]
fn env_switch_on_value(var: Option<&str>) -> bool {
    match var {
        Some(v) => {
            let v = v.trim();
            !v.is_empty()
                && v != "0"
                && !v.eq_ignore_ascii_case("off")
                && !v.eq_ignore_ascii_case("false")
        }
        None => false,
    }
}

/// Whether APU heap blocks stay in the process's working set
/// (`LARP_AUDIO_LOCK=1`: yes). The title's XMA input and rings live on this
/// heap; when a long session has paged most of larp's committed memory out,
/// a burst of new voices (a camera move) waits on those pages and the mixer
/// misses its deadline, which is heard as crackle. Locking the heap keeps
/// those pages resident. Off until asked; at most 1 GiB is locked.
fn audio_lock() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| env_switch_on("LARP_AUDIO_LOCK"))
}

/// Locked APU heap bytes so far (`LARP_AUDIO_LOCK`).
static AUDIO_LOCKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const AUDIO_LOCK_CAP: usize = 1 << 30;

/// Holds a newly allocated APU heap block in the working set; false if the
/// switch is off, the cap is full, or Windows refused.
fn lock_audio_pages(ptr: *mut u8, size: usize) -> bool {
    if !audio_lock() || size == 0 {
        return false;
    }
    let held = AUDIO_LOCKED.load(std::sync::atomic::Ordering::Relaxed);
    if held.saturating_add(size) > AUDIO_LOCK_CAP {
        tracing::warn!(size, held, "audio heap block not locked: 1 GiB cap");
        return false;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Memory::VirtualLock;
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, GetProcessWorkingSetSize, SetProcessWorkingSetSize,
        };
        // Grow the working-set quota so VirtualLock can keep these pages.
        let process = unsafe { GetCurrentProcess() };
        let (mut min, mut max) = (0usize, 0usize);
        // SAFETY: this process, and two outputs for its working-set quota.
        let got = unsafe { GetProcessWorkingSetSize(process, &mut min, &mut max) } != 0;
        if got {
            let need = size.saturating_mul(2).max(64 << 20);
            let min = min.saturating_add(need);
            let max = max.max(min).saturating_add(need);
            // SAFETY: this process; the sizes are the current quota plus the block.
            unsafe { SetProcessWorkingSetSize(process, min, max) };
        }
        // SAFETY: a heap block we just allocated, of `size` bytes.
        let ok = unsafe { VirtualLock(ptr.cast(), size) } != 0;
        if ok {
            AUDIO_LOCKED.fetch_add(size, std::sync::atomic::Ordering::Relaxed);
            if size >= 1 << 20 {
                tracing::info!(
                    mb = size >> 20,
                    "audio heap kept in the working set (LARP_AUDIO_LOCK)"
                );
            }
        } else {
            tracing::warn!(size, "VirtualLock of an audio heap block was refused");
        }
        ok
    }
    #[cfg(not(windows))]
    {
        let _ = ptr;
        false
    }
}

fn unlock_audio_pages(ptr: *mut u8, size: usize) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Memory::VirtualUnlock;
        // SAFETY: a block `lock_audio_pages` held with VirtualLock.
        unsafe { VirtualUnlock(ptr.cast(), size) };
        AUDIO_LOCKED.fetch_sub(size, std::sync::atomic::Ordering::Relaxed);
    }
    #[cfg(not(windows))]
    {
        let _ = (ptr, size);
    }
}

/// Sizes the heap once, before anything is allocated from it. The console
/// reserves both parts up front; we allocate per block, so the sizes only
/// decide whether the call is valid.
// shortcut: the cached and non-cached sizes are not enforced as limits;
// enforce them if a title relies on running out.
pub extern "system" fn ApuCreateHeap(cached: u32, _non_cached: u32) -> HRESULT {
    const ALREADY_ALLOCATED: HRESULT = 0x8ACA_0001_u32 as i32;
    if cached == 0 {
        return E_INVALIDARG;
    }
    let mut heap = lock(&HEAP);
    if heap.created {
        return ALREADY_ALLOCATED;
    }
    heap.created = true;
    heap.sizes = [cached, _non_cached];
    heap.free.insert(APU_BASE, u32::MAX);
    S_OK
}

/// The host address of a device address, null outside the heap.
pub extern "system" fn ApuMapApuAddress(apu: u32) -> *mut c_void {
    heap_unmap(apu).map_or(std::ptr::null_mut(), |p| p.cast())
}

/// The device address of any byte of a heap block, 0 elsewhere.
fn heap_map(ptr: usize) -> u32 {
    let heap = lock(&HEAP);
    match heap.blocks.range(..=ptr).next_back() {
        Some((&start, block)) if ptr < start + block.size.max(1) => {
            block.apu + (ptr - start) as u32
        }
        _ => 0,
    }
}

/// The host address of a device address, if a heap block holds it.
fn heap_unmap(apu: u32) -> Option<*mut u8> {
    let heap = lock(&HEAP);
    let (&start, &host) = heap.by_apu.range(..=apu).next_back()?;
    let block = &heap.blocks[&host];
    (apu < start.saturating_add(block.size.max(1) as u32))
        .then(|| (host + (apu - start) as usize) as *mut u8)
}

fn heap_range_fits(size: usize, offset: usize, len: usize) -> bool {
    offset.checked_add(len).is_some_and(|end| end <= size)
}

/// `len` bytes of title memory at a device address, if one heap block holds
/// them all.
fn heap_bytes<'a>(apu: u32, len: usize) -> Option<&'a mut [u8]> {
    let heap = lock(&HEAP);
    let (&start, &host) = heap.by_apu.range(..=apu).next_back()?;
    let offset = (apu - start) as usize;
    heap_range_fits(heap.blocks[&host].size, offset, len)
        // SAFETY: inside a live heap block, which the title and the audio
        // hardware share like on the console.
        .then(|| unsafe { std::slice::from_raw_parts_mut((host + offset) as *mut u8, len) })
}

pub extern "system" fn ApuAlloc(
    out: *mut *mut c_void,
    apu: *mut u32,
    size: u32,
    align: u32,
    flags: u32,
) -> HRESULT {
    if out.is_null() || size == 0 || align < 4 || !align.is_power_of_two() {
        return E_INVALIDARG;
    }
    const NON_CACHED: u32 = 2;
    let Some((ptr, address)) = heap_alloc(size as usize, align as usize, flags & NON_CACHED != 0) else {
        return E_OUTOFMEMORY;
    };
    // SAFETY: checked non-null; optional out parameter checked below.
    unsafe {
        out.write(ptr.cast());
        if !apu.is_null() {
            apu.write(address);
        }
    }
    S_OK
}

/// `ApuHeapState`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ApuHeapState {
    pub bytes_free: u32,
    pub bytes_allocated: u32,
    pub bytes_lost: u32,
    pub largest_free_block: u32,
    pub allocations: u32,
}

/// `ApuHeapGetState(state out, APU_ALLOC_CACHED or _NONCACHED)`: what the
/// title allocated from that heap; free is what is left of the size it
/// created the heap with (nothing for a heap made by the first
/// allocation), lost what blocks were rounded up by.
// shortcut: blocks are separate host allocations, so the free space is one
// block, as large as all of it.
pub extern "system" fn ApuHeapGetState(state: *mut ApuHeapState, flags: u32) -> HRESULT {
    const NOT_ALLOCATED: HRESULT = 0x8ACA_0002_u32 as i32;
    let non_cached = match flags {
        1 => false,
        2 => true,
        _ => return E_INVALIDARG,
    };
    if state.is_null() {
        return E_INVALIDARG;
    }
    let heap = lock(&HEAP);
    if !heap.created {
        return NOT_ALLOCATED;
    }
    let mut s = ApuHeapState::default();
    let mut used = 0u64;
    for block in heap.blocks.values().filter(|b| b.non_cached == non_cached) {
        s.allocations += 1;
        s.bytes_allocated = s.bytes_allocated.saturating_add(block.size as u32);
        s.bytes_lost = s.bytes_lost.saturating_add((block.layout.size() - block.size) as u32);
        used += block.layout.size() as u64;
    }
    s.bytes_free = u64::from(heap.sizes[usize::from(non_cached)]).saturating_sub(used) as u32;
    s.largest_free_block = s.bytes_free;
    // SAFETY: checked non-null.
    unsafe { state.write(s) };
    S_OK
}

pub extern "system" fn ApuFree(ptr: *mut c_void) {
    heap_free(ptr.cast());
}

pub extern "system" fn ApuMapVirtualAddress(ptr: *const c_void) -> u32 {
    heap_map(ptr as usize)
}

pub extern "system" fn ApuIsVirtualAddressValid(ptr: *const c_void, align: u32) -> bool {
    let apu = heap_map(ptr as usize);
    apu != 0 && (align == 0 || apu.is_multiple_of(align))
}

// SHAPE context arrays.

/// Six counts (rate conversion, EQ/compression, filter/volume, DMA, XMA,
/// PCM), then the six arrays and their device addresses.
#[repr(C, packed)]
pub struct ShapeContexts {
    counts: [u32; 6],
    arrays: [*mut c_void; 6],
    apu: [u32; 6],
}

/// Bytes per context: rate conversion, DMA and XMA as fmod clears them;
/// the others (not seen yet) get a generous upper bound.
const CONTEXT_BYTES: [usize; 6] = [32, 256, 256, 16, 64, 256];

static CONTEXTS: Mutex<Option<[usize; 6]>> = Mutex::new(None);

pub extern "system" fn AcpHalAllocateShapeContexts(contexts: *mut ShapeContexts) -> HRESULT {
    if contexts.is_null() {
        return E_INVALIDARG;
    }
    let mut allocated = lock(&CONTEXTS);
    if allocated.is_some() {
        return E_FAIL;
    }
    // SAFETY: the title passes its request; packed fields are copied out.
    let counts = unsafe { std::ptr::addr_of!((*contexts).counts).read_unaligned() };
    let mut arrays: [*mut c_void; 6] = [std::ptr::null_mut(); 6];
    let mut addresses = [0u32; 6];
    for i in 0..6 {
        if counts[i] == 0 {
            continue;
        }
        let Some((ptr, apu)) = heap_alloc(counts[i] as usize * CONTEXT_BYTES[i], 256, false) else {
            arrays.iter().for_each(|&p| heap_free(p.cast()));
            return E_OUTOFMEMORY;
        };
        (arrays[i], addresses[i]) = (ptr.cast(), apu);
    }
    // SAFETY: as above.
    unsafe {
        std::ptr::addr_of_mut!((*contexts).arrays).write_unaligned(arrays);
        std::ptr::addr_of_mut!((*contexts).apu).write_unaligned(addresses);
    }
    *allocated = Some(arrays.map(|p| p as usize));
    let mut xma = XMA.write().unwrap_or_else(|e| e.into_inner());
    xma.array = arrays[4] as usize;
    xma.slots = (0..counts[4]).map(|_| Slot { voice: Mutex::new(None), ring: Mutex::new(Taken::default()) }).collect();
    drop(xma);
    if apu_retain_on() {
        // Reserve pool room for the contexts, but allocate no sample
        // buffers: unused contexts cost only the pool metadata, and a
        // voice's first use allocates (outside the pool lock).
        let pool = BufferPool::new(counts[4] as usize);
        let previous = std::mem::replace(&mut *lock(&BUFFERS), pool);
        drop(previous);
    } else {
        // Every voice's buffers, made now rather than as the voices play.
        let mut spare = lock(&BUFFERS);
        spare.free.reserve(counts[4] as usize);
        while spare.free.len() < counts[4] as usize {
            spare.free.push(new_buffers());
        }
    }
    S_OK
}

pub extern "system" fn AcpHalReleaseShapeContexts() -> HRESULT {
    match lock(&CONTEXTS).take() {
        Some(arrays) => {
            *XMA.write().unwrap_or_else(|e| e.into_inner()) = Xma::EMPTY;
            lock(&CARRIES).kept.clear();
            if apu_retain_on() {
                // The retained sample buffers belong to these contexts:
                // drop them (and the bound) with the contexts, outside
                // the pool lock. Decoder carries are kept separately
                // above and cleared the same way.
                let previous = std::mem::take(&mut *lock(&BUFFERS));
                drop(previous);
            }
            arrays.iter().for_each(|&p| heap_free(p as *mut u8));
            S_OK
        }
        None => E_FAIL,
    }
}

// The XMA decoder.
//
// An XMA context (16 words in the shared context array) names up to two
// input buffers of 2 KiB packets, a ring of 256-byte output blocks the
// hardware fills with 16-bit PCM, and the read offset the title advances
// by command. Words and bit fields, as titles write them:
// 0: input 0 size in packets (0-11), loop count (12-19, 255 forever),
//    valid inputs (20-21), output size in blocks (22-26), write block
//    (27-31, hardware);
// 1: input 1 size (0-11), loop end subframe (12-13), loop start subframes
//    to skip (17-19), subframes to skip at the start (24-26), sample rate
//    (27-28: 24, 32, 44.1, 48 kHz), stereo (29), output writable (31);
// 2: read position in bits (0-25), error status (26-30), error (31);
// 3: loop start in bits (0-25); 4: loop end in bits (0-25), current input
//    (31); 5, 6: input addresses; 7: output address; 8: overlap buffer;
//    9: read block (0-4).
// Titles read back only the write block, "writable" and the read block,
// and take whatever lies between read and write.
//
// The overlap buffer (word 8) is how one voice's consecutive contexts go
// on from each other: the title copies it from one to the next. A context
// with one keeps what its decoder carries when its input runs out, instead
// of flushing it into the output; a context enabled with one written so
// goes on from it, so the seam is not decoded from a cold state.
//
// The title sizes the buffer for the hardware's own state, which need not
// hold our decoder's carry (half a frame per channel, about 1 KiB stereo):
// writing it all could run past the buffer into the title's memory, or not
// fit the buffer's heap block and be lost. So the carry itself stays with
// us, and the buffer holds only a small marker naming it
// (`CARRY_MARK_BYTES`): whether the title passes the buffer's address on or
// copies its bytes, the marker reaches the next context.
// shortcut: a voice that ends on a context with an overlap buffer loses
// its last half frame (5 ms at 48 kHz), which the next context would have
// added to.
//
// Locks. The title sends its commands from its time-critical mixer thread,
// and on the console none of them waits for the decoder, which is
// hardware. Here the decoder is a thread of ordinary priority, and a lock
// it holds while it is preempted holds the mixer for as long (a waiter's
// priority is not passed on to the holder). So a context has two locks,
// each held over no more than it guards:
// - `ring`, over the ring's words that both sides write: the read block
//   and "writable" (set) by the read command, the write block and
//   "writable" (cleared) by the decoder. The decoder takes it once a
//   block, when the block's samples are in place, for those words alone.
//   A read command takes no other lock, so it never waits for decoding.
// - `voice`, over the decoding state. The decoder holds it for one output
//   block and then goes on to the next context (`Xma::pump`), so enabling
//   or disabling a context waits for one block's decoding at most, and
//   when many rings are empty at once (after a load) every voice has its
//   first block before any has its second.
// Where both are held, `voice` is taken first. The write block, and
// "writable" cleared, move only under both: the decoder's pass, or a read
// command that found `voice` free (`LARP_AUDIO_BUFFER_MS` below).
//
// Keeping the rings full (ported from DropItLikeItsHot, where it fixed the
// crackling at low frame rates). The title mixes a 5.3 ms block at a time
// and takes what its rings hold; a ring not refilled in time is a voice
// that drops out for a block, heard as a crackle. At 15-30 fps with long
// hitches every core is busy, and a decoder of ordinary priority is set
// aside. The switches, read once:
// - `LARP_AUDIO_PRIORITY` (on; `=0` off): the decoding thread runs time
//   critical and joins the "Pro Audio" multimedia class (MMCSS), as the
//   host's own audio threads do.
// - `LARP_AUDIO_BUFFER_MS=<ms>` (60; `0` off; at most 500): each voice
//   keeps this much PCM decoded ahead of its ring, and a read command
//   refills the ring from it at once on the title's thread (copies only;
//   when the decoder holds the voice, the read command does not wait).
//   The context's input words move that much earlier than its output, as
//   on hardware with a deeper ring.
// - `LARP_XMA_HOLD_MS=<ms>` (50; `0` off; at most 1000): when both inputs
//   run dry, wait this long for the title to refill one before the tail
//   goes out padded and the decoder restarts cold. The error status is set
//   at once either way.
// - `LARP_XMA_REFILL` (on; `=0` off): a voice whose input ran out goes on
//   when the title makes an input valid again while the context stays
//   enabled, from a cold decoder; off, it stays silent until re-enabled.

use larp_formats::xma;

struct Tuning {
    priority: bool,
    /// `LARP_AUDIO_MMCSS` ([`title_audio_work`]).
    mmcss: bool,
    lead_ms: u32,
    hold_ms: u32,
    refill: bool,
    block_copy: bool,
    /// `LARP_AUDIO_GAIN`; `None` at 1 (samples untouched).
    gain: Option<f32>,
    reverb: bool,
}

/// A switch that is on unless set to `0`.
fn on_unless_0(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

/// A switch that is on unless set to `0` or `off`.
fn on_unless_off(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0" && !v.trim().eq_ignore_ascii_case("off"))
}

/// `LARP_AUDIO_GAIN`'s value: 1 when unset or not a number, else within 0.25..=4.
fn parse_gain(value: Option<&str>) -> f32 {
    value
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|g| g.is_finite())
        .map_or(1.0, |g| g.clamp(0.25, 4.0))
}

/// `x` (full scale 1) times `gain`; past 0.75 of full scale the result bends
/// smoothly toward full scale (tanh, slope 1 at the bend), never past it.
pub(crate) fn apply_gain(x: f32, gain: f32) -> f32 {
    const KNEE: f32 = 0.75;
    let y = x * gain;
    let a = y.abs();
    if a <= KNEE {
        return y;
    }
    (KNEE + (1.0 - KNEE) * ((a - KNEE) / (1.0 - KNEE)).tanh()).copysign(y)
}

/// `LARP_AUDIO_GAIN`, `None` when it leaves the samples as they are.
pub(crate) fn output_gain() -> Option<f32> {
    tuning().gain
}

/// `LARP_AUDIO_REVERB`: false when the title's reverb is turned off.
pub(crate) fn reverb() -> bool {
    tuning().reverb
}

/// Milliseconds from a switch: `default` when unset or not a number, at most `max`.
fn parse_ms(value: Option<&str>, default: u32, max: u32) -> u32 {
    value.and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(default).min(max)
}

fn tuning() -> &'static Tuning {
    static TUNING: OnceLock<Tuning> = OnceLock::new();
    TUNING.get_or_init(|| {
        let var = |name: &str| std::env::var(name).ok();
        let tuning = Tuning {
            priority: on_unless_0(var("LARP_AUDIO_PRIORITY").as_deref()),
            mmcss: on_unless_off(var("LARP_AUDIO_MMCSS").as_deref()),
            lead_ms: parse_ms(var("LARP_AUDIO_BUFFER_MS").as_deref(), 60, 500),
            hold_ms: parse_ms(var("LARP_XMA_HOLD_MS").as_deref(), 50, 1000),
            refill: on_unless_0(var("LARP_XMA_REFILL").as_deref()),
            block_copy: on_unless_off(var("LARP_XMA_BLOCK_COPY").as_deref()),
            gain: Some(parse_gain(var("LARP_AUDIO_GAIN").as_deref())).filter(|&g| g != 1.0),
            reverb: on_unless_0(var("LARP_AUDIO_REVERB").as_deref()),
        };
        tracing::info!(
            priority = tuning.priority,
            mmcss = tuning.mmcss,
            buffer_ms = tuning.lead_ms,
            hold_ms = tuning.hold_ms,
            refill = tuning.refill,
            block_copy = tuning.block_copy,
            gain = tuning.gain.unwrap_or(1.0),
            reverb = tuning.reverb,
            "audio switches (LARP_AUDIO_PRIORITY, LARP_AUDIO_MMCSS, LARP_AUDIO_BUFFER_MS, LARP_XMA_HOLD_MS, LARP_XMA_REFILL, \
             LARP_XMA_BLOCK_COPY, LARP_AUDIO_GAIN, LARP_AUDIO_REVERB)"
        );
        tuning
    })
}

/// Raises the calling thread for audio (`LARP_AUDIO_PRIORITY`): time
/// critical, then the "Pro Audio" multimedia class. What took effect.
#[cfg(windows)]
fn raise_for_audio() -> &'static str {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
    // SAFETY: a setting of the calling thread.
    let critical = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) != 0 };
    match (pro_audio(), critical) {
        (true, _) => "Pro Audio (MMCSS)",
        (false, true) => "time critical (MMCSS refused)",
        (false, false) => "normal (raising refused)",
    }
}

#[cfg(not(windows))]
fn raise_for_audio() -> &'static str {
    "normal"
}

/// The calling thread joins the "Pro Audio" multimedia class (MMCSS): whether it did.
#[cfg(windows)]
fn pro_audio() -> bool {
    use windows_sys::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
    let name: Vec<u16> = "Pro Audio".encode_utf16().chain([0]).collect();
    let mut index = 0u32;
    // SAFETY: a setting of the calling thread; `name` is NUL-terminated and
    // outlives the call. The class handle lives as long as the thread.
    unsafe { !AvSetMmThreadCharacteristicsW(name.as_ptr(), &mut index).is_null() }
}

#[cfg(not(windows))]
fn pro_audio() -> bool {
    false
}

/// Called where the title's audio threads do audio-rate work in our code (an
/// Opus packet, a DSP command, an XMA read command: each has a block to fill
/// every few ms). A thread's first call: unless it is one of the frame
/// threads (`placement::frame_thread_now`: main, render, recording, submit,
/// the job pools, where `LARP_RECORD_SIDE` sorts them), it joins "Pro Audio"
/// (MMCSS), as our XMA decoder does, so busy game threads and frame
/// generation's presenting never set its mixing aside (heard as split-second
/// dropouts); `LARP_AUDIO_MMCSS=0` leaves it as the title set it.
/// (DILIH larp-dilih 1.3; its per-gap counting and minute line are not in this port.)
pub(crate) fn title_audio_work() {
    thread_local! {
        static SEEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if tuning().mmcss && !SEEN.replace(true) && !super::placement::frame_thread_now() {
        join_title_audio();
    }
}

/// [`title_audio_work`]'s first call on a title audio thread.
fn join_title_audio() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static TRIED: AtomicU32 = AtomicU32::new(0);
    // shortcut: at most 8 threads join (the title has 3 audio threads); sort by entry if more ever call.
    if TRIED.fetch_add(1, Relaxed) >= 8 {
        return;
    }
    let joined = pro_audio();
    #[cfg(windows)]
    // SAFETY: a plain query of the calling thread.
    let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    #[cfg(not(windows))]
    let thread = 0u32;
    tracing::info!(thread, joined, "a title audio thread joins the Pro Audio multimedia class (LARP_AUDIO_MMCSS)");
}

const ENABLE_XMA: u32 = 5;
const ENABLE_XMAS: u32 = 6;
const DISABLE_XMA: u32 = 7;
const DISABLE_XMAS: u32 = 8;
const ADVANCE_XMA_READ: u32 = 18;

const BLOCK_BYTES: usize = 256;
const SAMPLES_PER_BLOCK: usize = BLOCK_BYTES / 2;
/// Error status: the input ran out.
const INPUT_INVALID: u32 = 4;

/// The overlap buffer's layout: a tag, the channel count, a byte unused,
/// each of two channels' last block length, then half a frame per channel,
/// interleaved.
/// The marker in an overlap buffer: a tag, the channel count, three bytes
/// unused, then the key of the carry we keep for it.
const CARRY_TAG: [u8; 4] = *b"VXO2";
const CARRY_MARK_BYTES: usize = 16;
/// Carries kept at most; past this the oldest go (a voice that never went
/// on from its buffer).
const CARRIES_KEPT: usize = 1024;

/// The carries named by overlap-buffer markers, by key; keys only grow, so
/// the first is the oldest.
struct Carries {
    next: u64,
    kept: BTreeMap<u64, xma::Carry>,
}

static CARRIES: Mutex<Carries> = Mutex::new(Carries { next: 1, kept: BTreeMap::new() });

/// The key a marker names, if `bytes` hold one for `channels`.
fn carry_mark(bytes: &[u8], channels: usize) -> Option<u64> {
    (bytes[..4] == CARRY_TAG && usize::from(bytes[4]) == channels)
        .then(|| u64::from_le_bytes(bytes[8..16].try_into().unwrap()))
}

/// Keeps what `decoder` carries in the context's overlap buffer: whether
/// it was kept (there is a buffer, and its heap block holds all of it).
fn save_carry(context: ContextWords, decoder: &xma::Decoder) -> bool {
    let address = context.get(8);
    let channels = decoder.channels();
    if address == 0 {
        return false;
    }
    let Some(out) = heap_bytes(address, CARRY_MARK_BYTES) else {
        return false;
    };
    let mut carries = lock(&CARRIES);
    // A marker already there names a carry nobody went on from: replaced.
    if let Some(old) = carry_mark(out, channels) {
        carries.kept.remove(&old);
    }
    let key = carries.next;
    carries.next += 1;
    carries.kept.insert(key, decoder.carry());
    while carries.kept.len() > CARRIES_KEPT {
        carries.kept.pop_first();
    }
    out[..4].copy_from_slice(&CARRY_TAG);
    out[4] = channels as u8;
    out[5..8].fill(0);
    out[8..16].copy_from_slice(&key.to_le_bytes());
    true
}

/// A decoder that goes on from what the context's overlap buffer holds, if
/// a context of the same channels kept it there; the tag is cleared, so a
/// buffer is gone on from once.
fn resume_carry(context: ContextWords, channels: usize, rate: u32) -> Option<xma::Decoder> {
    let address = context.get(8);
    if address == 0 {
        return None;
    }
    let bytes = heap_bytes(address, CARRY_MARK_BYTES)?;
    let key = carry_mark(bytes, channels)?;
    bytes[..4].fill(0);
    let carry = lock(&CARRIES).kept.remove(&key)?;
    let mut decoder = xma::Decoder::new(channels, rate);
    decoder.resume(&carry).then_some(decoder)
}

/// The sample buffers of disabled voices, for the next ones enabled.
/// Voices are enabled and disabled by the title's audio thread and fed by
/// the decoder's, both on a deadline: neither allocates or frees for a
/// voice once there are buffers (the process heap's lock is every
/// thread's, and a long session makes it slow to get; see `apu`'s
/// `State`).
type VoiceBuffers = (VecDeque<i16>, Vec<i16>);

fn new_buffers() -> VoiceBuffers {
    (VecDeque::with_capacity(2 * VOICE_SAMPLES), Vec::with_capacity(2 * xma::FRAME_SAMPLES))
}

/// Room for a frame and a block on their way out, per channel.
const VOICE_SAMPLES: usize = 2 * (xma::FRAME_SAMPLES + SAMPLES_PER_BLOCK);

/// Reusable sample storage for disabled voices. With 'LARP_APU_RETAIN'
/// on (from larpcity PR #1955) it is sized once with the context array
/// (`limit`, metadata only: no sample buffers are allocated for unused
/// contexts) and cleared when the contexts are released. Off keeps the
/// old shape on the same fields: room made eagerly with the context
/// array, voices kept while there is capacity, across releases. Decoder
/// overlap history lives separately in `CARRIES`, never here.
#[derive(Default)]
struct BufferPool {
    free: Vec<VoiceBuffers>,
    limit: usize,
}

impl BufferPool {
    fn new(limit: usize) -> Self {
        Self { free: Vec::with_capacity(limit), limit }
    }

    fn put(&mut self, buffers: VoiceBuffers) -> Option<VoiceBuffers> {
        if self.free.len() == self.limit {
            Some(buffers)
        } else {
            self.free.push(buffers);
            None
        }
    }
}

static BUFFERS: Mutex<BufferPool> = Mutex::new(BufferPool { free: Vec::new(), limit: 0 });

fn take_buffers() -> VoiceBuffers {
    let buffers = lock(&BUFFERS).free.pop();
    // First use allocates outside the pool lock; later activations reuse.
    buffers.unwrap_or_else(new_buffers)
}

fn give_buffers(mut pcm: VecDeque<i16>, mut frame: Vec<i16>) {
    pcm.clear();
    frame.clear();
    if apu_retain_on() {
        let excess = lock(&BUFFERS).put((pcm, frame));
        // Excess buffers are freed outside the pool lock.
        drop(excess);
    } else {
        let mut spare = lock(&BUFFERS);
        // (Room for every voice was made with the context array.)
        if spare.free.len() < spare.free.capacity() {
            spare.free.push((pcm, frame));
        } else {
            drop(spare);
            drop((pcm, frame));
        }
    }
}

struct Voice {
    decoder: Option<xma::Decoder>,
    pcm: VecDeque<i16>,
    /// The frame being decoded, kept so decoding does not allocate.
    frame: Vec<i16>,
    /// Samples per channel still to drop (start or loop subframe skips).
    skip: usize,
    ended: bool,
    /// What the decoder carries went to the overlap buffer (word 8), so the
    /// overlap tail is not played here but goes on in the next context.
    carried: bool,
    /// Both inputs ran out at this time and the tail is held back (`LARP_XMA_HOLD_MS`).
    dry_since: Option<Instant>,
    trace: Trace,
}

/// What a voice did, for the debug log when it is disabled.
struct Trace {
    since: Instant,
    /// Samples per channel written to the ring.
    produced: usize,
    frames: u32,
    bad_frames: u32,
    /// The loudest sample written.
    peak: i16,
    /// Milliseconds after enabling when the input ran out.
    ended_ms: Option<u128>,
    /// TEMPORARY (phone audio): the stall line was written for this voice.
    stall_said: bool,
}

/// What the title took from a context's ring since it was enabled, for
/// the debug log: blocks (command 18), how often, and how often less than
/// the whole ring.
#[derive(Clone, Copy, Default)]
struct Taken {
    blocks: usize,
    takes: u32,
    partial_takes: u32,
}

/// A context's state on our side, under its two locks (the text above).
struct Slot {
    /// `Some` while the context is enabled.
    voice: Mutex<Option<Voice>>,
    /// Held over every write of the ring's shared words.
    ring: Mutex<Taken>,
}

struct Xma {
    /// Host address of the context array.
    array: usize,
    /// One entry per context.
    slots: Vec<Slot>,
}

impl Xma {
    const EMPTY: Xma = Xma {
        array: 0,
        slots: Vec::new(),
    };
}

/// `m`'s guard for a command of the title's; a diagnostics build keeps the
/// longest wait for one (the report's line).
fn lock_for_command<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    #[cfg(feature = "diagnostics")]
    let at = Instant::now();
    let guard = lock(m);
    #[cfg(feature = "diagnostics")]
    count::WAIT_US.fetch_max(at.elapsed().as_micros() as u64, Ordering::Relaxed);
    guard
}

/// Counts for the diagnostics report's line.
#[cfg(feature = "diagnostics")]
mod count {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    pub(super) static ENABLES: AtomicU64 = AtomicU64::new(0);
    pub(super) static DISABLES: AtomicU64 = AtomicU64::new(0);
    pub(super) static READS: AtomicU64 = AtomicU64::new(0);
    /// Read commands that left a ring empty while its context had input.
    pub(super) static DRAINED: AtomicU64 = AtomicU64::new(0);
    /// The longest wait of a command for a context's lock.
    pub(super) static WAIT_US: AtomicU64 = AtomicU64::new(0);
    /// The decoder's longest pass, and its longest rest between two passes
    /// after one that found contexts enabled.
    pub(super) static PASS_US: AtomicU64 = AtomicU64::new(0);
    pub(super) static REST_US: AtomicU64 = AtomicU64::new(0);
    /// Contexts enabled at the decoder's last pass.
    pub(super) static ACTIVE: AtomicU64 = AtomicU64::new(0);

    /// The report's line (`larp_gpu::on_report`); none while no context is
    /// enabled and no command came.
    pub(super) fn report() {
        let [enables, disables, reads, drained, wait, pass, rest] =
            [&ENABLES, &DISABLES, &READS, &DRAINED, &WAIT_US, &PASS_US, &REST_US].map(|n| n.swap(0, Relaxed));
        let active = ACTIVE.load(Relaxed);
        if active + enables + disables + reads == 0 {
            return;
        }
        tracing::debug!(
            "XMA since the last line: {active} contexts enabled at the decoder's last pass; the title's commands: \
             {enables} enables, {disables} disables, {reads} reads, the longest wait of one for a context's lock \
             {wait} us; {drained} reads left a ring empty whose context had input (the title took all that was \
             decoded); the decoder's longest pass {pass} us, its longest rest between passes with contexts enabled \
             {rest} us (2000 asked)"
        );
    }
}

/// Read commands that left a ring empty while its context had input: the title took all that
/// was decoded, which it hears as a crackle. Always counted; the decoder's thread says it.
static DRAINED: AtomicU64 = AtomicU64::new(0);

/// Written only when the context arrays are allocated or released.
static XMA: RwLock<Xma> = RwLock::new(Xma::EMPTY);

fn xma() -> RwLockReadGuard<'static, Xma> {
    XMA.read().unwrap_or_else(|e| e.into_inner())
}

/// A context's words in title memory.
#[derive(Clone, Copy)]
struct Context(*mut u32);

impl Context {
    fn get(self, word: usize) -> u32 {
        // SAFETY: inside the context array; the title reads and writes it
        // concurrently, like the hardware's.
        unsafe { self.0.add(word).read_volatile() }
    }

    fn set(self, word: usize, value: u32) {
        // SAFETY: as above.
        unsafe { self.0.add(word).write_volatile(value) }
    }

    fn field(self, word: usize, shift: u32, bits: u32) -> u32 {
        (self.get(word) >> shift) & ((1 << bits) - 1)
    }

    fn set_field(self, word: usize, shift: u32, bits: u32, value: u32) {
        let mask = ((1u32 << bits) - 1) << shift;
        self.set(word, (self.get(word) & !mask) | ((value << shift) & mask));
    }

    /// The caller holds this slot's ring lock. Copying all words here also
    /// makes diagnostic reads use the same synchronization protocol.
    fn snapshot(self, _ring: &MutexGuard<'_, Taken>) -> ContextWords {
        ContextWords(std::array::from_fn(|word| self.get(word)))
    }
}

/// A worker's private view of the shared words, captured under `ring`.
/// Different fields in a word are still the same memory location: the
/// title's writable-bit update and a decoder's format read of word 1 race
/// unless both take the same lock.
#[derive(Clone, Copy)]
struct ContextWords([u32; 16]);

impl ContextWords {
    fn get(&self, word: usize) -> u32 {
        self.0[word]
    }

    fn field(&self, word: usize, shift: u32, bits: u32) -> u32 {
        (self.get(word) >> shift) & ((1 << bits) - 1)
    }

    fn set_field(&mut self, word: usize, shift: u32, bits: u32, value: u32) {
        let mask = ((1u32 << bits) - 1) << shift;
        self.0[word] = (self.get(word) & !mask) | ((value << shift) & mask);
    }

    fn channels(&self) -> usize {
        1 + self.field(1, 29, 1) as usize
    }

    fn rate(&self) -> u32 {
        const RATES: [u32; 4] = [24_000, 32_000, 44_100, 48_000];
        RATES[self.field(1, 27, 2) as usize]
    }
}

/// Decoding from a private snapshot of the context's words, without holding
/// `ring` over the decoding. Changes to the cursor and error state are
/// applied at once, but only their bit fields are merged into the live
/// words under the short ring lock: a whole stale snapshot is never written
/// back over the title's updates.
struct DecoderContext<'a> {
    live: Context,
    words: ContextWords,
    ring: &'a Mutex<Taken>,
}

impl<'a> DecoderContext<'a> {
    fn new(live: Context, ring: &'a Mutex<Taken>) -> Self {
        let words = live.snapshot(&lock(ring));
        Self { live, words, ring }
    }

    fn get(&self, word: usize) -> u32 {
        self.words.get(word)
    }

    fn field(&self, word: usize, shift: u32, bits: u32) -> u32 {
        self.words.field(word, shift, bits)
    }

    fn channels(&self) -> usize {
        self.words.channels()
    }

    fn rate(&self) -> u32 {
        self.words.rate()
    }

    fn words(&self) -> &ContextWords {
        &self.words
    }

    fn set_field(&mut self, word: usize, shift: u32, bits: u32, value: u32) {
        self.words.set_field(word, shift, bits, value);
        let _ring = lock(self.ring);
        // Words 0 and 1 are shared too: the title reads the ring size of
        // word 0 while decoding changes its input-valid bits or loop count,
        // and "writable" of word 1 while decoding clears it.
        self.live.set_field(word, shift, bits, value);
    }
}

impl Xma {
    fn context(&self, index: u32) -> Option<Context> {
        ((index as usize) < self.slots.len() && self.array != 0)
            .then(|| Context((self.array + index as usize * 64) as *mut u32))
    }

    fn enable(&self, index: u32) {
        let Some(context) = self.context(index) else {
            return;
        };
        let slot = &self.slots[index as usize];
        let mut voice = lock_for_command(&slot.voice);
        // The words this voice starts from are taken under the ring lock,
        // with the error status cleared (both sides write word 2) and the
        // ring's counts starting over.
        let words = {
            let mut ring = lock(&slot.ring);
            context.set_field(2, 26, 6, 0);
            *ring = Taken::default();
            context.snapshot(&ring)
        };
        tracing::trace!(
            index,
            words = ?words.0[..10].iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>(),
            "XMA voice: enabled"
        );
        // (A voice enabled again without being disabled gives its own.)
        let (pcm, frame) = match voice.take() {
            Some(old) => {
                let (mut pcm, mut frame) = (old.pcm, old.frame);
                pcm.clear();
                frame.clear();
                (pcm, frame)
            }
            None => take_buffers(),
        };
        // Going on from the context before it, if that one kept its carry.
        let decoder = resume_carry(words, words.channels(), words.rate());
        if decoder.is_some() {
            tracing::debug!(index, "XMA voice: goes on from its overlap buffer");
        }
        *voice = Some(Voice {
            decoder,
            pcm,
            frame,
            skip: words.field(1, 24, 3) as usize * xma::SUBFRAME_SAMPLES,
            ended: false,
            carried: false,
            dry_since: None,
            trace: Trace {
                since: Instant::now(),
                produced: 0,
                frames: 0,
                bad_frames: 0,
                peak: 0,
                ended_ms: None,
                stall_said: false,
            },
        });
        drop(voice);
        #[cfg(feature = "diagnostics")]
        count::ENABLES.fetch_add(1, Ordering::Relaxed);
        wake_decoder();
    }

    fn disable(&self, index: u32) {
        let Some(context) = self.context(index) else {
            return;
        };
        let slot = &self.slots[index as usize];
        let (voice, taken, words) = {
            let mut voice = lock_for_command(&slot.voice);
            let ring = lock(&slot.ring);
            (voice.take(), *ring, context.snapshot(&ring))
        };
        #[cfg(feature = "diagnostics")]
        count::DISABLES.fetch_add(1, Ordering::Relaxed);
        let Some(voice) = voice else {
            return;
        };
        let t = &voice.trace;
        // TEMPORARY (phone audio): a voice that decoded bad frames or wrote nothing but zeros.
        {
            static SAID: AtomicU32 = AtomicU32::new(0);
            if (t.bad_frames > 0 || t.peak == 0) && SAID.fetch_add(1, Ordering::Relaxed) < 200 {
                tracing::debug!(
                    index,
                    ms = t.since.elapsed().as_millis(),
                    produced = t.produced,
                    frames = t.frames,
                    bad_frames = t.bad_frames,
                    peak = t.peak,
                    input_ended_ms = ?t.ended_ms,
                    "XMA voice: disabled with bad frames or no sound"
                );
            }
        }
        tracing::trace!(
            index,
            ms = t.since.elapsed().as_millis(),
            produced = t.produced,
            taken = taken.blocks * SAMPLES_PER_BLOCK / words.channels(),
            takes = taken.takes,
            partial_takes = taken.partial_takes,
            frames = t.frames,
            bad_frames = t.bad_frames,
            peak = t.peak,
            input_ended_ms = ?t.ended_ms,
            read_bit = words.field(2, 0, 26),
            input_bits = words.field(0, 0, 12) * xma::PACKET_BYTES as u32 * 8,
            "XMA voice: disabled"
        );
        give_buffers(voice.pcm, voice.frame);
    }

    /// Moves the title's read block on, which frees output space.
    fn advance_read(&self, index: u32, blocks: u32) {
        let Some(context) = self.context(index) else {
            return;
        };
        // The decoder writes "writable" too, and its write block against
        // this read block.
        let slot = &self.slots[index as usize];
        let mut taken = lock_for_command(&slot.ring);
        let size = context.field(0, 22, 5).max(1);
        // The count is the title's: reduced first, so the sum stays small.
        let read = (context.field(9, 0, 5) + blocks % size) % size;
        context.set_field(9, 0, 5, read);
        if blocks > 0 {
            context.set_field(1, 31, 1, 1);
            // `LARP_AUDIO_BUFFER_MS`: the freed blocks come back at once from
            // what is decoded ahead, unless the decoder holds the voice.
            if tuning().lead_ms > 0
                && let Ok(mut voice) = slot.voice.try_lock()
                && let Some(voice) = &mut *voice
            {
                // The words come from the live context, under the ring lock
                // held here; the decoder's updates of them take the same lock.
                loop {
                    let words = context.snapshot(&taken);
                    let size = words.field(0, 22, 5);
                    let write = words.field(0, 27, 5) % size.max(1);
                    let Some(next) = fill_block(voice, &words, write) else {
                        break;
                    };
                    publish_locked(context, size, next);
                }
            }
        }
        taken.blocks += blocks as usize;
        taken.takes += 1;
        taken.partial_takes += u32::from(blocks < size);
        // Empty (writable, and the write block at the read block) before the input ran out.
        if blocks > 0
            && context.field(1, 31, 1) == 1
            && context.field(0, 27, 5) == read
            && context.field(2, 31, 1) == 0
        {
            DRAINED.fetch_add(1, Ordering::Relaxed);
            #[cfg(feature = "diagnostics")]
            count::DRAINED.fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(feature = "diagnostics")]
        count::READS.fetch_add(1, Ordering::Relaxed);
        drop(taken);
        wake_decoder();
    }

    /// Fills every enabled context's output as far as it has room, going
    /// round the contexts a block at a time (the locks' text above).
    /// `busy` is the caller's list, kept between calls for its memory.
    /// Returns how many contexts are enabled.
    fn pump(&self, busy: &mut Vec<u32>) -> u32 {
        let start = Instant::now();
        busy.clear();
        busy.extend(0..self.slots.len() as u32);
        let mut active = 0;
        let mut first = true;
        let lead_ms = tuning().lead_ms;
        // Each round keeps the contexts it wrote a block or decoded ahead for;
        // 64 rounds cover the deepest ring (31 blocks) and the longest lead.
        for _ in 0..64 {
            if busy.is_empty() {
                break;
            }
            busy.retain(|&index| {
                let Some(context) = self.context(index) else {
                    return false;
                };
                let slot = &self.slots[index as usize];
                let mut voice = lock(&slot.voice);
                let Some(voice) = &mut *voice else {
                    return false;
                };
                active += u32::from(first);
                step(index, context, voice, &slot.ring, lead_ms)
            });
            first = false;
        }
        let took = start.elapsed();
        if took.as_millis() >= 4 {
            tracing::debug!(active, ms = took.as_millis(), "XMA decoding: a slow pass");
        }
        #[cfg(feature = "diagnostics")]
        {
            count::PASS_US.fetch_max(took.as_micros() as u64, Ordering::Relaxed);
            count::ACTIVE.store(u64::from(active), Ordering::Relaxed);
        }
        active
    }
}

/// Decodes ahead (`lead_ms`, a few frames a turn) and writes one output
/// block of an enabled context whose ring has room; false when it did
/// neither (the ring full and enough ahead, the input used up, or nothing
/// decoded this time).
fn step(index: u32, context: Context, voice: &mut Voice, ring: &Mutex<Taken>, lead_ms: u32) -> bool {
    // The words are read from a snapshot taken under the ring lock, and the
    // decoder's updates of them merged back bit field by bit field: the
    // title writes word 1 ("writable", the sample rate) from its thread.
    let mut decoding = DecoderContext::new(context, ring);
    let size = decoding.field(0, 22, 5);
    if size == 0 {
        return false;
    }
    // TEMPORARY (phone audio): the title disables a context once it has taken the samples it
    // expects (`aud_xma_voice_update`); one whose input is used up and that stays enabled was
    // given fewer than that, and its voice never finishes.
    let t = &mut voice.trace;
    if voice.ended
        && voice.pcm.is_empty()
        && !t.stall_said
        && t.ended_ms.is_some_and(|ended| t.since.elapsed().as_millis() > ended + 1000)
    {
        t.stall_said = true;
        tracing::debug!(
            index,
            produced = t.produced,
            taken = lock(ring).blocks * SAMPLES_PER_BLOCK / decoding.channels(),
            frames = t.frames,
            bad_frames = t.bad_frames,
            input_ended_ms = ?t.ended_ms,
            read_bit = decoding.field(2, 0, 26),
            input_bits = decoding.field(0, 0, 12) * xma::PACKET_BYTES as u32 * 8,
            "XMA voice: input used up and still enabled 1 s later (expected 0)"
        );
    }
    let mut busy = false;
    if lead_ms > 0 {
        let want = decoding.rate() as usize * lead_ms as usize / 1000 * decoding.channels();
        for _ in 0..2 {
            if voice.pcm.len() >= want || !decode(&mut decoding, voice) {
                break;
            }
            busy = true;
        }
    }
    // Full. "Writable" is cleared only under the voice's lock, which is held here, so room
    // seen without the ring's lock is still there when the block is written.
    if decoding.field(1, 31, 1) == 0 {
        return busy;
    }
    // One decode step can leave less than a block (a switch of input buffer, a start skip
    // of whole subframes), so it is repeated until a block is there or the stream ends; a
    // tail shorter than a block still goes out. Sixteen steps without a sample give up.
    let mut empty_steps = 0u32;
    while voice.pcm.len() < SAMPLES_PER_BLOCK {
        let before = voice.pcm.len();
        if !decode(&mut decoding, voice) {
            // Ended (the tail goes out) or held for a refill (`LARP_XMA_HOLD_MS`: it waits).
            if voice.pcm.is_empty() || !voice.ended {
                return busy;
            }
            break;
        }
        if voice.pcm.len() == before {
            empty_steps += 1;
            if empty_steps > 16 {
                return busy;
            }
        } else {
            empty_steps = 0;
        }
    }
    // The title takes nothing past the write block: the samples go in before the ring's lock.
    let write = decoding.field(0, 27, 5) % size;
    let Some(next) = fill_block(voice, decoding.words(), write) else {
        return busy;
    };
    publish(context, size, next, ring);
    true
}

/// Copies the next block of decoded PCM to the ring's write block: a whole
/// one, or the padded tail of an ended input. `write` is the block (already
/// taken modulo the ring: the title's own write position may be past its
/// end), and the words are the caller's: a snapshot, or the live words under
/// the ring lock. The block after it, for [`publish`]; `None` when the ring
/// is full or there is none to write. The caller holds the voice's lock.
fn fill_block(voice: &mut Voice, words: &ContextWords, write: u32) -> Option<u32> {
    let size = words.field(0, 22, 5);
    if size == 0
        || words.field(1, 31, 1) == 0
        || voice.pcm.is_empty()
        || (voice.pcm.len() < SAMPLES_PER_BLOCK && !voice.ended)
    {
        return None;
    }
    let address = words.get(7) as usize + write as usize * BLOCK_BYTES;
    let out = heap_bytes(address as u32, BLOCK_BYTES)?;
    let tuning = tuning();
    if tuning.block_copy && tuning.gain.is_none() {
        voice.trace.peak = voice.trace.peak.max(pcm::write_block(&mut voice.pcm, out));
    } else {
        for pair in out.as_chunks_mut::<2>().0 {
            let mut sample = voice.pcm.pop_front().unwrap_or(0);
            if let Some(g) = tuning.gain {
                sample = (apply_gain(f32::from(sample) / 32768.0, g) * 32767.0).round() as i16;
            }
            voice.trace.peak = voice.trace.peak.max(sample.saturating_abs());
            pair.copy_from_slice(&sample.to_le_bytes());
        }
    }
    voice.trace.produced += SAMPLES_PER_BLOCK / words.channels();
    Some((write + 1) % size)
}

/// Moves the write block on to `write`, then rechecks the live read position
/// under the ring lock: a read command during the copy may have freed room,
/// so the snapshot could lose that update.
fn publish(context: Context, size: u32, write: u32, ring: &Mutex<Taken>) {
    let _ring = lock(ring);
    publish_locked(context, size, write);
}

/// [`publish`] for a caller that already holds the ring lock.
fn publish_locked(context: Context, size: u32, write: u32) {
    context.set_field(0, 27, 5, write);
    if write == context.field(9, 0, 5) % size.max(1) {
        // Full: nothing more until the title advances its read block.
        context.set_field(1, 31, 1, 0);
    }
}

/// Decodes the next frame of the current input into `voice.pcm`; false
/// when there is nothing left to decode.
fn decode(context: &mut DecoderContext<'_>, voice: &mut Voice) -> bool {
    let valid = context.field(0, 20, 2);
    if voice.ended {
        // `LARP_XMA_REFILL`: refilled after the tail went out; the flush reset the decoder.
        if valid == 0 || !tuning().refill {
            return false;
        }
        voice.ended = false;
        voice.carried = false;
        clear_input_invalid(context);
    }
    if valid != 0 && voice.dry_since.take().is_some() {
        // Refilled during the hold: the decoder's overlap and the partial block carry on.
        voice.carried = false;
        clear_input_invalid(context);
    }
    let channels = context.channels();
    let mut current = context.field(4, 31, 1);
    if valid & (1 << current) == 0 {
        if valid & (1 << (1 - current)) == 0 {
            // Out of input: what the decoder carries goes to the overlap
            // buffer for the context after this one (the decoder keeps it
            // too, should the title refill this one). Kept at once, since
            // the title may disable this context as soon as it reads the
            // error below; without a buffer, the overlap tail is played.
            if !voice.carried
                && let Some(decoder) = &voice.decoder
            {
                voice.carried = save_carry(context.words, decoder);
            }
            // The title learns it at once; with a hold (`LARP_XMA_HOLD_MS`)
            // the tail waits for a refill that would continue the stream.
            let hold = Duration::from_millis(u64::from(tuning().hold_ms));
            if !hold.is_zero() {
                let since = *voice.dry_since.get_or_insert_with(|| {
                    context.set_field(2, 26, 5, INPUT_INVALID);
                    context.set_field(2, 31, 1, 1);
                    Instant::now()
                });
                if since.elapsed() < hold {
                    return false;
                }
                voice.dry_since = None;
            }
            // The overlap tail, then nothing (a context after this one goes
            // on from the carry instead; playing it here would double it).
            if !voice.carried
                && let Some(decoder) = &mut voice.decoder
            {
                let mut tail = Vec::new();
                decoder.flush(&mut tail);
                voice.pcm.extend(tail);
            }
            voice.ended = true;
            voice.trace.ended_ms = Some(voice.trace.since.elapsed().as_millis());
            context.set_field(2, 26, 5, INPUT_INVALID);
            context.set_field(2, 31, 1, 1);
            return !voice.pcm.is_empty();
        }
        current = 1 - current;
        context.set_field(4, 31, 1, current);
        context.set_field(2, 0, 26, 0);
    }
    let (address, packets) = match current {
        0 => (context.get(5), context.field(0, 0, 12)),
        _ => (context.get(6), context.field(1, 0, 12)),
    };
    let Some(data) = heap_bytes(address & !0x7ff, packets as usize * xma::PACKET_BYTES) else {
        context.set_field(0, 20 + current, 1, 0);
        return true;
    };
    let mut at = context.field(2, 0, 26) as usize;
    if at < 32 {
        at = 32 + xma::packet(data, 0).map_or(0, |p| p.first_frame_bit as usize);
    }
    let Some(frame) = xma::read_frame(data, at) else {
        // This input is used up.
        context.set_field(0, 20 + current, 1, 0);
        return true;
    };
    let decoder = voice.decoder.get_or_insert_with(|| xma::Decoder::new(channels, context.rate()));
    let pcm = &mut voice.frame;
    pcm.clear();
    voice.trace.frames += 1;
    if let Err(e) = decoder.decode(&frame.data, frame.bits, pcm) {
        voice.trace.bad_frames += 1;
        if voice.trace.bad_frames <= 2 {
            tracing::debug!(
                at,
                bits = frame.bits,
                head = ?&frame.data[..frame.data.len().min(8)],
                %e,
                "XMA frame: did not decode"
            );
        }
    }
    let mut next = frame.next.unwrap_or(0);
    let loops = context.field(0, 12, 8);
    let loop_end = context.field(4, 0, 26) as usize;
    let ends_loop = loop_end != 0
        && (frame.start == loop_end
            || (frame.start < loop_end && frame.next.is_none_or(|n| loop_end < n)));
    // The loop start's skip belongs to the next frame: this frame's own skip is used first.
    let mut next_skip = None;
    if loops > 0 && ends_loop {
        let keep = (context.field(1, 12, 2) as usize + 1) * xma::SUBFRAME_SAMPLES * channels;
        pcm.truncate(keep);
        next = context.field(3, 0, 26) as usize;
        next_skip = Some(context.field(1, 17, 3) as usize * xma::SUBFRAME_SAMPLES);
        if loops != 255 {
            context.set_field(0, 12, 8, loops - 1);
        }
    }
    let skip = (voice.skip * channels).min(pcm.len());
    voice.skip -= skip / channels;
    voice.pcm.extend(&pcm[skip..]);
    if let Some(skip) = next_skip {
        voice.skip = skip;
    }
    if next == 0 {
        context.set_field(0, 20 + current, 1, 0);
    }
    context.set_field(2, 0, 26, next as u32);
    true
}

/// Clears the "input ran out" status and its error flag, which a refill ends.
fn clear_input_invalid(context: &mut DecoderContext<'_>) {
    if context.field(2, 26, 5) == INPUT_INVALID {
        context.set_field(2, 26, 6, 0);
    }
}

/// Starts the decoding thread on the first enabled voice, and has it fill
/// rings now: a voice just enabled or read from.
fn wake_decoder() {
    static DECODER: OnceLock<std::thread::Thread> = OnceLock::new();
    DECODER
        .get_or_init(|| {
            std::thread::Builder::new()
                .name("larp XMA decoder".into())
                .spawn(|| {
                    // Fading voices decode to denormal floats otherwise.
                    super::placement::console_float_mode();
                    let priority =
                        if tuning().priority { raise_for_audio() } else { "normal (LARP_AUDIO_PRIORITY=0)" };
                    tracing::info!(priority, "XMA decoder thread started");
                    #[cfg(feature = "diagnostics")]
                    larp_gpu::on_report(count::report);
                    let mut busy = Vec::new();
                    let mut drained = 0u64;
                    let mut said = Instant::now();
                    loop {
                        let active = xma().pump(&mut busy);
                        let now_drained = DRAINED.load(Ordering::Relaxed);
                        if now_drained != drained && said.elapsed() >= Duration::from_secs(5) {
                            tracing::info!(
                                dropouts = now_drained - drained,
                                total = now_drained,
                                active,
                                lead_ms = tuning().lead_ms,
                                "audio: XMA rings drained (the title took all that was decoded; heard as a crackle)"
                            );
                            drained = now_drained;
                            said = Instant::now();
                        }
                        #[cfg(feature = "diagnostics")]
                        let rested = Instant::now();
                        // A 256-byte output block lasts 2.7 ms at 48 kHz mono.
                        std::thread::park_timeout(std::time::Duration::from_millis(2));
                        #[cfg(feature = "diagnostics")]
                        if active > 0 {
                            count::REST_US.fetch_max(rested.elapsed().as_micros() as u64, Ordering::Relaxed);
                        }
                    }
                })
                .map_or_else(|_| std::thread::current(), |h| h.thread().clone())
        })
        .unpark();
}

/// Runs an XMA command; false for one this does not know.
fn xma_command(command: u32, word: impl Fn(usize) -> Option<u32>) -> bool {
    let xma = xma();
    match command {
        ENABLE_XMA => xma.enable(word(0).unwrap_or(u32::MAX)),
        DISABLE_XMA => xma.disable(word(0).unwrap_or(u32::MAX)),
        ENABLE_XMAS | DISABLE_XMAS => {
            for i in 0..xma.slots.len() as u32 {
                if word(i as usize / 32).unwrap_or(0) & (1 << (i % 32)) != 0 {
                    match command {
                        ENABLE_XMAS => xma.enable(i),
                        _ => xma.disable(i),
                    }
                }
            }
        }
        ADVANCE_XMA_READ => {
            title_audio_work();
            xma.advance_read(word(0).unwrap_or(u32::MAX), word(1).unwrap_or(0));
        }
        _ => return false,
    }
    true
}

// The audio coprocessor.

const LOAD_FLOWGRAPH: u32 = 1;
const REGISTER_MESSAGES: u32 = 2;
const UNREGISTER_MESSAGES: u32 = 3;

const FLOWGRAPH_COMPLETED: u32 = 0x02;
const COMMAND_COMPLETED: u32 = 0x10;
const DISCONNECTED: u32 = 0x80;

/// Audio frames of 128 samples at 48 kHz.
const FRAMES_PER_SECOND: u64 = 375;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Message {
    kind: u32,
    dropped: u32,
    usec: u32,
    data: [u8; 16],
}

struct State {
    connected: bool,
    /// Message kinds the title registered for.
    mask: u32,
    messages: VecDeque<Message>,
    /// Queue size given to `connect`.
    capacity: usize,
    /// Messages lost to a full queue since the last one queued.
    dropped: u32,
    since: Instant,
}

impl State {
    fn usec(&self) -> u64 {
        self.since.elapsed().as_micros() as u64
    }

    fn frame(&self) -> u32 {
        (self.usec() * FRAMES_PER_SECOND / 1_000_000) as u32
    }

    /// Queues a registered message; a full queue drops it and counts it in
    /// the next one that fits.
    fn post(&mut self, kind: u32, data: &[u8]) {
        if self.mask & kind == 0 {
            return;
        }
        if self.messages.len() >= self.capacity {
            self.dropped = self.dropped.saturating_add(1);
            tracing::trace!(kind, dropped = self.dropped, "audio coprocessor: message dropped");
            return;
        }
        let mut message = Message {
            kind,
            dropped: std::mem::take(&mut self.dropped),
            usec: self.usec() as u32,
            data: [0; 16],
        };
        message.data[..data.len()].copy_from_slice(data);
        self.messages.push_back(message);
    }
}

/// The interface object: its method table, then our state.
#[repr(C)]
pub struct Acp {
    vtable: &'static AcpMethods,
    state: Mutex<State>,
}

#[repr(C)]
struct AcpMethods {
    connect: extern "system" fn(*mut Acp, u32, u32) -> HRESULT,
    disconnect: extern "system" fn(*mut Acp) -> HRESULT,
    submit: extern "system" fn(*mut Acp, u32, u64, u32, *const c_void, u32) -> HRESULT,
    pop_message: extern "system" fn(*mut Acp, *mut Message) -> bool,
    message_count: extern "system" fn(*mut Acp) -> u32,
    release: extern "system" fn(*mut Acp),
}

static ACP_METHODS: AcpMethods = AcpMethods {
    connect,
    disconnect,
    submit,
    pop_message,
    message_count,
    release,
};

fn state(this: *mut Acp) -> MutexGuard<'static, State> {
    // SAFETY: title code calls methods on the object `AcpHalCreate` made,
    // which lives until `release`.
    lock(unsafe { &(*this).state })
}

extern "system" fn connect(this: *mut Acp, commands: u32, messages: u32) -> HRESULT {
    if commands == 0 {
        return E_INVALIDARG;
    }
    let mut state = state(this);
    state.connected = true;
    state.capacity = messages as usize;
    S_OK
}

extern "system" fn disconnect(this: *mut Acp) -> HRESULT {
    let mut state = state(this);
    if !state.connected {
        return E_FAIL;
    }
    state.post(DISCONNECTED, &[]);
    state.connected = false;
    S_OK
}

/// Done at once: message registrations take effect, a flowgraph completes
/// unprocessed, a command with an id is acknowledged, and its notification
/// word is set.
extern "system" fn submit(
    this: *mut Acp,
    command: u32,
    id: u64,
    _frame: u32,
    data: *const c_void,
    notification: u32,
) -> HRESULT {
    static SEEN: Mutex<u64> = Mutex::new(0);
    if command < 64 && *lock(&SEEN) & 1 << command == 0 {
        *lock(&SEEN) |= 1 << command;
        tracing::debug!(command, "audio coprocessor: first command of this kind");
    }
    let word = |at: usize| -> Option<u32> {
        // SAFETY: the command's data starts with these u32 fields.
        (!data.is_null()).then(|| unsafe { data.cast::<u32>().add(at).read_unaligned() })
    };
    // The state's lock guards the registrations and the message queue,
    // which an XMA command does not touch, so it is not held across one:
    // the title's other calls on the object (its message reads) do not
    // wait behind a context's lock.
    match command {
        REGISTER_MESSAGES => {
            state(this).mask |= word(0).unwrap_or(0);
        }
        UNREGISTER_MESSAGES => {
            state(this).mask &= !word(0).unwrap_or(0);
        }
        LOAD_FLOWGRAPH => {
            let flowgraph = word(1).unwrap_or(0);
            state(this).post(FLOWGRAPH_COMPLETED, &flowgraph.to_le_bytes());
        }
        _ if xma_command(command, word) => {}
        // shortcut: context updates and the other SHAPE units' commands are
        // acknowledged but not carried out; add them when a title sends
        // them (each kind is logged once above).
        _ => {}
    }
    if id != 0 {
        let mut state = state(this);
        let mut done = [0u8; 16];
        done[..4].copy_from_slice(&command.to_le_bytes());
        done[4..12].copy_from_slice(&id.to_le_bytes());
        done[12..].copy_from_slice(&state.frame().to_le_bytes());
        state.post(COMMAND_COMPLETED, &done);
    }
    if notification != 0
        && let Some(word) = heap_unmap(notification)
    {
        // SAFETY: a u32 in a heap block, which the title reads as volatile.
        unsafe { word.cast::<u32>().write_volatile(1) };
    }
    S_OK
}

extern "system" fn pop_message(this: *mut Acp, out: *mut Message) -> bool {
    let Some(message) = state(this).messages.pop_front() else {
        return false;
    };
    if !out.is_null() {
        // SAFETY: the title passes room for one message.
        unsafe { out.write_unaligned(message) };
    }
    true
}

extern "system" fn message_count(this: *mut Acp) -> u32 {
    state(this).messages.len() as u32
}

extern "system" fn release(this: *mut Acp) {
    // SAFETY: made by `AcpHalCreate` with `Box::into_raw`; released once.
    drop(unsafe { Box::from_raw(this) });
}

pub extern "system" fn AcpHalCreate(out: *mut *mut Acp) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let acp = Box::new(Acp {
        vtable: &ACP_METHODS,
        state: Mutex::new(State {
            connected: false,
            mask: 0,
            messages: VecDeque::new(),
            capacity: 0,
            dropped: 0,
            since: Instant::now(),
        }),
    });
    // SAFETY: checked non-null.
    unsafe { out.write(Box::into_raw(acp)) };
    S_OK
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "audio",
        dlls: &["acphal.dll"],
        exports: vec![
            hle_export!(AcpHalAllocateShapeContexts),
            hle_export!(AcpHalReleaseShapeContexts),
            hle_export!(AcpHalCreate),
            hle_export!(ApuAlloc),
            hle_export!(ApuCreateHeap),
            hle_export!(ApuFree),
            hle_export!(ApuHeapGetState),
            hle_export!(ApuIsVirtualAddressValid),
            hle_export!(ApuMapApuAddress),
            hle_export!(ApuMapVirtualAddress),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mmcss_switch_is_on_unless_zero_or_off() {
        assert!(on_unless_off(None));
        assert!(on_unless_off(Some("1")));
        assert!(!on_unless_off(Some("0")));
        assert!(!on_unless_off(Some(" OFF ")));
    }

    #[test]
    fn heap_range_check_rejects_overflow_and_out_of_bounds() {
        assert!(heap_range_fits(16, 8, 8));
        assert!(heap_range_fits(16, 16, 0));
        assert!(!heap_range_fits(16, 8, 9));
        assert!(!heap_range_fits(16, usize::MAX - 7, 16));
    }

    #[test]
    fn switch_values_parse_and_clamp() {
        assert!(on_unless_0(None) && on_unless_0(Some("1")) && on_unless_0(Some("")));
        assert!(!on_unless_0(Some("0")) && !on_unless_0(Some(" 0 ")));
        assert_eq!(parse_gain(None), 1.0);
        assert_eq!(parse_gain(Some(" 2.5 ")), 2.5);
        assert_eq!(parse_gain(Some("9")), 4.0);
        assert_eq!(parse_gain(Some("0")), 0.25);
        assert_eq!(parse_gain(Some("NaN")), 1.0);
        assert_eq!(parse_gain(Some("loud")), 1.0);
        assert_eq!(parse_ms(None, 60, 500), 60);
        assert_eq!(parse_ms(Some(" 80 "), 60, 500), 80);
        assert_eq!(parse_ms(Some("0"), 60, 500), 0);
        assert_eq!(parse_ms(Some("9000"), 60, 500), 500);
        assert_eq!(parse_ms(Some("lots"), 60, 500), 60);
    }

    /// A decoder's update of one field is merged into the live word under
    /// the ring lock, never written back from the whole snapshot: a field
    /// the title changed after the snapshot survives (the torn update of
    /// 009a819).
    #[test]
    fn a_decoders_update_keeps_the_other_fields_of_its_word() {
        let mut words = [0u32; 16];
        let context = Context(words.as_mut_ptr());
        context.set(0, 4 << 22);
        let ring = Mutex::new(Taken::default());
        let mut decoding = DecoderContext::new(context, &ring);
        // The title sets its ring size again after the snapshot was taken.
        context.set_field(0, 22, 5, 7);
        decoding.set_field(0, 20, 1, 0);
        assert_eq!(context.field(0, 22, 5), 7, "the title's ring size survived");
        assert_eq!((context.field(0, 20, 1), decoding.field(0, 20, 1)), (0, 0));
        assert_eq!(decoding.field(0, 22, 5), 4, "the snapshot is the decoder's view");
    }

    /// Each heap's state counts what was allocated from it. (Other tests
    /// share the heap, so the counts are lower bounds.)
    #[test]
    fn heap_state_counts_each_heap() {
        let mut ptr = std::ptr::null_mut();
        assert_eq!(ApuAlloc(&mut ptr, std::ptr::null_mut(), 100, 64, 2), S_OK);
        let mut state = ApuHeapState::default();
        assert_eq!(ApuHeapGetState(&mut state, 2), S_OK);
        assert!(state.allocations >= 1 && state.bytes_allocated >= 100, "{state:?}");
        assert_eq!(ApuHeapGetState(&mut state, 3), E_INVALIDARG);
        assert_eq!(ApuHeapGetState(std::ptr::null_mut(), 1), E_INVALIDARG);
        assert_eq!(std::mem::size_of::<ApuHeapState>(), 20);
        ApuFree(ptr);
    }

    /// A context with an overlap buffer keeps what its decoder carries
    /// there, and a decoder enabled with one goes on from it: the tag is
    /// cleared (a buffer is gone on from once) and another channel count
    /// is refused.
    #[test]
    fn an_overlap_buffer_carries_a_voice_into_its_next_context() {
        // Releasing the shared contexts clears CARRIES, even when the
        // overlap buffer in this test was allocated independently.
        let _serial = lock(&CONTEXT_TESTS);
        let (mut buffer, mut buffer_apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut buffer, &mut buffer_apu, 4096, 0x100, 2), S_OK);
        // SAFETY: the buffer just allocated; anything past the marker stays.
        unsafe { buffer.cast::<u8>().write_bytes(0x55, 4096) };
        let mut words = [0u32; 16];
        let context = Context(words.as_mut_ptr());
        let ring = Mutex::new(Taken::default());
        let snapshot = || context.snapshot(&lock(&ring));
        // No buffer named: nothing is kept, so the tail is played instead.
        assert!(!save_carry(snapshot(), &xma::Decoder::new(2, 48_000)));
        context.set(8, buffer_apu);
        let decoder = xma::Decoder::new(2, 48_000);
        assert!(save_carry(snapshot(), &decoder), "kept in the overlap buffer");
        // SAFETY: the block `ApuAlloc` made holds the marker.
        let bytes = unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), 4096) };
        assert_eq!(&bytes[..4], &CARRY_TAG);
        assert_eq!(bytes[4], 2);
        assert!(bytes[CARRY_MARK_BYTES..].iter().all(|&b| b == 0x55), "written past the marker");
        assert!(resume_carry(snapshot(), 2, 48_000).is_some(), "goes on from it");
        assert!(resume_carry(snapshot(), 2, 48_000).is_none(), "gone on from once");
        assert!(save_carry(snapshot(), &decoder));
        assert!(resume_carry(snapshot(), 1, 48_000).is_none(), "another channel count");
        assert!(resume_carry(snapshot(), 2, 48_000).is_some(), "mismatch leaves the carry available");
        ApuFree(buffer);
    }

    fn voice(samples: usize) -> Voice {
        Voice {
            decoder: None,
            pcm: (1..=samples as i16).collect(),
            frame: Vec::new(),
            skip: 0,
            ended: false,
            carried: false,
            dry_since: None,
            trace: Trace {
                since: Instant::now(),
                produced: 0,
                frames: 0,
                bad_frames: 0,
                peak: 0,
                ended_ms: None,
                stall_said: false,
            },
        }
    }

    /// `LARP_AUDIO_GAIN`: plain scaling up to the bend, then smooth and rising toward full
    /// scale, never past it, the same both ways; a full-scale i16 boosted 4x stays in range.
    #[test]
    fn the_gain_bends_peaks_below_full_scale() {
        assert_eq!(apply_gain(0.25, 2.0), 0.5);
        assert_eq!(apply_gain(-0.3, 0.5), -0.15);
        assert_eq!(apply_gain(0.75, 1.0), 0.75);
        let mut last = 0.0;
        for i in 1..=4000 {
            let x = i as f32 / 1000.0;
            let y = apply_gain(x, 4.0);
            assert!(y >= last && y <= 1.0, "{x}: {y}");
            assert_eq!(apply_gain(-x, 4.0), -y);
            last = y;
        }
        // Slope 1 at the bend: no corner.
        let (below, above) = (apply_gain(0.749, 1.0), apply_gain(0.751, 1.0));
        assert!((above - below - 0.002).abs() < 1e-4);
        let loudest = (apply_gain(-32768.0 / 32768.0, 4.0) * 32767.0).round();
        assert!((-32767.0..=32767.0).contains(&loudest));
    }

    /// What is decoded ahead fills the ring's free blocks (as a read command does), only
    /// whole blocks until the input ended, from a write block past the ring's end.
    #[test]
    fn decoded_ahead_refills_the_ring_in_whole_blocks() {
        let (mut output, mut output_apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut output, &mut output_apu, 4 * BLOCK_BYTES as u32, 0x100, 2), S_OK);
        // A ring of four blocks, writable, 48 kHz mono, the write block at 6 (block 2).
        let mut words = [0u32; 16];
        let context = Context(words.as_mut_ptr());
        context.set(0, 6 << 27 | 4 << 22);
        context.set(1, 1 << 31 | 3 << 27);
        context.set(7, output_apu);
        context.set(9, 2);
        let ring = Mutex::new(Taken::default());
        let mut voice = voice(4 * SAMPLES_PER_BLOCK + 50);
        let mut blocks = 0;
        loop {
            let snapshot = context.snapshot(&lock(&ring));
            let write = snapshot.field(0, 27, 5) % snapshot.field(0, 22, 5);
            let Some(next) = fill_block(&mut voice, &snapshot, write) else {
                break;
            };
            publish(context, snapshot.field(0, 22, 5), next, &ring);
            blocks += 1;
        }
        assert_eq!(blocks, 4, "the ring filled");
        assert_eq!((context.field(0, 27, 5), context.field(1, 31, 1)), (2, 0), "full: not writable");
        // SAFETY: the ring's first sample, of block 2: the voice's first.
        assert_eq!(unsafe { output.cast::<u8>().add(2 * BLOCK_BYTES).cast::<i16>().read() }, 1);
        // The title takes two blocks: 50 samples are not a block until the input ended.
        context.set_field(9, 0, 5, 0);
        context.set_field(1, 31, 1, 1);
        let snapshot = context.snapshot(&lock(&ring));
        assert_eq!(fill_block(&mut voice, &snapshot, 3), None);
        voice.ended = true;
        // The tail goes in at the write block the ring filled to (block 2).
        let next = fill_block(&mut voice, &snapshot, 2).expect("the padded tail");
        publish(context, 4, next, &ring);
        assert_eq!((next, context.field(1, 31, 1), voice.pcm.len()), (3, 1, 0));
        ApuFree(output);
    }

    /// `LARP_XMA_HOLD_MS` and `LARP_XMA_REFILL` at their defaults: a dry voice reports it at
    /// once and waits; past the hold its tail goes out; a refill brings it back.
    #[test]
    fn a_dry_voice_is_held_then_ends_then_resumes() {
        assert!(tuning().hold_ms > 0 && tuning().refill, "defaults");
        let mut words = [0u32; 16];
        let context = Context(words.as_mut_ptr());
        context.set(1, 3 << 27);
        let ring = Mutex::new(Taken::default());
        let mut voice = voice(0);
        assert!(!decode(&mut DecoderContext::new(context, &ring), &mut voice));
        assert!(!voice.ended && voice.dry_since.is_some(), "held");
        assert_eq!((context.field(2, 26, 5), context.field(2, 31, 1)), (INPUT_INVALID, 1));
        voice.dry_since = Instant::now().checked_sub(Duration::from_secs(2));
        assert!(!decode(&mut DecoderContext::new(context, &ring), &mut voice));
        assert!(voice.ended && voice.dry_since.is_none(), "ended past the hold");
        // Input 0 made valid again: no heap behind it, so it is used up at once, and the
        // status is cleared first.
        context.set_field(0, 20, 1, 1);
        assert!(decode(&mut DecoderContext::new(context, &ring), &mut voice));
        assert!(!voice.ended);
        assert_eq!((context.field(2, 26, 5), context.field(2, 31, 1)), (0, 0));
    }

    /// The shape context array and the decoder carry store are both global.
    static CONTEXT_TESTS: Mutex<()> = Mutex::new(());

    fn allocate_xma_contexts(count: u32) -> ShapeContexts {
        // Clear anything a failed test left allocated, so this one starts clean.
        let _ = AcpHalReleaseShapeContexts();
        let mut request = ShapeContexts {
            counts: [0, 0, 0, 0, count, 0],
            arrays: [std::ptr::null_mut(); 6],
            apu: [0; 6],
        };
        assert_eq!(AcpHalAllocateShapeContexts(&mut request), S_OK);
        request
    }

    fn set_context_field(index: u32, word: usize, shift: u32, bits: u32, value: u32) {
        let array = xma().array;
        Context((array + index as usize * 64) as *mut u32).set_field(word, shift, bits, value);
    }

    #[test]
    fn apu_retain_switch_defaults_on_and_zero_or_off_restores() {
        assert!(apu_retain_value_on(None));
        assert!(apu_retain_value_on(Some("1")));
        assert!(apu_retain_value_on(Some("")));
        assert!(!apu_retain_value_on(Some("0")));
        assert!(!apu_retain_value_on(Some(" off ")));
        assert!(!apu_retain_value_on(Some("OFF")));
    }

    #[test]
    fn unused_xma_contexts_do_not_preallocate_sample_buffers() {
        let _serial = lock(&CONTEXT_TESTS);
        let _request = allocate_xma_contexts(8);
        {
            let pool = lock(&BUFFERS);
            assert!(pool.free.is_empty(), "unused contexts reserve no sample buffers");
            assert_eq!(pool.limit, 8);
            assert!(pool.free.capacity() >= pool.limit);
        }
        assert!(xma().slots.iter().all(|slot| lock(&slot.voice).is_none()));
        assert_eq!(AcpHalReleaseShapeContexts(), S_OK);
    }

    #[test]
    fn xma_buffers_survive_reenable_and_disable_and_release_with_contexts() {
        let _serial = lock(&CONTEXT_TESTS);
        let _request = allocate_xma_contexts(1);
        assert!(lock(&BUFFERS).free.is_empty());
        set_context_field(0, 1, 24, 3, 3);
        xma().enable(0);
        let pointers = {
            let state = xma();
            let mut voice = lock(&state.slots[0].voice);
            let v = voice.as_mut().unwrap();
            v.pcm.extend([1; 300]);
            v.frame.extend([2; 300]);
            v.ended = true;
            (v.pcm.as_slices().0.as_ptr(), v.frame.as_ptr())
        };
        let check = || {
            let state = xma();
            let voice = lock(&state.slots[0].voice);
            let v = voice.as_ref().unwrap();
            assert!(v.pcm.is_empty() && v.frame.is_empty());
            assert_eq!((v.pcm.as_slices().0.as_ptr(), v.frame.as_ptr()), pointers);
            assert_eq!(v.skip, 3 * xma::SUBFRAME_SAMPLES);
            assert!(!v.ended);
        };
        xma().enable(0);
        check();
        xma().disable(0);
        assert_eq!(lock(&BUFFERS).free.len(), 1);
        xma().enable(0);
        check();
        assert_eq!(AcpHalReleaseShapeContexts(), S_OK);
        let pool = lock(&BUFFERS);
        assert!(pool.free.is_empty());
        assert_eq!(pool.limit, 0);
    }

    #[test]
    fn xma_pool_never_retains_more_than_the_context_limit() {
        let mut pool = BufferPool::new(1);
        let room = pool.free.capacity();
        assert!(pool.free.is_empty());
        assert!(pool.put(new_buffers()).is_none());
        assert!(pool.put(new_buffers()).is_some());
        assert_eq!(pool.free.len(), 1);
        assert_eq!(pool.free.capacity(), room);
        let mut disabled = BufferPool::new(0);
        assert!(disabled.put(new_buffers()).is_some());
        assert!(disabled.free.is_empty());
        assert_eq!(disabled.free.capacity(), 0);
    }

    /// Releasing the contexts clears saved carries and reusable buffers:
    /// a marker left in a buffer from before does not go on afterward.
    #[test]
    fn releasing_the_contexts_drops_carries_and_reusable_buffers() {
        let _serial = lock(&CONTEXT_TESTS);
        let _request = allocate_xma_contexts(1);
        {
            let pool = lock(&BUFFERS);
            assert_eq!((pool.free.len(), pool.limit), (0, 1));
        }
        set_context_field(0, 1, 24, 3, 3);
        xma().enable(0);
        xma().disable(0);
        assert_eq!(lock(&BUFFERS).free.len(), 1, "release must drop retained storage");
        let (mut buffer, mut apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut buffer, &mut apu, 0x100, 0x80, 2), S_OK);
        let mut words = [0u32; 16];
        words[8] = apu;
        let context = Context(words.as_mut_ptr());
        let ring = Mutex::new(Taken::default());
        let snapshot = || context.snapshot(&lock(&ring));
        assert!(save_carry(snapshot(), &xma::Decoder::new(1, 48_000)));
        assert!(!lock(&CARRIES).kept.is_empty());

        assert_eq!(AcpHalReleaseShapeContexts(), S_OK);
        assert!(lock(&CARRIES).kept.is_empty());
        {
            let pool = lock(&BUFFERS);
            assert!(pool.free.is_empty());
            assert_eq!(pool.limit, 0);
        }
        assert!(resume_carry(snapshot(), 1, 48_000).is_none());
        ApuFree(buffer);
    }
}

#[cfg(test)]
mod audio_lock_tests {
    use super::*;

    #[test]
    fn audio_lock_is_off_until_asked() {
        assert!(!env_switch_on_value(None));
        assert!(!env_switch_on_value(Some("")));
        assert!(!env_switch_on_value(Some("0")));
        assert!(!env_switch_on_value(Some(" off ")));
        assert!(!env_switch_on_value(Some("False")));
        assert!(env_switch_on_value(Some("1")));
        assert!(env_switch_on_value(Some("on")));
        assert!(env_switch_on_value(Some("TRUE")));
    }
}
