//! `LARP_SAVE_WRITER`: ported from soggybiscot 14dec (mackarelghost and
//! contributors, GPL-3.0-or-later) `src/crates/larp-hle/src/modules/xgamesave/writer.rs`,
//! build b124, themselves from VCRR's save writer and jaxe's `ASYNC_SAVES`;
//! research pack notes by Des and Shy. A save update's commit (its files
//! written, flushed and renamed in) is done on one thread of ours instead of
//! on the title's thread that submits it.
//!
//! - unset / `0` / `off`: nothing here runs; the commit is made at the call, as before.
//! - `report`: the commit is made at the call, as before, and timed: at exit,
//!   commits, bytes, the time each took (min / median / max) and which threads
//!   paid it. A failed commit is said at ERROR.
//! - `1`: every commit gets a ticket in submission order and is made by the
//!   writer thread, one at a time, strictly in ticket order (FIFO). The title's
//!   async call stays pending until its files are on disk and then completes
//!   with the very result the inline commit returns. Every read, listing,
//!   quota query and deletion first waits until every commit issued before it
//!   is done ([`SaveQueue::wait_issued`]), so it sees what it sees today. The
//!   queue is bounded ([`QUEUE_CAP`]); past it the caller commits at the call,
//!   in its ticket's turn (counted). At exit the queue is drained
//!   ([`at_exit`]); after that every commit is made at the call.
//!
//! The commit itself is the same function either way (`Update::submit`:
//! `v<N>.new`, each file flushed, one directory rename), so what reaches the
//! disk, and how atomically, does not change.
//!
//! Fixes after the review (BUILD-SAVE-WRITER-FIXES-14DEC, REVIEW-SAVE-WRITER-14DEC
//! D1/D4): a commit's turn is finished by a drop guard ([`Turn`]) whatever
//! happens after the commit (a panic outside it included; the title is then
//! told NO_ACCESS, counted as `turn_failures`), and every wait notices a writer
//! thread that is gone (ended by a panic, or killed): the commits it left are
//! then made by the waiting caller, in ticket order, as at the call
//! (`writer_dead_fallbacks`), and a commit it was killed inside is marked
//! failed (its previous version stays). No wait can hang on a dead writer.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::modules::xgameruntime::HRESULT;

/// Commits queued (or in the writer's hands) at most; past it the caller
/// commits at the call. Each holds at most 16 MiB of the title's data.
pub(super) const QUEUE_CAP: u64 = 8;
/// How long the exit waits for the queue at most (not lengthened by the
/// fixes; a commit already running when it ends is not cut off).
const DRAIN_LIMIT: Duration = Duration::from_secs(30);
/// How often a wait looks whether the writer thread is still there (a killed
/// thread sends no wake-up). Only while a wait is pending.
const DEAD_POLL: Duration = Duration::from_millis(250);
/// How long the title's pending call waits for its answer once its ticket is
/// done (normally at once; only a commit lost with a killed writer has none).
pub(super) const ANSWER_LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    Off,
    Report,
    On,
}

fn parse(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        None | Some("") | Some("0") => Mode::Off,
        Some("report") => Mode::Report,
        Some("1") => Mode::On,
        Some(other) if other.eq_ignore_ascii_case("off") => Mode::Off,
        Some(other) => {
            tracing::warn!("saves: LARP_SAVE_WRITER={other} is none of report and 1; off");
            Mode::Off
        }
    }
}

/// Drains the queue on the title CRT's `exit` (registered once, under report
/// or 1, after the loader's detach hook so it runs before that hook ends the
/// other threads).
fn register_crt_exit() {
    unsafe extern "C" {
        fn atexit(f: extern "C" fn()) -> i32;
    }
    extern "C" fn at_crt_exit() {
        let _ = std::panic::catch_unwind(at_exit);
    }
    // SAFETY: registers a plain `extern "C"` function with the host CRT.
    unsafe { atexit(at_crt_exit) };
}

/// `LARP_SAVE_WRITER`, read once.
pub(super) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = parse(std::env::var("LARP_SAVE_WRITER").ok().as_deref());
        match mode {
            Mode::Off => {}
            Mode::Report => tracing::info!(
                "saves (LARP_SAVE_WRITER=report): commits are made at the call as before and timed; a line at exit"
            ),
            Mode::On => tracing::info!(
                cap = QUEUE_CAP,
                "saves (LARP_SAVE_WRITER=1): commits are made in order on the writer thread; the title's call completes \
                 when its files are on disk; reads, listings and deletions wait for earlier commits; drained at exit; \
                 a line at exit"
            ),
        }
        if mode != Mode::Off {
            register_crt_exit();
        }
        mode
    })
}

pub(super) type Job = Box<dyn FnOnce() -> HRESULT + Send>;
pub(super) type Done = Box<dyn FnOnce(HRESULT) + Send>;

struct Ticketed {
    ticket: u64,
    job: Job,
    done: Done,
}

#[derive(Default)]
struct State {
    /// Tickets given out; ticket `n` is the `n`-th commit (from 0).
    issued: u64,
    /// Commits finished: every ticket below it is done, none at or above.
    done: u64,
    /// After the exit's drain: nothing more is queued.
    closed: bool,
    /// The writer thread was started and has not ended (its exit guard
    /// clears it; a killed thread is seen through its handle instead).
    writer: bool,
    /// Commits handed to the writer and not yet taken by it, in ticket order.
    pending: VecDeque<Ticketed>,
    /// The ticket the writer has taken and not finished.
    in_flight: Option<u64>,
    // Counters (the exit line).
    queued: u64,
    inline: u64,
    waits: u64,
    wait_time: Duration,
    longest_wait: Duration,
    max_depth: u64,
    drains: u64,
    drain_time: Duration,
    drain_left: u64,
    /// Drains that ended at their limit with commits still not done.
    drain_hit_limit: u64,
    /// Commits made by a caller because the writer thread was gone.
    dead_fallbacks: u64,
    /// Turns finished by the drop guard or for a killed writer (the title
    /// was told NO_ACCESS, or nothing could be told).
    turn_failures: u64,
    /// The first dead-writer fallback was said at ERROR.
    dead_said: bool,
}

/// The ticketed FIFO and its writer thread.
pub(super) struct SaveQueue {
    state: Mutex<State>,
    changed: Condvar,
    cap: u64,
    /// The writer thread's handle (kept open for the process's life), 0 when
    /// none; asked whether the thread still runs.
    thread: AtomicUsize,
    /// Tests only: the ticket after whose commit the turn panics outside the
    /// commit's own `catch_unwind` (u64::MAX: none).
    #[cfg(test)]
    panic_after: std::sync::atomic::AtomicU64,
}

/// What [`SaveQueue::push`] did with a commit.
pub(super) enum Pushed {
    /// The writer thread makes it (with this ticket) and then calls its
    /// `done`; if the writer is gone by then, a waiting caller does.
    Queued(u64),
    /// The caller makes it with [`SaveQueue::run_inline`] (queue full or
    /// closed, or no writer); its `done` was dropped.
    Inline(u64, Job),
}

/// One commit's turn: finished by [`Turn::finish`]; if it is dropped
/// unfinished (a panic after the commit, outside its `catch_unwind`), the
/// drop marks the ticket done anyway, counts a `turn_failures` and tells the
/// title NO_ACCESS, so no later commit, read or deletion waits on it.
struct Turn<'a> {
    queue: &'a SaveQueue,
    ticket: u64,
    done: Option<Done>,
    finished: bool,
}

impl Turn<'_> {
    fn finish(mut self, hr: HRESULT) -> HRESULT {
        self.finished = true;
        self.queue.mark_done(self.ticket, false);
        // After the ticket is done: the title's completion may read at once.
        if let Some(done) = self.done.take() {
            done(hr);
        }
        hr
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.queue.mark_done(self.ticket, true);
        tracing::error!(
            ticket = self.ticket,
            "saves (LARP_SAVE_WRITER=1): a commit's turn ended unfinished (a panic outside the commit); the turn is \
             marked done and the title is told NO_ACCESS (turn_failures)"
        );
        if let Some(done) = self.done.take() {
            // Never a second panic out of a drop.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || done(super::NO_ACCESS)));
        }
    }
}

/// Clears `writer` and wakes every wait when the writer thread ends, a
/// panic included.
struct WriterExit(&'static SaveQueue);

impl Drop for WriterExit {
    fn drop(&mut self) {
        let mut s = self.0.lock();
        s.writer = false;
        let left = s.pending.len();
        self.0.changed.notify_all();
        drop(s);
        if std::thread::panicking() {
            tracing::error!(
                left,
                "saves (LARP_SAVE_WRITER=1): the writer thread ended by a panic; the commits it left are made by the \
                 next caller that waits, in order (writer_dead_fallbacks)"
            );
        }
    }
}

/// A commit made by a caller because the writer thread is gone: the first
/// at ERROR, later ones at WARN (each counted as `writer_dead_fallbacks`).
fn say_dead(first: bool, ticket: u64) {
    if first {
        tracing::error!(
            ticket,
            "saves (LARP_SAVE_WRITER=1): the writer thread is gone; commits are made by the caller in ticket order, \
             as at the call (writer_dead_fallbacks)"
        );
    } else {
        tracing::warn!(ticket, "saves (LARP_SAVE_WRITER=1): writer thread gone; commit made by the caller");
    }
}

impl SaveQueue {
    pub(super) fn new(cap: u64) -> Self {
        SaveQueue {
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            cap: cap.max(1),
            thread: AtomicUsize::new(0),
            #[cfg(test)]
            panic_after: std::sync::atomic::AtomicU64::new(u64::MAX),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether the writer thread is gone: never started, ended (its exit
    /// guard ran), or killed (its handle is signalled).
    fn writer_gone(&self, s: &State) -> bool {
        if !s.writer {
            return true;
        }
        let handle = self.thread.load(Ordering::Acquire);
        // SAFETY: the writer's own thread handle, kept open for the process's
        // life (its JoinHandle is forgotten); a zero-time query.
        handle != 0 && unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(handle as _, 0) } == 0
    }

    /// Starts the writer thread; false if it did not start (nothing is then
    /// queued: every push comes back to be made at the call).
    pub(super) fn start(&'static self) -> bool {
        self.lock().writer = true;
        let spawned = std::thread::Builder::new().name("larp-save-writer".into()).spawn(move || {
            let _exit = WriterExit(self);
            // Ends once the exit's drain closed the queue and it is empty.
            while let Some(t) = self.take() {
                self.run_turn(t.ticket, t.job, Some(t.done), "writer");
            }
        });
        match spawned {
            Ok(handle) => {
                use std::os::windows::io::AsRawHandle;
                self.thread.store(handle.as_raw_handle() as usize, Ordering::Release);
                // Keeps the handle open: `writer_gone` asks it.
                std::mem::forget(handle);
                true
            }
            Err(e) => {
                self.lock().writer = false;
                tracing::error!(error = %e, "saves (LARP_SAVE_WRITER=1): the writer thread did not start; commits are made at the call");
                false
            }
        }
    }

    /// The writer's next commit, in ticket order; `None` once the queue is
    /// closed and empty.
    fn take(&self) -> Option<Ticketed> {
        let mut s = self.lock();
        loop {
            if let Some(t) = s.pending.pop_front() {
                s.in_flight = Some(t.ticket);
                return Some(t);
            }
            if s.closed {
                return None;
            }
            s = self.changed.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Gives `job` the next ticket and queues it, unless the queue is full or
    /// closed or the writer is gone; ticket order is queue order (both under
    /// the one lock).
    pub(super) fn push(&self, job: Job, done: Done) -> Pushed {
        let mut s = self.lock();
        let ticket = s.issued;
        s.issued += 1;
        let depth = s.issued - s.done;
        s.max_depth = s.max_depth.max(depth);
        if !s.closed && self.writer_gone(&s) {
            s.dead_fallbacks += 1;
            let first = !std::mem::replace(&mut s.dead_said, true);
            drop(s);
            say_dead(first, ticket);
            return Pushed::Inline(ticket, job);
        }
        if !s.closed && depth <= self.cap {
            s.pending.push_back(Ticketed { ticket, job, done });
            s.queued += 1;
            self.changed.notify_all();
            Pushed::Queued(ticket)
        } else {
            s.inline += 1;
            Pushed::Inline(ticket, job)
        }
    }

    /// Makes a commit [`push`](Self::push) gave back, on the calling thread,
    /// in its ticket's turn (after every earlier commit).
    pub(super) fn run_inline(&self, ticket: u64, job: Job) -> HRESULT {
        self.run_turn(ticket, job, None, "inline (queue full or closed)")
    }

    fn run_turn(&self, ticket: u64, job: Job, done: Option<Done>, where_: &'static str) -> HRESULT {
        drop(self.wait_for(ticket, None));
        // From here the ticket is finished whatever happens (D1).
        let turn = Turn { queue: self, ticket, done, finished: false };
        let started = Instant::now();
        let hr = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).unwrap_or_else(|_| {
            tracing::error!(ticket, "saves (LARP_SAVE_WRITER=1): a commit panicked; the title is told NO_ACCESS");
            super::NO_ACCESS
        });
        note_commit(started.elapsed(), hr, where_);
        self.test_panic_after(ticket);
        turn.finish(hr)
    }

    #[cfg(test)]
    fn test_panic_after(&self, ticket: u64) {
        if self.panic_after.load(Ordering::SeqCst) == ticket {
            panic!("test: a panic after the commit, outside its catch_unwind");
        }
    }

    #[cfg(not(test))]
    fn test_panic_after(&self, _: u64) {}

    /// Marks `ticket` done (only its holder does, once its turn came).
    fn mark_done(&self, ticket: u64, failed: bool) {
        let mut s = self.lock();
        s.done = s.done.max(ticket + 1);
        if s.in_flight == Some(ticket) {
            s.in_flight = None;
        }
        s.turn_failures += u64::from(failed);
        self.changed.notify_all();
    }

    /// Waits until every ticket below `want` is done, `limit` at most (`None`:
    /// no limit). If the writer thread is gone, the commits it left are made
    /// here, in ticket order (`writer_dead_fallbacks`), and a commit it was
    /// killed inside is marked done as failed. Returns the state and whether
    /// `want` was reached. A commit made here is not cut off by `limit`.
    fn wait_for(&self, want: u64, limit: Option<Duration>) -> (MutexGuard<'_, State>, bool) {
        let deadline = limit.map(|l| Instant::now() + l);
        let mut s = self.lock();
        loop {
            if s.done >= want {
                return (s, true);
            }
            let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            if left == Some(Duration::ZERO) {
                return (s, false);
            }
            if self.writer_gone(&s) {
                let next = s.done;
                if s.pending.front().map(|t| t.ticket) == Some(next) {
                    if let Some(t) = s.pending.pop_front() {
                        s.dead_fallbacks += 1;
                        let first = !std::mem::replace(&mut s.dead_said, true);
                        drop(s);
                        say_dead(first, t.ticket);
                        self.run_turn(t.ticket, t.job, Some(t.done), "inline (writer thread gone)");
                        s = self.lock();
                        continue;
                    }
                }
                if s.in_flight == Some(next) {
                    // Killed inside this commit: nobody will finish it. Its
                    // previous version stays (removed only after a commit).
                    s.in_flight = None;
                    s.done = next + 1;
                    s.turn_failures += 1;
                    self.changed.notify_all();
                    drop(s);
                    tracing::error!(
                        ticket = next,
                        "saves (LARP_SAVE_WRITER=1): the writer thread ended inside a commit; it is marked failed (the \
                         previous version stays) and the queue goes on (turn_failures)"
                    );
                    s = self.lock();
                    continue;
                }
            }
            let step = left.map_or(DEAD_POLL, |l| l.min(DEAD_POLL));
            s = self.changed.wait_timeout(s, step).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Waits until every commit issued before this call is done (a read,
    /// listing, quota query or deletion, before it takes the saves lock).
    pub(super) fn wait_issued(&self) {
        let want = {
            let s = self.lock();
            if s.done >= s.issued {
                return;
            }
            s.issued
        };
        let started = Instant::now();
        let (mut s, _) = self.wait_for(want, None);
        let waited = started.elapsed();
        s.waits += 1;
        s.wait_time += waited;
        s.longest_wait = s.longest_wait.max(waited);
    }

    /// Waits until `ticket` is done (the title's pending call, before it
    /// takes its answer); makes the writer's left commits if it is gone.
    pub(super) fn wait_ticket(&self, ticket: u64) {
        drop(self.wait_for(ticket.saturating_add(1), None));
    }

    /// Closes the queue (later commits are made at the call, in ticket order)
    /// and waits, `limit` at most, for every commit issued so far. Returns
    /// the commits still not done.
    pub(super) fn drain(&self, limit: Duration) -> u64 {
        let started = Instant::now();
        let want = {
            let mut s = self.lock();
            s.closed = true; // the writer thread ends once the queue is empty
            self.changed.notify_all();
            s.issued
        };
        let (mut s, reached) = self.wait_for(want, Some(limit));
        let left = want.saturating_sub(s.done);
        s.drains += 1;
        s.drain_time += started.elapsed();
        s.drain_left = left;
        s.drain_hit_limit += u64::from(!reached);
        left
    }

    /// For the exit's ERROR line: the ticket in the writer's hands, commits
    /// still queued, and whether the writer thread still runs.
    fn exit_view(&self) -> (Option<u64>, usize, bool) {
        let s = self.lock();
        (s.in_flight, s.pending.len(), !self.writer_gone(&s))
    }

    fn text(&self) -> String {
        let s = self.lock();
        format!(
            "commits_queued {} inline_fallbacks {} (queue full or closed) waits_for_queue {} (total {:.1} ms, longest {:.1} ms) \
             longest_queue_depth {} (cap {}) drain_at_exit {:.1} ms ({} drain(s)) | MUST BE 0: not_drained {} outstanding_now {} \
             writer_dead_fallbacks {} turn_failures {} drain_hit_limit {}",
            s.queued,
            s.inline,
            s.waits,
            s.wait_time.as_secs_f64() * 1e3,
            s.longest_wait.as_secs_f64() * 1e3,
            s.max_depth,
            self.cap,
            s.drain_time.as_secs_f64() * 1e3,
            s.drains,
            s.drain_left,
            s.issued - s.done.min(s.issued),
            s.dead_fallbacks,
            s.turn_failures,
            s.drain_hit_limit,
        )
    }
}

static QUEUE: OnceLock<Option<&'static SaveQueue>> = OnceLock::new();

/// The writer queue under `LARP_SAVE_WRITER=1` (started at the first save
/// call); `None` otherwise, or if its thread did not start.
pub(super) fn queue() -> Option<&'static SaveQueue> {
    *QUEUE.get_or_init(|| {
        if mode() != Mode::On {
            return None;
        }
        let queue: &'static SaveQueue = Box::leak(Box::new(SaveQueue::new(QUEUE_CAP)));
        queue.start().then_some(queue)
    })
}

// ---- measurements (`report` and `1`) ----

#[derive(Default)]
struct Stats {
    /// Commits made (anywhere) and their results.
    commits: u64,
    failed: u64,
    /// Bytes of new blob data the title handed in.
    bytes: u64,
    /// Each commit's own time (µs), and where it ran.
    commit_us: Vec<u32>,
    commit_where: Vec<(&'static str, u64)>,
    /// Each submit call's time on the calling thread (µs): the inline commit
    /// under `report`, the copy and queueing (or an inline fallback) under `1`.
    call_us: Vec<u32>,
    /// Calling threads: (thread id, name, calls, total µs).
    threads: Vec<(u32, String, u64, u64)>,
}

static STATS: Mutex<Option<Stats>> = Mutex::new(None);
/// At most this many timings are kept (saves are rare; this is a bound only).
const KEEP: usize = 100_000;

fn stats<R>(f: impl FnOnce(&mut Stats) -> R) -> R {
    let mut s = STATS.lock().unwrap_or_else(|e| e.into_inner());
    f(s.get_or_insert_with(Stats::default))
}

fn micros(d: Duration) -> u32 {
    u32::try_from(d.as_micros()).unwrap_or(u32::MAX)
}

/// A commit was made (`where_`: "title thread", "writer", ...), taking
/// `took`, with result `hr`; a failure is said at ERROR (and counted).
pub(super) fn note_commit(took: Duration, hr: HRESULT, where_: &'static str) {
    if hr < 0 {
        tracing::error!(
            hr = format_args!("{hr:#x}"),
            on = where_,
            "saves (LARP_SAVE_WRITER): a commit failed; the title gets this result"
        );
    }
    stats(|s| {
        s.commits += 1;
        s.failed += u64::from(hr < 0);
        if s.commit_us.len() < KEEP {
            s.commit_us.push(micros(took));
        }
        match s.commit_where.iter_mut().find(|(w, _)| *w == where_) {
            Some((_, n)) => *n += 1,
            None => s.commit_where.push((where_, 1)),
        }
    });
}

/// A submit call took `took` on the calling thread, handing in `bytes`.
pub(super) fn note_call(took: Duration, bytes: u64) {
    // SAFETY: a plain query of the calling thread.
    let id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let us = micros(took);
    stats(|s| {
        s.bytes += bytes;
        if s.call_us.len() < KEEP {
            s.call_us.push(us);
        }
        match s.threads.iter_mut().find(|t| t.0 == id) {
            Some(t) => {
                t.2 += 1;
                t.3 += u64::from(us);
            }
            None => {
                let name = std::thread::current().name().unwrap_or("unnamed").to_owned();
                s.threads.push((id, name, 1, u64::from(us)));
            }
        }
    });
}

/// min / median / max in ms, or "none".
fn spread(us: &[u32]) -> String {
    if us.is_empty() {
        return "none".into();
    }
    let mut v = us.to_vec();
    v.sort_unstable();
    let ms = |x: u32| f64::from(x) / 1e3;
    format!("{:.2}/{:.2}/{:.2} ms", ms(v[0]), ms(v[v.len() / 2]), ms(v[v.len() - 1]))
}

/// The exit: under `1`, drains the queue first (every commit issued so far is
/// on disk, or an ERROR line says how many are not); then, under `report` or
/// `1`, the summary line (once). Nothing when unset. Safe to call more than
/// once and from any exit path.
pub(super) fn at_exit() {
    let mode = mode();
    if mode == Mode::Off {
        return;
    }
    // Only a queue that exists: the exit never starts one.
    let queue = QUEUE.get().copied().flatten();
    if let Some(queue) = queue {
        let started = Instant::now();
        let left = queue.drain(DRAIN_LIMIT);
        if left > 0 {
            // D4: the bound stays as it is; say plainly that it was hit and
            // what is left, so a lost save is never silent.
            let (in_flight, queued, writer_runs) = queue.exit_view();
            tracing::error!(
                left,
                limit_s = DRAIN_LIMIT.as_secs(),
                waited_ms = started.elapsed().as_millis() as u64,
                in_flight = ?in_flight,
                still_queued = queued,
                writer_runs,
                "saves (LARP_SAVE_WRITER=1): EXIT DRAIN LIMIT HIT: these commits are not on disk and the process ends \
                 without them (the previous version of each save stays; drain_hit_limit)"
            );
        }
    }
    static SAID: AtomicBool = AtomicBool::new(false);
    if SAID.swap(true, Ordering::SeqCst) {
        return;
    }
    let (common, threads) = stats(|s| {
        let threads: Vec<String> = s
            .threads
            .iter()
            .map(|(id, name, n, us)| format!("{name}#{id}: {n} call(s), {:.1} ms", *us as f64 / 1e3))
            .collect();
        let wheres: Vec<String> = s.commit_where.iter().map(|(w, n)| format!("{w} {n}")).collect();
        (
            format!(
                "commits {} bytes {} commit_time {} (made on: {}) call_time_on_caller {} | MUST BE 0: failed_commits {}",
                s.commits,
                s.bytes,
                spread(&s.commit_us),
                if wheres.is_empty() { "none".into() } else { wheres.join(", ") },
                spread(&s.call_us),
                s.failed
            ),
            if threads.is_empty() { "none".into() } else { threads.join("; ") },
        )
    });
    match mode {
        Mode::Report => tracing::info!("saves (LARP_SAVE_WRITER=report): summary at exit: {common}; paid by: {threads}"),
        _ => tracing::info!(
            "saves (LARP_SAVE_WRITER=1): summary at exit: {common}; callers: {threads}; queue: {}",
            queue.map_or_else(|| "none (no writer thread: every commit at the call)".into(), SaveQueue::text)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::mpsc;

    fn leaked(cap: u64) -> &'static SaveQueue {
        let q: &'static SaveQueue = Box::leak(Box::new(SaveQueue::new(cap)));
        assert!(q.start());
        q
    }

    #[test]
    fn modes() {
        assert_eq!(parse(None), Mode::Off);
        assert_eq!(parse(Some("")), Mode::Off);
        assert_eq!(parse(Some("0")), Mode::Off);
        assert_eq!(parse(Some("off")), Mode::Off);
        assert_eq!(parse(Some(" OFF ")), Mode::Off);
        assert_eq!(parse(Some(" report ")), Mode::Report);
        assert_eq!(parse(Some("1")), Mode::On);
        assert_eq!(parse(Some("yes")), Mode::Off);
    }

    /// Queued commits run one at a time in submission order, and each one's
    /// `done` sees its own result.
    #[test]
    fn commits_run_in_order() {
        let q = leaked(64);
        let order = Arc::new(Mutex::new(Vec::new()));
        let (send, take) = mpsc::channel();
        for i in 0..20i32 {
            let order = order.clone();
            let send = send.clone();
            let pushed = q.push(
                Box::new(move || {
                    order.lock().unwrap().push(i);
                    i
                }),
                Box::new(move |hr: HRESULT| send.send((i, hr)).unwrap()),
            );
            assert!(matches!(pushed, Pushed::Queued(_)));
        }
        q.wait_issued();
        assert_eq!(*order.lock().unwrap(), (0..20).collect::<Vec<_>>());
        for _ in 0..20 {
            let (i, hr) = take.recv().unwrap();
            assert_eq!(i, hr);
        }
    }

    /// A wait after a push returns only once that commit is done.
    #[test]
    fn wait_sees_earlier_commits() {
        let q = leaked(8);
        let (gate, opened) = mpsc::channel::<()>();
        let flag = Arc::new(AtomicBool::new(false));
        let set = flag.clone();
        assert!(matches!(
            q.push(
                Box::new(move || {
                    opened.recv().unwrap();
                    set.store(true, Ordering::SeqCst);
                    0
                }),
                Box::new(|_: HRESULT| {})
            ),
            Pushed::Queued(_)
        ));
        let waiter = std::thread::spawn(move || {
            q.wait_issued();
            flag.load(Ordering::SeqCst)
        });
        std::thread::sleep(Duration::from_millis(50));
        gate.send(()).unwrap();
        assert!(waiter.join().unwrap(), "the wait returned before the earlier commit was done");
        assert!(q.lock().waits <= 1);
    }

    /// Past the cap the caller makes the commit itself, still after every
    /// earlier one and before every later one.
    #[test]
    fn full_queue_falls_back_in_order() {
        let q = leaked(1);
        let order = Arc::new(Mutex::new(Vec::new()));
        let (gate, opened) = mpsc::channel::<()>();
        let o = order.clone();
        assert!(matches!(
            q.push(
                Box::new(move || {
                    opened.recv().unwrap();
                    o.lock().unwrap().push("a");
                    0
                }),
                Box::new(|_: HRESULT| {})
            ),
            Pushed::Queued(_)
        ));
        let o = order.clone();
        let Pushed::Inline(ticket, job) = q.push(
            Box::new(move || {
                o.lock().unwrap().push("b");
                0
            }),
            Box::new(|_: HRESULT| {}),
        ) else {
            panic!("a full queue must give the commit back");
        };
        assert_eq!(ticket, 1);
        gate.send(()).unwrap();
        assert_eq!(q.run_inline(ticket, job), 0);
        let o = order.clone();
        assert!(matches!(
            q.push(
                Box::new(move || {
                    o.lock().unwrap().push("c");
                    0
                }),
                Box::new(|_: HRESULT| {})
            ),
            Pushed::Queued(_)
        ));
        q.wait_issued();
        assert_eq!(*order.lock().unwrap(), ["a", "b", "c"]);
        assert_eq!(q.lock().inline, 1);
    }

    /// The drain waits for every queued commit; after it, commits come back
    /// to be made at the call, in order.
    #[test]
    fn drain_waits_then_closes() {
        let q = leaked(8);
        let done = Arc::new(Mutex::new(0));
        for _ in 0..5 {
            let done = done.clone();
            assert!(matches!(
                q.push(
                    Box::new(move || {
                        std::thread::sleep(Duration::from_millis(10));
                        *done.lock().unwrap() += 1;
                        0
                    }),
                    Box::new(|_: HRESULT| {})
                ),
                Pushed::Queued(_)
            ));
        }
        assert_eq!(q.drain(Duration::from_secs(10)), 0);
        assert_eq!(*done.lock().unwrap(), 5);
        let Pushed::Inline(ticket, job) = q.push(Box::new(|| 7), Box::new(|_: HRESULT| {})) else {
            panic!("a closed queue must give the commit back");
        };
        assert_eq!(q.run_inline(ticket, job), 7);
    }

    /// A panicking commit still finishes its ticket (later ones are not stuck)
    /// and tells the title NO_ACCESS.
    #[test]
    fn a_panic_does_not_stick_the_queue() {
        let q = leaked(8);
        let (send, take) = mpsc::channel();
        assert!(matches!(q.push(Box::new(|| -> HRESULT { panic!("test") }), Box::new(move |hr: HRESULT| send.send(hr).unwrap())), Pushed::Queued(_)));
        assert!(matches!(q.push(Box::new(|| 0), Box::new(|_: HRESULT| {})), Pushed::Queued(_)));
        q.wait_issued();
        assert_eq!(take.recv().unwrap(), super::super::NO_ACCESS);
    }

    // ---- fixes (BUILD-SAVE-WRITER-FIXES-14DEC): pure logic, no file system ----

    /// D1: a turn dropped unfinished (a panic after the commit) still marks
    /// its ticket done, counts a turn failure and tells the title NO_ACCESS;
    /// a finished turn tells the commit's own result and counts nothing.
    #[test]
    fn the_drop_guard_finishes_an_unfinished_turn() {
        let q: &'static SaveQueue = Box::leak(Box::new(SaveQueue::new(8)));
        q.lock().issued = 2;
        let (send, answers) = mpsc::channel();
        let s0 = send.clone();
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _turn = Turn {
                queue: q,
                ticket: 0,
                done: Some(Box::new(move |hr: HRESULT| {
                    let _ = s0.send(hr);
                })),
                finished: false,
            };
            panic!("test: a panic while the turn is open");
        }));
        assert!(unwound.is_err());
        assert_eq!(answers.recv_timeout(Duration::from_secs(5)).unwrap(), super::super::NO_ACCESS);
        {
            let s = q.lock();
            assert_eq!(s.done, 1, "the guard must mark the ticket done");
            assert_eq!(s.turn_failures, 1);
        }
        let turn = Turn {
            queue: q,
            ticket: 1,
            done: Some(Box::new(move |hr: HRESULT| {
                let _ = send.send(hr);
            })),
            finished: false,
        };
        assert_eq!(turn.finish(7), 7);
        assert_eq!(answers.recv_timeout(Duration::from_secs(5)).unwrap(), 7);
        let s = q.lock();
        assert_eq!(s.done, 2);
        assert_eq!(s.turn_failures, 1, "a finished turn is no failure");
    }

    /// D1 on the real writer: its turn panics after the commit (outside the
    /// commit's catch_unwind) and the thread ends. The ticket is still done
    /// (title told NO_ACCESS); the commits it left are made by the waiting
    /// caller in order; later pushes come back to be made at the call; every
    /// one is counted as a writer_dead_fallback. Nothing hangs.
    #[test]
    fn a_dead_writer_falls_back_to_the_caller_in_order() {
        let q = leaked(8);
        q.panic_after.store(0, Ordering::SeqCst);
        let order = Arc::new(Mutex::new(Vec::new()));
        let (gate, opened) = mpsc::channel::<()>();
        let (send, answers) = mpsc::channel();
        let o = order.clone();
        let s0 = send.clone();
        assert!(matches!(
            q.push(
                Box::new(move || {
                    opened.recv().unwrap();
                    o.lock().unwrap().push(0);
                    0
                }),
                Box::new(move |hr: HRESULT| {
                    let _ = s0.send((0, hr));
                })
            ),
            Pushed::Queued(0)
        ));
        for i in 1..3i32 {
            let o = order.clone();
            let s = send.clone();
            assert!(matches!(
                q.push(
                    Box::new(move || {
                        o.lock().unwrap().push(i);
                        i
                    }),
                    Box::new(move |hr: HRESULT| {
                        let _ = s.send((i, hr));
                    })
                ),
                Pushed::Queued(_)
            ));
        }
        gate.send(()).unwrap();
        q.wait_issued();
        assert_eq!(*order.lock().unwrap(), [0, 1, 2]);
        let mut got: Vec<(i32, HRESULT)> =
            (0..3).map(|_| answers.recv_timeout(Duration::from_secs(10)).unwrap()).collect();
        got.sort_unstable();
        assert_eq!(got, [(0, super::super::NO_ACCESS), (1, 1), (2, 2)]);
        {
            let s = q.lock();
            assert_eq!(s.turn_failures, 1);
            assert_eq!(s.dead_fallbacks, 2);
            assert_eq!(s.done, 3);
        }
        let Pushed::Inline(ticket, job) = q.push(Box::new(|| 9), Box::new(|_: HRESULT| {})) else {
            panic!("a dead writer must give the commit back");
        };
        assert_eq!(ticket, 3);
        assert_eq!(q.run_inline(ticket, job), 9);
        assert_eq!(q.lock().dead_fallbacks, 3);
        // The drain finds nothing left and does not wait on the dead thread.
        assert_eq!(q.drain(Duration::from_secs(10)), 0);
    }

    /// A writer killed inside a commit (no unwinding, as by TerminateThread):
    /// the wait marks that ticket failed, then makes the commit queued behind
    /// it. Also: a queue whose writer never ran gives every commit back.
    #[test]
    fn a_writer_killed_inside_a_commit_does_not_hang_waits() {
        let q: &'static SaveQueue = Box::leak(Box::new(SaveQueue::new(8)));
        let (send, answers) = mpsc::channel();
        {
            let mut s = q.lock();
            s.writer = false; // gone
            s.issued = 2;
            s.in_flight = Some(0); // killed inside ticket 0
            s.pending.push_back(Ticketed {
                ticket: 1,
                job: Box::new(|| 5),
                done: Box::new(move |hr: HRESULT| {
                    let _ = send.send(hr);
                }),
            });
        }
        let started = Instant::now();
        q.wait_issued();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(answers.recv_timeout(Duration::from_secs(5)).unwrap(), 5);
        {
            let s = q.lock();
            assert_eq!(s.done, 2);
            assert_eq!(s.in_flight, None);
            assert_eq!(s.turn_failures, 1);
            assert_eq!(s.dead_fallbacks, 1);
        }
        let Pushed::Inline(ticket, job) = q.push(Box::new(|| 0), Box::new(|_: HRESULT| {})) else {
            panic!("no writer: the commit must come back");
        };
        assert_eq!(q.run_inline(ticket, job), 0);
        assert_eq!(q.lock().dead_fallbacks, 2);
    }

    /// D4: a drain on a writer stuck in a commit stops at its limit (not
    /// longer), says what is left and counts drain_hit_limit.
    #[test]
    fn a_drain_on_a_stuck_writer_stops_at_its_limit() {
        let q = leaked(8);
        let (gate, opened) = mpsc::channel::<()>();
        assert!(matches!(
            q.push(
                Box::new(move || {
                    opened.recv().unwrap();
                    0
                }),
                Box::new(|_: HRESULT| {})
            ),
            Pushed::Queued(_)
        ));
        let started = Instant::now();
        assert_eq!(q.drain(Duration::from_millis(300)), 1);
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(300) && took < Duration::from_secs(5), "{took:?}");
        {
            let s = q.lock();
            assert_eq!(s.drain_hit_limit, 1);
            assert_eq!(s.drain_left, 1);
        }
        let (in_flight, queued, writer_runs) = q.exit_view();
        assert_eq!((in_flight, queued, writer_runs), (Some(0), 0, true));
        gate.send(()).unwrap();
        q.wait_issued();
    }
}
