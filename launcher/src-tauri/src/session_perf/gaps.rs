//! Submission timings only exist when Causeway makes the individual
//! calls. Require the matching foreground monitor line. Keep one bounded
//! histogram per observed provider and requested factor, never the log.
use super::{CAP, ONE_SECOND};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Counts {
    count: u64,
    short: u64,
    long: u64,
    peak_us: u32,
    pairs: u64,
    change_us: u64,
}

impl Counts {
    pub(super) fn empty(&self) -> bool {
        self.count == 0
    }

    pub(super) fn merge(&mut self, other: Self) {
        self.count += other.count;
        self.short += other.short;
        self.long += other.long;
        self.peak_us = self.peak_us.max(other.peak_us);
        self.pairs += other.pairs;
        self.change_us += other.change_us;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Group {
    provider: &'static str,
    target: u32,
    #[serde(flatten)]
    counts: Counts,
    median_ms: f64,
    p95_ms: Option<f64>,
    p99_ms: Option<f64>,
    change_median_ms: Option<f64>,
    change_p95_ms: Option<f64>,
    gaps_by_cap: [GapWindow; 3],
}

struct Batch {
    key: (&'static str, u32),
    time: i64,
    times: [u32; 240],
    n: usize,
}

pub(super) fn timestamp(stamp: &str) -> Option<i64> {
    (stamp.len() <= 32 && stamp.ends_with('Z')).then(|| {
        chrono::DateTime::parse_from_rfc3339(stamp)
            .ok()
            .map(|t| t.timestamp_micros())
    })?
}

impl Batch {
    fn parse(stamp: &str, msg: &str) -> Option<Self> {
        if msg.len() > 2048 {
            return None;
        }
        let (provider, rest) = msg.strip_prefix("v1 path=")?.split_once(" target=")?;
        let name = match provider {
            "NGX" => "NGX",
            "FSR" => "FSR",
            "MVFG" => "MVFG",
            _ => return None,
        };
        let (factor, list) = rest.split_once(" us=")?;
        if !matches!(factor, "2" | "3" | "4") {
            return None;
        }
        let mut batch = Self {
            key: (name, factor.parse().ok()?),
            time: timestamp(stamp)?,
            times: [0; 240],
            n: 0,
        };
        for v in list.split(',') {
            if batch.n == batch.times.len() || v.len() > 7 || !v.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            let us: u32 = v.parse().ok()?;
            if !(1..=ONE_SECOND as u32).contains(&us) {
                return None;
            }
            batch.times[batch.n] = us;
            batch.n += 1;
        }
        Some(batch)
    }
}

/// Exact counts against the three base frame caps in the launcher. Each
/// sample is a submission gap in microseconds. Do not bucket first. At a
/// 120 Hz reference a 12,501 µs sample must still count as over 12.5 ms.
#[derive(Debug, Default, Copy, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct GapWindow {
    below_half: u64,
    above_one_and_a_half: u64,
}

impl GapWindow {
    fn record(&mut self, us: u32, hz: u64) {
        let fraction = u64::from(us) * hz;
        self.below_half += u64::from(fraction < 500_000);
        self.above_one_and_a_half += u64::from(fraction > 1_500_000);
    }
}

struct Histogram {
    gaps_by_cap: [GapWindow; 3],
    counts: Counts,
    buckets: Vec<u32>,
    changes: Vec<u32>,
}

impl Histogram {
    fn percentile(&self, pct: u64) -> f64 {
        Self::of(&self.buckets, self.counts.count, pct)
    }

    fn change(&self, pct: u64, samples: u64) -> Option<f64> {
        (self.counts.pairs >= samples).then(|| Self::of(&self.changes, self.counts.pairs, pct))
    }

    fn of(buckets: &[u32], count: u64, pct: u64) -> f64 {
        let rank = (count * pct).div_ceil(100);
        let mut total = 0;
        buckets
            .iter()
            .position(|&n| {
                total += u64::from(n);
                total >= rank
            })
            .unwrap_or(CAP) as f64
            / 10.
    }

    fn add(&mut self, times: &[u32], target: u32, window: &mut Counts) {
        let mut counts = Counts {
            count: times.len() as u64,
            ..Counts::default()
        };
        for &us in times {
            for (spread, cap) in self.gaps_by_cap.iter_mut().zip([30_u64, 40, 60]) {
                spread.record(us, cap * u64::from(target));
            }
            counts.short += u64::from(us < 4000);
            counts.long += u64::from(us * 60 > 1_000_000);
            counts.peak_us = counts.peak_us.max(us);
            let slot = &mut self.buckets[(us as usize + 50) / 100];
            *slot = slot.saturating_add(1);
        }
        // The layer may discard the beginning of a long batch. A new
        // batch can also follow a pause, focus loss or generator change.
        // Only compare neighbours that arrived together. Work on exact
        // durations before rounding, so two equal gaps mean zero change.
        for pair in times.windows(2) {
            let delta = pair[0].abs_diff(pair[1]);
            counts.pairs += 1;
            counts.change_us += u64::from(delta);
            let slot = &mut self.changes[(delta as usize + 50) / 100];
            *slot = slot.saturating_add(1);
        }
        self.counts.merge(counts);
        window.merge(counts);
    }
}

#[derive(Default)]
pub(super) struct Samples {
    pending: Option<Batch>,
    last: Option<i64>,
    groups: BTreeMap<(&'static str, u32), Histogram>,
}

impl Samples {
    pub(super) fn queue(&mut self, stamp: &str, msg: &str) {
        self.pending = Batch::parse(stamp, msg);
    }

    pub(super) fn discard(&mut self) {
        self.pending = None;
    }

    pub(super) fn record(&mut self, stamp: &str, path: &str, target: u32, window: &mut Counts) {
        let Some(batch) = self.pending.take() else {
            return;
        };
        let Some(t) = timestamp(stamp) else { return };
        if batch.key != (path, target)
            || !(0..=200_000).contains(&(t - batch.time))
            || self.last.is_some_and(|last| batch.time <= last)
        {
            return;
        }
        self.last = Some(t);
        self.groups
            .entry(batch.key)
            .or_insert_with(|| Histogram {
                gaps_by_cap: [GapWindow::default(); 3],
                counts: Counts::default(),
                buckets: vec![0; CAP + 1],
                changes: vec![0; CAP + 1],
            })
            .add(&batch.times[..batch.n], target, window);
    }

    pub(super) fn finish(self) -> Vec<Group> {
        self.groups
            .into_iter()
            .map(|((provider, target), stats)| Group {
                provider,
                target,
                counts: stats.counts,
                gaps_by_cap: stats.gaps_by_cap,
                median_ms: stats.percentile(50),
                change_median_ms: stats.change(50, 10),
                change_p95_ms: stats.change(95, 20),
                p95_ms: (stats.counts.count >= 20).then(|| stats.percentile(95)),
                p99_ms: (stats.counts.count >= 100).then(|| stats.percentile(99)),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_changes_keep_order_and_do_not_bridge_batches() {
        // Same gaps. Run A alternates every time, B changes once.
        fn group(equal_first: bool) -> (Counts, Group) {
            let mut gaps = Samples::default();
            let mut window = Counts::default();
            for i in 0..2 {
                let t = format!("2026-12-20T12:00:0{i}.0Z");
                let list = (0..11)
                    .map(|n| {
                        if (if equal_first { n < 6 } else { n % 2 == 0 }) ^ (i == 1) {
                            "6051"
                        } else {
                            "9999"
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                gaps.queue(&t, &format!("v1 path=NGX target=4 us={list}"));
                gaps.record(&t, "NGX", 4, &mut window);
                if i == 0 {
                    let h = gaps.groups.get(&("NGX", 4)).unwrap();
                    assert_eq!(h.change(95, 20), None);
                    assert_eq!(h.change(50, 10), Some(if equal_first { 0. } else { 3.9 }));
                }
            }
            (window, gaps.finish().pop().unwrap())
        }
        let (w, a) = group(false);
        let (x, b) = group(true);
        assert_eq!(a.median_ms, b.median_ms);
        assert_eq!(a.p95_ms, b.p95_ms);
        assert_eq!(a.counts, w);
        assert_eq!(w.pairs, 20);
        assert_eq!(w.change_us, 20 * 3948);
        assert_eq!(x.change_us, 2 * 3948);
        assert_eq!(a.change_median_ms, Some(3.9));
        assert_eq!(b.change_median_ms, Some(0.));
        assert_eq!(b.change_p95_ms, Some(3.9));
    }

    #[test]
    fn gap_bands_use_exact_times_and_strict_boundaries() {
        let mut gaps = GapWindow::default();
        for us in [4999, 5000, 5001, 14999, 15000, 15001] {
            gaps.record(us, 100);
        }
        assert_eq!(
            gaps,
            GapWindow {
                below_half: 1,
                above_one_and_a_half: 1
            }
        );
        let mut h = Histogram {
            counts: Counts::default(),
            gaps_by_cap: [GapWindow::default(); 3],
            buckets: vec![0; CAP + 1],
            changes: vec![0; CAP + 1],
        };
        let mut total = Counts::default();
        h.add(&[4166, 4167, 12499], 4, &mut total);
        h.add(&[12500, 12501], 4, &mut total);
        assert_eq!(h.counts, total);
        assert_eq!(total.count, 5);
        assert_eq!(total.pairs, 3);
        assert_eq!(total.change_us, 8334);
        assert_eq!(h.change(50, 10), None);
        assert_eq!(
            h.gaps_by_cap[0],
            GapWindow {
                below_half: 1,
                above_one_and_a_half: 1
            }
        );
        assert_eq!(
            h.gaps_by_cap[1],
            GapWindow {
                below_half: 0,
                above_one_and_a_half: 3
            }
        );
        assert_eq!(
            h.gaps_by_cap[2],
            GapWindow {
                below_half: 0,
                above_one_and_a_half: 3
            }
        );
    }
}
