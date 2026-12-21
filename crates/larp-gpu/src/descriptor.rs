//! Descriptor heaps: zeroed memory, with handles that are plain addresses
//! (CPU and GPU alike, as on the console).
//!
//! Descriptor sizes: views 32 bytes and samplers 16, the size of RDNA 2's
//! image and sampler descriptors, so a title that copies descriptors itself
//! moves whole ones. Render target and depth views are ours alone; 128 bytes
//! leaves room for whatever stride a title assumes.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use crate::object::{self, DESCRIPTOR_HEAP, E_INVALIDARG, HRESULT, Iid, Object, Table, This, guid};
use crate::resource::{Memory, PAGEABLE_IIDS};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

pub(crate) mod bound;
mod entries;
pub(crate) mod host;
mod setnames;
pub(crate) mod stage;

/// Offline translation as on a host whose view heap ends in the null slot
/// `null_slot`: the translator gets the two clamps the game sets from its
/// heap (`host::probe_view_limit`), the heap's null slot and the end of the
/// title's slots.
pub fn translate_as_host(null_slot: u32) {
    larp_shader::emit::set_view_heap_limit(null_slot);
    larp_shader::emit::set_view_title_limit(host::title_end(null_slot.saturating_add(1)));
}

const HEAP_IIDS: [Iid; 4] = [
    guid(
        0x8efb471d,
        0x616c,
        0x4f49,
        [0x90, 0xf7, 0x12, 0x7b, 0xb7, 0x63, 0xfa, 0x51],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeapDesc {
    kind: u32,
    count: u32,
    flags: u32,
    nodes: u32,
}

impl HeapDesc {
    fn shader_visible(&self) -> bool {
        self.flags & SHADER_VISIBLE != 0 && matches!(self.kind, VIEWS_KIND | SAMPLERS)
    }
}

/// Newer titles (the title) pass the description followed by
/// memory of their own for the descriptors: an address and its size in
/// bytes, or a null address to have the heap allocate (inferred from the
/// title's call sites; older titles pass the plain description).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Placement {
    address: u64,
    size: u64,
}

#[repr(C)]
pub(crate) struct Heap {
    object: Object,
    desc: HeapDesc,
    /// The first descriptor: in `memory`, or in the title's own memory.
    pub(crate) start: u64,
    memory: Option<Memory>,
    /// Shader-visible view and sampler heaps get a host heap with the same
    /// descriptor order when a draw first uses them (decision 0007, step
    /// 3); slots written before wait in `pending`.
    host: OnceLock<Option<host::HostHeap>>,
    pending: Mutex<Vec<u32>>,
    /// Retry-on (LARP_DESCRIPTOR_HEAP_RETRY) making reservation and its wake:
    /// one make at a time, outside pending; concurrent asks wait here and
    /// share the maker's result, as the old blocking get_or_init made them.
    making: Mutex<bool>,
    freed: Condvar,
    /// Retry-on failure backoff: the last failed make's completion time
    /// (0: never failed) and the consecutive failure count.
    last_fail_ms: AtomicU64,
    failures: AtomicU32,
}

/// LARP_DESCRIPTOR_HEAP_RETRY (default off: only an explicit 1/on/true/yes,
/// trimmed and any case, enables it; unset, 0, off or anything else restores
/// the old behaviour exactly): a failed host descriptor heap make is not
/// cached for the run but retried after an exponential backoff. The field
/// stays the old OnceLock<Option<HostHeap>>: retry-on publishes only a
/// made heap, so a failure leaves the cell empty and its queued writes kept.
/// Adapted from larpcity PR #4942 (saurabhbhoir456), GPL-3.0-or-later; that
/// PR is unmerged upstream, so this ships opt-in, not cherry-picked.
pub(crate) fn retry_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = retry_value(std::env::var_os("LARP_DESCRIPTOR_HEAP_RETRY").as_deref());
        tracing::info!(on, "perf: a failed host descriptor heap make is retried with backoff (LARP_DESCRIPTOR_HEAP_RETRY)");
        on
    })
}

/// Whether a value for LARP_DESCRIPTOR_HEAP_RETRY explicitly turns retry on.
fn retry_value(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|v| v.to_str())
        .map(str::trim)
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
}

/// The base rest after a failed host heap make and its cap, as in texheap's retry.
const RETRY_AFTER_MS: u64 = 1000;
const MAX_RETRY_AFTER_MS: u64 = 60_000;

/// The delay after consecutive failed makes: 1, 2, 4, ... seconds, capped.
fn retry_delay_ms(failures: u32) -> u64 {
    let shift = failures.saturating_sub(1).min(6);
    RETRY_AFTER_MS.saturating_mul(1u64 << shift).min(MAX_RETRY_AFTER_MS)
}

/// Whether a make may be tried at now_ms (last failure 0: never failed).
fn retry_due(last_fail_ms: u64, failures: u32, now_ms: u64) -> bool {
    last_fail_ms == 0 || now_ms.saturating_sub(last_fail_ms) >= retry_delay_ms(failures)
}

/// Queues one pending write in O(1), collapsing duplicates only once the
/// queue passes twice the heap's count, so a permanently failing make (whose
/// heap never publishes, so writes keep queueing) cannot grow pending
/// without bound. Below the bound order and duplicates are kept as pushed.
fn queue_pending(pending: &mut Vec<u32>, count: u32, index: u32) {
    pending.push(index);
    if pending.len() as u64 > 2 * u64::from(count) {
        pending.sort_unstable();
        pending.dedup();
    }
}

/// Owns the making reservation while the slow make runs without pending.
/// Releases it (and wakes waiters) even if the make unwinds.
struct HeapMakingGuard<'a>(&'a Mutex<bool>, &'a Condvar);

impl Drop for HeapMakingGuard<'_> {
    fn drop(&mut self) {
        let mut making = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *making = false;
        drop(making);
        self.1.notify_all();
    }
}

/// The host heap cell's one make. 'make' runs outside pending (and outside
/// the making mutex) when retry is on; 'replay' runs under pending on a made
/// value, draining the queued writes into it. Retry off is the old path
/// exactly: pending is held across the make and get_or_init, so a failure is
/// cached as Some(None) for the run. Retry on: a failed make leaves the cell
/// empty and pending intact, records the failure (clock read after the make,
/// so the rest is measured from its completion) and rests before the next
/// try; concurrent asks wait for the make in flight and share its result,
/// success publishing under pending so no queued write is stranded behind
/// the replay.
#[allow(clippy::too_many_arguments)]
fn make_or_retry<'a, T>(
    cell: &'a OnceLock<Option<T>>,
    making_mutex: &Mutex<bool>,
    freed: &Condvar,
    last_fail_ms: &AtomicU64,
    failures: &AtomicU32,
    pending: &Mutex<Vec<u32>>,
    retry: bool,
    now: impl Fn() -> u64,
    make: impl FnOnce() -> Option<T>,
    replay: impl Fn(&T, &mut Vec<u32>),
) -> Option<&'a T> {
    if let Some(h) = cell.get() {
        return h.as_ref();
    }
    if !retry {
        let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
        return cell
            .get_or_init(|| {
                let value = make()?;
                replay(&value, &mut pending);
                Some(value)
            })
            .as_ref();
    }
    if !retry_due(last_fail_ms.load(Ordering::Acquire), failures.load(Ordering::Relaxed), now()) {
        return None;
    }
    let mut making = making_mutex.lock().unwrap_or_else(|e| e.into_inner());
    while *making {
        making = freed.wait(making).unwrap_or_else(|e| e.into_inner());
        if let Some(h) = cell.get() {
            return h.as_ref();
        }
    }
    if let Some(h) = cell.get() {
        return h.as_ref();
    }
    // The maker we waited on may have failed and set the backoff meanwhile.
    if !retry_due(last_fail_ms.load(Ordering::Acquire), failures.load(Ordering::Relaxed), now()) {
        return None;
    }
    *making = true;
    drop(making);
    let _making = HeapMakingGuard(making_mutex, freed);
    if let Some(h) = cell.get() {
        return h.as_ref();
    }
    match make() {
        Some(value) => {
            failures.store(0, Ordering::Relaxed);
            last_fail_ms.store(0, Ordering::Release);
            let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
            replay(&value, &mut pending);
            // Published under pending: a writer that saw the cell empty
            // rechecks under this lock and mirrors directly instead of
            // queueing behind the drain.
            let _ = cell.set(Some(value));
            drop(pending);
            cell.get().and_then(Option::as_ref)
        }
        None => {
            let _ = failures.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |f| Some(f.saturating_add(1)));
            last_fail_ms.store(now().max(1), Ordering::Release);
            None
        }
    }
}

/// A descriptor write under pending: mirrors into the published heap if there
/// is one; queues while the cell is empty (bounded by queue_pending when
/// retry is on); does nothing for the cached failure Some(None) that
/// switch-off leaves behind, as the old code did.
fn mirror_or_queue<T>(
    cell: &OnceLock<Option<T>>,
    pending: &Mutex<Vec<u32>>,
    count: u32,
    retry: bool,
    index: u32,
    mirror: impl FnOnce(&T),
) {
    let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
    match cell.get() {
        None => {
            if retry {
                queue_pending(&mut pending, count, index);
            } else {
                pending.push(index);
            }
        }
        Some(Some(host)) => {
            drop(pending);
            mirror(host);
        }
        Some(None) => {}
    }
}

pub(crate) fn heap<'a>(this: This) -> &'a Heap {
    // SAFETY: called from descriptor heap methods only.
    unsafe { &*this.cast::<Heap>() }
}

impl Heap {
    /// Whether this is a sampler heap.
    pub(crate) fn samplers(&self) -> bool {
        self.desc.kind == SAMPLERS
    }

    /// Whether this heap gets a host heap at all: shader-visible view or
    /// sampler heap. The draw bind guard asks the same question.
    pub(crate) fn host_eligible(&self) -> bool {
        self.desc.shader_visible()
    }

    /// The host heap, made on first use from what the title wrote so far.
    /// Made late because a host view heap the size of the title's
    /// costs over 100 MB of commit, which its boot needs for its page pool.
    /// With LARP_DESCRIPTOR_HEAP_RETRY off this is the old code exactly: one
    /// get_or_init under pending, a failed make cached as Some(None) for the
    /// run. On, a failed make leaves the cell empty and rests before a retry
    /// (make_or_retry); callers see None either way while no heap is published.
    pub(crate) fn host(&self) -> Option<&host::HostHeap> {
        if let Some(h) = self.host.get() {
            return h.as_ref();
        }
        if !self.host_eligible() {
            return None;
        }
        // Eligible kinds (views, samplers) always have a step.
        let step = u64::from(increment(self.desc.kind)?);
        make_or_retry(
            &self.host,
            &self.making,
            &self.freed,
            &self.last_fail_ms,
            &self.failures,
            &self.pending,
            retry_on(),
            crate::host::now_ms,
            || {
                let first_failure = self.failures.load(Ordering::Relaxed) == 0;
                host::HostHeap::new(self.samplers(), self.desc.count, first_failure)
            },
            |h, pending| {
                for i in pending.drain(..) {
                    h.mirror(i, self.start + u64::from(i) * step, false);
                }
            },
        )
    }

    /// The handle of descriptor `index` of this heap.
    pub(crate) fn handle(&self, index: u32) -> Option<u64> {
        let step = u64::from(increment(self.desc.kind)?);
        (index < self.desc.count).then(|| self.start + u64::from(index) * step)
    }

    /// The descriptor index of `handle` in this heap, if it lies in it.
    pub(crate) fn index(&self, handle: u64) -> Option<u32> {
        let step = u64::from(increment(self.desc.kind)?);
        let at = handle.checked_sub(self.start)?;
        let index = at / step;
        (index < u64::from(self.desc.count)).then_some(index as u32)
    }

    /// The handle past this heap's last descriptor (its start for a kind
    /// with no step, where [`Heap::index`] finds none). A handle at or past
    /// the start lies in the heap exactly when it is below this: for
    /// integers, floor((handle - start) / step) < count is
    /// handle - start < step * count. A run of handles from one that lies in
    /// the heap is so tested with no division.
    pub(crate) fn end(&self) -> u64 {
        increment(self.desc.kind).map_or(self.start, |step| self.start + u64::from(step) * u64::from(self.desc.count))
    }

    /// Whether this heap's memory is ours (`Memory::zeroed`), rather than the
    /// title's placed memory.
    pub(crate) fn owns_memory(&self) -> bool {
        self.memory.is_some()
    }

    /// The handle range of a shader-visible view heap, for fault-safe lookups
    /// into the heap's descriptor records (`view_safe`): `(start, end)`, or
    /// `None` for any other heap or one with no start.
    pub(crate) fn checked_view_bounds(&self) -> Option<(u64, u64)> {
        if self.desc.kind != VIEWS_KIND || self.desc.flags & SHADER_VISIBLE == 0 || self.start == 0 {
            return None;
        }
        let step = u64::from(increment(VIEWS_KIND)?);
        let bytes = step.checked_mul(u64::from(self.desc.count))?;
        let end = self.start.checked_add(bytes)?;
        (end > self.start).then_some((self.start, end))
    }
}

const VIEWS_KIND: u32 = 0;
const SAMPLERS: u32 = 1;
const SHADER_VISIBLE: u32 = 1;

#[cfg(test)]
pub(crate) fn test_view_heap() -> Box<Heap> {
    Box::new(Heap { object: Object::new(&FUNCTIONS),
        desc: HeapDesc { kind: VIEWS_KIND, count: 32, flags: SHADER_VISIBLE, nodes: 0 },
        start: 0, memory: None, host: Default::default(), pending: Default::default(),
        making: Default::default(), freed: Condvar::new(), last_fail_ms: Default::default(), failures: Default::default() })
}

/// Shader-visible heaps by address range, for mirroring descriptor writes:
/// start, end, heap. Changed when a heap is made or dropped, and held by
/// [`release_dynamic`] over its use of one.
static SHADER_HEAPS: ShaderHeaps = ShaderHeaps {
    ranges: std::sync::RwLock::new(Vec::new()),
    generation: AtomicU64::new(0),
};

type HeapRanges = Vec<(u64, u64, usize)>;

#[derive(Default)]
struct ShaderHeaps {
    ranges: std::sync::RwLock<HeapRanges>,
    generation: AtomicU64,
}

#[derive(Default)]
struct HeapSnapshot {
    ranges: HeapRanges,
    generation: u64,
}

/// [`SHADER_HEAPS`]' ranges as of its last change, for [`shader_slot`] with
/// `LARP_DESC_SNAPSHOT_RELEASE` off: every recording thread asks at every
/// descriptor the title writes, and a lock's count, even one only read, is a
/// line of memory they pass between them. A list is published whole and
/// stays for the run (a reader may be in it): one for each heap made or
/// dropped, a few a run. A reader in an older list may find a heap dropped
/// since, where the lock had the drop wait for it: only for a descriptor the
/// title writes into a heap it is releasing, whose callers used the heap past
/// the lock as well. With the switch on (the default) this leaked list is
/// not published: each recording thread reuses a range buffer and refreshes
/// it under the read lock only when the generation changes (VODKA pull
/// request 2886), so a heap make or drop no longer leaks a boxed copy.
static SHADER_HEAPS_READ: std::sync::atomic::AtomicPtr<Vec<(u64, u64, usize)>> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// Whether dropping this heap updates the registry: with the snapshot
/// release off, every drop does (the old behaviour, leaked list and all);
/// on, only a shader-visible heap ever entered it, so only its drop does.
fn heap_drop_unregisters(desc: &HeapDesc, snapshot_release: bool) -> bool {
    !snapshot_release || desc.shader_visible()
}

impl ShaderHeaps {
    fn read(&self) -> std::sync::RwLockReadGuard<'_, HeapRanges> {
        self.ranges.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes the ranges by `f` under the write lock. On (snapshot
    /// release): publishes a bumped generation under that same lock. Off:
    /// leaks a boxed copy of the whole list and publishes it, as before.
    fn change(&self, f: impl FnOnce(&mut HeapRanges), snapshot_release: bool) {
        let mut ranges = self.ranges.write().unwrap_or_else(|e| e.into_inner());
        f(&mut ranges);
        if snapshot_release {
            let next = self.generation.load(Ordering::Relaxed).saturating_add(1);
            self.generation.store(next, Ordering::Release);
        } else {
            let read = Box::leak(Box::new(ranges.clone()));
            SHADER_HEAPS_READ.store(read, Ordering::Release);
        }
    }

    /// Each recording thread reuses one buffer. Take the read lock only on
    /// a change, keeping the lock's reader count off the descriptor write path.
    fn find(&self, handle: u64, snapshot: &mut HeapSnapshot) -> Option<usize> {
        let generation = self.generation.load(Ordering::Acquire);
        // Never let a generation wrap and validate a stale heap address.
        if snapshot.generation != generation || generation == u64::MAX {
            self.refresh(snapshot);
        }
        containing_heap(&snapshot.ranges, handle)
    }

    // Copy the ranges and their generation under the same lock. A writer
    // may already have advanced beyond the generation we saw in find.
    #[cold]
    fn refresh(&self, snapshot: &mut HeapSnapshot) {
        let ranges = self.read();
        snapshot.ranges.clone_from(&ranges);
        snapshot.generation = self.generation.load(Ordering::Relaxed);
    }
}

/// Whether the record at `handle` names a view of a resource that is still alive (not one the title released).
pub(crate) fn alive_view(handle: u64) -> bool {
    let [tag, i, generation] = read_record::<3>(handle);
    tag == VIEW_TAG && view_at(i, generation).is_some()
}

/// Slots let go of since the start (`LARP_ALIAS_LET_GO`), for a log line.
static LET_GO_SLOTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many mirrored slots have been let go of since the start (`LARP_ALIAS_LET_GO`).
#[cfg(any(test, feature = "diagnostics"))]
pub(crate) fn let_go_slots_total() -> u64 {
    LET_GO_SLOTS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Lets go of mirrored slots still keeping host copies of superseded alias-pool layouts once every submission
/// started before the supersede has finished (`LARP_ALIAS_LET_GO`; `crate::poolheap::let_go_ready`). Called by
/// the thread that submits, before a submission starts: no earlier submission is then in the air, so making a
/// slot null again cannot change a descriptor an in-flight list reads. A slot is made again from its record;
/// where the record names the resource the title released, that makes the slot null and drops the kept
/// reference, and the old layout's heap can go with its last copy.
pub(crate) fn let_go_superseded() {
    if !crate::poolheap::let_go_on() {
        return;
    }
    let finished = crate::host::submissions().1;
    let ready: std::collections::HashSet<usize> = crate::poolheap::let_go_ready(finished).into_iter().collect();
    if ready.is_empty() {
        return;
    }
    let ranges = SHADER_HEAPS.read();
    let mut n = 0usize;
    for &(_start, _end, at) in ranges.iter() {
        // SAFETY: a heap in the registry is alive while the registry lock is held.
        let Some(h) = (unsafe { (at as *const Heap).as_ref() }) else { continue };
        let Some(Some(host)) = h.host.get() else { continue };
        n += host.let_go_slots(&ready, h);
    }
    drop(ranges);
    if n > 0 {
        let total = LET_GO_SLOTS.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed) + n as u64;
        tracing::debug!(slots = n, total, "alias pool let go: stale mirrored slots made null again, dropping their hold on superseded layouts");
    }
}

fn containing_heap(ranges: &[(u64, u64, usize)], handle: u64) -> Option<usize> {
    let &(_, _, at) = ranges
        .iter()
        .find(|&&(start, end, _)| (start..end).contains(&handle))?;
    Some(at)
}

/// Changes [`SHADER_HEAPS`] by `f` and publishes it (see
/// [`ShaderHeaps::change`]).
fn shader_heaps_change(f: impl FnOnce(&mut HeapRanges)) {
    SHADER_HEAPS.change(f, crate::perf_flags::desc_snapshot_release());
}

/// The shader-visible heap holding `handle`, and the descriptor's index.
fn shader_slot<'a>(handle: u64) -> Option<(&'a Heap, u32)> {
    let at = if crate::perf_flags::desc_snapshot_release() {
        thread_local! {
            static LOCAL: std::cell::RefCell<HeapSnapshot> = const {
                std::cell::RefCell::new(HeapSnapshot { ranges: Vec::new(), generation: 0 })
            };
        }
        LOCAL
            .try_with(|local| SHADER_HEAPS.find(handle, &mut local.borrow_mut()))
            .unwrap_or_else(|_| {
                // Thread-local destruction may already have run.
                containing_heap(&SHADER_HEAPS.read(), handle)
            })?
    } else {
        // SAFETY: null, or a list published for the run.
        let heaps = unsafe { SHADER_HEAPS_READ.load(Ordering::Acquire).as_ref() }?;
        containing_heap(heaps, handle)?
    };
    // SAFETY: a heap is in the list until it is dropped, and the title
    // writes no descriptor into a heap it is releasing. With the snapshot
    // release on, the snapshot copies addresses only; as before, callers
    // must keep the heap live throughout access to its descriptors.
    let heap = unsafe { &*(at as *const Heap) };
    Some((heap, heap.index(handle)?))
}

/// Makes the host descriptor for what the title wrote at `handle`, if it
/// is in a shader-visible heap.
fn mirror(handle: u64, by: host::By) {
    let Some((heap, index)) = shader_slot(handle) else {
        return;
    };
    // The host heap is there (it is published once, after the writes that
    // waited were replayed, [`Heap::host`]): nothing waits, and the lock
    // over the waiting writes is not taken.
    if let Some(host) = heap.host.get() {
        if let Some(host) = host {
            host.mirror_by(index, handle, by);
        }
        return;
    }
    // Under pending: mirrors if the maker published meanwhile, queues while
    // no host heap is there (bounded when retry is on), and does nothing
    // for a cached failure, as before.
    mirror_or_queue(&heap.host, &heap.pending, heap.desc.count, retry_on(), index, |host| {
        host.mirror_by(index, handle, by);
    });
}

/// Makes the host slot for the record at `handle` now, inside a
/// submission's drain (`crate::texevents`: after the copy of what it shows
/// is submitted, or once a slot held on what it showed may show it, or its
/// hold ended), or, on the thread that does it, as `crate::slotfree` gives
/// a freed slot back to the title's pool
/// (`crate::texevents::slot_returning`: its record names no view, and the
/// slot is made null).
pub(crate) fn mirror_now(handle: u64) {
    mirror(handle, host::By::Drain);
}

/// The title is about to give the view slot at `handle` back to its pool
/// of single views (`desc_view_pool_free`), which has not run yet: what the
/// slot showed of the texture registry is over (`crate::texevents`
/// `slot_freed`), told before the free because the pool gives the slot to
/// the next view made on any thread. While `crate::slotfree` holds frees
/// back from the pool, a slot holding a buffer view keeps it until the
/// slot goes back ([`view_slot_returning`]; `host::HostHeap::buffer_slot_freeing`).
pub fn view_slot_freeing(handle: u64) {
    crate::texevents::slot_freed(handle);
    if crate::slotfree::active()
        && let Some((heap, index)) = shader_slot(handle)
        && let Some(Some(host)) = heap.host.get()
    {
        host.buffer_slot_freeing(index);
    }
}

/// The title gave the view slot at `handle` back to its pool of single
/// views (`desc_view_pool_free`), with no device call, and the first word
/// of the slot's record, where our tag is, was cleared for it
/// (`crate::slotfree`, which holds the slot back from the pool and lets the
/// title's function store the free list's link there later). The record
/// names no view from there on ([`view`]), and this is the only word of
/// it: what keeps, from pass to pass, what a slot
/// holding a buffer view reads (`crate::draw`'s pass over the buffer views
/// shaders pick by index) is told the slot changed, at once or, for a slot
/// held back from the pool ([`view_slot_freeing`]), when it goes back.
pub fn view_slot_freed(handle: u64) {
    if let Some((heap, index)) = shader_slot(handle)
        && let Some(Some(host)) = heap.host.get()
    {
        host.buffer_slot_freed(index);
    }
}

/// `crate::slotfree` is about to give the view slot at `handle` back to
/// the title's pool: a host slot that still holds a host resource is made
/// from its record, which names no view (null), and lets the resource go.
/// The lists that could pick the slot by an index have run by then, which
/// is all the slot held the resource for, and no view is written in it
/// until the pool has it again. A slot that showed a texture of
/// `crate::texevents`' registry was made so just before
/// (`crate::texevents::slot_returning`); this is for every other: without
/// it a slot that showed a texture object held it until the pool handed the
/// slot out again. The title releases every render-size target at a change
/// of its settings and makes the new ones while the old slots still wait
/// here, so in other slots, and the old targets' memory stayed. A buffer
/// view slot's hold ends first (`host::HostHeap::buffer_slot_returning`), so
/// the making finds it over, and the next pass over the buffer views picked
/// by index finds the slot changed.
pub(crate) fn view_slot_returning(handle: u64) {
    if let Some((heap, index)) = shader_slot(handle)
        && let Some(Some(host)) = heap.host.get()
    {
        if crate::slotfree::hold_buffer_slots() {
            host.buffer_slot_returning(index);
        }
        if host.keeps(index) {
            if crate::perf_flags::submit_fast() {
                // The heap is already materialized and the slot is still ours.
                let _ = host.mirror_by(index, handle, host::By::Drain);
            } else {
                mirror_now(handle);
            }
        }
    }
}

/// Makes the host slot for the record at `handle` again, whatever it was
/// made from (`crate::rt`: a structure view whose top level was built
/// since; a submission's drain: a slot that shows a loaded handle whose
/// levels it sent), as `by` makes it.
pub(crate) fn remake(handle: u64, by: host::By) {
    let Some((heap, index)) = shader_slot(handle) else {
        return;
    };
    if let Some(Some(host)) = heap.host.get() {
        host.remake(index, handle, by);
    }
}

/// After settling, recheck only queued slots in still-live heaps. The
/// registry pins their record storage through the stripe-protected make.
pub(crate) fn rebind_pending(fresh: &mut host::Refreshes) {
    if !crate::perf_flags::desc_submit_rebind() {
        return;
    }
    let live = SHADER_HEAPS.read();
    for &(_, _, at) in live.iter() {
        // SAFETY: dropping a registered heap must first take the write lock.
        let heap = unsafe { &*(at as *const Heap) };
        if let Some(Some(host)) = heap.host.get() {
            host.rebind_pending(heap, fresh);
        }
    }
}

/// The title address of the top level that the structure view at `handle`
/// names, if a shader-visible heap holds one there.
pub(crate) fn structure_view_at(handle: u64) -> Option<u64> {
    shader_slot(handle)?;
    view(handle).as_ref().and_then(structure_address)
}

/// The title address of the top level a structure view (a shader view of
/// dimension 11, `D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE`)
/// names: description words 4 and 5.
pub(crate) fn structure_address(view: &View) -> Option<u64> {
    match view {
        View::Shader(_, Some(d)) if d[1] == 11 => Some(u64::from(d[4]) | u64::from(d[5]) << 32),
        _ => None,
    }
}

/// Makes the host slot behind `handle` null if it shows `texture`, a
/// texture whose memory the title released, at the end of the slot's
/// linger (`crate::texevents::lingered`), and the linger is still over
/// (`host::HostHeap::unmake_shown`). True if it did.
pub(crate) fn unmake_shown(handle: u64, texture: &windows::Win32::Graphics::Direct3D12::ID3D12Resource) -> bool {
    let Some((heap, index)) = shader_slot(handle) else {
        return false;
    };
    match heap.host.get() {
        Some(Some(host)) => host.unmake_shown(index, handle, texture),
        _ => false,
    }
}

/// Gives back dynamic slots of the host heap behind the title heap at
/// `heap`, if that heap still exists.
pub(crate) fn release_dynamic(heap: usize, first: u32, n: u32) {
    let heaps = SHADER_HEAPS.read();
    if heaps.iter().any(|&(_, _, h)| h == heap)
        // SAFETY: registered heaps are live (removed when dropped).
        && let Some(Some(host)) = unsafe { &*(heap as *const Heap) }.host.get()
    {
        host.release(first, n);
    }
}

impl Drop for Heap {
    fn drop(&mut self) {
        // On (snapshot release) only a shader-visible heap ever entered
        // the registry, so a render target or depth heap's drop copies
        // and publishes nothing; off every drop publishes, as before.
        if heap_drop_unregisters(&self.desc, crate::perf_flags::desc_snapshot_release()) {
            let at = std::ptr::from_ref::<Heap>(self) as usize;
            shader_heaps_change(|heaps| heaps.retain(|&(_, _, h)| h != at));
        }
        // Both caches are keyed by the HostHeap's address, which a later
        // Box<Heap> may reuse. Drop them before this heap's fields go.
        if let Some(Some(host)) = self.host.get() {
            crate::draw::forget_heap(host);
            crate::memory::forget_heap(host);
        }
    }
}

/// Bytes per descriptor, by heap type (views, samplers, render targets,
/// depth).
fn increment(kind: u32) -> Option<u32> {
    [32, 16, 128, 128].get(kind as usize).copied()
}

/// Device method.
pub(crate) extern "system" fn increment_size(_: This, kind: u32) -> u32 {
    increment(kind).unwrap_or(0)
}

/// What our render target views hold: the resource and the view
/// description, turned into a host view when a command uses them.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct RtvRecord {
    tag: u32,
    described: u32,
    pub(crate) resource: This,
    desc: [u32; 6],
}
// SAFETY: plain words; `resource` is a title object's address, never
// followed through the record itself (a draw state keeps the records of
// the targets it set, and spare states are shared between threads).
unsafe impl Send for RtvRecord {}
const RTV_TAG: u32 = u32::from_le_bytes(*b"vRTV");
const _: () = assert!(size_of::<RtvRecord>() <= 112);

impl RtvRecord {
    /// The view description in the host's type (the same layout).
    pub(crate) fn desc(
        &self,
    ) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_RENDER_TARGET_VIEW_DESC> {
        const TEXTURE_2D: u32 = 4;
        self.host_desc(TEXTURE_2D)
    }

    /// The depth view description in the host's type (the same layout).
    pub(crate) fn depth_desc(
        &self,
    ) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_DEPTH_STENCIL_VIEW_DESC> {
        const TEXTURE_2D: u32 = 3;
        self.host_desc(TEXTURE_2D)
    }

    /// The description words as a host type, the format as the host has it.
    /// Without one, a typeless host copy gets a 2D view (`dimension`) in
    /// the title's format, which the host needs spelled out.
    fn host_desc<T>(&self, dimension: u32) -> Option<T> {
        assert!(size_of::<T>() <= size_of::<[u32; 6]>());
        let mut words = if self.described != 0 {
            self.desc
        } else {
            [
                crate::resource::view_format(self.resource)?,
                dimension,
                0,
                0,
                0,
                0,
            ]
        };
        // A target or depth view: of a target, in its stand-in format.
        words[0] = crate::resource::target_format(crate::resource::pc_format(words[0]));
        // SAFETY: both host view descriptions are 24 bytes in this layout.
        Some(unsafe { (&raw const words).cast::<T>().read_unaligned() })
    }
}

/// Device method: records the view at `handle` (descriptor memory).
pub(crate) extern "system" fn create_rtv(
    _: This,
    resource: This,
    desc: *const [u32; 6],
    handle: u64,
) {
    if handle == 0 {
        return;
    }
    // SAFETY: the title passes a description or null.
    let described = unsafe { desc.as_ref() };
    let record = RtvRecord {
        tag: RTV_TAG,
        described: u32::from(described.is_some()),
        resource,
        desc: described.copied().unwrap_or_default(),
    };
    // SAFETY: the handle is a descriptor slot, at least 112 bytes.
    unsafe { (handle as *mut RtvRecord).write_unaligned(record) };
}

/// Device method: a depth view, recorded as render target views are.
pub(crate) extern "system" fn create_dsv(
    this: This,
    resource: This,
    desc: *const [u32; 6],
    handle: u64,
) {
    create_rtv(this, resource, desc, handle);
    if handle != 0 {
        // SAFETY: just written by `create_rtv`.
        unsafe { (handle as *mut u32).write_unaligned(DSV_TAG) };
    }
}
const DSV_TAG: u32 = u32::from_le_bytes(*b"vDSV");

/// A shader view or sampler as the title described it (descriptions in the
/// host's layout, kept as words), for the host to build its own from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum View {
    /// Constant buffer: GPU address and size.
    Constant(u64, u32),
    /// Shader resource: resource, description (none: the resource's own).
    Shader(usize, Option<[u32; 10]>),
    /// Unordered access: resource, counter resource, description.
    Unordered(usize, usize, Option<[u32; 10]>),
    Sampler([u32; 13]),
    /// The console's own sampler description: flags, filters per axis,
    /// addressing, LOD and anisotropy settings, border color, then
    /// console-only tuning words.
    ConsoleSampler([u32; 27]),
    /// A view of memory without a resource object: whether it is unordered
    /// access, the resource description, then the view's (the plain one
    /// followed by the memory address and console fields).
    Placed(bool, [u32; 14], [u32; 16]),
}

impl View {
    /// Whether the view reads buffer memory (constant buffers, buffer views
    /// of resources or of memory): such views get host slots only for
    /// draws. So does an unordered-access view of a texture the title
    /// placed, which gets no host view on any path (`host::make`).
    pub(crate) fn is_buffer(&self) -> bool {
        const BUFFER: u32 = 1;
        match self {
            // A shader view of a texture the title placed has its host
            // texture whenever its record is there: the registry's
            // (`crate::texevents`), or the texture of the object at its
            // memory (`host::placed_texture`), whose bytes come at that
            // object's statements or from the card. Its slot is made at
            // the write.
            View::Placed(unordered, resource, _) => *unordered || resource[0] == BUFFER,
            View::Constant(..) => true,
            View::Shader(r, _) | View::Unordered(r, _, _) => {
                crate::resource::buffer_bytes(*r as This).is_some()
            }
            View::Sampler(_) | View::ConsoleSampler(_) => false,
        }
    }
}

/// Every distinct view in use; a descriptor holds a tag, an index into it
/// and the entry's generation, which survive titles copying descriptors as
/// bytes. A view of a resource lives as long as the resource: when the
/// title releases it, its entries are freed for reuse under a new
/// generation, so descriptors (and host slots made from them) naming the
/// old one go stale instead of naming whatever is made at the same address
/// next.
///
/// Views without a resource object have nothing that releases them, and a
/// title copies descriptors as bytes, so nothing says when the last
/// descriptor naming an entry is gone: such entries were kept for the run.
/// The title writes some 14,000 constant buffer views a frame,
/// each at the address its constants have that frame: 2,450,139 entries
/// after four minutes of play, 1,047 MB with the index, and 11,000 more
/// every second. So the two kinds that carry an address are not
/// entries any more: their records name them whole ([`constant_words`],
/// [`placed_words`]), and the table holds only what is bounded: views of
/// resource objects (freed with the resource), samplers (as many as there
/// are sampler states), and the shapes of placed views (their descriptions
/// without the address: as many as the title has kinds of textures and
/// sizes of buffers, however often it moves them).
enum ViewIndexEntry {
    Single(u32),
    Collisions(Box<[u32]>),
}

/// The views' table as the index reads it: the view entry `i` holds, none
/// if the entry is free.
trait ViewList {
    fn view_of(&self, i: u32) -> Option<&View>;
}

impl ViewList for entries::Entries {
    fn view_of(&self, i: u32) -> Option<&View> {
        self.get(i).map(|(view, _)| view)
    }
}

#[cfg(test)]
impl ViewList for Vec<(View, u32)> {
    fn view_of(&self, i: u32) -> Option<&View> {
        self.get(i as usize).map(|(view, _)| view)
    }
}

/// Indexes canonical views in Views::list by a compact hash. The list owns
/// each full view; the index stores only hashes and slots, verifying matches
/// against the canonical view and resolving hash collisions exactly.
struct ViewIndex(std::collections::BTreeMap<u64, ViewIndexEntry>);

impl ViewIndex {
    const fn new() -> Self {
        Self(std::collections::BTreeMap::new())
    }

    fn get(&self, hash: u64, view: &View, list: &impl ViewList) -> Option<u32> {
        match self.0.get(&hash)? {
            ViewIndexEntry::Single(index) => (list.view_of(*index) == Some(view)).then_some(*index),
            ViewIndexEntry::Collisions(indices) => {
                indices.iter().copied().find(|&index| list.view_of(index) == Some(view))
            }
        }
    }

    fn insert(&mut self, hash: u64, index: u32, list: &impl ViewList) {
        use std::collections::btree_map::Entry;

        match self.0.entry(hash) {
            Entry::Vacant(entry) => {
                entry.insert(ViewIndexEntry::Single(index));
            }
            Entry::Occupied(entry) => {
                let value = entry.into_mut();
                match value {
                    ViewIndexEntry::Single(existing) => {
                        let previous = *existing;
                        if list.view_of(previous) == list.view_of(index) {
                            debug_assert_eq!(previous, index);
                        } else {
                            *value = ViewIndexEntry::Collisions(
                                vec![previous, index].into_boxed_slice(),
                            );
                        }
                    }
                    ViewIndexEntry::Collisions(indices) => {
                        if indices
                            .iter()
                            .any(|&existing| list.view_of(existing) == list.view_of(index))
                        {
                            return;
                        }
                        let mut extended = Vec::with_capacity(indices.len() + 1);
                        extended.extend_from_slice(indices);
                        extended.push(index);
                        *indices = extended.into_boxed_slice();
                    }
                }
            }
        }
    }

    fn remove(&mut self, hash: u64, index: u32) {
        let mut remove = false;
        let mut promote = None;
        if let Some(value) = self.0.get_mut(&hash) {
            match value {
                ViewIndexEntry::Single(existing) => remove = *existing == index,
                ViewIndexEntry::Collisions(indices) => {
                    if let Some(at) = indices.iter().position(|&found| found == index) {
                        let mut remaining = indices.to_vec();
                        remaining.swap_remove(at);
                        match remaining.len() {
                            0 => remove = true,
                            1 => promote = Some(remaining[0]),
                            _ => *indices = remaining.into_boxed_slice(),
                        }
                    }
                }
            }
        }
        if remove {
            self.0.remove(&hash);
        } else if let Some(remaining) = promote {
            self.0.insert(hash, ViewIndexEntry::Single(remaining));
        }
    }

    #[cfg(any(test, feature = "diagnostics"))]
    fn len(&self) -> usize {
        self.0
            .values()
            .map(|entry| match entry {
                ViewIndexEntry::Single(_) => 1,
                ViewIndexEntry::Collisions(indices) => indices.len(),
            })
            .sum()
    }

    #[cfg(any(test, feature = "diagnostics"))]
    fn memory_bytes(&self) -> u64 {
        let entries = self.0.len() as u64
            * std::mem::size_of::<(u64, ViewIndexEntry)>() as u64
            * 3
            / 2;
        let collisions = self
            .0
            .values()
            .map(|entry| match entry {
                ViewIndexEntry::Single(_) => 0,
                ViewIndexEntry::Collisions(indices) => {
                    indices.len() as u64 * std::mem::size_of::<u32>() as u64
                }
            })
            .sum::<u64>();
        entries + collisions
    }
}

fn view_hash(view: &View) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(view, &mut hasher);
    std::hash::Hasher::finish(&hasher)
}

struct Views {
    /// Each entry's view and generation, and the entries free for reuse (in
    /// pages, given back when empty: [`entries`]).
    list: entries::Entries,
    index: ViewIndex,
    /// Entries naming each resource.
    by_resource: std::collections::BTreeMap<usize, Vec<u32>>,
    /// Table entries of views with no resource, oldest first
    /// ([`Views::entry`]). A placed view that no longer fits in a record
    /// becomes one of these, and nothing else ever frees it.
    ownerless: std::collections::VecDeque<(u32, u32)>,
    /// How many shapes of views of placed memory there are
    /// ([`SHAPE_PAGES`]; the number of each: [`SHAPE_INDEX`]).
    shapes: usize,
}

static VIEWS: std::sync::Mutex<Views> = std::sync::Mutex::new(Views {
    list: entries::Entries::new(),
    index: ViewIndex::new(),
    by_resource: std::collections::BTreeMap::new(),
    ownerless: std::collections::VecDeque::new(),
    shapes: 0,
});
const VIEW_TAG: u32 = u32::from_le_bytes(*b"vVIE");

/// A record is the tag and two words, `i` and `generation` (the host keeps
/// them as one 64-bit key per slot). The top two bits of `generation` say
/// what the other 62 bits are: 0, entry `i` of the table at that
/// generation; [`CONSTANT`], a constant buffer view, whole; [`PLACED`], a
/// view of placed memory: its address and the number of its shape; [`MIP`],
/// a view of a mip handle (`crate::mips`): the handle's generation and
/// index ([`crate::mips::RECORD_BITS`], in the place of the address) and
/// the number of its shape.
const KIND_SHIFT: u32 = 30;
/// Table generations stay below the kind bits (and above 0).
const GENERATIONS: u32 = (1 << KIND_SHIFT) - 1;
const CONSTANT: u32 = 1;
const PLACED: u32 = 2;
const MIP: u32 = 3;
/// Bits of a constant buffer view's address in its record: any address a
/// program can have. The 15 bits above them are its size.
const CONSTANT_ADDRESS_BITS: u32 = 47;
/// Bits of a placed view's address in its record: placed memory is title
/// memory, which lies below 1 TiB. The 22 bits above them number its shape.
const PLACED_ADDRESS_BITS: u32 = 40;
const SHAPES: usize = 1 << (62 - PLACED_ADDRESS_BITS);

/// A view of placed memory without its address: whether it is unordered
/// access, the resource description, and the view's words but the two that
/// hold the address (10 and 11).
type Shape = (bool, [u32; 14], [u32; 14]);

/// The shapes by number, in pages made as the numbers reach them. A shape
/// is written once, under [`VIEWS`]' lock, before any record names its
/// number, and stays: a record's shape is read with no lock ([`shape_at`]).
static SHAPE_PAGES: [std::sync::OnceLock<Box<[std::sync::OnceLock<Shape>]>>; SHAPES / SHAPE_PAGE] =
    [const { std::sync::OnceLock::new() }; SHAPES / SHAPE_PAGE];
const SHAPE_PAGE: usize = 1 << 10;

/// The shape numbered `n`.
fn shape_at(n: usize) -> Option<&'static Shape> {
    SHAPE_PAGES.get(n / SHAPE_PAGE)?.get()?.get(n % SHAPE_PAGE)?.get()
}

/// The shapes' numbers by their words' hash ([`shape_hash`]), read with no
/// lock: at the place a hash begins and the places after it, a shape's
/// number and one; 0 ends the search. A place is stored once, under
/// [`VIEWS`]' lock, after its shape is in its page. Twice as many places as
/// shapes, so a search ends. (The shapes are as many as the title has sizes
/// of buffers bound by address, hundreds of thousands in a session, and a
/// thread's own list holds few of them: what it does not hold is found
/// here, without the lock every recording thread would wait for.)
static SHAPE_INDEX: [std::sync::atomic::AtomicU32; SHAPES * 2] =
    [const { std::sync::atomic::AtomicU32::new(0) }; SHAPES * 2];

/// A shape's hash: its low bits place it in a thread's [`SHAPE_NUMBERS`],
/// its high bits in [`SHAPE_INDEX`].
fn shape_hash(shape: &Shape) -> u64 {
    let mut h = u64::from(shape.0);
    for &word in shape.1.iter().chain(&shape.2) {
        h = (h ^ u64::from(word)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 29;
    }
    h
}

/// The number of `shape`, whose hash is `h`, from [`SHAPE_INDEX`]; the
/// place for its number if it has none.
fn shape_indexed(shape: &Shape, h: u64) -> Result<u32, usize> {
    const _: () = assert!((SHAPES * 2).is_power_of_two());
    const _: () = assert!(SHAPES <= SHAPE_NUMBER_MASK as usize);
    let mut at = (h >> (64 - (SHAPES * 2).trailing_zeros())) as usize;
    let tagged = crate::perf_flags::cpu_wave1();
    let tag = shape_tag(h);
    loop {
        let entry = SHAPE_INDEX[at].load(std::sync::atomic::Ordering::Acquire);
        if entry == 0 {
            return Err(at);
        }
        // (`LARP_CPU_WAVE1`) Another shape's tag: not this one, with no
        // look at its page.
        if !tagged || entry & !SHAPE_NUMBER_MASK == tag {
            let n = (entry & SHAPE_NUMBER_MASK) - 1;
            if shape_at(n as usize) == Some(shape) {
                return Ok(n);
            }
        }
        at = (at + 1) & (SHAPES * 2 - 1);
    }
}

/// The bits of a [`SHAPE_INDEX`] entry that hold the shape's number and
/// one (`1..=SHAPES`, 23 bits); the 9 above them hold bits of its hash
/// ([`shape_tag`]), stored whatever `LARP_CPU_WAVE1` says (vodka 8d16ed3).
const SHAPE_NUMBER_MASK: u32 = (1 << 23) - 1;

/// The tag of a [`SHAPE_INDEX`] entry for hash `h`: hash bits 32 to 40,
/// apart from the high bits that place it in the index and the low bits
/// that place it in a thread's [`SHAPE_NUMBERS`].
fn shape_tag(h: u64) -> u32 {
    ((h >> 32) as u32) << 23
}

/// Sets of a thread's [`SHAPE_NUMBERS`] (two shapes each).
const SHAPE_NUMBERS_KEPT: usize = 1 << 9;

/// Shapes numbered, by where the number was had: the thread's own list,
/// [`SHAPE_INDEX`], under [`VIEWS`]' lock (diagnostics builds).
#[cfg(feature = "diagnostics")]
static SHAPES_NUMBERED: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// The report's line (diagnostics builds).
#[cfg(feature = "diagnostics")]
pub(crate) fn shapes_line(frames: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    let [own, indexed, locked] = [0, 1, 2].map(|i| SHAPES_NUMBERED[i].swap(0, Relaxed) as f64 / frames);
    tracing::debug!(
        "  placed views' shapes numbered per frame: {own:.0} from the thread's own list, {indexed:.0} from the index, \
         {locked:.1} under the views' lock"
    );
}

/// A shape a thread numbered, with its whole hash: a set's other shape is
/// passed over by the hash before its words are compared.
#[derive(Clone)]
struct ShapeKept {
    hash: u64,
    number: u32,
    shape: Shape,
}

thread_local! {
    /// The numbers of the shapes the thread named last, in the set their
    /// words hash to: a shape's number never changes, so the title's
    /// creates of placed views mostly find it here, with no lock. Two per
    /// set, the newer first (`LARP_CPU_WAVE1`, vodka 8d16ed3; off: the
    /// first alone).
    static SHAPE_NUMBERS: std::cell::RefCell<Vec<[Option<ShapeKept>; 2]>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The number the thread's [`SHAPE_NUMBERS`] keeps for `shape`, whose hash
/// is `h`.
fn shape_kept(shape: &Shape, h: u64) -> Option<u32> {
    let at = h as usize % SHAPE_NUMBERS_KEPT;
    SHAPE_NUMBERS.with_borrow(|kept| {
        kept.get(at)?
            .iter()
            .flatten()
            .find(|k| k.hash == h && k.shape == *shape)
            .map(|k| k.number)
    })
}

/// The number of `shape`, whose hash is `h`, if it has one: from the
/// thread's own list or [`SHAPE_INDEX`], with no lock and none numbered.
/// (`LARP_VIEW_SHAPES`, [`named_words`].)
fn shape_known(shape: &Shape, h: u64) -> Option<u32> {
    shape_kept(shape, h).or_else(|| shape_indexed(shape, h).ok())
}

/// (`LARP_VIEW_SHAPES`, [`setnames`]) The record words of `view`, a placed
/// buffer view at `address` (below [`PLACED_ADDRESS_BITS`]) of shape
/// `shape`: a ring name for a view of per-frame memory whose shape has no
/// number and was not seen in an earlier frame (`1`), else the shape's
/// number and the address as today (`verify` also gives the ring name
/// beside them, for its binds to check).
fn named_words(view: &View, shape: Shape, address: u64, mode: setnames::Mode) -> Option<[u32; 2]> {
    use setnames::Mode;
    let h = shape_hash(&shape);
    let known = shape_known(&shape, h);
    // A number of its own (not one `verify` gave only to keep the record as
    // today): as today.
    if let Some(n) = known
        && !(mode == Mode::Verify && setnames::shadow_only(n))
    {
        return Some(placed_words(n, address));
    }
    if !stage::per_frame(view) {
        let n = shape_number(shape)?;
        if mode == Mode::Verify {
            setnames::set_shadow_only(n, false);
        }
        return Some(placed_words(n, address));
    }
    if setnames::recurring(h) {
        bound::add(bound::C::NamePromoted);
        let n = shape_number(shape)?;
        if mode == Mode::Verify {
            setnames::set_shadow_only(n, false);
        }
        return Some(placed_words(n, address));
    }
    match mode {
        Mode::On => match setnames::name(view, 0) {
            Some(name) => {
                bound::add(bound::C::NameMade);
                Some(placed_words(setnames::FRAMED_SHAPE, name))
            }
            None => shape_number(shape).map(|n| placed_words(n, address)),
        },
        Mode::Verify => {
            let n = shape_number(shape)?;
            let words = placed_words(n, address);
            if known.is_none() {
                setnames::set_shadow_only(n, true);
            }
            let old = u64::from(words[1]) << 32 | u64::from(words[0]);
            if let Some(name) = setnames::name(view, old) {
                bound::add(bound::C::NameMade);
                setnames::map(old, name);
            }
            Some(words)
        }
        Mode::Report | Mode::Off => {
            bound::add(bound::C::NameWould);
            shape_number(shape).map(|n| placed_words(n, address))
        }
    }
}

/// The ring's line (`LARP_VIEW_SHAPES`), from the host meter's 5 s call: it
/// says nothing when the switch is unset.
pub(crate) fn names_line() {
    setnames::report();
}

/// The number of `shape` ([`Views::shape`]): from the thread's own list
/// where it is there, else from [`SHAPE_INDEX`], and under [`VIEWS`]' lock
/// only for a shape that has none yet.
fn shape_number(shape: Shape) -> Option<u32> {
    #[cfg(feature = "diagnostics")]
    let had = |by: usize| SHAPES_NUMBERED[by].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let h = shape_hash(&shape);
    let at = h as usize % SHAPE_NUMBERS_KEPT;
    let known = shape_kept(&shape, h);
    if known.is_some() {
        #[cfg(feature = "diagnostics")]
        had(0);
        return known;
    }
    let n = match shape_indexed(&shape, h) {
        Ok(n) => {
            #[cfg(feature = "diagnostics")]
            had(1);
            n
        }
        Err(_) => {
            #[cfg(feature = "diagnostics")]
            had(2);
            VIEWS.lock().unwrap_or_else(|e| e.into_inner()).shape(shape, h)?
        }
    };
    SHAPE_NUMBERS.with_borrow_mut(|kept| {
        if kept.is_empty() {
            kept.resize_with(SHAPE_NUMBERS_KEPT, || [None, None]);
        }
        let set = &mut kept[at];
        if crate::perf_flags::cpu_wave1() {
            set[1] = set[0].take();
        }
        set[0] = Some(ShapeKept { hash: h, number: n, shape });
    });
    Some(n)
}

/// Views named whole in their records since the start: constant buffer
/// views, views of placed memory (for the memory line of a diagnostics
/// build; the title's recording threads name tens of thousands a frame,
/// and a count all of them write is a line of memory they pass between
/// them).
#[cfg(feature = "diagnostics")]
static NAMED_WHOLE: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// The two record words of the 62 bits `payload` of kind `kind`.
fn kind_words(kind: u32, payload: u64) -> [u32; 2] {
    [payload as u32, kind << KIND_SHIFT | (payload >> 32) as u32]
}

/// The 62 bits two record words carry beside their kind.
fn payload(i: u32, generation: u32) -> u64 {
    u64::from(generation & GENERATIONS) << 32 | u64::from(i)
}

/// The record words that name the constant buffer view of `size` bytes at
/// `address` whole; `None` if they cannot: an address past 47 bits, or a
/// size of 16 KiB or more that is no multiple of 256 or reaches 4 MiB (the
/// size has 15 bits: bytes below 16 KiB, else units of 256 bytes). Such a
/// view is a table entry.
fn constant_words(address: u64, size: u32) -> Option<[u32; 2]> {
    if address >> CONSTANT_ADDRESS_BITS != 0 {
        return None;
    }
    let code = if size < 1 << 14 {
        u64::from(size)
    } else if size.is_multiple_of(256) && size >> 8 < 1 << 14 {
        1 << 14 | u64::from(size >> 8)
    } else {
        return None;
    };
    Some(kind_words(CONSTANT, code << CONSTANT_ADDRESS_BITS | address))
}

/// The constant buffer view [`constant_words`] named.
fn constant_of(i: u32, generation: u32) -> View {
    let payload = payload(i, generation);
    let code = (payload >> CONSTANT_ADDRESS_BITS) as u32;
    let size = if code >> 14 == 0 { code } else { (code & 0x3fff) << 8 };
    View::Constant(payload & ((1 << CONSTANT_ADDRESS_BITS) - 1), size)
}

/// Zeroes struct padding and unused union tail words in a placed view
/// description so uninitialized stack bytes from the title do not create
/// distinct [`Shape`] entries for identical views.
fn normalize_placed_desc(unordered: bool, desc: &[u32; 16]) -> [u32; 16] {
    let mut out = [0u32; 16];
    let used = if unordered {
        match desc[1] {
            1 => 9,  // Buffer (words 0..9; word 9 is tail padding)
            2 => 3,  // Texture1D
            3 => 5,  // Texture1DArray
            4 => 4,  // Texture2D
            5 => 6,  // Texture2DArray
            8 => 5,  // Texture3D
            _ => 10, // Unknown dimension: keep all 10 view words
        }
    } else {
        match desc[1] {
            1 => 9,  // Buffer (word 3 padding, words 4..9 fields, word 9 tail padding)
            2 => 7,  // Texture1D
            3 => 9,  // Texture1DArray
            4 => 8,  // Texture2D
            5 => 10, // Texture2DArray
            6 => 4,  // Texture2DMS
            7 => 6,  // Texture2DMSArray
            8 => 7,  // Texture3D
            9 => 7,  // TextureCube
            10 => 9, // TextureCubeArray
            11 => 6, // RaytracingAccelerationStructure
            _ => 10, // Unknown dimension: keep all 10 view words
        }
    };
    out[..used].copy_from_slice(&desc[..used]);
    if !unordered {
        // Alignment padding between Shader4ComponentMapping (offset 8) and the 8-byte-aligned union (offset 16).
        out[3] = 0;
    }
    out[10] = desc[10];
    out[11] = desc[11];
    // Words 12..16 are console-only trailing fields never read by the host layer.
    out
}

/// A placed view's shape and its address.
fn shape_of(unordered: bool, resource: &[u32; 14], desc: &[u32; 16]) -> (Shape, u64) {
    let resource = crate::resource::placed_desc_key(resource);
    let desc = normalize_placed_desc(unordered, desc);
    let mut rest = [0u32; 14];
    rest[..10].copy_from_slice(&desc[..10]);
    rest[10..].copy_from_slice(&desc[12..]);
    (
        (unordered, resource, rest),
        u64::from(desc[10]) | u64::from(desc[11]) << 32,
    )
}

/// The record words that name the view of placed memory at `address` with
/// shape number `shape`.
fn placed_words(shape: u32, address: u64) -> [u32; 2] {
    kind_words(PLACED, u64::from(shape) << PLACED_ADDRESS_BITS | address)
}

/// Whether the record words `i`, `generation` name a view by the ring of
/// `LARP_VIEW_SHAPES` ([`setnames`]).
pub(crate) fn is_ring_named(i: u32, generation: u32) -> bool {
    generation >> KIND_SHIFT == PLACED
        && (payload(i, generation) >> PLACED_ADDRESS_BITS) as u32 == setnames::FRAMED_SHAPE
        && setnames::mode() == setnames::Mode::On
}

/// The view of placed memory [`placed_words`] named, or of a mip handle
/// [`mip_words`] named.
fn placed_of(i: u32, generation: u32) -> Option<View> {
    let payload = payload(i, generation);
    let bits = payload & ((1 << PLACED_ADDRESS_BITS) - 1);
    if is_ring_named(i, generation) {
        return setnames::view(bits);
    }
    let address = if generation >> KIND_SHIFT == MIP { crate::mips::from_record(bits) } else { bits };
    let &(unordered, resource, rest) = shape_at((payload >> PLACED_ADDRESS_BITS) as usize)?;
    let mut desc = [0u32; 16];
    desc[..10].copy_from_slice(&rest[..10]);
    (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
    desc[12..].copy_from_slice(&rest[10..]);
    Some(View::Placed(unordered, resource, desc))
}

/// The record words that name the view of the mip handle `handle` with
/// shape number `shape`: the handle's [`crate::mips::RECORD_BITS`] bits
/// where a placed view has its address.
fn mip_words(shape: u32, handle: u64) -> [u32; 2] {
    const _: () = assert!(crate::mips::RECORD_BITS == PLACED_ADDRESS_BITS);
    kind_words(MIP, u64::from(shape) << PLACED_ADDRESS_BITS | crate::mips::to_record(handle))
}

/// How many table entries of views without a resource are kept
/// ([`Views::ownerless`]). Once the shapes of placed views are full (the
/// title makes far more of them than it has kinds of textures when their
/// padding is left as the stack held it: 4,194,304 after half an hour),
/// every placed view it writes becomes such an entry, some 15,000 a second.
/// Kept for the run they took 16.7 GB after 70 minutes and the frame time
/// doubled, which is the slowdown and the stuttering sound after long play.
/// A descriptor names the view it was written with for a frame or a few, so
/// the oldest of a million are long out of use. `LARP_OWNERLESS_VIEWS=<n>`
/// keeps `n` (0: all, as before).
fn ownerless_cap() -> usize {
    static CAP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *CAP.get_or_init(|| {
        std::env::var("LARP_OWNERLESS_VIEWS")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(1 << 20)
    })
}

/// Views without a resource looked at, at most, for each one made past the
/// cap ([`Views::entry_kept`]): a bound on the work of one making when most
/// of them are in use.
const OWNERLESS_LOOKS: usize = 64;

impl Views {
    /// The number of `shape`, a new one if it is not there yet; `None` when
    /// the shapes are full (the view is then a table entry).
    fn shape(&mut self, shape: Shape, h: u64) -> Option<u32> {
        // (Another thread may have numbered it since the caller looked.)
        let place = match shape_indexed(&shape, h) {
            Ok(n) => return Some(n),
            Err(place) => place,
        };
        if self.shapes >= bound::cap() {
            return None;
        }
        let at = self.shapes;
        let page = SHAPE_PAGES[at / SHAPE_PAGE].get_or_init(|| (0..SHAPE_PAGE).map(|_| std::sync::OnceLock::new()).collect());
        let _ = page[at % SHAPE_PAGE].set(shape);
        self.shapes += 1;
        SHAPE_INDEX[place].store(shape_tag(h) | (at as u32 + 1), std::sync::atomic::Ordering::Release);
        Some(at as u32)
    }

    /// The record words of `view` as a table entry: its entry (a new or a
    /// freed one if the view is not there yet) and that entry's generation.
    fn entry(&mut self, view: View) -> [u32; 2] {
        let aged: Option<fn(u32, u32) -> bool> = entries::trim().then_some(stage::holds);
        self.entry_kept(view, ownerless_cap(), aged)
    }

    /// [`entry`](Self::entry), keeping at most `cap` entries of views
    /// without a resource (0: all). With `aged` (`LARP_VIEWS_TABLE_TRIM`)
    /// the oldest is freed only if it was not used since it was last looked
    /// at (made, its view read through a record, or a list's kept view of
    /// it: `aged`, [`stage::holds`]); a used one goes to the back, and is
    /// freed the next time round if unused by then. At most
    /// [`OWNERLESS_LOOKS`] are looked at for each one made.
    fn entry_kept(&mut self, view: View, cap: usize, aged: Option<fn(u32, u32) -> bool>) -> [u32; 2] {
        // Cap 0 keeps all: nothing is counted (DILIH 1.3 as well), so the
        // queue does not grow without bound with the trim off.
        let ownerless =
            cap != 0 && view.resources() == [0, 0] && matches!(view, View::Constant(..) | View::Placed(..));
        let hash = view_hash(&view);
        let existing = self.index.get(hash, &view, &self.list);
        let fresh = existing.is_none();
        let words = self.entry_made(view, hash, existing);
        if ownerless && fresh {
            self.ownerless.push_back((words[0], words[1]));
            let mut looks = 0;
            while self.ownerless.len() > cap && looks < OWNERLESS_LOOKS {
                looks += 1;
                let (i, generation) = self.ownerless.pop_front().expect("longer than cap");
                if let Some(held) = aged
                    && (self.list.take_used(i, generation) || held(i, generation))
                {
                    entries::count(entries::KEPT_AS_USED);
                    self.ownerless.push_back((i, generation));
                    continue;
                }
                self.free_ownerless(i, generation);
            }
        }
        words
    }

    /// Frees entry `i` if it still holds the view it had at `generation`
    /// (it may have been freed and made again for another view since).
    /// A slot still naming that generation reads as no view. The host
    /// descriptor stays until the title writes the slot again: these are
    /// the oldest of a million, and a placed view is rewritten within a
    /// frame, so telling the heap pass to remake them would null a slot
    /// the title has not replaced yet.
    fn free_ownerless(&mut self, i: u32, generation: u32) {
        let hash = {
            let Some((view, current)) = self.list.get(i) else {
                return;
            };
            if current != generation {
                return;
            }
            let hash = view_hash(view);
            if self.index.get(hash, view, &self.list) != Some(i) {
                return;
            }
            hash
        };
        // Out of the index before the entry goes (the index reads the list).
        self.index.remove(hash, i);
        self.list.remove(i);
        if entries::trim() {
            entries::count(entries::AGED_OUT);
            // A list's kept view of the entry answers no more (as for a released resource).
            stage::forgot(i, generation);
        }
    }

    fn entry_made(&mut self, view: View, hash: u64, existing: Option<u32>) -> [u32; 2] {
        if let Some(i) = existing {
            let generation = self.list.get(i).map_or(0, |(_, g)| g);
            self.list.touch(i, generation);
            return [i, generation];
        }
        let resources = view.resources();
        let (i, generation) = self.list.add(view);
        for r in resources.into_iter().filter(|&r| r != 0) {
            self.by_resource.entry(r).or_default().push(i);
        }
        self.index.insert(hash, i, &self.list);
        [i, generation]
    }

    /// Frees entry `i`, of `view` (index hash `hash`), which names `resource`
    /// the title released (under the views' lock, [`forget`]). With
    /// `LARP_VIEWS_TABLE_TRIM` the view's other resource (a counter) forgets
    /// the entry too: before, it kept the entry's number until that
    /// resource was released, if ever.
    fn free_released(&mut self, i: u32, hash: u64, view: &View, resource: usize) {
        self.index.remove(hash, i);
        self.list.remove(i);
        if !entries::trim() {
            return;
        }
        entries::count(entries::FREED_WITH_RESOURCE);
        for other in view.resources() {
            if other == 0 || other == resource {
                continue;
            }
            if let Some(named) = self.by_resource.get_mut(&other) {
                named.retain(|&e| e != i);
                if named.is_empty() {
                    self.by_resource.remove(&other);
                }
            }
        }
    }
}

/// The two words that name `view` in a record: the view itself where its
/// kind allows ([`Views`]), else its table entry.
fn words_for(view: View) -> [u32; 2] {
    match &view {
        View::Constant(address, size) => {
            if let Some(words) = constant_words(*address, *size) {
                #[cfg(feature = "diagnostics")]
                NAMED_WHOLE[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return words;
            }
        }
        View::Placed(unordered, resource, desc) => {
            let (shape, address) = shape_of(*unordered, resource, desc);
            if crate::mips::is_handle(address)
                && let Some(shape) = shape_number(shape)
            {
                return mip_words(shape, address);
            }
            let mode = setnames::mode();
            if mode != setnames::Mode::Off
                && address >> PLACED_ADDRESS_BITS == 0
                && resource[0] == 1
                && let Some(words) = named_words(&view, shape, address, mode)
            {
                return words;
            }
            if address >> PLACED_ADDRESS_BITS == 0
                && let Some(shape) = shape_number(shape)
            {
                #[cfg(feature = "diagnostics")]
                NAMED_WHOLE[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return placed_words(shape, address);
            }
        }
        _ => {}
    }
    VIEWS.lock().unwrap_or_else(|e| e.into_inner()).entry(view)
}

/// Since the start (`LARP_VIEWS_TABLE_TRIM`): entries freed as their
/// resource was released, views without a resource aged out, of those kept
/// a round more as in use, pages of free entries given back, made again.
#[cfg(feature = "diagnostics")]
pub(crate) fn table_counts() -> [u64; 5] {
    entries::counts()
}

/// The bytes of a page of the views' table's entries.
#[cfg(feature = "diagnostics")]
pub(crate) fn table_page_bytes() -> u64 {
    entries::page_bytes()
}

/// Whether `LARP_VIEWS_TABLE_TRIM` is on.
#[cfg(feature = "diagnostics")]
pub(crate) fn table_trim() -> bool {
    entries::trim()
}

/// For the memory line: the distinct views kept ([`Views`]), those of them
/// free for reuse, and the bytes the table and its index hold for them (an
/// estimate: table entries and compact hash-index nodes, plus rare collision slices;
/// the shapes and their index pages); then the entries that are constant
/// buffer views and views of placed memory (those that did not fit a
/// record), the shapes of
/// placed views kept, and the views named whole in their records since the
/// start: constant buffer views, views of placed memory.
#[cfg(feature = "diagnostics")]
pub(crate) fn views_kept() -> [u64; 8] {
    use std::sync::atomic::Ordering::Relaxed;
    let views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
    debug_assert_eq!(views.index.len(), views.list.len() as usize - views.list.free_len());
    let shape = size_of::<Shape>() as u64;
    let (mut constants, mut placed) = (0, 0);
    for i in 0..views.list.len() {
        let Some((view, _)) = views.list.get(i) else { continue };
        match view {
            View::Constant(..) => constants += 1,
            View::Placed(..) => placed += 1,
            _ => {}
        }
    }
    [
        u64::from(views.list.len()),
        views.list.free_len() as u64,
        views.list.bytes()
            + views.index.memory_bytes()
            + views.shapes.next_multiple_of(SHAPE_PAGE) as u64 * shape
            // (The index: a page for each shape until all its pages are touched.)
            + (views.shapes as u64 * 4096).min(SHAPES as u64 * 8),
        constants,
        placed,
        views.shapes as u64,
        NAMED_WHOLE[0].load(Relaxed),
        NAMED_WHOLE[1].load(Relaxed),
    ]
}

impl View {
    /// The resource objects the view names.
    fn resources(&self) -> [usize; 2] {
        match *self {
            View::Shader(r, _) => [r, 0],
            View::Unordered(r, counter, _) => [r, counter],
            _ => [0, 0],
        }
    }

    /// The texture object the view is of, if that texture has no host copy
    /// yet (`crate::resource::host_waits`): a slot written with such a
    /// view is left null until the texture is first used.
    fn waiting_texture(&self) -> Option<usize> {
        match *self {
            View::Shader(r, _) | View::Unordered(r, _, _)
                if crate::resource::host_waits(r as This) =>
            {
                Some(r)
            }
            _ => None,
        }
    }
}

/// Title slots (their handles) written with a view of a texture object
/// that had no host copy then, by texture. A title texture gets its host
/// copy on first use (`resource.rs` `Hosted`), and the title
/// writes each texture's views into its view heap when it creates the
/// texture: making those host slots would make every host copy at once.
/// They are made when the texture is: translated shaders index the heap
/// directly, so a slot is not always made again by the draw that reads it.
/// A texture the title fills gets its copy for them when it has both a
/// statement of the title's and a slot here, whichever comes second: at the
/// view's write if the statement stands (`host::HostHeap::mirror_by`), at
/// the statement if slots wait (`crate::texevents` `feed`). With no
/// statement its slots stay null, which read the zeros its copy would hold.
static WAITING: std::sync::Mutex<std::collections::BTreeMap<usize, Vec<u64>>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Textures given their host copy since [`make_waiting`] last ran.
static MADE_LATE: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// Textures the title fills and has stated written whose view a slot made
/// inside a submission's drain was found to hold, with no host copy
/// ([`stated_late`]): the next submission makes their copies.
static STATED_LATE: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// A slot made inside a submission's drain holds a view of `resource`, a
/// texture the title fills and has stated written, which has no host copy.
/// Made there, the copy's fill (`crate::texevents` `object_made`) would be
/// sent with the next submission, behind the lists this one sends: the slot
/// waits ([`wait_for`]) and the next submission makes the copy, then the
/// slot, then sends the fill ([`make_waiting`], `Host::object_send`).
/// So does a slot whose write found no statement and whose texture was
/// stated written before the slot was waiting: that statement found no slot
/// (`host::HostHeap::mirror_by`).
pub(crate) fn stated_late(resource: usize) {
    STATED_LATE.lock().unwrap_or_else(|e| e.into_inner()).push(resource);
}

/// Whether slots wait for the host copy of texture `resource` ([`WAITING`]).
pub(crate) fn waits(resource: usize) -> bool {
    WAITING.lock().unwrap_or_else(|e| e.into_inner()).get(&resource).is_some_and(|slots| !slots.is_empty())
}

/// Diagnostics, since the start: what the title's statements made.
/// Slots made at
/// the write of a shader view the title placed at an object's memory, and
/// those of them the host made no view for; host copies of textures the
/// title fills made at a view's write because the title had stated them
/// written, and such views found by a slot made inside a drain (left to
/// the next submission); host copies made at a statement because slots
/// waited for them.
#[cfg(feature = "diagnostics")]
pub(crate) static MAKINGS: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];
#[cfg(feature = "diagnostics")]
pub(crate) const PLACED_AT_WRITE: usize = 0;
#[cfg(feature = "diagnostics")]
pub(crate) const PLACED_AT_WRITE_NULL: usize = 1;
#[cfg(feature = "diagnostics")]
pub(crate) const COPY_AT_WRITE: usize = 2;
#[cfg(feature = "diagnostics")]
pub(crate) const COPY_LEFT_BY_DRAIN: usize = 3;
#[cfg(feature = "diagnostics")]
pub(crate) const COPY_AT_STATEMENT: usize = 4;

/// The report's line of [`MAKINGS`] (diagnostics builds).
#[cfg(feature = "diagnostics")]
pub(crate) fn makings_line() {
    let [placed, null, write, drain, statement] = MAKINGS.each_ref().map(|c| c.load(std::sync::atomic::Ordering::Relaxed));
    tracing::debug!(
        "texture views made at the title's statements since the start: {placed} slots made at the write of a view \
         placed at an object's memory ({null} of them null: the host made no view); host copies of textures the \
         title fills made because the title had stated them written: {write} at a view's write ({drain} more found \
         by a slot made inside a drain and left to the next submission), {statement} at the statement for slots \
         that waited"
    );
}

/// Title texture `resource` was given its host copy (called under that
/// texture's own lock: nothing else is locked here).
pub(crate) fn texture_made(resource: usize) {
    MADE_LATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(resource);
}

/// The slot at `handle` was written with a view of texture `resource`,
/// which has no host copy: it waits for one.
fn wait_for(resource: usize, handle: u64) {
    /// A texture with more slots waiting than this is in use for all we
    /// know (its views are being copied about): its host copy is made.
    const MOST: usize = 64;
    let many = {
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        let slots = waiting.entry(resource).or_default();
        if !slots.contains(&handle) {
            slots.push(handle);
        }
        slots.len() > MOST
    };
    if many {
        // Makes it, and notes it made.
        let _ = crate::resource::host_copy(resource as This);
    } else if !crate::resource::host_waits(resource as This) {
        // Made by another thread since the slot was looked at: that making
        // may have been taken by `make_waiting` before this slot was noted.
        texture_made(resource);
    }
}

// Stop at the first hit. Mirroring its slots can register a new wait for a
// resource still in this drain. Bound the lock hold for concurrent writers
// (`LARP_SUBMIT_FAST`, from VODKA pull request 2882, adapted).
fn next_waiting(
    made: &mut impl Iterator<Item = usize>,
    waiting: &mut std::collections::BTreeMap<usize, Vec<u64>>,
    limit: usize,
) -> Option<(usize, Vec<u64>)> {
    made.take(limit).find_map(|resource| waiting.remove(&resource).map(|h| (resource, h)))
}

#[test]
fn waiting_batch_allows_reregistration_between_hits() {
    let mut made = [1, 2, 3, 2].into_iter();
    let mut waiting = std::collections::BTreeMap::from([(2, vec![10])]);
    assert_eq!(next_waiting(&mut made, &mut waiting, 1), None);
    assert_eq!(next_waiting(&mut made, &mut waiting, 32), Some((2, vec![10])));
    waiting.insert(2, vec![11]);
    assert_eq!(next_waiting(&mut made, &mut waiting, 32), Some((2, vec![11])));
    assert!(waiting.is_empty());
}

/// Makes the host slots that waited for a texture's host copy, for the
/// textures made since the last call. Called before a submission runs, by
/// the thread that submits: a slot is read when a list runs.
pub(crate) fn make_waiting() {
    thread_local! {
        static SPARE: std::cell::Cell<Vec<usize>> = const { std::cell::Cell::new(Vec::new()) };
    }
    let fast = crate::perf_flags::submit_fast();
    let mut spare = if fast { SPARE.take() } else { Vec::new() };
    // The copies a drain left to this submission ([`stated_late`]), first:
    // each making notes its texture made, for the slots below.
    std::mem::swap(&mut *STATED_LATE.lock().unwrap_or_else(|e| e.into_inner()), &mut spare);
    for resource in spare.drain(..) {
        crate::resource::host_copy_stated(resource as This);
    }
    if !fast {
        spare = Vec::new();
    }
    std::mem::swap(&mut *MADE_LATE.lock().unwrap_or_else(|e| e.into_inner()), &mut spare);
    let mut made = spare.iter().copied();
    while made.len() != 0 {
        let next = {
            let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
            next_waiting(&mut made, &mut waiting, if fast { 32 } else { 1 })
        };
        let Some((resource, handles)) = next else { continue };
        for handle in handles {
            // Only if the slot still holds a view of that texture: the
            // title may have written it since (and a view of another
            // texture without a host copy must go on waiting).
            // (Looked up first: the handle is read only while its heap is
            // there.)
            let Some((heap, index)) = shader_slot(handle) else {
                continue;
            };
            let same = match view(handle) {
                Some(View::Shader(r, _) | View::Unordered(r, _, _)) => r == resource,
                _ => false,
            };
            if same && let Some(Some(host)) = heap.host.get() {
                host.mirror(index, handle, true);
            }
        }
    }
    if fast {
        crate::host::Reuse::reuse(&mut spare);
        SPARE.set(spare);
    }
}

fn record(handle: u64, view: View) {
    if write_record(handle, view) {
        mirror(handle, host::By::Write);
    }
}

/// Writes `view`'s record at `handle` without making the host slot. False
/// for no slot.
fn write_record(handle: u64, view: View) -> bool {
    if handle == 0 {
        return false;
    }
    // A sampler's slot is 16 bytes; a view's 32, whose words past the
    // record carry nothing.
    let carried = (!matches!(view, View::Sampler(_) | View::ConsoleSampler(_))).then_some([0; 5]);
    let [i, generation] = words_for(view);
    write_words(handle, i, generation, carried);
    true
}

/// Writes the record words of view entry `i` of `generation` at `handle`
/// (not 0); in a view's slot (32 bytes) with the five words `carried`
/// after them ([`Record::carried`]).
fn write_words(handle: u64, i: u32, generation: u32, carried: Option<[u32; 5]>) {
    let _writing = writing(handle);
    match carried {
        Some([a, b, c, d, e]) => {
            // SAFETY: the handle is a view's descriptor slot, 32 bytes.
            unsafe { (handle as *mut [u32; 8]).write_unaligned([VIEW_TAG, i, generation, a, b, c, d, e]) };
        }
        // SAFETY: the handle is a descriptor slot, at least 16 bytes.
        None => unsafe { (handle as *mut [u32; 3]).write_unaligned([VIEW_TAG, i, generation]) },
    }
    // Direct creation (including CBVs), texture-event and placed writes
    // bypass `copy_simple`, the only other publisher of the persistent
    // tables' epochs: publish this slot's before the stripe is released
    // (vodka 24c529a). `written` takes no lock, so the stripe order and
    // `apart_from_makings` hosts are unchanged; `LARP_DESC_TABLE_EPOCH=0`
    // restores the copy-only publishing.
    if crate::perf_flags::desc_table_epoch() {
        crate::tablefill::written(handle, 1);
    }
}

/// A slot's record is read by threads other than the one that writes it:
/// the title writes records on its threads (view creation, descriptor
/// copies) while recording threads make host slots from them at binds and
/// the submitting thread at its drain ([`read_record`]). A record is
/// several words, and a read that met a write half done would take the
/// index of one record with the generation of another: a lookup that
/// misses, or names another view.
///
/// So every write of a record the layer makes is counted in a stripe of
/// record addresses ([`writing`]): the low bits of the stripe's word count
/// the writes under way, the bits above ([`STRIPE_DONE`]) the writes done.
/// A reader reads the stripe's word, the record, and the word again, and
/// keeps what it read only if no write was under way and none finished
/// meanwhile; else it reads again. The reader pays two loads and takes no
/// lock; writers in a stripe count with no lock either, and the stripes
/// are a line of memory each, so writers of slots apart do not share one
/// (slots in a row lie in stripes in a row).
///
/// The title's own stores into records are not counted: the pool's push
/// of a freed slot (`crate::slotfree`) stores one word, the free list's
/// link, over the tag, and the transient tables' fill
/// (`descriptor_table_fill`) copies each record as one 32-byte store. A
/// reader reads a record's first 16 bytes, which hold the tag, index and
/// generation, as one aligned 16-byte load ([`read_words`]), which the
/// processors with AVX the title needs carry out whole; against those
/// stores it reads the record before or after, never a mix.
#[repr(align(128))]
struct Stripe(std::sync::atomic::AtomicU64);
const STRIPES: usize = 64;
static STRIPE: [Stripe; STRIPES] = [const { Stripe(std::sync::atomic::AtomicU64::new(0)) }; STRIPES];
/// A stripe's word: the writes under way below this, the writes done in
/// units of it.
const STRIPE_DONE: u64 = 1 << 16;

/// The stripe of the record at `handle`: by its 32-byte slot.
fn stripe(handle: u64) -> &'static std::sync::atomic::AtomicU64 {
    &STRIPE[(handle >> 5) as usize % STRIPES].0
}

/// A write of the record at a handle under way ([`writing`]).
pub(crate) struct Writing(&'static std::sync::atomic::AtomicU64);

impl Drop for Writing {
    fn drop(&mut self) {
        // The record's words are stored before the write counts done.
        self.0.fetch_add(STRIPE_DONE - 1, std::sync::atomic::Ordering::Release);
    }
}

/// The layer is about to write the record at `handle` (its stores follow,
/// and end when the guard goes): readers of the stripe read again until it
/// is done ([`Stripe`]). Holds no lock; nothing is to be waited for while
/// a guard is held.
pub(crate) fn writing(handle: u64) -> Writing {
    use std::sync::atomic::{Ordering, fence};
    let stripe = stripe(handle);
    stripe.fetch_add(1, Ordering::Relaxed);
    // The count is seen before any of the record's words.
    fence(Ordering::Release);
    Writing(stripe)
}

/// Spin iterations in [`read_record`] before yielding and sleeping 1 ms.
///
/// 32 spins (~1 us) caused command-list recording threads to hit 1 ms sleeps
/// on ordinary, unpreempted writes to other slots in the same stripe, producing
/// periodic 50-100 ms frame-time spikes on Windows (first measured in #923).
/// The default (vodka 4d323f0) spins up to 128 failed checks, yields to other
/// runnable threads at 64 so a preempted writer on an SMT sibling is not
/// starved, and sleeps 1 ms after 128. `LARP_DESC_SPIN_YIELD=0` restores the
/// old 2048-spin budget (~tens of us) before sleeping.
const READ_RECORD_YIELD: u32 = 64;
const READ_RECORD_SPINS: u32 = 128;
/// The rollback budget (`LARP_DESC_SPIN_YIELD=0`): 2048 spins, no yield.
const READ_RECORD_SPINS_LEGACY: u32 = 2048;

/// (failed checks before sleeping 1 ms, spin count at which to yield; 0 = no yield).
fn read_record_budget(yield_on: bool) -> (u32, u32) {
    if yield_on { (READ_RECORD_SPINS, READ_RECORD_YIELD) } else { (READ_RECORD_SPINS_LEGACY, 0) }
}

/// `LARP_DESC_READ_YIELD` (default on; `0` or `off` restores one yield at
/// 64 spins as before). Adapted from VODKA 7a812223 (larp-more-better v0.8.0).
fn read_yield_on(value: Option<&str>) -> bool {
    value.map_or(true, |v| {
        let v = v.trim();
        v != "0" && !v.eq_ignore_ascii_case("off")
    })
}

fn extra_read_yields_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = read_yield_on(std::env::var("LARP_DESC_READ_YIELD").ok().as_deref());
        tracing::info!(
            on,
            "descriptor record reads give preempted writers four brief yields from 64 to 128 spins (LARP_DESC_READ_YIELD; 0 restores the single yield at 64)"
        );
        on
    })
}

/// Whether a failed record read at `spins` yields now. `yield_at == 0` is
/// the legacy no-yield budget. With extra yields on, retries 65..128 also
/// yield every 16 spins, so a preempted writer can run before the 1 ms sleep.
fn read_yield_at(spins: u32, yield_at: u32, extra: bool) -> bool {
    if yield_at == 0 || spins < yield_at || spins >= READ_RECORD_SPINS {
        return false;
    }
    spins == yield_at || (extra && spins.is_multiple_of(16))
}

/// The first `N` words of the record at `handle` (3: tag, index,
/// generation; 8: a view's whole record), never parts of two writes
/// ([`Stripe`]).
pub(crate) fn read_record<const N: usize>(handle: u64) -> [u32; N] {
    use std::sync::atomic::{Ordering, fence};
    let stripe = stripe(handle);
    let (budget, yield_at) = read_record_budget(crate::perf_flags::desc_spin_yield());
    let mut spins = 0u32;
    #[cfg(feature = "diagnostics")]
    let mut again = false;
    loop {
        let before = stripe.load(Ordering::Acquire);
        if before.is_multiple_of(STRIPE_DONE) {
            let words = read_words::<N>(handle);
            // The words are read before the stripe is read again.
            fence(Ordering::Acquire);
            if stripe.load(Ordering::Relaxed) == before {
                #[cfg(feature = "diagnostics")]
                if again {
                    RECORDS[READS_RETRIED].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                return words;
            }
        }
        #[cfg(feature = "diagnostics")]
        {
            again = true;
        }
        // A preempted lower-priority writer needs a runnable CPU to finish.
        // Yielding only to other runnable peers can keep all cores busy.
        if spins < budget {
            spins += 1;
            // Only consult the cached switch once a read is actually contested.
            let extra = yield_at != 0 && extra_read_yields_enabled();
            if read_yield_at(spins, yield_at, extra) {
                std::thread::yield_now();
            } else {
                std::hint::spin_loop();
            }
        } else {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

/// The first `N` words at `handle`: at a 16-byte boundary (a slot of the
/// title's heaps) by 16-byte loads, each one access.
fn read_words<const N: usize>(handle: u64) -> [u32; N] {
    #[cfg(target_arch = "x86_64")]
    if handle.is_multiple_of(16) {
        let mut words = [0; N];
        for (k, part) in words.chunks_mut(4).enumerate() {
            // SAFETY: inside the slot (16 bytes at least, 32 for a view's
            // whole record), aligned; volatile, so one load of the 16 bytes.
            let four: [u32; 4] = unsafe {
                std::mem::transmute(((handle + 16 * k as u64) as *const core::arch::x86_64::__m128i).read_volatile())
            };
            part.copy_from_slice(&four[..part.len()]);
        }
        return words;
    }
    // SAFETY: the handle is a descriptor slot the title passes back.
    unsafe { (handle as *const [u32; N]).read_unaligned() }
}

/// Diagnostics, per frame: record reads that read again for a write of the
/// layer's under way in their stripe ([`read_record`]); records of texture
/// events written ([`event_record`]), and of them those that waited for a
/// making of their slot; ends of a linger refused at the null because the
/// slot was held, shown or made again since (`host::HostHeap::unmake_shown`);
/// slots made again whatever their record ([`remake`]), and of them those
/// kept on what they showed (`host::HostHeap::remake`).
#[cfg(feature = "diagnostics")]
pub(crate) static RECORDS: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];
#[cfg(feature = "diagnostics")]
pub(crate) const READS_RETRIED: usize = 0;
#[cfg(feature = "diagnostics")]
pub(crate) const EVENT_WRITES: usize = 1;
#[cfg(feature = "diagnostics")]
pub(crate) const EVENT_WRITES_WAITED: usize = 2;
#[cfg(feature = "diagnostics")]
pub(crate) const LINGER_REFUSED: usize = 3;
#[cfg(feature = "diagnostics")]
pub(crate) const REMADE: usize = 4;
#[cfg(feature = "diagnostics")]
pub(crate) const REMADE_KEPT: usize = 5;

/// The report's line of [`RECORDS`] (diagnostics builds).
#[cfg(feature = "diagnostics")]
pub(crate) fn records_line(frames: f64) {
    let [retried, events, waited, refused, remade, kept] =
        RECORDS.each_ref().map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames);
    tracing::debug!(
        "  view records per frame: {retried:.2} reads read again for a write under way; {events:.1} written by \
         texture events, {waited:.2} of them after a making of their slot; {refused:.2} ends of a linger refused at \
         the null (the slot held, shown or made again since); {remade:.1} slots made again whatever their record, \
         {kept:.2} of them kept on what they showed"
    );
}

/// Table entries whose view a release ended ([`forget`]): the last
/// [`ENDED_LOG`] of them as (count after it, entry), and in [`ENDED_COUNT`]
/// how many there were. For what keeps, from one frame to the next, what a
/// slot's view reads without a draw naming the slot (`crate::draw`'s pass
/// over the buffer views shaders pick by index): it hears of a release
/// here. A table's entry hears of it at once (`stage::forgot`).
static ENDED: std::sync::Mutex<std::collections::VecDeque<(u64, u32)>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());
static ENDED_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Entries [`ENDED`] keeps: after more releases than this between two asks,
/// the asker is told that it does not have them all.
const ENDED_LOG: usize = 1 << 14;

/// How many table entries releases have ended so far. A record read after
/// this count names a view a later release ends only with a later count.
pub(crate) fn ended_count() -> u64 {
    ENDED_COUNT.load(std::sync::atomic::Ordering::SeqCst)
}

/// The table entries whose views releases ended with counts in
/// `(after, upto]`; `None` if the log no longer has them all.
pub(crate) fn ended_in(after: u64, upto: u64) -> Option<Vec<u32>> {
    if upto <= after {
        return Some(Vec::new());
    }
    let log = ENDED.lock().unwrap_or_else(|e| e.into_inner());
    if log.front().is_none_or(|e| e.0 > after + 1) {
        return None;
    }
    Some(log.iter().rev().skip_while(|e| e.0 > upto).take_while(|e| e.0 > after).map(|e| e.1).collect())
}

/// The table entry the record at `handle` names, if it names one: a view of
/// a resource object, which that resource's release ends ([`forget`]). A
/// view its record holds whole is of no resource object.
pub(crate) fn entry_at(handle: u64) -> Option<u32> {
    if handle == 0 {
        return None;
    }
    entry_of(read_record::<3>(handle))
}

/// The table entry named by the same record snapshot as the view. A view
/// the record holds whole is of no resource object.
fn entry_of([tag, i, generation]: [u32; 3]) -> Option<u32> {
    (tag == VIEW_TAG && generation >> KIND_SHIFT == 0).then_some(i)
}

/// Whether a released resource's staged views are retired before its host copy is taken
/// (`LARP_VIEW_RETIRE`).
pub(crate) fn retire_before_host_copy() -> bool {
    stage::retire_on_release()
}

/// The title released `resource`: the views naming it go stale.
pub(crate) fn forget(resource: usize) {
    WAITING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&resource);
    let mut views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(entries) = views.by_resource.remove(&resource) else {
        return;
    };
    // Under the views' lock, after the generation is changed: a record read
    // after a count names no view this release ended at or before it.
    let mut ended = ENDED.lock().unwrap_or_else(|e| e.into_inner());
    let mut staged = Vec::new();
    for i in entries {
        let (hash, view, generation) = {
            // Entries freed through a view's other resource may be free, or
            // hold another view by now.
            let Some((view, generation)) = views.list.get(i) else {
                continue;
            };
            if !view.resources().contains(&resource) {
                continue;
            }
            let hash = view_hash(view);
            if views.index.get(hash, view, &views.list) != Some(i) {
                continue;
            }
            (hash, view.clone(), generation)
        };
        // The generation moves on (below the bits that say a record is no
        // table entry) and the entry is free for reuse. With
        // `LARP_VIEWS_TABLE_TRIM` the view's other resource (a counter)
        // forgets the entry too; without it, it keeps a stale entry, which
        // `forget` of that resource skips.
        views.free_released(i, hash, &view, resource);
        if ended.len() == ENDED_LOG {
            ended.pop_front();
        }
        // (The count is given under the log's lock: the log's are in order.)
        ended.push_back((ENDED_COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1, i));
        // Under the lock: a staged view made of the entry after this asks
        // for its generation and finds the new one.
        if stage::forgot(i, generation) {
            staged.push((i, generation));
        }
    }
    // `take_kept` may hold `e.kept` while locking `VIEWS` in `view_at`, so the entries' views
    // are retired after dropping both locks.
    if stage::retire_on_release() {
        drop(ended);
        drop(views);
        stage::retire_released(&staged);
    }
}

/// The view the record words `i` and `generation` name: the one they hold
/// whole, or the view of entry `i` if `generation` is still its own.
fn view_at(i: u32, generation: u32) -> Option<View> {
    match generation >> KIND_SHIFT {
        0 => {
            let mut views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
            let (view, current) = views.list.get(i)?;
            let view = (current == generation).then(|| view.clone())?;
            // Read through a record: in use, not aged out.
            views.list.touch(i, generation);
            Some(view)
        }
        CONSTANT => Some(constant_of(i, generation)),
        PLACED | MIP => placed_of(i, generation),
        _ => None,
    }
}

/// Diagnostics: what the record at a handle names ([`named`]).
#[cfg(feature = "diagnostics")]
pub(crate) enum Named {
    /// The handle is no slot of a shader-visible view heap.
    Outside,
    /// No record of ours: the record's first word (0 from the title's free
    /// of the slot until its pool has it back, `crate::slotfree`).
    None(u32),
    /// A record of a view that has ended (its resource was released).
    Ended,
    View(View),
}

/// Diagnostics: what the record at `handle` names, for a reader of slot
/// numbers the title wrote into data (`crate::tableslots`).
#[cfg(feature = "diagnostics")]
pub(crate) fn named(handle: u64) -> Named {
    if !shader_slot(handle).is_some_and(|(heap, _)| !heap.samplers()) {
        return Named::Outside;
    }
    let [tag, i, generation] = read_record::<3>(handle);
    if tag != VIEW_TAG {
        return Named::None(tag);
    }
    view_at(i, generation).map_or(Named::Ended, Named::View)
}

/// A view slot's record words, read whole ([`read_record`]): what names the
/// view at `handle` (`LARP_VODKA_BYTE_VIEWS` keys its cache by them).
#[inline]
pub(crate) fn record_words(handle: u64) -> [u64; 4] {
    // SAFETY: both arrays are 32 bytes and every bit pattern is valid.
    unsafe { std::mem::transmute(read_record::<8>(handle)) }
}

/// The view recorded at `handle`, if one is (and its resource is alive).
pub(crate) fn view(handle: u64) -> Option<View> {
    if handle == 0 {
        return None;
    }
    let [tag, i, generation] = read_record::<3>(handle);
    if tag != VIEW_TAG {
        return None;
    }
    view_at(i, generation)
}

/// Fault-safe and stripe-coherent variant of [`view`]: brackets a fault-safe
/// read of the 16-byte record header with the same [`Stripe`] sequence check
/// as [`read_record`], so optional lookups into placed or title-memory heaps
/// neither fault on unmapped pages nor tear across a concurrent descriptor
/// write (ported from LMB v0.8.1 `descriptor.rs` `view_safe`; adapted to this
/// fork's stripe protocol and `host::read_into`). `own_memory` is accepted for
/// the upstream contract; `host::read_into` already distinguishes our own
/// committed memory from guarded title views.
pub(crate) fn view_safe(handle: u64, own_memory: bool) -> Option<View> {
    use std::sync::atomic::{Ordering, fence};
    let _ = own_memory;
    if handle == 0 || !handle.is_multiple_of(16) {
        return None;
    }
    let stripe = stripe(handle);
    let mut bytes = [0u8; 16];
    for attempt in 0..64 {
        let before = stripe.load(Ordering::Acquire);
        if before.is_multiple_of(STRIPE_DONE) {
            if !crate::host::read_into(handle as *const u8, &mut bytes) {
                return None;
            }
            fence(Ordering::Acquire);
            if stripe.load(Ordering::Relaxed) == before {
                let tag = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
                let i = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
                let generation = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
                if tag != VIEW_TAG {
                    return None;
                }
                return view_at(i, generation);
            }
        }
        if attempt < 32 {
            std::hint::spin_loop();
        } else {
            std::thread::yield_now();
        }
    }
    None
}

/// The address in the record words `i` and `generation`, if they name a
/// view of placed memory whole ([`placed_words`]).
pub(crate) fn placed_address(i: u32, generation: u32) -> Option<u64> {
    if is_ring_named(i, generation) {
        // (The ring's view holds it: none once its slot is taken again.)
        return match placed_of(i, generation)? {
            View::Placed(_, _, desc) => Some(u64::from(desc[10]) | u64::from(desc[11]) << 32),
            _ => None,
        };
    }
    (generation >> KIND_SHIFT == PLACED).then(|| payload(i, generation) & ((1 << PLACED_ADDRESS_BITS) - 1))
}

/// A view's record as [`write_words`] wrote it into its 32-byte slot: the
/// words `i` and `generation`, and the five after them. Those carry the
/// staging slot of the host view of a view of per-frame memory, made when
/// the title made the view, or the address and length of the bytes of the
/// fed heap such a view reads (no host view made), or the entry of a shader
/// view of a placed texture or a mip handle (`stage::carry`), for a bind to
/// name without a lookup; zero for any other view. The title's table fill copies a slot's
/// 32 bytes whole (`descriptor_table_fill`) and its device calls copy slots
/// whole ([`copy_simple`]); bytes 12 to 32 are the layer's alone.
#[derive(Clone, Copy)]
pub(crate) struct Record {
    pub(crate) i: u32,
    pub(crate) generation: u32,
    pub(crate) carried: [u32; 5],
}

/// The record at `handle` (a slot of a view heap), if it names a view that
/// is no constant buffer view (those name host memory of the draw's own):
/// what a staged view is found by (`stage`).
pub(crate) fn staged_record(handle: u64) -> Option<Record> {
    // (The handle is a view's descriptor slot the title passes back, 32
    // bytes.)
    let [tag, i, generation, a, b, c, d, e] = read_record::<8>(handle);
    (tag == VIEW_TAG && generation >> KIND_SHIFT != CONSTANT).then_some(Record { i, generation, carried: [a, b, c, d, e] })
}

/// A description of `N` words, if the title passes one.
fn words<const N: usize>(desc: *const [u32; N]) -> Option<[u32; N]> {
    // SAFETY: the title passes a description or null.
    (!desc.is_null()).then(|| unsafe { desc.read_unaligned() })
}

/// Device method.
pub(crate) extern "system" fn create_cbv(_: This, desc: *const [u32; 4], handle: u64) {
    let _zone = larp_tracy::zone_fine!("views: the title creates a view");
    if let Some([lo, hi, size, _]) = words(desc) {
        let address = u64::from(lo) | u64::from(hi) << 32;
        record(handle, View::Constant(address, size));
    }
}

/// Device method.
pub(crate) extern "system" fn create_srv(
    _: This,
    resource: This,
    desc: *const [u32; 10],
    handle: u64,
) {
    let _zone = larp_tracy::zone_fine!("views: the title creates a view");
    record(handle, View::Shader(resource as usize, words(desc)));
}

/// Device method.
pub(crate) extern "system" fn create_uav(
    _: This,
    resource: This,
    counter: This,
    desc: *const [u32; 10],
    handle: u64,
) {
    let _zone = larp_tracy::zone_fine!("views: the title creates a view");
    let view = View::Unordered(resource as usize, counter as usize, words(desc));
    record(handle, view);
}

/// Device methods 0x230 and 0x238: shader resource and unordered access
/// views of memory the title placed itself, `(resource desc, view desc,
/// handle)`.
pub(crate) extern "system" fn create_placed_srv(
    _: This,
    resource: *const [u32; 14],
    desc: *const [u32; 16],
    handle: u64,
) {
    let _zone = larp_tracy::zone_fine!("views: the title creates a view");
    if let (Some(resource), Some(desc)) = (words(resource), words(desc)) {
        let resource = crate::resource::placed_desc_key(&resource);
        let desc = normalize_placed_desc(false, &desc);
        // A mip handle where the address was: the view of the handle's
        // texture (`crate::mips`; the title's view writers call it directly).
        if crate::mips::is_handle(u64::from(desc[10]) | u64::from(desc[11]) << 32) {
            crate::mips::view_of(&resource, &desc, handle, true);
            return;
        }
        let view = View::Placed(false, resource, desc);
        // A texture of `crate::texevents`: its levels go up now, and the
        // slot is made after their copy, at the next submission.
        let fast = fast_descriptors();
        let takes = if fast { crate::texevents::classify_placed(&view) } else { crate::texevents::takes(&view) };
        if takes {
            crate::texevents::placed(&view);
            if handle != 0 {
                event_record(handle, view);
            }
            return;
        }
        if !fast {
            crate::texevents::left(&view);
        }
        placed_record(handle, view);
    }
}

/// The record of `view`, a view of a mip handle (`crate::mips`), written at
/// the title slot `handle`, as a texture event's ([`event_record`]).
pub(crate) fn write_mip_view(handle: u64, view: View) {
    event_record(handle, view);
}

/// The record of a texture event's `view` (a placed texture of
/// `crate::texevents`, [`create_placed_srv`], or a view of a mip handle,
/// [`write_mip_view`]) written at the title slot `handle`, its slot made at
/// the next drain after the texture's copies.
///
/// The record is the slot's own (`crate::texevents::slot_writing`): a
/// making judges a record of the registry by whether it is the slot's own
/// or copied into it (`crate::texevents::hold`), and so the record it reads
/// and the slot's own record it compares with must be of one time. Every
/// making holds its host heap's lock over the slot's records
/// (`host::HostHeap::mirror_by`) from its read of the record to the end of
/// its judgement; the record and its note as the slot's own are written
/// under that lock ([`apart_from_makings`]), so a making reads both before
/// the write or both after it.
fn event_record(handle: u64, view: View) {
    let host = view.clone();
    let [i, generation] = words_for(view);
    let carried = stage::carry(&host, i, generation);
    #[cfg(feature = "diagnostics")]
    RECORDS[EVENT_WRITES].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    apart_from_makings(handle, || {
        crate::texevents::slot_writing(handle, u64::from(generation) << 32 | u64::from(i));
        write_words(handle, i, generation, Some(carried));
    });
    crate::texevents::slot_written(handle);
}

/// Runs `f`, a write at `handle`, while no making of the slot's host slot
/// runs: under its host heap's lock over the slots' records
/// (`host::HostHeap::apart`), or, before the host heap is made, under the
/// lock its making replays the slots written by then under ([`Heap::host`]).
/// `f` may take the texture registry's lock (after those, as every making
/// does) and no lock of this module's.
fn apart_from_makings<R>(handle: u64, f: impl FnOnce() -> R) -> R {
    let Some((heap, index)) = shader_slot(handle) else {
        return f();
    };
    if let Some(host) = heap.host.get() {
        return match host {
            Some(host) => host.apart(index, f),
            None => f(),
        };
    }
    let pending = heap.pending.lock().unwrap_or_else(|e| e.into_inner());
    match heap.host.get() {
        Some(Some(host)) => {
            drop(pending);
            host.apart(index, f)
        }
        _ => f(),
    }
}

pub(crate) extern "system" fn create_placed_uav(
    _: This,
    resource: *const [u32; 14],
    desc: *const [u32; 16],
    handle: u64,
) {
    let _zone = larp_tracy::zone_fine!("views: the title creates a view");
    if let (Some(resource), Some(desc)) = (words(resource), words(desc)) {
        let resource = crate::resource::placed_desc_key(&resource);
        let desc = normalize_placed_desc(true, &desc);
        placed_record(handle, View::Placed(true, resource, desc));
    }
}

/// [`record`] of a view of placed memory: a view of per-frame memory has
/// its host view made now, by the calling thread, and its record carries
/// the slot, or it reads bytes of the fed heap and its record carries their
/// place ([`Record::carried`], `stage::carry`).
fn placed_record(handle: u64, view: View) {
    if handle == 0 {
        return;
    }
    let host = view.clone();
    let [i, generation] = words_for(view);
    let carried = stage::carry(&host, i, generation);
    write_words(handle, i, generation, Some(carried));
    // With the padding normalized ([`normalize_placed_desc`]) a view of a
    // texture placed where one of the same shape was gets the record that
    // view had, so the slot would be taken for unchanged and keep the old
    // texture's copy, which the old texture's release then makes null (black
    // squares until something makes the slot again, seen at load-in). The
    // title's create always makes the slot, as every create did when the
    // padding made each record new.
    if let Some((heap, index)) = shader_slot(handle)
        && let Some(Some(host)) = heap.host.get()
    {
        host.remake(index, handle, host::By::Write);
        return;
    }
    mirror(handle, host::By::Write);
}

/// Device method.
pub(crate) extern "system" fn create_sampler(_: This, desc: *const [u32; 13], handle: u64) {
    if let Some(desc) = words(desc) {
        record(handle, View::Sampler(desc));
    }
}

/// Device method 0x1e8.
pub(crate) extern "system" fn create_sampler_x(_: This, desc: *const [u32; 27], handle: u64) {
    if let Some(desc) = words(desc) {
        record(handle, View::ConsoleSampler(desc));
    }
}

/// Device method: `count` descriptors of `kind` from `src` to `dst`.
pub(crate) extern "system" fn copy_simple(_: This, count: u32, dst: u64, src: u64, kind: u32) {
    let _zone = larp_tracy::zone_fine!("views: the title copies views");
    let step = u64::from(increment(kind).unwrap_or(0));
    let len = u64::from(count) * step;
    if dst != 0 && src != 0 {
        // Slot by slot, each write counted in its stripe ([`writing`]); from
        // the last slot back where the destination overlaps the source past
        // its start, as a copy of the whole range would.
        let back = dst > src && dst < src + len;
        for k in 0..u64::from(count) {
            let at = (if back { u64::from(count) - 1 - k } else { k }) * step;
            let _writing = writing(dst + at);
            // SAFETY: both ranges are descriptor slots the title owns.
            unsafe { std::ptr::copy((src + at) as *const u8, (dst + at) as *mut u8, step as usize) };
        }
        for i in 0..u64::from(count) {
            mirror(dst + i * step, host::By::Write);
        }
        // The only writes into the title's persistent tables.
        if kind == VIEWS_KIND {
            crate::tablefill::written(dst, len);
        }
    }
}

fn fast_descriptors() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool(&ENABLED, "LARP_DESCRIPTOR_FAST", "inline small descriptor ranges and reuse texture lookups")
}

type DescriptorRange = (u64, u32);

// Inspired by VODKA #4539. Snapshot both sets *before* the first write,
// including when handles point back into the caller's table. Only unusually
// fragmented copies need heap storage. Null sizes denote one per range.
const INLINE_RANGES: usize = 16;

fn visit_copies(
    src: &[DescriptorRange], dst: &[DescriptorRange], step: u32,
    mut visit: impl FnMut(u32, u64, u64),
) {
    let mut dst = dst.iter().copied();
    let (mut to, mut room) = (0, 0);
    for &(mut from, mut left) in src {
        while left != 0 {
            while room == 0 {
                let Some(next) = dst.next() else { return };
                (to, room) = next;
            }
            let count = room.min(left);
            visit(count, to, from);
            let bytes = u64::from(count) * u64::from(step);
            (to, from, room, left) = (to + bytes, from + bytes, room - count, left - count);
        }
    }
}

#[test]
fn descriptor_copies_keep_source_order_skip_empty_spans_and_stop_at_the_end() {
    let mut seen = Vec::new();
    visit_copies(&[(20, 0), (32, 3), (70, 4)], &[(16, 1), (40, 0), (80, 4)], 4, |n, d, s| seen.push((n, d, s)));
    assert_eq!(seen, [(1, 16, 32), (2, 80, 36), (2, 88, 70)]);
    visit_copies(&[], &[(1, 4)], 4, |_, _, _| unreachable!());
    visit_copies(&[(1, 4)], &[], 4, |_, _, _| unreachable!());
}

/// Device method: ranges of descriptors (start and count each) gathered
/// from the sources and scattered to the destinations, in order.
#[allow(clippy::too_many_arguments)] // the method's own arguments
pub(crate) extern "system" fn copy(
    _: This,
    dst_ranges: u32,
    dst_starts: *const u64,
    dst_sizes: *const u32,
    src_ranges: u32,
    src_starts: *const u64,
    src_sizes: *const u32,
    kind: u32,
) {
    let _zone = larp_tracy::zone_fine!("views: the title copies views");
    let Some(step) = increment(kind) else {
        return;
    };
    if dst_starts.is_null() || src_starts.is_null() {
        return;
    }
    let n = src_ranges as usize;
    let m = dst_ranges as usize;
    if n == 0 || m == 0 {
        return;
    }
    let mut local = [(0, 0); INLINE_RANGES];
    let mut large;
    let ranges = if fast_descriptors() && n + m <= INLINE_RANGES {
        &mut local[..n + m]
    } else {
        large = vec![(0, 0); n + m];
        large.as_mut_slice()
    };
    let (src, dst) = ranges.split_at_mut(n);
    let snapshot = |out: &mut [DescriptorRange], starts: *const u64, sizes: *const u32| {
        for (i, slot) in out.iter_mut().enumerate() {
            // SAFETY: each caller-supplied pointer covers the corresponding
            // range count. The optional sizes array may be absent.
            unsafe {
                *slot = (*starts.add(i), if sizes.is_null() { 1 } else { *sizes.add(i) });
            }
        }
    };
    snapshot(src, src_starts, src_sizes);
    snapshot(dst, dst_starts, dst_sizes);
    visit_copies(src, dst, step, |count, to, from| copy_simple(std::ptr::null(), count, to, from, kind));
}

/// The view recorded at `handle`, if one is.
pub(crate) fn rtv_record(handle: u64) -> Option<RtvRecord> {
    tagged_record(handle, RTV_TAG)
}

/// The depth view recorded at `handle`, if one is.
pub(crate) fn dsv_record(handle: u64) -> Option<RtvRecord> {
    tagged_record(handle, DSV_TAG)
}

fn tagged_record(handle: u64, tag: u32) -> Option<RtvRecord> {
    if handle == 0 {
        return None;
    }
    // SAFETY: the handle is a descriptor slot the title passes back.
    let record = unsafe { (handle as *const RtvRecord).read_unaligned() };
    (record.tag == tag).then_some(record)
}

/// Device method.
pub(crate) extern "system" fn create_heap(
    _: This,
    desc_ptr: *const HeapDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(&desc) = (unsafe { desc_ptr.as_ref() }) else {
        return E_INVALIDARG;
    };
    let Some(size) = increment(desc.kind).map(|i| u64::from(i) * u64::from(desc.count.max(1)))
    else {
        return E_INVALIDARG;
    };
    // SAFETY: read only as a hint: a title that passes the plain
    // description has its own stack or data after it.
    let placement = unsafe { desc_ptr.add(1).cast::<Placement>().read_unaligned() };
    // shortcut: a placement is recognised by its size matching the count,
    // since the plain and extended descriptions share the slot and the
    // interface version; find the flag that tells them apart if a title
    // trips over this.
    let placed = placement.address != 0 && placement.size == size;
    tracing::debug!(?desc, placed, "descriptor heap: created");
    let (start, memory) = if placed {
        (placement.address, None)
    } else {
        match Memory::zeroed(size, 64) {
            Ok(memory) => (memory.address(), Some(memory)),
            Err(hr) => return hr,
        }
    };
    let visible = desc.shader_visible();
    let heap = Box::new(Heap {
        object: Object::new(&FUNCTIONS),
        desc,
        start,
        memory,
        host: OnceLock::new(),
        pending: Default::default(),
        making: Default::default(),
        freed: Condvar::new(),
        last_fail_ms: Default::default(),
        failures: Default::default(),
    });
    if visible {
        let at = std::ptr::from_ref::<Heap>(&heap) as usize;
        shader_heaps_change(|heaps| heaps.push((start, start + size, at)));
    }
    object::hand_out(DESCRIPTOR_HEAP, heap, iid, &HEAP_IIDS, out)
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = object::is(iid, &HEAP_IIDS).then_some(this);
    object::answer(DESCRIPTOR_HEAP, iid, found, out)
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Heap>(this)
}
extern "system" fn desc(this: This, out: *mut HeapDesc) {
    if !out.is_null() {
        // SAFETY: checked non-null; the title passes room for a description.
        unsafe { out.write(heap(this).desc) };
    }
}
/// The same address for the CPU and the GPU start.
extern "system" fn start(this: This) -> u64 {
    heap(this).start
}

/// IUnknown 3, object 4, device child 1, heap 3.
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<DESCRIPTOR_HEAP, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    f[8] = desc as *const (); // 0x40
    f[9] = start as *const (); // 0x48 CPU
    f[10] = start as *const (); // 0x50 GPU
    Table(f)
};

#[cfg(test)]
mod shader_heap_tests {
    use super::*;

    #[test]
    fn only_shader_visible_views_and_samplers_enter_the_registry() {
        for kind in 0..4 {
            for flags in [0, 2, SHADER_VISIBLE, SHADER_VISIBLE | 2] {
                let desc = HeapDesc {
                    kind,
                    count: 1,
                    flags,
                    nodes: 0,
                };
                assert_eq!(desc.shader_visible(), kind < 2 && flags & 1 != 0);
            }
        }
    }

    #[test]
    fn a_drop_unregisters_every_heap_with_the_release_off_and_only_visible_ones_on() {
        for kind in 0..4 {
            for flags in [0, SHADER_VISIBLE] {
                let desc = HeapDesc {
                    kind,
                    count: 1,
                    flags,
                    nodes: 0,
                };
                assert!(
                    heap_drop_unregisters(&desc, false),
                    "off: the old unconditional drop for kind {kind} flags {flags}"
                );
                assert_eq!(heap_drop_unregisters(&desc, true), desc.shader_visible());
            }
        }
    }

    #[test]
    fn refresh_reuses_storage_and_preserves_first_match_and_bounds() {
        let heaps = ShaderHeaps::default();
        let mut snapshot = HeapSnapshot::default();
        assert_eq!(heaps.find(32, &mut snapshot), None);
        heaps.change(|ranges| ranges.extend([(32, 96, 1), (64, 128, 2)]), true);
        assert_eq!(heaps.find(31, &mut snapshot), None);
        assert_eq!(heaps.find(32, &mut snapshot), Some(1));
        assert_eq!(heaps.find(95, &mut snapshot), Some(1));
        assert_eq!(heaps.find(96, &mut snapshot), Some(2));
        assert_eq!(heaps.find(128, &mut snapshot), None);

        let storage = snapshot.ranges.as_ptr();
        std::thread::scope(|s| {
            s.spawn(|| heaps.change(|ranges| ranges.retain(|&(_, _, at)| at != 1), true));
        });
        assert_eq!(heaps.find(32, &mut snapshot), None);
        assert_eq!(heaps.find(64, &mut snapshot), Some(2));
        heaps.change(|ranges| ranges.clear(), true);
        assert_eq!(heaps.find(64, &mut snapshot), None);
        heaps.change(|ranges| ranges.push((32, 96, 3)), true);
        assert_eq!(heaps.find(64, &mut snapshot), Some(3));
        assert_eq!(snapshot.ranges.as_ptr(), storage);
    }

    #[test]
    fn saturated_generation_never_reuses_a_stale_address() {
        let mut heaps = ShaderHeaps::default();
        *heaps.generation.get_mut() = u64::MAX - 1;
        let mut snapshot = HeapSnapshot::default();
        heaps.change(|ranges| ranges.push((0, 32, 1)), true);
        assert_eq!(heaps.find(0, &mut snapshot), Some(1));
        heaps.change(|ranges| ranges[0].2 = 2, true);
        assert_eq!(heaps.find(0, &mut HeapSnapshot::default()), Some(2));
        assert_eq!(heaps.find(0, &mut snapshot), Some(2));
        heaps.change(|ranges| ranges.clear(), true);
        assert_eq!(heaps.find(0, &mut snapshot), None);
    }
}

#[cfg(test)]
mod view_index_tests {
    use super::{View, ViewIndex, view_hash};

    #[test]
    fn collision_buckets_preserve_identity_and_shrink_on_removal() {
        let first = View::Constant(0x1000, 256);
        let second = View::Constant(0x2000, 512);
        let list = vec![(first.clone(), 1), (second.clone(), 1)];
        let hash = 0x1234_5678_9abc_def0;
        let mut index = ViewIndex::new();

        index.insert(hash, 0, &list);
        index.insert(hash, 1, &list);
        assert_eq!(index.get(hash, &first, &list), Some(0));
        assert_eq!(index.get(hash, &second, &list), Some(1));
        assert_eq!(index.len(), 2);

        index.remove(hash, 0);
        assert_eq!(index.get(hash, &first, &list), None);
        assert_eq!(index.get(hash, &second, &list), Some(1));
        assert_eq!(index.len(), 1);
        assert!(matches!(
            index.0.get(&hash),
            Some(super::ViewIndexEntry::Single(1))
        ));

        index.remove(hash, 1);
        assert_eq!(index.len(), 0);
        assert!(index.0.is_empty());
        assert_eq!(index.memory_bytes(), 0);
    }

    #[test]
    fn hash_index_uses_less_memory_than_duplicate_view_keys() {
        let old_entry = std::mem::size_of::<(View, u32)>() as u64 * 3 / 2;
        let new_entry = std::mem::size_of::<(u64, super::ViewIndexEntry)>() as u64 * 3 / 2;
        let saved_per_view = old_entry - new_entry;

        assert!(saved_per_view >= 100);
        assert!(
            saved_per_view * 3_250_000 >= 300 * 1024 * 1024,
            "the observed 3.25M-entry workload should save at least 300 MiB"
        );
    }

    #[test]
    fn unique_entries_use_the_canonical_view_in_the_list() {
        let view = View::Constant(0x4000, 1024);
        let list = vec![(view.clone(), 1)];
        let hash = view_hash(&view);
        let mut index = ViewIndex::new();

        index.insert(hash, 0, &list);
        assert_eq!(index.get(hash, &view, &list), Some(0));
        assert!(index.memory_bytes() > 0);

        index.remove(hash, 0);
        assert_eq!(index.len(), 0);
        assert_eq!(index.memory_bytes(), 0);
    }
}

#[cfg(test)]
mod views_table_tests {
    use super::*;

    fn test_views(give_back: bool) -> Views {
        Views {
            list: entries::Entries::with_give_back(give_back),
            index: ViewIndex::new(),
            by_resource: std::collections::BTreeMap::new(),
            ownerless: std::collections::VecDeque::new(),
            shapes: 0,
        }
    }

    /// The view entry `i` names at `generation`, in `views` (as [`view_at`]).
    fn named_in(views: &mut Views, [i, generation]: [u32; 2]) -> Option<View> {
        let (view, current) = views.list.get(i)?;
        let view = (current == generation).then(|| view.clone())?;
        views.list.touch(i, generation);
        Some(view)
    }

    /// Whether entry `words` names a view in `views`, without using it.
    fn names(views: &Views, [i, generation]: [u32; 2]) -> bool {
        views.list.get(i).is_some_and(|(_, g)| g == generation)
    }

    #[test]
    fn ownerless_entries_past_the_cap_are_freed_oldest_first() {
        let mut views = test_views(true);
        let first = views.entry_kept(View::Constant(1 << 50, 256), 2, None);
        let second = views.entry_kept(View::Constant(2 << 50, 256), 2, None);
        // The same view again is no new entry.
        assert_eq!(views.entry_kept(View::Constant(1 << 50, 256), 2, None), first);
        views.entry_kept(View::Constant(3 << 50, 256), 2, None);
        assert_eq!(views.ownerless.len(), 2);
        assert!(!names(&views, first));
        assert!(names(&views, second));
        // A view of a resource is never counted; cap 0 keeps all.
        views.entry_kept(View::Shader(0x1000, None), 2, None);
        views.entry_kept(View::Constant(4 << 50, 256), 0, None);
        assert_eq!(views.ownerless.len(), 2);
    }

    #[test]
    fn aged_ownerless_entries_stay_while_used_and_go_once_unused() {
        const AGED: Option<fn(u32, u32) -> bool> = Some(|_, _| false);
        let constant = |n: u64| View::Constant(n << 50, 256);
        let mut views = test_views(true);
        let a = views.entry_kept(constant(1), 2, AGED);
        let b = views.entry_kept(constant(2), 2, AGED);
        // Made counts as used: the first round past the cap only looks, the
        // oldest goes at the second.
        let c = views.entry_kept(constant(3), 2, AGED);
        assert!(!names(&views, a));
        assert!(names(&views, b) && names(&views, c));
        // `b` is read through its record: kept, `c` goes in its place.
        assert_eq!(named_in(&mut views, b), Some(constant(2)));
        let d = views.entry_kept(constant(4), 2, AGED);
        assert!(!names(&views, c), "unused since its look");
        assert!(names(&views, b) && names(&views, d));
        // Held by a list's kept view: kept however long unused.
        let held: Option<fn(u32, u32) -> bool> = Some(|_, _| true);
        for n in 6..20 {
            views.entry_kept(constant(n), 2, held);
        }
        assert!(names(&views, d));
        // Asked for again, a view gone is an entry again, at a new generation.
        let again = views.entry_kept(constant(1), 2, AGED);
        assert_ne!(again, a);
        assert_eq!(named_in(&mut views, again), Some(constant(1)));
    }

    #[test]
    fn an_entry_goes_with_its_resource_and_a_new_view_of_it_is_made_again() {
        let mut views = test_views(true);
        let resource = 0x5000;
        let counter = 0x6000;
        let view = View::Unordered(resource, counter, None);
        let hash = view_hash(&view);
        let words = views.entry_made(view.clone(), hash, None);
        assert_eq!(named_in(&mut views, words), Some(view.clone()));
        assert_eq!(views.by_resource.get(&counter), Some(&vec![words[0]]));
        // The resource goes (as `forget`): the entry with it.
        let entries = views.by_resource.remove(&resource).unwrap();
        for i in entries {
            views.free_released(i, hash, &view, resource);
        }
        assert_eq!(named_in(&mut views, words), None);
        assert_eq!(views.index.len(), 0);
        // The counter forgets the entry too (with the switch on).
        if entries::trim() {
            assert!(!views.by_resource.contains_key(&counter));
        }
        // Its page went back: nothing alive in it.
        assert_eq!(views.list.pages_held(), 0);
        // A view asked for again is made again, never read stale.
        let again = views.entry_made(view.clone(), hash, None);
        assert_eq!(again[0], words[0]);
        assert_ne!(again[1], words[1]);
        assert_eq!(named_in(&mut views, again), Some(view));
        assert_eq!(named_in(&mut views, words), None);
    }
}

#[cfg(test)]
mod tests {
    use super::{normalize_placed_desc, shape_of};

    #[test]
    fn shape_tag_leaves_every_number_whole() {
        use super::{SHAPE_NUMBER_MASK, SHAPES, shape_tag};
        assert!(SHAPES as u32 <= SHAPE_NUMBER_MASK);
        for h in [0, u64::MAX, 0x1234_5678_9ABC_DEF0, 1 << 40, 0xFF << 32] {
            let entry = shape_tag(h) | SHAPES as u32;
            assert_eq!(entry & SHAPE_NUMBER_MASK, SHAPES as u32);
            assert_eq!(entry & !SHAPE_NUMBER_MASK, shape_tag(h));
        }
        assert_ne!(shape_tag(1 << 32), shape_tag(0));
    }

    #[test]
    fn normalize_placed_desc_preserves_tex1d_array_srv_min_lod_clamp() {
        let mut a = [0xDEAD_BEEF; 16];
        a[0] = 28; // DXGI_FORMAT_R8G8B8A8_UNORM
        a[1] = 3; // D3D12_SRV_DIMENSION_TEXTURE1DARRAY
        a[2] = 0x1688; // Shader4ComponentMapping
        a[3] = 0xCAFE_BABE; // alignment padding (must be zeroed)
        a[4] = 0; // MostDetailedMip
        a[5] = 4; // MipLevels
        a[6] = 1; // FirstArraySlice
        a[7] = 2; // ArraySize
        a[8] = 2.0f32.to_bits(); // ResourceMinLODClamp (must survive)
        a[9] = 0xBAAD_F00D; // union tail padding (must be zeroed)
        a[10] = 0x1111_2222; // placed address lo
        a[11] = 0x0000_0001; // placed address hi
        // a[12..16] stay 0xDEAD_BEEF (console trailing fields, must be zeroed)

        let norm_a = normalize_placed_desc(false, &a);
        assert_eq!(norm_a[3], 0, "SRV alignment padding word 3 must be zeroed");
        assert_eq!(
            norm_a[8],
            2.0f32.to_bits(),
            "Texture1DArray SRV ResourceMinLODClamp (word 8) must be preserved"
        );
        assert_eq!(norm_a[9], 0, "SRV union tail word 9 must be zeroed");
        assert_eq!(norm_a[10], a[10]);
        assert_eq!(norm_a[11], a[11]);
        assert_eq!(&norm_a[12..], &[0, 0, 0, 0], "console trailing words 12..16 must be zeroed");

        let mut b = a;
        b[8] = 3.0f32.to_bits();
        let resource = [0u32; 14];
        assert_ne!(
            shape_of(false, &resource, &a).0,
            shape_of(false, &resource, &b).0,
            "Texture1DArray SRVs with different ResourceMinLODClamp must produce distinct Shape keys"
        );

        let mut a_dirty = a;
        a_dirty[3] = 0x1234_5678;
        a_dirty[9] = 0x8765_4321;
        a_dirty[12] = 0xAAAA_BBBB;
        assert_eq!(
            shape_of(false, &resource, &a).0,
            shape_of(false, &resource, &a_dirty).0,
            "identical Texture1DArray SRVs with different padding/tail garbage must produce the same Shape key"
        );

        // UAV Texture1DArray uses 5 words (0..5); words 5..10 remain zeroed.
        let mut uav = [0xDEAD_BEEF; 16];
        uav[0] = 28;
        uav[1] = 3; // D3D12_UAV_DIMENSION_TEXTURE1DARRAY
        uav[2] = 0; // MipSlice
        uav[3] = 1; // FirstArraySlice
        uav[4] = 2; // ArraySize
        uav[10] = 0x3333_4444;
        uav[11] = 0x0000_0002;
        let norm_uav = normalize_placed_desc(true, &uav);
        assert_eq!(&norm_uav[..5], &uav[..5]);
        assert_eq!(&norm_uav[5..10], &[0; 5]);
        assert_eq!(norm_uav[10], uav[10]);
        assert_eq!(norm_uav[11], uav[11]);
        assert_eq!(&norm_uav[12..], &[0; 4]);
    }
}

#[cfg(test)]
mod read_record_tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Barrier};

    #[test]
    fn entry_of_names_only_an_unshifted_view_record() {
        assert_eq!(entry_of([VIEW_TAG, 7, 0]), Some(7));
        assert_eq!(entry_of([VIEW_TAG, 7, 1 << KIND_SHIFT]), None);
        assert_eq!(entry_of([0, 7, 0]), None);
    }

    #[test]
    fn spin_budget_yields_at_64_and_sleeps_after_128_with_old_budget_behind_the_switch() {
        assert_eq!(READ_RECORD_YIELD, 64);
        assert_eq!(READ_RECORD_SPINS, 128);
        assert_eq!(READ_RECORD_SPINS_LEGACY, 2048);
        assert_eq!(read_record_budget(true), (128, 64));
        assert_eq!(read_record_budget(false), (2048, 0));
    }

    #[test]
    fn descriptor_read_yield_defaults_on_and_zero_or_off_disables_extra_yields() {
        for value in [None, Some(""), Some("1"), Some("true"), Some("other")] {
            assert!(read_yield_on(value), "{value:?}");
        }
        for value in [Some("0"), Some(" 0 "), Some("off"), Some(" OFF ")] {
            assert!(!read_yield_on(value), "{value:?}");
        }
        assert!(read_yield_at(64, 64, false));
        assert!(!read_yield_at(80, 64, false));
        assert!(read_yield_at(80, 64, true));
        assert!(read_yield_at(96, 64, true));
        assert!(read_yield_at(112, 64, true));
        assert!(!read_yield_at(65, 64, true));
        assert!(!read_yield_at(128, 64, true));
        assert!(!read_yield_at(64, 0, true), "legacy spin budget has no yield");
        assert!(!read_yield_at(2048, 0, true));
    }

    #[repr(align(32))]
    struct Slot([AtomicU32; 8]);

    #[test]
    fn concurrent_reads_never_tear_under_writer_stripes() {
        let slot = Arc::new(Slot(std::array::from_fn(|k| AtomicU32::new(if k == 0 { VIEW_TAG } else { 0 }))));
        let handle = slot.0.as_ptr() as u64;
        assert_eq!(handle & 15, 0);
        let start = Arc::new(Barrier::new(2));
        let writer_slot = Arc::clone(&slot);
        let writer_start = Arc::clone(&start);
        let writer = std::thread::spawn(move || {
            writer_start.wait();
            for counter in 1..=4000u32 {
                let _writing = writing(handle);
                for (k, word) in writer_slot.0.iter().enumerate() {
                    word.store(if k == 0 { VIEW_TAG } else { counter }, Ordering::Relaxed);
                }
            }
        });
        start.wait();
        for _ in 0..4000 {
            let [tag, i, generation, a, b, c, d, e] = read_record::<8>(handle);
            assert_eq!(tag, VIEW_TAG);
            assert_eq!([i, generation, a, b, c, d, e], [generation; 7]);
        }
        writer.join().unwrap();
    }
}

#[cfg(test)]
mod retry_tests {
    use super::{make_or_retry, mirror_or_queue, queue_pending, retry_delay_ms, retry_due, retry_value, MAX_RETRY_AFTER_MS, RETRY_AFTER_MS};
    use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc, Condvar, Mutex, OnceLock};
    use std::time::Duration;

    type Fake = Arc<Mutex<Vec<u32>>>;

    #[derive(Clone)]
    struct Harness {
        cell: Arc<OnceLock<Option<Fake>>>,
        making: Arc<Mutex<bool>>,
        freed: Arc<Condvar>,
        last_fail: Arc<AtomicU64>,
        failures: Arc<AtomicU32>,
        pending: Arc<Mutex<Vec<u32>>>,
        clock: Arc<AtomicU64>,
    }

    impl Harness {
        fn new(pending: Vec<u32>) -> Self {
            Self {
                cell: Arc::new(OnceLock::new()),
                making: Arc::new(Mutex::new(false)),
                freed: Arc::new(Condvar::new()),
                last_fail: Arc::new(AtomicU64::new(0)),
                failures: Arc::new(AtomicU32::new(0)),
                pending: Arc::new(Mutex::new(pending)),
                clock: Arc::new(AtomicU64::new(10)),
            }
        }

        fn ask(&self, retry: bool, make: impl FnOnce() -> Option<Fake>) -> Option<Fake> {
            self.ask_with(retry, make, |fake, pending| {
                fake.lock().unwrap().extend(pending.drain(..));
            })
        }

        fn ask_with(
            &self,
            retry: bool,
            make: impl FnOnce() -> Option<Fake>,
            replay: impl Fn(&Fake, &mut Vec<u32>),
        ) -> Option<Fake> {
            let clock = Arc::clone(&self.clock);
            make_or_retry(
                &self.cell,
                &self.making,
                &self.freed,
                &self.last_fail,
                &self.failures,
                &self.pending,
                retry,
                move || clock.load(Ordering::Relaxed),
                make,
                replay,
            )
            .map(Arc::clone)
        }

        fn pending_now(&self) -> Vec<u32> {
            self.pending.lock().unwrap().clone()
        }
    }

    fn fake_of(values: &[u32]) -> Fake {
        Arc::new(Mutex::new(values.to_vec()))
    }

    #[test]
    fn retry_value_accepts_only_explicit_yes_values() {
        use std::ffi::OsStr;
        let on: Vec<Option<&OsStr>> = [
            Some(OsStr::new("1")),
            Some(OsStr::new(" 1 ")),
            Some(OsStr::new("on")),
            Some(OsStr::new("ON")),
            Some(OsStr::new("true")),
            Some(OsStr::new(" True ")),
            Some(OsStr::new("yes")),
            Some(OsStr::new("YES")),
        ]
        .into_iter()
        .collect();
        for value in on {
            assert!(retry_value(value), "{:?} should enable", value);
        }
        for value in [None, Some(OsStr::new("0")), Some(OsStr::new("off")), Some(OsStr::new("false")), Some(OsStr::new("no")), Some(OsStr::new("2")), Some(OsStr::new("garbage")), Some(OsStr::new(""))] {
            assert!(!retry_value(value), "{:?} should not enable", value);
        }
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
    fn failed_make_rests_then_retries_and_replays_pending() {
        let h = Harness::new(vec![3, 7]);
        let tries = Arc::new(AtomicUsize::new(0));
        let pending_probe = Arc::clone(&h.pending);
        let attempt = Arc::clone(&tries);
        assert!(h
            .ask(true, move || {
                attempt.fetch_add(1, Ordering::Relaxed);
                // The make runs outside pending.
                assert!(pending_probe.try_lock().is_ok());
                None
            })
            .is_none());
        assert_eq!(tries.load(Ordering::Relaxed), 1);
        // A failed make leaves the cell empty (not Some(None)) and pending intact.
        assert!(h.cell.get().is_none());
        assert_eq!(h.pending_now(), vec![3, 7]);
        // Still resting: no new try.
        h.clock.store(500, Ordering::Relaxed);
        let attempt = Arc::clone(&tries);
        assert!(h
            .ask(true, move || {
                attempt.fetch_add(1, Ordering::Relaxed);
                Some(fake_of(&[]))
            })
            .is_none());
        assert_eq!(tries.load(Ordering::Relaxed), 1);
        // Rested (failure at t=10, due at 1010): succeeds, replays, publishes.
        h.clock.store(1010, Ordering::Relaxed);
        let attempt = Arc::clone(&tries);
        let made = h
            .ask(true, move || {
                attempt.fetch_add(1, Ordering::Relaxed);
                Some(fake_of(&[]))
            })
            .expect("the retry makes the heap");
        assert_eq!(tries.load(Ordering::Relaxed), 2);
        assert_eq!(*made.lock().unwrap(), vec![3, 7]);
        assert_eq!(h.pending_now(), Vec::<u32>::new());
        assert!(matches!(h.cell.get(), Some(Some(_))));
        // Kept: a later ask returns the same heap without remaking.
        let attempt = Arc::clone(&tries);
        let again = h
            .ask(true, move || {
                attempt.fetch_add(1, Ordering::Relaxed);
                Some(fake_of(&[99]))
            })
            .expect("the published heap");
        assert!(Arc::ptr_eq(&made, &again));
        assert_eq!(tries.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn slow_failed_make_rests_a_full_rest_from_its_failure() {
        let h = Harness::new(vec![5]);
        let tries = Arc::new(AtomicUsize::new(0));
        let clock = Arc::clone(&h.clock);
        let attempt = Arc::clone(&tries);
        assert!(h
            .ask(true, move || {
                attempt.fetch_add(1, Ordering::Relaxed);
                clock.fetch_add(1500, Ordering::Relaxed);
                None
            })
            .is_none());
        // Failed at t=1510: at 2000 and 2509 no retry, at 2510 a retry runs.
        for at in [2000, 2509] {
            h.clock.store(at, Ordering::Relaxed);
            let attempt = Arc::clone(&tries);
            assert!(h
                .ask(true, move || {
                    attempt.fetch_add(1, Ordering::Relaxed);
                    Some(fake_of(&[]))
                })
                .is_none());
            assert_eq!(tries.load(Ordering::Relaxed), 1, "still resting at {at}");
        }
        h.clock.store(2510, Ordering::Relaxed);
        let attempt = Arc::clone(&tries);
        let made = h
            .ask(true, move || {
                attempt.fetch_add(1, Ordering::Relaxed);
                Some(fake_of(&[]))
            })
            .expect("rested");
        assert_eq!(*made.lock().unwrap(), vec![5]);
        assert_eq!(tries.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn waiters_share_a_successful_make_in_flight() {
        let h = Harness::new(vec![3]);
        let tries = Arc::new(AtomicUsize::new(0));
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let maker_h = h.clone();
        let maker_tries = Arc::clone(&tries);
        let maker_thread = std::thread::spawn(move || {
            maker_h.ask(true, move || {
                maker_tries.fetch_add(1, Ordering::Relaxed);
                entered_tx.send(()).unwrap();
                release_rx.lock().unwrap().recv().unwrap();
                Some(fake_of(&[]))
            })
        });
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("the maker is in its make");
        let mut waiters = Vec::new();
        for _ in 0..3 {
            let waiter = h.clone();
            let waiter_tries = Arc::clone(&tries);
            waiters.push(std::thread::spawn(move || {
                waiter.ask(true, move || {
                    waiter_tries.fetch_add(1, Ordering::Relaxed);
                    Some(fake_of(&[42]))
                })
            }));
        }
        std::thread::sleep(Duration::from_millis(200));
        assert!(waiters.iter().all(|w| !w.is_finished()), "waiters block for the maker");
        release_tx.send(()).unwrap();
        let made = maker_thread.join().expect("the maker ends").expect("the maker made");
        assert_eq!(*made.lock().unwrap(), vec![3]);
        for waiter in waiters {
            let got = waiter.join().expect("the waiter ends").expect("the waiter shares the heap");
            assert!(Arc::ptr_eq(&made, &got));
        }
        assert_eq!(tries.load(Ordering::Relaxed), 1, "one make for all asks");
    }

    #[test]
    fn waiters_share_a_failed_make_and_rest() {
        let h = Harness::new(vec![3]);
        h.clock.store(1000, Ordering::Relaxed);
        let tries = Arc::new(AtomicUsize::new(0));
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let maker_h = h.clone();
        let maker_tries = Arc::clone(&tries);
        let maker_thread = std::thread::spawn(move || {
            maker_h.ask(true, move || {
                maker_tries.fetch_add(1, Ordering::Relaxed);
                entered_tx.send(()).unwrap();
                release_rx.lock().unwrap().recv().unwrap();
                None
            })
        });
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("the maker is in its make");
        let mut waiters = Vec::new();
        for _ in 0..3 {
            let waiter = h.clone();
            let waiter_tries = Arc::clone(&tries);
            waiters.push(std::thread::spawn(move || {
                waiter.ask(true, move || {
                    waiter_tries.fetch_add(1, Ordering::Relaxed);
                    Some(fake_of(&[]))
                })
            }));
        }
        std::thread::sleep(Duration::from_millis(200));
        assert!(waiters.iter().all(|w| !w.is_finished()), "waiters block for the maker");
        release_tx.send(()).unwrap();
        assert!(maker_thread.join().expect("the maker ends").is_none());
        for waiter in waiters {
            assert!(waiter.join().expect("the waiter ends").is_none(), "waiters share the failure");
        }
        assert_eq!(tries.load(Ordering::Relaxed), 1);
        assert!(h.cell.get().is_none());
        assert_eq!(h.pending_now(), vec![3]);
        // The failure rests: an immediate ask makes nothing.
        let attempt = Arc::clone(&tries);
        assert!(h
            .ask(true, move || {
                attempt.fetch_add(1, Ordering::Relaxed);
                Some(fake_of(&[]))
            })
            .is_none());
        assert_eq!(tries.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn unwinding_make_wakes_and_the_next_ask_retries() {
        let h = Harness::new(vec![9]);
        let maker_h = h.clone();
        let thread = std::thread::spawn(move || {
            maker_h.ask(true, move || -> Option<Fake> { panic!("make unwound") })
        });
        assert!(thread.join().is_err(), "the maker unwinds");
        assert!(h.cell.get().is_none());
        assert!(!*h.making.lock().unwrap(), "the reservation is released");
        let made = h.ask(true, || Some(fake_of(&[]))).expect("the next ask retries");
        assert_eq!(*made.lock().unwrap(), vec![9]);
    }

    #[test]
    fn writer_at_publication_mirrors_directly_not_queues() {
        let h = Harness::new(vec![3]);
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let maker_h = h.clone();
        let replay_entered = entered_tx.clone();
        let replay_release = Arc::clone(&release_rx);
        let maker_thread = std::thread::spawn(move || {
            maker_h.ask_with(
                true,
                || Some(fake_of(&[])),
                move |fake, pending| {
                    // Paused under pending, before the cell publishes: a writer
                    // that saw the empty cell blocks on pending here.
                    replay_entered.send(()).unwrap();
                    replay_release.lock().unwrap().recv().unwrap();
                    fake.lock().unwrap().extend(pending.drain(..));
                },
            )
        });
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("the maker is replaying under pending");
        assert!(h.cell.get().is_none(), "nothing is published mid-replay");
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let writer_h = h.clone();
        let writer = std::thread::spawn(move || {
            mirror_or_queue(&writer_h.cell, &writer_h.pending, 16, true, 7, |fake| {
                fake.lock().unwrap().push(7);
            });
            done_tx.send(()).unwrap();
        });
        assert!(done_rx.recv_timeout(Duration::from_millis(200)).is_err(), "the writer waits on pending");
        release_tx.send(()).unwrap();
        let made = maker_thread.join().expect("the maker ends").expect("published");
        done_rx.recv_timeout(Duration::from_secs(5)).expect("the writer finishes");
        writer.join().expect("the writer ends");
        assert_eq!(*made.lock().unwrap(), vec![3, 7], "replayed 3, then the writer mirrored 7 directly");
        assert_eq!(h.pending_now(), Vec::<u32>::new());
    }

    #[test]
    fn pending_queue_is_bounded_past_twice_the_count() {
        let mut pending: Vec<u32> = Vec::new();
        // Below the bound: order and duplicates kept.
        for index in [9, 4, 7, 0] {
            queue_pending(&mut pending, 4, index);
        }
        assert_eq!(pending, vec![9, 4, 7, 0]);
        // A permanently failing heap: repeated writes collapse past 2xcount.
        for _ in 0..100 {
            queue_pending(&mut pending, 4, 7);
            assert!(pending.len() <= 8, "bounded, got {}", pending.len());
        }
        assert_eq!(pending, vec![0, 4, 7, 9]);
        // Every distinct slot survives the collapse.
        let mut scrambled: Vec<u32> = Vec::new();
        for index in [5, 1, 5, 3, 1, 4, 2, 0, 5, 3] {
            queue_pending(&mut scrambled, 4, index);
        }
        // Collapsed once past the bound, then regrowing below it appends again;
        // the next pushes past the bound collapse it once more, all slots kept.
        for index in [5, 3] {
            queue_pending(&mut scrambled, 4, index);
        }
        assert_eq!(scrambled, vec![0, 1, 2, 3, 4, 5]);
        // Count 0: the bound is 0, each push past the first collapses, no panic.
        let mut zero: Vec<u32> = Vec::new();
        for index in [3, 1, 3, 1] {
            queue_pending(&mut zero, 0, index);
        }
        assert_eq!(zero, vec![1, 3]);
    }

    #[test]
    fn mirror_or_queue_states() {
        let h = Harness::new(Vec::new());
        // Empty cell, retry off: the old plain push, duplicates kept past any bound.
        for _ in 0..9 {
            mirror_or_queue(&h.cell, &h.pending, 4, false, 7, |_: &Fake| panic!("nothing to mirror into"));
        }
        assert_eq!(h.pending_now(), vec![7; 9]);
        // Empty cell, retry on: bounded queueing.
        let h2 = Harness::new(Vec::new());
        for _ in 0..9 {
            mirror_or_queue(&h2.cell, &h2.pending, 4, true, 7, |_: &Fake| panic!("nothing to mirror into"));
        }
        assert_eq!(h2.pending_now(), vec![7]);
    }

    #[test]
    fn switch_off_caches_a_failed_make_exactly_as_before() {
        let h = Harness::new(vec![3]);
        let tries = Arc::new(AtomicUsize::new(0));
        let attempt = Arc::clone(&tries);
        assert!(h
            .ask(false, move || {
                attempt.fetch_add(1, Ordering::Relaxed);
                None
            })
            .is_none());
        assert_eq!(tries.load(Ordering::Relaxed), 1);
        // The old permanent cache: Some(None), pending kept, never retried.
        assert!(matches!(h.cell.get(), Some(None)), "the failure is cached for the run");
        assert_eq!(h.pending_now(), vec![3]);
        h.clock.store(u64::MAX - 1, Ordering::Relaxed);
        let attempt = Arc::clone(&tries);
        assert!(h
            .ask(false, move || {
                attempt.fetch_add(1, Ordering::Relaxed);
                Some(fake_of(&[]))
            })
            .is_none());
        assert_eq!(tries.load(Ordering::Relaxed), 1);
        // A write under the cached failure is dropped, not queued, as before.
        mirror_or_queue(&h.cell, &h.pending, 16, false, 8, |_: &Fake| panic!("no heap to mirror into"));
        assert_eq!(h.pending_now(), vec![3]);
    }

    #[test]
    fn switch_off_success_replays_and_keeps() {
        let h = Harness::new(vec![4, 6]);
        let made = h.ask(false, || Some(fake_of(&[]))).expect("made");
        assert_eq!(*made.lock().unwrap(), vec![4, 6]);
        assert_eq!(h.pending_now(), Vec::<u32>::new());
        let again = h.ask(false, || panic!("not remade")).expect("kept");
        assert!(Arc::ptr_eq(&made, &again));
    }
}

#[cfg(test)]
mod write_words_epoch_tests {
    use super::*;

    // Vodka 24c529a: a direct record write (view creation, texture event,
    // placed record -- all through `write_words`) advances the persistent
    // table epoch `draw` keys its cached lists on, not only `copy_simple`.
    #[test]
    fn write_words_advances_the_persistent_table_epoch_of_its_slot() {
        let slot = Box::into_raw(Box::new([0u32; 8]));
        let handle = slot as u64;
        crate::tablefill::install_for_test(handle, 1);
        let before = crate::tablefill::writes(0);
        write_words(handle, 7, 3, Some([1, 2, 3, 4, 5]));
        assert_eq!(crate::tablefill::writes(0), before + 1, "the slot's table epoch must move");
        let words = unsafe { &*slot };
        assert_eq!(words[0], VIEW_TAG);
        assert_eq!(words[1], 7);
        assert_eq!(words[2], 3);
        assert_eq!(&words[3..], &[1, 2, 3, 4, 5]);

        // A slot outside the table moves nothing.
        let other = Box::into_raw(Box::new([0u32; 8]));
        write_words(other as u64, 8, 3, None);
        assert_eq!(crate::tablefill::writes(0), before + 1);
        unsafe {
            drop(Box::from_raw(slot));
            drop(Box::from_raw(other));
        }
    }
}

