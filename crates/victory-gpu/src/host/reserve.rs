//! New memory for the lists, made ahead off their threads
//! (`VICTORY_RESIDENT_AHEAD=1`; off otherwise: each is made when a list asks,
//! as before).
//!
//! Ported from Darner (darner-hub d8a3dec,
//! `crates/darner-gpu/src/host/reserve.rs`, GPL-3.0-or-later), without its
//! lane of card-memory scratch chunks (this fork has none) and with its own
//! rule for letting go ([`empties`]).
//!
//! The threads that record the title's lists make new memory whenever their
//! pools have none left: a scratch chunk ([`take_chunk_kind`]: 256 KiB for a
//! list's first, 4 MiB after) and a card buffer of 64 KiB
//! ([`uav_pool::take_uav`]: placed constants, the card's budget, the batched
//! clamps' arguments, bytes between copies). Each such allocation waits on
//! the thread that asked until the system has made it resident ([`resident`])
//! and, for the card's memory and shared memory, mapped it ([`mapped`]).
//! Darner, RTX 5080 with 31 GB of RAM: while the camera turns, the waits were
//! the largest part of 13 to 27 frames over 100 ms in two minutes. Here (RTX
//! 5070 Ti, 32 GB, 12 minutes of play, 2026-12-03): 44,000 waits for
//! residency, 15.4 s, and 16,400 for mappings, 1.6 s, by every thread and for
//! every kind of memory; how many of them are the two kinds above was not
//! known, and is now at the end of both lines ([`of_lists`]), with this on or
//! off. The waits themselves stay: without them the device was lost
//! (2026-11-25, `VICTORY_WAIT_RESIDENT=0`).
//!
//! So they are moved. A thread of low priority keeps a few of each kind made,
//! resident and mapped, through the same calls a list makes, and a list whose
//! pool is empty takes one of those before it makes its own. How many: as
//! many as the lists took in the busiest second of the last eight, within a
//! few MiB a kind ([`Lane::target`]); a kind no list asked for keeps none. 76
//! MiB at most in all, 72 of them the PC's memory. What a list takes from
//! here is what it would have made then: new, zeroed, its memory there.
//! Nothing is named by a list or a descriptor before its wait is over; only
//! the thread that waits changes.
//!
//! **Letting go.** Darner empties it at every trim of the spares. A 32 GB PC
//! is under memory pressure at every look (60 of 60 here), so that would be
//! once a second, and the same memory would be made again at once. Here the
//! chunks, which are the PC's memory, go when the PC's commit is nearly gone
//! (`crate::residency::critical_commit`; none are made then), when an
//! allocation or a commit was refused for want of memory, and on F7, which
//! takes the card buffers as well.
//!
//! Memory refused to this thread costs nothing else: no spares are freed for
//! it, the PC's commit is not called critical for it
//! ([`super::making_ahead`]), and the lane rests ([`RETRY`]). A list that
//! needs the memory does all that, as before.
//!
//! The waits of this thread are counted here, not in the lines of
//! [`resident`] and [`mapped`], which keep counting the others. A list that
//! waits for a mapping while this thread's flush runs may join it, and then is
//! not in the times and milliseconds of [`mapped`]'s line either (no join is),
//! but is in the figures of the lists at its end.

use std::sync::atomic::AtomicU64;
use std::thread::Thread;

use super::*;

/// How many windows of asking a lane remembers.
const WINDOWS: usize = 8;

/// A window of asking.
const WINDOW: Duration = Duration::from_secs(1);

/// How long the thread sleeps when nothing is short (a take wakes it at once).
const IDLE: Duration = Duration::from_millis(50);

/// After a failed allocation, how long a lane waits before it tries again:
/// memory short enough to be refused stays short for a while, and each try
/// writes a warning.
const RETRY: Duration = Duration::from_secs(5);

/// How often the line is written, when anything happened.
const SAY_EVERY: Duration = Duration::from_secs(10);

/// A wait counted as a long one in the lines: what a frame feels.
const LONG_US: u64 = 20_000;

/// What a lane keeps made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A list's scratch chunk in upload memory, write-back where
    /// [`scratch_wb`] says so.
    Scratch,
    /// A list's scratch chunk in shared memory ([`Scratch::shared`]).
    Shared,
    /// A card buffer of [`uav_pool`]'s smallest bucket.
    Card,
}

/// The lanes: what, of what size, and the most bytes kept ready.
const LANES: [(Kind, u64, u64); 5] = [
    (Kind::Scratch, SCRATCH_FIRST, 4 << 20),
    (Kind::Scratch, SCRATCH_CHUNK, 32 << 20),
    (Kind::Shared, SCRATCH_FIRST, 4 << 20),
    (Kind::Shared, SCRATCH_CHUNK, 32 << 20),
    (Kind::Card, crate::ahead::SIZE, 4 << 20),
];

/// Things of one size made ahead, and how many the lists asked for lately.
struct Lane<T> {
    size: u64,
    /// The most kept ready.
    most: usize,
    /// Ready, the one made last at the end.
    ready: Vec<T>,
    /// Asked for in this window.
    asked: u32,
    /// Asked for in each of the last windows.
    windows: [u32; WINDOWS],
    at: usize,
}

impl<T> Lane<T> {
    /// A lane of things of `size` bytes, keeping at most `most_bytes` of them.
    const fn new(size: u64, most_bytes: u64) -> Self {
        Lane {
            size,
            most: (most_bytes / size) as usize,
            ready: Vec::new(),
            asked: 0,
            windows: [0; WINDOWS],
            at: 0,
        }
    }

    /// A list asks: the one made last, if any is ready. Counted either way.
    fn take(&mut self) -> Option<T> {
        self.asked = self.asked.saturating_add(1);
        self.ready.pop()
    }

    /// The window is over.
    fn tick(&mut self) {
        self.windows[self.at] = self.asked;
        self.at = (self.at + 1) % WINDOWS;
        self.asked = 0;
    }

    /// How many to keep ready: the most asked for in one window lately (this
    /// one counts as it goes), at most [`Lane::most`]. None for a lane no one
    /// asked of in that time.
    fn target(&self) -> usize {
        let busiest = self.windows.iter().copied().max().unwrap_or(0).max(self.asked);
        (busiest as usize).min(self.most)
    }

    /// How many more to make now.
    fn short(&self) -> usize {
        self.target().saturating_sub(self.ready.len())
    }

    /// Keeps `thing`, made ahead, unless the lane already holds its target
    /// (asking fell while it was made): then it comes back.
    fn give(&mut self, thing: T) -> Option<T> {
        if self.ready.len() >= self.target() {
            return Some(thing);
        }
        self.ready.push(thing);
        None
    }

    /// The ready ones past the target, the oldest first, to be let go.
    fn over(&mut self) -> Vec<T> {
        let past = self.ready.len().saturating_sub(self.target());
        self.ready.drain(..past).collect()
    }

    /// Every ready one, to be let go. What was asked for stays counted.
    fn all(&mut self) -> Vec<T> {
        std::mem::take(&mut self.ready)
    }

    /// Bytes ready.
    fn bytes(&self) -> u64 {
        self.ready.len() as u64 * self.size
    }
}

/// Why spares are let go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trim {
    /// The PC's memory pressure, once a second.
    Pressure,
    /// An allocation or a commit was refused for want of memory, and is tried
    /// again once the spares are gone.
    Refused,
    /// A hard flush (F7).
    Flush,
}

/// Whether the chunks made ahead go: never for the PC's memory pressure
/// alone, only with its commit nearly gone as well.
fn empties(why: Trim, critical: bool) -> bool {
    critical || why != Trim::Pressure
}

/// What is made ahead.
struct Store {
    /// The chunks (the PC's memory), by [`LANES`]' order.
    chunks: Mutex<[Lane<Chunk>; 4]>,
    /// The card buffers ([`LANES`]' last).
    cards: Mutex<Lane<ID3D12Resource>>,
}

impl Store {
    const fn new() -> Self {
        Store {
            chunks: Mutex::new([
                Lane::new(LANES[0].1, LANES[0].2),
                Lane::new(LANES[1].1, LANES[1].2),
                Lane::new(LANES[2].1, LANES[2].2),
                Lane::new(LANES[3].1, LANES[3].2),
            ]),
            cards: Mutex::new(Lane::new(LANES[4].1, LANES[4].2)),
        }
    }

    fn chunks(&self) -> std::sync::MutexGuard<'_, [Lane<Chunk>; 4]> {
        self.chunks.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn cards(&self) -> std::sync::MutexGuard<'_, Lane<ID3D12Resource>> {
        self.cards.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Lets go of what a trim takes ([`empties`]): the chunks, and the card
    /// buffers too on F7. The chunks' bytes. They are released outside the
    /// lanes' locks: here, or on the thread kept for releases when no one
    /// waits for the memory.
    fn trim(&self, why: Trim, critical: bool) -> u64 {
        if !empties(why, critical) {
            return 0;
        }
        let (gone, bytes) = {
            let mut lanes = self.chunks();
            let bytes = lanes.iter().map(Lane::bytes).sum::<u64>();
            (lanes.iter_mut().flat_map(Lane::all).collect::<Vec<Chunk>>(), bytes)
        };
        let cards = if why == Trim::Flush { self.cards().all() } else { Vec::new() };
        let count = (gone.len() + cards.len()) as u64;
        if count == 0 {
            return 0;
        }
        COUNTS[at::LET_GO].fetch_add(count, Ordering::Relaxed);
        if why == Trim::Pressure {
            released_aside(move || drop(gone));
        } else {
            drop(gone);
        }
        drop(cards);
        bytes
    }

    /// A window is over: every lane's, and what is ready past a lane's target
    /// goes.
    fn tick(&self) {
        let chunks: Vec<Chunk> = {
            let mut lanes = self.chunks();
            lanes
                .iter_mut()
                .flat_map(|lane| {
                    lane.tick();
                    lane.over()
                })
                .collect()
        };
        let cards = {
            let mut lane = self.cards();
            lane.tick();
            lane.over()
        };
        COUNTS[at::LET_GO].fetch_add((chunks.len() + cards.len()) as u64, Ordering::Relaxed);
        drop((chunks, cards));
    }

    /// Makes one of each lane that is short (made outside the lanes' locks),
    /// but no chunks with the PC's commit `critical`: then those ready go.
    /// Whether anything was made.
    fn step(&self, host: &Host, critical: bool, retry: &mut [Option<Instant>; LANES.len()]) -> bool {
        if critical {
            self.trim(Trim::Refused, critical);
        }
        let mut made_any = false;
        for (i, &(kind, size, _)) in LANES.iter().enumerate() {
            if kind != Kind::Card && critical {
                continue;
            }
            let short = match kind {
                Kind::Card => self.cards().short(),
                Kind::Scratch | Kind::Shared => self.chunks()[i].short(),
            };
            if short == 0 || retry[i].is_some_and(|at| Instant::now() < at) {
                continue;
            }
            let started = Instant::now();
            // Kept, or back if asking fell while it was made (let go here,
            // outside the lock).
            let kept = match kind {
                Kind::Card => host.uav_buffer_now(size).map(|card| {
                    name(&card, || "a card buffer made ahead".into());
                    let back = self.cards().give(card);
                    back.is_none()
                }),
                Kind::Scratch | Kind::Shared => {
                    let wb = kind == Kind::Scratch && scratch_wb(host);
                    new_chunk(host, size, wb, kind == Kind::Shared).map(|chunk| {
                        let back = self.chunks()[i].give(chunk);
                        back.is_none()
                    })
                }
            };
            retry[i] = kept.is_none().then(|| Instant::now() + RETRY);
            let Some(kept) = kept else { continue };
            let us = started.elapsed().as_micros() as u64;
            COUNTS[at::MADE].fetch_add(1, Ordering::Relaxed);
            COUNTS[at::MADE_US].fetch_add(us, Ordering::Relaxed);
            COUNTS[at::MADE_LONGEST].fetch_max(us, Ordering::Relaxed);
            if !kept {
                COUNTS[at::LET_GO].fetch_add(1, Ordering::Relaxed);
            }
            made_any = true;
        }
        made_any
    }
}

static STORE: Store = Store::new();

/// Whether lists take new memory made ahead. (Off in unit tests: a test makes
/// them with [`Store::step`] on its own thread, in a store of its own.)
fn on() -> bool {
    if cfg!(test) {
        return false;
    }
    crate::asked_for!("VICTORY_RESIDENT_AHEAD")
}

/// The thread that makes them, once started.
static FILLER: OnceLock<Thread> = OnceLock::new();

/// Counts, for the line: taken from here, lists that found none ready and made
/// their own (and their microseconds, the longest), made here (and their
/// microseconds, the longest), let go unused, the waits of this thread for
/// residency and mappings (times, microseconds).
static COUNTS: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];
mod at {
    pub(super) const TAKEN: usize = 0;
    pub(super) const OWN: usize = 1;
    pub(super) const OWN_US: usize = 2;
    pub(super) const OWN_LONGEST: usize = 3;
    pub(super) const MADE: usize = 4;
    pub(super) const MADE_US: usize = 5;
    pub(super) const MADE_LONGEST: usize = 6;
    pub(super) const LET_GO: usize = 7;
    pub(super) const RESIDENT: usize = 8;
    pub(super) const RESIDENT_US: usize = 9;
    pub(super) const MAPPED: usize = 10;
    pub(super) const MAPPED_US: usize = 11;
}

/// What new memory is waited for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wait {
    /// [`resident`].
    Resident = 0,
    /// [`mapped`].
    Mapped = 1,
}

/// The waits of threads that asked for a scratch chunk or a card buffer and
/// made it themselves ([`asking`]), by [`Wait`]: times, microseconds, the
/// longest, and those of [`LONG_US`] or more.
static OF_LISTS: [[AtomicU64; 4]; 2] = [const { [const { AtomicU64::new(0) }; 4] }; 2];

thread_local! {
    /// Whether this thread is the one that makes them.
    static FILLING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether this thread makes memory a list asked for ([`asking`]).
    static ASKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this thread is the one that makes them ([`super::making_ahead`]).
pub(super) fn filling() -> bool {
    FILLING.get()
}

/// A wait that began at `started` is over. If it was this module's thread's,
/// it is counted here alone, and `true` (the caller counts nothing). If it was
/// in a list's ask ([`asking`]), it is counted here too.
pub(super) fn own_wait(what: Wait, started: Instant) -> bool {
    let us = || started.elapsed().as_micros() as u64;
    if filling() {
        let (n, t) = match what {
            Wait::Resident => (at::RESIDENT, at::RESIDENT_US),
            Wait::Mapped => (at::MAPPED, at::MAPPED_US),
        };
        COUNTS[n].fetch_add(1, Ordering::Relaxed);
        COUNTS[t].fetch_add(us(), Ordering::Relaxed);
        return true;
    }
    if ASKING.get() {
        let us = us();
        let [times, sum, longest, long] = &OF_LISTS[what as usize];
        times.fetch_add(1, Ordering::Relaxed);
        sum.fetch_add(us, Ordering::Relaxed);
        longest.fetch_max(us, Ordering::Relaxed);
        if us >= LONG_US {
            long.fetch_add(1, Ordering::Relaxed);
        }
    }
    false
}

/// The end of the lines of [`resident`] and [`mapped`]: the waits in a list's
/// ask for a scratch chunk or a card buffer ([`asking`]), which is all that
/// `VICTORY_RESIDENT_AHEAD` can move. Written with it on or off. Of
/// [`resident`]'s total they are a part. Of [`mapped`]'s they are not: that
/// leaves out waits that joined another thread's flush, and these do not.
pub(super) fn of_lists(what: Wait) -> String {
    let counts = OF_LISTS[what as usize].each_ref().map(|c| c.load(Ordering::Relaxed));
    lists_text(what, counts)
}

/// [`of_lists`] of `counts` (times, microseconds, the longest, long ones).
fn lists_text(what: Wait, [times, us, longest, long]: [u64; 4]) -> String {
    let joined = match what {
        Wait::Resident => "",
        Wait::Mapped => " (with the waits that joined another thread's flush, which the figures before leave out)",
    };
    format!(
        "; threads that asked for a list's scratch chunk or card buffer waited {times} times, {:.1} ms, the longest {:.1} ms, \
         {long} of {} ms or more{joined}",
        us as f64 / 1000.0,
        longest as f64 / 1000.0,
        LONG_US / 1000
    )
}

/// While it lives, this thread makes memory a list asked for and found none
/// of kept: the waits in it are the list's ([`own_wait`]).
pub(super) struct Asking {
    was: bool,
    /// Whether lists take such memory made ahead, and none was ready.
    served: bool,
    started: Instant,
}

/// A list asked for a scratch chunk or a card buffer and makes it now.
/// `served`: of a kind made ahead, with none ready.
pub(super) fn asking(served: bool) -> Asking {
    Asking { was: ASKING.replace(true), served, started: Instant::now() }
}

impl Asking {
    /// It is made.
    pub(super) fn made(self) {
        if self.served {
            let us = self.started.elapsed().as_micros() as u64;
            COUNTS[at::OWN].fetch_add(1, Ordering::Relaxed);
            COUNTS[at::OWN_US].fetch_add(us, Ordering::Relaxed);
            COUNTS[at::OWN_LONGEST].fetch_max(us, Ordering::Relaxed);
        }
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        ASKING.set(self.was);
    }
}

/// The lane of a scratch chunk a list asks for: `size` bytes, write-back with
/// `wb`, in shared memory with `shared`. `None` where none is made ahead: off,
/// another size, or not the kind the lane makes (an upload that asks for
/// write-combined memory where scratch is write-back).
pub(super) fn chunk_lane(host: &Host, size: u64, wb: bool, shared: bool) -> Option<usize> {
    if !on() {
        return None;
    }
    lane_of(size, wb, shared, scratch_wb(host))
}

/// [`chunk_lane`] with the switch on, where scratch is write-back or not
/// (`scratch_wb`).
fn lane_of(size: u64, wb: bool, shared: bool, scratch_wb: bool) -> Option<usize> {
    let kind = if shared {
        Kind::Shared
    } else if wb == scratch_wb {
        Kind::Scratch
    } else {
        return None;
    };
    LANES.iter().position(|&(k, s, _)| k == kind && s == size)
}

/// A chunk of lane `lane` ([`chunk_lane`]), if one is ready. The ask is
/// counted, and the thread that makes them started and woken.
pub(super) fn take_chunk(lane: usize) -> Option<Chunk> {
    let taken = STORE.chunks()[lane].take();
    asked(taken.is_some());
    taken
}

/// Whether a card buffer of `size` bytes is made ahead.
pub(super) fn card_lane(size: u64) -> bool {
    size == LANES[4].1 && on()
}

/// A card buffer of the 64 KiB bucket, if one is ready ([`card_lane`]). As
/// [`take_chunk`].
pub(super) fn take_card() -> Option<ID3D12Resource> {
    let taken = STORE.cards().take();
    asked(taken.is_some());
    taken
}

/// Lets go of what a trim of the spares takes ([`Store::trim`]).
pub(super) fn trim(why: Trim, critical: bool) -> u64 {
    STORE.trim(why, critical)
}

fn asked(taken: bool) {
    if taken {
        COUNTS[at::TAKEN].fetch_add(1, Ordering::Relaxed);
    }
    start();
    if let Some(filler) = FILLER.get() {
        filler.unpark();
    }
}

fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        match std::thread::Builder::new().name("victory-resident-ahead".into()).spawn(fill) {
            Ok(handle) => {
                let _ = FILLER.set(handle.thread().clone());
            }
            Err(_) => tracing::warn!("no thread for new memory made ahead: lists make their own"),
        }
    });
}

fn fill() {
    crate::cores::keep_off_the_frames_cores("victory-resident-ahead");
    {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        // SAFETY: this thread's own priority.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
    FILLING.set(true);
    let Some(host) = host() else { return };
    tracing::info!(
        "new memory for lists made ahead (VICTORY_RESIDENT_AHEAD=1): scratch chunks and 64 KiB card buffers, at most {} MB in all",
        LANES.iter().map(|&(_, _, most)| most).sum::<u64>() >> 20
    );
    let mut window = Instant::now();
    let mut said = Instant::now();
    let mut said_counts = [0u64; 12];
    let mut retry = [None::<Instant>; LANES.len()];
    loop {
        if window.elapsed() >= WINDOW {
            window = Instant::now();
            STORE.tick();
        }
        if !STORE.step(host, crate::residency::critical_commit(), &mut retry) {
            std::thread::park_timeout(IDLE);
        }
        if said.elapsed() >= SAY_EVERY {
            said = Instant::now();
            let counts = COUNTS.each_ref().map(|c| c.load(Ordering::Relaxed));
            if counts != said_counts {
                said_counts = counts;
                line(&counts);
            }
        }
    }
}

fn line(counts: &[u64; 12]) {
    let ms = |us: u64| us as f64 / 1000.0;
    let (chunks, chunk_bytes) = {
        let lanes = STORE.chunks();
        (lanes.iter().map(|l| l.ready.len()).sum::<usize>(), lanes.iter().map(Lane::bytes).sum::<u64>())
    };
    let cards = STORE.cards().ready.len();
    let uav = uav_pool::UAV_SPARE_STATS.each_ref().map(|c| c.load(Ordering::Relaxed));
    let lists = OF_LISTS.each_ref().map(|kind| kind.each_ref().map(|c| c.load(Ordering::Relaxed)));
    tracing::info!(
        "new memory for lists made ahead (VICTORY_RESIDENT_AHEAD), since the start: {} taken, {} made by lists that found none \
         ready ({:.1} ms, the longest {:.1} ms). Waits by list threads: {} resident, {:.1} ms, the longest {:.1} ms, and {} \
         mapped, {:.1} ms, the longest {:.1} ms; by this thread: {} resident, {:.1} ms, and {} mapped, {:.1} ms. Made here {} \
         ({:.1} ms, the longest {:.1} ms), {} let go unused; ready now {chunks} scratch chunks ({} MB) and {cards} card buffers. \
         The card's scratch pool: {} taken from it, {} not found there",
        counts[at::TAKEN],
        counts[at::OWN],
        ms(counts[at::OWN_US]),
        ms(counts[at::OWN_LONGEST]),
        lists[0][0],
        ms(lists[0][1]),
        ms(lists[0][2]),
        lists[1][0],
        ms(lists[1][1]),
        ms(lists[1][2]),
        counts[at::RESIDENT],
        ms(counts[at::RESIDENT_US]),
        counts[at::MAPPED],
        ms(counts[at::MAPPED_US]),
        counts[at::MADE],
        ms(counts[at::MADE_US]),
        ms(counts[at::MADE_LONGEST]),
        counts[at::LET_GO],
        chunk_bytes >> 20,
        uav[0],
        uav[1],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lane keeps as many ready as were asked for in the busiest window of
    /// the last eight, and none for a lane no one asked of.
    #[test]
    fn a_lane_keeps_what_the_busiest_recent_window_asked() {
        let mut lane: Lane<u32> = Lane::new(4 << 20, 32 << 20);
        assert_eq!((lane.target(), lane.short()), (0, 0));
        assert_eq!(lane.give(1), Some(1), "nothing is kept for a lane no one asked of");
        // Three asks, none ready: the target follows the window as it goes.
        for _ in 0..3 {
            assert_eq!(lane.take(), None);
        }
        assert_eq!((lane.target(), lane.short()), (3, 3));
        lane.tick();
        // A quiet window: the busy one is still remembered.
        assert_eq!(lane.target(), 3);
        for id in 10..13 {
            assert_eq!(lane.give(id), None);
        }
        assert_eq!((lane.short(), lane.bytes()), (0, 12 << 20));
        assert_eq!(lane.give(13), Some(13), "a full lane gives the new one back");
        // The one made last is taken first.
        assert_eq!(lane.take(), Some(12));
        assert_eq!(lane.short(), 1);
    }

    /// The busy window is forgotten after eight more, and what is ready past
    /// the target goes, the oldest first.
    #[test]
    fn a_lane_lets_go_past_its_target_once_asking_falls() {
        let mut lane: Lane<u32> = Lane::new(64 << 10, 4 << 20);
        for _ in 0..5 {
            lane.take();
        }
        lane.tick();
        for id in 0..5 {
            assert_eq!(lane.give(id), None);
        }
        // One ask a window from now on, each made good again.
        for k in 0..WINDOWS - 1 {
            assert_eq!(lane.take(), Some(if k == 0 { 4 } else { 9 }));
            lane.tick();
            assert_eq!(lane.target(), 5, "the busy window is still one of the last eight");
            assert!(lane.over().is_empty());
            assert_eq!(lane.give(9), None);
        }
        assert_eq!(lane.ready, vec![0, 1, 2, 3, 9]);
        // The eighth window after the busy one ends: one ask a window is all
        // that is left.
        assert_eq!(lane.take(), Some(9));
        lane.tick();
        assert_eq!(lane.target(), 1);
        assert_eq!(lane.over(), vec![0, 1, 2]);
        assert_eq!(lane.ready, vec![3]);
        // A lane asked of no more keeps nothing.
        for _ in 0..WINDOWS {
            lane.tick();
        }
        assert_eq!(lane.target(), 0);
        assert_eq!(lane.over(), vec![3]);
    }

    /// A lane never keeps more than its bytes allow, however busy the windows.
    #[test]
    fn a_lane_keeps_no_more_than_its_bytes() {
        let mut lane: Lane<u32> = Lane::new(SCRATCH_CHUNK, 32 << 20);
        for _ in 0..1000 {
            lane.take();
        }
        assert_eq!((lane.target(), lane.short()), (8, 8));
        for id in 0..8 {
            assert_eq!(lane.give(id), None);
        }
        assert_eq!(lane.give(8), Some(8));
        assert_eq!(lane.bytes(), 32 << 20);
        assert_eq!(lane.all().len(), 8);
        assert_eq!(lane.short(), 8);
    }

    /// The lanes: the two sizes of a list's scratch chunk in each memory, and
    /// the card's smallest bucket, 76 MiB in all; their sizes are what the
    /// pools ask for.
    #[test]
    fn the_lanes_are_the_sizes_lists_ask_for() {
        let sizes: Vec<(Kind, u64)> = LANES.iter().map(|&(k, s, _)| (k, s)).collect();
        assert_eq!(sizes, vec![
            (Kind::Scratch, 256 << 10),
            (Kind::Scratch, 4 << 20),
            (Kind::Shared, 256 << 10),
            (Kind::Shared, 4 << 20),
            (Kind::Card, 64 << 10),
        ]);
        assert_eq!(uav_pool::uav_bucket_size(crate::ahead::SIZE), LANES[4].1);
        let most: Vec<usize> = LANES.iter().map(|&(_, s, b)| Lane::<()>::new(s, b).most).collect();
        assert_eq!(most, vec![16, 8, 16, 8, 64]);
        assert_eq!(LANES.iter().map(|&(_, _, b)| b).sum::<u64>(), 76 << 20);
    }

    /// Which lane a list's ask for a chunk is served from.
    #[test]
    fn a_list_is_served_the_memory_it_would_have_made() {
        for scratch_wb in [false, true] {
            assert_eq!(lane_of(SCRATCH_FIRST, scratch_wb, false, scratch_wb), Some(0));
            assert_eq!(lane_of(SCRATCH_CHUNK, scratch_wb, false, scratch_wb), Some(1));
            // Write-combined memory asked for where scratch is write-back (a
            // movie's plane), and the other way round: made by who asks.
            assert_eq!(lane_of(SCRATCH_CHUNK, !scratch_wb, false, scratch_wb), None);
            assert_eq!(lane_of(SCRATCH_FIRST, false, true, scratch_wb), Some(2));
            assert_eq!(lane_of(SCRATCH_CHUNK, false, true, scratch_wb), Some(3));
            // Another size.
            assert_eq!(lane_of(8 << 20, scratch_wb, false, scratch_wb), None);
        }
    }

    /// Off (as in every unit test), no lane serves a list.
    #[test]
    fn off_no_lane_serves() {
        assert!(!card_lane(crate::ahead::SIZE));
        if let Some(host) = host() {
            assert_eq!(chunk_lane(host, SCRATCH_CHUNK, scratch_wb(host), false), None);
        }
    }

    /// The chunks made ahead stay under the PC's memory pressure alone, and go
    /// with its commit nearly gone, after a refusal, and on F7.
    #[test]
    fn plain_memory_pressure_keeps_what_was_made_ahead() {
        assert!(!empties(Trim::Pressure, false));
        assert!(empties(Trim::Pressure, true));
        for critical in [false, true] {
            assert!(empties(Trim::Refused, critical) && empties(Trim::Flush, critical));
        }
    }

    /// A card buffer and a first scratch chunk asked for with none ready: a
    /// step makes one of each, of the lane's size and resident (the card's
    /// mapped too), the other lanes make nothing, a trim under plain memory
    /// pressure leaves them, and the lanes give them out next. With critical
    /// commit and on F7 they go, and a step makes no chunks at critical
    /// commit.
    #[test]
    fn a_step_makes_what_was_asked_for_and_it_stays_under_plain_pressure() {
        let Some(host) = host() else { return };
        let store = Store::new();
        let mut retry = [None; LANES.len()];
        let ready = |store: &Store| -> (Vec<usize>, usize) {
            (store.chunks().iter().map(|l| l.ready.len()).collect(), store.cards().ready.len())
        };
        assert!(!store.step(host, false, &mut retry), "no one asked: nothing is made");
        assert!(store.cards().take().is_none());
        assert!(store.chunks()[0].take().is_none());
        // Critical commit: the card's buffer alone.
        assert!(store.step(host, true, &mut retry));
        assert_eq!(ready(&store), (vec![0, 0, 0, 0], 1));
        assert!(store.step(host, false, &mut retry));
        assert_eq!(retry, [None; LANES.len()], "nothing failed");
        assert_eq!(ready(&store), (vec![1, 0, 0, 0], 1));
        assert!(!store.step(host, false, &mut retry), "nothing is short any more");
        // The once-a-second trim of a PC short of memory.
        assert_eq!(store.trim(Trim::Pressure, false), 0);
        assert_eq!(ready(&store), (vec![1, 0, 0, 0], 1));
        let card = store.cards().take().expect("a card buffer made ahead");
        // SAFETY: a live buffer.
        let (desc, gpu) = unsafe { (card.GetDesc(), card.GetGPUVirtualAddress()) };
        assert_eq!((desc.Width, desc.Flags), (64 << 10, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS));
        assert_ne!(gpu, 0);
        let chunk = store.chunks()[0].take().expect("a scratch chunk made ahead");
        // SAFETY: a live buffer.
        let (width, gpu) = unsafe { (chunk.buffer.GetDesc().Width, chunk.buffer.GetGPUVirtualAddress()) };
        assert_eq!((width, gpu), (SCRATCH_FIRST, chunk.gpu));
        assert_ne!(chunk.data, 0);
        // Its mapping is the list's to write.
        // SAFETY: the chunk's own mapping of `SCRATCH_FIRST` bytes.
        unsafe { std::ptr::write_bytes(chunk.data as *mut u8, 0xA5, SCRATCH_FIRST as usize) };
        // Asked for twice in this window now, and none ready: two are short.
        let short = (store.cards().short(), store.chunks()[0].short());
        assert_eq!(short, (2, 2));
        // Two steps, then critical commit: the chunks go, the card's stay.
        assert!(store.step(host, false, &mut retry) && store.step(host, false, &mut retry));
        assert_eq!(ready(&store), (vec![2, 0, 0, 0], 2));
        assert_eq!(store.trim(Trim::Pressure, true), 2 * SCRATCH_FIRST);
        assert_eq!(ready(&store), (vec![0, 0, 0, 0], 2));
        // And F7: both.
        assert!(store.step(host, false, &mut retry));
        assert_eq!(store.trim(Trim::Flush, false), SCRATCH_FIRST);
        assert_eq!(ready(&store), (vec![0, 0, 0, 0], 0));
    }

    /// What the lines say of the lists' waits: for mappings, that they are not
    /// a part of the figures before them.
    #[test]
    fn the_lists_waits_for_mappings_are_not_called_a_part_of_the_total() {
        let counts = [3, 45_600, 23_400, 1];
        let resident = "; threads that asked for a list's scratch chunk or card buffer waited 3 times, 45.6 ms, the longest 23.4 ms, \
                        1 of 20 ms or more";
        assert_eq!(lists_text(Wait::Resident, counts), resident);
        let mapped = lists_text(Wait::Mapped, counts);
        assert_eq!(
            mapped.strip_prefix(resident),
            Some(" (with the waits that joined another thread's flush, which the figures before leave out)")
        );
    }

    /// Memory refused to the thread that makes it ahead sets off nothing for
    /// the rest of the program.
    #[test]
    fn a_refusal_while_making_ahead_is_no_emergency() {
        use windows::Win32::Foundation::E_OUTOFMEMORY;
        assert!(!filling() && !making_ahead());
        // (A real refusal in another test: nothing to see here then.)
        if crate::residency::upload_refused() {
            return;
        }
        let there = std::thread::spawn(|| {
            FILLING.set(true);
            Host::report_upload_error(SCRATCH_FIRST, &windows::core::Error::from(E_OUTOFMEMORY));
            making_ahead()
        })
        .join()
        .unwrap();
        assert!(there);
        assert!(!crate::residency::upload_refused());
        assert!(!making_ahead(), "that thread alone");
    }

    /// The waits of the thread that makes them are its own; a list's ask is
    /// counted beside the others; any other thread's are not.
    #[test]
    fn waits_are_counted_by_the_kind_of_thread() {
        let filled = || COUNTS[at::RESIDENT].load(Ordering::Relaxed);
        let before = filled();
        assert!(!own_wait(Wait::Resident, Instant::now()));
        let counted = std::thread::spawn(|| {
            FILLING.set(true);
            own_wait(Wait::Resident, Instant::now()) && own_wait(Wait::Mapped, Instant::now())
        })
        .join()
        .unwrap();
        assert!(counted);
        assert!(filled() > before);
        // (Other tests' lists ask too, so these only grow.)
        let of_lists = || OF_LISTS[Wait::Mapped as usize][0].load(Ordering::Relaxed);
        let before = of_lists();
        {
            let outer = asking(false);
            {
                let _inner = asking(false);
                assert!(ASKING.get());
            }
            assert!(ASKING.get(), "the outer ask goes on");
            assert!(!own_wait(Wait::Mapped, Instant::now()), "counted in the line of `mapped` as well");
            outer.made();
        }
        assert!(!ASKING.get());
        assert!(of_lists() > before);
    }
}
