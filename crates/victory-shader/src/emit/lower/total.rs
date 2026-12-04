//! One limit for all the loops of an invocation together
//! (`VICTORY_LOOP_TOTAL`, [`crate::emit::loop_total`]).
//!
//! The cap of a loop ([`Lower::loop_cap`]) is per entry into it, so nested
//! loops multiply: a compute loop of 4,096 inside one of 4,096 is 16.7 million
//! iterations a lane, which a dispatch of two million threads does not finish
//! within the two seconds Windows gives the card. Here the iterations are
//! counted on through every loop, and a back edge is taken only while the count
//! is below the limit (but for the three cases below: a wave that stops together, a
//! barrier lanes come to one by one, and two loops one branch closes in a mesh
//! program). Past it every loop ends as it does at its own cap: a
//! loop closed by a condition leaves through its exit (and the lane goes on
//! behind it), one closed by a plain jump leaves the program
//! (`Lower::abort_block`; a mesh loop through an exit of its own,
//! `Lower::exit_caps`). A loop entered after that runs its body once.
//!
//! **Which loops.** Only those that can matter ([`counted`]): the caps of the
//! loops of a program are multiplied out, and where that cannot reach the limit
//! nothing is emitted, so the program is byte for byte what it was. A loop whose
//! trip count the program fixes (`trips.rs`), in no loop or in fixed ones only,
//! cannot run away on missing data and is left out, up to
//! [`trips::TRIP_CEILING`] iterations in all.
//!
//! **Who goes round together** ([`Party`]). A count of its own for each kind:
//! a loop the lanes leave one by one gives each lane another count, and a loop
//! that all lanes of a wave or group go round together must not be cut by it,
//! one lane sooner than another. A barrier in such a loop would wait for lanes
//! that left, and the loop's branch would no longer be uniform. So a loop of a
//! party counts only with the loops of the same party, whose counts are the same
//! for all its lanes; the limit holds for each count.
//!
//! In a branch only some lanes take, a loop counts lane by lane whoever goes round
//! it: the lanes bring different counts. Where the wave was made to leave such a
//! loop together for the code behind it (`VICTORY_LOOPS_WAVE`), its lanes stop
//! together, too: they go on while one of them may
//! ([`Lower::total_together`]). A lane can so pass the limit with the others, by its
//! cap an entry at most, and runs other loops once from then on. A loop there
//! with scalar conditions only is cut lane by lane: code behind it that looks
//! across lanes can then see a part of the wave, past the limit.
//!
//! A barrier makes a loop [`Party::Barrier`] only if it waits: one that is a fence
//! alone (`VICTORY_GROUP_SYNC=1` where not every lane comes to it) does not. With
//! `VICTORY_GROUP_SYNC=2`, where each waits, a loop the lanes leave one by one past
//! one keeps its own cap and does not count ([`Party::Apart`]).
//!
//! **Two loops one branch closes**, one with each edge. The branch tests the inner
//! one, whichever edge closes it, and a block of its own on the other edge tests the
//! outer one ([`Lower::total_latch`]): a lane past the limit, or past the outer
//! loop's cap, leaves the program there, as from a loop closed by a plain jump, so
//! barriers with `VICTORY_GROUP_SYNC=1` do not wait for it ([`may_leave`]). Without a
//! total such a branch tests one of the two only, and the outer loop has no cap. A
//! mesh program has no such block (no exit inside a loop there): its outer loop
//! stays untested. The book has none.
//!
//! **How.** The count is an SSA value per IR block ([`Total::at`]), with joins
//! where paths bring different ones. It changes on back edges only. A counted
//! loop with no counted loop of its party inside keeps its own counter, which
//! starts at the count on entry instead of at 0 and is tested against the lower
//! of "entry + cap" and the limit: no instruction more an iteration where the
//! loop has one way in. One with such a loop inside (or with several ways in
//! that bring different counts) has a join for the count in its header and a
//! second test at its back edge.
//!
//! The idea of a limit on an invocation's loops together is Leonardo's (its
//! SPIR-V loop guard). The share of a dispatch's work it can give each
//! invocation on top of that (its LE-165) is not here.

use super::*;

/// Which lanes go round a loop together. The order is of no meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Party {
    /// Each lane for itself.
    Lane,
    /// The lanes of one host wave (`VICTORY_LOOPS_WAVE`).
    HostWave,
    /// The lanes of one console wave.
    Wave,
    /// Every lane: only scalar branches around and in the way.
    Group,
    /// A barrier in the loop that waits: every lane of the group, as many times.
    Barrier,
    /// A barrier that waits (`VICTORY_GROUP_SYNC=2`) in a loop the lanes leave one by one: not
    /// counted, as a lane cut out of it alone could leave the others waiting.
    Apart,
}

/// Those that have a count.
pub(super) const PARTIES: [Party; 5] =
    [Party::Lane, Party::HostWave, Party::Wave, Party::Group, Party::Barrier];

/// The limit for a program of this stage; none with the switch off.
fn limit_of(io: &StageIo) -> Option<u32> {
    crate::emit::loop_total().limit(matches!(io, StageIo::Ps { .. }), matches!(io, StageIo::Cs(_)))
}

/// The outer (by its header) of two loops the branch `exit` of block `b` closes both, one
/// with each edge; `place`: each block's place in reverse postorder, `usize::MAX` for one no
/// way leads to. Pure.
fn outer_of_two(exit: &LaneExit, b: usize, place: &[usize]) -> Option<usize> {
    let LaneExit::Branch { taken, not_taken, .. } = *exit else { return None };
    let back = |to: usize| place[b] != usize::MAX && place[to] <= place[b];
    (taken != not_taken && back(taken) && back(not_taken))
        .then(|| if place[taken] < place[not_taken] { taken } else { not_taken })
}

/// Whether a lane stopped by a total may leave the program behind a branch that closes two
/// loops ([`Lower::total_latch`]; a loop closed by a plain jump is there without a total
/// too). `left_out`: blocks that are not lowered as they are.
pub(super) fn may_leave(
    io: &StageIo,
    st: &Structured,
    place: &[usize],
    left_out: impl Fn(usize) -> bool,
) -> bool {
    !matches!(io, StageIo::Ms(_))
        && st.exits.iter().enumerate().any(|(b, e)| !left_out(b) && outer_of_two(e, b, place).is_some())
        && limit_of(io).is_some()
}

/// What is known of a loop before it is lowered.
#[derive(Debug, Clone)]
pub(super) struct LoopFacts {
    /// Times its header runs, at most, per entry; `u32::MAX` where its own cap may not stop
    /// it without a total (the outer loop of [`outer_of_two`]).
    pub trips: u32,
    /// The program fixes that number ([`Lower::trips`]).
    pub fixed: bool,
    pub party: Party,
    /// The loops around it, by their place in the list.
    pub outer: Vec<usize>,
}

/// The loops whose iterations count to their party's total, by their place:
/// those of the parties whose loops are nested and can together reach `limit`
/// back edges, but for the fixed ones ([the module](self)). Pure, for testing.
pub(super) fn counted(loops: &[LoopFacts], limit: u32) -> Vec<bool> {
    let around = |l: &LoopFacts| {
        l.outer.iter().fold(1u64, |n, &o| n.saturating_mul(u64::from(loops[o].trips)))
    };
    let free: Vec<bool> = loops
        .iter()
        .map(|l| {
            l.fixed
                && l.outer.iter().all(|&o| loops[o].fixed)
                && around(l).saturating_mul(u64::from(l.trips)) <= u64::from(trips::TRIP_CEILING)
        })
        .collect();
    let mut out = vec![false; loops.len()];
    for party in PARTIES {
        let own = |i: usize| loops[i].party == party && !free[i];
        let mine = || (0..loops.len()).filter(|&i| own(i));
        let edges = mine().fold(0u64, |n, i| {
            let l = &loops[i];
            n.saturating_add(around(l).saturating_mul(u64::from(l.trips.saturating_sub(1))))
        });
        if edges >= u64::from(limit) && mine().any(|i| !loops[i].outer.is_empty()) {
            for i in 0..loops.len() {
                out[i] |= own(i);
            }
        }
    }
    out
}

/// One count ([the module](self)).
pub(super) struct Total {
    limit: u32,
    /// Headers of the loops that count, and of those with such a loop inside.
    counted: HashSet<usize>,
    around: HashSet<usize>,
    /// The count in an IR block, where it has been lowered.
    at: Vec<Option<V>>,
    /// Headers' joins of the count, with what comes in: filled at the end.
    joins: HashMap<usize, (V, Vec<(V, usize)>)>,
    /// Counted loops that count in their own counter: what it is tested against.
    bounds: HashMap<usize, V>,
}

impl Lower<'_> {
    /// The loops of the program, headers in block order, with their blocks.
    fn loop_bodies(&self) -> Vec<(usize, Vec<bool>)> {
        let p = self.x.p;
        let mut headers: Vec<usize> = self.counters.keys().copied().collect();
        headers.sort_unstable();
        headers
            .into_iter()
            .map(|h| {
                let mut body = vec![false; p.blocks.len()];
                body[h] = true;
                let mut todo: Vec<usize> =
                    p.blocks[h].preds.iter().copied().filter(|&q| self.rpo[h] <= self.rpo[q] && self.block[q].is_some()).collect();
                while let Some(q) = todo.pop() {
                    if !std::mem::replace(&mut body[q], true) {
                        todo.extend(p.blocks[q].preds.iter().copied().filter(|&r| self.block[r].is_some()));
                    }
                }
                (h, body)
            })
            .collect()
    }

    /// Which loops count, and to what limit: before any block is lowered, after
    /// [`Self::find_trips`].
    pub(super) fn find_totals(&mut self) {
        // (one loop alone is never counted)
        if self.counters.len() < 2 {
            return;
        }
        let Some(limit) = limit_of(&self.x.native.io) else {
            return;
        };
        let bodies = self.loop_bodies();
        let nested = bodies.iter().any(|(h, _)| bodies.iter().any(|(o, body)| o != h && body[*h]));
        if !nested {
            return;
        }
        let st = self.x.st;
        let n = self.x.p.blocks.len();
        let known = |blocks: Option<Vec<bool>>| blocks.unwrap_or_else(|| vec![false; n]);
        let group = known(every_thread_blocks(st));
        let wave = known(all_lane_blocks(st));
        let host = known(host_wave_blocks(st));
        // (a barrier that is a fence only says nothing of how often the lanes go round)
        let barrier: Vec<bool> = (0..n)
            .map(|b| self.barrier_waits(b) && self.x.p.blocks[b].insts.iter().any(|i| i.name() == "s_barrier"))
            .collect();
        let met = known(all_lane_blocks_of(st, self.pairs.is_some()));
        let uncapped: HashSet<usize> = (0..n).filter_map(|b| self.closes_two(b)).collect();
        let facts: Vec<LoopFacts> = bodies
            .iter()
            .map(|(h, body)| {
                let cap = self.loop_cap(*h);
                let own = self.trips.get(h).copied();
                let party = if (0..n).any(|b| body[b] && barrier[b]) {
                    if met[*h] { Party::Barrier } else { Party::Apart }
                } else if group[*h] {
                    Party::Group
                } else if wave[*h] {
                    Party::Wave
                } else if host[*h] {
                    Party::HostWave
                } else {
                    Party::Lane
                };
                let capped = !uncapped.contains(h);
                LoopFacts {
                    trips: if capped { own.map_or(cap, |n| n.min(cap)) } else { u32::MAX },
                    fixed: capped && own.is_some_and(|n| n <= cap),
                    party,
                    outer: (0..bodies.len()).filter(|&o| bodies[o].0 != *h && bodies[o].1[*h]).collect(),
                }
            })
            .collect();
        let counts = counted(&facts, limit);
        for party in PARTIES {
            let mine: HashSet<usize> = (0..facts.len())
                .filter(|&i| counts[i] && facts[i].party == party)
                .map(|i| bodies[i].0)
                .collect();
            if mine.is_empty() {
                continue;
            }
            let around = bodies
                .iter()
                .filter(|(h, body)| mine.iter().any(|c| c != h && body[*c]))
                .map(|(h, _)| *h)
                .collect();
            self.totals.push(Total {
                limit,
                counted: mine,
                around,
                at: vec![None; n],
                joins: HashMap::new(),
                bounds: HashMap::new(),
            });
        }
        // Loops inside a branch only some lanes take count lane by lane, but where the wave
        // leaves one together for the code behind it, its lanes stop together too.
        self.total_together = (0..facts.len())
            .filter(|&i| counts[i] && facts[i].party == Party::Lane)
            .filter(|&i| self.left_together(bodies[i].0, &bodies[i].1))
            .map(|i| bodies[i].0)
            .collect();
        #[cfg(test)]
        {
            self.total_together_loops = self.total_together.len();
            self.total_loops = facts
                .iter()
                .zip(&counts)
                .filter(|(_, c)| **c)
                .map(|(f, _)| f.party)
                .collect();
        }
    }

    /// The outer of the two loops the branch of IR block `b` closes ([`outer_of_two`]).
    pub(super) fn closes_two(&self, b: usize) -> Option<usize> {
        let outer = outer_of_two(&self.x.st.exits[b], b, &self.rpo)?;
        let LaneExit::Branch { taken, not_taken, .. } = self.x.st.exits[b] else { return None };
        // (not where one of the loops is a lifted ray query's, or in one's callbacks)
        let loops = [taken, not_taken].iter().all(|h| self.counters.contains_key(h));
        (loops && !self.rq.skipped_blocks.contains(&b)).then_some(outer)
    }

    /// Whether the wave (or the host wave) was made to leave loop `h` together
    /// ([`Structured::wide`]): its closing and leaving branches are such, but for those on
    /// scalar conditions.
    fn left_together(&self, h: usize, body: &[bool]) -> bool {
        let st = self.x.st;
        let mut ends = (0..body.len()).filter(|&b| body[b]).filter_map(|b| match st.exits[b] {
            LaneExit::Branch { when, taken, not_taken } => {
                let within = |t: usize| body[t] && t != h;
                (!within(taken) || !within(not_taken)).then_some((b, when))
            }
            _ => None,
        });
        let mut wide = false;
        let all = ends.all(|(b, when)| {
            wide |= st.wide.contains(&b);
            st.wide.contains(&b) || st.bools.support(when).iter().all(|a| matches!(a, Atom::Uniform(_)))
        });
        all && wide
    }

    /// The counts on entry to IR block `b`, about to be lowered into
    /// [`Self::cur`].
    pub(super) fn totals_at(&mut self, b: usize) {
        let p = self.x.p;
        for k in 0..self.totals.len() {
            let (c, i32t) = (self.cur, self.s.t.i32);
            // What the edges from blocks lowered before bring (all but back edges).
            let mut from: Vec<(V, usize)> = Vec::new();
            for &q in p.blocks[b].preds.iter().filter(|&&q| self.rpo[q] < self.rpo[b]) {
                let Some(tail) = self.tail[q] else { continue };
                let via = self.edges.get(&(q, b)).copied().unwrap_or(tail);
                let v = match self.totals[k].at[q] {
                    Some(v) => v,
                    None => self.s.m.i32(0),
                };
                from.push((v, via));
            }
            let same = match from[..] {
                [] => Some(self.s.m.i32(0)),
                [(v, _), ..] => from.iter().all(|f| f.0 == v).then_some(v),
            };
            let header = self.counters.contains_key(&b);
            let t = &self.totals[k];
            let (counted, around) = (t.counted.contains(&b), t.around.contains(&b));
            let now = match same {
                Some(v) if header && counted && !around => {
                    let home = if let [(_, via)] = from[..] { via } else { c };
                    let bound = self.total_bound(home, b, v, k);
                    self.totals[k].bounds.insert(b, bound);
                    // (every way in is there by now, no back edge is)
                    let (counter, incoming) = self.counters.get_mut(&b).expect("header");
                    for (start, _) in incoming {
                        *start = v;
                    }
                    *counter
                }
                Some(v) if !(header && (counted || around)) => v,
                _ => {
                    let join = self.s.m.phi(c, i32t);
                    if header {
                        self.totals[k].joins.insert(b, (join, from));
                    } else {
                        self.s.m.set_phi(join, from);
                    }
                    join
                }
            };
            self.totals[k].at[b] = Some(now);
        }
    }

    /// The same counts behind a lifted ray query: its loop is none any more.
    pub(super) fn totals_through(&mut self, from: usize, to: usize) {
        for t in &mut self.totals {
            t.at[to] = t.at[from];
        }
    }

    /// What the counter of loop `h` is tested against when it starts at the
    /// count `entry`: the lower of the two limits. Made in DXIL block `home`,
    /// outside the loop where the loop has one way in.
    fn total_bound(&mut self, home: usize, h: usize, entry: V, k: usize) -> V {
        let (cap, limit) = (self.loop_cap(h), self.totals[k].limit);
        if let Some(n) = self.s.m.int_value(entry) {
            return self.s.m.i32((n as u32).saturating_add(cap).min(limit));
        }
        // (the count never passes the limit, but where a wave carries a lane along with the
        // others, [`Self::total_together`]: no overflow while the limit is no absurd one)
        let (cap_v, limit_v) = (self.s.m.i32(cap), self.s.m.i32(limit));
        let sum = self.s.m.bin(home, Bin::Add, entry, cap_v);
        let less = self.s.m.cmp(home, pred::IULT, sum, limit_v);
        let bound = self.s.m.select(home, less, sum, limit_v);
        for v in [sum, less, bound] {
            self.s.m.tag(v, Tag::Counter);
        }
        bound
    }

    /// What loop `h`'s own counter is tested against.
    pub(super) fn loop_bound(&mut self, h: usize) -> V {
        if let Some(&v) = self.totals.iter().find_map(|t| t.bounds.get(&h)) {
            return v;
        }
        let limit = self.loop_cap(h);
        self.s.m.i32(limit)
    }

    /// The back edge from `b` (its code done, [`Self::cur`]) to header `to`:
    /// the counts go along. Comes back with the count of `to`'s own party, one
    /// up, and its limit, where that count is tested apart from the loop's own
    /// counter.
    pub(super) fn total_round(&mut self, b: usize, to: usize) -> Option<(V, u32)> {
        let c = self.cur;
        let mut own = None;
        for k in 0..self.totals.len() {
            let t = &self.totals[k];
            let Some(at) = t.at[b].filter(|_| t.joins.contains_key(&to)) else {
                continue;
            };
            let limit = t.limit;
            let along = if t.counted.contains(&to) {
                let one = self.s.m.i32(1);
                let next = self.s.m.bin(c, Bin::Add, at, one);
                self.s.m.tag(next, Tag::Counter);
                own = Some((next, limit));
                next
            } else {
                at
            };
            self.totals[k].joins.get_mut(&to).expect("a header's join").1.push((along, c));
        }
        own
    }

    /// The test of loop `h`'s own counter (`own`, by `p`: below, go on; at or
    /// above, stop) with that of its party's count. Where the lanes of the loop
    /// stop together ([`Self::total_together`]) they go on while one may.
    pub(super) fn total_test(&mut self, h: usize, own: V, p: u8, count: Option<(V, u32)>) -> V {
        let c = self.cur;
        let below = p == pred::IULT;
        let mut test = own;
        if let Some((count, limit)) = count {
            let limit = self.s.m.i32(limit);
            let t = self.s.m.cmp(c, p, count, limit);
            self.s.m.tag(t, Tag::Counter);
            test = self.s.m.bin(c, if below { Bin::And } else { Bin::Or }, own, t);
        }
        if self.total_together.contains(&h) {
            let i1t = self.s.t.i1;
            self.s.flags |= flags::WAVE_OPS;
            let (name, code) = if below { ("waveAnyTrue", 113) } else { ("waveAllTrue", 114) };
            test = self.s.op(c, name, Attr::NoUnwind, i1t, code, &[test]);
        }
        test
    }

    /// A block on the back edge from `b` (its code done, [`Self::cur`]) to `outer`, the outer
    /// of the two loops its branch closes ([`Self::closes_two`]): the branch tests the count
    /// of the inner one, this block that of the outer one, and a lane past the limit (or past
    /// that loop's cap) leaves the program. Not in a mesh program, where that loses triangles
    /// (`Lower::find_exit_caps`): there the counts go along and nothing tests them.
    pub(super) fn total_latch(&mut self, b: usize, outer: usize) {
        if self.s.mesh.is_some() {
            self.total_round(b, outer);
            self.count_on(outer);
            return;
        }
        let latch = self.s.m.new_block();
        let here = std::mem::replace(&mut self.cur, latch);
        let count = self.total_round(b, outer);
        let ok = self.count_iteration(outer, pred::IULT, count);
        self.cur = here;
        let abort = self.abort_block();
        let header = self.block[outer].expect("reachable");
        self.s.m.terminate(latch, Term::CondBr(ok, header, abort));
        self.edges.insert((b, outer), latch);
    }

    /// The count of loop `h`'s party in the block being lowered, one up, and
    /// its limit, where it is tested apart ([`Self::total_round`]): for a loop
    /// stopped at an exit ([`Self::exit_caps`]).
    pub(super) fn total_next(&mut self, h: usize) -> Option<(V, u32)> {
        let c = self.cur;
        let t = self.totals.iter().find(|t| t.counted.contains(&h) && t.joins.contains_key(&h))?;
        let (at, limit) = (t.at[self.cur_ir]?, t.limit);
        let one = self.s.m.i32(1);
        let next = self.s.m.bin(c, Bin::Add, at, one);
        self.s.m.tag(next, Tag::Counter);
        Some((next, limit))
    }

    /// The headers' joins, once every edge is there.
    pub(super) fn fill_totals(&mut self) {
        for t in &mut self.totals {
            for (join, incoming) in std::mem::take(&mut t.joins).into_values() {
                self.s.m.set_phi(join, incoming);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Bool, LaneExit, LoopFacts, Party, counted, outer_of_two};

    fn of(trips: u32, fixed: bool, party: Party, outer: &[usize]) -> LoopFacts {
        LoopFacts { trips, fixed, party, outer: outer.to_vec() }
    }

    #[test]
    fn loops_count_where_they_multiply_past_the_limit() {
        use Party::{Apart, Barrier, Group, Lane};
        let pixel = |loops: &[LoopFacts]| counted(loops, 4_096);
        // One loop, and any number of them one after the other.
        assert_eq!(pixel(&[of(128, false, Lane, &[])]), [false]);
        assert_eq!(pixel(&vec![of(128, false, Lane, &[]); 40]), [false; 40]);
        // Two nested at the cap: 127 + 128 * 127 back edges.
        assert_eq!(pixel(&[of(128, false, Lane, &[]), of(128, false, Lane, &[0])]), [true; 2]);
        assert_eq!(counted(&[of(128, false, Lane, &[]), of(128, false, Lane, &[0])], 16_383), [true; 2]);
        assert_eq!(counted(&[of(128, false, Lane, &[]), of(128, false, Lane, &[0])], 16_384), [false; 2]);
        // A loop beside them counts too.
        assert_eq!(
            pixel(&[of(128, false, Lane, &[]), of(128, false, Lane, &[0]), of(128, false, Lane, &[])]),
            [true; 3]
        );
        // A fixed one inside a loop of unknown count multiplies.
        assert_eq!(pixel(&[of(128, false, Lane, &[]), of(64, true, Lane, &[0])]), [true; 2]);
        assert_eq!(pixel(&[of(128, false, Lane, &[]), of(8, true, Lane, &[0])]), [false; 2]);
        // Fixed all the way out: left out; a loop of unknown count in a fixed one is not.
        assert_eq!(pixel(&[of(200, true, Lane, &[]), of(300, true, Lane, &[0])]), [false; 2]);
        assert_eq!(pixel(&[of(200, true, Lane, &[]), of(128, false, Lane, &[0])]), [false, true]);
        // (up to 65,536 in all)
        assert_eq!(pixel(&[of(300, true, Lane, &[]), of(300, true, Lane, &[0])]), [false, true]);
        // Each party for itself: the lanes' loop inside multiplies, the scalar one around it
        // alone cannot.
        assert_eq!(pixel(&[of(128, false, Group, &[]), of(128, false, Lane, &[0])]), [false, true]);
        assert_eq!(
            counted(
                &[of(4_096, false, Barrier, &[]), of(4_096, false, Barrier, &[0]), of(4_096, false, Lane, &[0, 1])],
                65_536
            ),
            [true; 3]
        );
        // A loop the lanes leave one by one past a barrier that waits: not counted, but it
        // multiplies.
        assert_eq!(pixel(&[of(128, false, Apart, &[]), of(128, false, Apart, &[0])]), [false; 2]);
        assert_eq!(
            pixel(&[of(128, false, Barrier, &[]), of(128, false, Barrier, &[0]), of(128, false, Apart, &[0, 1])]),
            [true, true, false]
        );
        assert_eq!(pixel(&[of(128, false, Apart, &[]), of(128, false, Lane, &[0])]), [false, true]);
        // One its own cap may not stop: whatever the limit, and whatever is inside.
        assert_eq!(
            counted(&[of(u32::MAX, false, Lane, &[]), of(2, true, Lane, &[0])], 1 << 30),
            [true; 2]
        );
        assert_eq!(counted(&[of(u32::MAX, false, Group, &[]), of(2, true, Lane, &[0])], 1 << 30), [false, true]);
        // No overflow.
        assert_eq!(counted(&vec![of(u32::MAX, false, Lane, &[0, 1, 2]); 4], 65_536), [true; 4]);
        assert!(counted(&[], 65_536).is_empty());
    }

    #[test]
    fn the_outer_of_two_loops_one_branch_closes() {
        let branch = |taken, not_taken| LaneExit::Branch { when: Bool::TRUE, taken, not_taken };
        // Blocks 0 entry, 1 outer header, 2 inner header, 3 the branch, 4 out; block 5 is not
        // reached.
        let place = [0, 1, 2, 3, 4, usize::MAX];
        assert_eq!(outer_of_two(&branch(2, 1), 3, &place), Some(1));
        assert_eq!(outer_of_two(&branch(1, 2), 3, &place), Some(1));
        // (the inner loop may be the block itself)
        assert_eq!(outer_of_two(&branch(3, 1), 3, &place), Some(1));
        // One back edge, the same loop twice, a jump, a block no way leads to.
        assert_eq!(outer_of_two(&branch(2, 4), 3, &place), None);
        assert_eq!(outer_of_two(&branch(4, 1), 3, &place), None);
        assert_eq!(outer_of_two(&branch(2, 2), 3, &place), None);
        assert_eq!(outer_of_two(&LaneExit::Jump(2), 3, &place), None);
        assert_eq!(outer_of_two(&branch(1, 2), 5, &place), None);
        // Not by the blocks' numbers: 2 comes before 1.
        assert_eq!(outer_of_two(&branch(2, 1), 3, &[0, 2, 1, 3]), Some(2));
    }
}
