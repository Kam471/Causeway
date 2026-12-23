//! Wall times of complete synthetic transfers. Neither a GPU timer nor game FPS.
use std::io::{self, Write};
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
    Ok(Timings::summarize(transfers, warmup))
}

impl Timings {
    fn summarize(transfers: Vec<Duration>, warmup: usize) -> Self {
        // measure validates the counts before any work. Exclude the first
        // transfer and every warmup, even when there are no warmup iterations.
        let mut measured = transfers[1 + warmup..].to_vec();
        measured.sort_unstable();
        let percentile = |p: usize| measured[(measured.len() * p).div_ceil(100) - 1];
        Self {
            transfers,
            warmup,
            p50: percentile(50),
            p95: percentile(95),
            p99: percentile(99),
            worst: percentile(100),
        }
    }

    /// Emit the validated trace in dispatch order. Propagate write errors so
    /// a full disk or closed pipe cannot be reported as a successful capture.
    pub fn write_csv(&self, mut writer: impl Write) -> io::Result<()> {
        writeln!(writer, "phase,transfer,pattern,wall_ns")?;
        for (i, duration) in self.transfers.iter().enumerate() {
            let phase = if i == 0 {
                "first"
            } else if i <= self.warmup {
                "warmup"
            } else {
                "sample"
            };
            writeln!(
                writer,
                "{phase},{},{},{}",
                i + 1,
                i % 2,
                duration.as_nanos()
            )?;
        }
        writer.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_rank_excludes_the_first_and_warmups_but_the_csv_keeps_them() {
        let ns = Duration::from_nanos;
        let trace = [900, 800]
            .into_iter()
            .chain((1..=100).rev())
            .map(ns)
            .collect();
        let t = Timings::summarize(trace, 1);
        assert_eq!([t.p50, t.p95, t.p99, t.worst], [50, 95, 99, 100].map(ns));
        let mut csv = Vec::new();
        t.write_csv(&mut csv).unwrap();
        let csv = std::str::from_utf8(&csv).unwrap();
        assert!(csv.starts_with(
            "phase,transfer,pattern,wall_ns\nfirst,1,0,900\nwarmup,2,1,800\nsample,3,0,100\n"
        ));
        assert_eq!(csv.lines().count(), 103);
        assert!(csv.ends_with("sample,102,1,1\n"));
        assert!(t.write_csv(&mut [0u8; 20][..]).is_err());
    }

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
