//! Accepted DXGI calls made by Causeway's own frame generator. Streamline
//! presents the intermediate pictures internally, so we cannot sample them
//! here. These intervals describe CPU submissions, never physical scanout.
use super::Generator;
use std::time::{Duration, Instant};

pub(crate) const MAX: usize = 240;
type Source = (Generator, u32);

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::overlay::perf::monitor::enabled()
        && crate::perf_flags::env_bool(
            &ON,
            "LARP_PRESENT_GAPS",
            "frame generation submission intervals",
        )
}

/// Protected by the existing presenter lock. No allocation, sorting,
/// logging or second lock on the per-picture path.
pub(super) struct History {
    before: Option<(Source, Instant)>,
    us: [u32; MAX],
    n: usize,
}

impl History {
    pub(super) fn new() -> Self {
        Self {
            before: None,
            us: [0; MAX],
            n: 0,
        }
    }

    pub(super) fn reset(&mut self) {
        self.before = None;
        self.n = 0;
    }

    pub(super) fn accepted(&mut self, now: Instant, provider: Option<Generator>, factor: u32) {
        let Some(g @ (Generator::Dlss | Generator::Fsr | Generator::Mvfg)) = provider else {
            self.reset();
            return;
        };
        if !(2..=super::MOST_GENERATED + 1).contains(&factor) {
            self.reset();
            return;
        }
        let source = (g, factor);
        let Some((prior, at)) = self.before.replace((source, now)) else {
            return;
        };
        let gap = now.saturating_duration_since(at);
        if source != prior || gap > Duration::from_secs(1) || gap.is_zero() {
            self.n = 0;
            return;
        }
        self.us[self.n % MAX] = gap.as_micros().max(1) as u32;
        self.n += 1;
    }

    fn take(&mut self, now: Instant, provider: Option<Generator>, factor: u32) -> Option<Batch> {
        let ((last, count), at) = self.before?;
        if Some(last) != provider
            || count != factor
            || now.saturating_duration_since(at) > Duration::from_millis(500)
        {
            self.reset();
            return None;
        }
        let n = std::mem::take(&mut self.n);
        if n == 0 {
            return None;
        }
        Some(Batch {
            n,
            us: self.us,
            last: at,
        })
    }
}

struct Batch {
    last: Instant,
    n: usize,
    us: [u32; MAX],
}

impl Batch {
    fn values(&self) -> impl Iterator<Item = u32> + '_ {
        (self.n.saturating_sub(MAX)..self.n).map(|i| self.us[i % MAX])
    }

    fn encode(&self) -> String {
        use std::fmt::Write;
        let mut s = String::with_capacity(self.n.min(MAX) * 6);
        for value in self.values() {
            if !s.is_empty() {
                s.push(',');
            }
            let _ = write!(s, "{value}");
        }
        s
    }
}

/// Never block the meter, and never hold the presentation lock while
/// formatting or writing the log. A missed second is bounded to MAX gaps.
pub(crate) fn sample(source: Option<Generator>, factor: u32, focused: bool) -> Option<String> {
    let Some(generator @ (Generator::Dlss | Generator::Fsr | Generator::Mvfg)) = source else {
        if crate::overlay::cadence::enabled() {
            crate::overlay::cadence::forget();
        }
        return None;
    };
    if !enabled() {
        return None;
    }
    if (!focused || factor < 2) && crate::overlay::cadence::enabled() {
        crate::overlay::cadence::forget();
    }
    let batch = {
        let mut side = super::PRESENTING.try_lock().ok()?;
        let p = side.as_mut()?;
        if !focused || super::running() != source || super::generated_each() + 1 != factor {
            p.gaps.reset();
            return None;
        }
        p.gaps.take(Instant::now(), source, factor)?
    };
    crate::overlay::cadence::record(generator, factor, batch.last, batch.values());
    Some(batch.encode())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_in_order_and_does_not_repeat_samples() {
        let mut h = History::new();
        let g = Some(Generator::Dlss);
        let mut t = Instant::now();
        h.accepted(t, g, 4);
        for n in 1..=MAX as u64 + 50 {
            t += Duration::from_micros(n);
            h.accepted(t, g, 4);
        }
        let v = h.take(t, g, 4).unwrap().values().collect::<Vec<_>>();
        assert_eq!(v, (51..=MAX as u32 + 50).collect::<Vec<_>>());
        assert!(h.take(t, g, 4).is_none());
        h.accepted(t + Duration::from_millis(9), g, 4);
        assert_eq!(
            h.take(t + Duration::from_millis(10), g, 4)
                .unwrap()
                .encode(),
            "9000"
        );
    }

    #[test]
    fn discards_pending_intervals_on_reset_and_meter_change() {
        let mut h = History::new();
        let t = Instant::now();
        let ms = Duration::from_millis;
        let g = Some(Generator::Dlss);
        for (provider, target) in [(g, 2), (None, 4), (Some(Generator::Fsr), 4)] {
            h.accepted(t, g, 4);
            h.accepted(t + ms(8), g, 4);
            assert!(h.take(t + ms(10), provider, target).is_none());
            h.accepted(t + ms(16), g, 4);
            assert!(h.take(t + ms(16), g, 4).is_none());
            h.reset();
        }
        h.accepted(t, g, 4);
        h.accepted(t + ms(8), g, 4);
        h.reset();
        h.accepted(t + ms(16), g, 4);
        assert!(h.take(t + ms(16), g, 4).is_none());
    }

    #[test]
    fn missing_stale_and_provider_changes_do_not_make_up_gaps() {
        let mut h = History::new();
        let t = Instant::now();
        let ms = Duration::from_millis;
        let g = Some(Generator::Dlss);
        for (at, source, n) in [
            (0, g, 4),
            (8, g, 3),
            (16, None, 1),
            (24, g, 2),
            (32, Some(Generator::Fsr), 2),
            (40, Some(Generator::Streamline), 2),
            (50, g, 4),
            (1200, g, 4),
        ] {
            h.accepted(t + ms(at), source, n);
            assert!(h.take(t + ms(at), source, n).is_none());
        }
        h.accepted(t + ms(1210), g, 4);
        assert!(h.take(t + ms(1810), g, 4).is_none());
        h.accepted(t + ms(1820), g, 4);
        assert!(h.take(t + ms(1820), g, 4).is_none());
    }
}
