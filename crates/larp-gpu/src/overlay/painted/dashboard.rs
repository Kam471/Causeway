//! The F9 monitor, painted on the panel thread. The large rates share
//! one interval. The plot uses rendered frames alone. Inspired by
//! Kelvaroq's panel and the time axis in FUNK 1.8.0.

use super::canvas::{Align, Canvas};
use super::sensors::{Readings, Sensors};
use super::paint::Snapshot;
use super::trend::{self, Trend};
use crate::overlay::{cadence, panels, perf};

pub(super) const POINTS: usize = 120;
const WIDTH: f32 = 324.;
const HEIGHT: f32 = 242.;
const FOOTER: f32 = 29.;
const INTERVALS: f32 = 56.;
type Rgb = [u8; 3];
const PAPER: Rgb = [247, 249, 255];
const LABEL: Rgb = [181, 200, 224];
const CORAL: Rgb = [255, 154, 126];
const MINT: Rgb = [118, 235, 203];
const AMBER: Rgb = [255, 199, 112];
const BLUE: Rgb = [138, 197, 255];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rows {
    Full,
    Graph,
    Rates,
}

impl Rows {
    fn parse(s: &str) -> Self {
        match s.trim() {
            "graph" => Self::Graph,
            "rates" => Self::Rates,
            _ => Self::Full,
        }
    }

    fn active() -> Self {
        static ROWS: std::sync::OnceLock<Rows> = std::sync::OnceLock::new();
        *ROWS.get_or_init(|| Self::parse(&std::env::var("LARP_PANEL_ROWS").unwrap_or_default()))
    }

    fn body(self) -> f32 {
        match self {
            Self::Full => HEIGHT,
            Self::Graph => 198.,
            Self::Rates => 92.,
        }
    }
}

pub(super) fn graph_seconds() -> Option<u32> {
    if Rows::active() == Rows::Rates { None } else { trend::selected() }
}

#[derive(Clone)]
pub(super) struct Details {
    pub since: std::time::Instant,
    pub width: u32,
    pub provider: &'static str,
    pub seconds: u32,
    pub tenth: Option<f32>,
    pub times: Vec<f32>,
    pub trend: Option<Box<Trend>>,
}

/// Optional readings belong on this worker. In particular, the CPU
/// counter can walk the process's threads.
#[derive(Default, Clone, Copy)]
pub(super) struct System {
    cpu: Option<f32>,
    gpu: Option<f32>,
    vram: Option<(u64, u64)>,
    focused: Option<bool>,
    sensors: Readings,
}

impl System {
    pub(super) fn read(probe: &mut Sensors) -> Self {
        // The two shorter views need the VRAM budget for the guide,
        // but can skip the hardware counters, including the thread walk.
        let gauges = Rows::active() == Rows::Full;
        Self {
            cpu: if gauges { perf::cpu_percent().map(|(_, system, _)| system) } else { None },
            gpu: if gauges { perf::monitor::gpu() } else { None },
            vram: perf::monitor::local_memory(),
            focused: crate::dlssfg::report::foreground(),
            sensors: probe.read(),
        }
    }
}

/// A 39 warning with generated frames is not a dropout. The overlay only
/// calls out a fallback when the actual output is close to one per render.
pub(super) fn fallback(fps: f64, output: f64, target: u32, why: Option<crate::fgresume::Why>) -> Option<&'static str> {
    use crate::fgresume::{OUT_OF_VRAM, Why};
    if target < 2 || fps < 1.0 || !fps.is_finite() || !output.is_finite() || output <= 0.0 || output > fps * 1.2 {
        return None;
    }
    Some(match why {
        Some(Why::NoWorld) => "Menu / load",
        Some(Why::NoCamera) => "No camera",
        Some(Why::ReadBack) => "Capture",
        Some(Why::Refused(OUT_OF_VRAM) | Why::NoState(OUT_OF_VRAM)) => "VRAM warning",
        Some(Why::Failed | Why::Refused(_)) => "FG refused",
        Some(Why::NoState(_)) => "No FG state",
        _ => "1x output",
    })
}

fn recent_p95(sorted: &[f32]) -> Option<f32> {
    // Nearest rank in the rendered-frame plot. Keep the first few samples
    // from being labelled as a useful percentile.
    (sorted.len() >= 20).then(|| sorted[(sorted.len() * 95).div_ceil(100) - 1])
}

fn headroom(memory: Option<(u64, u64)>) -> Option<(String, Rgb)> {
    let (used, budget) = memory.filter(|&(_, b)| b > 0)?;
    let distance = used.abs_diff(budget);
    let amount = if distance > 1023 { format!("{:.1} GiB", distance as f64 / 1024.) } else { format!("{distance} MiB") };
    Some(if used > budget {
        (format!("{amount} over"), AMBER)
    } else if used == budget {
        ("At budget".into(), AMBER)
    } else {
        (format!("{amount} free"), if distance < 256 { AMBER } else { MINT })
    })
}

struct Card(Canvas);

impl Card {
    fn text(&mut self, x: f32, y: f32, size: f32, color: Rgb, value: &str) -> f32 {
        let k = self.0.k;
        let weight = if size >= 14. { 600 } else { 400 };
        self.0.text(
            x * k,
            y * k,
            size * k,
            weight,
            color,
            1.,
            Align::Left,
            value,
        ) / k
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Rgb, alpha: f32) {
        if w <= 0. || h <= 0. {
            return;
        }
        let k = self.0.k;
        let (left, top) = ((x * k).round() as i32, (y * k).round() as i32);
        for row in top..(((y + h) * k).round() as i32).max(top + 1) {
            for col in left..(((x + w) * k).round() as i32).max(left + 1) {
                self.0.put(col, row, color, alpha);
            }
        }
    }

    fn rate(&mut self, x: f32, label: &str, value: f64, color: Rgb) {
        self.text(x, 38., 12., LABEL, label);
        let amount = if value.is_finite() && value > 0. {
            format!("{value:.0}")
        } else {
            "--".into()
        };
        let w = self.text(x, 48., 39., color, &amount);
        self.text(x + w + 6., 69., 12., LABEL, "FPS");
    }

    fn figure(&mut self, x: f32, label: &str, value: Option<f64>) {
        self.text(x, 157., 11., LABEL, label);
        let number = value
            .filter(|v| *v > 0. && v.is_finite())
            .map_or_else(|| "--".into(), |v| format!("{v:.1}"));
        self.text(x, 168., 18., PAPER, &number);
    }

    fn gauge(
        &mut self,
        (x, w): (f32, f32),
        label: &str,
        text: &str,
        ratio: Option<f32>,
        color: Rgb,
    ) {
        let width = self.text(x, 205., 11., LABEL, label);
        let high = ratio.is_some_and(|r| r >= 0.95) && label == "VRAM";
        let ink = if high { AMBER } else { color };
        self.text(x + width + 6., 202., 14., ink, text);
        self.rect(x, 224., w, 3., LABEL, 0.24);
        if let Some(r) = ratio {
            self.rect(x, 224., w * r.clamp(0., 1.), 3., ink, 1.);
        }
    }

    fn plot(&mut self, times: &[f32], trend: Option<&Trend>) -> Option<f32> {
        // A fixed baseline makes a stutter visible even after a long stall.
        // The ceiling is 50 ms. Mark a clipped outlier at the top edge.
        const LEFT: f32 = 14.;
        const BOTTOM: f32 = 149.;
        const W: f32 = 262.;
        const H: f32 = 54.;
        self.rect(LEFT, BOTTOM - H, W, H, BLUE, 0.06);
        for (value, label) in [(1000. / 30., "33"), (1000. / 60., "17")] {
            let y = BOTTOM - value * H / 50.;
            self.rect(LEFT, y, W, 1., LABEL, 0.24);
            self.text(282., y - 5., 10., LABEL, label);
        }
        self.text(282., BOTTOM - H - 2., 10., LABEL, "ms");
        if times.len() < 2 {
            self.text(24., 114., 12., LABEL, "Collecting frame times...");
            return None;
        }
        let mut sorted = times.to_vec();
        sorted.sort_unstable_by(f32::total_cmp);
        let hitch = 1.5 * sorted[sorted.len() / 2];
        let k = self.0.k;
        let step = W / (POINTS - 1) as f32;
        let mut previous = None;
        let count = if trend.is_some() { POINTS } else { times.len().min(POINTS) };
        for i in 0..count {
            let (ms, peak) = if let Some(t) = trend {
                let b = t.buckets[i];
                let Some(ms) = b.mean() else {
                    previous = None;
                    continue;
                };
                (ms, b.peak)
            } else {
                let ms = times[times.len() - 1 - i];
                (ms, ms)
            };
            let x = ((LEFT + W - step * i as f32) * k).round() as i32;
            let y = (BOTTOM - ms.clamp(0., 50.) * H / 50.) * k;
            let color = if ms > hitch || ms > 50. { AMBER } else { MINT };
            if let Some((x0, y0)) = previous {
                for xi in x..x0 {
                    let yi: f32 = y + (y0 - y) * (xi - x) as f32 / (x0 - x) as f32;
                    let next: f32 = y + (y0 - y) * (xi + 1 - x) as f32 / (x0 - x) as f32;
                    let edge = yi.max(next).round() as i32;
                    for row in edge..(BOTTOM * k).round() as i32 {
                        self.0.put(xi, row, color, 0.13);
                    }
                    for row in (yi.min(next) - 0.7 * k).round() as i32..=edge {
                        self.0.put(xi, row, color, 0.98);
                    }
                }
            }
            if trend.is_some() {
                // Show isolated columns, even when there were no completed
                // frames immediately before or after this one.
                self.0.put(x, y.round() as i32, color, 1.);
                let top = (BOTTOM - peak.clamp(0., 50.) * H / 50.) * k;
                let spike = peak > hitch || peak > 50.;
                let tint = if spike { AMBER } else { MINT };
                for yi in top.round() as i32..y.round() as i32 {
                    self.0.put(x, yi, tint, if spike { 0.85 } else { 0.38 });
                }
                if spike {
                    for xi in x - 1..=x + 1 {
                        self.0.put(xi, top.round() as i32, AMBER, 1.);
                    }
                }
            }
            previous = Some((x, y));
        }
        recent_p95(&sorted)
    }
}

pub(super) fn paint(s: &Snapshot, d: &Details, sys: System) -> Canvas {
    let strip = cadence::read(s.generation.0, d.provider, d.since, &d.times, sys.focused);
    paint_rows(s, d, sys, Rows::active(), perf::guide(), strip)
}

fn paint_rows(
    s: &Snapshot,
    d: &Details,
    sys: System,
    rows: Rows,
    guide: bool,
    strip: Option<cadence::Row>,
) -> Canvas {
    let board = sys.sensors.text();
    let measures = rows.body() + if board.is_some() { 28. } else { 0. };
    let body = measures + if strip.is_some() { INTERVALS } else { 0. };
    let height = body + if guide { FOOTER } else { 0. };
    let k = (s.height as f32 / 1080. * panels::scale())
        .clamp(0.75, 3.)
        .min((d.width.max(1) as f32 * 0.9 / WIDTH).max(0.1))
        .min((s.height.max(1) as f32 * 0.8 / height).max(0.1));
    let mut canvas = Canvas::new((WIDTH * k).ceil() as u32, (height * k).ceil() as u32);
    canvas.k = k;
    let mut c = Card(canvas);
    c.rect(0., 0., WIDTH, 31., BLUE, 0.085);
    for (x, h) in [(14., 6.), (19., 12.), (24., 9.)] {
        c.rect(x, 21. - h, 3., h, CORAL, 1.);
    }
    c.text(35., 6., 15., PAPER, "CAUSEWAY");
    let caption = if s.generation.0 > 1 {
        format!("{}  {}x", d.provider, s.generation.0)
    } else {
        "FG off".into()
    };
    let issue = if guide { fallback(s.fps, s.screen_fps, s.generation.0, crate::dlssfg::panel_pause()) } else { None };
    c.text(125., 9., 12., LABEL, &caption);
    if sys.focused == Some(false) {
        c.text(242., 9., 11., AMBER, "Focus lost");
    } else if let Some(label) = issue {
        c.text(222., 9., 11., AMBER, label);
    } else {
        if rows != Rows::Rates && let Some(t) = &d.trend {
            c.text(246., 9., 11., MINT, &format!("{} s", t.seconds));
        }
        c.text(288., 9., 11., CORAL, "F9");
    }
    c.rate(14., "Rendered", s.fps, PAPER);
    c.rect(155., 42., 1., 40., LABEL, 0.24);
    c.rate(172., "Reported output", s.screen_fps, if issue.is_some() { AMBER } else { CORAL });
    // Keep frame time statistics identical when a row is hidden.
    let p95 = if rows == Rows::Rates {
        if guide {
            let mut order = d.times.clone();
            order.sort_unstable_by(f32::total_cmp);
            recent_p95(&order)
        } else {
            None
        }
    } else {
        let p95 = c.plot(&d.times, d.trend.as_deref());
        c.figure(14., "Frame (ms)", Some(s.frame_ms));
        c.figure(
            119.,
            &format!("1% low / {}s", d.seconds),
            s.counted.then_some(s.low1_fps),
        );
        c.figure(
            217.,
            &format!("0.1% low / {}s", d.seconds),
            d.tenth.map(f64::from),
        );
        p95
    };
    let vram = sys.vram.filter(|(_, budget)| *budget > 0);
    if rows == Rows::Full {
        c.rect(14., 196., 296., 1., LABEL, 0.2);
        let percent = |load: Option<f32>| load.map_or_else(|| "--".into(), |v| format!("{v:.0}%"));
        c.gauge(
            (14., 72.),
            "CPU",
            &percent(sys.cpu),
            sys.cpu.map(|v| v * 0.01),
            BLUE,
        );
        c.gauge(
            (100., 72.),
            "GPU",
            &percent(sys.gpu),
            sys.gpu.map(|v| v * 0.01),
            MINT,
        );
        let mem = vram.map_or_else(
            || "--".into(),
            |(u, b)| format!("{:.1}/{:.1} GiB", u as f64 / 1024., b as f64 / 1024.),
        );
        c.gauge(
            (186., 124.),
            "VRAM",
            &mem,
            vram.map(|(u, b)| u as f32 / b as f32),
            CORAL,
        );
    }
    if let Some(board) = board {
        let y = rows.body() - 2.;
        c.rect(14., y, 296., 1., LABEL, 0.2);
        c.text(14., y + 6., 12., LABEL, "GPU sensors");
        c.text(146., y + 5., 14., PAPER, &board);
    }
    if let Some(strip) = strip {
        let y = measures - 2.;
        c.rect(14., y, 296., 1., LABEL, 0.2);
        c.text(14., y + 7., 12., MINT, strip.heading);
        if let Some(data) = strip.data {
            c.text(
                177.,
                y + 7.,
                11.,
                LABEL,
                &format!("{} samples   (ms)", data.n),
            );
            for (i, (label, value)) in ["P50", "P95", "P99", "Max"]
                .into_iter()
                .zip(data.ms)
                .enumerate()
            {
                let x = 14. + 75. * i as f32;
                c.text(x, y + 25., 10., LABEL, label);
                let shown = match value {
                    Some(ms) if ms >= 999.95 => "1 s+".to_string(),
                    Some(ms) if ms >= 100. => format!("{ms:.0}"),
                    Some(ms) => format!("{ms:.1}"),
                    _ => "--".to_string(),
                };
                let slow = value
                    .zip(data.ms[0])
                    .is_some_and(|(ms, mid)| ms > 1.5 * mid);
                c.text(
                    x + 25.,
                    y + 23.,
                    13.,
                    if slow { AMBER } else { PAPER },
                    &shown,
                );
            }
        } else {
            let tip = if sys.focused == Some(true) {
                "Waiting for a fresh sample"
            } else {
                "Bring the game to the front"
            };
            c.text(14., y + 24., 12., LABEL, tip);
        }
    }
    if guide {
        let top = body - 2.;
        c.rect(14., top, 296., 1., LABEL, 0.2);
        if let Some(slow) = strip.and_then(|row| row.slow_renders) {
            c.text(14., top + 9., 11., LABEL, ">50 ms");
            c.text(66., top + 8., 12., if slow > 0 { AMBER } else { PAPER }, &slow.to_string());
        } else {
            c.text(14., top + 9., 11., LABEL, "P95");
            let p = p95.map_or_else(|| "--".to_string(), |v| if v >= 1000. { "1 s+".into() } else { format!("{v:.1} ms") });
            c.text(44., top + 8., 12., if p95.is_some_and(|v| v > 50.) { AMBER } else { PAPER }, &p);
        }
        let pc = if sys.focused == Some(true) { crate::reflex::panel_ms() } else { None };
        if let Some(ms) = pc {
            c.text(111., top + 9., 11., LABEL, "PC");
            c.text(136., top + 8., 12., PAPER, &format!("{ms:.0} ms"));
        }
        if let Some((label, tone)) = headroom(vram) {
            if pc.is_none() {
                c.text(142., top + 9., 11., LABEL, "Budget");
            }
            c.text(if pc.is_some() { 207. } else { 193. }, top + 8., 12., tone, &label);
        }
    }
    c.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_defaults_to_all_rows() {
        for name in ["", "full", "unknown"] { assert_eq!(Rows::parse(name), Rows::Full); }
        assert_eq!(Rows::parse("rates"), Rows::Rates);
        assert_eq!(Rows::parse(" graph "), Rows::Graph);
    }

    #[test]
    fn guide_labels_real_fallback_and_uses_the_reported_budget() {
        let refusal = Some(crate::fgresume::Why::Refused(39));
        assert_eq!(fallback(30., 120., 4, refusal), None);
        assert_eq!(fallback(30., 30., 4, refusal), Some("VRAM warning"));
        assert_eq!(fallback(30., 30., 4, None), Some("1x output"));
        assert_eq!(fallback(30., 30., 1, None), None);
        assert_eq!(fallback(30., 0., 4, None), None);
        assert_eq!(headroom(Some((1940, 1534))).unwrap().0, "406 MiB over");
        assert_eq!(headroom(Some((100, 1124))).unwrap().0, "1.0 GiB free");
        assert!(headroom(Some((20, 0))).is_none());
        assert_eq!(recent_p95(&[2.; 10]), None);
        assert_eq!(recent_p95(&(1..=120).map(|x| x as f32).collect::<Vec<_>>()), Some(114.));
    }

    #[test]
    fn at_common_screen_sizes_with_and_without_data() {
        for (width, height) in [(1280, 720), (1920, 1080), (5120, 1440), (3840, 2160)] {
            for known in [false, true] {
                let s = Snapshot {
                    fps: 29.5,
                    frame_ms: 33.9,
                    low1_fps: 23.7,
                    generation: (4, false),
                    screen_fps: 117.8,
                    counted: known,
                    height,
                    monitor: None,
                };
                let sys = if known {
                    System {
                        cpu: Some(42.),
                        gpu: Some(95.),
                        vram: Some((12830, 15310)),
                        focused: Some(true),
                        sensors: Readings { degrees: Some(65), watts: Some(224) },
                    }
                } else {
                    System {
                        focused: Some(false),
                        ..Default::default()
                    }
                };
                let d = Details {
                    since: std::time::Instant::now(),
                    width,
                    provider: "Streamline",
                    seconds: if known { 60 } else { 0 },
                    tenth: known.then_some(17.6),
                    trend: graph_seconds().filter(|_| known).map(|seconds| {
                        let now = f64::from(seconds) * 1000.;
                        trend::collect(seconds, now, (0..seconds * 30).map(|i| {
                            let single = i == seconds * 10 || i == seconds * 24;
                            (now - f64::from(i) * 1000. / 30., if single { 83. } else { 31. + (i * 5 % 7) as f32 })
                        }))
                    }),
                    times: if known {
                        (0..POINTS)
                            .map(|i| {
                                if i == 45 {
                                    83.
                                } else {
                                    33. + (i * 17 % 7) as f32 - 3.
                                }
                            })
                            .collect()
                    } else {
                        vec![]
                    },
                };
                let mut canvas = paint(&s, &d, sys);
                for guide in [false, true] {
                    let mut previous = 0;
                    for rows in [Rows::Rates, Rows::Graph, Rows::Full] {
                        let card = paint_rows(&s, &d, sys, rows, guide, None);
                        let row = cadence::Row {
                            heading: "Submission gaps",
                            slow_renders: None,
                            data: known.then_some(cadence::Summary {
                                n: 114,
                                ms: [Some(8.4), Some(10.6), Some(13.2), Some(21.8)],
                            }),
                        };
                        let extra = paint_rows(&s, &d, sys, rows, guide, Some(row));
                        assert!(extra.h > card.h && extra.h < height);
                        let start = (card.h.saturating_sub(1) * extra.w * 4) as usize;
                        assert!(extra.px[start..].chunks_exact(4).any(|p| p[3] > 0));
                        assert!(card.h > previous && card.h < height);
                        assert_eq!(card.w, canvas.w);
                        assert_eq!(card.px.len(), (card.w * card.h * 4) as usize);
                        let bottom = card.h.saturating_sub((card.k * FOOTER).ceil() as u32);
                        if guide {
                            let start = (bottom * card.w * 4) as usize;
                            assert!(card.px[start..].chunks_exact(4).any(|p| p[3] > 0));
                        }
                        previous = card.h;
                    }
                }
                assert!(canvas.w < width && canvas.h < height);
                assert_eq!(canvas.px.len(), (canvas.w * canvas.h * 4) as usize);
                assert!(canvas.px.chunks_exact(4).any(|p| p[3] == 255));
                if let Some(dir) = std::env::var_os("LARP_PANEL_PICTURES") {
                    // The synthetic snapshot has no running graphics provider.
                    // Supply its matching render history for the visual test.
                    if cadence::enabled() && known {
                        let row = cadence::render_history(&d.times);
                        assert_eq!(row.data.unwrap().n, POINTS);
                        canvas = paint_rows(&s, &d, sys, Rows::active(), perf::guide(), Some(row));
                    }
                    super::super::shade(&mut canvas.px, canvas.w, |_| 0.875);
                    let mut out = format!("P6 {} {} 255\n", canvas.w, canvas.h).into_bytes();
                    for p in canvas.px.chunks_exact(4) {
                        out.extend(p[..3].iter().map(|v| v.saturating_add((255 - p[3]) / 3)));
                    }
                    let file = format!("monitor-{width}-{known}.ppm");
                    std::fs::write(std::path::Path::new(&dir).join(file), out).unwrap();
                }
            }
        }
    }
}
