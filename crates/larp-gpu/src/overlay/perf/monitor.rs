//! One local sample per meter second. Count accepted Presents including the
//! extra frames the provider reports. This is not a measurement of scanout.
//! The in-game panel and the launcher use the same generator names and rates.

use super::{BUSY, PRESENTS};
use crate::dlssfg::Generator;
use std::fmt::Write;
use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use std::time::Duration;

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool(
        &ON,
        "LARP_FPS_MONITOR",
        "F9 monitor and local frame time samples",
    )
}

fn window_report() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_WINDOW_REPORT"))
}

fn usable_sizes(values: &[u32; 4]) -> bool {
    values.iter().all(|n| (64..=32_768).contains(n))
}

pub(in crate::overlay) fn provider() -> &'static str {
    provider_name(crate::dlssfg::running())
}

pub(in crate::overlay) fn provider_name(source: Option<Generator>) -> &'static str {
    match source {
        Some(Generator::Streamline) => "Streamline",
        Some(Generator::Dlss) => "NGX",
        Some(Generator::Fsr) => "FSR",
        Some(Generator::Mvfg) => "MVFG",
        None => "Off",
    }
}

pub(in crate::overlay) fn gpu() -> Option<f32> {
    let value = f32::from_bits(BUSY.load(Ordering::Relaxed));
    value.is_finite().then(|| value.clamp(0., 100.))
}

pub(in crate::overlay) fn local_memory() -> Option<(u64, u64)> {
    let [local, _] = crate::host::host()?.video_memory_groups()?;
    (local[0] > 0).then(|| (local[1] >> 20, local[0] >> 20))
}

/// One application frame can produce several Presents. Never multiply
/// rendered FPS by the requested factor: the provider can fall back to 1x.
pub(crate) struct Counter {
    previous: u64,
}

impl Counter {
    pub(crate) fn new() -> Self {
        Self {
            previous: PRESENTS.load(Ordering::Relaxed),
        }
    }

    fn rate(&mut self, total: u64, span: Duration) -> f64 {
        let added = total.saturating_sub(self.previous);
        self.previous = total;
        added as f64 / span.as_secs_f64().max(0.001)
    }

    /// Reuse the frame meter's existing interval buffer. Bound the line if
    /// the meter ever encounters an uncapped loading screen.
    pub(crate) fn sample(&mut self, span: Duration, frames: u32, intervals: &[u32]) {
        if !enabled() || frames == 0 {
            return;
        }
        let fps = f64::from(frames) / span.as_secs_f64().max(0.001);
        let output = self.rate(PRESENTS.load(Ordering::Relaxed), span);
        let source = crate::dlssfg::running();
        let path = provider_name(source);
        let target = crate::dlssfg::generated_each() + 1;
        let focus = crate::dlssfg::report::foreground().map_or(-1, i32::from);
        let busy = gpu().map_or(-1, |v| v.round() as i32);
        let (used, budget) = local_memory().unwrap_or_default();
        let times = encode(frames, intervals);
        if focus == 1
            && window_report()
            && let Some([w, h, cw, ch]) = crate::host::window_pixels().filter(usable_sizes)
        {
            tracing::info!(target: "larp_gpu::window", "v1 output={w}x{h} client={cw}x{ch}");
        }
        if let Some(values) = crate::dlssfg::gaps::sample(source, target, focus == 1) {
            tracing::info!(target: "larp_gpu::pacing", "v1 path={path} target={target} us={values}");
        }
        tracing::info!(
            target: "larp_gpu::monitor",
            "v1 render={fps:.2} output={output:.2} path={path} target={target} focus={focus} gpu={busy} vram={used}/{budget} us={times}",
        );
    }
}

fn encode(frames: u32, intervals: &[u32]) -> String {
    let n = (frames as usize).min(intervals.len()).min(240);
    let mut text = String::with_capacity(n * 6);
    for &us in &intervals[intervals.len() - n..] {
        if !text.is_empty() {
            text.push(',');
        }
        let _ = write!(text, "{us}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minimized_or_invalid_window_is_not_a_measurement() {
        assert!(usable_sizes(&[5120, 1440, 1024, 768]));
        assert!(!usable_sizes(&[5120, 1440, 0, 0]));
        assert!(!usable_sizes(&[0, 0, 1024, 768]));
        assert!(!usable_sizes(&[u32::MAX, 1440, 1024, 768]));
    }

    #[test]
    fn output_counts_only_new_submissions_and_handles_a_reset() {
        let mut c = Counter { previous: 400 };
        assert_eq!(c.rate(520, Duration::from_secs(1)), 120.);
        assert_eq!(c.rate(565, Duration::from_millis(1500)), 30.);
        assert_eq!(c.rate(1, Duration::ZERO), 0.);
        assert_eq!(c.rate(30, Duration::from_secs(1)), 29.);
    }

    #[test]
    fn only_the_newest_frames_are_included_once_even_after_meter_reset() {
        assert_eq!(encode(100, &[]), "");
        assert_eq!(encode(1, &[35000, 33000, 40000]), "40000");
        assert_eq!(encode(3, &[0, 45000]), "0,45000");
        let times: Vec<_> = (0..500).collect();
        let encoded = encode(500, &times);
        assert_eq!(encoded.split(',').count(), 240);
        assert!(encoded.starts_with("260,261,") && encoded.ends_with(",499"));
    }
}
