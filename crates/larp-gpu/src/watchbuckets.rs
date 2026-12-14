//! `LARP_PICKS_BUCKETS`: a spatial index for the buffer-view passes' watched ranges.
//!
//! A pass over a host view heap names the slots to look at again by the title memory that
//! changed. It used to test every watched range of the heap against the changes; with some
//! thousands of watched ranges that is most of the pass. Here ranges up to 4 MiB are kept in 1 MiB
//! buckets, so a change visits only the buckets it covers; larger ranges, and empty or inverted
//! ones (which the plain test treats as it finds them), are tested one by one.
//!
//! From `Androtim/MiniXS` 8b03945 (`Picks::by_bucket`, author Androtim), which ported larpcity/larp
//! PR 2252 (GPL-3.0-or-later). The index is kept apart from `draw::Picks` so it can be tested.

use std::collections::BTreeMap;

use crate::host::FastSet;

/// A watched range: start and end in title memory.
pub(crate) type Watch = (u64, u64);

const BUCKET_SHIFT: u32 = 20;
/// Longest range kept in buckets.
const LARGE: u64 = 4 << BUCKET_SHIFT;

/// Whether the index is used (`LARP_PICKS_BUCKETS`, default on, `0` or `off` restores the scan).
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_PICKS_BUCKETS", crate::switch_on("LARP_PICKS_BUCKETS"), "buffer view passes: watched ranges in 1 MiB buckets"))
}

/// Whether `joined` (ranges apart and in order, as `draw::joined` makes them) meets `watch`.
fn meets(joined: &[(u64, u64)], (start, end): Watch) -> bool {
    let k = joined.partition_point(|r| r.1 <= start);
    joined.get(k).is_some_and(|r| r.0 < end)
}

#[derive(Default)]
pub(crate) struct WatchIndex {
    by_bucket: BTreeMap<u64, FastSet<Watch>>,
    /// Ranges longer than [`LARGE`], empty ones and inverted ones.
    odd: FastSet<Watch>,
    /// Scratch for [`WatchIndex::meeting`]: ranges already named.
    seen: FastSet<Watch>,
}

impl WatchIndex {
    fn buckets(watch: Watch) -> Option<std::ops::RangeInclusive<u64>> {
        let (start, end) = watch;
        (end > start && end - start <= LARGE).then(|| (start >> BUCKET_SHIFT)..=((end - 1) >> BUCKET_SHIFT))
    }

    /// A range that has slots now.
    pub(crate) fn add(&mut self, watch: Watch) {
        match Self::buckets(watch) {
            Some(range) => {
                for b in range {
                    self.by_bucket.entry(b).or_default().insert(watch);
                }
            }
            None => {
                self.odd.insert(watch);
            }
        }
    }

    /// A range that has no slots left.
    pub(crate) fn remove(&mut self, watch: Watch) {
        match Self::buckets(watch) {
            Some(range) => {
                for b in range {
                    if let Some(set) = self.by_bucket.get_mut(&b) {
                        set.remove(&watch);
                        if set.is_empty() {
                            self.by_bucket.remove(&b);
                        }
                    }
                }
            }
            None => {
                self.odd.remove(&watch);
            }
        }
    }

    /// Calls `hit` once for each indexed range that meets one of `changes` (`joined`: apart, in
    /// order).
    pub(crate) fn meeting(&mut self, changes: &[(u64, u64)], mut hit: impl FnMut(Watch)) {
        if changes.is_empty() {
            return;
        }
        for &watch in &self.odd {
            if meets(changes, watch) {
                hit(watch);
            }
        }
        if self.by_bucket.is_empty() {
            return;
        }
        // One change inside one bucket names each range at most once: no scratch set.
        if let &[(from, to)] = changes {
            if to <= from {
                return;
            }
            let (b0, b1) = (from >> BUCKET_SHIFT, (to - 1) >> BUCKET_SHIFT);
            if b0 == b1 {
                if let Some(set) = self.by_bucket.get(&b0) {
                    for &watch in set {
                        if watch.0 < to && watch.1 > from {
                            hit(watch);
                        }
                    }
                }
                return;
            }
        }
        self.seen.clear();
        for &(from, to) in changes {
            if to <= from {
                continue;
            }
            let (b0, b1) = (from >> BUCKET_SHIFT, (to - 1) >> BUCKET_SHIFT);
            for (_, set) in self.by_bucket.range(b0..=b1) {
                for &watch in set {
                    if watch.0 < to && watch.1 > from && self.seen.insert(watch) {
                        hit(watch);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    fn found(index: &mut WatchIndex, changes: &[(u64, u64)]) -> Vec<Watch> {
        let mut out = Vec::new();
        index.meeting(changes, |w| out.push(w));
        out.sort_unstable();
        out
    }

    /// What the plain scan finds, for comparison.
    fn scan(all: &[Watch], changes: &[(u64, u64)]) -> Vec<Watch> {
        let mut out: Vec<Watch> = all.iter().copied().filter(|&w| meets(changes, w)).collect();
        out.sort_unstable();
        out
    }

    #[test]
    fn it_finds_what_the_scan_finds() {
        let all = [
            (0, 4096),
            (MIB - 8, MIB + 8),
            (3 * MIB, 3 * MIB + 64),
            (2 * MIB, 9 * MIB),
            (10 * MIB, 10 * MIB),
            (12 * MIB, 11 * MIB),
            (20 * MIB, 24 * MIB),
            (21 * MIB, 21 * MIB + 1),
        ];
        let mut index = WatchIndex::default();
        for w in all {
            index.add(w);
        }
        let cases: [&[(u64, u64)]; 8] = [
            &[(0, 1)],
            &[(MIB - 1, MIB + 1)],
            &[(3 * MIB + 10, 3 * MIB + 20)],
            &[(5 * MIB, 6 * MIB)],
            &[(0, 100), (3 * MIB, 3 * MIB + 1), (22 * MIB, 23 * MIB)],
            &[(10 * MIB - 5, 10 * MIB + 5)],
            &[(11 * MIB - 5, 12 * MIB + 5)],
            &[(0, 30 * MIB)],
        ];
        for changes in cases {
            assert_eq!(found(&mut index, changes), scan(&all, changes), "{changes:?}");
        }
        assert!(found(&mut index, &[]).is_empty());
    }

    #[test]
    fn a_range_taken_out_is_not_found() {
        let mut index = WatchIndex::default();
        index.add((MIB - 8, MIB + 8));
        index.add((5 * MIB, 20 * MIB));
        assert_eq!(found(&mut index, &[(MIB, MIB + 1)]).len(), 1);
        index.remove((MIB - 8, MIB + 8));
        index.remove((5 * MIB, 20 * MIB));
        assert!(found(&mut index, &[(0, 30 * MIB)]).is_empty());
        assert!(index.by_bucket.is_empty() && index.odd.is_empty());
    }

    #[test]
    fn a_range_over_two_buckets_is_named_once() {
        let mut index = WatchIndex::default();
        index.add((MIB - 8, MIB + 8));
        assert_eq!(found(&mut index, &[(MIB - 4, MIB + 4)]), vec![(MIB - 8, MIB + 8)]);
        assert_eq!(found(&mut index, &[(MIB - 4, MIB - 2), (MIB + 2, MIB + 4)]), vec![(MIB - 8, MIB + 8)]);
    }
}
