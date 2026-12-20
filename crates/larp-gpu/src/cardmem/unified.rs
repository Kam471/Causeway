//! A Mac that opted into a shared memory limit can have no usable
//! DXGI budget or an adapter that reports the same RAM twice. The OS
//! pressure feed is independent of this byte estimate.
use super::{Figures, Snapshot};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(super) fn configure(request: Option<u64>) {
    // The launcher opts in only for Play with its Mac preset. Requiring
    // both inputs keeps a plain --card-budget on Windows unchanged.
    let enabled =
        request.is_some_and(|n| n > 0) && std::env::var("LARP_APPLE_BUDGET").as_deref() == Ok("1");
    ACTIVE.store(enabled, Relaxed);
    if enabled {
        tracing::info!(
            "Mac memory preset: count both types of graphics heap under the requested limit"
        );
    }
}

pub(super) fn active() -> bool {
    ACTIVE.load(Relaxed)
}

/// Use the tighter real limit without budget-fit padding. The application
/// estimate and DXGI can overlap, so never add them. Preserve a missing
/// system budget as zero for callers that need actual OS pressure.
pub(crate) fn plan(asked: u64, dxgi: Option<[u64; 4]>, tracked: Option<u64>) -> Snapshot {
    debug_assert_ne!(asked, 0);
    let [system, used, non_local_budget, non_local_used] = dxgi.unwrap_or_default();
    Snapshot {
        local: Figures {
            budget: if system == 0 {
                asked
            } else {
                asked.min(system)
            },
            system,
            used: used.max(tracked.unwrap_or_default()),
        },
        non_local_budget,
        non_local_used,
        non_local_tight: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cardmem::{may_grow_with, paging_tight, placement_allows, should_relieve};

    const MIB: u64 = 1 << 20;

    #[test]
    fn no_budget_still_limits_growth_without_fabricating_windows_pressure() {
        for dxgi in [None, Some([0; 4]), Some([0, 0, 4096 * MIB, 4096 * MIB])] {
            let s = plan(3072 * MIB, dxgi, Some(2800 * MIB));
            assert_eq!(s.local.budget, 3072 * MIB);
            assert_eq!(s.local.system, 0);
            assert_eq!(s.local.target(), 2816 * MIB);
            assert!(may_grow_with(
                (Some(s), 128 * MIB),
                Some(140 * MIB),
                4 * MIB,
                true
            ));
            assert!(!may_grow_with(
                (Some(s), 128 * MIB),
                Some(140 * MIB),
                4 * MIB + 1,
                true
            ));
            assert!(!placement_allows(s, 0, MIB));
            assert!(!paging_tight(s.local));
            assert!(!should_relieve(true, Some(s.local)));
            assert!(!s.non_local_tight);
        }
    }

    #[test]
    fn single_pool_never_sums_duplicate_segments_or_extends_the_system_limit() {
        for requested in [2560, 3072, 8192, 32768] {
            for reported in [0, 2048, 4096, 6144, 65536] {
                for used in [0, 512, 2048, 8192] {
                    for tracked in [None, Some(0), Some(2048), Some(4096)] {
                        let s = plan(
                            requested * MIB,
                            Some([reported * MIB, used * MIB, reported * MIB, used * MIB]),
                            tracked.map(|n| n * MIB),
                        );
                        let cap = if reported == 0 {
                            requested
                        } else {
                            reported.min(requested)
                        };
                        assert_eq!(s.local.budget, cap * MIB);
                        assert_eq!(s.local.used, used.max(tracked.unwrap_or_default()) * MIB);
                        assert!(!s.spill_pressure());
                        assert_eq!(s.local.system, reported * MIB);
                    }
                }
            }
        }
    }

    #[test]
    fn crossing_the_budget_releases_only_eligible_optional_data() {
        let mut s = plan(4096 * MIB, Some([3072 * MIB, 0, 0, 0]), Some(3072 * MIB));
        assert!(should_relieve(true, Some(s.local)));
        assert!(!should_relieve(false, Some(s.local)));
        assert!(!may_grow_with((Some(s), 0), None, u64::MAX, true));
        s.local.used = 0;
        assert!(!should_relieve(true, Some(s.local)));
        assert!(placement_allows(s, 512 * MIB, MIB));
        assert!(!placement_allows(s, 512 * MIB, 2048 * MIB));
    }
}
