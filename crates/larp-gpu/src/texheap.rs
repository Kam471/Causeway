//! Host textures for the textures the title places, cut from heaps that
//! stay.
//!
//! A committed texture is an allocation of the graphics kernel's on
//! Microsoft's runtime, and the title places textures by the thousand a
//! second while it streams: a capture of a drive had 171,774 of them in
//! 150 s at 0.31 ms each on the title's render thread, 72% of the time of
//! its long frames. A texture placed in a heap that
//! is there already asks the kernel for nothing.
//!
//! The heaps and their pieces are D3D12 Memory Allocator's (`d3d12ma/`,
//! built by `build.rs`), behind the functions here: heaps of [`BLOCK`]
//! bytes in two pools of the layer's, by what they may hold
//! (`d3d12ma/shim.cpp` has why the pools are the layer's and their heaps of
//! one size), and a piece taken back when the host destroys the texture
//! placed in it (the piece is the texture's private data).
//!
//! Whether a heap may be made for a texture is the budget's word
//! (`crate::cardmem::may_grow`): while the card's use with one more heap is
//! at or under the target, it may; from there a texture takes free space of
//! the heaps there are, which `crate::mips` holds free by dropping kept
//! textures. A texture that finds no room there has a heap made all the
//! same, counted: it is one the title shows. A texture larger than a heap
//! has a heap of its own, counted.
//!
//! A texture that takes 128 KiB or less at the default 64 KiB is placed
//! on 4 KiB instead where the host allows it and it then takes less
//! (`d3d12ma/shim.cpp` `on_4k`): the title streams tens of thousands of
//! textures smaller than 64 KiB, and at the default each takes that. They
//! have heaps of their own, so that their coming and going leaves the
//! larger textures' heaps whole spaces.
//! Counted with the budget's line (`crate::cardmem`).
//!
//! The layer lets a texture go only once the submissions that name
//! it have finished, so a piece is not taken again while the card may use
//! it. A piece holds what the texture before it held: the levels a
//! placement shows are uploaded before they are read
//! (`crate::texevents`).

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_RESOURCE_STATES, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter, IDXGIFactory4};
use windows::core::{HRESULT, Interface};

unsafe extern "C" {
    fn larp_d3d12ma_create(device: *mut c_void, adapter: *mut c_void, block: u64, flags: u32, heaps: *mut *mut c_void) -> HRESULT;
    #[cfg(test)]
    fn larp_d3d12ma_info_key_equal(a: *const D3D12_RESOURCE_DESC, b: *const D3D12_RESOURCE_DESC) -> i32;
    fn larp_d3d12ma_texture(
        heaps: *mut c_void,
        device: *mut c_void,
        desc: *const D3D12_RESOURCE_DESC,
        state: i32,
        grow: i32,
        texture: *mut *mut c_void,
        bytes: *mut u64,
        how: *mut u32,
        saved: *mut u64,
    ) -> HRESULT;
    fn larp_d3d12ma_bytes(heaps: *mut c_void, all: *mut u64, taken: *mut u64);
    fn larp_d3d12ma_blocks(heaps: *mut c_void, count: *mut u64, bytes: *mut u64);
    fn larp_d3d12ma_empty_bytes(heaps: *mut c_void) -> u64;
    fn larp_d3d12ma_oldest_empty_ms(heaps: *mut c_void) -> u64;
    fn larp_d3d12ma_keep_empty(heaps: *mut c_void, max_bytes: u64, idle_ms: u64) -> u64;
    fn larp_d3d12ma_where(heaps: *mut c_void, texture: *mut c_void, heap: *mut u64, taken: *mut u64, size: *mut u64);
    fn larp_d3d12ma_sparse(heaps: *mut c_void, most: u64, sparse: *mut u64, cap: u64, count: *mut u64, free: *mut u64);
    fn larp_d3d12ma_relocate(
        heaps: *mut c_void,
        device: *mut c_void,
        old: *mut c_void,
        state: i32,
        texture: *mut *mut c_void,
        bytes: *mut u64,
    ) -> HRESULT;
}

/// `larp_d3d12ma_create`'s flags (`d3d12ma/shim.cpp`).
const INFO_CACHE: u32 = 1;
const NARROW_SEARCH: u32 = 2;

/// `LARP_TEXTURE_ALLOC_INFO_CACHE` (vodka a3afc7a, default on): the device's answer for a
/// texture description is kept, and a texture's bytes are taken from its placing
/// ([`texture`]) instead of asked of the device again.
pub(crate) fn info_cache() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_TEXTURE_ALLOC_INFO_CACHE", "placed textures' allocation info asked once")
}

/// `LARP_TEXHEAP_FAST_SEARCH` (vodka a3afc7a, default on): the allocator's search of a heap
/// looks only where a texture could fit.
fn narrow_search() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_TEXHEAP_FAST_SEARCH", "placed textures' heap search narrowed")
}

fn allocator_flags() -> u32 {
    (u32::from(info_cache()) * INFO_CACHE) | (u32::from(narrow_search()) * NARROW_SEARCH)
}

/// The size of a heap of the pools': textures of up to this are cut from
/// such heaps (the allocator's own default size for its heaps).
pub(crate) const BLOCK: u64 = 64 << 20;

/// The heap size when the card has room to spare (`LARP_TEX_BLOCK_STREAMING`,
/// vodka 88d765f): larger heaps are made less often, which spares the driver's
/// heap creation during bursts of streaming.
const BLOCK_STREAMING: u64 = 128 << 20;
/// The heap size when the card's budget is small.
const BLOCK_COMPACT: u64 = 32 << 20;
pub(crate) const SMALL_CARD_BLOCK: u64 = 32 << 20;
pub(crate) const TINY_CARD_BLOCK: u64 = 16 << 20;
const TINY_CARD: u64 = 7 << 30;
const SMALL_CARD: u64 = 10 << 30;
const MID_CARD: u64 = 16 << 30;

pub(crate) fn block_for(dedicated: u64) -> u64 {
    block_for_with(dedicated, crate::cardmem::mid_tier())
}

fn block_for_with(dedicated: u64, mid: bool) -> u64 {
    match dedicated {
        0 => BLOCK,
        d if d < TINY_CARD => TINY_CARD_BLOCK,
        d if d < SMALL_CARD => SMALL_CARD_BLOCK,
        d if mid && d < MID_CARD => SMALL_CARD_BLOCK,
        _ => BLOCK,
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn compacting_card(dedicated: u64) -> bool {
    compacting_card_with(dedicated, false)
}

fn compacting_tier(dedicated: u64) -> bool {
    compacting_card_with(dedicated, crate::cardmem::mid_tier())
}

fn compacting_card_with(dedicated: u64, mid: bool) -> bool {
    dedicated != 0 && dedicated < if mid { MID_CARD } else { SMALL_CARD }
}

pub(crate) fn card_vram() -> Option<u64> {
    ALLOCATOR.get()?;
    crate::host::host().map(|h| h.adapter_memory()).filter(|&v| v > 0)
}

pub(crate) fn compacting() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    if let Some(&on) = ON.get() {
        return on;
    }
    card_vram().is_some_and(|dedicated| *ON.get_or_init(|| compacting_tier(dedicated)))
}

/// The heap size the allocator was made with; 0 before it is.
static BLOCK_USED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The heap size of the pools now: the one chosen when the allocator was made
/// ([`BLOCK`] before).
pub(crate) fn block() -> u64 {
    match BLOCK_USED.load(std::sync::atomic::Ordering::Relaxed) {
        0 => BLOCK,
        used => used,
    }
}

/// The heap size for a card with `figures` (`override_mb`: `LARP_TEX_BLOCK_MB`,
/// 8 to 256, when set). Large heaps need a budget of 6 GiB and 4 GiB of room
/// below the target; a smaller budget gets the compact size. `small_card`
/// (`LARP_SMALL_CARD_HEAPS`) cuts the heaps at 32 MiB whatever the card, as the
/// research pack's small-card heaps do.
fn select_block_size(override_mb: Option<&str>, figures: Option<crate::cardmem::Figures>, small_card: bool) -> u64 {
    if let Some(raw) = override_mb
        && let Ok(mb) = raw.trim().parse::<u64>()
        && (8..=256).contains(&mb)
    {
        return mb << 20;
    }
    if small_card {
        return BLOCK_COMPACT;
    }
    match figures {
        Some(f) if f.budget >= 6 << 30 && f.target().saturating_sub(f.used) >= 4 << 30 => BLOCK_STREAMING,
        Some(_) => BLOCK_COMPACT,
        None => BLOCK,
    }
}

/// `LARP_TEX_BLOCK_STREAMING` (default on; `0` or `off`: the heaps stay [`BLOCK`]).
fn streaming_blocks() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_TEX_BLOCK_STREAMING"))
}

/// The allocator and its pools (the shim's `Heaps`), kept for the run.
struct Allocator(*mut c_void);
// SAFETY: D3D12 Memory Allocator's allocator is made for use from any
// thread (its own locks).
unsafe impl Send for Allocator {}
// SAFETY: as above.
unsafe impl Sync for Allocator {}

/// LARP_TEXHEAP_RETRY (default on: unset or anything but 0 / off; 0 or off restores the old
/// permanent failure cache): a failed D3D12 Memory Allocator make is not cached for the run.
/// It is retried after an exponential backoff, and a placed-texture make that failed while
/// the allocator was not ready is left unsettled for a later frame.
/// Source larpcity 47207067 (PR #4950, saurabhbhoir456; co-authored vanya890), GPL-3.0-or-later,
/// adapted to Causeway's heap sizing and placement paths.
pub(crate) fn retry_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool(
        &ON,
        "LARP_TEXHEAP_RETRY",
        "a failed placed-texture allocator make is retried with backoff (0/off: cached for the run)",
    )
}

/// Whether the current run of failed makes has already been logged at error level: retries
/// log at debug instead, and a successful make resets this so the next failure is loud again.
static MAKE_FAILURE_LOGGED: AtomicBool = AtomicBool::new(false);

/// The base rest after a failed allocator make. Repeated failures back off exponentially, so a
/// permanent failure cannot make the render thread contend on the allocator mutex every second.
const RETRY_AFTER_MS: u64 = 1000;
/// Stop increasing the rest after one minute.
const MAX_RETRY_AFTER_MS: u64 = 60_000;

/// The delay after consecutive failed makes.
fn retry_delay_ms(failures: u32) -> u64 {
    let shift = failures.saturating_sub(1).min(6);
    RETRY_AFTER_MS.saturating_mul(1u64 << shift).min(MAX_RETRY_AFTER_MS)
}

/// Whether a make may be tried at now_ms, the last failure at last_fail_ms (0: never failed).
fn retry_due(last_fail_ms: u64, failures: u32, now_ms: u64) -> bool {
    last_fail_ms == 0 || now_ms.saturating_sub(last_fail_ms) >= retry_delay_ms(failures)
}

/// Owns the reservation while slow host calls run without the mutex. Releases it even if
/// allocator creation unwinds, waking any placement waiting for the make.
struct MakingGuard<'a>(&'a Mutex<bool>, &'a Condvar);

impl Drop for MakingGuard<'_> {
    fn drop(&mut self) {
        let mut making = self.0.lock().unwrap_or_else(|error| error.into_inner());
        *making = false;
        drop(making);
        self.1.notify_all();
    }
}

/// The allocator cell: one make at a time. With retry on, a concurrent ask waits for the
/// make in flight and shares its result, matching the old blocking OnceLock; once a make
/// fails, asks during the exponential cooldown (one second to one minute) return None
/// without waiting. With retry off, a make blocks waiters and its first failure is cached
/// for the run, as OnceLock<Option<Allocator>> did.
struct AllocatorCell {
    allocator: OnceLock<Allocator>,
    making: Mutex<bool>,
    /// Wakes asks waiting for an in-flight make when its reservation is released.
    freed: Condvar,
    /// With retry off: a make has failed and none is tried again.
    gave_up: AtomicBool,
    last_fail_ms: AtomicU64,
    failures: AtomicU32,
}

impl AllocatorCell {
    const fn new() -> Self {
        Self {
            allocator: OnceLock::new(),
            making: Mutex::new(false),
            freed: Condvar::new(),
            gave_up: AtomicBool::new(false),
            last_fail_ms: AtomicU64::new(0),
            failures: AtomicU32::new(0),
        }
    }

    fn get(&self) -> Option<&Allocator> {
        self.allocator.get()
    }

    fn record_failure(&self, now: &impl Fn() -> u64) {
        self.last_fail_ms.store(now().max(1), Ordering::Release);
    }

    /// The allocator, if it is already made or can be made. retry: LARP_TEXHEAP_RETRY;
    /// with retry on a concurrent ask waits for the make in flight and shares its result,
    /// and a failed make rests before the next try. Off restores the old one-shot
    /// OnceLock<Option<Allocator>> caching exactly.
    fn get_or_make(&self, retry: bool, now: impl Fn() -> u64, make: impl FnOnce() -> Option<Allocator>) -> Option<&Allocator> {
        if let Some(a) = self.get() {
            return Some(a);
        }
        if !retry {
            // Old behaviour: one make at a time (later callers wait on the mutex for its
            // result) and a failed make is cached as None for the run.
            let _making = self.making.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(a) = self.get() {
                return Some(a);
            }
            if self.gave_up.load(Ordering::Acquire) {
                return None;
            }
            return match make() {
                Some(a) => {
                    let _ = self.allocator.set(a);
                    self.get()
                }
                None => {
                    self.gave_up.store(true, Ordering::Release);
                    self.record_failure(&now);
                    None
                }
            };
        }
        if !retry_due(
            self.last_fail_ms.load(Ordering::Acquire),
            self.failures.load(Ordering::Relaxed),
            now(),
        ) {
            return None;
        }
        let mut making = self.making.lock().unwrap_or_else(|error| error.into_inner());
        while *making {
            making = self.freed.wait(making).unwrap_or_else(|error| error.into_inner());
            if let Some(a) = self.get() {
                return Some(a);
            }
        }
        if let Some(a) = self.get() {
            return Some(a);
        }
        // Check again after waiting: the maker may have failed and set the cooldown.
        if !retry_due(
            self.last_fail_ms.load(Ordering::Acquire),
            self.failures.load(Ordering::Relaxed),
            now(),
        ) {
            return None;
        }
        *making = true;
        drop(making);
        let _making = MakingGuard(&self.making, &self.freed);
        if let Some(a) = self.get() {
            return Some(a);
        }
        match make() {
            Some(a) => {
                self.failures.store(0, Ordering::Relaxed);
                self.last_fail_ms.store(0, Ordering::Release);
                let _ = self.allocator.set(a);
                self.get()
            }
            None => {
                let _ = self
                    .failures
                    .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |failures| Some(failures.saturating_add(1)));
                self.record_failure(&now);
                None
            }
        }
    }
}

static ALLOCATOR: AllocatorCell = AllocatorCell::new();

fn allocator(host: &crate::host::Host) -> Option<&'static Allocator> {
    ALLOCATOR.get_or_make(retry_on(), crate::host::now_ms, || make_allocator(host))
}

/// Whether the process-lifetime allocator has been published. False while a make is in
/// flight or the retry backoff is active.
pub(crate) fn allocator_ready() -> bool {
    ALLOCATOR.get().is_some()
}

fn make_allocator(host: &crate::host::Host) -> Option<Allocator> {
    // The card's figures are read while no allocator is published: they look at the
    // allocator's heaps (bytes()), which are not there yet.
    let small = crate::perf_flags::small_card_heaps();
    let override_mb = std::env::var("LARP_TEX_BLOCK_MB").ok();
    let dedicated = host.adapter_memory();
    let block = if let Some(raw) = override_mb.as_deref()
        && let Ok(mb) = raw.trim().parse::<u64>()
        && (8..=256).contains(&mb)
    {
        mb << 20
    } else if small {
        BLOCK_COMPACT
    } else if compacting_tier(dedicated) {
        block_for(dedicated)
    } else if streaming_blocks() {
        select_block_size(None, crate::cardmem::figures(), false)
    } else {
        BLOCK
    };
    // SAFETY: plain queries and object creation; the allocator
    // holds the device and the adapter it is given.
    let made = unsafe {
        (|| -> windows::core::Result<Allocator> {
            let adapter: IDXGIAdapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))?
                .EnumAdapterByLuid(host.device.GetAdapterLuid())?;
            let mut allocator = std::ptr::null_mut();
            larp_d3d12ma_create(host.device.as_raw(), adapter.as_raw(), block, allocator_flags(), &mut allocator).ok()?;
            BLOCK_USED.store(block, std::sync::atomic::Ordering::Relaxed);
            Ok(Allocator(allocator))
        })()
    };
    match made {
        Ok(allocator) => {
            MAKE_FAILURE_LOGGED.store(false, Ordering::Relaxed);
            tracing::info!(
                "placed textures: host textures cut from D3D12 Memory Allocator's heaps of {} MB in the layer's pools, a heap made while the card's budget allows",
                block >> 20
            );
            Some(allocator)
        }
        Err(e) => {
            let repeated = MAKE_FAILURE_LOGGED.swap(true, Ordering::Relaxed);
            if !retry_on() {
                // LARP_TEXHEAP_RETRY off: the old one-shot failure, logged as before.
                tracing::error!(error = %e, "placed textures: no allocator for their host textures: none is made");
            } else if repeated {
                tracing::debug!(error = %e, "placed textures: no allocator for their host textures: none is made yet; retrying");
            } else {
                tracing::error!(error = %e, "placed textures: no allocator for their host textures: none is made yet; retrying");
            }
            None
        }
    }
}

/// A host texture of `desc` (the host's layout) in `state`, placed in a
/// piece of a heap of the allocator's (module comment: whether one may be
/// made for it). `None`, said once, if the allocator or the host refuses
/// it.
#[track_caller]
pub(crate) fn texture(
    host: &crate::host::Host,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Option<(ID3D12Resource, u64)> {
    let allocator = allocator(host)?;
    let mut texture = std::ptr::null_mut();
    let (mut bytes, mut how, mut saved) = (0u64, 0u32, 0u64);
    let grow = crate::cardmem::may_grow(block());
    // SAFETY: the allocator and the device are live; `desc` is a whole
    // description the caller holds; the out pointers are ours.
    let made = crate::cardmem::commit::retry_d3d12_oom("texheap texture", block(), || {
        texture = std::ptr::null_mut();
        bytes = 0;
        how = 0;
        saved = 0;
        let hr = unsafe {
            larp_d3d12ma_texture(
                allocator.0,
                host.device.as_raw(),
                desc,
                state.0,
                grow.into(),
                &mut texture,
                &mut bytes,
                &mut how,
                &mut saved,
            )
        };
        hr.ok()
    });
    if made.is_err() || texture.is_null() {
        static SAID: std::sync::Once = std::sync::Once::new();
        let err = made.err().map(|e| e.code()).unwrap_or(HRESULT(0));
        SAID.call_once(|| {
            tracing::error!(
                error = %windows::core::Error::from(err),
                bytes,
                "placed textures: a host texture could not be placed in a heap: none is made (said once)"
            );
        });
        return None;
    }
    match how & 3 {
        1 => crate::cardmem::add(crate::cardmem::PAST_TARGET, 1),
        2 => crate::cardmem::add(crate::cardmem::OWN_HEAP, 1),
        _ => {}
    }
    crate::cardmem::add(crate::cardmem::PLACED, 1);
    if how & 4 != 0 {
        crate::cardmem::add(crate::cardmem::PLACED_SMALL, 1);
        crate::cardmem::add(crate::cardmem::PLACED_SMALL_SAVED, saved);
    }
    crate::made::at("texture placed in a heap", bytes);
    // SAFETY: a reference the call gave us.
    Some((unsafe { ID3D12Resource::from_raw(texture) }, bytes))
}

/// The bytes of the heaps on the card and, of them, those in pieces taken
/// (the allocator's own counts); `None` before the first texture. A piece
/// given back is free space of its heap, for the next texture: the heap
/// itself goes back to the system only when it is empty, so letting
/// textures go lowers the second figure and, as a rule, not the card's
/// memory in use.
pub(crate) fn bytes() -> Option<[u64; 2]> {
    let allocator = ALLOCATOR.get()?;
    let (mut heaps, mut taken) = (0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe { larp_d3d12ma_bytes(allocator.0, &mut heaps, &mut taken) };
    Some([heaps, taken])
}

/// The pools' heaps, their count and bytes, and the bytes of all the
/// allocator's heaps (the rest are heaps of one texture); `None` before
/// the first texture. A pass over the heaps: for a line, not a frame.
pub(crate) fn blocks() -> Option<[u64; 3]> {
    let allocator = ALLOCATOR.get()?;
    let (mut count, mut pooled, mut all, mut taken) = (0u64, 0u64, 0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe {
        larp_d3d12ma_blocks(allocator.0, &mut count, &mut pooled);
        larp_d3d12ma_bytes(allocator.0, &mut all, &mut taken);
    }
    Some([count, pooled, all])
}

/// Bytes held in completely empty D3D12MA pool heaps (0 before first texture).
#[allow(dead_code)]
pub(crate) fn empty_bytes() -> u64 {
    let Some(allocator) = ALLOCATOR.get() else { return 0 };
    // SAFETY: the allocator is live for the run.
    unsafe { larp_d3d12ma_empty_bytes(allocator.0) }
}

/// Age in ms of the longest-empty D3D12MA pool heap (0 if none empty).
#[allow(dead_code)]
pub(crate) fn oldest_empty_ms() -> u64 {
    let Some(allocator) = ALLOCATOR.get() else { return 0 };
    // SAFETY: the allocator is live for the run.
    unsafe { larp_d3d12ma_oldest_empty_ms(allocator.0) }
}

/// Returns empty D3D12MA pool heaps to the driver until at most `most` bytes
/// of empty heaps remain. Serialized so concurrent trimmers cannot double-drain.
pub(crate) fn drain_spare(most: u64) -> u64 {
    static TRIM: Mutex<()> = Mutex::new(());
    let Some(allocator) = ALLOCATOR.get() else { return 0 };
    let _trim = TRIM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // SAFETY: the allocator is live for the run.
    unsafe { larp_d3d12ma_keep_empty(allocator.0, most, u64::MAX) }
}

/// Drains empty D3D12MA heaps past `most` bytes when idle or under pressure.
#[allow(dead_code)]
pub(crate) fn keep_empty(most: u64) -> u64 {
    static TRIM: Mutex<()> = Mutex::new(());
    let Some(allocator) = ALLOCATOR.get() else { return 0 };
    let _trim = TRIM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let idle_ms = if crate::cardmem::pressed() { 0 } else { 1_000 };
    // SAFETY: the allocator is live for the run.
    unsafe { larp_d3d12ma_keep_empty(allocator.0, most, idle_ms) }
}

pub(crate) fn heap_of(texture: &ID3D12Resource) -> Option<u64> {
    if !compacting() {
        return None;
    }
    let allocator = ALLOCATOR.get()?;
    let (mut heap, mut taken, mut size) = (0u64, 0u64, 0u64);
    // SAFETY: the allocator and `texture` are live; out pointers are ours.
    unsafe { larp_d3d12ma_where(allocator.0, texture.as_raw(), &mut heap, &mut taken, &mut size) };
    (heap != 0).then_some(heap)
}

pub(crate) fn sparse(most_milli: u64, cap: usize) -> Option<(Vec<u64>, u64)> {
    if !compacting() {
        return None;
    }
    let allocator = ALLOCATOR.get()?;
    let mut heaps = vec![0u64; cap];
    let (mut count, mut free) = (0u64, 0u64);
    // SAFETY: the allocator is live; buffer length matches `cap`.
    unsafe { larp_d3d12ma_sparse(allocator.0, most_milli, heaps.as_mut_ptr(), cap as u64, &mut count, &mut free) };
    heaps.truncate(count as usize);
    Some((heaps, free))
}

pub(crate) fn relocate(
    host: &crate::host::Host,
    old: &ID3D12Resource,
    _common_layout: bool,
) -> Option<(ID3D12Resource, u64)> {
    use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_STATE_COPY_DEST;
    if !compacting() {
        return None;
    }
    let allocator = ALLOCATOR.get()?;
    let mut texture = std::ptr::null_mut();
    let mut bytes = 0u64;
    let state = D3D12_RESOURCE_STATE_COPY_DEST.0;
    // SAFETY: the allocator, device, and `old` are live; out pointers are ours.
    let made = unsafe {
        larp_d3d12ma_relocate(
            allocator.0,
            host.device.as_raw(),
            old.as_raw(),
            state,
            &mut texture,
            &mut bytes,
        )
    };
    if made.is_err() || texture.is_null() {
        return None;
    }
    crate::made::at("texture moved to a fuller heap", bytes);
    // SAFETY: a reference the call gave us.
    Some((unsafe { ID3D12Resource::from_raw(texture) }, bytes))
}

static COMPACT_ACTIVE: AtomicBool = AtomicBool::new(false);

pub(crate) fn compaction_hysteresis(heaps: u64, taken: u64, block: u64, over_target: bool) -> bool {
    let next = compaction_step_with(
        COMPACT_ACTIVE.load(Ordering::Relaxed),
        heaps,
        taken,
        block,
        over_target,
        || crate::cardmem::figures_readonly(false).is_some_and(|f| f.used > f.budget),
    );
    COMPACT_ACTIVE.store(next, Ordering::Relaxed);
    next
}

pub(crate) fn compaction_cool_down() {
    COMPACT_ACTIVE.store(false, Ordering::Relaxed);
}

#[cfg(test)]
fn compaction_step(active: bool, heaps: u64, taken: u64, block: u64, over_target: bool) -> bool {
    compaction_step_with(active, heaps, taken, block, over_target, || false)
}

/// Hysteresis gate for texture-heap compaction. Normally waits for 3 blocks of
/// slack (`COMPACT_SLACK_BLOCKS`) to enter and stops below 2 blocks
/// (`COMPACT_STOP_BLOCKS`). Past the VRAM budget (`over_target && over_budget`),
/// allow 2 blocks of slack to enter compaction so a stranded block can be
/// reclaimed while keeping one spare block.
fn compaction_step_with(
    active: bool,
    heaps: u64,
    taken: u64,
    block: u64,
    over_target: bool,
    over_budget: impl FnOnce() -> bool,
) -> bool {
    if block == 0 || heaps == 0 {
        return false;
    }
    let free = heaps.saturating_sub(taken);
    if active {
        return free >= block * COMPACT_STOP_BLOCKS && (over_target || free * 8 >= heaps);
    }
    if free < block * COMPACT_STOP_BLOCKS {
        return false;
    }
    if free >= block * COMPACT_SLACK_BLOCKS {
        return over_target || free * 5 >= heaps;
    }
    // Narrow [2*block, 3*block) band: query budget only when over_target.
    over_target && over_budget()
}

const COMPACT_SLACK_BLOCKS: u64 = 3;
const COMPACT_STOP_BLOCKS: u64 = 2;

#[cfg(test)]
mod compaction_tests {
    use super::*;

    const B: u64 = 32 << 20;

    #[test]
    fn hysteresis_enters_at_a_fifth_and_three_heaps_and_leaves_under_an_eighth_or_two_heaps() {
        let cases: [(bool, u64, u64, bool, bool); 14] = [
            (false, 20 * B, 20 * B, false, false),
            (false, 20 * B, 19 * B, false, false),
            (false, 15 * B, 12 * B, false, true),
            (false, 16 * B, 13 * B, false, false),
            (false, 15 * B, 13 * B, false, false),
            (false, 37 * B, 16 * B, false, true),
            (false, 40 * B, 37 * B, false, false),
            (false, 40 * B, 37 * B, true, true),
            (false, 40 * B, 38 * B, true, false),
            (true, 16 * B, 14 * B, false, true),
            (true, 17 * B, 15 * B, false, false),
            (true, 40 * B, 38 * B, true, true),
            (true, 40 * B, 39 * B, true, false),
            (true, 40 * B, 35 * B, false, true),
        ];
        for (i, (active, heaps, taken, over, want)) in cases.into_iter().enumerate() {
            assert_eq!(compaction_step(active, heaps, taken, B, over), want, "case {i}");
        }
        assert!(!compaction_step(false, 0, 0, B, true));
        assert!(!compaction_step(true, 10 * B, 0, 0, true));
    }

    #[test]
    fn two_blocks_of_slack_enter_compaction_only_when_over_budget() {
        let enter = |free, over_budget| compaction_step_with(false, 40 * B, 40 * B - free, B, true, || over_budget);
        assert!(!enter(2 * B - 1, true));
        assert!(enter(2 * B, true));
        assert!(!enter(2 * B, false));
        assert!(!enter(3 * B - 1, false));
        assert!(enter(3 * B - 1, true));
        assert!(enter(3 * B, false));
        // Outside the [2*B, 3*B) + over_target band, over_budget is not queried.
        assert!(!compaction_step_with(false, 8 * B, 6 * B, B, false, || unreachable!()));
        assert!(compaction_step_with(false, 12 * B, 9 * B, B, false, || unreachable!()));
        assert!(!compaction_step_with(false, 40 * B, 39 * B, B, true, || unreachable!()));
        assert!(compaction_step_with(true, 40 * B, 38 * B, B, true, || unreachable!()));
    }

    #[test]
    fn the_stateful_hysteresis_holds_between_the_bars_and_cools_down() {
        compaction_cool_down();
        assert!(!compaction_hysteresis(16 * B, 14 * B, B, false));
        assert!(compaction_hysteresis(15 * B, 12 * B, B, false));
        assert!(compaction_hysteresis(16 * B, 14 * B, B, false));
        compaction_cool_down();
        assert!(!compaction_hysteresis(16 * B, 14 * B, B, false));
        assert!(compaction_hysteresis(15 * B, 12 * B, B, false));
        assert!(!compaction_hysteresis(17 * B, 15 * B, B, false));
        assert!(!compaction_hysteresis(16 * B, 14 * B, B, false));
        compaction_cool_down();
    }

    #[test]
    fn only_a_card_under_ten_gib_tracks_pieces_and_compacts_with_the_mid_tier_off() {
        let block_for = |d| block_for_with(d, false);
        assert!(!compacting_card(0));
        assert!(!compacting_card(32 << 30));
        assert!(!compacting_card(16 << 30));
        assert!(!compacting_card(10 << 30));
        assert!(compacting_card((10 << 30) - 1));
        assert!(compacting_card(8 << 30));
        assert!(compacting_card(6 << 30));
        for dedicated in [0, 6 << 30, 8 << 30, (10 << 30) - 1, 10 << 30, 16 << 30, 32 << 30] {
            assert_eq!(compacting_card(dedicated), block_for(dedicated) < BLOCK, "{dedicated}");
        }
    }

    #[test]
    fn the_mid_tier_compacts_with_32_mib_heaps_below_16_gib_only() {
        const MIB: u64 = 1 << 20;
        for dedicated in [10 << 30, 12 << 30, 15_995 * MIB, 16_048 * MIB, 16_376 * MIB, (16 << 30) - 1] {
            assert!(compacting_card_with(dedicated, true), "{dedicated}");
            assert_eq!(block_for_with(dedicated, true), SMALL_CARD_BLOCK, "{dedicated}");
            assert!(!compacting_card_with(dedicated, false), "{dedicated}");
            assert_eq!(block_for_with(dedicated, false), BLOCK, "{dedicated}");
        }
        for dedicated in [0, 16 << 30, 19_968 * MIB, 24 << 30, 32 << 30, 96 << 30] {
            assert!(!compacting_card_with(dedicated, true), "{dedicated}");
            assert_eq!(block_for_with(dedicated, true), BLOCK, "{dedicated}");
        }
        for dedicated in [6 << 30, 8 << 30, (10 << 30) - 1] {
            for mid in [false, true] {
                assert!(compacting_card_with(dedicated, mid));
                assert_eq!(block_for_with(dedicated, mid), block_for_with(dedicated, !mid));
            }
        }
    }
}

#[cfg(test)]
mod block_tests {
    use super::*;

    fn card(budget: u64, used: u64) -> Option<crate::cardmem::Figures> {
        Some(crate::cardmem::Figures { budget, used, system: budget })
    }

    /// The cache's key holds every field of a description: two that differ
    /// in any one are two keys.
    #[cfg(windows)]
    #[test]
    fn every_field_of_a_description_is_in_its_key() {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_BC7_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
        let base = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Alignment: 0,
            Width: 512,
            Height: 256,
            DepthOrArraySize: 1,
            MipLevels: 10,
            Format: DXGI_FORMAT_BC7_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_NONE,
        };
        let equal = |a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC| {
            // SAFETY: two whole descriptions.
            unsafe { larp_d3d12ma_info_key_equal(a, b) == 1 }
        };
        assert!(equal(&base, &base.clone()));
        let changes: [fn(&mut D3D12_RESOURCE_DESC); 11] = [
            |d| d.Dimension = D3D12_RESOURCE_DIMENSION_TEXTURE3D,
            |d| d.Alignment = 4096,
            |d| d.Width = 1024,
            |d| d.Height = 512,
            |d| d.DepthOrArraySize = 6,
            |d| d.MipLevels = 9,
            |d| d.Format = DXGI_FORMAT_R8G8B8A8_UNORM,
            |d| d.SampleDesc.Count = 4,
            |d| d.SampleDesc.Quality = 1,
            |d| d.Layout = D3D12_TEXTURE_LAYOUT_64KB_UNDEFINED_SWIZZLE,
            |d| d.Flags = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut other = base;
            change(&mut other);
            assert!(!equal(&base, &other), "field {i}");
        }
    }

    #[test]
    fn large_heaps_need_budget_and_room() {
        let roomy = card(14 << 30, 1 << 30);
        assert_eq!(select_block_size(None, None, false), BLOCK);
        assert_eq!(select_block_size(None, card(5 << 30, 0), false), BLOCK_COMPACT);
        assert_eq!(select_block_size(None, roomy, false), BLOCK_STREAMING);
        // Room under the target is under 4 GiB.
        assert_eq!(select_block_size(None, card(8 << 30, 5 << 30), false), BLOCK_COMPACT);
        assert_eq!(select_block_size(None, card(6 << 30, 8 << 30), false), BLOCK_COMPACT);
    }

    #[test]
    fn small_card_heaps_cut_every_texture_heap_at_32_mib() {
        let roomy = card(14 << 30, 1 << 30);
        // LARP_SMALL_CARD_HEAPS: 32 MiB even on a roomy card, budget or no figures.
        assert_eq!(select_block_size(None, roomy, true), BLOCK_COMPACT);
        assert_eq!(select_block_size(None, card(5 << 30, 0), true), BLOCK_COMPACT);
        assert_eq!(select_block_size(None, None, true), BLOCK_COMPACT);
        // An explicit LARP_TEX_BLOCK_MB still wins over the switch.
        assert_eq!(select_block_size(Some("64"), roomy, true), 64 << 20);
    }

    #[test]
    fn the_override_is_bounded() {
        let roomy = card(14 << 30, 1 << 30);
        assert_eq!(select_block_size(Some(" 8 "), roomy, false), 8 << 20);
        assert_eq!(select_block_size(Some("256"), None, false), 256 << 20);
        assert_eq!(select_block_size(Some("7"), None, false), BLOCK);
        assert_eq!(select_block_size(Some("257"), roomy, false), BLOCK_STREAMING);
        assert_eq!(select_block_size(Some("x"), None, false), BLOCK);
    }
}

#[cfg(test)]
mod retry_tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
    use std::sync::{Arc, Barrier, mpsc};
    use std::time::Duration;

    fn made() -> Option<Allocator> {
        Some(Allocator(std::ptr::null_mut()))
    }

    #[test]
    fn backoff_grows_and_clamps() {
        assert!(retry_due(0, 0, 0));
        assert!(retry_due(0, u32::MAX, 0));
        assert!(!retry_due(100, 1, 1099));
        assert!(retry_due(100, 1, 1100));
        assert!(!retry_due(1100, 2, 3099));
        assert!(retry_due(1100, 2, 3100));
        assert!(!retry_due(3100, 3, 7099));
        assert!(retry_due(3100, 3, 7100));
        assert_eq!(retry_delay_ms(0), RETRY_AFTER_MS);
        assert_eq!(retry_delay_ms(1), 1000);
        assert_eq!(retry_delay_ms(2), 2000);
        assert_eq!(retry_delay_ms(3), 4000);
        assert_eq!(retry_delay_ms(4), 8000);
        assert_eq!(retry_delay_ms(5), 16_000);
        assert_eq!(retry_delay_ms(6), 32_000);
        assert_eq!(retry_delay_ms(7), MAX_RETRY_AFTER_MS);
        assert_eq!(retry_delay_ms(64), MAX_RETRY_AFTER_MS);
        assert_eq!(retry_delay_ms(u32::MAX), MAX_RETRY_AFTER_MS);
    }

    #[test]
    fn success_on_the_first_try_is_kept() {
        let cell = AllocatorCell::new();
        let tries = AtomicUsize::new(0);
        assert!(cell
            .get_or_make(true, || 10, || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                made()
            })
            .is_some());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1);
        assert!(cell
            .get_or_make(true, || 20, || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                None
            })
            .is_some());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1);
    }

    #[test]
    fn failed_make_is_retried_after_backoff_and_made_one_is_kept() {
        let cell = AllocatorCell::new();
        let tries = AtomicUsize::new(0);
        let now = Cell::new(10);
        assert!(cell
            .get_or_make(true, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                None
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1);
        // Still resting: no new try is made.
        now.set(500);
        assert!(cell
            .get_or_make(true, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                None
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1);
        // Rested: tried again, and this make succeeds and is kept.
        now.set(1010);
        assert!(cell
            .get_or_make(true, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                made()
            })
            .is_some());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 2);
        now.set(2000);
        assert!(cell
            .get_or_make(true, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                None
            })
            .is_some());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 2);
        assert!(cell.get().is_some());
    }

    #[test]
    fn slow_failed_make_rests_a_full_rest_from_its_failure() {
        let cell = AllocatorCell::new();
        let tries = AtomicUsize::new(0);
        let now = Cell::new(10);
        // The make starts at t=10 and fails at t=1510.
        assert!(cell
            .get_or_make(true, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                now.set(now.get() + 1500);
                None
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1);
        // 490 ms after the failure (well past a rest from the start): still resting.
        now.set(2000);
        assert!(cell
            .get_or_make(true, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                made()
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1);
        // 999 ms after the failure: still resting.
        now.set(2509);
        assert!(cell
            .get_or_make(true, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                made()
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1);
        // A full rest after the failure: tried again, and kept.
        now.set(2510);
        assert!(cell
            .get_or_make(true, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                made()
            })
            .is_some());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 2);
    }

    #[test]
    fn failure_at_zero_timestamp_still_rests() {
        let cell = AllocatorCell::new();
        let tries = AtomicUsize::new(0);
        let now = Cell::new(0);
        assert!(cell
            .get_or_make(true, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                None
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1);
        // The stamp is max(1), so t=1000 is only 999 ms later: still resting.
        now.set(1000);
        assert!(cell
            .get_or_make(true, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                made()
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1);
        now.set(1001);
        assert!(cell
            .get_or_make(true, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                made()
            })
            .is_some());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 2);
    }

    #[test]
    fn repeated_failures_back_off_exponentially() {
        let cell = AllocatorCell::new();
        let tries = AtomicUsize::new(0);
        let now = Cell::new(10);
        let mut expected_rest = 1000u64;
        for failure in 1..=8u32 {
            let failed_at = now.get();
            assert!(cell
                .get_or_make(true, || now.get(), || {
                    tries.fetch_add(1, AtomicOrdering::Relaxed);
                    None
                })
                .is_none());
            assert_eq!(tries.load(AtomicOrdering::Relaxed), failure as usize);
            // One millisecond before the rest ends: no new try.
            now.set(failed_at + expected_rest - 1);
            assert!(cell
                .get_or_make(true, || now.get(), || {
                    tries.fetch_add(1, AtomicOrdering::Relaxed);
                    made()
                })
                .is_none());
            assert_eq!(tries.load(AtomicOrdering::Relaxed), failure as usize);
            // At the end of the rest: the next try is made.
            now.set(failed_at + expected_rest);
            expected_rest = (expected_rest * 2).min(MAX_RETRY_AFTER_MS);
        }
    }

    /// Concurrent placements wait for the first make and share its successful allocator;
    /// only one make runs, and no ask returns an early None while it is in flight.
    #[test]
    fn concurrent_arrivals_wait_for_and_share_the_made_allocator() {
        let cell = Arc::new(AllocatorCell::new());
        let makes = Arc::new(AtomicUsize::new(0));
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));

        let maker_cell = Arc::clone(&cell);
        let maker_makes = Arc::clone(&makes);
        let maker_entered = Arc::clone(&entered);
        let maker_release = Arc::clone(&release);
        let maker = std::thread::spawn(move || {
            maker_cell
                .get_or_make(true, || 10, || {
                    maker_makes.fetch_add(1, AtomicOrdering::Relaxed);
                    maker_entered.wait();
                    maker_release.wait();
                    made()
                })
                .map(|a| a as *const Allocator as usize)
        });
        entered.wait();

        let (tx, rx) = mpsc::channel();
        let workers_ready = Arc::new(Barrier::new(8));
        let workers: Vec<_> = (0..7)
            .map(|_| {
                let cell = Arc::clone(&cell);
                let tx = tx.clone();
                let workers_ready = Arc::clone(&workers_ready);
                std::thread::spawn(move || {
                    let _ = workers_ready.wait();
                    let result = cell
                        .get_or_make(true, || 10, || panic!("a placement must not start a second make"))
                        .map(|a| a as *const Allocator as usize);
                    tx.send(result).unwrap();
                })
            })
            .collect();
        drop(tx);
        let _ = workers_ready.wait();

        assert!(
            rx.recv_timeout(Duration::from_millis(250)).is_err(),
            "a concurrent placement waits for the make in flight instead of returning None"
        );
        release.wait();
        let published = maker.join().unwrap().expect("the first make publishes the allocator");
        let mut arrivals = Vec::new();
        for _ in 0..7 {
            arrivals.push(rx.recv_timeout(Duration::from_secs(5)).expect("every waiter returns"));
        }
        for worker in workers {
            worker.join().unwrap();
        }
        assert!(arrivals.iter().all(|got| *got == Some(published)), "every waiter gets the made allocator");
        assert_eq!(makes.load(AtomicOrdering::Relaxed), 1);
        assert_eq!(Some(published), cell.get().map(|a| a as *const Allocator as usize));
    }

    #[test]
    fn panicking_make_releases_the_making_slot() {
        let cell = AllocatorCell::new();
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = cell.get_or_make(true, || 10, || panic!("injected allocator make panic"));
        }));
        assert!(panic.is_err());
        assert!(cell.get_or_make(true, || 10, made).is_some());
    }

    /// A make that unwinds releases the reservation and wakes a waiting placement, which
    /// then makes the allocator.
    #[test]
    fn panicking_make_wakes_a_waiting_placement() {
        let cell = Arc::new(AllocatorCell::new());
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let maker_cell = Arc::clone(&cell);
        let maker = std::thread::spawn(move || {
            let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = maker_cell.get_or_make(true, || 10, || {
                    entered_tx.send(()).unwrap();
                    release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    panic!("injected allocator make panic");
                });
            }));
            assert!(panic.is_err());
        });
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let waiter_cell = Arc::clone(&cell);
        let (ready_tx, ready_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let waiter = std::thread::spawn(move || {
            ready_tx.send(()).unwrap();
            let result = waiter_cell
                .get_or_make(true, || 10, made)
                .map(|a| a as *const Allocator as usize);
            done_tx.send(result).unwrap();
        });
        ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            done_rx.recv_timeout(Duration::from_millis(250)).is_err(),
            "the waiter waits for the in-flight make"
        );
        release_tx.send(()).unwrap();
        maker.join().unwrap();
        let got = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        waiter.join().unwrap();
        let got = got.expect("the waiter retried and made the allocator");
        assert_eq!(Some(got), cell.get().map(|a| a as *const Allocator as usize));
    }

    /// A slow failing make wakes waiting placements, which see the new backoff and return
    /// None without making again; repeated failures back off from one to two seconds.
    #[test]
    fn failing_make_unblocks_waiters_into_backoff() {
        let cell = Arc::new(AllocatorCell::new());
        let tries = Arc::new(AtomicUsize::new(0));
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));

        let first_cell = Arc::clone(&cell);
        let first_tries = Arc::clone(&tries);
        let first_entered = Arc::clone(&entered);
        let first_release = Arc::clone(&release);
        let first = std::thread::spawn(move || {
            let _ = first_cell.get_or_make(true, || 100, || {
                first_tries.fetch_add(1, AtomicOrdering::Relaxed);
                first_entered.wait();
                first_release.wait();
                None
            });
        });
        entered.wait();

        let (tx, rx) = mpsc::channel();
        let workers_ready = Arc::new(Barrier::new(9));
        let workers: Vec<_> = (0..8)
            .map(|_| {
                let cell = Arc::clone(&cell);
                let tries = Arc::clone(&tries);
                let tx = tx.clone();
                let workers_ready = Arc::clone(&workers_ready);
                std::thread::spawn(move || {
                    let _ = workers_ready.wait();
                    let result = cell.get_or_make(true, || 100, || {
                        tries.fetch_add(1, AtomicOrdering::Relaxed);
                        None
                    });
                    tx.send(result.is_none()).unwrap();
                })
            })
            .collect();
        drop(tx);
        let _ = workers_ready.wait();

        assert!(
            rx.recv_timeout(Duration::from_millis(250)).is_err(),
            "waiters wait for the failing make to finish first"
        );
        release.wait();
        first.join().unwrap();
        let mut returned_while_failing = 0;
        for _ in 0..8 {
            let returned_none = rx.recv_timeout(Duration::from_secs(5)).expect("every waiter returns");
            assert!(returned_none, "a waiter gets None once the failed make's backoff is set");
            returned_while_failing += 1;
        }
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(returned_while_failing, 8);
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1, "waiters did not try again during backoff");

        // First failure at t=100: the first retry is due at t=1100.
        assert!(cell
            .get_or_make(true, || 1099, || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                None
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1);
        assert!(cell
            .get_or_make(true, || 1100, || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                None
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 2);

        // Second failure at t=1100: the next retry is due after two seconds.
        assert!(cell
            .get_or_make(true, || 3099, || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                None
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 2);
        assert!(cell
            .get_or_make(true, || 3100, || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                None
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 3);
    }

    /// Switch off: a failed make is cached for the run, as the old OnceLock<Option> did.
    #[test]
    fn retry_off_caches_a_failure_for_the_run() {
        let cell = AllocatorCell::new();
        let tries = AtomicUsize::new(0);
        let now = Cell::new(10);
        assert!(cell
            .get_or_make(false, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                None
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1);
        // No cooldown can bring it back while the switch is off.
        now.set(u64::MAX / 2);
        assert!(cell
            .get_or_make(false, || now.get(), || {
                tries.fetch_add(1, AtomicOrdering::Relaxed);
                made()
            })
            .is_none());
        assert_eq!(tries.load(AtomicOrdering::Relaxed), 1);
        assert!(cell.get().is_none());
    }

    /// Switch off: a successful make is kept and a concurrent caller waits for its result,
    /// as the old OnceLock::get_or_init did.
    #[test]
    fn retry_off_success_is_kept_and_waiters_block_until_made() {
        let cell = Arc::new(AllocatorCell::new());
        let makes = Arc::new(AtomicUsize::new(0));
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();

        let maker_cell = Arc::clone(&cell);
        let maker_makes = Arc::clone(&makes);
        let maker = std::thread::spawn(move || {
            maker_cell
                .get_or_make(false, || 10, || {
                    maker_makes.fetch_add(1, AtomicOrdering::Relaxed);
                    entered_tx.send(()).unwrap();
                    release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    made()
                })
                .map(|a| a as *const Allocator as usize)
        });
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let (started_tx, started_rx) = mpsc::channel();
        let (result_tx, result_rx) = mpsc::channel();
        let waiter_cell = Arc::clone(&cell);
        let waiter = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            let result = waiter_cell
                .get_or_make(false, || 10, || panic!("the waiter must not make a second allocator"))
                .map(|a| a as *const Allocator as usize);
            result_tx.send(result).unwrap();
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        // While the make is in flight, the old path blocks the waiter.
        assert!(result_rx.recv_timeout(Duration::from_millis(250)).is_err());

        release_tx.send(()).unwrap();
        let published = maker.join().unwrap().expect("the first make publishes the allocator");
        let waited = result_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        waiter.join().unwrap();
        assert_eq!(waited, Some(published));
        assert_eq!(makes.load(AtomicOrdering::Relaxed), 1);
        assert!(cell.get_or_make(false, || 10, || panic!("cached")).is_some());
    }
}
