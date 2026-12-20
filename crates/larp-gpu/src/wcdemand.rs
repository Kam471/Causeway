//! The title's write-combined heap, committed as it is used.
//!
//! The title commits the whole heap at start (`xmem_init_memtype_heaps`,
//! the console's size for it) and its allocator hands out ranges of it;
//! an allocation that finds no room stops the title at a break. The
//! allocator keeps its books beside the heap, not in it, and takes and
//! frees through two entries of its class (`xmem_extheap_alloc_vfn`,
//! `xmem_extheap_free_vfn`).
//! Nothing of the title's needs a byte of the heap
//! outside a live allocation, and none relies on an allocation's memory
//! being cleared.
//!
//! So the heap is only reserved here ([`on_demand`], asked by
//! `XMemVirtualAlloc`), at a size no quality option reaches, and the two
//! entries are detoured: an allocation's pages are committed when the
//! allocator hands it out ([`allocated`]), and when it is freed the pages
//! no neighbour shares are given back ([`freeing`]). The process then
//! holds what the title has allocated, not the console's worst case.
//!
//! The pages are given back before the allocator hears of the free: until
//! then no other allocation can be handed their range, and one handed a
//! neighbouring range meanwhile commits its own pages again before its
//! caller has the address.
//!
//! On the console a freed range stays readable. A read or write of the
//! heap outside a live allocation (the title's after a free, or one of
//! ours of a buffer just released) faults here; the handler commits the
//! page and has the instruction run again, and the count is in the memory
//! line ([`figures`]).
//!
//! At the system's commit limit an allocation's commit is tried again a few
//! times, the live allocations' lock let go meanwhile so a free can give
//! pages back ([`COMMIT_RETRIES`]); still refused, the allocation stays
//! live and uncommitted, its pages committed one by one as they are touched,
//! and a page the handler cannot commit either is recorded
//! (`larp_core::commit`) and left to the crash report. All of that is
//! `LARP_COMMIT_LIMIT_SURVIVE` (default on); at `0`/`off` a refused commit
//! is said and left exactly as before.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_DECOMMIT, VirtualAlloc, VirtualFree};

/// The host's page.
const PAGE: usize = 4096;

/// The title's allocator object for the heap, 0 until [`arm`].
static ALLOCATOR: AtomicUsize = AtomicUsize::new(0);
/// The heap's reservation and the protection its pages are committed with,
/// zeros until [`reserved`].
static RANGE: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static PROTECT: AtomicUsize = AtomicUsize::new(0);
/// A live allocation: its length, and whether its eager commit was
/// refused (its pages are then committed as they are touched, by the
/// fault handler in [`install`]).
struct LiveRange {
    len: usize,
    commit_failed: bool,
    // Page-fault recovery needs the allocation to remain live. Failed
    // eager commits, including errors that will never retry, did not add
    // to COUNTS[0]. Faulted pages have their own counter.
    uncharged: bool,
}

fn refuse(range: &mut LiveRange, retry: bool, track: bool) {
    range.commit_failed = retry;
    range.uncharged = track;
}

fn take_for_free(
    live: &mut BTreeMap<usize, LiveRange>,
    at: usize,
    charged: &AtomicU64,
) -> Option<usize> {
    let range = live.remove(&at)?;
    if !range.uncharged {
        // Each allocation was charged for every page it touches, shared
        // ones included. Only the physical free skips live neighbours.
        let to = (at + range.len).next_multiple_of(PAGE);
        charged.fetch_sub((to - (at & !(PAGE - 1))) as u64, Relaxed);
    }
    Some(range.len)
}

/// Tries of a commit refused at the commit limit, again, after a yield
/// each: a free on another thread meanwhile gives commit back.
const COMMIT_RETRIES: usize = 3;
/// Refused commits said in full before only the powers of two are.
const SAID_REFUSALS: u64 = 8;

/// Live allocations by address.
static LIVE: Mutex<BTreeMap<usize, LiveRange>> = Mutex::new(BTreeMap::new());
/// Bytes committed now and at most, pages committed by the handler, and
/// commits the host refused; then, since [`figures`] last took them, the
/// commits of [`allocated`], nanoseconds in them, the decommits of
/// [`freeing`] and nanoseconds in them (each under the live allocations'
/// lock, in every build).
static COUNTS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
const COMMITS: usize = 4;
const COMMIT_NS: usize = 5;
const DECOMMITS: usize = 6;
const DECOMMIT_NS: usize = 7;
/// Frames presented when [`figures`] last took the per-frame counts.
static FIGURES_FRAME: AtomicU64 = AtomicU64::new(0);

/// The detours on the allocator's entries are in place for the allocator
/// object at `allocator`: from now on the heap's reservation is not
/// committed. Call before the title runs.
pub fn arm(allocator: usize) {
    // Read the switch here, in ordinary code, so a fault handler only loads it.
    let _ = larp_core::commit::survive_on();
    ALLOCATOR.store(allocator, Relaxed);
}

/// Whether a reservation with these arguments of `XMemVirtualAlloc` is the
/// heap's and is to be made without its commit.
pub fn on_demand(kind: u32, flags: u64, protect: u32) -> bool {
    ALLOCATOR.load(Relaxed) != 0 && crate::regions::is_wc_heap(kind, flags, protect)
}

/// The heap was reserved at `[base, base + len)`, its pages to be
/// committed with the host protection `protect`.
pub fn reserved(base: usize, len: usize, protect: u32) {
    PROTECT.store(protect as usize, Relaxed);
    RANGE[1].store(base + len, Relaxed);
    RANGE[0].store(base, Relaxed);
    install();
}

fn in_range(at: usize) -> bool {
    let base = RANGE[0].load(Relaxed);
    base != 0 && base <= at && at < RANGE[1].load(Relaxed)
}

fn live() -> std::sync::MutexGuard<'static, BTreeMap<usize, LiveRange>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Commits `[from, from + bytes)` of the heap, timed and counted; the
/// host's error if it refused.
fn commit_pages(from: usize, bytes: usize) -> Result<(), std::io::Error> {
    let started = std::time::Instant::now();
    // SAFETY: pages of the heap's reservation; committing a committed page
    // leaves it as it is.
    let done = unsafe { VirtualAlloc(from as *const _, bytes, MEM_COMMIT, PROTECT.load(Relaxed) as u32) };
    // Read before anything else can set the thread's last error.
    let error = done.is_null().then(std::io::Error::last_os_error);
    COUNTS[COMMIT_NS].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
    COUNTS[COMMITS].fetch_add(1, Relaxed);
    error.map_or(Ok(()), Err)
}

/// How a commit tried again for a live allocation ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Recommit {
    /// The allocation `(at, len)` is no longer live with its commit
    /// refused (freed, or handed out again and committed): nothing tried.
    Gone,
    /// Committed (its mark cleared; the caller credits the bytes).
    Committed,
    Refused,
}

/// Tries again the commit of `[at, at + len)`, if that is still a live
/// allocation whose commit was refused: a free while the lock was let go
/// may have given its pages back, and they must not be committed again.
fn recommit_if_still_failed(
    live: &mut BTreeMap<usize, LiveRange>,
    at: usize,
    len: usize,
    commit: impl FnOnce(usize, usize) -> bool,
) -> Recommit {
    let len = len.max(1);
    let Some(range) = live.get_mut(&at).filter(|r| r.len == len && r.commit_failed) else {
        return Recommit::Gone;
    };
    let Some(to) = at.checked_add(len).map(|end| end.next_multiple_of(PAGE)) else {
        return Recommit::Gone;
    };
    let from = at & !(PAGE - 1);
    if !commit(from, to - from) {
        return Recommit::Refused;
    }
    range.commit_failed = false;
    range.uncharged = false;
    Recommit::Committed
}

/// An allocation whose eager commit stays refused: counted, and said for
/// the first [`SAID_REFUSALS`] and then at each power of two.
fn refused_commit(at: usize, len: usize, error: &std::io::Error) {
    let n = COUNTS[3].fetch_add(1, Relaxed) + 1;
    if n > SAID_REFUSALS && !n.is_power_of_two() {
        return;
    }
    let figures = larp_core::commit::system_commit_mib();
    tracing::error!(
        at = format_args!("{at:#x}"),
        len,
        error = %error,
        refused = n,
        committed_mib = figures.map(|f| f.committed_mib),
        limit_mib = figures.map(|f| f.limit_mib),
        "write-combined heap: an allocation's pages could not be committed; they are committed as they are \
         touched (said for the first {SAID_REFUSALS}, then at each power of two)"
    );
}

/// Whether `at` lies in a live allocation of `live` whose eager commit was
/// refused.
fn refused_live_at(live: &BTreeMap<usize, LiveRange>, at: usize) -> bool {
    live.range(..=at)
        .next_back()
        .is_some_and(|(&start, range)| range.commit_failed && at - start < range.len)
}

/// The allocator object `allocator` handed out `[at, at + len)`: its pages
/// are committed before the caller has the address.
pub fn allocated(allocator: usize, at: usize, len: usize) {
    if at == 0 || allocator != ALLOCATOR.load(Relaxed) || !in_range(at) {
        return;
    }
    let len = len.max(1);
    let (from, to) = (at & !(PAGE - 1), (at + len).next_multiple_of(PAGE));
    let mut live_map = live();
    live_map.insert(at, LiveRange { len, commit_failed: false, uncharged: false });
    // `LARP_WC_KEEP=1`: pages a free kept committed serve it with no host call.
    let keep = keep_on();
    if keep && kept_take(from, to) {
        let now = COUNTS[0].fetch_add((to - from) as u64, Relaxed) + (to - from) as u64;
        COUNTS[1].fetch_max(now, Relaxed);
        return;
    }
    let mut error = match commit_pages(from, to - from) {
        Ok(()) => {
            if keep {
                kept().mark(from, to, true);
            }
            let now = COUNTS[0].fetch_add((to - from) as u64, Relaxed) + (to - from) as u64;
            COUNTS[1].fetch_max(now, Relaxed);
            return;
        }
        Err(error) => error,
    };
    // Track refused byte charges independently from the fault handler's
    // retry flag (VODKA #4691). Successful allocations skip this lookup.
    let retry = larp_core::commit::survive_on() && larp_core::commit::is_commitment_limit(&error);
    static CHARGES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let track = crate::perf_flags::env_bool(&CHARGES, "LARP_WC_CHARGES", "track refused heap commits");
    refuse(live_map.get_mut(&at).expect("the range was just inserted"), retry, track);
    if !retry {
        COUNTS[3].fetch_add(1, Relaxed);
        tracing::error!(at = format_args!("{at:#x}"), len, %error, "write-combined heap: an allocation's pages could not be committed");
        return;
    }
    // At the commit limit: mark it, let the lock go, yield, and try again a
    // few times: a free on another thread meanwhile gives commit back.
    drop(live_map);
    for _ in 0..COMMIT_RETRIES {
        std::thread::yield_now();
        let mut again = None;
        // Keep the range locked until the page mark and byte charge have
        // both been published, as on the initial success path.
        let mut map = live();
        let outcome = recommit_if_still_failed(&mut map, at, len, |from, bytes| {
            commit_pages(from, bytes).map_err(|e| again = Some(e)).is_ok()
        });
        match outcome {
            Recommit::Committed => {
                if keep {
                    kept().mark(from, to, true);
                }
                let now = COUNTS[0].fetch_add((to - from) as u64, Relaxed) + (to - from) as u64;
                COUNTS[1].fetch_max(now, Relaxed);
                return;
            }
            // Freed, or handed out again and committed meanwhile: nothing
            // of ours is left to commit.
            Recommit::Gone => return,
            Recommit::Refused => {
                if let Some(e) = again {
                    error = e;
                }
            }
        }
    }
    larp_core::commit::record_failure(
        larp_core::commit::Subsystem::WriteCombinedHeap,
        at,
        len,
        larp_core::commit::ERROR_COMMITMENT_LIMIT,
    );
    refused_commit(at, len, &error);
}

/// The allocator object `allocator` is about to free the allocation at
/// `at`: the pages no live neighbour shares are given back.
pub fn freeing(allocator: usize, at: usize) {
    if at == 0 || allocator != ALLOCATOR.load(Relaxed) || !in_range(at) {
        return;
    }
    let mut live = live();
    let Some(len) = take_for_free(&mut live, at, &COUNTS[0]) else {
        return;
    };
    let below = live.range(..at).next_back().map_or(0, |(&a, r)| a + r.len);
    let above = live.range(at..).next().map_or(usize::MAX, |(&a, _)| a);
    let from = (at & !(PAGE - 1)).max(below.next_multiple_of(PAGE));
    let to = (at + len).next_multiple_of(PAGE).min(above & !(PAGE - 1));
    if from < to {
        // `LARP_WC_KEEP=1`: the pages stay committed, up to the budget.
        if keep_on() {
            keep_range(&live, from, to);
            return;
        }
        let started = std::time::Instant::now();
        // SAFETY: whole pages of the heap's reservation that no live
        // allocation reaches; the allocator has not freed the range yet,
        // so none is handed it meanwhile.
        unsafe { VirtualFree(from as *mut _, to - from, MEM_DECOMMIT) };
        COUNTS[DECOMMIT_NS].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
        COUNTS[DECOMMITS].fetch_add(1, Relaxed);
    }
}

/// Bytes of the heap committed for live allocations now and at most (a
/// page two allocations share counted for each), pages the handler
/// committed for an access outside a live allocation, and commits the host
/// refused; then per frame since the last call, commits, milliseconds in
/// them, decommits and milliseconds in them. `None` while the heap is the
/// title's own commit.
pub(crate) fn figures() -> Option<([u64; 4], [f64; 4])> {
    if RANGE[0].load(Relaxed) == 0 {
        return None;
    }
    let now = crate::queue::presented();
    let frames = now.saturating_sub(FIGURES_FRAME.swap(now, Relaxed)).max(1) as f64;
    let per_frame = [COMMITS, COMMIT_NS, DECOMMITS, DECOMMIT_NS].map(|i| {
        let n = COUNTS[i].swap(0, Relaxed) as f64 / frames;
        if i == COMMIT_NS || i == DECOMMIT_NS { n / 1e6 } else { n }
    });
    Some((std::array::from_fn(|i| COUNTS[i].load(Relaxed)), per_frame))
}

// ---- LARP_WC_KEEP (ported from GIMZZY's larp fork v3.0.0) -------------------
//
// On unless `LARP_WC_KEEP` is `0` or `off`: a free's pages stay committed (kept) up to
// `LARP_WC_KEEP_MB` (64); an allocation whose pages are all committed (kept,
// or a live neighbour's) takes them with no call of the host; past the
// budget the oldest kept ranges are decommitted. Contents: a kept page shows
// what its last allocation left (the module's premise: nothing of the
// title's relies on cleared memory; on the console a freed range stays
// readable). A line every 30 s while on. Must be zero: a kept range under a
// live allocation at a trim, kept bytes over the budget after a trim.

fn keep_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        // On by default since 1.2.3 (PERF-GC-memory, with LARP_MEMORY_SAVER); `0`/`off` turns it off.
        let on = !std::env::var("LARP_WC_KEEP").is_ok_and(|v| matches!(v.trim(), "0" | "off"));
        if on {
            tracing::info!(
                budget_mb = keep_budget() >> 20,
                "write-combined keep (LARP_WC_KEEP=1): a free's pages stay committed up to LARP_WC_KEEP_MB, the oldest \
                 decommitted past it; an allocation whose pages are all committed takes them with no host call"
            );
            let _ = std::thread::Builder::new().name("larp-wc-keep".into()).spawn(|| {
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                    tracing::info!(
                        kept_mb = KEPT_NOW.load(Relaxed) >> 20,
                        most_mb = KEPT_MAX.load(Relaxed) >> 20,
                        served = SERVED.load(Relaxed),
                        under_live_at_trim = MBZ[0].load(Relaxed),
                        over_budget_after_trim = MBZ[1].load(Relaxed),
                        "write-combined keep (LARP_WC_KEEP=1): allocations served from kept pages so far; the last two must be zero"
                    );
                }
            });
        }
        on
    })
}

fn keep_budget() -> usize {
    static BUDGET: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BUDGET.get_or_init(|| {
        std::env::var("LARP_WC_KEEP_MB").ok().and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(64).min(1 << 16) << 20
    })
}

/// Must be zero: kept range under a live allocation at a trim, kept bytes
/// over the budget after a trim.
static MBZ: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Bytes kept now and at most; allocations served from kept so far.
static KEPT_NOW: AtomicU64 = AtomicU64::new(0);
static KEPT_MAX: AtomicU64 = AtomicU64::new(0);
static SERVED: AtomicU64 = AtomicU64::new(0);

/// The kept ranges, under the live allocations' lock always (that lock
/// first, then this).
struct Kept {
    /// Pages of the reservation known committed, a bit each from its start.
    bits: Vec<u64>,
    /// Kept ranges by start: end and age.
    ranges: BTreeMap<usize, (usize, u64)>,
    /// The same by age: (age, start).
    ages: std::collections::BTreeSet<(u64, usize)>,
    bytes: usize,
    next: u64,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept::new());

fn kept() -> std::sync::MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

impl Kept {
    const fn new() -> Kept {
        Kept { bits: Vec::new(), ranges: BTreeMap::new(), ages: std::collections::BTreeSet::new(), bytes: 0, next: 0 }
    }

    /// Bit numbers of the pages of `[from, to)`, made room for.
    fn pages(&mut self, from: usize, to: usize) -> std::ops::Range<usize> {
        let base = RANGE[0].load(Relaxed);
        if self.bits.is_empty() {
            let n = (RANGE[1].load(Relaxed) - base) / PAGE;
            self.bits = vec![0; n.div_ceil(64)];
        }
        let most = self.bits.len() * 64;
        ((from - base) / PAGE).min(most)..((to - base) / PAGE).min(most)
    }

    fn mark(&mut self, from: usize, to: usize, on: bool) {
        for i in self.pages(from, to) {
            if on {
                self.bits[i / 64] |= 1 << (i % 64);
            } else {
                self.bits[i / 64] &= !(1 << (i % 64));
            }
        }
    }

    fn all(&mut self, from: usize, to: usize) -> bool {
        let pages = self.pages(from, to);
        pages.len() == (to - from) / PAGE && pages.into_iter().all(|i| self.bits[i / 64] >> (i % 64) & 1 != 0)
    }

    fn insert(&mut self, start: usize, end: usize, age: u64) {
        self.ranges.insert(start, (end, age));
        self.ages.insert((age, start));
        self.bytes += end - start;
    }

    /// Takes `[from, to)` out of the kept ranges (what is kept either side
    /// stays, with its age).
    fn take(&mut self, from: usize, to: usize) {
        let mut hit: Vec<(usize, usize, u64)> = Vec::new();
        if let Some((&s, &(e, age))) = self.ranges.range(..from).next_back()
            && e > from
        {
            hit.push((s, e, age));
        }
        hit.extend(self.ranges.range(from..to).map(|(&s, &(e, age))| (s, e, age)));
        for (s, e, age) in hit {
            self.ranges.remove(&s);
            self.ages.remove(&(age, s));
            self.bytes -= e - s;
            if s < from {
                self.insert(s, from, age);
            }
            if e > to {
                self.insert(to, e, age);
            }
        }
    }

    fn keep(&mut self, from: usize, to: usize) {
        self.take(from, to);
        let age = self.next;
        self.next += 1;
        self.insert(from, to, age);
    }

    fn oldest(&mut self) -> Option<(usize, usize)> {
        let (_, start) = self.ages.pop_first()?;
        let (end, _) = self.ranges.remove(&start)?;
        self.bytes -= end - start;
        Some((start, end))
    }
}

/// `[from, to)` is handed out: out of the kept ranges; whether all its
/// pages are committed already (then no host call is made).
fn kept_take(from: usize, to: usize) -> bool {
    let mut k = kept();
    k.take(from, to);
    KEPT_NOW.store(k.bytes as u64, Relaxed);
    let all = k.all(from, to);
    if all {
        SERVED.fetch_add(1, Relaxed);
    }
    all
}

/// A free's pages `[from, to)` kept; past the budget the oldest kept are
/// decommitted. `live` is the live allocations (their lock held).
fn keep_range(live: &BTreeMap<usize, LiveRange>, from: usize, to: usize) {
    let budget = keep_budget();
    let mut k = kept();
    k.keep(from, to);
    while k.bytes > budget {
        let Some((s, e)) = k.oldest() else { break };
        // A live allocation's pages are never kept (`kept_take` takes them
        // out when it is handed out); one found here is left committed.
        if live.range(..e).next_back().is_some_and(|(&a, r)| (a + r.len).next_multiple_of(PAGE) > s) {
            MBZ[0].fetch_add(1, Relaxed);
            continue;
        }
        let started = std::time::Instant::now();
        // SAFETY: whole pages of the heap's reservation that no live
        // allocation reaches (checked above, under the live lock).
        unsafe { VirtualFree(s as *mut _, e - s, MEM_DECOMMIT) };
        COUNTS[DECOMMIT_NS].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
        COUNTS[DECOMMITS].fetch_add(1, Relaxed);
        k.mark(s, e, false);
    }
    if k.bytes > budget {
        MBZ[1].fetch_add(1, Relaxed);
    }
    KEPT_NOW.store(k.bytes as u64, Relaxed);
    KEPT_MAX.fetch_max(k.bytes as u64, Relaxed);
}

/// Installs the handler for an access of the heap outside a live
/// allocation, once.
fn install() {
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn outside(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes the exception being dispatched.
        let r = unsafe { &*(*info).ExceptionRecord };
        if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS || r.NumberParameters < 2 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let (what, at) = (r.ExceptionInformation[0], r.ExceptionInformation[1]);
        if what > 1 || !in_range(at) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let page = at & !(PAGE - 1);
        // SAFETY: a page of the heap's reservation. No lock is taken: a
        // free giving the same page back at this moment leaves it to fault
        // once more.
        let commit_page = || unsafe { VirtualAlloc(page as *const _, PAGE, MEM_COMMIT, PROTECT.load(Relaxed) as u32) };
        let mut done = commit_page();
        let survive = larp_core::commit::survive_on();
        if survive {
            // Refused (the commit limit): again after a yield, a few times,
            // with no lock held and nothing allocated; then recorded for
            // the crash report, which this fault, passed on, ends in.
            for _ in 0..COMMIT_RETRIES {
                if !done.is_null() {
                    break;
                }
                std::thread::yield_now();
                done = commit_page();
            }
            if done.is_null() {
                let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                larp_core::commit::record_failure(larp_core::commit::Subsystem::WriteCombinedFault, page, PAGE, code);
            }
        }
        if done.is_null() {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        if COUNTS[2].fetch_add(1, Relaxed) < 8 {
            // A page of a live allocation whose eager commit was refused is
            // that allocation's, not an access outside it. Only looked up
            // (switch on) if the lock is free: a handler never waits for it.
            let of_refused = survive && match LIVE.try_lock() {
                Ok(live) => refused_live_at(&live, at),
                Err(std::sync::TryLockError::Poisoned(e)) => refused_live_at(&e.into_inner(), at),
                Err(std::sync::TryLockError::WouldBlock) => false,
            };
            tracing::warn!(
                at = format_args!("{at:#x}"),
                code = format_args!("{:#x}", r.ExceptionAddress as usize),
                write = what == 1,
                "{}",
                if of_refused {
                    "write-combined heap: a page of an uncommitted live allocation was committed on fault"
                } else {
                    "write-combined heap: an access outside a live allocation, its page committed"
                }
            );
        }
        EXCEPTION_CONTINUE_EXECUTION
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: a handler that reads the record it is given and commits
    // memory of ours.
    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(outside));
    });
}

#[cfg(test)]
mod keep_tests {
    use super::Kept;

    #[test]
    fn kept_ranges_split_and_age() {
        let mut k = Kept::new();
        k.keep(0x1000, 0x5000);
        k.keep(0x8000, 0x9000);
        assert_eq!(k.bytes, 0x5000);
        // Taking the middle leaves both sides with the first one's age.
        k.take(0x2000, 0x3000);
        assert_eq!(k.bytes, 0x4000);
        assert_eq!(k.oldest(), Some((0x1000, 0x2000)));
        assert_eq!(k.oldest(), Some((0x3000, 0x5000)));
        assert_eq!(k.oldest(), Some((0x8000, 0x9000)));
        assert_eq!((k.oldest(), k.bytes), (None, 0));
        // Keeping over a kept range replaces it.
        k.keep(0x1000, 0x3000);
        k.keep(0x2000, 0x4000);
        assert_eq!(k.bytes, 0x3000);
        assert_eq!(k.oldest(), Some((0x1000, 0x2000)));
    }
}

#[cfg(test)]
mod commit_limit_tests {
    use super::{AtomicU64, LiveRange, PAGE, Recommit, Relaxed, recommit_if_still_failed, refuse, refused_live_at, take_for_free};
    use std::collections::BTreeMap;

    fn live(at: usize, len: usize, commit_failed: bool) -> BTreeMap<usize, LiveRange> {
        BTreeMap::from([(at, LiveRange { len, commit_failed, uncharged: commit_failed })])
    }

    #[test]
    fn refused_charges_leave_live_neighbours_and_their_counts_intact() {
        let at = PAGE * 3 - 1;
        for retry in [false, true] {
            for track in [false, true] {
                let mut map = live(at, 3, false);
                let count = AtomicU64::new(PAGE as u64);
                map.insert(at - 1, LiveRange { len: 1, commit_failed: false, uncharged: false });
                refuse(map.get_mut(&at).unwrap(), retry, track);
                assert_eq!(refused_live_at(&map, at + 1), retry);
                if retry {
                    assert_eq!(recommit_if_still_failed(&mut map, at, 3, |_, _| false), Recommit::Refused);
                }
                assert_eq!(take_for_free(&mut map, at, &count), Some(3));
                assert_eq!(take_for_free(&mut map, at, &count), None);
                assert_eq!(map.len(), 1);
                // With the guard off, the old calculation wraps under zero.
                let expected = if track { PAGE as u64 } else { (PAGE as u64).wrapping_neg() };
                assert_eq!(count.load(Relaxed), expected);
                assert_eq!(take_for_free(&mut map, at - 1, &count), Some(1));
                if track {
                    assert_eq!(count.load(Relaxed), 0);
                }
            }
        }
    }

    #[test]
    fn successful_retry_reverses_exactly_its_charge_once() {
        let at = PAGE * 3 - 1;
        let mut map = live(at, 3, true);
        let count = AtomicU64::new(0);
        let result = recommit_if_still_failed(&mut map, at, 3, |from, bytes| {
            assert_eq!((from, bytes), (2 * PAGE, 2 * PAGE));
            count.fetch_add(bytes as u64, Relaxed);
            true
        });
        assert_eq!(result, Recommit::Committed);
        assert_eq!(take_for_free(&mut map, at, &count), Some(3));
        assert_eq!(count.load(Relaxed), 0);
    }

    #[test]
    fn a_retry_commits_only_a_still_refused_range_and_clears_its_mark() {
        let a = 0x40000;
        let mut live = live(a, 64, true);
        // Refused again: still marked.
        assert_eq!(recommit_if_still_failed(&mut live, a, 64, |_, _| false), Recommit::Refused);
        assert!(live[&a].commit_failed);
        // Committed on a retry: asked for its page span, mark cleared.
        let mut asked = None;
        let retried = recommit_if_still_failed(&mut live, a, 64, |from, bytes| {
            asked = Some((from, bytes));
            true
        });
        assert_eq!(retried, Recommit::Committed);
        assert_eq!(asked, Some((0x40000, PAGE)));
        assert!(!live[&a].commit_failed);
        // Committed now: a later retry touches nothing.
        let again = recommit_if_still_failed(&mut live, a, 64, |_, _| {
            panic!("a committed range is not committed again")
        });
        assert_eq!(again, Recommit::Gone);
    }

    #[test]
    fn a_retry_never_commits_a_range_freed_or_handed_out_again_meanwhile() {
        let a = 0x50000;
        let never = |_: usize, _: usize| -> bool { panic!("a range no longer refused is not committed") };
        // Freed while the lock was let go.
        let mut freed: BTreeMap<usize, LiveRange> = BTreeMap::new();
        assert_eq!(recommit_if_still_failed(&mut freed, a, 64, never), Recommit::Gone);
        // Handed out again at the same address with another size: its own
        // mark is kept, nothing committed for the old size.
        let mut resized = live(a, 0x2000, true);
        assert_eq!(recommit_if_still_failed(&mut resized, a, 64, never), Recommit::Gone);
        assert!(resized[&a].commit_failed, "the new allocation's own mark is kept");
        // Handed out again with the same size and committed by its own call.
        let mut committed = live(a, 64, false);
        assert_eq!(recommit_if_still_failed(&mut committed, a, 64, never), Recommit::Gone);
    }

    #[test]
    fn a_fault_is_told_as_a_refused_allocations_only_inside_one() {
        let (refused, fine) = (0x60000, 0x70000);
        let mut live = live(refused, 0x1800, true);
        live.insert(fine, LiveRange { len: 0x1800, commit_failed: false, uncharged: false });
        assert!(refused_live_at(&live, refused));
        assert!(refused_live_at(&live, refused + 0x17ff));
        // Past its end (the rest of its last page), a committed allocation,
        // below every allocation and above the last.
        assert!(!refused_live_at(&live, refused + 0x1800));
        assert!(!refused_live_at(&live, fine + 0x10));
        assert!(!refused_live_at(&live, refused - 1));
        assert!(!refused_live_at(&live, fine + 0x10_0000));
    }
}
