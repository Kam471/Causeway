//! Which of the arena mirror's heaps are emptied, and where their tiles go
//! (`VICTORY_ARENA_MIRROR_COMPACT=1`, off by default). Only the choosing: no
//! device, no clock and no lock here (`super::mirror`'s `moves_due` has those, and
//! says why a move is safe).
//!
//! Why: a heap goes back to Windows only when all of it is free. The mirror
//! grows while the world loads and shrinks later, and what stays is spread over
//! all its heaps: 769 MB of 2,080 MB were free tiles and one heap was empty
//! (2026-12-04), 868 to 1,000 MB in the player's sessions. A third of the
//! memory was held for nothing.
//!
//! How: one heap at a time, the emptiest that can be, is closed
//! ([`Slabs::close`]), and its tiles move to free tiles of heaps at least as
//! full. Then nothing is in it, it is open again, and it goes back as any empty
//! heap does (or serves the next long range, as any empty heap does).
//!
//! The limits:
//! - It begins with a quarter of the tiles free, 128 MB of them and [`FEW`]
//!   heaps to gain, beyond the empty ones that stay ready. It goes on until an
//!   eighth is free or there is no whole heap to gain.
//! - [`BATCH`] tiles (4 MiB) at once, once a frame at the most and [`EVERY_MS`]
//!   apart, which is 64 MiB a second at the most. And [`PAIRS`] mapping calls.
//! - Not in the first minute, and not for [`GROW_MS`] after the mirror gave
//!   memory to more than [`GROW`] new tiles in a second.
//! - A tile this submission sends does not move with it, and a heap with one is
//!   not begun with it ([`Tiles::held`]). A tile the title writes once a frame is
//!   in one submission of the frame: it moves with another.
//! - A heap that got tiles of another's, was just made, was empty a moment ago,
//!   or was given up is left alone for [`REST_MS`].
//!
//! It ends: a tile never goes to an emptier heap, so the sum of the squares of
//! the heaps' used tiles goes up with every move, and that sum has a most.
use super::slabs::{Seen, Slabs};

/// Tiles moved at once at the most.
pub(super) const BATCH: usize = 64;
/// Pairs of a window (a reserved buffer of the mirror's) and a heap its tiles go
/// to, at once at the most: each is a mapping call on the submitting thread, and
/// each window a barrier or two in both lists. (A heap's tiles may lie in a
/// dozen windows.)
pub(super) const PAIRS: usize = 6;
/// Milliseconds between two moves at the least: 16 a second at the most.
const EVERY_MS: u64 = 64;
/// Milliseconds to the next look when there was nothing to do.
const LOOK_MS: u64 = 500;
/// The same when what is left of the heap being emptied goes with this
/// submission: at the next tick of the clock.
const BUSY_MS: u64 = 1;
/// The same after a move that did not happen ([`Compactor::undo`]).
const UNDONE_MS: u64 = 5_000;
/// Nothing moves before this, from the first look on.
const FIRST_MS: u64 = 60_000;
/// New tiles given memory in a second that count as growing (32 MiB).
const GROW: u64 = 512;
/// How long nothing moves after the mirror grew.
const GROW_MS: u64 = 5_000;
/// How long a heap is left alone ([`Seen::touched`]).
const REST_MS: u64 = 30_000;
/// How long a heap may be without a tile of its moving.
const GIVE_UP_MS: u64 = 10_000;
/// Free tiles in hundredths of all to begin with, and to go on.
const START_PERCENT: usize = 25;
const STOP_PERCENT: usize = 12;
/// Free tiles to begin with at the least (128 MiB).
const START_TILES: usize = 2048;
/// Free tiles that are to stay for new ranges (64 MiB).
const SLACK: usize = 1024;
/// Heaps it must be able to empty to begin.
const FEW: usize = 3;
/// Looks through all tiles for one heap to begin, at the most.
const LISTS: usize = 4;

/// What the mirror knows of its tiles.
pub(super) trait Tiles {
    /// The tiles with memory that lie in the `n` heap tiles from `first` on: the
    /// tile and the heap tile, in the tiles' order. (A look through all tiles.)
    fn lying_in(&self, first: usize, n: usize) -> Vec<(usize, usize)>;
    /// Whether `tile` has memory and is mapped to heap tile `slot`, with no
    /// change of that waiting.
    fn lies_in(&self, tile: usize, slot: usize) -> bool;
    /// Whether this submission sends `tile`.
    fn busy(&self, tile: usize) -> bool;
    /// The heap tiles of the tiles that cannot move with this submission: sent
    /// with it ([`Tiles::busy`]), a change waiting, or cut by the arena's end.
    fn held(&self) -> Vec<usize>;
    /// The window (a buffer of its own) `tile` is in.
    fn window(&self, tile: usize) -> usize;
}

/// Tile `tile` goes from heap tile `from` to heap tile `to` (taken).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Move {
    pub(super) tile: usize,
    pub(super) from: usize,
    pub(super) to: usize,
}

/// Why nothing was moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Idle {
    /// Too little to gain.
    Little,
    /// The mirror grows.
    Growing,
    /// No heap that may be emptied: all too full, or left alone.
    NoHeap,
    /// No room for a heap's tiles in fuller ones.
    NoRoom,
    /// This submission sends tiles of theirs.
    Busy,
    /// A submission is not on the queue yet (the caller's to say, [`Compactor::idle`]).
    NotSent,
    /// All buffers the tiles go through are in use, or not made yet.
    NoBuffer,
}

pub(super) const IDLE: usize = Idle::NoBuffer as usize + 1;
pub(super) const IDLE_NAMES: [&str; IDLE] = [
    "too little to gain",
    "the mirror grows",
    "no heap to empty",
    "no room in fuller heaps",
    "tiles sent with the submission",
    "a submission not sent yet",
    "no buffer free",
];

/// A look.
pub(super) struct Now {
    pub(super) ms: u64,
    pub(super) frame: u64,
    /// The arena's tiles given memory since the start.
    pub(super) given: u64,
    /// Empty heaps that stay ready: emptying no more than those gains nothing.
    pub(super) kept: usize,
}

/// The heap being emptied.
struct Source {
    heap: usize,
    /// Its tiles still to move, and where they lie, in the tiles' order.
    tiles: Vec<(usize, usize)>,
    /// When it was closed, or a tile of it last moved.
    since: u64,
}

pub(super) struct Compactor {
    /// The first look.
    began: Option<u64>,
    /// No look before this.
    next: u64,
    /// The frame of the last move.
    frame: Option<u64>,
    /// When `given` was read, and what it was then.
    read: u64,
    given: u64,
    /// Nothing moves before this: the mirror grew.
    held: u64,
    /// Begun, and not done.
    running: bool,
    source: Option<Source>,
    /// Since the start: tiles moved, times, heaps emptied, heaps given up.
    pub(super) moved: u64,
    pub(super) batches: u64,
    pub(super) emptied: u64,
    pub(super) given_up: u64,
    /// Since the start: moves that did not happen after all ([`Compactor::undo`]).
    pub(super) undone: u64,
    /// Looks that moved nothing, by why, since the last line.
    pub(super) looks: [u64; IDLE],
}

impl Compactor {
    pub(super) const fn new() -> Compactor {
        Compactor {
            began: None,
            next: 0,
            frame: None,
            read: 0,
            given: 0,
            held: 0,
            running: false,
            source: None,
            moved: 0,
            batches: 0,
            emptied: 0,
            given_up: 0,
            undone: 0,
            looks: [0; IDLE],
        }
    }

    /// Whether it is time for a look. (Asked at every submission.)
    pub(super) fn due(&mut self, ms: u64, frame: u64) -> bool {
        let began = *self.began.get_or_insert(ms);
        ms >= began + FIRST_MS && ms >= self.next && self.frame != Some(frame)
    }

    /// A look that moved nothing.
    pub(super) fn idle(&mut self, why: Idle) {
        self.looks[why as usize] += 1;
    }

    /// The tiles to move now. Their new heap tiles are taken; the old ones are
    /// the caller's to give back, once nothing reads them any more. `buffer`:
    /// whether the caller has one for them to go through; asked before anything
    /// is chosen, and only when there is something to gain.
    pub(super) fn step<H>(&mut self, now: &Now, owner: u8, slabs: &mut Slabs<H>, tiles: &impl Tiles, buffer: impl FnOnce() -> bool) -> Vec<Move> {
        match self.look(now, owner, slabs, tiles, buffer) {
            Ok(moves) => {
                self.next = now.ms + EVERY_MS;
                self.frame = Some(now.frame);
                self.moved += moves.len() as u64;
                self.batches += 1;
                moves
            }
            Err(why) => {
                self.next = now.ms
                    + match why {
                        Idle::NoBuffer => EVERY_MS,
                        Idle::Busy if self.source.is_some() => BUSY_MS,
                        _ => LOOK_MS,
                    };
                self.idle(why);
                Vec::new()
            }
        }
    }

    /// `moves` ([`Compactor::step`]'s last) did not happen: their new heap tiles
    /// are free again, and they are still to move. Nothing more for a while
    /// ([`UNDONE_MS`]).
    pub(super) fn undo<H>(&mut self, moves: &[Move], slabs: &mut Slabs<H>, ms: u64) {
        for m in moves {
            slabs.give_back(m.to, ms);
        }
        self.moved -= moves.len() as u64;
        self.batches -= 1;
        self.undone += 1;
        self.next = ms + UNDONE_MS;
        let Some(heap) = moves.first().map(|m| m.from / slabs.per()) else {
            return;
        };
        if self.source.is_none() {
            // They were its last: it was counted as emptied.
            self.emptied -= 1;
            self.source = slabs.is_closed(heap).then_some(Source { heap, tiles: Vec::new(), since: ms });
        }
        if let Some(source) = self.source.as_mut().filter(|s| s.heap == heap) {
            source.tiles.extend(moves.iter().map(|m| (m.tile, m.from)));
            source.tiles.sort_unstable();
        }
    }

    fn look<H>(&mut self, now: &Now, owner: u8, slabs: &mut Slabs<H>, tiles: &impl Tiles, buffer: impl FnOnce() -> bool) -> Result<Vec<Move>, Idle> {
        for heap in slabs.seen(owner) {
            let late = now.ms >= heap.touched + 2 * GIVE_UP_MS;
            if heap.used == 0 {
                // Once something is in it again it rests from here on.
                slabs.rest(heap.number, now.ms);
            } else if heap.closed && late && self.source.as_ref().is_none_or(|s| s.heap != heap.number) {
                // Done with, and something is in it after all (a tile asked for
                // again before it was gone).
                slabs.open(heap.number, now.ms);
                self.given_up += 1;
            }
        }
        if self.grows(now) {
            if let Some(source) = self.source.take() {
                slabs.open(source.heap, now.ms);
            }
            return Err(Idle::Growing);
        }
        // Opened by a range that found no other free tile, or let go.
        if self.source.as_ref().is_some_and(|s| !slabs.is_closed(s.heap)) {
            self.source = None;
        }
        if let Some(source) = self.source.take_if(|s| now.ms >= s.since + GIVE_UP_MS) {
            slabs.open(source.heap, now.ms);
            self.given_up += 1;
        }
        if self.source.is_none() && !self.gains(now, owner, slabs) {
            return Err(Idle::Little);
        }
        if !buffer() {
            return Err(Idle::NoBuffer);
        }
        if self.source.is_none() {
            self.source = Some(choose(now, owner, slabs, tiles)?);
        }
        self.batch(now, owner, slabs, tiles)
    }

    /// Whether the mirror grows, or did a moment ago.
    fn grows(&mut self, now: &Now) -> bool {
        let seconds = (now.ms.saturating_sub(self.read) / 1000).max(1);
        let new = now.given.saturating_sub(self.given);
        if self.read == 0 {
            // The first look has nothing to compare with: it watches for a second.
            self.held = now.ms + 1000;
        } else if new > GROW * seconds {
            self.held = now.ms + GROW_MS;
        }
        if self.read == 0 || now.ms >= self.read + 1000 || new > GROW * seconds {
            self.read = now.ms.max(1);
            self.given = now.given;
        }
        now.ms < self.held
    }

    /// Whether there is enough to gain, to begin or to go on.
    fn gains<H>(&mut self, now: &Now, owner: u8, slabs: &Slabs<H>) -> bool {
        let per = slabs.per();
        let seen = slabs.seen(owner);
        // (A closed heap is empty, or will be in a moment.)
        let open = || seen.iter().filter(|h| !h.closed && h.used != 0);
        let (heaps, used) = (open().count(), open().map(|h| h.used).sum::<usize>());
        let empty = seen.len() - heaps;
        let (all, free) = (heaps * per, heaps * per - used);
        let gain = heaps.saturating_sub((used + SLACK).div_ceil(per));
        self.running = if self.running {
            free * 100 >= STOP_PERCENT * all && gain >= 1 && empty + gain > now.kept
        } else {
            free * 100 >= START_PERCENT * all && free >= START_TILES && gain >= FEW && empty + gain >= now.kept + FEW
        };
        self.running
    }

    /// The next tiles of the heap being emptied, and their new places.
    fn batch<H>(&mut self, now: &Now, owner: u8, slabs: &mut Slabs<H>, tiles: &impl Tiles) -> Result<Vec<Move>, Idle> {
        let per = slabs.per();
        let Some(source) = &mut self.source else {
            return Err(Idle::NoHeap);
        };
        let (mut go, mut stay) = (Vec::with_capacity(BATCH), Vec::new());
        for (tile, slot) in std::mem::take(&mut source.tiles) {
            // It left the mirror since, or lies elsewhere now.
            if !tiles.lies_in(tile, slot) {
                continue;
            }
            if go.len() == BATCH || tiles.busy(tile) {
                stay.push((tile, slot));
            } else {
                go.push((tile, slot));
            }
        }
        let seen = slabs.seen(owner);
        let mut moves = Vec::with_capacity(go.len());
        if let Some(heap) = seen.iter().find(|h| h.number == source.heap) {
            let mut to: Vec<Seen> = into(&seen, heap, per).copied().collect();
            // The fullest first.
            to.sort_unstable_by_key(|h| (std::cmp::Reverse(h.used), h.number));
            let (mut to, mut pairs) = (to.into_iter().peekable(), 0);
            while let Some(&heap) = to.peek().filter(|_| moves.len() < go.len() && pairs < PAIRS) {
                // The tiles next in line, of one window.
                let (at, window) = (moves.len(), tiles.window(go[moves.len()].0));
                let end = at + go[at..].iter().take_while(|t| tiles.window(t.0) == window).count();
                while moves.len() < end
                    && let Some((slot, n)) = slabs.take_in(heap.number, end - moves.len(), now.ms)
                {
                    for k in 0..n {
                        let (tile, from) = go[moves.len()];
                        moves.push(Move { tile, from, to: slot + k });
                    }
                }
                pairs += usize::from(moves.len() != at);
                if moves.len() < end {
                    to.next();
                }
            }
        }
        let why = match (go.is_empty(), stay.is_empty()) {
            (false, _) => Idle::NoRoom,
            (true, false) => Idle::Busy,
            (true, true) => Idle::NoHeap,
        };
        stay.extend_from_slice(&go[moves.len()..]);
        stay.sort_unstable();
        if !moves.is_empty() {
            source.since = now.ms;
        }
        if stay.is_empty() {
            // (It is empty, and open, once its last tiles' readers are done. From
            // now on it has a while for that.)
            slabs.close(source.heap, now.ms);
            self.source = None;
            self.emptied += 1;
        } else {
            source.tiles = stay;
        }
        if moves.is_empty() { Err(why) } else { Ok(moves) }
    }
}

/// The next heap to empty, closed: the emptiest of those that can be.
fn choose<H>(now: &Now, owner: u8, slabs: &mut Slabs<H>, tiles: &impl Tiles) -> Result<Source, Idle> {
    let per = slabs.per();
    let seen = slabs.seen(owner);
    // (Not the first heap, which is never let go, and not one with less than a
    // quarter to gain.)
    let may = |h: &&Seen| !h.closed && h.used != 0 && h.number != 0 && h.used <= per / 4 * 3 && now.ms >= h.touched + REST_MS;
    let mut from: Vec<Seen> = seen.iter().filter(may).copied().collect();
    if from.is_empty() {
        return Err(Idle::NoHeap);
    }
    from.sort_unstable_by_key(|h| (h.used, h.number));
    from.retain(|heap| into(&seen, heap, per).map(|h| per - h.used).sum::<usize>() >= heap.used);
    if from.is_empty() {
        return Err(Idle::NoRoom);
    }
    let held: std::collections::BTreeSet<usize> = tiles.held().into_iter().map(|slot| slot / per).collect();
    from.retain(|heap| !held.contains(&heap.number));
    // (A heap with none: all of it is on its way out already. They are few, and
    // each is a look through all tiles.)
    let mut lists = from.iter().take(LISTS).map(|h| (h.number, tiles.lying_in(h.number * per, per)));
    let (heap, tiles) = lists.find(|(_, list)| !list.is_empty()).ok_or(Idle::Busy)?;
    slabs.close(heap, now.ms);
    Ok(Source { heap, tiles, since: now.ms })
}

/// The heaps of `seen` that may get tiles of `heap`'s: open, in use, at least as
/// full, and with room for more than a tile or two (else each is a call for
/// next to nothing).
fn into<'a>(seen: &'a [Seen], heap: &'a Seen, per: usize) -> impl Iterator<Item = &'a Seen> {
    let least = (per / 32).max(1);
    seen.iter().filter(move |h| h.number != heap.number && !h.closed && h.used != 0 && h.used >= heap.used && per - h.used >= least)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::{BTreeMap, BTreeSet, VecDeque};

    const ARENA: u8 = 0;
    const POOL: u8 = 1;
    const PER: usize = 256;
    const MINUTE: u64 = 60_000;
    /// Tiles of a window here.
    const WINDOW: usize = 4096;

    /// A mirror of heaps of 16 MiB: where each tile lies, which the title
    /// writes, and the heap tiles moved out of that are not free yet.
    struct Mirror {
        slabs: Slabs<u32>,
        place: BTreeMap<usize, usize>,
        busy: BTreeSet<usize>,
        leaving: VecDeque<(u64, usize)>,
        plan: Compactor,
        given: u64,
        kept: usize,
        /// Buffers there are for moves; those in use, until when.
        buffers: usize,
        in_use: VecDeque<u64>,
        ms: u64,
        frame: u64,
        /// Every move: when, and how many tiles.
        log: Vec<(u64, usize)>,
    }

    struct Look<'a>(&'a BTreeMap<usize, usize>, &'a BTreeSet<usize>);

    impl Tiles for Look<'_> {
        fn lying_in(&self, first: usize, n: usize) -> Vec<(usize, usize)> {
            self.0.iter().map(|(&t, &s)| (t, s)).filter(|&(_, s)| (first..first + n).contains(&s)).collect()
        }
        fn lies_in(&self, tile: usize, slot: usize) -> bool {
            self.0.get(&tile) == Some(&slot)
        }
        fn busy(&self, tile: usize) -> bool {
            self.1.contains(&tile)
        }
        fn held(&self) -> Vec<usize> {
            self.1.iter().filter_map(|tile| self.0.get(tile).copied()).collect()
        }
        fn window(&self, tile: usize) -> usize {
            tile / WINDOW
        }
    }

    /// A number that looks picked at random, the same at every run.
    fn rolled(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    impl Mirror {
        fn new(heaps: usize) -> Mirror {
            let mut slabs = Slabs::new(PER);
            for i in 0..heaps {
                slabs.add(ARENA, i as u32, 0);
            }
            let mut m = Mirror {
                slabs,
                place: BTreeMap::new(),
                busy: BTreeSet::new(),
                leaving: VecDeque::new(),
                plan: Compactor::new(),
                given: 0,
                kept: 0,
                buffers: 99,
                in_use: VecDeque::new(),
                ms: 1_000,
                frame: 0,
                log: Vec::new(),
            };
            m.give(0, heaps * PER);
            m
        }

        fn give(&mut self, first: usize, n: usize) {
            let mut at = first;
            while at < first + n {
                let (slot, got) = match self.slabs.take(ARENA, first + n - at) {
                    Some(taken) => taken,
                    None => {
                        self.slabs.add(ARENA, 99, self.ms);
                        continue;
                    }
                };
                for k in 0..got {
                    assert!(self.place.insert(at + k, slot + k).is_none());
                }
                at += got;
            }
            self.given += n as u64;
        }

        fn release(&mut self, tile: usize) {
            if let Some(slot) = self.place.remove(&tile) {
                self.slabs.give_back(slot, self.ms);
            }
        }

        /// Of every 100 tiles, `percent` leave, spread all over.
        fn thin(&mut self, percent: u64, seed: u64) {
            let mut seed = seed;
            for tile in self.place.keys().copied().collect::<Vec<_>>() {
                if rolled(&mut seed) % 100 < percent {
                    self.release(tile);
                }
            }
        }

        /// A frame of 16 ms: a look, and the move checked as the mirror would do it.
        fn frame(&mut self) -> Vec<Move> {
            self.ms += 16;
            self.frame += 1;
            // Moved out of 200 ms ago: the last reader is done.
            while self.leaving.front().is_some_and(|&(at, _)| at + 200 <= self.ms) {
                if let Some((_, slot)) = self.leaving.pop_front() {
                    self.slabs.give_back(slot, self.ms);
                }
            }
            if !self.plan.due(self.ms, self.frame) {
                return Vec::new();
            }
            while self.in_use.front().is_some_and(|&until| until <= self.ms) {
                self.in_use.pop_front();
            }
            let before = self.slabs.seen(ARENA);
            let now = Now { ms: self.ms, frame: self.frame, given: self.given, kept: self.kept };
            let free = self.in_use.len() < self.buffers;
            let moves = self.plan.step(&now, ARENA, &mut self.slabs, &Look(&self.place, &self.busy), || free);
            assert!(moves.len() <= BATCH);
            assert!(moves.is_empty() || free, "only with a buffer");
            if !moves.is_empty() {
                self.in_use.push_back(self.ms + 200);
            }
            let mut pairs = BTreeSet::new();
            for m in &moves {
                assert!(!self.busy.contains(&m.tile), "the title writes it");
                assert_eq!(self.place.insert(m.tile, m.to), Some(m.from));
                let used = |slot: usize| before.iter().find(|h| h.number == slot / PER).map(|h| h.used).unwrap();
                assert_ne!(m.from / PER, 0, "the first heap is never emptied");
                assert!(used(m.to) >= used(m.from), "never to an emptier heap");
                assert!(used(m.to) != 0, "never to an empty one");
                pairs.insert((m.tile / WINDOW, m.to / PER));
                self.leaving.push_back((self.ms, m.from));
            }
            assert!(pairs.len() <= PAIRS, "few calls");
            let places: BTreeSet<usize> = self.place.values().copied().collect();
            assert_eq!(places.len(), self.place.len(), "no two tiles in one place");
            assert!(self.leaving.iter().all(|(_, slot)| !places.contains(slot)), "nothing in a place that is still read");
            if !moves.is_empty() {
                self.log.push((self.ms, moves.len()));
            }
            moves
        }

        fn run(&mut self, ms: u64) -> usize {
            let end = self.ms + ms;
            let mut moved = 0;
            while self.ms < end {
                moved += self.frame().len();
            }
            moved
        }

        /// Empty heaps.
        fn empty(&self) -> usize {
            self.slabs.counts(ARENA).2
        }
    }

    /// The measured case: 118 heaps, 37 in 100 free and spread all over.
    #[test]
    fn scattered_tiles_end_up_in_few_heaps_and_then_it_is_quiet() {
        let mut m = Mirror::new(118);
        m.thin(37, 0x1234_5678_9abc_def1);
        let held = m.place.len();
        assert_eq!(m.empty(), 0);
        assert_eq!(m.run(MINUTE - 100), 0, "not in the first minute");
        let moved = m.run(5 * MINUTE);
        assert_eq!(m.place.len(), held, "no tile is lost");
        assert!(m.leaving.is_empty());
        // 118 heaps hold what 74 could, and 4 stay for new ranges.
        let least = (held + SLACK).div_ceil(PER);
        assert!(m.empty() >= 20, "{} empty", m.empty());
        assert!(118 - m.empty() >= least);
        assert_eq!(m.empty() as u64, m.plan.emptied);
        assert_eq!((moved as u64, m.log.len() as u64), (m.plan.moved, m.plan.batches));
        assert_eq!(m.plan.given_up, 0);
        // Each tile moved about once at the most, and from here on none does.
        assert!(moved <= held, "{moved} moves for {held} tiles");
        assert_eq!(m.run(10 * MINUTE), 0);
        // All of them can go back.
        let numbers = m.slabs.empties(ARENA, m.ms, 1_000, 0, 999);
        assert_eq!(numbers.len(), m.empty());
        assert!(numbers.iter().all(|&n| m.slabs.was_emptied(n) && !m.slabs.is_closed(n) && n != 0));
    }

    #[test]
    fn it_ends_however_the_tiles_lie() {
        for (seed, percent) in [(3u64, 26), (7, 40), (11, 60), (19, 80), (23, 97)] {
            let mut m = Mirror::new(60);
            m.thin(percent, 0x9e37_79b9_7f4a_7c15u64.wrapping_mul(seed));
            let held = m.place.len();
            m.run(6 * MINUTE);
            let before = m.plan.moved;
            assert_eq!(m.run(5 * MINUTE), 0, "{percent}");
            assert!(before <= 2 * held as u64, "{percent}: {before} moves for {held} tiles");
            assert_eq!(m.place.len(), held);
            // (The emptier it was, the more there is to gain.)
            assert!(m.empty() >= 60 * (percent as usize).saturating_sub(26) / 200, "{percent}: {}", m.empty());
        }
    }

    #[test]
    fn it_keeps_to_its_budgets() {
        let mut m = Mirror::new(118);
        m.thin(45, 77);
        m.run(3 * MINUTE);
        assert!(m.log.len() > 100);
        assert!(m.log[0].0 >= 1_000 + MINUTE);
        for (i, &(at, n)) in m.log.iter().enumerate() {
            assert!(n <= BATCH, "4 MiB at once");
            let second: usize = m.log[i..].iter().take_while(|&&(t, _)| t < at + 1000).map(|&(_, n)| n).sum();
            assert!(second * (64 << 10) <= 64 << 20, "64 MiB a second: {second} tiles");
        }
        assert!(m.log.windows(2).all(|w| w[1].0 - w[0].0 >= EVERY_MS));
        // Once a frame at the most, however long the frame is.
        let mut m = Mirror::new(118);
        m.thin(45, 77);
        m.ms += 2 * MINUTE;
        assert!(!m.plan.due(1_000, 1));
        assert!(m.plan.due(m.ms, 1));
        let now = |ms: u64| Now { ms, frame: 1, given: m.given, kept: 0 };
        let first = m.plan.step(&now(m.ms), ARENA, &mut m.slabs, &Look(&m.place, &m.busy), || true);
        assert!(first.is_empty(), "it watches for a second first");
        m.ms += 1_000;
        assert!(m.plan.due(m.ms, 1));
        assert!(!m.plan.step(&now(m.ms), ARENA, &mut m.slabs, &Look(&m.place, &m.busy), || true).is_empty());
        assert!(!m.plan.due(m.ms + 5_000, 1), "the same frame");
        assert!(m.plan.due(m.ms + 5_000, 2));
        assert!(!m.plan.due(m.ms + EVERY_MS - 1, 2));
    }

    #[test]
    fn it_begins_only_with_much_to_gain() {
        // A fifth free: no. 120 MiB free of 480: no.
        for (heaps, percent) in [(118, 20), (30, 24)] {
            let mut m = Mirror::new(heaps);
            m.thin(percent, 5);
            assert_eq!(m.run(3 * MINUTE), 0, "{heaps} heaps, {percent} in 100 free");
            assert!(m.plan.looks[Idle::Little as usize] > 100);
        }
        // Much is free, and the heaps it could empty would only stay ready.
        let mut m = Mirror::new(60);
        m.thin(37, 5);
        m.kept = 30;
        assert_eq!(m.run(3 * MINUTE), 0);
        m.kept = 4;
        assert!(m.run(MINUTE) > 0);
        assert!(m.empty() > 4);
        // Empty heaps are no reason to begin: they go on their own.
        let mut m = Mirror::new(60);
        for tile in 10 * PER..40 * PER {
            m.release(tile);
        }
        assert_eq!(m.run(3 * MINUTE), 0);
        assert_eq!(m.empty(), 30);
    }

    #[test]
    fn what_the_title_writes_does_not_move() {
        let mut m = Mirror::new(60);
        m.thin(40, 99);
        // Every heap but the even ones has a tile written all the time.
        for (&tile, &slot) in &m.place {
            if slot / PER % 2 == 1 && slot % PER < 40 {
                m.busy.insert(tile);
            }
        }
        // ([`Mirror::frame`] checks every move.)
        m.run(3 * MINUTE);
        assert!(m.plan.moved > 0);
        for (&tile, &slot) in &m.place {
            if m.busy.contains(&tile) {
                assert_eq!(slot / PER % 2, 1, "where it was");
            }
        }
        // All of them have one: nothing moves, and it is said why.
        let mut m = Mirror::new(60);
        m.thin(40, 99);
        m.busy = m.place.iter().filter(|(_, slot)| *slot % PER < 40).map(|(&tile, _)| tile).collect();
        assert_eq!(m.run(2 * MINUTE), 0);
        assert!(m.plan.looks[Idle::Busy as usize] > 50);
    }

    /// Tiles of the heap being emptied that the title begins to write stay;
    /// the heap is given up, and left alone for a while.
    #[test]
    fn a_heap_that_does_not_become_empty_is_given_up() {
        let mut m = Mirror::new(60);
        m.thin(40, 41);
        m.run(MINUTE - 100);
        let first = (0..600).find_map(|_| m.frame().first().copied()).unwrap();
        let heap = first.from / PER;
        assert!(m.slabs.is_closed(heap));
        let rest: BTreeSet<usize> = m.place.iter().filter(|(_, slot)| *slot / PER == heap).map(|(&tile, _)| tile).collect();
        assert!(!rest.is_empty());
        m.busy = rest.clone();
        m.run(GIVE_UP_MS + 1_000);
        assert_eq!(m.plan.given_up, 1);
        assert!(rest.iter().all(|tile| m.place[tile] / PER == heap), "they are where they were");
        assert!(!m.slabs.is_closed(heap));
        // It goes on with others, and comes back to it when it may.
        m.run(5_000);
        assert!(!m.slabs.is_closed(heap));
        m.busy.clear();
        m.run(3 * MINUTE);
        assert!(m.empty() > 10);
    }

    /// A heap that got another's tiles is not emptied in the next 30 s.
    #[test]
    fn a_heap_moved_into_rests() {
        let mut m = Mirror::new(118);
        m.thin(50, 8);
        let mut into: BTreeMap<usize, u64> = BTreeMap::new();
        for _ in 0..20_000 {
            for mv in m.frame() {
                if let Some(&at) = into.get(&(mv.from / PER)) {
                    assert!(m.ms >= at + REST_MS);
                }
                into.insert(mv.to / PER, m.ms);
            }
        }
        assert!(m.plan.moved > 0);
    }

    #[test]
    fn nothing_moves_while_the_mirror_grows() {
        let mut m = Mirror::new(118);
        m.thin(45, 21);
        m.run(MINUTE + 3_000);
        assert!(m.plan.moved > 0);
        let closed: Vec<usize> = m.slabs.seen(ARENA).iter().filter(|h| h.closed).map(|h| h.number).collect();
        assert!(!closed.is_empty());
        // A second of 40 MiB of new tiles, then nothing for 5 s.
        let before = m.plan.moved;
        let next = m.place.keys().next_back().map_or(0, |t| t + 1);
        m.give(next, 640);
        let still = m.run(GROW_MS);
        assert!(still <= BATCH, "{still}");
        assert!(m.plan.source.is_none(), "what it was emptying is open again");
        m.run(5_000);
        assert!(m.plan.moved > before + still as u64, "and it goes on");
        // 10 tiles a frame, 600 a second: never.
        let mut m = Mirror::new(118);
        m.thin(45, 21);
        let mut next = 118 * PER;
        for _ in 0..8_000 {
            m.give(next, 10);
            for tile in next.saturating_sub(40)..next.saturating_sub(30) {
                m.release(tile);
            }
            next += 10;
            assert!(m.frame().is_empty());
        }
        assert!(m.plan.looks[Idle::Growing as usize] > 0);
    }

    /// What is asked for goes before what is being emptied: no new heap is made
    /// while the closed ones have room.
    #[test]
    fn a_range_that_needs_the_room_opens_the_heap() {
        let mut m = Mirror::new(118);
        m.thin(40, 33);
        m.run(3 * MINUTE);
        let (heaps, free, empty) = m.slabs.counts(ARENA);
        assert!(empty > 10);
        let next = m.place.keys().next_back().map_or(0, |t| t + 1);
        m.give(next, free);
        assert_eq!(m.slabs.counts(ARENA), (heaps, 0, 0), "all of them used again");
        assert!(m.slabs.seen(ARENA).iter().all(|h| !h.closed));
        assert_eq!(m.run(MINUTE), 0);
    }

    /// Tiles that leave or come while their heap is being emptied are left out,
    /// and the heap is not closed for good.
    #[test]
    fn tiles_come_and_go_meanwhile() {
        let mut m = Mirror::new(80);
        m.thin(45, 61);
        let mut seed = 5;
        let mut next = 80 * PER;
        for k in 0..20_000 {
            // (About 100 tiles a second each way, as measured over a run.)
            if k % 2 == 0 {
                m.give(next, 3);
                next += 3;
                for _ in 0..3 {
                    let pick = rolled(&mut seed) as usize % next;
                    if let Some(tile) = m.place.range(pick..).next().map(|(&t, _)| t) {
                        m.release(tile);
                    }
                }
            }
            m.frame();
        }
        assert!(m.plan.emptied > 10, "{}", m.plan.emptied);
        let used: usize = m.slabs.seen(ARENA).iter().map(|h| h.used).sum();
        assert_eq!(used, m.place.len() + m.leaving.len());
        assert!(m.slabs.seen(ARENA).iter().all(|h| !h.closed || m.ms < h.touched + 3 * GIVE_UP_MS));
        // With this coming and going it moves a few MiB a second at the most.
        assert!(m.plan.moved < 20_000, "{}", m.plan.moved);
    }

    #[test]
    fn a_move_that_did_not_happen_is_undone() {
        let mut m = Mirror::new(60);
        m.thin(40, 13);
        m.ms += 2 * MINUTE;
        assert!(!m.plan.due(1_000, 1) && m.plan.due(m.ms, 1));
        let free = m.slabs.counts(ARENA).1;
        let now = Now { ms: m.ms, frame: 1, given: m.given, kept: 0 };
        assert!(m.plan.step(&now, ARENA, &mut m.slabs, &Look(&m.place, &m.busy), || true).is_empty(), "it watches first");
        m.ms += 1_000;
        assert!(m.plan.due(m.ms, 2));
        let now = Now { ms: m.ms, frame: 2, given: m.given, kept: 0 };
        let moves = m.plan.step(&now, ARENA, &mut m.slabs, &Look(&m.place, &m.busy), || true);
        assert_eq!((moves.len(), m.slabs.counts(ARENA).1), (BATCH, free - BATCH));
        m.plan.undo(&moves, &mut m.slabs, m.ms);
        assert_eq!(m.slabs.counts(ARENA).1, free);
        assert_eq!((m.plan.moved, m.plan.batches, m.plan.undone), (0, 0, 1));
        // Its heap is not closed for good, and the rest goes on.
        m.run(3 * MINUTE);
        assert!(m.empty() > 5);
        assert!(m.slabs.seen(ARENA).iter().all(|h| !h.closed));
    }

    /// Moves that fail again and again: one heap is closed at the most, none
    /// counts as emptied, the tries are seconds apart, and when it works again the
    /// heap is emptied whole.
    #[test]
    fn moves_that_fail_again_and_again_close_one_heap() {
        // (The second: a heap is one move, and each one that fails was its last.)
        for percent in [40, 92] {
            let mut m = Mirror::new(60);
            m.thin(percent, 13);
            let held = m.place.len();
            let free = m.slabs.counts(ARENA).1;
            m.run(MINUTE);
            let (mut failed, mut last, mut heaps) = (0, 0, BTreeSet::new());
            while failed < 200 {
                m.ms += 16;
                m.frame += 1;
                if !m.plan.due(m.ms, m.frame) {
                    continue;
                }
                let now = Now { ms: m.ms, frame: m.frame, given: m.given, kept: 0 };
                let moves = m.plan.step(&now, ARENA, &mut m.slabs, &Look(&m.place, &m.busy), || true);
                let closed = m.slabs.seen(ARENA).iter().filter(|h| h.closed).count();
                assert!(closed <= 1, "{closed} heaps closed after {failed} failures");
                if moves.is_empty() {
                    continue;
                }
                assert!(failed == 0 || m.ms >= last + 1_000, "two tries {} ms apart", m.ms - last);
                heaps.insert(moves[0].from / PER);
                m.plan.undo(&moves, &mut m.slabs, m.ms);
                (failed, last) = (failed + 1, m.ms);
                assert_eq!((m.plan.emptied, m.plan.moved, m.plan.batches), (0, 0, 0));
                assert_eq!(m.slabs.counts(ARENA).1, free, "no place stays taken");
                let source = m.plan.source.as_ref().unwrap();
                let left = m.place.values().filter(|&&slot| slot / PER == source.heap).count();
                assert_eq!(source.tiles.len(), left, "all its tiles are still to move");
            }
            assert_eq!((m.plan.undone, heaps.len()), (200, 1));
            m.run(3 * MINUTE);
            assert!(m.empty() > 5);
            assert_eq!(m.empty() as u64, m.plan.emptied);
            assert_eq!(m.place.len(), held);
        }
    }

    /// Without a buffer nothing is chosen and no heap is closed; with few of them
    /// it goes slower.
    #[test]
    fn no_buffer_no_move() {
        let mut m = Mirror::new(60);
        m.thin(40, 13);
        m.buffers = 0;
        assert_eq!(m.run(3 * MINUTE), 0);
        assert!(m.slabs.seen(ARENA).iter().all(|h| !h.closed));
        assert!(m.plan.looks[Idle::NoBuffer as usize] > 100);
        m.buffers = 1;
        assert!(m.run(MINUTE) > 0);
        assert!(m.empty() > 5);
        // It is not asked for with nothing to gain.
        let mut m = Mirror::new(60);
        m.thin(10, 13);
        m.ms += 2 * MINUTE;
        let asked = Cell::new(0);
        for _ in 0..600 {
            m.ms += 16;
            m.frame += 1;
            if m.plan.due(m.ms, m.frame) {
                let now = Now { ms: m.ms, frame: m.frame, given: m.given, kept: 0 };
                let look = Look(&m.place, &m.busy);
                m.plan.step(&now, ARENA, &mut m.slabs, &look, || {
                    asked.set(asked.get() + 1);
                    true
                });
            }
        }
        assert_eq!(asked.get(), 0);
    }

    /// Tiles the title writes all the time, spread evenly over all heaps: what
    /// has none is emptied, however many emptier heaps have some.
    #[test]
    fn busy_tiles_all_over_leave_heaps_to_empty() {
        for (busy, least) in [(150, 20), (200, 15), (300, 6)] {
            let mut m = Mirror::new(130);
            m.thin(37, 0x1234_5678_9abc_def1);
            let tiles: Vec<usize> = m.place.keys().copied().collect();
            let mut seed = 0x9e37_79b9_7f4a_7c15;
            while m.busy.len() < busy {
                m.busy.insert(tiles[rolled(&mut seed) as usize % tiles.len()]);
            }
            m.run(10 * MINUTE);
            assert!(m.plan.emptied >= least, "{busy} busy tiles: {} heaps emptied", m.plan.emptied);
            assert_eq!(m.plan.given_up, 0);
        }
    }

    /// A tile in three of four submissions: its heap is begun, and the tile moves
    /// with one that does not send it.
    #[test]
    fn a_tile_written_now_and_then_moves_in_between() {
        let mut m = Mirror::new(60);
        m.thin(40, 99);
        // Two tiles of every heap, by when they are sent.
        let some: Vec<usize> = m.place.iter().filter(|(_, slot)| *slot % PER < 4).map(|(&tile, _)| tile).collect();
        let mut seed = 77;
        let mut emptied = 0;
        for _ in 0..30_000 {
            let quiet = rolled(&mut seed).is_multiple_of(4);
            m.busy = if quiet { BTreeSet::new() } else { some.iter().copied().collect() };
            // ([`Mirror::frame`] checks that no busy one moves.)
            m.frame();
            emptied = m.plan.emptied;
        }
        assert!(emptied > 5, "{emptied}");
        assert_eq!(m.plan.given_up, 0);
    }

    /// Tiles of a heap in many windows: a move takes few mapping calls, and the
    /// heap is emptied in more moves.
    #[test]
    fn a_heap_in_many_windows_is_emptied_in_more_moves() {
        let mut m = Mirror::new(60);
        m.thin(40, 99);
        // The tiles anew: next to each other in a heap, each in another window.
        let slots: Vec<usize> = m.place.values().copied().collect();
        m.place = slots.iter().enumerate().map(|(i, &slot)| (i % 12 * WINDOW + i / 12, slot)).collect();
        m.run(MINUTE + 2_000);
        // ([`Mirror::frame`] checks the calls.)
        let moves = m.plan.batches;
        assert!(moves > 3 && m.plan.moved / moves >= 24, "{} tiles in {moves} moves", m.plan.moved);
        m.run(3 * MINUTE);
        assert!(m.empty() > 5, "{}", m.empty());
        assert_eq!(m.plan.given_up, 0);
    }

    /// An empty heap that is taken from again is left alone for a while.
    #[test]
    fn a_heap_used_again_rests() {
        let mut m = Mirror::new(118);
        m.thin(40, 33);
        m.run(3 * MINUTE);
        assert!(m.empty() > 10);
        assert_eq!(m.plan.source.as_ref().map(|s| s.heap), None);
        // A long range finds an emptied heap, whole, though others have holes.
        let next = m.place.keys().next_back().map_or(0, |t| t + 1);
        m.give(next, 200);
        let heaps: BTreeSet<usize> = (next..next + 200).map(|tile| m.place[&tile] / PER).collect();
        assert_eq!(heaps.len(), 1, "in one heap");
        let heap = *heaps.first().unwrap();
        let count = |m: &Mirror| m.place.values().filter(|&&slot| slot / PER == heap).count();
        for tile in next + 20..next + 200 {
            m.release(tile);
        }
        // Much is to be gained again, and this is the emptiest.
        m.thin(50, 35);
        let before = count(&m);
        assert!(before > 0);
        let began = m.ms;
        m.run(REST_MS - 1_000);
        assert_eq!(count(&m), before, "after {} ms", m.ms - began);
        // Later it is emptied as any other. (Much to gain once more, as the rest
        // was done without it.)
        m.thin(50, 36);
        assert_ne!(count(&m), 0);
        m.run(MINUTE);
        assert_eq!(count(&m), 0);
    }

    #[test]
    fn the_pools_heaps_are_left_alone() {
        let mut m = Mirror::new(60);
        m.thin(40, 3);
        let pool = 60 * PER;
        m.slabs.add(POOL, 7, 0);
        m.slabs.add(POOL, 8, 0);
        assert_eq!(m.slabs.take(POOL, 20), Some((pool, 20)));
        for _ in 0..10_000 {
            assert!(m.frame().iter().all(|mv| mv.from < pool && mv.to < pool));
        }
        assert!(m.empty() > 5);
        assert_eq!(m.slabs.counts(POOL), (2, 2 * PER - 20, 1));
    }
}
