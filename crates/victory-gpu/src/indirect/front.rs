//! Arguments that nothing earlier in their list can have written are copied
//! and bounded in front of the list, in its prelude
//! (`VICTORY_INDIRECT_BATCH_FRONT=1`; off by default; only with
//! `VICTORY_INDIRECT_BATCH=4`). Not measured yet.
//!
//! Why: a pass of [`super::batch`] among draws stops the card, some 15 us in
//! the game. Of the 126 a frame that mode 4 with wide tables leaves, 54 are
//! the first of their list, and many of those read what an earlier list wrote.
//! Between two lists the card stops anyway: the prelude moves textures from
//! state to state there. A pass recorded into it falls into that stop.
//!
//! What it reads is the same bytes:
//!
//! - The pass waits for every shader write of everything in front of it (one
//!   wait for all resources, not the narrow ones of a pass among draws). What
//!   earlier lists wrote, of the same submission or one before, is there.
//! - What the CPU or the card brings up to date for a submission (refreshes,
//!   the arena's mirror, steps done on the card, sends) is in front of the
//!   submission's lists, and so in front of their preludes.
//! - In its own list only shaders and copies at their place in the list write
//!   buffers. The list notes every range its shaders were told to write from
//!   its beginning on ([`Ranges`]; what mode 4 keeps from a pass on). An
//!   execution whose record touches one of them is bounded among the draws as
//!   before. A shader the list was not told all of, or a copy placed in the
//!   list, ends it for good ([`Front::unknown`]): those may have written any
//!   record that comes later.
//!
//! Two things a pass among draws cannot have come with the place: the table is
//! complete when its pass is recorded, at the submission. So the pass is
//! exactly as wide as its jobs, and it takes a buffer it reads when the first
//! record of it comes, not from a guess: no record of "another buffer" until
//! it has as many as a pass can read.
//!
//! The list's budget of indirect work is zeroed in the prelude too (in every
//! list that has one, with the switch on), as the pass charges it first. A
//! list that is never submitted has no prelude: its table is dropped when it
//! is reset. One that runs again has its checks each time: what it knows of
//! them stays with it until it is reset. A call of the queue may name a list
//! twice; each of its places then has a prelude of its own
//! (`HostList::record_prelude`).
//!
//! `VICTORY_INDIRECT_BATCH_FRONT=2`: lists of one part of a submission (one
//! call of the queue) share the place. The pass of a list goes into the
//! prelude of an earlier one if no list from that one on up to it can have
//! written a record it reads, by what those lists were told ([`carriers`]).
//! One wait then serves all of them; the dispatches stand side by side, each
//! with its list's own table, scratch buffer and budget. Not in a submission
//! that names a list twice.
//!
//! Not with `VICTORY_HW_RT=1` (its passes count on buffers being in the common
//! state when a list begins) nor with two queues (`VICTORY_ASYNC_QUEUE`: the
//! parts of a submission are cut up in other places).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::batch::{self, Refused, Table};
use super::{Clamp, uav_barrier};
use crate::host::transition;

/// `VICTORY_INDIRECT_BATCH_FRONT`: 0 (off), 1 or 2 (the module's notes).
/// (`VICTORY_AB=<s>,VICTORY_INDIRECT_BATCH_FRONT`, or `..._FRONT_2`: that one
/// while the switch is on, the variable's while it is off.)
pub(crate) fn level() -> u8 {
    #[cfg(any(feature = "diagnostics", feature = "ab"))]
    if tracks() {
        static BITS: std::sync::OnceLock<[(u8, Option<u32>); 2]> = std::sync::OnceLock::new();
        let bits = BITS.get_or_init(|| BIT_NAMES.map(|(level, name)| (level, crate::ab::bit(name))));
        if let Some(&(level, _)) = bits.iter().find(|(_, bit)| bit.is_some_and(crate::ab::on)) {
            return level;
        }
    }
    if tracks() { level_set() } else { 0 }
}

#[cfg(any(feature = "diagnostics", feature = "ab"))]
const BIT_NAMES: [(u8, &str); 2] = [(2, "VICTORY_INDIRECT_BATCH_FRONT_2"), (1, "VICTORY_INDIRECT_BATCH_FRONT")];

fn level_set() -> u8 {
    static SET: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *SET.get_or_init(|| match std::env::var("VICTORY_INDIRECT_BATCH_FRONT").as_deref().map(str::trim) {
        Ok("1") => 1,
        Ok("2") => 2,
        _ => 0,
    })
}

/// Whether lists note from their beginning on what their shaders write: with
/// the switch on, or while `VICTORY_AB` can turn it on.
pub(crate) fn tracks() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let asked = level_set() > 0;
        #[cfg(any(feature = "diagnostics", feature = "ab"))]
        let asked = asked || BIT_NAMES.iter().any(|(_, name)| crate::ab::bit(name).is_some());
        if !asked {
            return false;
        }
        let refused = refused_with(crate::draw::batches_can_be_4(), crate::hwrt::requested(), crate::host::two_queues::on());
        match refused {
            Some(with) => tracing::warn!(with, "arguments are not checked in front of their lists (VICTORY_INDIRECT_BATCH_FRONT)"),
            None => tracing::info!(level = level_set(), "arguments nothing in their list wrote are checked in front of it (VICTORY_INDIRECT_BATCH_FRONT)"),
        }
        refused.is_none()
    })
}

/// What stands in the way of the switch, if anything: records are only read in
/// front of their lists with `VICTORY_INDIRECT_BATCH=4`, and a run that kept
/// the notes and zeroed the budgets there without it would look like one that
/// measured it.
fn refused_with(mode_4: bool, hardware_rt: bool, two_queues: bool) -> Option<&'static str> {
    if !mode_4 {
        Some("VICTORY_INDIRECT_BATCH other than 4")
    } else if hardware_rt {
        Some("VICTORY_HW_RT=1")
    } else if two_queues {
        Some("two queues")
    } else {
        None
    }
}

/// Title ranges, joined where they meet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ranges {
    /// Start and end of each; none meets another.
    of: BTreeMap<u64, u64>,
    /// All of memory: more pieces than are kept.
    all: bool,
}

impl Ranges {
    /// The most pieces that are kept apart.
    pub(crate) const MOST: usize = 4096;

    pub(crate) fn add(&mut self, at: u64, len: u64) {
        let end = at.saturating_add(len);
        if self.all || end == at {
            return;
        }
        // (The same views are declared by dispatch after dispatch.)
        if self.of.range(..=at).next_back().is_some_and(|(_, &b)| b >= end) {
            return;
        }
        let (mut from, mut to) = (at, end);
        while let Some((&a, &b)) = self.of.range(..=to).next_back()
            && b >= from
        {
            self.of.remove(&a);
            (from, to) = (from.min(a), to.max(b));
        }
        self.of.insert(from, to);
        if self.of.len() > Self::MOST {
            self.add_all();
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.all && self.of.is_empty()
    }

    /// Whether any of `len` bytes from `at` on is in it.
    pub(crate) fn touches(&self, at: u64, len: u64) -> bool {
        let end = at.saturating_add(len);
        self.all || self.of.range(..end).next_back().is_some_and(|(_, &b)| b > at)
    }

    /// Whether the two have a byte in common.
    pub(crate) fn meets(&self, other: &Ranges) -> bool {
        if self.all || other.all {
            return !self.is_empty() && !other.is_empty();
        }
        let (few, many) = if self.of.len() <= other.of.len() { (self, other) } else { (other, self) };
        few.of.iter().any(|(&a, &b)| many.touches(a, b - a))
    }

    /// How many pieces there are ([`Ranges::MOST`] and one if it is all of
    /// memory).
    pub(crate) fn pieces(&self) -> usize {
        if self.all { Self::MOST + 1 } else { self.of.len() }
    }

    /// It is all of memory from here on.
    pub(crate) fn add_all(&mut self) {
        self.of.clear();
        self.all = true;
    }

    /// Start and end of each piece (none of all memory).
    pub(crate) fn iter(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.of.iter().map(|(&a, &b)| (a, b))
    }
}

/// Why an execution's record is not read in front of its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum No {
    /// Shaders of the list may have written it before.
    Written,
    /// One ran before that can write where the list was not told of, or a
    /// copy stands in the list.
    Unknown,
    /// The table is full, or the pass reads as many buffers as it can.
    Full,
    /// No table: its memory, the pass's pipeline.
    Unmade,
}

/// What a list knows of the pass in front of it. (Kept until the list is
/// reset: it may run more than once.)
#[derive(Default)]
pub(crate) struct Front {
    /// What its shaders were told to write, from its beginning on.
    pub(crate) written: Arc<Ranges>,
    /// They may have written anything.
    unknown: bool,
    /// What the pass reads.
    reads: Arc<Ranges>,
    pub(crate) open: Option<Open>,
    /// A table was asked for: none is made a second time.
    pub(crate) tried: bool,
    /// The card's copy of its budget, to be zeroed in front of it.
    pub(crate) zero: Option<ID3D12Resource>,
    /// That copy is zeroed in the list itself (`VICTORY_AB` turned the switch
    /// on while it was recorded): a pass in front would charge the last run's.
    pub(crate) zeroed_in_list: bool,
}

impl Front {
    /// Shaders of the list may write `len` bytes from title address `at` on.
    pub(crate) fn wrote(&mut self, at: u64, len: u64) {
        // (Nothing else holds it while the list is recorded.)
        Arc::make_mut(&mut self.written).add(at, len);
    }

    /// The pass reads `len` bytes from title address `at` on.
    pub(crate) fn read(&mut self, at: u64, len: u64) {
        Arc::make_mut(&mut self.reads).add(at, len);
    }

    /// Something was recorded that may write anything.
    pub(crate) fn unknown(&mut self) {
        self.unknown = true;
    }

    /// Why the record of `len` bytes at title address `at` cannot be read in
    /// front of the list, if so; but for what was written through another
    /// address of the same memory ([`Front::refuses_shown`]).
    pub(crate) fn refuses(&self, at: u64, len: u64) -> Option<No> {
        if self.unknown {
            return Some(No::Unknown);
        }
        self.written.touches(at, len).then_some(No::Written)
    }

    /// The same of its bytes at other addresses, `shown`. `many`: some are
    /// shown at very many addresses, which are not among those: anything
    /// written may be they.
    pub(crate) fn refuses_shown(&self, shown: &[(u64, u64)], many: bool) -> Option<No> {
        let written =
            many && !self.written.is_empty() || shown.iter().any(|&(at, len)| self.written.touches(at, len));
        written.then_some(No::Written)
    }

    /// What a submission has to know of it; `list`: the list's number for the
    /// report of a hang ([`crate::hang`]).
    pub(crate) fn said(&self, list: Option<u32>) -> Said {
        Said { pass: self.pass(list), reads: self.reads.clone(), written: self.written.clone(), unknown: self.unknown }
    }
}

/// What a submission knows of one of its lists ([`Front::said`]).
pub(crate) struct Said {
    pub(crate) pass: Option<Pass>,
    pub(crate) reads: Arc<Ranges>,
    pub(crate) written: Arc<Ranges>,
    pub(crate) unknown: bool,
}

impl Said {
    /// Takes the other addresses of what the pass reads to what it reads, by
    /// `shown` (`crate::inplace::bytes_shown_elsewhere`).
    pub(crate) fn show(&mut self, shown: impl Fn(u64, u64) -> (Vec<(u64, u64)>, bool)) {
        for (at, end) in self.reads.clone().iter() {
            let (elsewhere, many) = shown(at, end - at);
            if many {
                Arc::make_mut(&mut self.reads).add_all();
            }
            for (at, len) in elsewhere {
                Arc::make_mut(&mut self.reads).add(at, len);
            }
        }
    }
}

/// A table that is being filled.
pub(crate) struct Open {
    table: Table,
    clamp: &'static Clamp,
    /// The buffers a pass can read, all in all.
    srvs: usize,
    /// The table's address for the card.
    jobs: u64,
    /// The sources' addresses, in the order of the table's.
    sources: Vec<u64>,
    pub(crate) scratch: ID3D12Resource,
    budget: u64,
}

impl Open {
    /// The place of the clamped record of `kind` at `offset` of the host copy
    /// `id` (`source`), and whether its buffer is a new one of the pass.
    pub(crate) fn place(&mut self, (id, source): (u64, &ID3D12Resource), offset: u64, kind: u32) -> Result<(u64, bool), Refused> {
        match self.table.try_place(id, offset, kind) {
            Err(Refused::Buffer) => {}
            placed => return placed.map(|at| (at, false)),
        }
        // SAFETY: a live buffer.
        let at = unsafe { source.GetGPUVirtualAddress() };
        if id == 0 || !at.is_multiple_of(4) {
            return Err(Refused::Buffer);
        }
        // (Takes a place of the pass only if the record then has one too: the
        // caller keeps the buffer alive for those.)
        self.table.add_source(id, offset, kind)?;
        self.sources.push(at);
        self.table.try_place(id, offset, kind).map(|at| (at, true))
    }

    fn run(&self) -> Run {
        Run {
            clamp: self.clamp,
            srvs: self.srvs,
            jobs: self.jobs,
            count: self.table.len(),
            sources: self.sources.clone(),
            scratch: self.scratch.clone(),
            budget: self.budget,
        }
    }
}

/// What a table in front of a list needs: the pass's pipeline and this run's
/// shape of it. `None` while the pipeline is not made.
pub(crate) fn pass() -> Option<(&'static Clamp, usize)> {
    Some((super::batch_clamp()?, batch::Shape::current().sources))
}

/// A table of up to `jobs` jobs at `table` (its address for the card, mapped)
/// that puts its records into `scratch`.
///
/// # Safety
/// As [`Table::with_shape`]'s: [`batch::table_bytes`] of `jobs`.
pub(crate) unsafe fn open(
    (clamp, srvs): (&'static Clamp, usize),
    (table, at): (u64, *mut u8),
    jobs: u32,
    scratch: ID3D12Resource,
    budget: u64,
) -> Open {
    let shape = batch::Shape { jobs, sources: srvs, most: jobs, ..batch::Shape::current() };
    // SAFETY: the caller's.
    let table_of = unsafe { Table::with_shape(at, 0, &[], shape) };
    Open { table: table_of, clamp, srvs, jobs: table, sources: Vec::new(), scratch, budget }
}

/// What is recorded in front of a list for it.
pub(crate) struct Pass {
    /// The card's copy of its budget, in the common state, to be zeroed and
    /// left for unordered access.
    zero: Option<ID3D12Resource>,
    run: Option<Run>,
    /// The list, for the report of a hang.
    list: Option<u32>,
}

/// The pass over one list's table.
struct Run {
    clamp: &'static Clamp,
    srvs: usize,
    jobs: u64,
    count: u32,
    sources: Vec<u64>,
    scratch: ID3D12Resource,
    budget: u64,
}

impl Front {
    /// What is recorded in front of the list each time it runs, if anything.
    fn pass(&self, list: Option<u32>) -> Option<Pass> {
        let pass = Pass { zero: self.zero.clone(), run: self.open.as_ref().map(Open::run), list };
        (pass.zero.is_some() || pass.run.is_some()).then_some(pass)
    }
}

impl Pass {
    /// Whether it bounds records (else it only zeroes the list's budget).
    fn bounds(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.count > 0)
    }
}

/// The lists whose records `passes` bound, by their numbers for the report of
/// a hang (none without one); `None` if they bound none.
pub(crate) fn bound_for(passes: &[Pass]) -> Option<Vec<u32>> {
    let bounds = || passes.iter().filter(|p| p.bounds());
    bounds().next()?;
    Some(bounds().filter_map(|p| p.list).collect())
}

/// Of a list of a submission, what says where its pass may go ([`carriers`]).
pub(crate) struct Told<'a> {
    /// The part of the submission it is in.
    pub(crate) part: usize,
    /// Something is to be recorded in front of it.
    pub(crate) wants: bool,
    /// What its pass reads: none if it only zeroes the list's budget.
    pub(crate) reads: &'a Ranges,
    pub(crate) written: &'a Ranges,
    pub(crate) unknown: bool,
}

/// For each list of a submission, in order: the list whose prelude holds what
/// is recorded in front of it (`None`: nothing is). Its own, or with
/// `together` that of an earlier list of its part, the first that has
/// something recorded in front of it and from which on no list up to this one
/// can have written what its pass reads. (The card runs all lists of a part
/// in one call, and buffers keep their states within it.)
pub(crate) fn carriers(lists: &[Told], together: bool) -> Vec<Option<usize>> {
    let mut out = Vec::with_capacity(lists.len());
    let mut carrier: Option<usize> = None;
    for (k, list) in lists.iter().enumerate() {
        if carrier.is_some_and(|c| lists[c].part != list.part) {
            carrier = None;
        }
        if !list.wants {
            out.push(None);
            continue;
        }
        let shared = carrier.filter(|&c| {
            together
                && (list.reads.is_empty() || lists[c..k].iter().all(|before| !before.unknown && !before.written.meets(list.reads)))
        });
        if shared.is_none() {
            carrier = Some(k);
        }
        out.push(carrier);
    }
    out
}

/// Records `passes` into the prelude `l`, behind a wait for all shader writes:
/// the budgets zeroed, then each table's pass. What comes back is the barriers
/// that make the records readable as arguments, for the caller to record
/// before the lists begin.
pub(crate) fn record(l: &ID3D12GraphicsCommandList, passes: &[Pass]) -> Vec<D3D12_RESOURCE_BARRIER> {
    let (mut before, mut after) = (Vec::with_capacity(2 * passes.len() + 1), Vec::with_capacity(passes.len()));
    for card in passes.iter().filter_map(|p| p.zero.as_ref()) {
        // (`HostList::make_card_budget` asked the same of its own list.)
        let Ok(list2) = l.cast::<ID3D12GraphicsCommandList2>() else {
            crate::host::fail(format_args!("no list that zeroes a budget of indirect work"));
        };
        // SAFETY: a live buffer.
        let at = unsafe { card.GetGPUVirtualAddress() };
        let zeros = [0u64, 4, 8, 12, 16].map(|offset| D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: at + offset, Value: 0 });
        // SAFETY: an open list; the buffer is its list's own, in the common
        // state when the list is not running: promoted to the copy destination.
        unsafe { list2.WriteBufferImmediate(zeros.len() as u32, zeros.as_ptr(), None) };
        before.push(transition(card, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
    }
    let runs = || passes.iter().filter_map(|p| p.run.as_ref());
    for run in runs() {
        before.push(transition(&run.scratch, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
        after.push(transition(&run.scratch, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT));
    }
    if !after.is_empty() {
        before.push(uav_barrier());
    }
    if before.is_empty() {
        return after;
    }
    // SAFETY: an open list; our root signature and pipeline; live buffers (the
    // lists hold them until they are reset): the sources and the tables are
    // read in the common state (promoted).
    unsafe {
        crate::barstat::rb(l, &before);
        let mut bound = None;
        for run in runs().filter(|run| run.count > 0) {
            #[cfg(feature = "diagnostics")]
            crate::copystat::add(crate::copystat::C::IndirectBounded, 1);
            if bound != Some(std::ptr::from_ref(run.clamp)) {
                l.SetComputeRootSignature(&run.clamp.root);
                l.SetPipelineState(&run.clamp.pso);
                bound = Some(std::ptr::from_ref(run.clamp));
            }
            for i in 0..run.srvs {
                // (A source there is none of is the first again, which no job
                // names.)
                let source = run.sources.get(i).or(run.sources.first()).copied().unwrap_or(0);
                l.SetComputeRootShaderResourceView(i as u32, source);
            }
            let n = run.srvs as u32;
            l.SetComputeRootShaderResourceView(n, run.jobs);
            l.SetComputeRootUnorderedAccessView(n + 1, run.scratch.GetGPUVirtualAddress());
            l.SetComputeRootUnorderedAccessView(n + 2, run.budget);
            l.Dispatch(run.count.div_ceil(64), 1, 1);
        }
    }
    after
}

/// Since the last line: executions that read from a table in front of their
/// list; what preludes hold ([`Held`]); preludes that would not be there
/// without any of that; and the executions refused, by [`No`].
static COUNTS: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];

pub(crate) fn read_from_one() {
    COUNTS[0].fetch_add(1, Ordering::Relaxed);
}

/// What the preludes of a submission hold.
#[derive(Debug, Default, PartialEq, Eq)]
struct Held {
    /// The lists whose records are bounded there: a dispatch each.
    lists: u64,
    /// The lists that only have their budget zeroed there.
    zeroed: u64,
    /// The preludes with such dispatches.
    preludes: u64,
}

fn held(preludes: &[Vec<Pass>]) -> Held {
    let passes = || preludes.iter().flatten();
    Held {
        lists: passes().filter(|p| p.bounds()).count() as u64,
        zeroed: passes().filter(|p| !p.bounds()).count() as u64,
        preludes: preludes.iter().filter(|passes| passes.iter().any(Pass::bounds)).count() as u64,
    }
}

/// A submission's passes, by the prelude they are recorded into.
pub(crate) fn recorded(preludes: &[Vec<Pass>]) {
    let held = held(preludes);
    for (count, n) in COUNTS[1..4].iter().zip([held.lists, held.zeroed, held.preludes]) {
        count.fetch_add(n, Ordering::Relaxed);
    }
}

/// A prelude holds nothing but passes of ours: there would be none without.
pub(crate) fn prelude_for_this() {
    COUNTS[4].fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn refused(why: No) {
    COUNTS[5 + why as usize].fetch_add(1, Ordering::Relaxed);
}

/// The frame line, per frame of the last `frames`.
pub(super) fn line(frames: f64) {
    if !tracks() {
        return;
    }
    let [read, lists, zeroed, preludes, for_this, written, unknown, full, unmade] =
        COUNTS.each_ref().map(|n| n.swap(0, Ordering::Relaxed) as f64 / frames);
    tracing::info!(
        "indirect argument checks in front of lists per frame (VICTORY_INDIRECT_BATCH_FRONT={}): {lists:.1} passes, one \
         a list, in {preludes:.1} preludes; {zeroed:.1} more lists only had their budget zeroed there; {for_this:.1} \
         preludes are there for nothing else; {read:.0} executions read from the passes; not read there: {written:.0} \
         written earlier in their list, {unknown:.0} behind a shader whose stores are not all known or a copy, \
         {full:.0} for a full table, {unmade:.0} without a table",
        level()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranges(of: &[(u64, u64)]) -> Ranges {
        let mut r = Ranges::default();
        of.iter().for_each(|&(at, len)| r.add(at, len));
        r
    }

    #[test]
    fn ranges_join_and_are_found() {
        let mut r = ranges(&[(0x1000, 0x100), (0x3000, 0x100)]);
        assert_eq!(r.iter().collect::<Vec<_>>(), [(0x1000, 0x1100), (0x3000, 0x3100)]);
        // Inside, end to end, across both.
        r.add(0x1040, 0x10);
        r.add(0x1100, 0x100);
        assert_eq!(r.iter().collect::<Vec<_>>(), [(0x1000, 0x1200), (0x3000, 0x3100)]);
        for (at, touched) in [(0xff0, false), (0xff5, true), (0x11f4, true), (0x1200, false), (0x2ff4, false), (0x2ff5, true), (0x3100, false)] {
            assert_eq!(r.touches(at, 12), touched, "{at:#x}");
        }
        r.add(0x1200, 0x1e00);
        assert_eq!(r.iter().collect::<Vec<_>>(), [(0x1000, 0x3100)]);
        r.add(0x5000, 0);
        assert!(!r.touches(0x5000, 4));
        // A range over several takes them all in.
        let mut r = ranges(&[(0x10, 4), (0x20, 4), (0x30, 4), (0x80, 4)]);
        r.add(0x12, 0x20);
        assert_eq!(r.iter().collect::<Vec<_>>(), [(0x10, 0x34), (0x80, 0x84)]);
    }

    /// Past the pieces it keeps, everything counts as touched.
    #[test]
    fn too_many_ranges_are_all_of_memory() {
        let mut r = Ranges::default();
        for i in 0..=Ranges::MOST as u64 {
            assert!(!r.touches(0x8000_0000, 12));
            r.add(i * 0x100, 0x10);
        }
        assert!(r.touches(0x8000_0000, 12) && !r.is_empty());
        assert!(r.meets(&ranges(&[(0x9000_0000, 4)])));
        assert!(!r.meets(&Ranges::default()) && !Ranges::default().meets(&r));
    }

    #[test]
    fn ranges_meet_by_bytes_they_share() {
        let a = ranges(&[(0x1000, 0x100), (0x4000, 0x10)]);
        assert!(a.meets(&ranges(&[(0x10ff, 1)])));
        assert!(ranges(&[(0x0, 0x10), (0x50, 0x10), (0x400c, 12)]).meets(&a));
        assert!(!a.meets(&ranges(&[(0x1100, 0x2f00), (0x4010, 12)])));
    }

    /// The title's three culling dispatches: the records of the first two are
    /// as they were when the list began; the third reads what they wrote.
    #[test]
    fn a_record_written_earlier_in_the_list_is_not_read_in_front_of_it() {
        let mut f = Front::default();
        assert_eq!(f.refuses(0x2000, 12), None);
        assert_eq!(f.refuses_shown(&[(0x2040, 12)], true), None, "nothing is written yet, wherever it is shown");
        f.wrote(0x2040, 0x40);
        assert_eq!(f.refuses(0x2000, 12), None);
        assert_eq!(f.refuses(0x2040, 12), Some(No::Written));
        assert_eq!(f.refuses(0x2038, 12), Some(No::Written), "its last word");
        // Written at another address the title shows the same memory at.
        assert_eq!(f.refuses(0x9000, 12), None);
        assert_eq!(f.refuses_shown(&[(0x2040, 12)], false), Some(No::Written));
        assert_eq!(f.refuses_shown(&[(0x2080, 12)], false), None);
        // At very many, which are not looked through.
        assert_eq!(f.refuses_shown(&[], true), Some(No::Written));
        // From a shader on whose stores the list was not told of: none.
        f.unknown();
        assert_eq!(f.refuses(0x2000, 12), Some(No::Unknown));
    }

    /// A list that runs twice is checked twice: what it knows of its checks
    /// is there for each run, and what it writes for the lists behind either.
    #[test]
    fn a_list_s_checks_are_there_each_time_it_runs() {
        use super::super::tests::WarpHarness;
        let Some(warp) = WarpHarness::new() else {
            return;
        };
        let mut f = Front { zero: Some(warp.default_uav(256)), ..Front::default() };
        f.read(0x1000, 12);
        f.wrote(0x2000, 12);
        for _ in 0..2 {
            let said = f.said(Some(7));
            let pass = said.pass.expect("its budget is zeroed in front of each run");
            assert!(pass.zero.is_some() && pass.run.is_none() && pass.list == Some(7));
            assert!(said.reads.touches(0x1000, 4) && said.written.touches(0x2000, 4) && !said.unknown);
        }
        f.unknown();
        assert!(f.said(None).unknown);
        assert!(Front::default().said(None).pass.is_none());
    }

    /// What lists ahead may write at any address the memory is shown at.
    #[test]
    fn a_pass_reads_its_records_at_every_address() {
        let mut f = Front::default();
        f.read(0x1000, 12);
        f.read(0x5000, 12);
        let mut said = f.said(None);
        said.show(|at, len| if at == 0x1000 { (vec![(at + 0x8000, len)], false) } else { (Vec::new(), false) });
        assert_eq!(said.reads.iter().collect::<Vec<_>>(), [(0x1000, 0x100c), (0x5000, 0x500c), (0x9000, 0x900c)]);
        assert_eq!(f.reads.pieces(), 2, "the list's own are as they were");
        // At very many: whatever an earlier list wrote may be it.
        let mut said = f.said(None);
        said.show(|at, _| (Vec::new(), at == 0x5000));
        assert!(said.reads.meets(&ranges(&[(0x7000_0000, 4)])));
        assert!(!said.reads.meets(&Ranges::default()));
    }

    /// The switch is refused where no record would be read in front of its
    /// list.
    #[test]
    fn it_takes_mode_4() {
        assert_eq!(refused_with(true, false, false), None);
        assert!(refused_with(false, false, false).is_some());
        assert!(refused_with(true, true, false).is_some());
        assert!(refused_with(true, false, true).is_some());
    }

    /// What is recorded in front of two lists: each list's budget zeroed (it
    /// held what the run before spent) and its table's records bounded, of
    /// buffers the table took one by one, by a pass as wide as its jobs; left
    /// readable as arguments.
    #[test]
    fn warp_passes_of_two_lists_stand_side_by_side() {
        use super::super::tests::WarpHarness;
        let Some(mut warp) = WarpHarness::new() else {
            return;
        };
        const SLOT: u64 = batch::SLOT as u64;
        let shape = batch::Shape::NARROW;
        let clamp: &'static Clamp = Box::leak(Box::new(
            super::super::make_from(&warp.device, &shape.source()).expect("the batched clamp must compile on WARP"),
        ));
        // Three buffers of 64 dispatch records, 16 bytes apart: 1 to 64
        // groups, times the buffer's number.
        let sources: Vec<_> = (1..=3u32)
            .map(|b| {
                let s = warp.shared_buffer(1024);
                for i in 0..64u32 {
                    for (w, word) in [1 + i, b, 1, 0].into_iter().enumerate() {
                        // SAFETY: inside the mapping.
                        unsafe { s.1.cast::<u32>().add((i * 4) as usize + w).write_volatile(word) };
                    }
                }
                s
            })
            .collect();
        // List 0: 90 records of buffers 3 and 1; list 1: one of buffer 2.
        let wanted: [Vec<(u64, u64)>; 2] = [(0..90).map(|i| (if i % 2 == 0 { 3 } else { 1 }, i / 2)).collect(), vec![(2, 63)]];
        let budgets = [warp.default_uav(256), warp.default_uav(256)];
        let scratches = [warp.default_uav(128 * SLOT), warp.default_uav(128 * SLOT)];
        let tables = [0, 1].map(|_| warp.shared_buffer(batch::table_bytes(128)));
        let (back, back_ptr, _) = warp.shared_buffer(8192);
        for round in 0..2 {
            let passes: Vec<Pass> = (0..2)
                .map(|k| {
                    // SAFETY: live buffers; the mapped table of that many bytes.
                    let mut front = unsafe {
                        let budget = budgets[k].GetGPUVirtualAddress();
                        let table = (tables[k].2, tables[k].1);
                        Front {
                            open: Some(open((clamp, shape.sources), table, 128, scratches[k].clone(), budget)),
                            zero: Some(budgets[k].clone()),
                            ..Front::default()
                        }
                    };
                    let open = front.open.as_mut().unwrap();
                    for (n, &(id, record)) in wanted[k].iter().enumerate() {
                        let source = (id, &sources[id as usize - 1].0);
                        let new = wanted[k][..n].iter().all(|w| w.0 != id);
                        assert_eq!(open.place(source, record * 16, 2), Ok((n as u64 * SLOT, new)));
                    }
                    front.pass(Some(k as u32)).unwrap()
                })
                .collect();
            assert_eq!(bound_for(&passes), Some(vec![0, 1]));
            let after = record(&warp.list, &passes);
            assert_eq!(after.len(), 2);
            // SAFETY: an open list, live buffers in the states `record` says.
            unsafe {
                warp.list.ResourceBarrier(&after);
                for k in 0..2 {
                    let (s, b) = (&scratches[k], &budgets[k]);
                    use crate::barstat::rb;
                    rb(&warp.list, &[
                        transition(s, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT, D3D12_RESOURCE_STATE_COPY_SOURCE),
                        transition(b, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE),
                    ]);
                    warp.list.CopyBufferRegion(&back, k as u64 * 4096, s, 0, 90 * SLOT);
                    warp.list.CopyBufferRegion(&back, k as u64 * 4096 + 4000, b, 0, 20);
                    rb(&warp.list, &[
                        transition(s, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COMMON),
                        transition(b, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COMMON),
                    ]);
                }
            }
            warp.submit_and_wait();
            for (k, wanted) in wanted.iter().enumerate() {
                // SAFETY: the list has run; inside the mapping.
                let word = |at: usize| unsafe { back_ptr.byte_add(k * 4096 + at).cast::<u32>().read_volatile() };
                let mut spent = 0;
                for (n, &(id, record)) in wanted.iter().enumerate() {
                    let at = n * SLOT as usize;
                    let groups = [1 + record as u32, id as u32, 1];
                    assert_eq!([word(at), word(at + 4), word(at + 8)], groups, "round {round}, list {k}, record {n}");
                    spent += groups[0] * groups[1] * 64;
                }
                assert_eq!(word(4000), spent, "round {round}, list {k}: its own budget, from nothing");
            }
        }
        // Nothing to bound: the budgets alone.
        let front = Front { zero: Some(budgets[0].clone()), ..Front::default() };
        let pass = front.pass(Some(3)).unwrap();
        assert!(record(&warp.list, std::slice::from_ref(&pass)).is_empty());
        assert_eq!(bound_for(std::slice::from_ref(&pass)), None);
        warp.submit_and_wait();
        // Counted apart: the passes, the budgets alone, the preludes with
        // passes.
        let bounding = || {
            // SAFETY: as above; nothing is recorded with it.
            let mut open = unsafe { open((clamp, shape.sources), (tables[0].2, tables[0].1), 128, scratches[0].clone(), 0) };
            open.place((1, &sources[0].0), 0, 2).unwrap();
            Front { open: Some(open), ..Front::default() }.pass(None).unwrap()
        };
        let zeroing = || front.pass(None).unwrap();
        let preludes = [vec![bounding(), zeroing(), bounding()], vec![], vec![zeroing()], vec![bounding()]];
        assert_eq!(held(&preludes), Held { lists: 3, zeroed: 2, preludes: 2 });
        assert_eq!(held(&[]), Held::default());
    }

    /// A table takes the buffers its pass reads as their records come, and as
    /// many as it can read.
    #[test]
    fn a_table_takes_buffers_until_its_pass_reads_no_more() {
        use super::super::tests::WarpHarness;
        let Some(warp) = WarpHarness::new() else {
            return;
        };
        let clamp: &'static Clamp =
            Box::leak(Box::new(super::super::make_from(&warp.device, &batch::Shape::NARROW.source()).unwrap()));
        let buffers: Vec<_> = (0..6).map(|_| warp.shared_buffer(256).0).collect();
        let table = warp.shared_buffer(batch::table_bytes(5));
        // SAFETY: the mapped table of that many bytes.
        let mut open = unsafe { open((clamp, 4), (table.2, table.1), 5, buffers[5].clone(), 0) };
        for id in 1..=4u64 {
            assert_eq!(open.place((id, &buffers[id as usize - 1]), 0, 2), Ok(((id - 1) * u64::from(batch::SLOT), true)));
        }
        assert_eq!(open.place((5, &buffers[4]), 0, 2), Err(Refused::Buffer), "four buffers");
        assert_eq!(open.place((2, &buffers[1]), 0, 2), Ok((u64::from(batch::SLOT), false)), "known");
        assert_eq!(open.place((0, &buffers[4]), 0, 2), Err(Refused::Buffer), "no buffer");
        assert_eq!(open.place((2, &buffers[1]), 2, 2), Err(Refused::Record));
        assert_eq!(open.place((2, &buffers[1]), 16, 2), Ok((4 * u64::from(batch::SLOT), false)));
        assert_eq!(open.place((2, &buffers[1]), 32, 2), Err(Refused::Full), "five records");
        assert_eq!(open.run().count, 5);
        assert_eq!(open.run().sources.len(), 4);
    }

    /// A buffer whose record the table does not take has no place in it, so
    /// that its next record finds it new (who places it keeps it alive then).
    #[test]
    fn a_record_refused_takes_no_buffer() {
        use super::super::tests::WarpHarness;
        let Some(warp) = WarpHarness::new() else {
            return;
        };
        let clamp: &'static Clamp =
            Box::leak(Box::new(super::super::make_from(&warp.device, &batch::Shape::NARROW.source()).unwrap()));
        let buffers: Vec<_> = (0..4).map(|_| warp.shared_buffer(256).0).collect();
        let table = warp.shared_buffer(batch::table_bytes(2));
        // SAFETY: the mapped table of that many bytes.
        let mut open = unsafe { open((clamp, 4), (table.2, table.1), 2, buffers[3].clone(), 0) };
        // No record of a buffer (its place, its kind).
        assert_eq!(open.place((1, &buffers[0]), 2, 2), Err(Refused::Record));
        assert_eq!(open.place((1, &buffers[0]), 0, 3), Err(Refused::Record));
        assert_eq!(open.run().sources.len(), 0);
        assert_eq!(open.place((1, &buffers[0]), 0, 2), Ok((0, true)), "new still");
        assert_eq!(open.place((1, &buffers[0]), 16, 2), Ok((u64::from(batch::SLOT), false)));
        // A full table.
        assert_eq!(open.place((2, &buffers[1]), 0, 2), Err(Refused::Full));
        assert_eq!(open.run().sources.len(), 1);
    }

    struct List {
        part: usize,
        wants: bool,
        reads: Ranges,
        written: Ranges,
        unknown: bool,
    }

    /// A list whose pass reads `reads`, its shaders told to write `written`.
    fn list(reads: &[(u64, u64)], written: &[(u64, u64)]) -> List {
        List { part: 0, wants: !reads.is_empty(), reads: ranges(reads), written: ranges(written), unknown: false }
    }

    fn places(lists: &[List], together: bool) -> Vec<Option<usize>> {
        let told: Vec<Told> = lists
            .iter()
            .map(|l| Told { part: l.part, wants: l.wants, reads: &l.reads, written: &l.written, unknown: l.unknown })
            .collect();
        carriers(&told, together)
    }

    #[test]
    fn lists_share_a_place_until_one_writes_what_the_next_reads() {
        const A: (u64, u64) = (0x1000, 12);
        const B: (u64, u64) = (0x2000, 12);
        let none: &[(u64, u64)] = &[];
        // Nothing written between them: all in front of the first with a pass.
        let free = || vec![list(none, none), list(&[A], none), list(none, none), list(&[B], none), list(&[A, B], none)];
        assert_eq!(places(&free(), true), [None, Some(1), None, Some(1), Some(1)]);
        assert_eq!(places(&free(), false), [None, Some(1), None, Some(3), Some(4)]);
        // The list that carries the pass writes what the third reads, the
        // third begins a new place, and what it writes itself counts only for
        // those behind it.
        let lists = [list(&[A], &[B]), list(&[A], none), list(&[B], &[A]), list(&[B], none), list(&[A], none)];
        assert_eq!(places(&lists, true), [Some(0), Some(0), Some(2), Some(2), Some(4)]);
        // A list without a pass writes all the same, and one that did before
        // the place does not count.
        let lists = [list(none, &[A]), list(&[A], none), list(none, &[B]), list(&[B], none)];
        assert_eq!(places(&lists, true), [None, Some(1), None, Some(3)]);
    }

    /// A list whose writes are not known lets none behind it pass in front of
    /// it, and may be in front of others itself.
    #[test]
    fn a_list_whose_writes_are_not_known_ends_a_place() {
        const A: (u64, u64) = (0x1000, 12);
        let mut lists = [list(&[A], &[]), list(&[], &[]), list(&[A], &[])];
        lists[1].unknown = true;
        assert_eq!(places(&lists, true), [Some(0), None, Some(2)]);
        let mut lists = [list(&[A], &[]), list(&[A], &[]), list(&[A], &[])];
        lists[0].unknown = true;
        assert_eq!(places(&lists, true), [Some(0), Some(1), Some(1)]);
        lists[1].unknown = true;
        assert_eq!(places(&lists, true), [Some(0), Some(1), Some(2)]);
    }

    /// Not across the parts of a submission (calls of the queue of their own),
    /// and a list that only has its budget zeroed goes with whoever is there.
    #[test]
    fn a_place_is_one_part_s_and_budgets_go_anywhere_in_it() {
        const A: (u64, u64) = (0x1000, 12);
        let mut lists = [list(&[A], &[]), list(&[A], &[]), list(&[A], &[])];
        lists[1].part = 1;
        lists[2].part = 1;
        assert_eq!(places(&lists, true), [Some(0), Some(1), Some(1)]);
        let mut lists = [list(&[A], &[A]), list(&[], &[A]), list(&[A], &[])];
        lists[0].unknown = true;
        lists[1].wants = true;
        assert_eq!(places(&lists, true), [Some(0), Some(0), Some(2)]);
        let mut lists = [list(&[], &[]), list(&[A], &[])];
        lists[0].wants = true;
        assert_eq!(places(&lists, true), [Some(0), Some(0)]);
    }
}
