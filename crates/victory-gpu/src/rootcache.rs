//! What a host list was last given for its root parameters and its vertex and
//! index buffers, so that a draw that sets the same value again records
//! nothing (`VICTORY_STATE_CACHE=1`; off by default: every call is recorded,
//! as before).
//!
//! A title draws 6,000 to 13,000 times a frame and each draw set every
//! stage's root constants, root views, one-view tables and vertex and index
//! buffers again, most of them to the value they had; the driver copies each
//! call into the list (mandy's CPU profile: a quarter of the recording
//! threads' running time, in `memmove` inside the driver). Every root
//! parameter of ours is volatile (`pipeline::host`), so a value set again
//! tells the card nothing new.
//!
//! Ported from jaxe (`rootcache.rs` at d284ef9, GPL-3.0); the key by list, the
//! counts and the line are ours. Darner's `root_args.rs` (GPL-3.0) does the
//! graphics side alone and forgets it around indirect executions. Ours does
//! not: the command signatures we make hold one draw or dispatch argument and
//! nothing else (`draw::host_signature`), so an execution leaves the root
//! arguments and the buffers as they were.
//!
//! The cache is part of the title list's [`crate::draw::State`]. It holds for
//! one recording of one host list: [`Cache::follow`] clears it when it is
//! asked about another one, and a new `State` (a list handed over for its
//! submission), the title's reset, `ClearState` and `State::replay` (a list
//! cut, or a pass of ours that set what it wanted) start it empty. What the
//! cache must be told besides:
//!
//! * a root signature set on a side (graphics or compute) drops the root
//!   arguments of that side ([`Cache::side_changed`]). Passes of ours that set
//!   one make the state set its own again at the next bind (`host_roots` is
//!   zeroed), which comes here;
//! * descriptor heaps set drop both sides ([`Cache::heaps_changed`]): the
//!   root signatures are set again after them;
//! * a root constant set by itself ([`Cache::constant_set`]) and a vertex
//!   buffer set by itself ([`Cache::vertex_set`]) drop what they overwrote.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The root parameters a signature can have (it has 64 dwords, a parameter
/// costs at least one); one a cache does not hold is always recorded.
const PARAMS: usize = 64;

/// What the calls are counted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `Set*Root32BitConstants`.
    Constants,
    /// `Set*RootConstantBufferView`.
    Cbv,
    /// `Set*RootShaderResourceView`.
    Srv,
    /// `Set*RootUnorderedAccessView`.
    Uav,
    /// `Set*RootDescriptorTable`.
    Table,
    /// `IASetVertexBuffers`.
    Vertex,
    /// `IASetIndexBuffer`.
    Index,
}

/// The kinds, as counted.
const KINDS: [&str; 7] = [
    "root constants",
    "root CBVs",
    "root SRVs",
    "root UAVs",
    "tables",
    "vertex buffers",
    "index buffers",
];

/// Counted beside the kinds: descriptor heaps set, root signatures set, and
/// draws that kept both (and their pipeline) though the list's epoch had
/// moved since the draw before ([`Cache::drew`]).
const OTHERS: usize = 3;

/// Calls recorded and calls left out, by [`Kind`], and [`OTHERS`], of the
/// recordings that are over (a cache gives its counts here when it is cleared
/// or dropped).
static ISSUED: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
static SKIPPED: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
static OTHER: [AtomicU64; OTHERS] = [const { AtomicU64::new(0) }; OTHERS];

/// Whether the cache is on (`VICTORY_STATE_CACHE=1`).
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_STATE_CACHE")
}

/// With the frame-rate line, once 600 frames came together: the calls
/// recorded and left out per frame. Nothing with the cache off. (A list's
/// counts come in when it is let go, a frame or so late.)
pub(crate) fn line(frames: f64) {
    static FRAMES: std::sync::Mutex<f64> = std::sync::Mutex::new(0.0);
    let frames = {
        let mut sum = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
        *sum += frames;
        if *sum < 600.0 {
            return;
        }
        std::mem::take(&mut *sum)
    };
    let issued = ISSUED.each_ref().map(|c| c.swap(0, Relaxed));
    let skipped = SKIPPED.each_ref().map(|c| c.swap(0, Relaxed));
    let [heaps, roots, kept] = OTHER.each_ref().map(|c| c.swap(0, Relaxed) as f64 / frames);
    if let Some(text) = told(frames, &issued, &skipped) {
        tracing::info!(
            "state cache per frame over {frames:.0} frames (VICTORY_STATE_CACHE=1): {text}; {heaps:.0} heap changes, \
             {roots:.0} root signatures set, {kept:.0} draws kept heaps, root signature and pipeline over a new epoch"
        );
    }
}

/// The counts as [`line`] says them; `None` with nothing counted.
fn told(frames: f64, issued: &[u64; 7], skipped: &[u64; 7]) -> Option<String> {
    let (made, left): (u64, u64) = (issued.iter().sum(), skipped.iter().sum());
    if made + left == 0 {
        return None;
    }
    let kinds = KINDS
        .iter()
        .zip(issued.iter().zip(skipped))
        .map(|(kind, (i, s))| format!("{kind} {:.0} made {:.0} left out", *i as f64 / frames, *s as f64 / frames))
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "{:.0} of {:.0} calls left out ({:.0} %): {kinds}",
        left as f64 / frames,
        (made + left) as f64 / frames,
        left as f64 * 100.0 / (made + left) as f64
    ))
}

/// What a root parameter that is not constants was last given: the kind of
/// call, and the GPU address or descriptor handle.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Given {
    /// 0: nothing known.
    kind: u8,
    value: u64,
}

/// One side of the list: graphics or compute.
struct Side {
    given: [Given; PARAMS],
    /// Root constants by parameter, the dwords last set; `known` has a bit
    /// for each parameter whose entry is current.
    constants: Vec<Vec<u32>>,
    known: u64,
}

impl Default for Side {
    fn default() -> Self {
        Side { given: [Given::default(); PARAMS], constants: Vec::new(), known: 0 }
    }
}

impl Side {
    fn clear(&mut self) {
        self.given = [Given::default(); PARAMS];
        self.known = 0;
    }
}

/// A vertex buffer view: address, size, stride.
pub(crate) type VertexView = (u64, u32, u32);

/// An index buffer view: address, size, format.
pub(crate) type IndexView = (u64, u32, i32);

#[derive(Default)]
pub(crate) struct Cache {
    /// The switch as the last call saw it.
    seen: bool,
    /// The host list and the recording of it this holds for
    /// (`HostList::begun`).
    list: (usize, u64),
    /// The list's epoch at the draw before ([`Cache::drew`]; 0: none).
    epoch: u64,
    /// Graphics, compute.
    sides: [Side; 2],
    vertex: [VertexView; 32],
    /// The slots of `vertex` that are current.
    vertex_known: u32,
    index: Option<IndexView>,
    issued: [u64; 7],
    skipped: [u64; 7],
    other: [u64; OTHERS],
    /// For tests of what holds a cache: on, whatever the environment says.
    #[cfg(test)]
    forced: bool,
}

impl Drop for Cache {
    fn drop(&mut self) {
        self.give();
    }
}

impl Cache {
    /// Gives the counts to the totals.
    fn give(&mut self) {
        let counts = self.issued.iter_mut().zip(&ISSUED);
        let counts = counts.chain(self.skipped.iter_mut().zip(&SKIPPED));
        for (count, total) in counts.chain(self.other.iter_mut().zip(&OTHER)) {
            if *count != 0 {
                total.fetch_add(std::mem::take(count), Relaxed);
            }
        }
    }

    /// Before a binding is recorded into `list` (the host list's address and
    /// the number of its recording): sees the switch, as it is now, and the
    /// list. A change of either clears the cache: what it holds is not what
    /// the list has. Whether the cache is on.
    pub(crate) fn sync(&mut self, list: (usize, u64)) -> bool {
        #[cfg(test)]
        let now = on() || self.forced;
        #[cfg(not(test))]
        let now = on();
        self.follow(now, list);
        now
    }

    fn follow(&mut self, now: bool, list: (usize, u64)) {
        if (now, list) != (self.seen, self.list) {
            self.clear();
            (self.seen, self.list) = (now, list);
        }
    }

    /// For tests of what holds a cache: on, whatever the environment says.
    #[cfg(test)]
    pub(crate) fn on_for_test(&mut self) {
        (self.seen, self.forced) = (true, true);
    }

    /// For tests: the calls recorded and left out since the cache was last
    /// cleared.
    #[cfg(test)]
    pub(crate) fn counts(&self) -> (u64, u64) {
        (self.issued.iter().sum(), self.skipped.iter().sum())
    }

    /// The host list has nothing set (a new list, or one a pass of ours
    /// used with no care for what was set).
    pub(crate) fn clear(&mut self) {
        self.give();
        self.epoch = 0;
        for side in &mut self.sides {
            side.clear();
        }
        self.vertex_known = 0;
        self.index = None;
    }

    /// A root signature was set on a side: its arguments are gone.
    pub(crate) fn side_changed(&mut self, compute: bool) {
        self.sides[usize::from(compute)].clear();
        self.other[1] += u64::from(self.seen);
    }

    /// A pass of ours set a compute root signature of its own: the compute
    /// side's arguments are gone.
    pub(crate) fn compute_lost(&mut self) {
        self.sides[1].clear();
    }

    /// Descriptor heaps were set: tables are not kept, and the root
    /// signatures are set again after, so the arguments are gone.
    pub(crate) fn heaps_changed(&mut self) {
        for side in &mut self.sides {
            side.clear();
        }
        self.other[0] += u64::from(self.seen);
    }

    /// A draw is about to be bound with the list's epoch at `epoch`: counted
    /// if that moved since the draw before (without the cache the draw then
    /// sets its heaps, its root signature and its pipeline again).
    pub(crate) fn drew(&mut self, epoch: u64) {
        let before = std::mem::replace(&mut self.epoch, epoch);
        self.other[2] += u64::from(self.seen && before != 0 && before != epoch);
    }

    /// One root constant of `param` was set by itself.
    pub(crate) fn constant_set(&mut self, compute: bool, param: u32) {
        if let Some(bit) = 1u64.checked_shl(param).filter(|_| (param as usize) < PARAMS) {
            self.sides[usize::from(compute)].known &= !bit;
        }
    }

    /// A vertex buffer was set by itself, not through [`Cache::vertex`].
    pub(crate) fn vertex_set(&mut self, slot: u32) {
        self.vertex_known &= !(1u32.checked_shl(slot).unwrap_or(0));
    }

    fn count(&mut self, kind: Kind, issue: bool) -> bool {
        let at = kind as usize;
        if issue {
            self.issued[at] += 1;
        } else {
            self.skipped[at] += 1;
        }
        issue
    }

    /// Whether to record `Set*Root32BitConstants(param, values.len(), values, 0)`.
    pub(crate) fn constants(&mut self, compute: bool, param: u32, values: &[u32]) -> bool {
        if !self.seen || param as usize >= PARAMS {
            return true;
        }
        let side = &mut self.sides[usize::from(compute)];
        if side.constants.is_empty() {
            side.constants.resize_with(PARAMS, Vec::new);
        }
        let bit = 1u64 << param;
        let held = &mut side.constants[param as usize];
        if side.known & bit != 0 && held.as_slice() == values {
            return self.count(Kind::Constants, false);
        }
        held.clear();
        held.extend_from_slice(values);
        side.known |= bit;
        self.count(Kind::Constants, true)
    }

    /// Whether to record a root view or a table (`kind`) of `param` with
    /// `value` (a GPU address or a descriptor handle).
    pub(crate) fn descriptor(&mut self, compute: bool, kind: Kind, param: u32, value: u64) -> bool {
        if !self.seen || param as usize >= PARAMS {
            return true;
        }
        let given = Given { kind: kind as u8 + 1, value };
        let slot = &mut self.sides[usize::from(compute)].given[param as usize];
        if *slot == given {
            return self.count(kind, false);
        }
        *slot = given;
        self.count(kind, true)
    }

    /// Whether to record `IASetVertexBuffers(0, views)`.
    pub(crate) fn vertex(&mut self, views: &[VertexView]) -> bool {
        if !self.seen || views.len() > self.vertex.len() {
            return true;
        }
        let all = if views.len() == 32 { u32::MAX } else { (1u32 << views.len()) - 1 };
        if self.vertex_known & all == all && self.vertex[..views.len()] == *views {
            return self.count(Kind::Vertex, false);
        }
        self.vertex[..views.len()].copy_from_slice(views);
        self.vertex_known |= all;
        self.count(Kind::Vertex, true)
    }

    /// Whether to record `IASetIndexBuffer(view)`.
    pub(crate) fn index(&mut self, view: IndexView) -> bool {
        if !self.seen {
            return true;
        }
        if self.index == Some(view) {
            return self.count(Kind::Index, false);
        }
        self.index = Some(view);
        self.count(Kind::Index, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cache that is on, whatever the environment says.
    fn cache() -> Cache {
        let mut c = Cache::default();
        c.seen = true;
        c
    }

    #[test]
    fn constants_equal_are_skipped_and_changed_are_recorded() {
        let mut c = cache();
        assert!(c.constants(false, 3, &[1, 2, 3]));
        assert!(!c.constants(false, 3, &[1, 2, 3]));
        assert!(c.constants(false, 3, &[1, 2, 4]));
        assert!(!c.constants(false, 3, &[1, 2, 4]));
        // Another count of the same parameter is another call.
        assert!(c.constants(false, 3, &[1, 2]));
        // Another parameter, another side.
        assert!(c.constants(false, 4, &[1, 2]));
        assert!(c.constants(true, 3, &[1, 2]));
        assert!(!c.constants(true, 3, &[1, 2]));
        assert_eq!((c.issued[0], c.skipped[0]), (5, 3));
    }

    #[test]
    fn descriptors_are_told_apart_by_kind_and_value() {
        let mut c = cache();
        assert!(c.descriptor(false, Kind::Srv, 1, 0x1000));
        assert!(!c.descriptor(false, Kind::Srv, 1, 0x1000));
        assert!(c.descriptor(false, Kind::Srv, 1, 0x2000));
        assert!(c.descriptor(false, Kind::Table, 1, 0x2000));
        assert!(!c.descriptor(false, Kind::Table, 1, 0x2000));
        assert!(c.descriptor(true, Kind::Table, 1, 0x2000));
        // Address 0 is a value like any other, and not what nothing is.
        assert!(c.descriptor(false, Kind::Constants, 9, 0));
        assert!(!c.descriptor(false, Kind::Constants, 9, 0));
    }

    #[test]
    fn a_root_signature_drops_one_side() {
        let mut c = cache();
        c.constants(false, 0, &[7]);
        c.constants(true, 0, &[7]);
        c.descriptor(false, Kind::Srv, 2, 5);
        c.descriptor(true, Kind::Srv, 2, 5);
        c.side_changed(true);
        assert!(!c.constants(false, 0, &[7]));
        assert!(!c.descriptor(false, Kind::Srv, 2, 5));
        assert!(c.constants(true, 0, &[7]));
        assert!(c.descriptor(true, Kind::Srv, 2, 5));
        assert_eq!(c.other, [0, 1, 0]);
    }

    #[test]
    fn heaps_drop_both_sides_but_not_the_input_assembler() {
        let mut c = cache();
        c.constants(false, 0, &[7]);
        c.constants(true, 0, &[7]);
        c.descriptor(true, Kind::Table, 1, 9);
        c.vertex(&[(1, 2, 3)]);
        c.index((1, 2, 3));
        c.heaps_changed();
        assert!(c.constants(false, 0, &[7]));
        assert!(c.constants(true, 0, &[7]));
        assert!(c.descriptor(true, Kind::Table, 1, 9));
        assert!(!c.vertex(&[(1, 2, 3)]));
        assert!(!c.index((1, 2, 3)));
        assert_eq!(c.other, [1, 0, 0]);
    }

    #[test]
    fn a_reset_drops_everything() {
        let mut c = cache();
        c.constants(false, 0, &[7]);
        c.descriptor(true, Kind::Table, 1, 9);
        c.vertex(&[(1, 2, 3), (4, 5, 6)]);
        c.index((1, 2, 3));
        c.clear();
        assert!(c.constants(false, 0, &[7]));
        assert!(c.descriptor(true, Kind::Table, 1, 9));
        assert!(c.vertex(&[(1, 2, 3), (4, 5, 6)]));
        assert!(c.index((1, 2, 3)));
    }

    #[test]
    fn a_single_constant_drops_its_parameter() {
        let mut c = cache();
        c.constants(true, 2, &[1, 2, 3]);
        c.constants(true, 3, &[1]);
        c.constant_set(true, 2);
        assert!(c.constants(true, 2, &[1, 2, 3]));
        assert!(!c.constants(true, 3, &[1]));
    }

    #[test]
    fn vertex_buffers_compare_by_prefix_and_slot() {
        let mut c = cache();
        assert!(c.vertex(&[(1, 1, 1), (2, 2, 2)]));
        // A shorter list of the same first slots sets only those.
        assert!(!c.vertex(&[(1, 1, 1)]));
        // A longer list has a slot not known.
        assert!(c.vertex(&[(1, 1, 1), (2, 2, 2), (3, 3, 3)]));
        assert!(!c.vertex(&[(1, 1, 1), (2, 2, 2), (3, 3, 3)]));
        assert!(c.vertex(&[(1, 1, 1), (9, 9, 9), (3, 3, 3)]));
        // One slot set by itself is not known afterwards.
        c.vertex_set(1);
        assert!(c.vertex(&[(1, 1, 1), (9, 9, 9)]));
        assert!(!c.vertex(&[(1, 1, 1), (9, 9, 9)]));
        assert!(c.vertex(&[(0, 0, 0); 32]));
        assert!(!c.vertex(&[(0, 0, 0); 32]));
    }

    #[test]
    fn index_buffers_are_skipped_when_equal() {
        let mut c = cache();
        assert!(c.index((1, 2, 57)));
        assert!(!c.index((1, 2, 57)));
        assert!(c.index((1, 2, 42)));
    }

    #[test]
    fn parameters_past_the_table_are_always_recorded() {
        let mut c = cache();
        assert!(c.constants(false, 64, &[1]));
        assert!(c.constants(false, 64, &[1]));
        assert!(c.descriptor(false, Kind::Srv, 200, 1));
        assert!(c.descriptor(false, Kind::Srv, 200, 1));
        c.constant_set(false, 64);
        c.vertex_set(40);
    }

    #[test]
    fn an_off_cache_records_everything_and_a_switch_clears_it() {
        let mut c = Cache::default();
        assert!(!c.seen);
        assert!(c.constants(false, 0, &[1]));
        assert!(c.constants(false, 0, &[1]));
        assert!(c.vertex(&[(1, 1, 1)]));
        assert!(c.vertex(&[(1, 1, 1)]));
        assert!(c.index((1, 1, 1)));
        assert!(c.index((1, 1, 1)));
        c.side_changed(false);
        c.heaps_changed();
        c.drew(1);
        c.drew(2);
        assert_eq!((c.counts(), c.other), ((0, 0), [0; OTHERS]));
        // On: what it held while off is not held (it kept nothing); then it
        // keeps.
        c.follow(true, (0, 0));
        assert!(c.constants(false, 0, &[1]));
        assert!(!c.constants(false, 0, &[1]));
        // Off and on again with entries held: they are dropped at the change.
        c.follow(false, (0, 0));
        c.follow(true, (0, 0));
        assert!(c.constants(false, 0, &[1]));
    }

    /// What was set on one list, or in one recording of it, says nothing of
    /// another: a list cut starts empty.
    #[test]
    fn another_list_or_another_recording_has_nothing_kept() {
        let mut c = cache();
        c.follow(true, (0x10, 1));
        let set = |c: &mut Cache| {
            let all = [
                c.constants(false, 0, &[1]),
                c.constants(true, 0, &[1]),
                c.descriptor(false, Kind::Cbv, 1, 5),
                c.vertex(&[(1, 1, 1)]),
                c.index((1, 1, 1)),
            ];
            assert!(all.iter().all(|&a| a == all[0]), "{all:?}");
            all[0]
        };
        assert!(set(&mut c));
        c.follow(true, (0x10, 1));
        assert!(!set(&mut c), "the same recording");
        c.follow(true, (0x10, 2));
        assert!(set(&mut c), "the same list, reset");
        assert!(!set(&mut c));
        c.follow(true, (0x20, 2));
        assert!(set(&mut c), "another list");
        // The list before, seen again: what it had is not known any more.
        assert!(!set(&mut c));
        c.follow(true, (0x10, 2));
        assert!(set(&mut c));
    }

    #[test]
    fn draws_over_a_moved_epoch_are_counted_within_a_recording() {
        let mut c = cache();
        for epoch in [5, 5, 6, 8] {
            c.drew(epoch);
        }
        assert_eq!(c.other[2], 2);
        // The first draw of another recording has none before it.
        c.other = [0; OTHERS];
        c.clear();
        c.drew(9);
        assert_eq!(c.other[2], 0);
    }

    #[test]
    fn the_line_says_what_was_left_out() {
        assert_eq!(told(600.0, &[0; 7], &[0; 7]), None);
        let text = told(600.0, &[600, 0, 0, 0, 0, 0, 1200], &[1800, 0, 0, 0, 0, 0, 0]).expect("a line");
        assert!(text.starts_with("3 of 6 calls left out (50 %): root constants 1 made 3 left out"), "{text}");
        assert!(text.ends_with("index buffers 2 made 0 left out"), "{text}");
    }
}
