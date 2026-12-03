//! Lists the title submits again without a reset, where it puts them between
//! the lists of one call: its cache-flush lists, with
//! `VICTORY_TITLE_SUBMIT_MERGE=1` (`victory-loader`'s `submit_merge`). Off
//! unless that patch is in ([`set_resubmit_waits`]).
//!
//! The title records each of those lists once, at its start, and submits it
//! again and again. Here a submission takes the host list away
//! ([`crate::list::detach`]), so from the second time on an empty one runs in
//! its place. Alone in a call that did no harm: what stands between two calls
//! is what stands between two submissions of ours. Put in one call with the
//! lists around it, three things went missing that the two ends of that call
//! gave, and are given back here:
//!
//! - the card waited for the lists in front before it began those behind: the
//!   empty list now holds a full wait for shader writes, as the title's own
//!   pipeline sync records it ([`wait`]);
//! - a list behind that reads on the CPU what the lists in front write (a
//!   fill of upload memory, a texture, a buffer copy) was prepared after they
//!   had landed: the call is cut at the flush list where [`joinable`] would
//!   not have joined the two ([`cut_for`]);
//! - the title's bytes under writes the lists in front declare went up with
//!   the lists behind: those are a part of their own for the refreshes
//!   (`Batch::front_look`). Without that walk ([`refresh_front`]) the call is
//!   cut at every flush list.
//!
//! The cut is from ReVIctory (`host/early.rs`, `cut_for`, ea1c570; GPL-3.0, as
//! this), which cuts at any list and by a test of its own.
//!
//! Not covered: the first submission of each flush list, one per queue at the
//! start, which runs what the title recorded (with its own wait) and is not
//! told from any other list: no cut is looked for there.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use super::*;

/// The patch is in. Set once, before any code of the title runs.
static WAITS: AtomicBool = AtomicBool::new(false);

/// Since the start: lists submitted again given a wait, calls cut.
static COUNTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Whether lists submitted again without a reset wait for what is in front
/// of them, and calls are cut at them where needed.
pub fn set_resubmit_waits(on: bool) {
    WAITS.store(on, Relaxed);
}

/// Why that cannot be done with the switches as they are, if so.
pub fn resubmit_refused() -> Option<&'static str> {
    if crate::list::lazy() {
        return Some("VICTORY_LIST_LAZY=1 leaves a list that is submitted again out, its wait with it");
    }
    if !fresh_open() {
        return Some("VICTORY_FRESH_OPEN=0 closes the lists that would hold the wait");
    }
    if !late() || !crate::queue::cuts() {
        return Some("submissions are not sent ahead part by part, so no call can be cut where a list needs it");
    }
    None
}

/// Since the start: lists submitted again given a wait, and calls cut at one.
pub fn resubmit_counts() -> [u64; 2] {
    [0, 1].map(|i| COUNTS[i].load(Relaxed))
}

pub(super) fn on() -> bool {
    WAITS.load(Relaxed)
}

/// `list`, open and empty, is about to run for a title list submitted again:
/// it holds a full wait and is marked so until its reset.
pub(super) fn wait(list: &HostList) {
    let all = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: std::mem::ManuallyDrop::new(None) }),
        },
    };
    // SAFETY: an open list of ours, which nobody else records into; no
    // resource is named.
    unsafe { crate::barstat::rb(&list.list, &[all]) };
    list.resubmitted.store(true, Relaxed);
    COUNTS[0].fetch_add(1, Relaxed);
}

/// Before which of `runs` (parts beginning at the places in `parts`, each with
/// its wait) a call is cut: the first list submitted again whose followers
/// cannot be prepared together with what is in front of it in its part.
pub(super) fn cut_for(runs: &[&HostList], parts: &[Part]) -> Option<usize> {
    if !on() || runs.len() < 2 {
        return None;
    }
    let boundaries: Vec<usize> = parts.iter().map(|&(at, _)| at).collect();
    let cut = cut(runs, &boundaries, refresh_front())?;
    COUNTS[1].fetch_add(1, Relaxed);
    Some(cut)
}

/// `front`: title bytes go up for each part ([`refresh_front`]).
fn cut(runs: &[&HostList], parts: &[usize], front: bool) -> Option<usize> {
    let flush = |i: usize| runs[i].resubmitted.load(Relaxed);
    first_apart(runs.len(), parts, flush, |ahead, behind| front && joinable(runs[ahead].iter().copied(), &runs[behind]))
}

/// The first of `count` places that is a `flush` and not the first of its
/// part, whose part's places in front and from it on do not `join`.
fn first_apart(
    count: usize,
    parts: &[usize],
    flush: impl Fn(usize) -> bool,
    join: impl Fn(Range<usize>, Range<usize>) -> bool,
) -> Option<usize> {
    let mut from = 0;
    for to in parts.iter().copied().chain([count]) {
        if let Some(at) = (from + 1..to).find(|&at| flush(at) && !join(from..at, at..to)) {
            return Some(at);
        }
        from = to;
    }
    None
}

#[cfg(test)]
impl HostList {
    /// Whether it holds the wait ([`wait`]).
    pub(crate) fn waits_for_those_in_front(&self) -> bool {
        self.resubmitted.load(Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_cut_at_its_first_flush_list_that_must_be() {
        let no = |_: Range<usize>, _: Range<usize>| false;
        // No flush list, or only in front of everything of its part.
        assert_eq!(first_apart(4, &[], |_| false, no), None);
        assert_eq!(first_apart(4, &[], |i| i == 0, no), None);
        assert_eq!(first_apart(4, &[2], |i| i == 2, no), None);
        assert_eq!(first_apart(0, &[], |_| true, no), None);
        // One with lists of its part in front of it: as it is told.
        assert_eq!(first_apart(4, &[], |i| i == 2, no), Some(2));
        assert_eq!(first_apart(4, &[], |i| i == 2, |_, _| true), None);
        // The first of several, and the second where the first may stay.
        assert_eq!(first_apart(6, &[], |i| i == 2 || i == 4, no), Some(2));
        assert_eq!(first_apart(6, &[], |i| i == 2 || i == 4, |_, behind| behind.start == 2), Some(4));
        // Asked about its own part only: parts are told apart elsewhere.
        let asked = std::cell::RefCell::new(Vec::new());
        let join = |ahead: Range<usize>, behind: Range<usize>| {
            asked.borrow_mut().push((ahead, behind));
            true
        };
        assert_eq!(first_apart(8, &[3, 5], |i| i == 1 || i == 4 || i == 7, join), None);
        assert_eq!(*asked.borrow(), [(0..1, 1..3), (3..4, 4..5), (5..7, 7..8)]);
        // Parts without a list.
        assert_eq!(first_apart(2, &[0, 2, 2], |_| true, no), Some(1));
        assert_eq!(first_apart(2, &[1, 1, 2], |_| true, no), None);
    }

    /// A list that reads on the CPU what one in front of the flush list
    /// writes, or copies title memory, is cut from it there; one that does
    /// not stays, and so does everything without a flush list between.
    #[test]
    fn what_reads_on_the_cpu_is_cut_from_what_writes() {
        let Some(host) = super::super::host() else {
            return;
        };
        let (a, b) = (0x20_0000usize, 0x28_0000usize);
        let ahead = host.new_list().unwrap();
        ahead.deferred().texture_backs.push(crate::texback::Back::test_range(a, b));
        let flush = host.new_list().unwrap();
        let reads = host.new_list().unwrap();
        reads.defer_fill(0x1000 as *mut u8, a as *const u8, 0x2_0000);
        let elsewhere = host.new_list().unwrap();
        elsewhere.defer_fill(0x1000 as *mut u8, b as *const u8, 0x2_0000);
        let copies = host.new_list().unwrap();
        copies.deferred().copies.push(Step::Copy(b + 0x10_0000, b + 0x20_0000, 64));

        assert_eq!(cut(&[&ahead, &flush, &reads], &[], true), None, "not a list submitted again");
        wait(&flush);
        assert_eq!(cut(&[&ahead, &flush, &reads], &[], true), Some(1));
        assert_eq!(cut(&[&ahead, &flush, &elsewhere, &reads], &[], true), Some(1));
        assert_eq!(cut(&[&ahead, &flush, &elsewhere], &[], true), None);
        assert_eq!(cut(&[&ahead, &flush, &copies], &[], true), Some(1));
        // What reads in front of the flush list is as it was.
        assert_eq!(cut(&[&ahead, &reads, &flush, &elsewhere], &[], true), None);
        // The flush list first of its part.
        assert_eq!(cut(&[&ahead, &flush, &reads], &[1], true), None);
        // Title bytes not brought up for each part: always cut.
        assert_eq!(cut(&[&ahead, &flush, &elsewhere], &[], false), Some(1));
        for list in [&ahead, &flush, &reads, &elsewhere, &copies] {
            list.close();
            list.reset();
        }
        assert!(!flush.resubmitted.load(Relaxed), "a reset ends it");
    }

    /// The title's bytes a list behind the flush list wants under writes
    /// declared in front of it are brought up ahead, as for a part.
    #[test]
    fn lists_behind_a_flush_list_are_a_part_for_the_refreshes() {
        let Some(host) = super::super::host() else {
            return;
        };
        let at = 0x7300_0000usize;
        let shadow = crate::shadow::Shadow::unbacked(at as u64, std::ptr::null_mut(), 4096, false);
        let copy = std::sync::Arc::as_ptr(&shadow) as usize;
        let [ahead, flush, behind] = [(); 3].map(|()| host.new_list().unwrap());
        ahead.deferred().copies.push(Step::GpuWrite(shadow.clone(), at, 64));
        behind.deferred().copies.push(Step::Refresh(shadow.clone(), at, 64));
        let runs = [&ahead, &flush, &behind];
        let mut batch = Batch::default();
        let mut spans = || {
            batch.front_look(&runs, &[]);
            batch.front_spans.iter().copied().filter(|s| s.1 < s.2).collect::<Vec<_>>()
        };
        assert!(spans().is_empty(), "left to its place, around what is written");
        wait(&flush);
        assert_eq!(spans(), [(copy, at, at + 64)]);
        for list in runs {
            list.deferred().copies.clear();
            list.close();
            list.reset();
        }
    }
}
