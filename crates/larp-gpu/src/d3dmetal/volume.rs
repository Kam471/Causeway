//! WinMac 9f4adbb9 observed stale 3D texture reads when a consumer's
//! UAV-to-SRV transition shared a native submit call with the producer.
//! Causeway records that transition in the consumer list itself. Keep its
//! queue, order and fence group, but start a fresh native call at the list.

#[cfg(windows)]
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        #[cfg(feature = "diagnostics")]
        if crate::host::timing_run() {
            return false;
        }
        super::backend() == super::Backend::D3DMetal
            && crate::portswitch::env_on("LARP_METAL_VOLUME_READS")
    })
}

/// Boundaries in the flattened list array. They are independent of the
/// bottom-of-pipe signal indices: never add a wait or an extra signal.
#[derive(Default)]
pub(crate) struct Cuts(Vec<usize>);

impl Cuts {
    /// Lists arrive in submission order. Keep a leading zero: prepended
    /// uploads can turn that boundary into an interior cut later.
    pub(crate) fn before(&mut self, at: usize) {
        debug_assert!(self.0.last().is_none_or(|&last| last <= at));
        if self.0.last() != Some(&at) {
            self.0.push(at);
        }
    }

    pub(crate) fn prepend(&mut self, n: usize) {
        for at in &mut self.0 {
            *at += n;
        }
    }

    /// Only strict interior boundaries matter within one fence group.
    /// Never send an empty slice, including at a coincident group end.
    fn parts<'a, T>(&self, first: usize, group: &'a [T]) -> impl Iterator<Item = &'a [T]> {
        let end = first + group.len();
        let mut start = first;
        let cuts = &self.0[self.0.partition_point(|&at| at <= first)..];
        cuts.iter()
            .copied()
            .take_while(move |&at| at < end)
            .chain(std::iter::once(end))
            .filter_map(move |at| {
                let from = std::mem::replace(&mut start, at);
                (from < at).then(|| &group[from - first..at - first])
            })
    }

    /// # Safety
    /// The caller meets the requirements of residency::execute for the
    /// entire group. Its resources remain live through the original fence.
    #[cfg(windows)]
    pub(crate) unsafe fn execute(
        &self,
        queue: &windows::Win32::Graphics::Direct3D12::ID3D12CommandQueue,
        first: usize,
        group: &[Option<windows::Win32::Graphics::Direct3D12::ID3D12CommandList>],
    ) {
        if self.0.is_empty() {
            if !group.is_empty() {
                // SAFETY: the unmodified caller's batch.
                unsafe {
                    crate::residency::execute(queue, group);
                }
            }
            return;
        }
        for lists in self.parts(first, group) {
            // SAFETY: slices cover disjoint runs of closed lists in order.
            unsafe {
                crate::residency::execute(queue, lists);
            }
        }
    }
}

#[test]
fn cuts_follow_prepended_uploads_without_changing_groups() {
    let mut cuts = Cuts::default();
    let items = [0, 1, 2, 3, 4, 5, 6, 7];
    assert_eq!(cuts.parts(0, &items).collect::<Vec<_>>(), [&items[..]]);
    for at in [0, 2, 2, 4, 5, 6] {
        cuts.before(at);
    }
    cuts.prepend(2);
    assert_eq!(
        cuts.parts(0, &items[..4]).collect::<Vec<_>>(),
        [&items[..2], &items[2..4]]
    );
    assert_eq!(
        cuts.parts(4, &items[4..]).collect::<Vec<_>>(),
        [&items[4..6], &items[6..7], &items[7..]]
    );
    assert_eq!(cuts.parts(8, &items[8..]).count(), 0);
}

#[test]
fn every_partition_preserves_order_and_exactly_once_submission() {
    let items = [0, 1, 2, 3, 4, 5, 6, 7];
    for mask in 0..1u32 << 9 {
        let mut cuts = Cuts::default();
        for at in 0..=8 {
            if mask & (1 << at) != 0 {
                cuts.before(at);
            }
        }
        for fence in 0..=8 {
            let mut seen = Vec::new();
            for (first, group) in [(0, &items[..fence]), (fence, &items[fence..])] {
                for part in cuts.parts(first, group) {
                    assert!(!part.is_empty());
                    assert!(part.iter().skip(1).all(|&n| mask & (1 << n) == 0));
                    seen.extend_from_slice(part);
                }
                assert_eq!(seen.len(), first + group.len());
            }
            assert_eq!(seen, items);
        }
    }
}
