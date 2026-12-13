//! `LARP_SUBMIT_AHEAD` (on by default; `=0` or `off` gives the old path): the title's queue
//! calls are run by a thread of the layer's own (`larp-submit-ahead`), in the order the title
//! made them, and the title's `ExecuteCommandLists` returns once its lists' host sides are taken.
//!
//! Ported from DropItLikeItsHot (RicerBoy/DropItLikeItsHot, larp-dilih 1.3, c39a535,
//! GPL-3.0). Upstream's reason, their numbers, not measured here: the title's
//! `ExecuteCommandLists` spent about 8-9 ms a frame inside the layer on the title's submit
//! thread, preparing each submission (`Host::submit`: the steps, the fed heap's copies,
//! textures, card copies, the host's `ExecuteCommandLists`). Here that preparing runs beside
//! the title's thread.
//!
//! What runs where:
//! - On the title's thread, at its call: what reads the title's lists (their host sides taken,
//!   `crate::list::detach` / `detach_parts`; the heap pass made ahead, `crate::heapahead`, as
//!   before; frame generation's note of an upscaler dispatch). The title may reset its lists once
//!   the call returns.
//! - On `larp-submit-ahead`, in the order of the title's calls on all queues: the rest of the
//!   submission as `crate::queue`'s `submit_cut` did it (`crate::queue::Ahead::run`), and the
//!   title's queue `Signal`s and `Wait`s made while calls are still to run ([`busy`]).
//!
//! Where the title's thread waits for every call made so far to have run ([`drain`]): its present
//! (so the present, Reflex's present markers and frame generation stay behind the frame's
//! submissions, in the title's order), the last release of a queue, a queue's suspend, a blocking
//! wait on a fence with no event, and a submission on no queue. Fences are set when the flights
//! land, after this thread sent them, so a title that waits for its fence (by event or by reading
//! its memory) waits for this thread too; this thread waits for nothing the title does.
//!
//! What it changes (upstream's note, kept): what the preparing reads of title memory and of the
//! title's heap is read a little later than the call (still before the flight's fence is set):
//! writes the title makes after its call to memory its submitted lists read, without waiting for
//! them, may be seen by them. The layer already accepts that race for flights (`crate::host::late`).
//!
//! Not ported: upstream's `LARP_SUBMIT_AHEAD_MERGE` (off upstream).
//!
//! Not with `LARP_GPU_TIMING` (no flights): then off, said once.
//!
//! A line about every 10 s with the frame line ([`line`]).

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Instant;

/// The most calls waiting for the thread: past it the title's call waits for one to run (counted).
const MOST_QUEUED: usize = 64;

/// Whether the switch's value leaves it on: unset, or anything but `0`, `off`, `false`.
fn switch_on(value: Option<&str>) -> bool {
    value.map(str::trim).is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off") && !v.eq_ignore_ascii_case("false"))
}

/// Whether the title's queue calls run on the layer's thread (`LARP_SUBMIT_AHEAD`, on unless `0`).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let value = std::env::var("LARP_SUBMIT_AHEAD").ok();
        if !switch_on(value.as_deref()) {
            tracing::info!("submit ahead (LARP_SUBMIT_AHEAD=0): off, the title's queue calls run on its own threads");
            return false;
        }
        if !crate::host::late() {
            tracing::warn!("submit ahead (LARP_SUBMIT_AHEAD): needs flights, and LARP_GPU_TIMING is set; off");
            return false;
        }
        tracing::info!(
            "submit ahead (LARP_SUBMIT_AHEAD): the title's queue calls run in their order on the thread \
             larp-submit-ahead; its ExecuteCommandLists returns once the lists' host sides are taken"
        );
        true
    })
}

/// A call for the thread.
enum Work {
    /// A title submission.
    Lists(Box<crate::queue::Ahead>),
    /// A queue's `Signal` or `Wait`.
    Call(Box<dyn FnOnce() + Send>),
}

/// The calls waiting for the thread, with when each was made; calls given and calls run since the start.
struct Line {
    queue: VecDeque<(Work, Instant)>,
    pushed: u64,
    done: u64,
}

static LINE: Mutex<Line> = Mutex::new(Line { queue: VecDeque::new(), pushed: 0, done: 0 });
/// Told when a call joins [`LINE`] (the thread waits on it).
static GIVEN: Condvar = Condvar::new();
/// Told when calls have run (drains and a full line wait on it).
static RAN: Condvar = Condvar::new();
/// [`Line::pushed`] and [`Line::done`], for [`busy`] without the lock (set under it).
static PUSHED: AtomicU64 = AtomicU64::new(0);
static DONE: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Whether this thread is `larp-submit-ahead`.
    static WORKER: Cell<bool> = const { Cell::new(false) };
}

fn lock() -> std::sync::MutexGuard<'static, Line> {
    LINE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether calls given to the thread have not all run: a queue's `Signal` or `Wait` made now goes
/// behind them. False with the switch off, and on the thread itself.
pub(crate) fn busy() -> bool {
    on() && !WORKER.get() && PUSHED.load(SeqCst) != DONE.load(SeqCst)
}

/// Where the title's thread waits for the calls made so far ([`drain`]).
#[derive(Clone, Copy)]
pub(crate) enum Drain {
    Present = 0,
    Fence = 1,
    Release = 2,
    Other = 3,
}

// The counts since the last line.
const CALLS: usize = 0;
const LISTS: usize = 1;
const OTHER: usize = 2;
/// Microseconds the title's thread spent taking the lists' host sides and giving them on.
const TAKE_US: usize = 3;
/// Microseconds the thread spent running calls (the preparing moved off the title's thread).
const RUN_US: usize = 4;
const DELAY_US: usize = 5;
const DELAY_MOST_US: usize = 6;
const QUEUED_MOST: usize = 7;
const FULL: usize = 8;
const FULL_US: usize = 9;
const RUNS: usize = 10;
/// Drains that waited, and their microseconds, by [`Drain`] (2 each).
const DRAINS: usize = 11;
const N: usize = DRAINS + 8;

static STATS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

fn add(i: usize, n: u64) {
    STATS[i].fetch_add(n, Relaxed);
}

/// Starts the thread, once; false if there is none (the calls then run on the title's thread).
fn started() -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| match std::thread::Builder::new().name("larp-submit-ahead".into()).spawn(worker) {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(error = %e, "submit ahead (LARP_SUBMIT_AHEAD): no thread; the title's calls run on its own");
            false
        }
    })
}

/// Gives the thread a call, behind those given before. On the thread itself (never expected) the
/// call runs at once: the thread must not wait for room it alone makes.
fn push(work: Work) {
    if WORKER.get() || !started() {
        run(work);
        return;
    }
    let mut line = lock();
    if line.queue.len() >= MOST_QUEUED {
        let began = Instant::now();
        while line.queue.len() >= MOST_QUEUED {
            line = RAN.wait(line).unwrap_or_else(|e| e.into_inner());
        }
        add(FULL, 1);
        add(FULL_US, began.elapsed().as_micros() as u64);
    }
    line.queue.push_back((work, Instant::now()));
    line.pushed += 1;
    PUSHED.store(line.pushed, SeqCst);
    STATS[QUEUED_MOST].fetch_max(line.queue.len() as u64, Relaxed);
    drop(line);
    GIVEN.notify_one();
}

/// A title submission whose lists' host sides were taken (from `began`).
pub(crate) fn push_lists(ahead: crate::queue::Ahead, began: Instant) {
    add(CALLS, 1);
    add(LISTS, ahead.lists() as u64);
    push(Work::Lists(Box::new(ahead)));
    add(TAKE_US, began.elapsed().as_micros() as u64);
}

/// A queue's `Signal` or `Wait` behind the calls not run yet ([`busy`]).
pub(crate) fn push_call(call: impl FnOnce() + Send + 'static) {
    add(OTHER, 1);
    push(Work::Call(Box::new(call)));
}

/// Waits until every call given to the thread before this one has run. Nothing on the thread
/// itself, and nothing with the switch off.
pub(crate) fn drain(why: Drain) {
    if !busy() {
        return;
    }
    wait_all(why);
}

/// [`drain`] past its checks.
fn wait_all(why: Drain) {
    let began = Instant::now();
    let mut line = lock();
    let target = line.pushed;
    if line.done >= target {
        return;
    }
    while line.done < target {
        line = RAN.wait(line).unwrap_or_else(|e| e.into_inner());
    }
    drop(line);
    add(DRAINS + 2 * why as usize, 1);
    add(DRAINS + 2 * why as usize + 1, began.elapsed().as_micros() as u64);
}

fn run(work: Work) {
    match work {
        Work::Lists(ahead) => ahead.run(),
        Work::Call(call) => call(),
    }
}

/// `larp-submit-ahead`: runs the calls in the order they were given.
fn worker() {
    WORKER.set(true);
    // Bound where the title's threads run, as the layer's other frame threads.
    crate::host::frame_thread();
    // Where the title's submit thread stood: it mostly waits, and each run is one the card may
    // stand idle for.
    // SAFETY: a plain call on our own thread.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    loop {
        let (work, at) = {
            let mut line = lock();
            loop {
                if let Some(next) = line.queue.pop_front() {
                    break next;
                }
                line = GIVEN.wait(line).unwrap_or_else(|e| e.into_inner());
            }
        };
        // Room in the line again for a title call that waits for it.
        RAN.notify_all();
        let delay = at.elapsed().as_micros() as u64;
        add(RUNS, 1);
        add(DELAY_US, delay);
        STATS[DELAY_MOST_US].fetch_max(delay, Relaxed);
        let began = Instant::now();
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(work))).is_err() {
            // As on the title's thread, where it could not unwind out of the call.
            crate::host::fail(format_args!("submit ahead (LARP_SUBMIT_AHEAD): a title's queue call failed on larp-submit-ahead"));
        }
        add(RUN_US, began.elapsed().as_micros() as u64);
        {
            let mut line = lock();
            line.done += 1;
            DONE.store(line.done, SeqCst);
        }
        RAN.notify_all();
    }
}

/// With the frame line (each second, over `frames` frames): adds up, and says it about every 10 s.
pub(crate) fn line(frames: f64) {
    const EVERY_S: u64 = 10;
    static SUM: Mutex<Option<(Instant, f64)>> = Mutex::new(None);
    if !on() || frames <= 0.0 {
        return;
    }
    let frames = {
        let mut sum = SUM.lock().unwrap_or_else(|e| e.into_inner());
        let (since, n) = sum.get_or_insert_with(|| (Instant::now(), 0.0));
        *n += frames;
        if since.elapsed().as_secs() < EVERY_S {
            return;
        }
        let n = *n;
        *sum = Some((Instant::now(), 0.0));
        n
    };
    let s: [u64; N] = std::array::from_fn(|i| STATS[i].swap(0, Relaxed));
    let per = |v: u64| v as f64 / frames;
    let ms = |us: u64| us as f64 / 1e3 / frames;
    let runs = s[RUNS].max(1);
    let drain = |d: Drain| (per(s[DRAINS + 2 * d as usize]), ms(s[DRAINS + 2 * d as usize + 1]));
    let (present, fence, release, other) = (drain(Drain::Present), drain(Drain::Fence), drain(Drain::Release), drain(Drain::Other));
    let waiting = {
        let line = lock();
        line.queue.len()
    };
    tracing::info!(
        "submit ahead (LARP_SUBMIT_AHEAD), a frame over {frames:.0} frames: prep moved off the title's submit thread \
         {:.3} ms (larp-submit-ahead busy running {:.1} title submissions of {:.1} lists and {:.1} signals and waits); \
         left on the title's threads {:.3} ms taking the lists, {:.3} ms waiting at the present ({:.2}), {:.3} at a \
         fence ({:.2}), {:.3} at a queue's release ({:.2}), {:.3} elsewhere ({:.2}), {:.3} for room in a full line \
         ({:.2}); a call begun {:.3} ms after it was made on average and {:.3} at most; queue depth at most {} \
         (room for {MOST_QUEUED}), {waiting} now",
        ms(s[RUN_US]),
        per(s[CALLS]),
        per(s[LISTS]),
        per(s[OTHER]),
        ms(s[TAKE_US]),
        present.1,
        present.0,
        fence.1,
        fence.0,
        release.1,
        release.0,
        other.1,
        other.0,
        ms(s[FULL_US]),
        per(s[FULL]),
        s[DELAY_US] as f64 / 1e3 / runs as f64,
        s[DELAY_MOST_US] as f64 / 1e3,
        s[QUEUED_MOST],
    );
}

#[cfg(test)]
mod tests {
    use super::{Drain, Work, push, switch_on, wait_all};
    use std::sync::{Arc, Mutex};

    /// Unset is on; `0`, `off` and `false` (any case, spaces around) are off; anything else is on.
    #[test]
    fn the_switch_is_on_unless_turned_off() {
        assert!(switch_on(None));
        assert!(switch_on(Some("1")));
        assert!(switch_on(Some("on")));
        assert!(!switch_on(Some("0")));
        assert!(!switch_on(Some(" 0 ")));
        assert!(!switch_on(Some("OFF")));
        assert!(!switch_on(Some("false")));
    }

    /// Calls run in the order given, past a full line, and a drain returns once all have.
    #[test]
    fn calls_run_in_order_and_a_drain_waits_for_them() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        for i in 0..200u32 {
            let seen = Arc::clone(&seen);
            push(Work::Call(Box::new(move || {
                if i % 50 == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                seen.lock().unwrap().push(i);
            })));
        }
        wait_all(Drain::Other);
        assert_eq!(*seen.lock().unwrap(), (0..200).collect::<Vec<_>>());
    }
}
