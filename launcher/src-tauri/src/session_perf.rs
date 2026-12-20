//! Bounded, local summaries of monitor v1. No samples, file paths or free text
//! cross the launcher boundary. Busy foreground time is a measurement filter,
//! not a guess at whether the player was moving or in a menu.
use chrono::NaiveDateTime;
use serde::Serialize;

mod gaps;

/// Pair a size line with the following monitor sample. A log can be
/// truncated or interleaved, so never carry an old size across samples.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sizes {
    at: i64,
    pixels: [u32; 4],
}

impl Sizes {
    fn parse(stamp: &str, msg: &str) -> Option<Self> {
        if msg.len() > 80 {
            return None;
        }
        let (output, client) = msg.strip_prefix("v1 output=")?.split_once(" client=")?;
        let (w, h) = output.split_once('x')?;
        let (cw, ch) = client.split_once('x')?;
        let pixels = [
            w.parse().ok()?,
            h.parse().ok()?,
            cw.parse().ok()?,
            ch.parse().ok()?,
        ];
        pixels
            .iter()
            .all(|n| (64..=32_768).contains(n))
            .then_some(Self {
                at: gaps::timestamp(stamp)?,
                pixels,
            })
    }

    fn recent(self, stamp: &str) -> Option<[u32; 4]> {
        let age = gaps::timestamp(stamp)? - self.at;
        (0..=200_000).contains(&age).then_some(self.pixels)
    }
}

#[derive(Default, Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Window {
    /// Swap chain width and height followed by client width and height.
    last: [u32; 4],
    samples: u32,
    scaled_down: u32,
    changed: bool,
}

impl Window {
    fn record(&mut self, value: [u32; 4]) {
        let [w, h, cw, ch] = value;
        self.changed |= self.samples != 0 && self.last != value;
        self.last = value;
        self.samples = self.samples.saturating_add(1);
        if w > cw || h > ch {
            self.scaled_down = self.scaled_down.saturating_add(1);
        }
    }
}

const MAX_BINS: usize = 96;
const FIRST_WIDTH: u32 = 5;
const WARMUP: u32 = 60;
const MIN_GPU: u8 = 85;
const ONE_SECOND: u64 = 1_000_000;
const CAP: usize = 10_000; // 0.1 ms histogram, final bin includes >= 1 s
const LONG_FRAME_US: u32 = 50_000;

// The driver exposes percentiles for a small, changing set of frames.
// Keep the sums and a count so timelines can combine windows without
// mistaking a mean of window p95s for a percentile of the whole run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Reflex {
    windows: u64,
    median_us: u64,
    p95_us: u64,
}

impl Reflex {
    fn empty(&self) -> bool {
        self.windows == 0
    }

    fn merge(&mut self, other: Self) {
        self.windows += other.windows;
        self.median_us += other.median_us;
        self.p95_us += other.p95_us;
    }

    fn parse(msg: &str) -> Option<Self> {
        if msg.len() > 1024 {
            return None;
        }
        let (n, timing) = msg.strip_prefix("Reflex latency over ")?.split_once(
            " reports: PC latency, the game's part (sim start to GPU render end) median ",
        )?;
        let (median, tail) = timing.split_once(" us, p95 ")?;
        let (p95, _) = tail.split_once(" us; sim start to present start ")?;
        let median_us = median.parse::<u64>().ok()?;
        let p95_us = p95.parse::<u64>().ok()?;
        ((16..=64).contains(&n.parse::<u32>().ok()?)
            && (1..=1_000_000).contains(&median_us)
            && (median_us..=1_000_000).contains(&p95_us))
        .then_some(Self {
            windows: 1,
            median_us,
            p95_us,
        })
    }
}

/// The usage and local budget must come from the very same monitor
/// interval. Windows can change the budget many times during one run.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Memory {
    used_mib: u32,
    budget_mib: u32,
    second: u32,
}

impl Memory {
    fn margin(self) -> i64 {
        i64::from(self.budget_mib) - i64::from(self.used_mib)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Band {
    busy_ms: u64,
    single_ms: u64,
    over_ms: u64,
    memory_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    tightest: Option<Memory>,
    // Keep the exact base frame totals through rebinning. Dividing a sum
    // of FPS readings by the window length would bias short intervals.
    frames: u64,
    frame_us: u64,
    reported_frames: f64,
    over50: u64,
    longest_us: u32,
    #[serde(skip_serializing_if = "gaps::Counts::empty")]
    gaps: gaps::Counts,
    #[serde(skip_serializing_if = "Reflex::empty")]
    reflex: Reflex,
}

impl Band {
    fn record_memory(&mut self, sample: Memory, ms: u64) {
        self.memory_ms += ms;
        if self
            .tightest
            .is_none_or(|old| sample.margin() < old.margin())
        {
            self.tightest = Some(sample);
        }
    }

    fn merge(&mut self, other: Self) {
        self.busy_ms += other.busy_ms;
        self.single_ms += other.single_ms;
        self.over_ms += other.over_ms;
        if let Some(sample) = other.tightest {
            self.record_memory(sample, other.memory_ms);
        }
        self.frames += other.frames;
        self.frame_us += other.frame_us;
        self.reported_frames += other.reported_frames;
        self.over50 += other.over50;
        self.longest_us = self.longest_us.max(other.longest_us);
        self.reflex.merge(other.reflex);
        self.gaps.merge(other.gaps);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPerf {
    #[serde(skip_serializing_if = "Option::is_none")]
    window: Option<Window>,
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
    pub over50: u64,
    pub longest_us: u32,
    pub start_offset: u32,
    pub bin_width: u32,
    pub bands: Vec<Band>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    submissions: Vec<gaps::Group>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    modes: Vec<ModeTime>,
    #[serde(skip_serializing_if = "Reflex::empty")]
    reflex: Reflex,
}

/// Only count the mode requested by the matching monitor samples. A
/// provider can report a single output during part of a multi-frame run.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ModeTime {
    provider: &'static str,
    target: u32,
    busy_ms: u64,
}

impl SessionPerf {
    fn note_mode(&mut self, provider: &'static str, target: u32, ms: u64) {
        if let Some(r) = self
            .modes
            .iter_mut()
            .find(|r| r.provider == provider && r.target == target)
        {
            r.busy_ms += ms;
        } else {
            self.modes.push(ModeTime {
                provider,
                target,
                busy_ms: ms,
            });
        }
    }
}

/// Explain a short or lightly loaded session without weakening the criteria
/// for a performance report. Durations are relative to the first valid row.
/// Keep only counters and paired dimensions. No history of window activity.
#[derive(Default, Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Coverage {
    pub(crate) last_second: u32,
    samples: u32,
    after_warmup: u32,
    known_focus: u32,
    focused: u32,
    known_gpu: u32,
    peak_gpu: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    window: Option<Window>,
}

impl Coverage {
    fn note(&mut self, second: u32, row: &Row, pixels: Option<[u32; 4]>) {
        if second > 7 * 86400 || second < self.last_second {
            return;
        }
        self.last_second = second;
        self.samples = self.samples.saturating_add(1);
        if row.focus == Some(true)
            && let Some(size) = pixels
        {
            self.window.get_or_insert_with(Window::default).record(size);
        }
        if second < WARMUP {
            return;
        }
        self.after_warmup = self.after_warmup.saturating_add(1);
        if let Some(focus) = row.focus {
            self.known_focus = self.known_focus.saturating_add(1);
            if focus {
                self.focused = self.focused.saturating_add(1);
                if let Some(load) = row.gpu {
                    self.known_gpu = self.known_gpu.saturating_add(1);
                    self.peak_gpu = self.peak_gpu.max(load);
                }
            }
        }
    }
}

#[derive(Default)]
pub struct PerfAccumulator {
    coverage: Coverage,
    window: Option<Sizes>,
    first: Option<i64>,
    last_busy: Option<i64>,
    busy_since: Option<i64>,
    last_reflex: Option<i64>,
    streak_ms: u64,
    elapsed_us: u64,
    output: f64,
    histogram: Vec<u32>,
    summary: SessionPerf,
    submissions: gaps::Samples,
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
    path: &'static str,
    base: f64,
    output: f64,
    target: u32,
    busy: bool,
    focus: Option<bool>,
    gpu: Option<u8>,
    memory: Option<Memory>,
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
    // Intern the five labels once. At most 5 × 16 modes can occur.
    let path = fields.next()?.strip_prefix("path=")?;
    let provider = ["Off", "Streamline", "NGX", "FSR", "MVFG"]
        .into_iter()
        .find(|&name| name == path)?;
    let target: u32 = fields.next()?.strip_prefix("target=")?.parse().ok()?;
    let focus = fields.next()?.strip_prefix("focus=")?;
    let gpu: i16 = fields.next()?.strip_prefix("gpu=")?.parse().ok()?;
    let (used, budget) = fields.next()?.strip_prefix("vram=")?.split_once('/')?;
    let (used, budget) = (used.parse::<u32>().ok()?, budget.parse::<u32>().ok()?);
    if !(base > 0. && base <= 5000.)
        || !(0.0..=20000.).contains(&output)
        || !(1..=16).contains(&target)
        || !matches!(focus, "-1" | "0" | "1")
        || !(-1..=100).contains(&gpu)
    {
        return None;
    }
    let mut row = Row {
        path: provider,
        base,
        output,
        target: if provider == "Off" { 1 } else { target },
        busy: focus == "1" && gpu >= i16::from(MIN_GPU),
        focus: (focus != "-1").then_some(focus == "1"),
        gpu: u8::try_from(gpu).ok(),
        memory: (budget != 0).then_some(Memory {
            used_mib: used,
            budget_mib: budget,
            second: 0,
        }),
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
    /// Count a timing report only beside a recent foreground monitor row
    /// after several seconds of sustained load. Discard repeated lines.
    pub fn reflex(&mut self, stamp: &str, msg: &str) {
        let (Some(from), Some(last), Some(window)) =
            (self.busy_since, self.last_busy, Reflex::parse(msg))
        else {
            return;
        };
        let Some(t) = at(stamp) else { return };
        if !(0..=1).contains(&(t - last))
            || last - from < 3
            || self.last_reflex.is_some_and(|prev| t <= prev)
        {
            return;
        }
        if let Some(band) = self.summary.bands.last_mut() {
            self.last_reflex = Some(t);
            band.reflex.merge(window);
            self.summary.reflex.merge(window);
        }
    }

    pub fn submissions(&mut self, stamp: &str, msg: &str) {
        self.submissions.queue(stamp, msg);
    }

    pub fn window_size(&mut self, stamp: &str, msg: &str) {
        self.window = Sizes::parse(stamp, msg);
    }

    pub fn push(&mut self, stamp: &str, msg: &str) {
        self.record(stamp, msg);
        // A missing or rejected row cannot leave a batch for the next one.
        self.submissions.discard();
        self.window = None;
    }

    fn record(&mut self, stamp: &str, msg: &str) {
        let (Some(t), Some(row)) = (stamp.get(..19).and_then(at), parse(msg)) else {
            return;
        };
        let start = *self.first.get_or_insert(t);
        let Ok(elapsed) = u32::try_from(t - start) else {
            return;
        };
        if self.elapsed_us == 0 {
            self.coverage.note(elapsed, &row, self.window.and_then(|s| s.recent(stamp)));
        }
        if !(WARMUP..=7 * 86400).contains(&elapsed) || !row.busy {
            self.streak_ms = 0;
            self.busy_since = None;
            return;
        }
        if self.last_busy.is_some_and(|prev| t < prev) {
            return;
        }
        if self.last_busy.is_none_or(|prev| t - prev > 2) {
            self.streak_ms = 0;
            self.busy_since = None;
        }
        self.busy_since.get_or_insert(t);
        self.last_busy = Some(t);
        let s = &mut self.summary;
        if let Some(pixels) = self.window.and_then(|sizes| sizes.recent(stamp)) {
            s.window.get_or_insert_with(Window::default).record(pixels);
        }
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
        let ms = (row.span + 500) / 1000;
        s.note_mode(row.path, row.target, ms);
        s.bands.resize(bin + 1, Band::default());
        let band = &mut s.bands[bin];
        self.submissions
            .record(stamp, row.path, row.target, &mut band.gaps);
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
        if let Some(mut sample) = row.memory {
            sample.second = elapsed;
            band.record_memory(sample, ms);
            let margin = sample.margin();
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
        band.frames += row.n as u64;
        band.frame_us += row.span;
        band.reported_frames += row.output * row.span as f64 / ONE_SECOND as f64;
        for &us in &row.times[..row.n] {
            self.histogram[((us as usize + 50) / 100).min(CAP)] += 1;
            band.over50 += u64::from(us > LONG_FRAME_US);
            band.longest_us = band.longest_us.max(us);
        }
    }

    pub(crate) fn incomplete(&self) -> Option<Coverage> {
        (self.elapsed_us == 0 && self.coverage.samples > 0).then(|| self.coverage.clone())
    }

    pub fn finish(self) -> Option<SessionPerf> {
        if self.elapsed_us == 0 {
            return None;
        }
        let mut s = self.summary;
        s.reported_fps = self.output / self.elapsed_us as f64;
        s.base_fps = s.frames as f64 * ONE_SECOND as f64 / self.elapsed_us as f64;
        s.over50 = s.bands.iter().map(|b| b.over50).sum();
        s.longest_us = s.bands.iter().map(|b| b.longest_us).max().unwrap_or(0);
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
        s.submissions = self.submissions.finish();
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ONE: &str = "v1 render=4.00 output=4.00 path=Streamline target=4 focus=1 gpu=95 vram=6000/5700 us=100000,200000,300000,400000";
    const TIMING: &str = "Reflex latency over 64 reports: PC latency, the game's part (sim start to GPU render end) median 44100 us, p95 59000 us; sim start to present start median 30251 us, p95 48900 us; present end to GPU render end no samples";

    #[test]
    fn short_sessions_explain_missing_frames_without_using_startup_timings() {
        let mut p = PerfAccumulator::default();
        assert_eq!(p.incomplete(), None);
        let start = "2026-01-01T00:00:00Z";
        let early = "2026-01-01T00:00:59Z";
        p.push(start, "invalid");
        assert_eq!(p.incomplete(), None);
        p.push(start, ONE);
        p.window_size(early, "v1 output=3840x1080 client=1024x768");
        p.push(early, ONE);
        let c = p.incomplete().unwrap();
        assert_eq!((c.samples, c.last_second, c.after_warmup), (2, 59, 0));
        assert_eq!(c.window.as_ref().unwrap().scaled_down, 1);
        assert!(p.finish().is_none());
    }

    #[test]
    fn unavailable_focus_background_missing_gpu_and_low_load_stay_distinct() {
        let mut p = PerfAccumulator::default();
        p.push("2026-01-01T00:00:00Z", ONE);
        p.push("2026-01-01T00:01:00Z", &ONE.replace("focus=1", "focus=-1"));
        p.push("2026-01-01T00:01:01Z", &ONE.replace("focus=1", "focus=0"));
        p.push("2026-01-01T00:01:02Z", &ONE.replace("gpu=95", "gpu=-1"));
        p.push("2026-01-01T00:01:03Z", &ONE.replace("gpu=95", "gpu=84"));
        p.push("2026-01-01T00:01:02Z", &ONE.replace("gpu=95", "gpu=83"));
        p.push("2026-04-01T00:01:05Z", ONE);
        let c = p.incomplete().unwrap();
        assert_eq!((c.samples, c.after_warmup, c.known_focus, c.focused, c.known_gpu, c.peak_gpu), (5, 4, 3, 2, 1, 84));
        p.push("2026-01-01T00:01:04Z", &ONE.replace("gpu=95", "gpu=85"));
        assert_eq!(p.incomplete(), None);
        assert_eq!(p.finish().unwrap().frames, 4);
    }

    #[test]
    fn scaled_windows_use_only_fresh_foreground_pairs() {
        let mut p = PerfAccumulator::default();
        let wide = "v1 output=5120x1440 client=1024x768";
        let same = "v1 output=5120x1440 client=5120x1440";
        let start = "2026-01-01T00:00:00Z";
        p.window_size(start, wide);
        p.push(start, ONE);
        let base = "2026-01-01T00:01:00Z";
        p.window_size(base, wide);
        p.push("2026-01-01T00:01:00.200001Z", ONE);
        p.window_size(base, wide);
        p.push("2026-01-01T00:01:00.200000Z", ONE);
        p.push("2026-01-01T00:01:01Z", ONE);
        let now = "2026-01-01T00:01:02Z";
        p.window_size(now, wide);
        p.push(now, &ONE.replace("focus=1", "focus=0"));
        p.window_size(now, wide);
        p.push(now, "invalid");
        p.push(now, ONE);
        p.window_size(now, same);
        p.push(now, ONE);
        let sizes = p.summary.window.unwrap();
        assert_eq!(sizes.last, [5120, 1440, 5120, 1440]);
        assert_eq!(
            (sizes.samples, sizes.scaled_down, sizes.changed),
            (2, 1, true)
        );
        for bad in [
            "",
            "v1 output=1x0 client=640x480",
            "v1 output=99999x900 client=640x480",
            "v1 output=800x600 client=800x600 extra",
        ] {
            assert!(Sizes::parse(now, bad).is_none());
        }
    }

    #[test]
    fn requested_modes_stay_separate_from_reported_output() {
        let mut p = PerfAccumulator::default();
        p.push("2026-01-01T00:00:00Z", ONE);
        p.push("2026-01-01T00:01:00Z", ONE);
        p.push("2026-01-01T00:01:01Z", &ONE.replace("4 focus", "3 focus"));
        p.push("2026-01-01T00:01:02Z", &ONE.replace("focus=1", "focus=0"));
        p.push("2026-01-01T00:01:03Z", &ONE.replace("Streamline", "NGX"));
        p.push(
            "2026-01-01T00:01:04Z",
            &ONE.replace("output=4", "output=16"),
        );
        let s = p.finish().unwrap();
        assert_eq!((s.busy_ms, s.single_ms), (4000, 3000));
        assert_eq!(s.modes.len(), 3);
        let got: Vec<_> = s
            .modes
            .iter()
            .map(|m| (m.provider, m.target, m.busy_ms))
            .collect();
        assert_eq!(
            got,
            vec![
                ("Streamline", 4, 2000),
                ("Streamline", 3, 1000),
                ("NGX", 4, 1000)
            ]
        );
    }

    #[test]
    fn submission_batches_follow_focus_busy_provider_target_and_time() {
        let mut p = PerfAccumulator::default();
        let ngx = ONE.replace("Streamline", "NGX");
        let batch = "v1 path=NGX target=4 us=1,3999,4000,16666,16667,1000000";
        let mut pair = |start: &str, end: &str, data: &str, meter: &str| {
            p.submissions(&format!("2026-01-01T00:{start}Z"), data);
            p.push(&format!("2026-01-01T00:{end}Z"), meter);
        };
        pair("00:00.0", "00:00.01", batch, &ngx); // warmup
        pair("01:00.0", "01:00.1", batch, ONE);
        pair(
            "01:01.0",
            "01:01.1",
            batch,
            &ngx.replace("4 focus", "3 focus"),
        );
        pair(
            "01:02.0",
            "01:02.1",
            batch,
            &ngx.replace("focus=1", "focus=0"),
        );
        pair(
            "01:03.0",
            "01:03.1",
            batch,
            &ngx.replace("gpu=95", "gpu=45"),
        );
        pair("01:04.0", "01:04.200001", batch, &ngx);
        pair("01:05.9", "01:06.1", batch, &ngx);
        pair("01:05.9", "01:06.1", batch, &ngx); // same batch twice
        pair("01:07.2", "01:07.11", batch, &ngx);
        pair("01:08.0", "01:08.1", batch, "bad");
        p.push("2026-01-01T00:01:08.11Z", &ngx);
        p.push("2026-01-01T01:00:00Z", &ngx);
        let stats = p.finish().unwrap();
        assert_eq!(stats.submissions.len(), 1);
        let json = serde_json::to_value(stats).unwrap();
        let g = &json["submissions"][0];
        assert_eq!(g["provider"], "NGX");
        assert_eq!(g["count"], 6);
        assert_eq!(g["short"], 2);
        assert_eq!(g["long"], 2);
        assert_eq!(g["medianMs"], 4.);
        assert!(g["p95Ms"].is_null());
        assert_eq!(json["bands"][0]["gaps"]["peakUs"], 1_000_000);
    }

    #[test]
    fn submission_percentiles_use_all_samples_and_split_changed_multipliers() {
        let mut p = PerfAccumulator::default();
        p.push("2026-01-01T00:00:00", ONE);
        let meter = ONE.replace("Streamline", "FSR");
        let list = |n| std::iter::repeat_n("8000", n).collect::<Vec<_>>().join(",");
        for bad in ["0", "1,", "1000001", "-1", "+12", &list(241)] {
            p.submissions(
                "2026-01-01T00:01:00Z",
                &format!("v1 path=FSR target=4 us={bad}"),
            );
            p.push("2026-01-01T00:01:00Z", &meter);
        }
        for (i, values) in [list(96), "17500,18000,19000,20000".into(), list(240)]
            .iter()
            .enumerate()
        {
            let t = format!("2026-01-01T00:01:0{}Z", i + 1);
            let target = if i == 2 { "3" } else { "4" };
            p.submissions(&t, &format!("v1 path=FSR target={target} us={values}"));
            p.push(&t, &meter.replace("target=4", &format!("target={target}")));
        }
        let json = serde_json::to_value(p.finish().unwrap()).unwrap();
        let groups = json["submissions"].as_array().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0]["count"], 240);
        assert_eq!(groups[1]["count"], 100);
        assert_eq!(groups[1]["p95Ms"], 8.);
        assert_eq!(groups[1]["p99Ms"], 19.);
        assert_eq!(json["bands"][0]["gaps"]["count"], 340);
    }

    #[test]
    fn driver_reports_require_recent_sustained_load_and_survive_coarsening() {
        let mut p = PerfAccumulator::default();
        p.push("2026-01-01T00:00:00", ONE);
        for i in 0..10 {
            let t = format!("2026-01-01T00:01:0{i}");
            p.push(&t, ONE);
            if [0, 3, 8].contains(&i) {
                p.reflex(&t, TIMING);
                p.reflex(&t, TIMING);
            }
        }
        p.push("2026-01-01T00:01:10", &ONE.replace("focus=1", "focus=0"));
        p.reflex("2026-01-01T00:01:10", TIMING);
        p.push("2026-01-01T00:01:11", ONE);
        p.reflex("2026-01-01T00:01:11", TIMING);
        p.reflex("2026-01-01T00:02:11", TIMING);
        p.push("2026-01-01T01:00:00", ONE);
        p.reflex("2026-01-01T01:00:00", TIMING);
        let s = p.finish().unwrap();
        assert_eq!(
            s.reflex,
            Reflex {
                windows: 2,
                median_us: 88_200,
                p95_us: 118_000
            }
        );
        assert_eq!(s.bands[0].reflex, s.reflex);
        assert!(s.bands.last().unwrap().reflex.empty());
    }

    #[test]
    fn reject_missing_misordered_and_out_of_range_timings() {
        for (from, to) in [
            ("64 reports", "1 reports"),
            ("64 reports", "65 reports"),
            ("44100", "0"),
            ("44100", "67000"),
            ("44100", "NaN"),
            ("59000", "18446744073709551615"),
            ("median 44100 us, p95 59000 us", "no samples"),
            ("sim start to GPU render end", "another stage"),
        ] {
            assert!(Reflex::parse(&TIMING.replace(from, to)).is_none());
        }
        assert!(Reflex::parse(&TIMING.repeat(8)).is_none());
    }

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
    fn local_budget_readings_stay_paired_through_rebinning_and_gaps() {
        let mut p = PerfAccumulator::default();
        for (at, usage) in [
            ("00:00:00", "19000/10000"),
            ("00:01:00", "11200/12000"),
            ("00:01:01", "10000/9400"),
            ("00:01:05", "8600/8000"),
            ("00:01:10", "0/0"),
            ("01:03:00", "11500/11712"),
        ] {
            p.push(
                &format!("2026-01-01T{at}"),
                &ONE.replace("6000/5700", usage),
            );
        }
        let s = p.finish().unwrap();
        assert!(s.bin_width > FIRST_WIDTH);
        assert_eq!(s.lowest_margin_mib, Some(-600));
        assert_eq!(s.busy_ms, 5000);
        assert_eq!(s.over_ms, 2000);
        assert_eq!(
            s.bands[0].tightest,
            Some(Memory {
                used_mib: 10000,
                budget_mib: 9400,
                second: 61
            })
        );
        assert_eq!(s.bands.iter().map(|b| b.memory_ms).sum::<u64>(), 4000);
        assert_eq!(s.bands.iter().filter(|b| b.tightest.is_some()).count(), 2);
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
    fn exact_totals_and_strict_fifty_ms_survive_rebinning() {
        let mut p = PerfAccumulator::default();
        p.push("2026-01-01T00:00:00", ONE);
        let near = ONE
            .replace("4.00", "20.00")
            .replace("100000,200000,300000,400000", "50000,50001,49998,50001");
        p.push("2026-01-01T00:01:00", &near);
        p.push("2026-01-01T00:01:06", &ONE.replace("output=4", "output=16"));
        p.push("2026-01-01T00:01:07", &ONE.replace("focus=1", "focus=0"));
        p.push("2026-01-01T10:00:00", &near);
        let s = p.finish().unwrap();
        assert_eq!((s.frames, s.over50, s.longest_us), (12, 8, 400000));
        let first = &s.bands[0];
        assert_eq!((first.frames, first.frame_us), (8, 1_200_000));
        assert_eq!(first.reported_frames, 20.0);
        assert_eq!((first.over50, first.longest_us), (6, 400000));
        assert_eq!(s.bands[1].frame_us, 0);
        assert_eq!(s.bands.last().unwrap().longest_us, 50001);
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
        assert_eq!(s.bands.iter().map(|b| b.frames).sum::<u64>(), s.frames);
        assert_eq!(s.over50, 92);
        assert_eq!(s.longest_single_ms, 1000);
    }
}
