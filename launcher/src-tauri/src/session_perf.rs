//! Bounded, local summaries of monitor v1. No samples, file paths or free text
//! cross the launcher boundary. Busy foreground time is a measurement filter,
//! not a guess at whether the player was moving or in a menu.
use chrono::NaiveDateTime;
use serde::Serialize;

const MAX_BINS: usize = 96;
const FIRST_WIDTH: u32 = 5;
const WARMUP: u32 = 60;
const MIN_GPU: u8 = 85;
const ONE_SECOND: u64 = 1_000_000;
const CAP: usize = 10_000; // 0.1 ms histogram, final bin includes >= 1 s

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Band {
    busy_ms: u64,
    single_ms: u64,
    over_ms: u64,
}

impl Band {
    fn merge(&mut self, other: Self) {
        self.busy_ms += other.busy_ms;
        self.single_ms += other.single_ms;
        self.over_ms += other.over_ms;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPerf {
    pub busy_ms: u64,
    pub generating_target_ms: u64,
    pub single_ms: u64,
    pub longest_single_ms: u64,
    pub over_ms: u64,
    pub single_over_ms: u64,
    pub lowest_margin_mib: Option<i64>,
    pub base_fps: f64,
    pub reported_fps: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub frames: u64,
    pub start_offset: u32,
    pub bin_width: u32,
    pub bands: Vec<Band>,
}

#[derive(Default)]
pub struct PerfAccumulator {
    first: Option<i64>,
    last_busy: Option<i64>,
    streak_ms: u64,
    elapsed_us: u64,
    output: f64,
    histogram: Vec<u32>,
    summary: SessionPerf,
}

fn at(stamp: &str) -> Option<i64> {
    Some(
        NaiveDateTime::parse_from_str(stamp, "%Y-%m-%dT%H:%M:%S")
            .ok()?
            .and_utc()
            .timestamp(),
    )
}

struct Row {
    base: f64,
    output: f64,
    target: u32,
    busy: bool,
    margin: Option<i64>,
    span: u64,
    times: [u32; 240],
    n: usize,
}

fn parse(msg: &str) -> Option<Row> {
    if msg.len() > 4096 {
        return None;
    }
    let mut fields = msg.strip_prefix("v1 ")?.split_ascii_whitespace();
    let base: f64 = fields.next()?.strip_prefix("render=")?.parse().ok()?;
    let output: f64 = fields.next()?.strip_prefix("output=")?.parse().ok()?;
    let provider = fields.next()?.strip_prefix("path=")?;
    let target: u32 = fields.next()?.strip_prefix("target=")?.parse().ok()?;
    let focus = fields.next()?.strip_prefix("focus=")?;
    let gpu: i16 = fields.next()?.strip_prefix("gpu=")?.parse().ok()?;
    let (used, budget) = fields.next()?.strip_prefix("vram=")?.split_once('/')?;
    let (used, budget) = (used.parse::<u32>().ok()?, budget.parse::<u32>().ok()?);
    if !(base > 0. && base <= 5000.)
        || !(0.0..=20000.).contains(&output)
        || !matches!(provider, "Streamline" | "NGX" | "FSR" | "MVFG" | "Off")
        || !(1..=16).contains(&target)
        || !matches!(focus, "-1" | "0" | "1")
        || !(-1..=100).contains(&gpu)
    {
        return None;
    }
    let mut row = Row {
        base,
        output,
        target: if provider == "Off" { 1 } else { target },
        busy: focus == "1" && gpu >= i16::from(MIN_GPU),
        margin: (budget != 0).then_some(i64::from(budget) - i64::from(used)),
        span: 0,
        times: [0; 240],
        n: 0,
    };
    let times = fields.next()?.strip_prefix("us=")?;
    if fields.next().is_some() {
        return None;
    }
    for t in times.split(',') {
        let us = t.parse::<u32>().ok()?;
        if us == 0 || row.n == row.times.len() {
            return None;
        }
        row.times[row.n] = us;
        row.n += 1;
        row.span += u64::from(us);
    }
    // Discard long suspend intervals and incomplete uncapped samples.
    let covered = row.base * row.span as f64 / ONE_SECOND as f64;
    if !(100_000..=5_000_000).contains(&row.span) || (covered - row.n as f64).abs() > 2.0 {
        return None;
    }
    Some(row)
}

impl PerfAccumulator {
    pub fn push(&mut self, stamp: &str, msg: &str) {
        let (Some(t), Some(row)) = (at(stamp), parse(msg)) else {
            return;
        };
        let start = *self.first.get_or_insert(t);
        let Ok(elapsed) = u32::try_from(t - start) else {
            return;
        };
        if !(WARMUP..=7 * 86400).contains(&elapsed) || !row.busy {
            self.streak_ms = 0;
            return;
        }
        if self.last_busy.is_some_and(|prev| t < prev) {
            return;
        }
        if self.last_busy.is_none_or(|prev| t - prev > 2) {
            self.streak_ms = 0;
        }
        self.last_busy = Some(t);
        let s = &mut self.summary;
        if s.bands.is_empty() {
            s.start_offset = elapsed;
            s.bin_width = FIRST_WIDTH;
            self.histogram.resize(CAP + 1, 0);
        }
        let x = elapsed - s.start_offset;
        while (x / s.bin_width) as usize >= MAX_BINS {
            let len = s.bands.len();
            for k in 0..len.div_ceil(2) {
                let mut merged = s.bands[2 * k];
                if 2 * k + 1 < len {
                    merged.merge(s.bands[2 * k + 1]);
                }
                s.bands[k] = merged;
            }
            s.bands.truncate(len.div_ceil(2));
            s.bin_width *= 2;
        }
        let bin = (x / s.bin_width) as usize;
        s.bands.resize(bin + 1, Band::default());
        let band = &mut s.bands[bin];
        let ms = (row.span + 500) / 1000;
        let single = row.target > 1 && (0.98..=1.02).contains(&(row.output / row.base));
        s.busy_ms += ms;
        band.busy_ms += ms;
        if row.target > 1 {
            s.generating_target_ms += ms;
        }
        if single {
            s.single_ms += ms;
            band.single_ms += ms;
            self.streak_ms += ms;
            s.longest_single_ms = s.longest_single_ms.max(self.streak_ms);
        } else {
            self.streak_ms = 0;
        }
        if let Some(margin) = row.margin {
            s.lowest_margin_mib = Some(s.lowest_margin_mib.map_or(margin, |old| old.min(margin)));
            if margin < 0 {
                band.over_ms += ms;
                s.over_ms += ms;
                if single {
                    s.single_over_ms += ms;
                }
            }
        }
        self.elapsed_us += row.span;
        self.output += row.output * row.span as f64;
        s.frames += row.n as u64;
        for &us in &row.times[..row.n] {
            self.histogram[((us as usize + 50) / 100).min(CAP)] += 1;
        }
    }

    pub fn finish(self) -> Option<SessionPerf> {
        if self.elapsed_us == 0 {
            return None;
        }
        let mut s = self.summary;
        s.reported_fps = self.output / self.elapsed_us as f64;
        s.base_fps = s.frames as f64 * ONE_SECOND as f64 / self.elapsed_us as f64;
        let percentile = |p: u64| {
            let k = (s.frames * p).div_ceil(100);
            let mut seen = 0;
            self.histogram
                .iter()
                .position(|&n| {
                    seen += u64::from(n);
                    seen >= k
                })
                .unwrap_or(CAP) as f64
                / 10.
        };
        s.p95_ms = percentile(95);
        s.p99_ms = percentile(99);
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ONE: &str = "v1 render=4.00 output=4.00 path=Streamline target=4 focus=1 gpu=95 vram=6000/5700 us=100000,200000,300000,400000";

    #[test]
    fn discard_warmup_and_background_and_break_streaks() {
        let mut p = PerfAccumulator::default();
        for (stamp, line) in [
            ("23:58:59", ONE.to_string()),
            ("23:59:58", ONE.to_string()),
            ("23:59:59", ONE.to_string()),
            ("00:00:00", ONE.to_string()),
            ("00:00:01", ONE.replace("focus=1", "focus=0")),
            ("00:00:02", ONE.to_string()),
            ("00:00:04", ONE.replace("gpu=95", "gpu=84")),
            (
                "00:00:05",
                ONE.replace("output=4", "output=16")
                    .replace("6000/5700", "4000/5700"),
            ),
        ] {
            let day = if stamp.starts_with("23") { 1 } else { 2 };
            p.push(&format!("2026-01-0{day}T{stamp}"), &line);
        }
        let s = p.finish().unwrap();
        assert_eq!(
            (s.busy_ms, s.single_ms, s.longest_single_ms),
            (4000, 3000, 2000)
        );
        assert_eq!(
            (s.single_over_ms, s.over_ms, s.lowest_margin_mib),
            (3000, 3000, Some(-300))
        );
        assert_eq!((s.base_fps, s.reported_fps, s.frames), (4., 7., 16));
        assert_eq!((s.p95_ms, s.p99_ms), (400., 400.));
        assert_eq!(s.bands.len(), 2);
    }

    #[test]
    fn unknown_or_off_cannot_report_a_stall() {
        let mut p = PerfAccumulator::default();
        p.push("2026-01-01T00:00:00", ONE);
        p.push("2026-01-01T00:01:00", &ONE.replace("focus=1", "focus=-1"));
        p.push("2026-01-01T00:01:01", &ONE.replace("gpu=95", "gpu=-1"));
        p.push(
            "2026-01-01T00:01:02",
            &ONE.replace("Streamline", "Off").replace("6000/5700", "0/0"),
        );
        let s = p.finish().unwrap();
        assert_eq!(
            (s.busy_ms, s.single_ms, s.generating_target_ms),
            (1000, 0, 0)
        );
        assert_eq!(s.lowest_margin_mib, None);
        assert!(parse(&ONE.replace("4.00", "NaN")).is_none());
        assert!(parse(&ONE.replace("output=4.00", "output=inf")).is_none());
        assert!(parse(&ONE.replace("400000", "9000000")).is_none());
        assert!(parse(&ONE.replace("gpu=95", "gpu=101")).is_none());
        assert!(parse(&format!("{ONE}{}", ",1".repeat(240))).is_none());
        assert!(PerfAccumulator::default().finish().is_none());
    }

    #[test]
    fn time_buckets_preserve_counts_across_hours_and_gaps() {
        let mut p = PerfAccumulator::default();
        for i in 0..24 {
            p.push(&format!("2026-01-01T{i:02}:00:00"), ONE);
        }
        let s = p.finish().unwrap();
        assert!(s.bands.len() <= MAX_BINS);
        assert_eq!(s.bands.iter().map(|b| b.busy_ms).sum::<u64>(), 23000);
        assert_eq!(
            s.bands.iter().map(|b| b.single_ms).sum::<u64>(),
            s.single_ms
        );
        assert_eq!(s.bands.iter().map(|b| b.over_ms).sum::<u64>(), s.over_ms);
        assert_eq!(s.longest_single_ms, 1000);
    }
}
