//! A time axis for the optional F9 graph. Raw timing statistics still
//! consume the original samples. Empty columns never become zero-ms frames.
use super::dashboard::POINTS;

#[derive(Default, Clone, Copy)]
pub(super) struct Bucket {
    total: f64,
    count: u32,
    pub peak: f32,
}

impl Bucket {
    pub fn mean(self) -> Option<f32> {
        (self.count > 0).then(|| (self.total / f64::from(self.count)) as f32)
    }
}

#[derive(Clone)]
pub(super) struct Trend {
    pub seconds: u32,
    /// Newest first, each column owns the frames that ended in it.
    pub buckets: [Bucket; POINTS],
}

fn seconds(setting: &str) -> Option<u32> {
    match setting.trim() {
        "6" => Some(6),
        "12" => Some(12),
        "30" => Some(30),
        _ => None,
    }
}

pub(super) fn selected() -> Option<u32> {
    static SECONDS: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *SECONDS.get_or_init(|| seconds(&std::env::var("LARP_PANEL_SECONDS").unwrap_or_default()))
}

/// One pass over the visible part of the existing one-minute history on
/// refresh. Costs no work per frame between refreshes and stores no new log.
pub(super) fn collect(
    seconds: u32,
    now_ms: f64,
    newest_first: impl Iterator<Item = (f64, f32)>,
) -> Box<Trend> {
    let mut graph = Box::new(Trend {
        seconds,
        buckets: [Bucket::default(); POINTS],
    });
    let span_ms = f64::from(seconds) * 1000.;
    for (end, duration) in newest_first {
        let age = now_ms - end;
        if age >= span_ms {
            break;
        }
        if !age.is_finite() || age < 0. || !duration.is_finite() || duration <= 0. {
            continue;
        }
        let index = (age * POINTS as f64 / span_ms) as usize;
        let bucket = &mut graph.buckets[index.min(POINTS - 1)];
        bucket.total += f64::from(duration);
        bucket.count += 1;
        bucket.peak = bucket.peak.max(duration);
    }
    graph
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_span_is_explicit_and_only_known_presets_are_read() {
        for value in ["", "0", "60", " 05", "127", "-1", "12.0"] {
            assert_eq!(seconds(value), None);
        }
        for value in [6, 12, 30] {
            assert_eq!(seconds(&format!(" {value} ")), Some(value));
        }
    }

    #[test]
    fn a_short_hitch_survives_averaging_and_a_pause_leaves_empty_columns() {
        let data = [
            (12_000., 15.),
            (11_980., 75.),
            (11_900., 20.),
            (1., 32.),
            (0., 90.),
        ];
        let trend = collect(12, 12_000., data.into_iter());
        assert_eq!(trend.buckets[0].mean(), Some(45.));
        assert_eq!(trend.buckets[0].peak, 75.);
        assert_eq!(trend.buckets[1].mean(), Some(20.));
        assert_eq!(trend.buckets[2].mean(), None);
        assert_eq!(trend.buckets[POINTS - 1].peak, 32.);
        assert_eq!(trend.buckets.iter().map(|b| b.count).sum::<u32>(), 4);
    }

    #[test]
    fn the_same_elapsed_time_spans_the_same_width_at_any_frame_rate() {
        for rate in [30, 60, 120] {
            let frames = (0..rate * 12).map(|i| {
                (
                    12_000. - f64::from(i) * 1000. / f64::from(rate),
                    1000. / rate as f32,
                )
            });
            let g = collect(12, 12_000., frames);
            assert!(g.buckets.iter().all(|b| b.count == rate / 10));
        }
        let bad = [(42., f32::NAN), (5., 0.), (2., -4.), (f64::NAN, 9.)];
        assert!(
            collect(6, 40., bad.into_iter())
                .buckets
                .iter()
                .all(|b| b.mean().is_none())
        );
    }
}
