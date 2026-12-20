//! Conflict tracking for one list of card copies. Based on the inline key
//! idea in VODKA PR 4566 (GPL-3.0-or-later). A scatter is validated as one
//! operation, including every destination, before committing any key.
//! Only membership is observed. The order of copy recording stays in host.
use super::FastSet;

const LOCAL: usize = 24;
// Allocated only on spill. Starting with 48 repeatedly grew both tables
// on medium lists and made 64-copy refreshes slower than linear scans.
const FIRST_INDEX: usize = 448;

enum Keys {
    Linear(Vec<usize>),
    Inline { at: usize, slots: [usize; LOCAL] },
    Indexed(FastSet<usize>),
}

impl Keys {
    fn new(fast: bool) -> Self {
        if fast {
            Self::Inline {
                at: 0,
                slots: [0; LOCAL],
            }
        } else {
            Self::Linear(Vec::new())
        }
    }

    fn contains(&self, k: usize) -> bool {
        match self {
            Self::Linear(keys) => keys.contains(&k),
            Self::Inline { at, slots } => slots[..*at].contains(&k),
            Self::Indexed(index) => index.contains(&k),
        }
    }

    fn insert(&mut self, k: usize) {
        match self {
            Self::Linear(keys) => keys.push(k),
            Self::Inline { at, slots } => {
                if *at != 0 && slots[*at - 1] == k {
                    return;
                }
                if *at < LOCAL {
                    slots[*at] = k;
                    *at += 1;
                } else {
                    let mut index =
                        FastSet::with_capacity_and_hasher(FIRST_INDEX, Default::default());
                    index.extend(slots.iter().copied());
                    index.insert(k);
                    *self = Self::Indexed(index);
                }
            }
            Self::Indexed(index) => {
                index.insert(k);
            }
        }
    }
}

pub(super) struct Access {
    reads: Keys,
    writes: Keys,
}

impl Access {
    pub(super) fn new(fast: bool) -> Self {
        Self {
            reads: Keys::new(fast),
            writes: Keys::new(fast),
        }
    }

    /// A refresh reads one or more copies. The list cannot both read
    /// and write the same copy, including within this single request.
    pub(super) fn gather(&mut self, sources: &[usize], dst: usize) -> bool {
        if self.reads.contains(dst) || sources.iter().any(|&s| s == dst || self.writes.contains(s))
        {
            return false;
        }
        for &src in sources {
            self.reads.insert(src);
        }
        self.writes.insert(dst);
        true
    }

    /// One source and all its destinations. The caller passes a stable
    /// iterator over the already captured list of destination shadows.
    pub(super) fn scatter(
        &mut self,
        src: usize,
        dests: impl Iterator<Item = usize> + Clone,
    ) -> bool {
        if matches!(self.reads, Keys::Linear(_)) {
            // Previous path for A/B tests, including the per-copy Vec.
            let tos: Vec<_> = dests.collect();
            if tos.iter().any(|&to| to == src || self.reads.contains(to))
                || self.writes.contains(src)
            {
                return false;
            }
            for to in tos {
                self.gather(&[src], to);
            }
            return true;
        }
        if self.writes.contains(src) || dests.clone().any(|to| to == src || self.reads.contains(to))
        {
            return false;
        }
        let mut dests = dests;
        if let Some(first) = dests.next() {
            self.reads.insert(src);
            self.writes.insert(first);
        }
        for to in dests {
            self.writes.insert(to);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_fan_out_never_partially_reserves_a_copy() {
        for enabled in [false, true] {
            let mut p = Access::new(enabled);
            assert!(p.gather(&[1, 2], 3));
            assert!(!p.scatter(7, [4, 5, 2].into_iter()));
            assert!(p.gather(&[4, 5], 7));
            assert!(!p.gather(&[9, 7], 11));
            assert!(p.gather(&[11], 9));
            assert!(!p.scatter(8, [8].into_iter()));
            assert!(!p.gather(&[6, 8], 8));
        }
    }

    #[test]
    fn independent_promotion_preserves_duplicates_and_boundary_keys() {
        let mut p = Access::new(true);
        assert!(p.scatter(usize::MAX, 0..LOCAL));
        assert!(matches!(p.writes, Keys::Inline { .. }));
        assert!(p.scatter(usize::MAX, LOCAL..(LOCAL + 1)));
        assert!(matches!(p.writes, Keys::Indexed(_)));
        assert!(matches!(p.reads, Keys::Inline { .. }));
        assert!(p.scatter(usize::MAX, [0, 0, LOCAL].into_iter()));
        for k in 0..=LOCAL {
            assert!(!p.gather(&[k], 500));
        }
        assert!(!p.scatter(600, [usize::MAX].into_iter()));
    }

    #[test]
    fn indexed_decisions_match_ordered_vectors_for_mixed_lists() {
        for size in [
            1,
            LOCAL - 1,
            LOCAL,
            LOCAL + 1,
            256,
            FIRST_INDEX,
            FIRST_INDEX + 1,
            1024,
        ] {
            let mut fast = Access::new(true);
            let mut linear = Access::new(false);
            for k in 0..size {
                let src = k * 4;
                let dst = src + 2;
                let to = [dst, dst + 1];
                for p in [&mut fast, &mut linear] {
                    assert!(p.scatter(src, to.into_iter()));
                    assert!(p.gather(&[src, src + 1, src], dst));
                }
            }
            for i in 0..2048 {
                let a = (i * 17) % (size * 5);
                let b = (i * 137 + 91) % (size * 5);
                let c = (i * 3 + 9) % (size * 5);
                assert_eq!(
                    fast.scatter(a, [b, c].into_iter()),
                    linear.scatter(a, [b, c].into_iter())
                );
                assert_eq!(fast.gather(&[a, b], c), linear.gather(&[a, b], c));
            }
            for k in 0..size * 5 {
                assert_eq!(fast.reads.contains(k), linear.reads.contains(k));
                assert_eq!(fast.writes.contains(k), linear.writes.contains(k));
            }
        }
    }
}
