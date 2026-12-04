//! Submissions prepared and sent by a thread of ours, in order, instead of by
//! the thread of the title that submits them (`VICTORY_ASYNC_SUBMIT=1`).
//!
//! The idea and the argument are fxceless/victory-fork's, commit f85101b6
//! (GPL-3.0-or-later, as this): a profile had the title's render thread inside
//! `queue::execute` for 202 of 292 ms of a frame while its recording threads
//! and the card stood idle, and the title does nothing with the result of that
//! work: it only has to be done before the lists run, in order. (Here, at
//! 77-79 ms a frame: 58 ms of it in the submit calls, the card idle for 37 ms
//! behind them.) What differs from that commit: one line for all queues, kept
//! in the order of the title's calls; the present stands in it too; nobody but
//! our thread runs what is in it.
//!
//! With the switch a submission's lists are taken from the title's lists (as
//! they are for every flight, `crate::list::detach`) and put in the [`Lane`],
//! with what they wait for, the queues' fence waits and signals, and the
//! presents. [`Lane::serve`], on a thread of ours, takes from it whatever is
//! free to run, the oldest first; within a queue the order is the title's,
//! always. What tells the title that work is done (fence values,
//! bottom-of-pipe writes) is told by the flights as before, when the card has
//! run them: later than the title's call by more than before, never earlier.
//!
//! What the title may do between its submit call and the moment our thread
//! prepares the lists, and why that is all right:
//!
//! - Reset or release the lists and allocators: their host sides, upload
//!   memory and draw state were taken out of them.
//! - Write upload memory, descriptors, constants for later lists: those of
//!   lists submitted are the card's to read until a fence behind them is
//!   reached, on the console as here; no fence behind them is reached before
//!   the lists have run ([`signal`] goes into the line behind them).
//! - Signal, wait, present on the queue: in the line behind them.
//! - Write a fence or a value in memory by the CPU: at once; our thread looks
//!   at what it stands at again ([`wake`], and every millisecond).
//! - Map pages (`CopyPageMappingsBatchX`): at once, as before, where the lists
//!   on the card may be reading them too; the bytes of uploads were read when
//!   the lists were recorded.
//! - Ask for something that has to see earlier submissions done (a read-back,
//!   a fence waited for without an event): [`drain`] first.
//! - Release a texture or a view's memory: what is retired waits for what is
//!   in the line too ([`queued`]).
//!
//! The line is bounded: a present returns when the one before it was shown
//! ([`frames_most`]), and a submission when at most [`runs_most`] are in the
//! line.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use super::This;
use crate::host::gaps::{self, Change, Lane as Reason};

/// One thing in the line: what it stands at, if it does, and what it does.
pub(super) trait Work: Send {
    /// What has to be met before it goes.
    type Ask;
    fn ask(&self) -> Option<Self::Ask>;
    fn met(ask: &Self::Ask) -> bool;
    fn reason(_: &Self::Ask) -> Reason { Reason::Unknown }
    /// Whether it is a present: everything before it goes first, met or not.
    fn shows(&self) -> bool;
    /// Whether it is a submission.
    fn runs(&self) -> bool;
    /// Whether it stands for other work, which takes its place in the line
    /// once it is free to go ([`Work::unfold`]).
    fn folded(&self) -> bool {
        false
    }
    fn unfold(self) -> Vec<Self>
    where
        Self: Sized,
    {
        vec![self]
    }
    /// Waits until a folded one is free to go.
    fn settle(_: &Self::Ask) {}
    /// Takes `next`, what its queue was given behind it, along to be done with
    /// it; or gives it back. Whether it is a submission that was taken.
    fn take_along(&mut self, next: Self) -> Result<bool, Self>
    where
        Self: Sized,
    {
        Err(next)
    }
    /// Does it. `forced`: its wait was not met.
    fn go(self, forced: bool);
    /// A mark taken when an entry that runs is put in the line (by the thread
    /// that puts it, before the line's lock): the round of the heaps' records
    /// begun after that (`crate::heap_marks`). 0: none.
    fn mark_now() -> u64 {
        0
    }
    /// A mark taken when a wait goes or is taken along (on our thread): a
    /// round that begins after.
    fn mark_later() -> u64 {
        0
    }
    /// Whether what its queue has behind this wait may have been written
    /// only just before the wait was met (by the CPU, which writes, then
    /// meets the wait): it was met in memory. A wait met by a bottom-of-pipe
    /// write of a flight or of the submission it is taken along with is the
    /// card's order, not the CPU's.
    fn raises(&self) -> bool {
        true
    }
    /// Told just before [`Work::go`] of a submission: the highest mark of
    /// what it is made of and of the waits its queue went past.
    fn marked(&mut self, _mark: u64) {}
    /// How long the line may stand still at waits not met, with no present
    /// behind them, before the oldest goes anyway (forced). `None`: never.
    fn stall_force() -> Option<Duration> {
        None
    }
    /// What it is, for a report of the line standing still.
    fn describe(&self) -> String {
        String::new()
    }
    /// Before the line is looked at: whoever looks at what stands in it is
    /// done.
    fn looks() {}
    /// Just before [`Work::go`] of a submission, on our thread and without
    /// the line's lock: what stands in the line behind it may be looked at
    /// until [`Work::looks`]. (`limit`: as [`Lane::step`]'s.)
    fn coming(&self, _lane: &Lane<Self>, _limit: u64)
    where
        Self: Sized,
    {
    }
}

struct Entry<W> {
    number: u64,
    queue: usize,
    what: W,
    /// [`Work::mark_now`] when it was put in the line.
    mark: u64,
}

struct State<W> {
    /// In the order of the title's calls, whatever queue they were made on.
    items: VecDeque<Entry<W>>,
    /// The number the next entry gets.
    next: u64,
    /// The queue whose entry is being done now (it is no longer in `items`;
    /// what that queue is given stays behind it all the same).
    running: Option<usize>,
    /// Times a look at the line was asked for, and the last of them that a
    /// whole look has followed.
    asked: u64,
    served: u64,
    /// Presents and submissions in the line or being done.
    presents: usize,
    runs: usize,
    /// Per queue, the highest [`Work::mark_later`] of the waits it went past:
    /// what is behind a wait may have been written only before the wait was
    /// met, not before it was put in the line.
    floors: Vec<(usize, u64)>,
    /// Since when a present has stood behind work whose parts are not known
    /// yet, with nothing going.
    stuck: Option<Instant>,
    /// The number of the oldest entry when the line was first seen standing
    /// at it with nothing free to run and no present behind it, and since
    /// when ([`Work::stall_force`]). Cleared whenever an entry goes.
    standing: Option<(u64, Instant)>,
}

impl<W> State<W> {
    fn floor(&self, queue: usize) -> u64 {
        self.floors.iter().find(|f| f.0 == queue).map_or(0, |f| f.1)
    }

    fn raise(&mut self, queue: usize, mark: u64) {
        match self.floors.iter_mut().find(|f| f.0 == queue) {
            Some(f) => f.1 = f.1.max(mark),
            None => self.floors.push((queue, mark)),
        }
    }
}

/// A stand of [`Lane::serve`] from a [`crate::chain::stamp`] (0: not
/// timed), with the line empty or not: told to the frame chain when it ends.
struct Idle(u64, bool);

impl Drop for Idle {
    fn drop(&mut self) {
        if self.0 != 0 {
            crate::chain::submit_idle(self.1, crate::chain::stamp().saturating_sub(self.0));
        }
    }
}

/// See the module's text.
pub(super) struct Lane<W: Work> {
    state: Mutex<State<W>>,
    /// Something to look at.
    work: Condvar,
    /// Something was done, or a look at the line ended.
    moved: Condvar,
    /// [`fold_force`] for this line.
    fold_force: OnceLock<Option<Duration>>,
    /// [`Work::stall_force`] for this line.
    stall_force: OnceLock<Option<Duration>>,
    /// [`clock`] when an entry last went: for the report of the line
    /// standing still ([`watch`]).
    progress: AtomicU64,
    /// Threads of the title waiting at a present, for room, for a drain.
    blocked: [AtomicU64; 3],
}

/// Milliseconds since the first call: the clock of the reports of the line
/// standing still.
fn clock() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Whether a line seen standing at entry `first` now has stood there for
/// `most` (and records where it stands): `standing` is what was recorded
/// the last time it was seen so.
fn stood_too_long(standing: &mut Option<(u64, Instant)>, first: u64, most: Duration) -> bool {
    match *standing {
        Some((at, since)) if at == first => since.elapsed() >= most,
        _ => {
            *standing = Some((first, Instant::now()));
            false
        }
    }
}

/// `VICTORY_FOLD_FORCE_MS=n`: a present that has stood n ms behind work
/// whose parts are not known yet goes on without it, as one goes past a
/// wait nobody meets. Off by default. A list thread held long (a driver
/// creating pipelines on a cold library takes 20 to 49 s) holds every
/// present behind it, and the title's watchdog writes to 0 once no frame
/// was shown for 30 s. A present that goes this way shows the image as the
/// card has it: the frame without the draws of what it went past.
fn fold_force() -> Option<Duration> {
    let ms: u64 = std::env::var("VICTORY_FOLD_FORCE_MS").ok()?.trim().parse().ok()?;
    (ms > 0).then(|| Duration::from_millis(ms))
}

impl<W: Work> Lane<W> {
    pub(super) const fn new() -> Self {
        Lane {
            state: Mutex::new(State {
                items: VecDeque::new(),
                next: 0,
                running: None,
                asked: 0,
                served: 0,
                presents: 0,
                runs: 0,
                floors: Vec::new(),
                stuck: None,
                standing: None,
            }),
            work: Condvar::new(),
            moved: Condvar::new(),
            fold_force: OnceLock::new(),
            stall_force: OnceLock::new(),
            progress: AtomicU64::new(0),
            blocked: [const { AtomicU64::new(0) }; 3],
        }
    }

    /// Milliseconds since an entry last went, if the line holds anything.
    fn idle_ms(&self) -> Option<u64> {
        let state = self.state.try_lock().ok()?;
        if state.items.is_empty() {
            return None;
        }
        drop(state);
        Some(clock().saturating_sub(self.progress.load(Relaxed)))
    }

    /// The first entry of each queue in the line (at most 8), for reports.
    fn heads_of(state: &State<W>) -> String {
        use std::fmt::Write as _;
        let mut queues: Vec<usize> = Vec::new();
        let mut out = String::new();
        for e in state.items.iter() {
            if queues.contains(&e.queue) {
                continue;
            }
            queues.push(e.queue);
            let behind = state.items.iter().filter(|o| o.queue == e.queue).count() - 1;
            let _ = write!(out, "\n  queue {:#x}: #{} {} ({behind} behind it)", e.queue, e.number, e.what.describe());
            if queues.len() >= 8 {
                break;
            }
        }
        out
    }

    /// What the line holds and who waits for it, for a report of it standing
    /// still. Never blocks.
    fn report(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = write!(out, "nothing done for {} ms", clock().saturating_sub(self.progress.load(Relaxed)));
        let [at_present, room, drain] = [0, 1, 2].map(|i| self.blocked[i].load(Relaxed));
        let _ = write!(out, "; title threads waiting: {at_present} at a present, {room} for room, {drain} for a drain");
        match self.state.try_lock() {
            Ok(state) => {
                let _ = write!(
                    out,
                    "; line: {} entries, {} presents, {} submissions, running {:?}, asked {} served {}{}",
                    state.items.len(),
                    state.presents,
                    state.runs,
                    state.running,
                    state.asked,
                    state.served,
                    Self::heads_of(&state)
                );
            }
            Err(_) => out.push_str("; line: its lock is held"),
        }
        out
    }

    fn lock(&self) -> MutexGuard<'_, State<W>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn put(state: &mut State<W>, queue: usize, what: W, mark: u64) {
        state.presents += usize::from(what.shows());
        state.runs += usize::from(what.runs());
        let number = state.next;
        state.next += 1;
        state.items.push_back(Entry { number, queue, what, mark });
    }

    /// Adds to the end of the line, and has it looked at.
    pub(super) fn push(&self, queue: usize, what: impl IntoIterator<Item = W>) {
        let what: Vec<W> = what.into_iter().collect();
        let mark = if what.iter().any(W::runs) { W::mark_now() } else { 0 };
        let mut state = self.lock();
        if state.items.is_empty() {
            // (An empty line did not stand still: [`Lane::report`] counts
            // from here.)
            self.progress.store(clock(), Relaxed);
        }
        for what in what {
            Self::put(&mut state, queue, what, mark);
        }
        state.asked += 1;
        gaps::change(Change::Notify);
        drop(state);
        self.work.notify_one();
    }

    /// Adds `what` if `queue` has anything in the line or being done (or
    /// `always`); else does `now`, with nothing of the queue's able to come
    /// in between.
    pub(super) fn push_behind(&self, queue: usize, always: bool, what: W, now: impl FnOnce()) {
        let mut state = self.lock();
        if always || state.running == Some(queue) || state.items.iter().any(|e| e.queue == queue) {
            if state.items.is_empty() {
                self.progress.store(clock(), Relaxed);
            }
            Self::put(&mut state, queue, what, 0);
        } else {
            now();
        }
        state.asked += 1;
        gaps::change(Change::Notify);
        drop(state);
        self.work.notify_one();
    }

    /// Has the line looked at: something an entry stands at may have moved.
    pub(super) fn wake(&self) {
        let mut state = self.lock();
        if state.items.is_empty() {
            return;
        }
        state.asked += 1;
        gaps::change(Change::Notify);
        drop(state);
        self.work.notify_one();
    }

    /// Waits until everything in the line that is free to run has been done
    /// (what comes in after this call may not be).
    pub(super) fn drain(&self) {
        let folded: Vec<W::Ask> =
            self.lock().items.iter().filter(|e| e.what.folded()).filter_map(|e| e.what.ask()).collect();
        folded.iter().for_each(W::settle);
        let mut state = self.lock();
        if state.items.is_empty() && state.running.is_none() {
            return;
        }
        state.asked += 1;
        gaps::change(Change::Notify);
        let ticket = state.asked;
        self.work.notify_one();
        self.blocked[2].fetch_add(1, Relaxed);
        while state.served < ticket {
            state = self.moved.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        self.blocked[2].fetch_sub(1, Relaxed);
    }

    /// Waits until at most `most` presents are in the line.
    pub(super) fn wait_presents(&self, most: usize) {
        let mut state = self.lock();
        if state.presents <= most {
            return;
        }
        self.blocked[0].fetch_add(1, Relaxed);
        while state.presents > most {
            state = self.moved.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        self.blocked[0].fetch_sub(1, Relaxed);
    }

    /// Waits until at most `most` submissions are in the line, or what is
    /// left of it stands at something.
    pub(super) fn wait_runs(&self, most: usize) {
        let mut state = self.lock();
        if !(state.runs > most && state.served < state.asked) {
            return;
        }
        self.blocked[1].fetch_add(1, Relaxed);
        while state.runs > most && state.served < state.asked {
            state = self.moved.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        self.blocked[1].fetch_sub(1, Relaxed);
    }

    /// Looks at the line for as long as the process runs.
    fn serve(&self) -> ! {
        let mut blocked = Reason::Unknown;
        loop {
            let (asked, limit) = {
                let mut state = self.lock();
                while state.asked == state.served {
                    gaps::change(Change::Park(if state.items.is_empty() { Reason::NoEntries } else { blocked }));
                    let empty = state.items.is_empty();
                    let idle = crate::chain::stamp();
                    let _idle = Idle(idle, empty);
                    if empty {
                        state = self.work.wait(state).unwrap_or_else(|e| e.into_inner());
                    } else {
                        // It stands at something the CPU may write without
                        // a call of ours.
                        let (back, out) =
                            self.work.wait_timeout(state, Duration::from_millis(1)).unwrap_or_else(|e| e.into_inner());
                        state = back;
                        if out.timed_out() {
                            break;
                        }
                    }
                }
                gaps::change(Change::Resume);
                (state.asked, state.next)
            };
            blocked = self.look(limit);
            let mut state = self.lock();
            state.served = state.served.max(asked);
            drop(state);
            self.moved.notify_all();
        }
    }

    /// Does what is free to run of the entries before number `limit`.
    fn look(&self, limit: u64) -> Reason {
        loop {
            if let Err(blocked) = self.step(limit) { return blocked; }
        }
    }

    /// The parts of `entry`, which stands for them, in place `at`.
    fn unfold(state: &mut State<W>, at: usize, entry: Entry<W>) {
        let began = Instant::now();
        let (number, queue, runs, mark) = (entry.number, entry.queue, usize::from(entry.what.runs()), entry.mark);
        let parts = entry.what.unfold();
        STATS[UNFOLDING].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        state.runs -= runs;
        state.runs += parts.iter().filter(|p| p.runs()).count();
        for (i, what) in parts.into_iter().enumerate() {
            state.items.insert(at + i, Entry { number, queue, what, mark });
        }
    }

    /// The number of the oldest present before `limit`, once it has stood
    /// [`fold_force`] behind work whose parts are not known yet.
    fn past_folded(&self, limit: u64) -> Option<u64> {
        let most = (*self.fold_force.get_or_init(fold_force))?;
        let mut state = self.lock();
        let present = state.items.iter().find(|e| e.number < limit && e.what.shows())?.number;
        let since = *state.stuck.get_or_insert_with(Instant::now);
        if since.elapsed() < most {
            return None;
        }
        tracing::warn!(
            ms = since.elapsed().as_millis() as u64,
            "a present went past work whose parts are not known yet: the frame is shown without its draws"
        );
        Some(present)
    }

    /// Does one entry: the oldest that is the first of its queue and free to
    /// run. Whether there was one. Only one thread calls this.
    fn step(&self, limit: u64) -> Result<(), Reason> {
        W::looks();
        // Each queue's first entry, oldest first.
        let mut heads: Vec<(u64, usize, Option<W::Ask>, bool)> = Vec::new();
        // Whether one of them stands for others not known yet.
        let mut folded = false;
        {
            let state = self.lock();
            for e in state.items.iter().take_while(|e| e.number < limit) {
                if !heads.iter().any(|h| h.1 == e.queue) {
                    heads.push((e.number, e.queue, e.what.ask(), e.what.shows()));
                    folded |= e.what.folded();
                }
            }
        }
        let Some(&(first, ..)) = heads.first() else {
            return Err(Reason::Unknown);
        };
        let ready = heads.iter().find(|(number, _, ask, shows)| match ask {
            Some(ask) => W::met(ask),
            // A present comes behind everything given before it.
            None => !shows || *number == first || !super::forces(),
        });
        let (number, forced) = match ready {
            Some(head) => (head.0, false),
            None => {
                // Nothing is free to run. With a present in the line the
                // oldest goes on regardless: a wait is not kept across
                // frames (`super::present`). (Not while there is work whose
                // parts are not known: it may be what is waited for.)
                let blocked = || {
                    #[cfg(feature = "diagnostics")]
                    let tracing = crate::timeline::on();
                    #[cfg(not(feature = "diagnostics"))]
                    let tracing = false;
                    if cfg!(test) || gaps::enabled() || tracing {
                        Reason::heads(heads.iter().map(|h| h.2.as_ref().map_or(Reason::Unknown, W::reason)))
                    } else {
                        Reason::Unknown
                    }
                };
                if folded {
                    let Some(present) = self.past_folded(limit) else {
                        return Err(blocked());
                    };
                    (present, true)
                } else {
                    let mut state = self.lock();
                    if !super::forces() || !state.items.iter().any(|e| e.number < limit && e.what.shows()) {
                        // No present behind it: the oldest goes anyway
                        // once the line has stood at it that long, with
                        // nothing done meanwhile (`VICTORY_STALL_FORCE_MS`).
                        let Some(most) = *self.stall_force.get_or_init(W::stall_force) else {
                            return Err(blocked());
                        };
                        if !stood_too_long(&mut state.standing, first, most) {
                            return Err(blocked());
                        }
                        STALLS.fetch_add(1, Relaxed);
                        static TOLD: AtomicU64 = AtomicU64::new(0);
                        if TOLD.fetch_add(1, Relaxed) < 20 {
                            tracing::warn!(
                                ms = most.as_millis() as u64,
                                heads = %Self::heads_of(&state),
                                "the submission line stood still at a wait nothing met, with no present behind it: the oldest goes anyway (VICTORY_STALL_FORCE_MS)"
                            );
                        }
                    }
                    (first, true)
                }
            }
        };
        let mut entry = {
            let mut state = self.lock();
            let Some(at) = state.items.iter().position(|e| e.number == number) else {
                return Err(Reason::Unknown);
            };
            let Some(entry) = state.items.remove(at) else {
                return Err(Reason::Unknown);
            };
            state.stuck = None;
            state.standing = None;
            self.progress.store(clock(), Relaxed);
            state.running = Some(entry.queue);
            entry
        };
        let (shows, mut runs) = (entry.what.shows(), usize::from(entry.what.runs()));
        // The highest mark of what it is made of (`crate::heap_marks`).
        let mut mark = entry.mark;
        if entry.what.ask().is_some() && !entry.what.folded() && entry.what.raises() {
            // A wait that goes: what its queue has behind it was written
            // before it was met, which is now at the latest.
            let later = W::mark_later();
            self.lock().raise(entry.queue, later);
        }
        if entry.what.folded() {
            // Its parts take its place: behind everything before it, before
            // everything after it (they share its number; the first of them
            // is found first).
            let mut state = self.lock();
            state.running = None;
            let at = state.items.iter().position(|e| e.number > entry.number).unwrap_or(state.items.len());
            Self::unfold(&mut state, at, entry);
            drop(state);
            self.moved.notify_all();
            return Ok(());
        }
        // What follows it in its queue, if that can go with it. (Nobody else
        // takes anything out, and what comes in goes to the end.)
        while runs > 0 && !forced {
            let next = {
                let mut state = self.lock();
                let at = state.items.iter().position(|e| e.queue == entry.queue && e.number < limit);
                at.and_then(|at| Some((at, state.items.remove(at)?)))
            };
            let Some((at, next)) = next else {
                break;
            };
            // (Back where it was: parts of one submission share a number.)
            if next.what.folded() {
                let free = next.what.ask().is_none_or(|ask| W::met(&ask));
                let mut state = self.lock();
                if free {
                    Self::unfold(&mut state, at, next);
                    continue;
                }
                state.items.insert(at, next);
                break;
            }
            let Entry { number, queue, what, mark: theirs } = next;
            let waits = what.ask().is_some() && what.raises();
            match entry.what.take_along(what) {
                Ok(run) => {
                    runs += usize::from(run);
                    mark = mark.max(theirs);
                    if waits {
                        let later = W::mark_later();
                        self.lock().raise(queue, later);
                    }
                }
                Err(what) => {
                    self.lock().items.insert(at, Entry { number, queue, what, mark: theirs });
                    break;
                }
            }
        }
        if runs > 0 {
            let floor = self.lock().floor(entry.queue);
            entry.what.marked(mark.max(floor));
            entry.what.coming(self, limit);
        }
        entry.what.go(forced);
        {
            let mut state = self.lock();
            state.running = None;
            state.presents -= usize::from(shows);
            state.runs -= runs;
        }
        self.moved.notify_all();
        Ok(())
    }
}

type Recordings = std::sync::Arc<[std::sync::Arc<crate::list::thin::Recording>]>;

/// What the title's queues put in the line.
enum Job {
    /// The queue (its address) waits for the fence to reach the value. The
    /// line holds a reference to the fence (the title may release it
    /// meanwhile), and drops it when the wait is passed or the job is thrown
    /// away.
    Wait(usize, crate::fence::FenceRef, u64),
    /// A part of a submission to the queue (its address) waits for a memory
    /// value.
    Value(usize, crate::list::ValueWait),
    /// A submission, or a part of one: the lists' host sides and the order
    /// they run in.
    Run(usize, Vec<crate::list::Detached>, Vec<usize>),
    /// A submission whose lists are being translated ([`crate::list::thin`]):
    /// the parts of it are known when they are.
    Lists(usize, Recordings),
    /// Parts taken along with a submission ([`crate::host::joins`]): where they
    /// begin in the order, the signals given behind them, and whether a wait
    /// taken since the last part is one those parts meet on the card.
    Joined(usize, Vec<crate::list::Detached>, Vec<usize>, Vec<crate::host::Part>, Vec<(crate::fence::FenceRef, u64)>, bool),
    /// A signal of the queue's (the fence is held, as for a wait).
    Signal(usize, crate::fence::FenceRef, u64),
    /// A frame is shown: the base texture (and optional overlay plane) and the states their lists leave them in.
    Present(
        Option<(std::sync::Arc<crate::resource::HostTexture>, u32)>,
        Option<(std::sync::Arc<crate::resource::HostTexture>, u32)>,
        super::Shown,
    ),
}

// SAFETY: D3D12 objects are free-threaded; a job is touched by whoever put it
// in the line and then, once it is taken out, by our thread alone (the flights
// it becomes are handed to other threads the same way).
unsafe impl Send for Job {}

enum Ask {
    Wait(crate::fence::FenceRef, u64),
    Value(crate::list::ValueWait),
    Lists(Recordings),
}

impl Work for Job {
    type Ask = Ask;

    fn ask(&self) -> Option<Ask> {
        match self {
            Job::Wait(_, fence, value) => Some(Ask::Wait(fence.clone(), *value)),
            Job::Value(_, wait) => Some(Ask::Value(*wait)),
            Job::Lists(_, lists) => Some(Ask::Lists(lists.clone())),
            _ => None,
        }
    }

    fn folded(&self) -> bool {
        matches!(self, Job::Lists(..))
    }

    fn unfold(self) -> Vec<Self> {
        let Job::Lists(queue, recordings) = self else {
            return vec![self];
        };
        let lists: Vec<This> = recordings.iter().map(|r| r.back()).collect();
        let jobs = jobs_of(queue as This, &lists);
        // It stood for one submission not begun.
        let runs = jobs.iter().filter(|j| j.runs()).count() as u64;
        QUEUED.fetch_add(runs, Relaxed);
        QUEUED.fetch_sub(1, Relaxed);
        STATS[RUNS].fetch_add(runs, Relaxed);
        jobs
    }

    fn settle(ask: &Ask) {
        if let Ask::Lists(recordings) = ask {
            recordings.iter().for_each(|r| r.wait());
        }
    }

    fn mark_now() -> u64 {
        if crate::heap_marks::on() { crate::descriptor::round_after_now() } else { 0 }
    }

    fn mark_later() -> u64 {
        // (Asked for now: the round runs while the line does what is before
        // the part behind the wait.)
        if crate::heap_marks::on() { crate::descriptor::round_after_now() } else { 0 }
    }

    fn raises(&self) -> bool {
        // (Without the switch no mark is taken: the memory is not read.)
        if !crate::heap_marks::on() {
            return true;
        }
        match self {
            Job::Value(_, wait) => wait.met(),
            _ => true,
        }
    }

    fn marked(&mut self, mark: u64) {
        crate::heap_marks::set_mark(mark);
    }

    fn looks() {
        crate::host::scout::settle();
    }

    fn coming(&self, lane: &Lane<Job>, limit: u64) {
        if crate::host::scout::on() {
            crate::host::scout::see(lane.next_lists(self, limit));
        }
    }

    fn reason(ask: &Ask) -> Reason {
        match ask {
            Ask::Lists(recordings) => {
                #[cfg(feature = "diagnostics")]
                if crate::timeline::on() {
                    for r in recordings.iter().filter(|r| !r.done()) {
                        crate::timeline::point("lane awaiting recording", std::sync::Arc::as_ptr(r) as u64);
                    }
                }
                let _ = recordings;
                Reason::Recording
            }
            Ask::Wait(..) => Reason::Fence,
            Ask::Value(..) => Reason::Value,
        }
    }

    fn met(ask: &Ask) -> bool {
        match ask {
            Ask::Wait(fence, value) => crate::fence::completed(fence.as_this()) >= *value,
            Ask::Value(wait) => super::value_met_lane(wait),
            Ask::Lists(recordings) => recordings.iter().all(|r| r.done()),
        }
    }

    fn stall_force() -> Option<Duration> {
        super::stall_force()
    }

    fn describe(&self) -> String {
        match self {
            Job::Wait(_, fence, value) => format!(
                "waits for fence {:#x} to reach {value} (it is at {})",
                fence.as_this() as usize,
                crate::fence::completed(fence.as_this())
            ),
            Job::Value(_, wait) => format!("waits for memory {wait:?} (it holds {:x?})", wait.current()),
            Job::Lists(_, recordings) => format!(
                "a submission being translated ({} lists, {} done)",
                recordings.len(),
                recordings.iter().filter(|r| r.done()).count()
            ),
            Job::Run(_, _, order) => format!("a submission ({} lists)", order.len()),
            Job::Joined(_, _, order, parts, signals, _) => {
                format!("{} parts joined ({} lists, {} signals)", 1 + parts.len(), order.len(), signals.len())
            }
            Job::Signal(_, fence, value) => format!("signals fence {:#x} to {value}", fence.as_this() as usize),
            Job::Present(..) => "a present".to_string(),
        }
    }

    fn shows(&self) -> bool {
        matches!(self, Job::Present(..))
    }

    fn runs(&self) -> bool {
        matches!(self, Job::Run(..) | Job::Joined(..) | Job::Lists(..))
    }

    fn take_along(&mut self, next: Job) -> Result<bool, Job> {
        let (most, most_lists) = crate::host::joins();
        if most < 2 {
            return Err(next);
        }
        // Nothing but waits and signals that a submission may follow.
        let (queue, count, lists, signals) = match self {
            Job::Run(queue, lists, order) => (*queue, 1, (&*lists, &*order), &[][..]),
            Job::Joined(queue, lists, order, parts, signals, _) => (*queue, 1 + parts.len(), (&*lists, &*order), &signals[..]),
            _ => return Err(next),
        };
        let hosts = || lists.1.iter().map(|&i| lists.0[i].host());
        // Whether `next` is a wait that these parts meet, on the card. A wait
        // for memory that looks met already counts too if one of them writes
        // its value: what lies there, or what a flight in the air puts there,
        // may be the frame before's. (One that only a flight meets does not:
        // that flight went to the queue in an earlier call.)
        let mut on_card = false;
        match &next {
            Job::Value(_, wait) => {
                let met = wait.met();
                let ahead = !met && crate::host::late_met_known(wait) == Some(true);
                if !met && !ahead && !hosts().any(|list| crate::host::will_meet(list, wait)) {
                    return Err(next);
                }
                // (Whatever `met` and `ahead` say: not met by either, a part
                // that will meet it is among them.)
                on_card = hosts().any(|list| crate::host::may_meet(list, wait));
                // Met by a flight in the air: on a queue of its own the
                // submission would wait for it. (Met in memory: known to the
                // plan's layout as the title's wait.)
                if (met || ahead) && crate::host::two_queues::on() && !hosts().any(|list| crate::host::will_meet(list, wait)) {
                    crate::host::two_queues::value_passed(queue, wait);
                }
            }
            Job::Wait(_, fence, value) => {
                let value = *value;
                on_card = crate::fence::completed(fence.as_this()) < value;
                if on_card
                    && !signals.iter().any(|(f, v)| f.as_this() == fence.as_this() && *v >= value)
                {
                    return Err(next);
                }
                crate::host::two_queues::fence_passed(queue, fence.as_this() as usize, value);
            }
            Job::Signal(..) => {}
            Job::Run(_, more, order) => {
                let runs: Vec<&crate::host::HostList> = order.iter().map(|&i| more[i].host()).collect();
                if count >= most || lists.1.len() + runs.len() > most_lists || !crate::host::joinable(hosts(), &runs) {
                    return Err(next);
                }
            }
            Job::Joined(..) | Job::Present(..) | Job::Lists(..) => return Err(next),
        }
        let taken = std::mem::replace(self, Job::Wait(0, crate::fence::FenceRef::none(), 0));
        let (queue, mut lists, mut order, mut parts, mut signals, mut waits) = match taken {
            Job::Run(queue, lists, order) => (queue, lists, order, Vec::new(), Vec::new(), false),
            Job::Joined(queue, lists, order, parts, signals, waits) => (queue, lists, order, parts, signals, waits),
            other => {
                *self = other;
                return Err(next);
            }
        };
        waits |= on_card;
        let run = matches!(next, Job::Run(..));
        match next {
            Job::Run(other, more, then) => {
                parts.push(next_part(order.len(), &mut waits, other != queue));
                order.extend(then.into_iter().map(|i| i + lists.len()));
                lists.extend(more);
                STATS[JOINED].fetch_add(1, Relaxed);
            }
            Job::Signal(_, fence, value) => signals.push((fence, value)),
            _ => {}
        }
        *self = Job::Joined(queue, lists, order, parts, signals, waits);
        Ok(run)
    }

    fn go(self, forced: bool) {
        let began = Instant::now();
        let stamp = crate::chain::stamp();
        let shown = match &self {
            Job::Present(_, _, shown) => Some(shown.frame),
            _ => None,
        };
        let operation = match self {
            Job::Run(..) => "the line: a submission",
            Job::Joined(..) => "the line: submissions joined",
            Job::Present(..) => "the line: a present",
            Job::Signal(..) => "the line: a signal",
            _ => "the line: a wait that is met",
        };
        let _doing = crate::timeline::span(operation);
        if forced {
            STATS[FORCED].fetch_add(1, Relaxed);
            #[cfg(feature = "diagnostics")]
            crate::copystat::add(crate::copystat::C::Forced, 1);
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tracing::warn!("a queue still stood at a wait at a present: it was not met"));
        }
        match self {
            // (A folded one is unfolded, never done.)
            Job::Lists(..) => {}
            Job::Wait(queue, fence, value) => {
                if forced {
                    crate::host::two_queues::forced(queue);
                } else {
                    crate::host::two_queues::fence_passed(queue, fence.as_this() as usize, value);
                }
            }
            Job::Value(queue, wait) => {
                if forced {
                    crate::host::two_queues::forced(queue);
                } else {
                    crate::host::two_queues::value_passed(queue, &wait);
                }
            }
            Job::Run(queue, lists, order) => {
                #[cfg(feature = "diagnostics")]
                crate::capture::op(queue, || format!("RUN submission of {} lists (its thread's)", order.len()));
                let after = crate::host::two_queues::take_after(queue);
                crate::host::two_queues::for_title(super::kind_of(queue), after, || match crate::host::host() {
                    Some(host) => host.execute_late(lists, order),
                    None => drop(lists),
                });
                crate::host::two_queues::ran(queue);
                crate::host::scout::over();
                QUEUED.fetch_sub(1, Relaxed);
            }
            Job::Joined(queue, lists, order, parts, signals, _) => {
                #[cfg(feature = "diagnostics")]
                crate::capture::op(queue, || {
                    format!("RUN {} parts of submissions in one, {} lists (its thread's)", 1 + parts.len(), order.len())
                });
                let after = crate::host::two_queues::take_after(queue);
                crate::host::two_queues::for_title(super::kind_of(queue), after, || match crate::host::host() {
                    Some(host) => host.execute_parts(lists, order, &parts),
                    None => drop(lists),
                });
                crate::host::two_queues::ran(queue);
                crate::host::scout::over();
                // (A part that had no list is one all the same.)
                QUEUED.fetch_sub(1 + parts.len() as u64, Relaxed);
                for (fence, value) in signals {
                    crate::host::two_queues::signalled(queue, fence.as_this() as usize, value);
                    if !crate::host::late_signal(fence.as_this(), value) {
                        crate::fence::set(fence.as_this(), value);
                    }
                }
            }
            Job::Signal(queue, fence, value) => {
                crate::host::two_queues::signalled(queue, fence.as_this() as usize, value);
                if !crate::host::late_signal(fence.as_this(), value) {
                    crate::fence::set(fence.as_this(), value);
                }
            }
            Job::Present(texture, overlay, shown) => {
                if let Some((texture, state)) = texture {
                    // (Where its lists were not translated when the title
                    // presented: the state they left it in.)
                    let state = if state == u32::MAX { texture.state.load(Relaxed) } else { state };
                    let over = overlay.as_ref().map(|(ov, ov_state)| {
                        let st = if *ov_state == u32::MAX { ov.state.load(Relaxed) } else { *ov_state };
                        (&ov.texture, st)
                    });
                    super::show_planes(&texture.texture, state, over, shown);
                }
                QUEUED.fetch_sub(1, Relaxed);
            }
        }
        // (The mark was this submission's alone.)
        crate::heap_marks::set_mark(0);
        if stamp != 0 {
            crate::chain::job(stamp, shown);
        }
        let elapsed_us = began.elapsed().as_micros() as u64;
        STATS[BUSY].fetch_add(elapsed_us, Relaxed);
        if elapsed_us >= 10_000 && crate::host::submission_timing() {
            tracing::info!(operation, elapsed_us, queued = QUEUED.load(Relaxed), forced, "slow submission worker job");
        }
    }
}

/// A part that begins at place `at` of the order. `waits`: whether a wait that
/// the parts before it meet on the card stands in front of it; said once, for
/// this part. One of another queue waits too. (Ported from ReVIctory, b90eeea,
/// GPL-3.0.)
fn next_part(at: usize, waits: &mut bool, other_queue: bool) -> crate::host::Part {
    (at, std::mem::take(waits) || other_queue)
}

/// An entry of the line as [`Lane::next_lists`] sees it. (The host lists of
/// one in the line stay where they are until our thread takes it out.)
enum Peek {
    Lists(Vec<*const crate::host::HostList>),
    Folded(Recordings),
    Fence(crate::fence::FenceRef, u64),
    Value(crate::list::ValueWait),
    Signal(crate::fence::FenceRef, u64),
    Shows,
}

/// What a [`Peek`] means for what goes next.
#[derive(Clone, Copy)]
enum Kind {
    Run,
    /// A signal, or a wait that is met.
    Passes,
    Stands,
    /// It stands for parts that can be known.
    Unfolds,
    Shows,
}

#[derive(Debug, PartialEq)]
enum Next {
    /// This one is the next submission.
    Run(usize),
    /// What this one stands for has to be known first.
    Unfold(usize),
    Unknown,
}

/// Which of `line` (queue, kind) [`Lane::step`] does as its next submission:
/// the oldest that is the first of its queue and free to run. (A present
/// comes behind everything in front of it. Nothing is unfolded before a
/// present in front of it went: it may ask what state the lists translated so
/// far left its image in.) `kind` is asked no more often than needed.
fn next_of<P>(line: &[(usize, P)], kind: impl Fn(&P) -> Kind) -> Next {
    let mut standing: Vec<usize> = Vec::new();
    let mut shown = false;
    for (at, (queue, what)) in line.iter().enumerate() {
        if standing.contains(queue) {
            continue;
        }
        match kind(what) {
            Kind::Run => return Next::Run(at),
            Kind::Unfolds if !shown => return Next::Unfold(at),
            Kind::Passes => {}
            Kind::Stands => standing.push(*queue),
            Kind::Shows if standing.is_empty() => shown = true,
            Kind::Unfolds | Kind::Shows => return Next::Unknown,
        }
    }
    Next::Unknown
}

impl Job {
    /// The host lists it runs, in order.
    fn hosts(&self) -> Vec<*const crate::host::HostList> {
        match self {
            Job::Run(_, lists, order) | Job::Joined(_, lists, order, ..) => {
                order.iter().map(|&i| std::ptr::from_ref(lists[i].host())).collect()
            }
            _ => Vec::new(),
        }
    }

    fn peek(&self) -> Peek {
        match self {
            Job::Run(..) | Job::Joined(..) => Peek::Lists(self.hosts()),
            Job::Lists(_, recordings) => Peek::Folded(recordings.clone()),
            Job::Wait(_, fence, value) => Peek::Fence(fence.clone(), *value),
            Job::Value(_, wait) => Peek::Value(*wait),
            Job::Signal(_, fence, value) => Peek::Signal(fence.clone(), *value),
            Job::Present(..) => Peek::Shows,
        }
    }
}

impl Lane<Job> {
    /// The lists of the submission that comes behind `now`, which is about to
    /// go, part by part, as far as they are known ([`crate::host::scout`]).
    /// Only our thread calls this, and nobody else takes anything out.
    /// (Entries from `limit` on are done only once nothing in front of it is
    /// free to run, and not joined to what is.)
    fn next_lists(&self, now: &Job, limit: u64) -> Vec<Vec<*const crate::host::HostList>> {
        /// Entries looked at, and times one of them is unfolded.
        const ENTRIES: usize = 32;
        const UNFOLDED: usize = 16;
        let (most, most_lists) = crate::host::joins();
        let mut meets = now.hosts();
        let before = meets.len();
        for _ in 0..UNFOLDED {
            let (line, near) = {
                let state = self.lock();
                let line: Vec<(usize, Peek)> = state.items.iter().take(ENTRIES).map(|e| (e.queue, e.what.peek())).collect();
                let near = state.items.iter().take(ENTRIES).take_while(|e| e.number < limit).count();
                (line, near)
            };
            // Met by the CPU before now, or in the card's order: what the
            // title writes behind it is written (asked about behind this).
            let value_met = |wait: &crate::list::ValueWait, meets: &[*const crate::host::HostList]| {
                wait.met()
                    || crate::host::late_met_known(wait) == Some(true)
                    // SAFETY: `now`'s lists and those in the line, which only
                    // this thread takes out.
                    || meets.iter().any(|&list| crate::host::will_meet(unsafe { &*list }, wait))
            };
            let fence_met = |fence: &crate::fence::FenceRef, value: u64| crate::fence::completed(fence.as_this()) >= value;
            let known = |lists: &Recordings| lists.iter().all(|r| r.done());
            meets.truncate(before);
            let kind = |what: &Peek| {
                let pass = |met: bool| if met { Kind::Passes } else { Kind::Stands };
                match what {
                    Peek::Lists(_) => Kind::Run,
                    Peek::Folded(lists) if known(lists) => Kind::Unfolds,
                    Peek::Folded(_) => Kind::Stands,
                    Peek::Fence(fence, value) => pass(fence_met(fence, *value)),
                    Peek::Value(wait) => pass(value_met(wait, &meets)),
                    Peek::Signal(..) => Kind::Passes,
                    Peek::Shows => Kind::Shows,
                }
            };
            let next = match next_of(&line[..near], &kind) {
                Next::Unknown => next_of(&line, &kind),
                next => next,
            };
            let at = match next {
                Next::Run(at) => at,
                Next::Unfold(at) => {
                    self.unfold_at(at);
                    continue;
                }
                Next::Unknown => return Vec::new(),
            };
            // What is taken along with it (as [`Work::take_along`] does).
            let queue = line[at].0;
            let end = if at < near { near } else { line.len() };
            let mut parts: Vec<Vec<*const crate::host::HostList>> = Vec::new();
            let mut signals: Vec<(&crate::fence::FenceRef, u64)> = Vec::new();
            let mut unfold = None;
            let shows = line.iter().position(|(_, what)| matches!(what, Peek::Shows)).unwrap_or(line.len());
            for (i, (_, what)) in line.iter().enumerate().take(end).skip(at).filter(|(_, (q, _))| *q == queue) {
                match what {
                    Peek::Lists(lists) => {
                        if !parts.is_empty() && (parts.len() >= most || meets.len() - before + lists.len() > most_lists) {
                            break;
                        }
                        meets.extend(lists);
                        parts.push(lists.clone());
                    }
                    Peek::Folded(lists) if i < shows && parts.len() < most && known(lists) => {
                        unfold = Some(i);
                        break;
                    }
                    Peek::Fence(fence, value)
                        if fence_met(fence, *value)
                            || signals.iter().any(|(f, v)| f.as_this() == fence.as_this() && v >= value) => {}
                    Peek::Value(wait) if value_met(wait, &meets) => {}
                    Peek::Signal(fence, value) => signals.push((fence, *value)),
                    _ => break,
                }
            }
            match unfold {
                Some(at) => self.unfold_at(at),
                None => return parts,
            }
        }
        Vec::new()
    }

    /// The parts of the entry in place `at`, which stands for them and is
    /// free to go, take its place.
    fn unfold_at(&self, at: usize) {
        let mut state = self.lock();
        if let Some(entry) = state.items.remove(at) {
            Self::unfold(&mut state, at, entry);
        }
        drop(state);
        self.moved.notify_all();
    }
}

static LANE: Lane<Job> = Lane::new();

/// Submissions and presents in the line that have not been given to the host
/// yet.
static QUEUED: AtomicU64 = AtomicU64::new(0);

/// Since the last frame-rate line: submissions put in the line, presents, the
/// times they found things in it (the sum of their numbers) and the most; what
/// threads of the title waited, in microseconds, for room in the line, at a
/// present, and for a drain, and the drains; what our thread worked; waits
/// not met at a present; parts joined; what our thread spent taking the
/// lists of submissions whose translation was done out of the line.
static STATS: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];
const RUNS: usize = 0;
const PRESENTS: usize = 1;
const DEPTH: usize = 2;
const DEEPEST: usize = 3;
const ROOM: usize = 4;
const AT_PRESENT: usize = 5;
const DRAINING: usize = 6;
const DRAINS: usize = 7;
const BUSY: usize = 8;
const FORCED: usize = 9;
/// Parts prepared together with the one before them.
const JOINED: usize = 10;
/// Microseconds of [`Lane::unfold`] (the lists detached, new host lists
/// given to the title's lists), under the line's lock and not in [`BUSY`].
const UNFOLDING: usize = 11;

/// Times the line stood still and its oldest entry went anyway
/// ([`Work::stall_force`]), since the start.
static STALLS: AtomicU64 = AtomicU64::new(0);

/// Reports the line when nothing in it went for 5 seconds (then every 10
/// seconds it still stands, at most 12 times): what each queue stands at,
/// who waits for it, what the relay holds. The title's own watchdog ends
/// the game after about 30 seconds of that. Only a report: it changes
/// nothing. It runs only while the stall limit is on
/// (`VICTORY_STALL_FORCE_MS=0` leaves the thread out, as before).
fn watch() {
    let mut told = 0;
    let mut last = 0;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let Some(idle) = LANE.idle_ms() else {
            continue;
        };
        let now = clock();
        if idle < 5000 || now.saturating_sub(last) < 10_000 || told >= 12 {
            continue;
        }
        told += 1;
        last = now;
        tracing::warn!(
            stalls = STALLS.load(Relaxed),
            "the submission line stands still: {}\n  {}",
            LANE.report(),
            crate::host::relay_state()
        );
    }
}

/// How many submissions may be in the line when a submit call returns
/// (`VICTORY_SUBMIT_DEPTH`; 64: about two frames of the title's).
fn runs_most() -> usize {
    static MOST: OnceLock<usize> = OnceLock::new();
    *MOST.get_or_init(|| number("VICTORY_SUBMIT_DEPTH").unwrap_or(64).max(1))
}

/// How many presents may be in the line when a present call returns
/// (`VICTORY_SUBMIT_FRAMES`; 1: the frame before is sent, this one may not be;
/// 0: both are).
fn frames_most() -> usize {
    static MOST: OnceLock<usize> = OnceLock::new();
    *MOST.get_or_init(|| number("VICTORY_SUBMIT_FRAMES").unwrap_or(1))
}

fn number(name: &str) -> Option<usize> {
    std::env::var(name).ok()?.trim().parse().ok()
}

thread_local! {
    /// This is the thread that does what is in the line.
    static OURS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether submissions are prepared by a thread of ours
/// (`VICTORY_ASYNC_SUBMIT=1`; needs flights with the present sent ahead, as
/// the relay has them, and lists cut at their waits).
pub(super) fn on() -> bool {
    // Diagnostics: on and off while the title runs (`crate::ab`).
    #[cfg(any(feature = "diagnostics", feature = "ab"))]
    if let Some(on) = crate::ab::pick("VICTORY_ASYNC_SUBMIT") {
        return on && started();
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        (std::env::var_os("VICTORY_ASYNC_SUBMIT").is_some_and(|v| v == "1") || crate::list::thin::wanted()) && started()
    })
}

/// The line is about to be left for the way without it: everything in it is
/// done first. (At a present, by the title's thread that submits.)
#[cfg(any(feature = "diagnostics", feature = "ab"))]
pub(super) fn leave() {
    LANE.wait_presents(0);
    LANE.drain();
}

/// Starts the thread, once: whether there is one.
fn started() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !crate::host::late_free_present() || !super::cuts() {
            tracing::warn!("VICTORY_ASYNC_SUBMIT=1 needs the relay and lists cut at their waits: submissions are prepared by the thread that makes them");
            return false;
        }
        let worker = || {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
            // SAFETY: this thread's own priority.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
            crate::cores::keep_submit_core("victory-submit");
            OURS.set(true);
            let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| LANE.serve()));
            if ended.is_err() {
                // Nothing would ever be sent again, and the title's thread
                // would stand at its next present for good.
                crate::host::fail(format_args!("the thread that prepares and sends submissions panicked"));
            }
        };
        match std::thread::Builder::new().name("victory-submit".into()).spawn(worker) {
            Ok(_) => {
                if super::stall_force().is_some()
                    && let Err(e) = std::thread::Builder::new().name("victory-submit-watch".into()).spawn(watch)
                {
                    tracing::warn!(error = %e, "no thread to report the submission line standing still");
                }
                tracing::info!(
                    frames = frames_most(),
                    runs = runs_most(),
                    "submissions are prepared and sent by a thread of ours, not by the thread that submits (VICTORY_ASYNC_SUBMIT=1)"
                );
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, "no thread to prepare submissions: the threads that make them do");
                false
            }
        }
    })
}

/// Submissions in the line that the host has not begun
/// (`crate::host::retire` waits for them too).
pub(super) fn queued() -> u64 {
    QUEUED.load(Relaxed)
}

/// Something a queue may stand at moved.
pub(super) fn wake() {
    LANE.wake();
}

/// This thread does work the line waits for.
pub(super) fn no_drain_here() {
    OURS.set(true);
}

/// Before something that has to see the submissions made so far sent: they
/// are, as far as they are free to run. Not on our own thread, which is
/// inside one of them.
pub(super) fn drain() {
    if OURS.get() {
        return;
    }
    let began = Instant::now();
    LANE.drain();
    STATS[DRAINING].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    STATS[DRAINS].fetch_add(1, Relaxed);
}

/// A submission of `lists` to queue `this`.
pub(super) fn submit(this: This, lists: &[This]) {
    let queue = this as usize;
    crate::chain::title_submit(super::presented());
    if crate::list::thin::on() {
        let recordings = crate::list::thin::submitted(lists);
        if recordings.is_empty() {
            return;
        }
        let before = QUEUED.fetch_add(1, Relaxed);
        STATS[DEPTH].fetch_add(before, Relaxed);
        STATS[DEEPEST].fetch_max(before + 1, Relaxed);
        LANE.push(queue, [Job::Lists(queue, recordings)]);
        room(before + 1);
        return;
    }
    let jobs = jobs_of(this, lists);
    let runs = jobs.iter().filter(|j| j.runs()).count() as u64;
    let before = QUEUED.fetch_add(runs, Relaxed);
    STATS[RUNS].fetch_add(runs, Relaxed);
    STATS[DEPTH].fetch_add(before, Relaxed);
    STATS[DEEPEST].fetch_max(before + runs, Relaxed);
    LANE.push(queue, jobs);
    room(before + runs);
}

/// Waits for room in the line, with `queued` submissions in it.
fn room(queued: u64) {
    if queued > runs_most() as u64 {
        let began = Instant::now();
        let _waiting = crate::timeline::span("a submission waits for room in the line");
        LANE.wait_runs(runs_most());
        STATS[ROOM].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    }
}

/// What a submission of `lists` is in the line.
fn jobs_of(this: This, lists: &[This]) -> Vec<Job> {
    let queue = this as usize;
    // In one piece up to the first list that waits for a memory value, as
    // `super::submit_cut` runs them; the rest part by part.
    let first = lists.iter().position(|&l| crate::list::cut_list(l)).unwrap_or(lists.len());
    #[cfg(feature = "diagnostics")]
    crate::capture::op(queue, || {
        let named: Vec<String> = lists
            .iter()
            .map(|&l| match crate::list::host_list(l) {
                Some(h) => format!("{:#x}", std::ptr::from_ref(h) as usize),
                None => format!("title {l:?}"),
            })
            .collect();
        format!(
            "SUBMIT queue kind {:?} lists {named:?} to the line (the first {first} in one piece)",
            super::kind_of(queue)
        )
    });
    let mut jobs: Vec<Job> = Vec::new();
    if first > 0 {
        let (taken, order) = crate::list::detach(&lists[..first]);
        jobs.push(Job::Run(queue, taken, order));
    }
    if first < lists.len() {
        for (waits, taken, order) in crate::list::detach_parts(&lists[first..]) {
            jobs.extend(waits.into_iter().map(|wait| Job::Value(queue, wait)));
            jobs.push(Job::Run(queue, taken, order));
        }
    }
    jobs
}

/// A signal of queue `this`: behind what it has in the line; if that is
/// nothing, behind the flights in the air, or now.
pub(super) fn signal(this: This, fence: This, value: u64) {
    let queue = this as usize;
    LANE.push_behind(queue, false, Job::Signal(queue, crate::fence::FenceRef::retain(fence), value), || {
        crate::host::two_queues::signalled(queue, fence as usize, value);
        if !crate::host::late_signal(fence, value) {
            crate::fence::set(fence, value);
        }
    });
}

/// Queue `this` waits for `fence`: nothing if it has nothing in the line and
/// the fence is there already.
pub(super) fn wait(this: This, fence: This, value: u64) {
    let always = crate::fence::completed(fence) < value;
    let queue = this as usize;
    LANE.push_behind(queue, always, Job::Wait(queue, crate::fence::FenceRef::retain(fence), value), || {
        crate::host::two_queues::fence_passed(queue, fence as usize, value);
    });
}

/// A present on queue `this` of `texture`, in the state the lists recorded so
/// far leave it in.
pub(super) fn present(
    this: This,
    texture: Option<(std::sync::Arc<crate::resource::HostTexture>, u32)>,
    overlay: Option<(std::sync::Arc<crate::resource::HostTexture>, u32)>,
    shown: super::Shown,
) {
    QUEUED.fetch_add(1, Relaxed);
    STATS[PRESENTS].fetch_add(1, Relaxed);
    let frame = shown.frame;
    LANE.push(this as usize, [Job::Present(texture, overlay, shown)]);
    let began = Instant::now();
    let _waiting = crate::timeline::span("a present waits for the one before it to be sent");
    LANE.wait_presents(frames_most());
    let waited = began.elapsed().as_micros() as u64;
    STATS[AT_PRESENT].fetch_add(waited, Relaxed);
    crate::chain::present_gate(frame, waited);
}

/// For the frame-rate line.
pub(super) fn line(frames: f64) {
    let s: Vec<f64> = STATS.iter().map(|s| s.swap(0, Relaxed) as f64).collect();
    let ms = |i: usize| s[i] / 1000.0 / frames;
    tracing::info!(
        "submissions prepared by a thread of ours, per frame (VICTORY_ASYNC_SUBMIT): {:.1} in {:.1} presents, {:.1} in the line \
         when one was added (at most {:.0}); that thread worked {:.1} ms, and {:.2} ms more taking translated lists out of the \
         line (under its lock); threads of the title waited {:.1} ms for room in the \
         line, {:.1} ms at presents, {:.1} ms in {:.1} drains; waits not met at a present {:.2}; {:.1} of the \
         submissions were prepared together with the one before them (VICTORY_JOIN_PARTS)",
        s[RUNS] / frames,
        s[PRESENTS] / frames,
        s[DEPTH] / s[RUNS].max(1.0),
        s[DEEPEST],
        ms(BUSY),
        ms(UNFOLDING),
        ms(ROOM),
        ms(AT_PRESENT),
        ms(DRAINING),
        s[DRAINS] / frames,
        s[FORCED] / frames,
        s[JOINED] / frames
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    type Log = Arc<Mutex<Vec<String>>>;

    /// A job of a test: what it stands at, and what it does.
    enum T {
        /// Stands until the fence has the value.
        Wait(usize, u64),
        Run(&'static str, Log),
        /// Runs once the gate is open: a submission that takes long.
        Slow(&'static str, Log, Arc<(Mutex<bool>, Condvar)>),
        Signal(usize, u64, Log),
        Present(&'static str, Log),
        /// Takes others of its kind, waits that are met, and signals along.
        Group(Vec<&'static str>, Log, Vec<(usize, u64)>),
        /// Stands for its parts, which are known once the fence has the value.
        Folded(usize, u64, Vec<T>),
    }

    impl Work for T {
        type Ask = (usize, u64);
        fn ask(&self) -> Option<(usize, u64)> {
            match self {
                &T::Wait(fence, value) | &T::Folded(fence, value, _) => Some((fence, value)),
                _ => None,
            }
        }
        fn reason(_: &Self::Ask) -> Reason { Reason::Fence }
        fn met(ask: &(usize, u64)) -> bool {
            crate::fence::completed(ask.0 as This) >= ask.1
        }
        fn shows(&self) -> bool {
            matches!(self, T::Present(..))
        }
        fn runs(&self) -> bool {
            matches!(self, T::Run(..) | T::Slow(..) | T::Group(..) | T::Folded(..))
        }
        fn folded(&self) -> bool {
            matches!(self, T::Folded(..))
        }
        fn unfold(self) -> Vec<T> {
            match self {
                T::Folded(_, _, parts) => parts,
                other => vec![other],
            }
        }
        fn take_along(&mut self, next: T) -> Result<bool, T> {
            let T::Group(names, _, signals) = self else {
                return Err(next);
            };
            match next {
                T::Group(more, ..) if names.len() < 3 => {
                    names.extend(more);
                    Ok(true)
                }
                T::Wait(f, v) if crate::fence::completed(f as This) >= v || signals.contains(&(f, v)) => Ok(false),
                T::Signal(f, v, _) => {
                    signals.push((f, v));
                    Ok(false)
                }
                other => Err(other),
            }
        }
        fn go(self, forced: bool) {
            match self {
                T::Folded(..) => unreachable!("a folded one is unfolded"),
                T::Wait(..) => {
                    if forced {
                        FORCED_HERE.with(|f| f.set(f.get() + 1));
                    }
                }
                T::Run(name, log) | T::Present(name, log) => log.lock().unwrap().push(name.into()),
                T::Slow(name, log, gate) => {
                    let mut open = gate.0.lock().unwrap();
                    while !*open {
                        open = gate.1.wait(open).unwrap();
                    }
                    log.lock().unwrap().push(name.into());
                }
                T::Signal(fence, value, log) => {
                    log.lock().unwrap().push(format!("signal {value}"));
                    crate::fence::set(fence as This, value);
                }
                T::Group(names, log, signals) => {
                    log.lock().unwrap().push(names.join("+"));
                    for (fence, value) in signals {
                        crate::fence::set(fence as This, value);
                    }
                }
            }
        }
        fn mark_now() -> u64 {
            NOW.get()
        }
        fn mark_later() -> u64 {
            LATER.get()
        }
        fn marked(&mut self, mark: u64) {
            let name = match self {
                T::Run(name, _) | T::Slow(name, ..) => name.to_string(),
                T::Group(names, ..) => names.join("+"),
                _ => "?".into(),
            };
            MARKS.with(|m| m.borrow_mut().push((name, mark)));
        }
    }

    /// The next submission is the oldest of those first of their queues and
    /// free to run; behind a present only if nothing stands in front of it.
    #[test]
    fn the_next_submission_is_the_one_the_line_would_do() {
        use Kind::*;
        let next = |line: &[(usize, Kind)]| next_of(line, |kind| *kind);
        assert_eq!(next(&[]), Next::Unknown);
        assert_eq!(next(&[(1, Passes), (1, Run), (1, Run)]), Next::Run(1));
        assert_eq!(next(&[(1, Stands), (1, Run), (2, Run)]), Next::Run(2));
        assert_eq!(next(&[(1, Stands), (2, Unfolds), (2, Run)]), Next::Unfold(1));
        assert_eq!(next(&[(1, Passes), (1, Shows), (1, Run)]), Next::Run(2));
        assert_eq!(next(&[(1, Passes), (1, Shows), (1, Unfolds)]), Next::Unknown);
        assert_eq!(next(&[(1, Stands), (2, Shows), (2, Run)]), Next::Unknown);
        assert_eq!(next(&[(1, Stands), (2, Run), (2, Shows)]), Next::Run(1));
        assert_eq!(next(&[(1, Stands), (1, Run), (2, Passes)]), Next::Unknown);
    }

    thread_local! {
        static FORCED_HERE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        /// What [`Work::mark_now`] and [`Work::mark_later`] give in a test.
        static NOW: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        static LATER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        /// The marks submissions were done with, by name.
        static MARKS: std::cell::RefCell<Vec<(String, u64)>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// (Ported from Belobug/VIctory-Belobug-AMD 673be0e.) A submission is
    /// done with the mark taken when it was put in the line, or, behind a
    /// wait of its queue, at least the one taken when that wait went (what
    /// is behind a wait may be written only before it is met); one taken
    /// along with others, the highest of all.
    #[test]
    fn a_submission_needs_what_was_written_before_it_and_its_queues_waits() {
        let lane = Lane::new();
        let log: Log = Default::default();
        let f = fence();
        let run = |name| T::Run(name, log.clone());
        NOW.set(5);
        lane.push(1, [run("a")]);
        NOW.set(6);
        lane.push(1, [T::Wait(f, 1), run("b")]);
        look(&lane);
        assert_eq!(MARKS.take(), [("a".to_string(), 5)], "b stands at its wait");
        // The wait is met later; what b reads may have been written just
        // before that.
        LATER.set(9);
        crate::fence::set(f as This, 1);
        look(&lane);
        assert_eq!(MARKS.take(), [("b".to_string(), 9)]);
        // Another queue went past no wait; this one did, for good.
        NOW.set(7);
        lane.push(2, [run("c")]);
        NOW.set(3);
        lane.push(1, [run("d")]);
        look(&lane);
        assert_eq!(MARKS.take(), [("c".to_string(), 7), ("d".to_string(), 9)]);
        // Taken along: a met wait between two parts raises them both.
        let part = |name| T::Group(vec![name], log.clone(), Vec::new());
        NOW.set(10);
        LATER.set(12);
        lane.push(3, [part("x"), T::Wait(f, 1), part("y")]);
        look(&lane);
        assert_eq!(MARKS.take(), [("x+y".to_string(), 12)]);
        // A present is no submission: it is told no mark.
        lane.push(3, [T::Present("present", log.clone())]);
        look(&lane);
        assert!(MARKS.take().is_empty());
        assert_eq!(*log.lock().unwrap(), ["a", "b", "c", "d", "x+y", "present"]);
    }

    fn fence() -> usize {
        let mut f = std::ptr::null();
        assert_eq!(crate::fence::create(std::ptr::null(), 0, 0, &crate::fence::FENCE_IIDS[0], &mut f), super::super::S_OK);
        f as usize
    }

    fn value(f: usize) -> u64 {
        crate::fence::completed(f as This)
    }

    fn look(lane: &Lane<T>) {
        let limit = lane.lock().next;
        lane.look(limit);
    }

    #[test]
    fn a_delayed_fence_reports_its_head_until_the_producer_finishes() {
        let lane = Lane::new();
        let f = fence();
        let log: Log = Default::default();
        lane.push(1, [T::Wait(f, 2), T::Run("after", log.clone())]);
        assert_eq!(lane.look(u64::MAX), Reason::Fence);
        assert!(log.lock().unwrap().is_empty());
        lane.push(2, [T::Signal(f, 2, log.clone())]);
        lane.look(u64::MAX);
        assert!(lane.lock().items.is_empty());
        assert_eq!(*log.lock().unwrap(), ["signal 2", "after"]);
    }

    /// A queue's order is kept, a wait for another queue's signal holds only
    /// what is behind it on its own queue, and the oldest goes first.
    #[test]
    fn queues_keep_their_order_and_wait_for_each_others_fences() {
        let lane = Lane::new();
        let log: Log = Default::default();
        let f = fence();
        let run = |name| T::Run(name, log.clone());
        // The compute queue waits for what the graphics queue signals later.
        lane.push(2, [T::Wait(f, 1), run("compute")]);
        lane.push(1, [run("draw 1")]);
        lane.push_behind(1, false, T::Signal(f, 1, log.clone()), || panic!("the queue is not empty"));
        lane.push(1, [run("draw 2")]);
        look(&lane);
        assert_eq!(*log.lock().unwrap(), ["draw 1", "signal 1", "compute", "draw 2"]);
        assert_eq!(value(f), 1);
        // Nothing in the line: a signal is at once.
        let mut done = false;
        lane.push_behind(1, false, T::Signal(f, 2, log.clone()), || done = true);
        assert!(done);
    }

    /// A submission takes what follows it in its queue along, up to what it
    /// cannot take, which stays at its place; the counts come out even.
    #[test]
    fn submissions_take_those_behind_them_along() {
        let lane = Lane::new();
        let log: Log = Default::default();
        let f = fence();
        let part = |name| T::Group(vec![name], log.clone(), Vec::new());
        lane.push(1, [part("a"), T::Wait(f, 0), part("b")]);
        lane.push(2, [part("other queue"), T::Wait(f, 1), part("behind a's signal")]);
        lane.push(1, [T::Signal(f, 1, log.clone()), T::Wait(f, 1), part("c"), part("d")]);
        lane.push(1, [T::Wait(f, 9), part("held"), T::Present("present", log.clone()), part("next frame")]);
        // What came after the look was asked for is not touched.
        let limit = lane.lock().next;
        lane.push(1, [part("later")]);
        lane.look(limit);
        assert_eq!(
            *log.lock().unwrap(),
            ["a+b+c", "other queue+behind a's signal", "d", "held", "present", "next frame"],
            "{:?}",
            lane.lock().items.len()
        );
        look(&lane);
        assert_eq!(log.lock().unwrap().last().unwrap(), "later");
        let state = lane.lock();
        assert_eq!((state.presents, state.runs, state.items.len()), (0, 0, 0));
    }

    /// A part waits for those before it only behind a wait they meet on the
    /// card, and the wait counts for one part, the next.
    #[test]
    fn a_part_behind_a_wait_met_on_the_card_is_marked() {
        let mut waits = false;
        assert_eq!(next_part(2, &mut waits, false), (2, false));
        // A wait met on the card, then one that was met before.
        for on_card in [true, false] {
            waits |= on_card;
        }
        assert_eq!(next_part(5, &mut waits, false), (5, true));
        assert_eq!(next_part(6, &mut waits, false), (6, false));
        assert_eq!(next_part(7, &mut waits, true), (7, true));
    }

    /// A wait that nothing meets holds its queue until a present, which
    /// comes behind everything given before it and before what comes after.
    #[test]
    fn a_present_goes_behind_everything_before_it_met_or_not() {
        let lane = Lane::new();
        let log: Log = Default::default();
        let f = fence();
        let run = |name| T::Run(name, log.clone());
        lane.push(2, [T::Wait(f, 9), run("held")]);
        lane.push(1, [run("draw")]);
        look(&lane);
        assert_eq!(*log.lock().unwrap(), ["draw"], "the wait holds its queue and no other");
        lane.push(1, [T::Present("present", log.clone())]);
        lane.push(1, [run("next frame")]);
        lane.push(2, [T::Wait(f, 10), run("held again")]);
        look(&lane);
        assert_eq!(*log.lock().unwrap(), ["draw", "held", "present", "next frame"]);
        assert_eq!(FORCED_HERE.get(), 1);
        // The second wait is met by a signal of the CPU.
        crate::fence::set(f as This, 10);
        look(&lane);
        assert_eq!(log.lock().unwrap().last().unwrap(), "held again");
        assert_eq!(FORCED_HERE.get(), 1);
        let state = lane.lock();
        assert_eq!((state.presents, state.runs, state.items.len()), (0, 0, 0));
    }

    /// A wait nothing meets, with no present behind it, holds its queue for
    /// good without a stall limit; with one (`VICTORY_STALL_FORCE_MS`) it goes
    /// once the line has stood at it that long with nothing done, not
    /// before, and what went on another queue meanwhile restarts the count.
    #[test]
    fn a_line_standing_still_without_a_present_goes_after_the_stall_limit() {
        let log: Log = Default::default();
        let f = fence();
        let run = |name| T::Run(name, log.clone());
        let lane = Lane::new();
        lane.push(1, [T::Wait(f, 9), run("held")]);
        look(&lane);
        std::thread::sleep(Duration::from_millis(40));
        look(&lane);
        assert!(log.lock().unwrap().is_empty(), "without the limit it stands");
        assert_eq!(FORCED_HERE.get(), 0);
        let lane = Lane::new();
        lane.stall_force.set(Some(Duration::from_millis(300))).unwrap();
        lane.push(1, [T::Wait(f, 9), run("held")]);
        look(&lane);
        std::thread::sleep(Duration::from_millis(150));
        // Something done on another queue: the count starts again.
        lane.push(2, [run("other queue")]);
        look(&lane);
        std::thread::sleep(Duration::from_millis(150));
        look(&lane);
        assert_eq!(*log.lock().unwrap(), ["other queue"], "not before the limit");
        std::thread::sleep(Duration::from_millis(200));
        look(&lane);
        assert_eq!(*log.lock().unwrap(), ["other queue", "held"]);
        assert_eq!(FORCED_HERE.get(), 1);
        let state = lane.lock();
        assert_eq!((state.presents, state.runs, state.items.len(), state.standing), (0, 0, 0, None));
    }

    /// Work whose parts are not known holds a present, which is not forced
    /// past it; with `VICTORY_FOLD_FORCE_MS` it is, after that long, and the
    /// work keeps its place and goes once it is known.
    #[test]
    fn a_present_goes_past_folded_work_only_after_the_limit() {
        let lane = Lane::new();
        let log: Log = Default::default();
        let f = fence();
        let run = |name| T::Run(name, log.clone());
        lane.push(1, [T::Folded(f, 1, vec![run("lists")])]);
        lane.push(1, [T::Present("present", log.clone())]);
        look(&lane);
        assert!(log.lock().unwrap().is_empty(), "without the switch it stands");
        let lane = Lane::new();
        lane.fold_force.set(Some(Duration::from_millis(30))).unwrap();
        lane.push(1, [T::Folded(f, 1, vec![run("lists")])]);
        lane.push(1, [T::Present("present", log.clone())]);
        lane.push(1, [run("next frame")]);
        look(&lane);
        assert!(log.lock().unwrap().is_empty(), "not before the limit");
        std::thread::sleep(Duration::from_millis(40));
        look(&lane);
        assert_eq!(*log.lock().unwrap(), ["present"], "what is behind the folded work on its queue stays");
        assert_eq!(lane.lock().presents, 0);
        crate::fence::set(f as This, 1);
        look(&lane);
        assert_eq!(*log.lock().unwrap(), ["present", "lists", "next frame"]);
        let state = lane.lock();
        assert_eq!((state.presents, state.runs, state.items.len(), state.stuck), (0, 0, 0, None));
    }

    /// With the thread: a fence behind a submission is not reached before the
    /// submission has been done, presents hold the title back a frame later,
    /// and a drain comes back when everything was done.
    #[test]
    fn the_title_goes_on_and_is_told_in_order() {
        let lane: &'static Lane<T> = Box::leak(Box::new(Lane::new()));
        std::thread::spawn(|| lane.serve());
        let log: Log = Default::default();
        let f = fence();
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        lane.push(1, [T::Slow("slow", log.clone(), gate.clone())]);
        lane.push_behind(1, false, T::Signal(f, 1, log.clone()), || panic!("behind the submission"));
        lane.push(1, [T::Present("present 1", log.clone())]);
        // One present may be in the line: this returns with it there.
        lane.wait_presents(1);
        assert_eq!(value(f), 0);
        assert!(log.lock().unwrap().is_empty());
        // A fence behind a submission being done (no longer in the line).
        while lane.lock().running.is_none() {
            std::thread::yield_now();
        }
        lane.push(1, [T::Run("second", log.clone())]);
        lane.push(1, [T::Present("present 2", log.clone())]);
        let opener = {
            let gate = gate.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                *gate.0.lock().unwrap() = true;
                gate.1.notify_all();
            })
        };
        lane.wait_presents(1);
        assert!(value(f) == 1, "the first frame was done");
        lane.drain();
        assert_eq!(*log.lock().unwrap(), ["slow", "signal 1", "present 1", "second", "present 2"]);
        opener.join().unwrap();
        // A wait the CPU meets without telling anybody; a drain does not
        // stand at it.
        lane.push(1, [T::Wait(f, 5), T::Run("after the wait", log.clone())]);
        lane.drain();
        assert_eq!(log.lock().unwrap().len(), 5);
        lane.wait_runs(0);
        crate::fence::set(f as This, 5);
        while log.lock().unwrap().len() < 6 {
            std::thread::yield_now();
        }
    }
}
