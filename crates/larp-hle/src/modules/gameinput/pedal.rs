//! An optional progressive W key for the built-in driving layout. Inspired
//! by VODKA #3946 and #4631. Only the gas key ramps up. Release and braking
//! always cut its contribution immediately. Bound triggers and pads still
//! merge at their normal strength.
use std::time::{Duration, Instant};

const MAX_STEP: Duration = Duration::from_millis(50);
const START: f32 = 0.10;

pub(super) fn rise_ms(value: &str) -> u16 {
    match value.trim().parse::<u16>() {
        Ok(ms @ 100..=2000) => ms,
        _ => 0,
    }
}

#[derive(Default)]
pub(super) struct Pedal {
    last: Option<Instant>,
    held: Duration,
}

impl Pedal {
    pub(super) fn sample(
        &mut self,
        now: Instant,
        ms: u16,
        drive: bool,
        gas: f32,
        brake: bool,
    ) -> f32 {
        if !drive || ms == 0 || gas <= 0.0 || brake {
            *self = Self::default();
            return if drive && ms != 0 && brake { 0.0 } else { gas };
        }
        // A quick tap is felt at once. A stalled frame or a laptop waking
        // up should not jump from a tap straight to a full pedal.
        let rise = Duration::from_millis(u64::from(ms));
        if let Some(t) = self.last {
            self.held = (self.held + now.saturating_duration_since(t).min(MAX_STEP)).min(rise);
        }
        self.last = Some(now);
        gas * (START + (1.0 - START) * self.held.div_duration_f32(rise))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_or_outside_driving_returns_the_original_key() {
        let t = Instant::now();
        let mut pedal = Pedal::default();
        for outside in [true, false] {
            assert_eq!(pedal.sample(t, 0, outside, 1.0, true), 1.0);
            assert_eq!(pedal.sample(t, 0, outside, 0.0, false), 0.0);
        }
        assert_eq!(pedal.sample(t, 500, true, 1.0, false), START);
        assert_eq!(pedal.sample(t, 500, false, 1.0, false), 1.0);
        assert_eq!(pedal.sample(t, 500, true, 1.0, false), START);
        for input in ["", "on", "0", "99", "-1", "2001", "1e3", "999999"] {
            assert_eq!(rise_ms(input), 0);
        }
        for value in [100, 250, 500, 900, 2000] {
            assert_eq!(rise_ms(&format!(" {value} ")), value);
        }
    }

    #[test]
    fn response_does_not_depend_on_poll_rate_and_stops_at_once() {
        let start = Instant::now();
        for step in [1, 2, 5, 10, 25, 50] {
            let mut pedal = Pedal::default();
            for ms in (0..=600).step_by(step) {
                let gas = pedal.sample(start + Duration::from_millis(ms), 500, true, 1., false);
                let expected = (0.1 + 0.9 * ms as f32 / 500.0).min(1.);
                assert!((gas - expected).abs() < 0.00001);
            }
            let next = start + Duration::from_secs(1);
            assert_eq!(pedal.sample(next, 500, true, 1., true), 0.);
            assert_eq!(pedal.sample(next, 500, true, 1., false), START);
            assert_eq!(pedal.sample(next, 500, true, 0., false), 0.);
            assert_eq!(pedal.sample(next, 500, true, 1., false), START);
            let late = next + Duration::from_secs(4);
            assert!((pedal.sample(late, 500, true, 1., false) - 0.19).abs() < 0.00001);
        }
    }
}
