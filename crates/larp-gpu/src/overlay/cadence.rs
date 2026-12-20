//! Optional F9 interval row. All extra work stays on the once-a-second
//! meter and the panel worker. Presentation does not take another lock.

use crate::dlssfg::Generator;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PANEL_PACING").is_ok_and(|v| v.trim() == "1"))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Summary {
    pub n: usize,
    pub ms: [Option<f32>; 4],
}

/// Match the nearest-rank convention of the on-screen render graph.
/// Avoid claiming a p99 from fewer than 100 observations.
fn summarize(samples: &mut [f32]) -> Option<Summary> {
    if samples.len() < 20 || samples.iter().any(|v| !v.is_finite() || *v <= 0.) {
        return None;
    }
    samples.sort_unstable_by(f32::total_cmp);
    let n = samples.len();
    let rank = |p: usize| samples[(n * p).div_ceil(100) - 1];
    Some(Summary {
        n,
        ms: [
            Some(rank(50)),
            Some(rank(95)),
            (n >= 100).then(|| rank(99)),
            Some(rank(100)),
        ],
    })
}

#[derive(Clone, Copy)]
struct Batch {
    source: Generator,
    factor: u32,
    first: Instant,
    last: Instant,
    summary: Summary,
}

impl Batch {
    fn current(
        self,
        source: Generator,
        factor: u32,
        since: Instant,
        now: Instant,
    ) -> Option<Summary> {
        (source == self.source
            && self.factor == factor
            && self.first >= since
            && self.last <= now
            && now.duration_since(self.last) <= Duration::from_millis(1500))
        .then_some(self.summary)
    }
}

static LAST: Mutex<Option<Batch>> = Mutex::new(None);

/// Only the meter calls this, after dropping the presenter's lock.
pub(crate) fn record(
    source: Generator,
    factor: u32,
    last: Instant,
    observed: impl Iterator<Item = u32>,
) {
    if !enabled() {
        return;
    }
    let mut ms = [0f32; crate::dlssfg::gaps::MAX];
    let mut n = 0;
    let mut us = 0u64;
    for v in observed.take(ms.len()) {
        ms[n] = v as f32 * 0.001;
        n += 1;
        us += u64::from(v);
    }
    let batch = last
        .checked_sub(Duration::from_micros(us))
        .and_then(|first| {
            let summary = summarize(&mut ms[..n])?;
            Some(Batch {
                source,
                factor,
                first,
                last,
                summary,
            })
        });
    if let Ok(mut slot) = LAST.try_lock() {
        *slot = batch;
    }
}

pub(crate) fn forget() {
    if let Ok(mut slot) = LAST.try_lock() {
        *slot = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Row {
    pub heading: &'static str,
    pub data: Option<Summary>,
    pub slow_renders: Option<usize>,
}

fn direct(source: Option<Generator>, factor: u32, can_sample: bool) -> bool {
    factor > 1
        && can_sample
        && matches!(
            source,
            Some(Generator::Dlss | Generator::Fsr | Generator::Mvfg)
        )
}

pub(super) fn read(
    factor: u32,
    provider: &str,
    since: Instant,
    rendered: &[f32],
    focused: Option<bool>,
) -> Option<Row> {
    if !enabled() {
        return None;
    }
    let source = crate::dlssfg::running();
    if focused != Some(true) || super::perf::monitor::provider_name(source) != provider {
        return Some(Row {
            heading: "Intervals paused",
            data: None,
            slow_renders: None,
        });
    }
    if let Some(generator) = source
        && direct(source, factor, crate::dlssfg::gaps::enabled())
    {
        let last = LAST.try_lock().ok().and_then(|s| *s);
        return Some(Row {
            heading: "Submission gaps",
            slow_renders: None,
            data: last.and_then(|b| b.current(generator, factor, since, Instant::now())),
        });
    }
    // Streamline owns the generated pictures. Never turn its reported
    // count into invented intervals, even at a known target multiplier.
    Some(render_history(rendered))
}

pub(super) fn render_history(rendered: &[f32]) -> Row {
    // Keep the same most recent 120 samples as the visible graph.
    // The panel already owns the history. Sort scratch space on the stack.
    let mut recent = [0f32; 120];
    let n = rendered.len().min(recent.len());
    recent[..n].copy_from_slice(&rendered[rendered.len() - n..]);
    let data = summarize(&mut recent[..n]);
    Row {
        heading: "Render intervals",
        data,
        slow_renders: data.map(|_| n - recent[..n].partition_point(|&ms| ms <= 50.)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn render_history_keeps_the_original_order_and_drops_the_oldest_samples() {
        let mut history = vec![500., 300.];
        history.extend((1..=120).rev().map(|v| v as f32));
        let old = history.clone();
        let row = render_history(&history);
        assert_eq!(
            row.data.unwrap().ms,
            [Some(60.), Some(114.), Some(119.), Some(120.)]
        );
        assert_eq!(row.heading, "Render intervals");
        assert_eq!(row.slow_renders, Some(70));
        assert_eq!(render_history(&[50.; 20]).slow_renders, Some(0));
        assert_eq!(render_history(&[59.; 19]).slow_renders, None);
        assert_eq!(history, old);
        assert_eq!(render_history(&[]).data, None);
    }

    #[test]
    fn order_statistics_require_a_large_enough_window() {
        let mut samples: Vec<f32> = (1..=120).rev().map(|x| x as f32).collect();
        let a = summarize(&mut samples).unwrap();
        assert_eq!(a.ms, [Some(60.), Some(114.), Some(119.), Some(120.)]);
        assert_eq!(summarize(&mut samples[..99]).unwrap().ms[2], None);
        assert_eq!(summarize(&mut samples[..100]).unwrap().ms[2], Some(99.));
        assert_eq!(summarize(&mut samples[..19]), None);
        for bad in [f32::NAN, 0., -1., f32::INFINITY] {
            samples[3] = bad;
            assert!(summarize(&mut samples).is_none());
        }
    }
    #[test]
    fn only_observed_intervals_count_as_submissions() {
        for g in [Generator::Dlss, Generator::Mvfg, Generator::Fsr] {
            assert!(direct(Some(g), 2, true));
            assert!(!direct(Some(g), 1, true));
            assert!(!direct(Some(g), 2, false));
        }
        assert!(!direct(Some(Generator::Streamline), 4, true));
        assert!(!direct(None, 4, true));
    }
    #[test]
    fn reject_a_reset_provider_change_stale_batch_and_new_multiplier() {
        let t = Instant::now();
        let later = |ms| t + Duration::from_millis(ms);
        let g = Generator::Dlss;
        let summary = summarize(&mut [8.; 110]).unwrap();
        let b = Batch {
            source: g,
            factor: 4,
            first: t,
            last: later(880),
            summary,
        };
        assert_eq!(b.current(g, 4, t, later(890)), Some(summary));
        assert_eq!(b.current(g, 4, later(1), later(900)), None);
        assert_eq!(b.current(g, 4, t, later(2381)), None);
        assert_eq!(b.current(g, 4, t, later(879)), None);
        assert_eq!(b.current(g, 3, t, later(900)), None);
        assert_eq!(b.current(Generator::Fsr, 4, t, later(900)), None);
    }
}
