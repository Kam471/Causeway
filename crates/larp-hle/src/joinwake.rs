//! `LARP_JOIN_WAKE=0|report|1|all` (default off when unset; `1` wakes for queued work, `report` only measures):
//! when the title's main thread enters a task-graph join (`TaskGraph_WaitAndReset`)
//! whose graph is not done, sleeping job workers are woken for the work queued in their pools,
//! instead of leaving that work stranded until Windows schedules a previously-signaled worker.
//!
//! Ported as a standalone, byte-verified module from GimzzyLarp V4 (`joinwake.rs` +
//! `graphnodes.rs`'s `TaskGraph_WaitAndReset` entry hook).
//!
//! Only the title's main thread acts (learned at its world join,
//! `World_JoinGraphUpdate`); joins made by job workers are not touched. All 8 code sites are compared
//! byte-for-byte before any hook is installed.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use larp_loader::callhook::{self, Regs};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Off,
    Report,
    Queued,
    All,
}

impl Mode {
    fn text(self) -> &'static str {
        match self {
            Mode::Off => "0",
            Mode::Report => "report",
            Mode::Queued => "1",
            Mode::All => "all",
        }
    }
    fn wakes(self) -> bool {
        matches!(self, Mode::Queued | Mode::All)
    }
}

/// `LARP_JOIN_WAKE` (default off; `1`/`on` = `Queued`; `report` measures only; `all` wakes all).
fn requested() -> Mode {
    match std::env::var("LARP_JOIN_WAKE").ok().as_deref().map(str::trim) {
        None | Some("") | Some("0") | Some("off") | Some("false") => Mode::Off,
        Some("1") | Some("on") | Some("true") => Mode::Queued,
        Some("report") => Mode::Report,
        Some("all") => Mode::All,
        Some(other) => {
            tracing::warn!("join wake (LARP_JOIN_WAKE={other}): not 0, report, 1 or all; nothing placed");
            Mode::Off
        }
    }
}

// The build it knows, its places (image offsets) and the bytes compared there: title data (`larp_title`).
larp_title::items!("crates-larp-hle-src-joinwake");
const POOL_STRIDE: usize = 0x40;

// ---- state ----

static MODE: AtomicU32 = AtomicU32::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static POOLS_OK: AtomicBool = AtomicBool::new(false);
static BASE: AtomicUsize = AtomicUsize::new(0);
static MAIN_TID: AtomicU32 = AtomicU32::new(0);
static MARK_MS: AtomicU64 = AtomicU64::new(12);
static TICKS_PER_MS: AtomicU64 = AtomicU64::new(1);
static SEEN_MADE: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
/// Summary line state: when the last line was written (ticks), and the
/// totals it was written with, so each line also gives its own interval.
static LAST_LOG: AtomicU64 = AtomicU64::new(0);
static PREV_ENDED: AtomicU64 = AtomicU64::new(0);
static PREV_TICKS: AtomicU64 = AtomicU64::new(0);
/// Seconds between summary lines (`LARP_JOIN_WAKE_LOG_S`, default 10).
static LOG_EVERY_S: AtomicU64 = AtomicU64::new(10);

struct Counters {
    joins: AtomicU64,
    queued0: AtomicU64,
    queued_any: AtomicU64,
    could_help: AtomicU64,
    wake_calls: AtomicU64,
    woken: [AtomicU64; 2],
    woken_spill: AtomicU64,
    would_wake: AtomicU64,
    under_woke: AtomicU64,
    over_woke: AtomicU64,
    under_not: AtomicU64,
    over_not: AtomicU64,
    ticks: AtomicU64,
    ended: AtomicU64,
    longest: AtomicU64,
    bad_pool: AtomicU64,
    bad_link: AtomicU64,
    nested: AtomicU64,
    before_main: AtomicU64,
}

static C: Counters = Counters {
    joins: AtomicU64::new(0),
    queued0: AtomicU64::new(0),
    queued_any: AtomicU64::new(0),
    could_help: AtomicU64::new(0),
    wake_calls: AtomicU64::new(0),
    woken: [AtomicU64::new(0), AtomicU64::new(0)],
    woken_spill: AtomicU64::new(0),
    would_wake: AtomicU64::new(0),
    under_woke: AtomicU64::new(0),
    over_woke: AtomicU64::new(0),
    under_not: AtomicU64::new(0),
    over_not: AtomicU64::new(0),
    ticks: AtomicU64::new(0),
    ended: AtomicU64::new(0),
    longest: AtomicU64::new(0),
    bad_pool: AtomicU64::new(0),
    bad_link: AtomicU64::new(0),
    nested: AtomicU64::new(0),
    before_main: AtomicU64::new(0),
};

thread_local! {
    /// The join this thread is in: graph, start (ticks), 1 if we woke someone.
    static OPEN: Cell<(u64, u64, u64)> = const { Cell::new((0, 0, 0)) };
}

#[inline]
fn tsc() -> u64 {
    // SAFETY: RDTSC has no preconditions on x86_64.
    unsafe { core::arch::x86_64::_rdtsc() }
}

fn mode() -> Mode {
    match MODE.load(Relaxed) {
        1 => Mode::Report,
        2 => Mode::Queued,
        3 => Mode::All,
        _ => Mode::Off,
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct PoolState {
    n: u32,
    busy: u32,
    queued: u32,
}

fn pool_addr(i: usize) -> usize {
    BASE.load(Relaxed) + POOLS + i * POOL_STRIDE
}

fn queued_from(cursors: &[(u32, u32)]) -> u32 {
    cursors.iter().map(|&(push, pop)| push.wrapping_sub(pop)).filter(|&d| d <= 2048).sum()
}

fn state(i: usize) -> Option<PoolState> {
    if !POOLS_OK.load(Relaxed) || i > 3 {
        return None;
    }
    let p = pool_addr(i);
    // SAFETY: pool objects live in image .data (verified at install); arrays are created at process init.
    unsafe {
        let workers = (p as *const usize).read_volatile();
        let queues = ((p + 8) as *const usize).read_volatile();
        let index = ((p + 0x10) as *const u32).read_volatile();
        let n = ((p + 0x14) as *const u32).read_volatile();
        let levels = ((p + 0x18) as *const i32).read_volatile();
        if workers == 0 || queues == 0 || index as usize != i || !(1..=64).contains(&n) || !(0..16).contains(&levels) {
            return None;
        }
        let busy = (0..n as usize).map(|k| ((workers + k * 0x40 + 0x10) as *const u32).read_volatile().min(1)).sum();
        let mut cursors = [(0u32, 0u32); 16];
        for (l, c) in cursors.iter_mut().enumerate().take(levels as usize + 1) {
            let q = queues + l * 0x6008;
            *c = ((q as *const u32).read_volatile(), ((q + 4) as *const u32).read_volatile());
        }
        Some(PoolState { n, busy, queued: queued_from(&cursors[..levels as usize + 1]) })
    }
}

type WakeFn = unsafe extern "C" fn(u64, u32);

fn title_wake(pool: usize, ask: u32) {
    // SAFETY: `Job_PoolWakeWorkers` bytes were verified at install; `pool` was validated by `state()`.
    unsafe {
        let f: WakeFn = std::mem::transmute::<usize, WakeFn>(BASE.load(Relaxed) + WAKE_WORKERS);
        f(pool as u64, ask);
    }
}

unsafe extern "C" fn wait_entered(regs: *mut Regs) {
    if !ACTIVE.load(Relaxed) {
        return;
    }
    let t = tsc();
    // SAFETY: `callhook`'s saved registers.
    let (graph, ret) = unsafe { ((*regs).rcx, (*regs).ret) };
    if graph == 0 {
        return;
    }
    // SAFETY: `graph` is the title's task graph (at least 0x5b8 bytes); +0x48 and +0xb0 are valid u32 fields.
    let (count, nodes) = unsafe {
        (
            ((graph + 0x48) as *const u32).read_unaligned(),
            ((graph + 0xb0) as *const u32).read_unaligned(),
        )
    };
    let ret_off = ret.wrapping_sub(BASE.load(Relaxed) as u64);
    entered(graph, ret_off, count, nodes, t);
}

fn entered(graph: u64, ret_off: u64, count: u32, nodes: u32, t: u64) {
    // SAFETY: Win32 thread ID query.
    let tid = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let main = MAIN_TID.load(Relaxed);
    if main == 0 {
        if ret_off == MAIN_JOIN_RET {
            MAIN_TID.store(tid, Relaxed);
        } else {
            if count != 0 && nodes != 0 {
                C.before_main.fetch_add(1, Relaxed);
            }
            return;
        }
    } else if main != tid {
        return;
    }
    if count == 0 || nodes == 0 {
        return;
    }
    let m = mode();
    let plan: [(usize, u32); 3] = std::panic::catch_unwind(|| {
        C.joins.fetch_add(1, Relaxed);
        if OPEN.try_with(|o| o.get().0).unwrap_or(0) != 0 {
            C.nested.fetch_add(1, Relaxed);
        }
        let mut plan = [(0usize, 0u32); 3];
        let s: [Option<PoolState>; 2] = [state(0), state(1)];
        for i in 0..2 {
            if s[i].is_some() {
                SEEN_MADE[i].store(true, Relaxed);
            } else if SEEN_MADE[i].load(Relaxed) {
                C.bad_pool.fetch_add(1, Relaxed);
            }
        }
        if s[0].is_some_and(|p| p.queued > 0) {
            C.queued0.fetch_add(1, Relaxed);
        }
        if s.iter().flatten().any(|p| p.queued > 0) {
            C.queued_any.fetch_add(1, Relaxed);
        }
        if s.iter().flatten().any(|p| p.queued > 0 && p.busy < p.n) {
            C.could_help.fetch_add(1, Relaxed);
        }
        for i in 0..2 {
            if let Some(p) = s[i] {
                let ask = match m {
                    Mode::All => p.n,
                    _ => (p.busy + p.queued).min(p.n),
                };
                let wake = ask.saturating_sub(p.busy);
                if m == Mode::Report {
                    C.would_wake.fetch_add(u64::from((p.busy + p.queued).min(p.n).saturating_sub(p.busy)), Relaxed);
                } else if wake > 0 {
                    plan[i] = (pool_addr(i), ask);
                    C.woken[i].fetch_add(u64::from(wake), Relaxed);
                }
            }
        }
        if m == Mode::Queued
            && let Some(p) = s[0]
        {
            let excess = (p.busy + p.queued).saturating_sub(p.n);
            if excess > 0 {
                // SAFETY: pool 0 verified by `state()`.
                let link = unsafe { ((pool_addr(0) + 0x28) as *const usize).read_volatile() };
                if link != 0 {
                    match (0..4).find(|&k| pool_addr(k) == link) {
                        Some(k) if k != 0 => {
                            if let Some(q) = state(k) {
                                let ask = (q.busy + excess).min(q.n);
                                let wake = ask.saturating_sub(q.busy);
                                if wake > 0 {
                                    if k == 1 && plan[1].0 != 0 {
                                        plan[1].1 = plan[1].1.max(ask);
                                    } else {
                                        plan[2] = (link, ask);
                                    }
                                    C.woken_spill.fetch_add(u64::from(wake), Relaxed);
                                }
                            } else {
                                C.bad_pool.fetch_add(1, Relaxed);
                            }
                        }
                        Some(_) => {}
                        None => {
                            C.bad_link.fetch_add(1, Relaxed);
                        }
                    }
                }
            }
        }
        plan
    })
    .unwrap_or([(0, 0); 3]);

    let mut woke = 0u64;
    if m.wakes() {
        for &(pool, ask) in plan.iter().filter(|p| p.0 != 0) {
            C.wake_calls.fetch_add(1, Relaxed);
            title_wake(pool, ask);
            woke = 1;
        }
    }
    let _ = OPEN.try_with(|o| o.set((graph, t, woke)));
}

unsafe extern "C" fn ended(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let graph = unsafe { (*regs).rcx };
    let Ok(open) = OPEN.try_with(Cell::get) else { return };
    if open.0 == 0 || open.0 != graph {
        return;
    }
    let _ = OPEN.try_with(|o| o.set((0, 0, 0)));
    let t = tsc();
    let _ = std::panic::catch_unwind(|| {
        let d = t.saturating_sub(open.1);
        let over = d >= MARK_MS.load(Relaxed) * TICKS_PER_MS.load(Relaxed).max(1);
        let c = match (open.2 != 0, over) {
            (true, false) => &C.under_woke,
            (true, true) => &C.over_woke,
            (false, false) => &C.under_not,
            (false, true) => &C.over_not,
        };
        c.fetch_add(1, Relaxed);
        C.ended.fetch_add(1, Relaxed);
        C.ticks.fetch_add(d, Relaxed);
        C.longest.fetch_max(d, Relaxed);
        summary(t);
    });
}

/// Writes one info line every [`LOG_EVERY_S`] seconds (main thread only, at a
/// join's end): this interval's main-thread joins and how long they took, and
/// the totals of what was seen and woken. Same line in `report` and `1`, so an
/// A/B of the two compares the join time directly.
fn summary(t: u64) {
    let per_ms = TICKS_PER_MS.load(Relaxed).max(1);
    let last = LAST_LOG.load(Relaxed);
    if last == 0 {
        let _ = LAST_LOG.compare_exchange(0, t, Relaxed, Relaxed);
        return;
    }
    let span = t.saturating_sub(last);
    if span < LOG_EVERY_S.load(Relaxed) * 1000 * per_ms {
        return;
    }
    if LAST_LOG.compare_exchange(last, t, Relaxed, Relaxed).is_err() {
        return;
    }
    let ended = C.ended.load(Relaxed);
    let ticks = C.ticks.load(Relaxed);
    let n = ended.saturating_sub(PREV_ENDED.swap(ended, Relaxed));
    let spent = ticks.saturating_sub(PREV_TICKS.swap(ticks, Relaxed));
    let to_us = |v: u64| v.saturating_mul(1000) / per_ms;
    let avg_us = if n == 0 { 0 } else { to_us(spent) / n };
    let longest_us = to_us(C.longest.swap(0, Relaxed));
    let secs = span as f64 / (per_ms as f64 * 1000.0);
    tracing::info!(
        "join wake (LARP_JOIN_WAKE={}): last {secs:.1} s: {n} main-thread joins, {avg_us} us avg, {longest_us} us longest, \
         {:.2} ms of joins a second; totals: {} joins, {} with queued work and idle workers, {}+{} workers woken \
         (+{} spill) in {} calls, {} would wake (report); over {} ms: {} woke, {} not; bad pool {}, bad link {}, nested {}",
        mode().text(),
        if secs > 0.0 { to_us(spent) as f64 / 1000.0 / secs } else { 0.0 },
        C.joins.load(Relaxed),
        C.could_help.load(Relaxed),
        C.woken[0].load(Relaxed),
        C.woken[1].load(Relaxed),
        C.woken_spill.load(Relaxed),
        C.wake_calls.load(Relaxed),
        C.would_wake.load(Relaxed),
        MARK_MS.load(Relaxed),
        C.over_woke.load(Relaxed),
        C.over_not.load(Relaxed),
        C.bad_pool.load(Relaxed),
        C.bad_link.load(Relaxed),
        C.nested.load(Relaxed),
    );
}

unsafe fn verify_pools(base: usize) -> bool {
    BASE.store(base, Relaxed);
    let checks: [(&str, usize, &[u8]); 8] = [
        ("TaskGraph_WaitAndReset", WAIT_RESET, &WAIT_RESET_PROLOGUE),
        ("Job_CreatePoolN", CREATE_POOL, &CREATE_POOL_BYTES),
        ("Job_PoolPop", POOL_POP, &POOL_POP_BYTES),
        ("the queue-empty test", QUEUE_EMPTY, &QUEUE_EMPTY_BYTES),
        ("Job_QueuePop", QUEUE_POP, &QUEUE_POP_BYTES),
        ("Job_PoolSignalPending", SIGNAL_PENDING, &SIGNAL_BYTES),
        ("Job_PoolWakeWorkers", WAKE_WORKERS, &WAKE_BYTES),
        ("TaskGraph_WaitAndReset's end", WAIT_END, &WAIT_END_BYTES),
    ];
    for (what, off, want) in checks {
        // SAFETY: inside mapped title image.
        let found = unsafe { std::slice::from_raw_parts((base + off) as *const u8, want.len()) };
        if found != want {
            tracing::warn!(
                "join wake: {what} at title+{:#x} did not match expected bytes; nothing placed",
                off
            );
            return false;
        }
    }
    // SAFETY: inside mapped title image.
    let after = unsafe { std::slice::from_raw_parts((base + WAIT_END + WAIT_END_BYTES.len()) as *const u8, 2) };
    if after != WAIT_END_AFTER {
        tracing::warn!("join wake: bytes after the end of TaskGraph_WaitAndReset's join did not match; nothing placed");
        return false;
    }
    POOLS_OK.store(true, Relaxed);
    true
}

/// Installs the task-graph join wake hook on the known retail build before the title runs.
///
/// # Safety
/// `base` is the mapped title image and no title code runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let mode = requested();
    if mode == Mode::Off {
        tracing::info!("join wake (LARP_JOIN_WAKE=0): disabled");
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(KNOWN_BLAKE3) {
        tracing::info!("join wake (LARP_JOIN_WAKE={}): not the title build it knows; nothing placed", mode.text());
        return;
    }
    // SAFETY: mapped image before title execution.
    if !unsafe { verify_pools(base) } {
        return;
    }
    if let Some(v) = std::env::var("LARP_JOIN_WAKE_MS").ok().and_then(|v| v.trim().parse::<u64>().ok()) {
        MARK_MS.store(v.clamp(1, 1000), Relaxed);
    }
    if let Some(v) = std::env::var("LARP_JOIN_WAKE_LOG_S").ok().and_then(|v| v.trim().parse::<u64>().ok()) {
        LOG_EVERY_S.store(v.clamp(1, 600), Relaxed);
    }
    let (t0, i0) = (tsc(), Instant::now());
    std::thread::sleep(Duration::from_millis(20));
    let elapsed_us = (i0.elapsed().as_micros() as u64).max(1);
    TICKS_PER_MS.store(((tsc().wrapping_sub(t0) * 1000) / elapsed_us).max(1), Relaxed);

    // SAFETY: bytes verified above; no title threads running yet.
    // Inside the function: its stack is 16-byte aligned there, not as at an
    // entry, so the thunk must align it itself ([`callhook::hook_site`]); with
    // an entry hook's thunk `ended` ran on a stack 8 bytes off and crashed.
    if let Err(e) = unsafe { callhook::hook_site(base + WAIT_END, &WAIT_END_BYTES, ended) } {
        tracing::warn!("join wake: failed to hook join end ({e}); nothing placed");
        return;
    }
    if let Err(e) = unsafe { callhook::hook_entry(base + WAIT_RESET, &WAIT_RESET_PROLOGUE, wait_entered) } {
        tracing::warn!("join wake: failed to hook TaskGraph_WaitAndReset ({e}); nothing placed");
        return;
    }
    MODE.store(
        match mode {
            Mode::Report => 1,
            Mode::Queued => 2,
            Mode::All => 3,
            Mode::Off => 0,
        },
        Relaxed,
    );
    ACTIVE.store(true, Relaxed);
    tracing::info!(
        "join wake (LARP_JOIN_WAKE={}, mark {} ms): active on TaskGraph_WaitAndReset (main thread only)",
        mode.text(),
        MARK_MS.load(Relaxed),
    );
}
