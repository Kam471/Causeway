//! Wall times of complete synthetic transfers. Neither a GPU timer nor game FPS.
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

#[derive(Debug)]
pub struct Timings {
    // Keep submission order for traces. Index zero is the first dispatch,
    // followed by unmeasured warmup iterations, then the measured sample.
    pub transfers: Vec<Duration>,
    pub warmup: usize,
    pub p50: Duration,
    pub p95: Duration,
    pub p99: Duration,
    pub worst: Duration,
}

pub(crate) fn measure(
    warmup: usize,
    samples: usize,
    mut transfer: impl FnMut(usize) -> Result<()>,
) -> Result<Timings> {
    ensure!(
        warmup <= 10_000 && (1..=100_000).contains(&samples),
        "invalid Metal sample count"
    );
    let start = Instant::now();
    let mut transfers = Vec::with_capacity(1 + warmup + samples);
    for i in 0..1 + warmup + samples {
        let now = Instant::now();
        transfer(i % 2).with_context(|| {
            format!(
                "synthetic transfer {} failed after {:.3} s",
                i + 1,
                start.elapsed().as_secs_f64()
            )
        })?;
        transfers.push(now.elapsed());
    }
    let mut measured = transfers[1 + warmup..].to_vec();
    measured.sort_unstable();
    let percentile = |p: usize| measured[(samples * p).div_ceil(100) - 1];
    Ok(Timings {
        transfers,
        warmup,
        p50: percentile(50),
        p95: percentile(95),
        p99: percentile(99),
        worst: percentile(100),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_run_includes_a_first_transfer_and_alternates_inputs() {
        let mut sequence = Vec::new();
        let t = measure(2, 3, |pattern| {
            sequence.push(pattern);
            Ok(())
        })
        .unwrap();
        assert_eq!(sequence, [0, 1, 0, 1, 0, 1]);
        assert_eq!(t.transfers.len(), 6);
        assert_eq!(t.warmup, 2);
        let mut expected = t.transfers[3..].to_vec();
        expected.sort_unstable();
        assert_eq!(t.p50, expected[1]);
        assert_eq!([t.p95, t.p99, t.worst], [expected[2]; 3]);
        let t = measure(0, 1, |_| Ok(())).unwrap();
        assert_eq!(t.p99, t.transfers[1]);
    }

    #[test]
    fn invalid_counts_do_no_work_and_failure_ends_the_run() {
        for (w, n) in [(0, 0), (0, 100_001), (10_001, 1), (usize::MAX, usize::MAX)] {
            assert!(measure(w, n, |_| unreachable!()).is_err());
        }
        let mut calls = 0;
        let error = measure(0, 40, |_| {
            calls += 1;
            ensure!(calls != 3, "stale pixel");
            Ok(())
        })
        .unwrap_err();
        assert_eq!(calls, 3);
        assert!(error.to_string().contains("transfer 3 failed after"));
        assert_eq!(error.root_cause().to_string(), "stale pixel");
    }
}
