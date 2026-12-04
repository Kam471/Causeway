//! Which of the arena mirror's heap tiles are free, heap by heap, so that a
//! heap with nothing in it can go back to the system (`super::mirror`).
//!
//! Before, free heap tiles were one list over all heaps, taken from its start.
//! New tiles filled the holes in every heap, so none was ever empty, and no
//! heap was ever let go: at 18:03 of the player's session of 2026-12-03 13,892
//! heap tiles (868 MB of the card's memory) held nothing.
//!
//! Now:
//! - A new range goes to the fullest heap with room for all of it
//!   ([`Slabs::take`]), so the emptier heaps drain. If none has, the longest row
//!   of free tiles there is takes the first part: each part is a call on the
//!   submitting thread.
//! - The arena and the pool have heaps of their own. The pool's tiles are never
//!   released, and one of them would keep a whole heap of the arena's.
//! - A heap that has been empty for a while is named ([`Slabs::empties`]) and
//!   taken out ([`Slabs::let_go`]). Its number may be used again later.
//! - A heap being emptied (`super::compact`, off by default) is closed
//!   ([`Slabs::close`]): a new range goes there only when no other heap has a
//!   free tile, and then it is open again. It is also open again once it is
//!   empty: a long range finds it there, as any other empty heap.
//!
//! Nothing here talks to the device (`H` is the heap, whatever it is), and
//! nothing here waits for the card: the caller does both.

/// The most tiles a heap may have.
pub(super) const MOST: usize = 1024;

/// The heaps. A heap tile is named by one number: its heap's number times the
/// tiles of a heap, plus its place in the heap.
pub(super) struct Slabs<H> {
    slabs: Vec<Slab<H>>,
    /// Tiles of a heap: a multiple of 64, [`MOST`] at the most.
    per: usize,
}

struct Slab<H> {
    /// `None`: it was let go, and the number is free.
    heap: Option<H>,
    owner: u8,
    /// A bit per tile: free.
    free: [u64; MOST / 64],
    /// How many bits are set.
    left: usize,
    /// When it last became empty (milliseconds); it counts only while it is.
    since: u64,
    /// Being emptied by the compaction ([`Slabs::close`]).
    closed: bool,
    /// Emptied by it, and nothing taken from it since.
    emptied: bool,
    /// When it was made, closed or opened, was last seen empty
    /// ([`Slabs::rest`]), or last got a tile of another heap's
    /// ([`Slabs::take_in`]): the compaction leaves it alone for a while.
    touched: u64,
}

/// A heap as the compaction sees it ([`Slabs::seen`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    pub(super) number: usize,
    /// Tiles of it in use.
    pub(super) used: usize,
    pub(super) closed: bool,
    pub(super) touched: u64,
}

impl<H> Slab<H> {
    /// The first run of free tiles at or behind `at`: its first tile and length.
    fn run_at(&self, per: usize, mut at: usize) -> Option<(usize, usize)> {
        while at < per {
            let word = self.free[at / 64] >> (at % 64);
            if word == 0 {
                at = (at / 64 + 1) * 64;
                continue;
            }
            at += word.trailing_zeros() as usize;
            let from = at;
            while at < per {
                let room = 64 - at % 64;
                let ones = ((self.free[at / 64] >> (at % 64)).trailing_ones() as usize).min(room);
                at += ones;
                if ones < room {
                    break;
                }
            }
            return Some((from, at - from));
        }
        None
    }

    /// The first run of `want` free tiles, or else the longest there is (its
    /// first tile and its length, never over `want`).
    fn run(&self, per: usize, want: usize) -> Option<(usize, usize)> {
        let (mut best, mut at) = (None::<(usize, usize)>, 0);
        while let Some((from, n)) = self.run_at(per, at) {
            if n >= want {
                return Some((from, want));
            }
            if best.is_none_or(|(_, longest)| n > longest) {
                best = Some((from, n));
            }
            at = from + n;
        }
        best
    }
}

impl<H> Slabs<H> {
    /// None yet, of `per` tiles each.
    pub(super) fn new(per: usize) -> Slabs<H> {
        debug_assert!(per != 0 && per <= MOST && per.is_multiple_of(64));
        Slabs { slabs: Vec::new(), per }
    }

    /// Tiles of a heap.
    pub(super) fn per(&self) -> usize {
        self.per
    }

    /// Up to `most` free heap tiles next to each other, all in one heap of
    /// `owner`'s, taken: the first and how many. The fullest heap that has them
    /// all in a row; if none has, the longest row there is, of the fullest heap
    /// with one so long. `None`: no heap of its has a free tile.
    ///
    /// Closed heaps come last, and one that is taken from is open again: what is
    /// asked for goes before what is being emptied.
    pub(super) fn take(&mut self, owner: u8, most: usize) -> Option<(usize, usize)> {
        let want = most.clamp(1, self.per);
        let (number, from, n) = match self.pick(owner, want, false) {
            Some(found) => found,
            None => {
                let found = self.pick(owner, want, true)?;
                self.slabs[found.0].closed = false;
                found
            }
        };
        self.mark_taken(number, from, n);
        Some((number * self.per + from, n))
    }

    /// Where [`Slabs::take`] takes `want` tiles from, among the closed heaps or
    /// the others: the heap's number, the first tile and how many.
    fn pick(&self, owner: u8, want: usize, closed: bool) -> Option<(usize, usize, usize)> {
        // (Tiles left, the heap's number, the run): the fewest left so far.
        let mut whole: Option<(usize, usize, usize)> = None;
        let of_owner = |slab: &Slab<H>| slab.heap.is_some() && slab.owner == owner && slab.left != 0 && slab.closed == closed;
        for (number, slab) in self.slabs.iter().enumerate().filter(|(_, slab)| of_owner(slab)) {
            if slab.left >= want
                && whole.is_none_or(|(left, ..)| slab.left < left)
                && let Some((from, n)) = slab.run(self.per, want)
                && n == want
            {
                whole = Some((slab.left, number, from));
            }
        }
        match whole {
            Some((_, number, from)) => Some((number, from, want)),
            None => {
                let runs = self.slabs.iter().enumerate().filter(|(_, slab)| of_owner(slab));
                let runs = runs.filter_map(|(number, slab)| Some((slab.left, number, slab.run(self.per, want)?)));
                let (_, number, (from, n)) = runs.min_by_key(|&(left, number, (_, n))| (std::cmp::Reverse(n), left, number))?;
                Some((number, from, n))
            }
        }
    }

    /// The free tiles `[from, from + n)` of heap `number` are in use.
    fn mark_taken(&mut self, number: usize, from: usize, n: usize) {
        let slab = &mut self.slabs[number];
        for tile in from..from + n {
            slab.free[tile / 64] &= !(1 << (tile % 64));
        }
        slab.left -= n;
        slab.emptied = false;
    }

    /// Up to `most` free heap tiles next to each other in heap `number`, taken
    /// at `now` for tiles of another heap's (`super::compact`).
    pub(super) fn take_in(&mut self, number: usize, most: usize, now: u64) -> Option<(usize, usize)> {
        let slab = self.slabs.get(number).filter(|s| s.heap.is_some() && s.left != 0)?;
        let (from, n) = slab.run(self.per, most.clamp(1, self.per))?;
        self.mark_taken(number, from, n);
        self.slabs[number].touched = now;
        Some((number * self.per + from, n))
    }

    /// `owner`'s heaps.
    pub(super) fn seen(&self, owner: u8) -> Vec<Seen> {
        let heaps = self.slabs.iter().enumerate().filter(|(_, s)| s.heap.is_some() && s.owner == owner);
        heaps.map(|(number, s)| Seen { number, used: self.per - s.left, closed: s.closed, touched: s.touched }).collect()
    }

    /// Heap `number` is being emptied, from `now` on.
    pub(super) fn close(&mut self, number: usize, now: u64) {
        self.set_closed(number, true, now);
    }

    /// Heap `number` is as any other again, from `now` on.
    pub(super) fn open(&mut self, number: usize, now: u64) {
        self.set_closed(number, false, now);
    }

    fn set_closed(&mut self, number: usize, closed: bool, now: u64) {
        if let Some(slab) = self.slabs.get_mut(number).filter(|s| s.heap.is_some()) {
            slab.closed = closed;
            slab.touched = now;
        }
    }

    /// Whether heap `number` is closed ([`Slabs::close`]).
    pub(super) fn is_closed(&self, number: usize) -> bool {
        self.slabs.get(number).is_some_and(|s| s.heap.is_some() && s.closed)
    }

    /// Heap `number` is left alone by the compaction, from `now` on.
    pub(super) fn rest(&mut self, number: usize, now: u64) {
        if let Some(slab) = self.slabs.get_mut(number) {
            slab.touched = now;
        }
    }

    /// Whether heap `number` became empty while closed, and is so still.
    pub(super) fn was_emptied(&self, number: usize) -> bool {
        self.slabs.get(number).is_some_and(|s| s.heap.is_some() && s.emptied)
    }

    /// A new heap of `owner`'s, all its tiles free, made at `now`.
    pub(super) fn add(&mut self, owner: u8, heap: H, now: u64) {
        let mut free = [0u64; MOST / 64];
        free[..self.per / 64].fill(u64::MAX);
        let slab = Slab { heap: Some(heap), owner, free, left: self.per, since: now, closed: false, emptied: false, touched: now };
        match self.slabs.iter().position(|s| s.heap.is_none()) {
            Some(number) => self.slabs[number] = slab,
            None => self.slabs.push(slab),
        }
    }

    /// Heap tile `slot` is free again, at `now`.
    pub(super) fn give_back(&mut self, slot: usize, now: u64) {
        let (number, tile) = (slot / self.per, slot % self.per);
        let Some(slab) = self.slabs.get_mut(number).filter(|s| s.heap.is_some()) else {
            return;
        };
        let bit = 1u64 << (tile % 64);
        if slab.free[tile / 64] & bit != 0 {
            return;
        }
        slab.free[tile / 64] |= bit;
        slab.left += 1;
        if slab.left == self.per {
            slab.since = now;
            // (Nothing is left to empty.)
            slab.emptied = std::mem::take(&mut slab.closed);
        }
    }

    /// The heap that holds heap tile `slot`, and the tile's place in it.
    pub(super) fn heap_of(&self, slot: usize) -> Option<(&H, usize)> {
        Some((self.slabs.get(slot / self.per)?.heap.as_ref()?, slot % self.per))
    }

    /// The first heap: it is never let go ([`Slabs::empties`]), so that what
    /// only wants some heap to hold has one that takes no memory for it.
    pub(super) fn first(&self) -> Option<&H> {
        self.slabs.first()?.heap.as_ref()
    }

    /// The numbers of `owner`'s heaps that may go at `now`: empty for `wait`
    /// milliseconds, the longest empty first, `most` at the most. `spare` empty
    /// ones stay (those emptied last), and the first heap always does.
    pub(super) fn empties(&self, owner: u8, now: u64, wait: u64, spare: usize, most: usize) -> Vec<usize> {
        let mut empty: Vec<(u64, usize)> = self
            .slabs
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, s)| s.heap.is_some() && s.owner == owner && s.left == self.per)
            .map(|(number, s)| (s.since, number))
            .collect();
        empty.sort_unstable();
        empty.truncate(empty.len().saturating_sub(spare));
        empty.into_iter().filter(|&(since, _)| now.saturating_sub(since) >= wait).map(|(_, number)| number).take(most).collect()
    }

    /// Takes heap `number` out, if it is empty; its number is free then.
    pub(super) fn let_go(&mut self, number: usize) -> Option<H> {
        let per = self.per;
        let slab = self.slabs.get_mut(number).filter(|s| s.left == per)?;
        let heap = slab.heap.take()?;
        slab.left = 0;
        slab.free = [0; MOST / 64];
        slab.closed = false;
        slab.emptied = false;
        Some(heap)
    }

    /// `owner`'s heaps, their free tiles, and how many of the heaps are empty.
    pub(super) fn counts(&self, owner: u8) -> (usize, usize, usize) {
        let mut out = (0, 0, 0);
        for slab in self.slabs.iter().filter(|s| s.heap.is_some() && s.owner == owner) {
            out.0 += 1;
            out.1 += slab.left;
            out.2 += usize::from(slab.left == self.per);
        }
        out
    }
}

/// Whether `need` more tiles would take a new heap with the mirror past its
/// `floor` (tiles): `free` of the `held` tiles of its heaps are free. Asked
/// only while the card is over its budget line.
pub(super) fn past_floor(need: usize, free: usize, held: usize, floor: usize) -> bool {
    need > free && held + (need - free) > floor
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARENA: u8 = 0;
    const POOL: u8 = 1;

    fn made(n: usize) -> Slabs<u32> {
        let mut s = Slabs::new(64);
        for i in 0..n {
            s.add(ARENA, i as u32, 0);
        }
        s
    }

    #[test]
    fn tiles_come_in_a_row_and_from_one_heap() {
        let mut s = made(1);
        assert_eq!(s.take(ARENA, 10), Some((0, 10)));
        assert_eq!(s.take(ARENA, 1), Some((10, 1)));
        assert_eq!(s.take(ARENA, 500), Some((11, 53)), "as far as the heap goes");
        assert_eq!(s.take(ARENA, 1), None);
        s.add(ARENA, 9, 0);
        assert_eq!(s.take(ARENA, 500), Some((64, 64)), "a whole heap");
        assert_eq!(s.heap_of(64 + 5), Some((&9, 5)));
        // Holes: the first with room for all, else the longest.
        for tile in [3, 4, 20, 21, 22, 40] {
            s.give_back(tile, 5);
        }
        assert_eq!(s.take(ARENA, 3), Some((20, 3)));
        assert_eq!(s.take(ARENA, 9), Some((3, 2)));
        assert_eq!(s.take(ARENA, 9), Some((40, 1)));
        assert_eq!(s.take(ARENA, 9), None);
    }

    #[test]
    fn runs_go_over_the_words_edge() {
        let mut s: Slabs<u32> = Slabs::new(192);
        s.add(ARENA, 0, 0);
        assert_eq!(s.take(ARENA, 192), Some((0, 192)));
        for tile in 60..70 {
            s.give_back(tile, 1);
        }
        for tile in 120..192 {
            s.give_back(tile, 1);
        }
        assert_eq!(s.take(ARENA, 10), Some((60, 10)));
        assert_eq!(s.take(ARENA, 192), Some((120, 72)));
        assert_eq!(s.take(ARENA, 1), None);
    }

    /// The fullest heap with room takes the new tile, so the others drain.
    #[test]
    fn new_tiles_go_to_the_fullest_heap() {
        let mut s = made(3);
        assert_eq!(s.take(ARENA, 64), Some((0, 64)));
        assert_eq!(s.take(ARENA, 64), Some((64, 64)));
        assert_eq!(s.take(ARENA, 64), Some((128, 64)));
        // Heap 0: 40 free; heap 1: 4 free; heap 2: 20 free.
        for (heap, n) in [(0, 40), (1, 4), (2, 20)] {
            for tile in 0..n {
                s.give_back(heap * 64 + tile, 1);
            }
        }
        assert_eq!(s.take(ARENA, 2), Some((64, 2)), "heap 1 is the fullest");
        assert_eq!(s.take(ARENA, 10), Some((128, 10)), "heap 1 has no 10 in a row, heap 2 has");
        assert_eq!(s.take(ARENA, 2), Some((66, 2)));
        assert_eq!(s.take(ARENA, 2), Some((138, 2)), "heap 1 is full now");
    }

    /// With no heap that has all of them in a row: the longest row, not the
    /// fullest heap's crumbs.
    #[test]
    fn a_range_no_heap_has_whole_is_cut_into_few_parts() {
        let mut s = made(4);
        for _ in 0..4 {
            s.take(ARENA, 64);
        }
        // Heap 0: 1 free tile. Heap 1: 10 in a row. Heap 2: 30, every other one. Heap 3: 10 in a row and 1.
        let free = [vec![5], (20..30).collect(), (0..60).step_by(2).collect(), (40..50).chain([0]).collect::<Vec<usize>>()];
        for (heap, tiles) in free.iter().enumerate() {
            tiles.iter().for_each(|tile| s.give_back(heap * 64 + tile, 1));
        }
        assert_eq!(s.take(ARENA, 20), Some((64 + 20, 10)), "heap 1 has the fewest left of the two");
        assert_eq!(s.take(ARENA, 20), Some((3 * 64 + 40, 10)));
        assert_eq!(s.take(ARENA, 20), Some((5, 1)), "single tiles: the fullest heap's");
        assert_eq!(s.take(ARENA, 1), Some((3 * 64, 1)));
        assert_eq!(s.take(ARENA, 1), Some((2 * 64, 1)));
    }

    #[test]
    fn the_pool_and_the_arena_share_no_heap() {
        let mut s = made(1);
        s.add(POOL, 7, 0);
        assert_eq!(s.take(POOL, 4), Some((64, 4)));
        assert_eq!(s.take(ARENA, 4), Some((0, 4)));
        assert_eq!(s.counts(ARENA), (1, 60, 0));
        assert_eq!(s.counts(POOL), (1, 60, 0));
        assert_eq!(s.take(2, 1), None);
    }

    #[test]
    fn empty_heaps_go_after_a_while_and_some_stay() {
        let mut s = made(5);
        for _ in 0..5 {
            s.take(ARENA, 64);
        }
        assert!(s.empties(ARENA, 1 << 40, 0, 0, 99).is_empty(), "all full");
        // Heaps 0, 1, 3, 4 empty at 10, 20, 30, 40; heap 2 keeps a tile.
        for (heap, at) in [(0, 10), (1, 20), (3, 30), (4, 40)] {
            for tile in 0..64 {
                s.give_back(heap * 64 + tile, at);
            }
        }
        for tile in 0..63 {
            s.give_back(2 * 64 + tile, 5);
        }
        assert_eq!(s.counts(ARENA), (5, 64 * 4 + 63, 4));
        assert_eq!(s.empties(ARENA, 1000, 100, 0, 99), [1, 3, 4], "never the first");
        assert_eq!(s.empties(ARENA, 1000, 100, 1, 99), [1, 3], "the last emptied stays");
        assert_eq!(s.empties(ARENA, 1000, 100, 0, 2), [1, 3], "so many at a time");
        assert_eq!(s.empties(ARENA, 135, 100, 0, 99), [1, 3], "not long enough empty");
        assert!(s.empties(POOL, 1000, 0, 0, 99).is_empty());
        assert_eq!(s.let_go(3), Some(3));
        assert_eq!(s.let_go(3), None);
        assert_eq!(s.let_go(2), None, "not empty");
        assert_eq!(s.counts(ARENA), (4, 64 * 3 + 63, 3));
        assert_eq!(s.heap_of(3 * 64), None);
        s.give_back(3 * 64, 50);
        assert_eq!(s.counts(ARENA), (4, 64 * 3 + 63, 3), "nothing is given back to a heap let go");
        // Its number is used again.
        s.add(POOL, 33, 60);
        assert_eq!(s.take(POOL, 64), Some((3 * 64, 64)));
        assert_eq!(s.first(), Some(&0));
    }

    /// A heap is empty from when its last tile came back, not from when it was
    /// first emptied.
    #[test]
    fn the_wait_begins_anew_when_a_heap_is_used_again() {
        let mut s = made(2);
        s.take(ARENA, 64);
        s.take(ARENA, 64);
        for tile in 64..128 {
            s.give_back(tile, 100);
        }
        assert_eq!(s.take(ARENA, 1), Some((64, 1)));
        assert!(s.empties(ARENA, 10_000, 0, 0, 9).is_empty());
        s.give_back(64, 9_000);
        s.give_back(64, 9_500);
        assert!(s.empties(ARENA, 10_000, 5_000, 0, 9).is_empty());
        assert_eq!(s.empties(ARENA, 14_000, 5_000, 0, 9), [1]);
    }

    /// A heap being emptied gets new tiles only when no other has one, and is
    /// not being emptied from then on.
    #[test]
    fn a_closed_heap_is_the_last_one_taken_from() {
        let mut s = made(3);
        for _ in 0..3 {
            s.take(ARENA, 64);
        }
        for (heap, n) in [(0, 10), (1, 60), (2, 20)] {
            for tile in 0..n {
                s.give_back(heap * 64 + tile, 1);
            }
        }
        s.close(1, 7);
        assert!(s.is_closed(1) && !s.is_closed(0) && !s.is_closed(9));
        assert_eq!(s.take(ARENA, 40), Some((128, 20)), "heap 1 has 60 in a row, and is closed");
        assert_eq!(s.take(ARENA, 40), Some((0, 10)));
        assert_eq!(
            s.seen(ARENA),
            [
                Seen { number: 0, used: 64, closed: false, touched: 0 },
                Seen { number: 1, used: 4, closed: true, touched: 7 },
                Seen { number: 2, used: 64, closed: false, touched: 0 },
            ]
        );
        assert_eq!(s.take(ARENA, 40), Some((64, 40)), "before a new heap is made");
        assert!(!s.is_closed(1));
        assert_eq!(s.take(ARENA, 40), Some((104, 20)));
        assert_eq!(s.take(ARENA, 1), None);
    }

    #[test]
    fn tiles_are_taken_in_the_heap_named() {
        let mut s = made(2);
        s.take(ARENA, 64);
        s.take(ARENA, 64);
        for tile in [64 + 3, 64 + 4, 64 + 9, 5] {
            s.give_back(tile, 1);
        }
        assert_eq!(s.take_in(1, 8, 30), Some((67, 2)));
        assert_eq!(s.take_in(1, 8, 31), Some((73, 1)));
        assert_eq!(s.take_in(1, 8, 32), None);
        assert_eq!(s.take_in(7, 8, 32), None, "no such heap");
        assert_eq!(s.seen(ARENA)[1], Seen { number: 1, used: 64, closed: false, touched: 31 });
        // A heap let go is not closed any more, nor is the one with its number.
        s.close(1, 39);
        for tile in 64..128 {
            s.give_back(tile, 40);
        }
        assert!(s.was_emptied(1));
        s.close(1, 41);
        assert_eq!(s.let_go(1), Some(1));
        s.close(1, 42);
        assert!(!s.is_closed(1) && !s.was_emptied(1) && s.take_in(1, 1, 43).is_none());
        s.add(ARENA, 8, 44);
        assert!(!s.is_closed(1) && !s.was_emptied(1));
    }

    /// A heap that was emptied is there for a long range before the holes in
    /// other heaps are, and counts as emptied until something is taken from it.
    #[test]
    fn an_emptied_heap_serves_a_long_range_in_one_piece() {
        let mut s = made(3);
        for _ in 0..3 {
            s.take(ARENA, 64);
        }
        // Single holes in heaps 0 and 2.
        for tile in (0..64).step_by(2) {
            s.give_back(tile, 1);
            s.give_back(128 + tile, 1);
        }
        s.close(1, 5);
        for tile in 64..128 {
            assert!(s.is_closed(1), "not all of it is free");
            s.give_back(tile, 6);
        }
        assert!(!s.is_closed(1) && s.was_emptied(1) && !s.was_emptied(0));
        // What fits a hole goes there, as it does with any empty heap.
        assert_eq!(s.take(ARENA, 1), Some((0, 1)));
        assert!(s.was_emptied(1));
        assert_eq!(s.take(ARENA, 64), Some((64, 64)), "in one piece");
        assert!(!s.was_emptied(1));
        // Empty again without the compaction: not its doing.
        for tile in 64..128 {
            s.give_back(tile, 7);
        }
        assert!(!s.was_emptied(1));
        assert_eq!(s.empties(ARENA, 9_000, 1_000, 0, 9), [1]);
    }

    #[test]
    fn over_the_line_no_heap_is_made_past_the_floor() {
        assert!(!past_floor(5, 5, 100_000, 10), "the free tiles do");
        assert!(past_floor(6, 5, 100_000, 10));
        assert!(!past_floor(6, 5, 9, 10), "up to the floor");
        assert!(past_floor(7, 5, 9, 10));
        assert!(!past_floor(0, 0, 100_000, 10));
    }
}
