//! Submission-local scratch and list pools for the submit thread's fast
//! paths (`LARP_SUBMIT_FAST`, from VODKA pull request 2882 by skuza-oss,
//! GPL-3.0-or-later, adapted). Off, the pools keep the old scan-and-
//! swap-remove behaviour exactly; on, finished leases are released in
//! FIFO order and [`plan_prefixes`]' scratch is reused by the caller.

use super::FastMap;
use std::collections::VecDeque;

/// Whether the fast paths are on (`LARP_SUBMIT_FAST=1`; unset is off).
pub(super) fn enabled() -> bool {
    crate::perf_flags::submit_fast()
}

/// The submit lock serializes pushes. Release every newly completed lease
/// before opening a list, even when more than one allocator can now reset.
pub(super) struct Pool<T> {
    lists: VecDeque<T>,
    ready: usize,
}

impl<T> Pool<T> {
    pub(super) const fn new() -> Self {
        Self {
            lists: VecDeque::new(),
            ready: 0,
        }
    }

    pub(super) fn push(&mut self, entry: T) {
        self.lists.push_back(entry);
    }

    pub(super) fn take(
        &mut self,
        finished: u64,
        fast: bool,
        tag: impl Fn(&T) -> u64,
        mut release: impl FnMut(&mut T),
    ) -> Option<T> {
        if !fast {
            for entry in self.lists.iter_mut().filter(|e| tag(e) <= finished) {
                release(entry);
            }
            let i = self.lists.iter().position(|e| tag(e) <= finished)?;
            return self.lists.swap_remove_back(i);
        }
        while let Some(entry) = self.lists.get_mut(self.ready) {
            if tag(entry) > finished {
                break;
            }
            release(entry);
            self.ready += 1;
        }
        self.ready = self.ready.checked_sub(1)?;
        self.lists.pop_front()
    }
}

/// One upload's part that survives: bytes `[from, to)` of upload `copy`
/// (its index in the caller's drain) still to send.
pub(super) struct PrefixSpan {
    pub(super) copy: usize,
    pub(super) from: u64,
    pub(super) to: u64,
}

/// Each write starts at zero, so later writes cover a single prefix per
/// destination. Walk backwards and emit only the remaining tails, in the
/// original order (the spans collected in reverse). Only for uploads that
/// write `[0, len)` of their destination; the caller keeps the general
/// path for the rest.
pub(super) fn plan_prefixes(
    uploads: impl ExactSizeIterator<Item = (usize, u64)> + DoubleEndedIterator,
    covered: &mut FastMap<usize, u64>,
    spans: &mut Vec<PrefixSpan>,
) {
    covered.clear();
    spans.clear();
    spans.reserve(uploads.len());
    for (copy, (dest, to)) in uploads.enumerate().rev() {
        let from = covered.entry(dest).or_default();
        if *from < to {
            spans.push(PrefixSpan {
                copy,
                from: *from,
                to,
            });
            *from = to;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_tails_match_last_writer_and_reuse_storage() {
        let mut covered = FastMap::default();
        let mut spans = Vec::new();
        let mut uploads: Vec<_> = (0..257).rev().map(|i| (i, 10)).collect();
        uploads.extend([(9, 7), (8, 12), (9, 4), (9, 0), (9, 5)]);
        for slice in [uploads.as_slice(), &uploads[257..], &[]] {
            plan_prefixes(slice.iter().copied(), &mut covered, &mut spans);
            let mut actual = vec![[None; 12]; 257];
            let mut expected = actual.clone();
            for (i, &(dest, len)) in slice.iter().enumerate() {
                expected[dest][..len as usize].fill(Some(i));
            }
            for span in &spans {
                let (dest, len) = slice[span.copy];
                assert_eq!(span.to, len);
                for byte in &mut actual[dest][span.from as usize..span.to as usize] {
                    assert!(byte.replace(span.copy).is_none());
                }
            }
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn disabled_pool_keeps_first_match_and_swap_remove_order() {
        let mut pool = Pool::new();
        for id in 0..4 {
            pool.push((id, true));
        }
        for expected in [0, 3, 2, 1] {
            let got = pool.take(3, false, |e| e.0, |e| e.1 = false);
            assert_eq!(got, Some((expected, false)));
        }
    }

    #[test]
    fn leases_release_once_at_completion_before_reuse() {
        let mut pool = Pool::new();
        for tag in [1, 1, 3] {
            pool.push((tag, true));
        }
        let mut take = |done| pool.take(done, true, |e| e.0, |e| assert!(std::mem::take(&mut e.1)));
        assert_eq!(take(0), None);
        assert_eq!(take(1), Some((1, false)));
        assert_eq!(take(2), Some((1, false)));
        assert_eq!(take(2), None);
        assert_eq!(take(3), Some((3, false)));
    }
}
