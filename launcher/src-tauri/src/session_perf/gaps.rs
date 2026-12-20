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
}

struct Batch {
    key: (&'static str, u32),
    time: i64,
    times: [u32; 240],
    n: usize,
}

fn timestamp(stamp: &str) -> Option<i64> {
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

struct Histogram {
    counts: Counts,
    buckets: Vec<u32>,
}

impl Histogram {
    fn percentile(&self, pct: u64) -> f64 {
        let rank = (self.counts.count * pct).div_ceil(100);
        let mut total = 0;
        self.buckets
            .iter()
            .position(|&n| {
                total += u64::from(n);
                total >= rank
            })
            .unwrap_or(CAP) as f64
            / 10.
    }

    fn add(&mut self, times: &[u32], window: &mut Counts) {
        let mut counts = Counts {
            count: times.len() as u64,
            ..Counts::default()
        };
        for &us in times {
            counts.short += u64::from(us < 4000);
            counts.long += u64::from(us * 60 > 1_000_000);
            counts.peak_us = counts.peak_us.max(us);
            let slot = &mut self.buckets[(us as usize + 50) / 100];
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
                counts: Counts::default(),
                buckets: vec![0; CAP + 1],
            })
            .add(&batch.times[..batch.n], window);
    }

    pub(super) fn finish(self) -> Vec<Group> {
        self.groups
            .into_iter()
            .map(|((provider, target), stats)| Group {
                provider,
                target,
                counts: stats.counts,
                median_ms: stats.percentile(50),
                p95_ms: (stats.counts.count >= 20).then(|| stats.percentile(95)),
                p99_ms: (stats.counts.count >= 100).then(|| stats.percentile(99)),
            })
            .collect()
    }
}
