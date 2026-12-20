//! Optional right-stick trim for SDL motion pads. Inspired by the PengVIn
//! gyro proposal and SixEyedVixen's VODKA PR 4600. Only the SDL thread
//! reads sensors. The host poll checks context, then mixes an angular rate
//! into this pad's stick. No camera hook, raw HID reader or accumulated angle.

use super::PadState;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

fn gain(value: &str) -> Option<f32> {
    match value.trim().to_ascii_lowercase().as_str() {
        "gentle" => Some(0.32),
        "normal" | "1" => Some(0.55),
        "quick" => Some(0.85),
        _ => None,
    }
}

pub(super) fn configured() -> Option<f32> {
    static GAIN: OnceLock<Option<f32>> = OnceLock::new();
    *GAIN.get_or_init(|| gain(&std::env::var("LARP_GYRO_AIM").unwrap_or_default()))
}

const MAX_AGE: Duration = Duration::from_millis(64);
const MIN_RATE: f32 = 0.025; // rad/s, about 1.4 deg/s
pub(super) const TRIGGER: f32 = 0.32;

/// SDL3's polling API returns the last reading, possibly from a pad that
/// has stopped sending. Identical data must not renew its timestamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sample {
    id: u32,
    when: Instant,
    rate: [f32; 3],
}

impl Sample {
    pub(super) fn update(
        last: Option<Self>,
        id: u32,
        rate: [f32; 3],
        now: Instant,
    ) -> Option<Self> {
        if !rate.iter().all(|r| r.is_finite() && r.abs() <= 36.0) {
            return None;
        }
        if let Some(old) = last
            && old.id == id
            && rate == old.rate
        {
            return last;
        }
        Some(Self {
            id,
            when: now,
            rate,
        })
    }
}

#[derive(Default)]
pub(super) struct Aim {
    previous: Option<(u32, Instant, [f32; 2])>,
}

impl Aim {
    pub(super) fn apply(&mut self, state: &mut PadState, sample: Option<Sample>) {
        if sample.is_none() && self.previous.is_none() {
            return;
        }
        let tune = super::pad_tune::configured();
        let pressure = tune.map_or(state.left_trigger, |t| t.trigger(state.left_trigger));
        let playing = sample.is_some()
            && pressure >= TRIGGER
            && !super::f10_open()
            && !larp_gpu::pipeline::holding_input()
            && super::host::focused()
            && crate::vehicle::on_foot()
            && crate::mouselook::menu_or_paused().is_none()
            && !crate::mouselook::radial_wheel_active();
        let floor = tune.map_or_else(
            || super::pad_deadzone().flatten().unwrap_or(0.0).max(super::DEFAULT_RIGHT_DEADZONE),
            |tune| tune.gyro_floor(super::DEFAULT_RIGHT_DEADZONE),
        );
        self.mix(
            state,
            sample.filter(|_| playing),
            Instant::now(),
            configured().unwrap_or(0.0),
            floor,
        );
    }

    fn mix(
        &mut self,
        pad: &mut PadState,
        sample: Option<Sample>,
        now: Instant,
        gain: f32,
        floor: f32,
    ) {
        let last = self.previous.take();
        let Some(Sample {
            id,
            when,
            rate: [pitch, yaw, _],
        }) = sample
        else {
            return;
        };
        if gain <= 0.0 || now.saturating_duration_since(when) > MAX_AGE {
            return;
        }
        // SDL +Y is left yaw, +X is up pitch. Ignore roll. Smooth for a
        // few milliseconds using elapsed time, independent of frame rate.
        let (mut x, mut y) = (-yaw, pitch);
        if x.hypot(y) <= MIN_RATE {
            return;
        }
        if let Some((device, then, [px, py])) = last
            && device == id
        {
            let dt = now.saturating_duration_since(then);
            if dt < MAX_AGE {
                let t = dt.as_secs_f32() / (0.006 + dt.as_secs_f32());
                x = px + t * (x - px);
                y = py + t * (y - py);
            }
        }
        self.previous = Some((id, now, [x, y]));
        let speed = x.hypot(y);
        if speed <= MIN_RATE {
            return;
        }
        // Right stick input wins when the player turns by hand. Apply
        // trim outside the radial deadzone, before the hub's normal pass.
        let manual = pad.right_x.hypot(pad.right_y);
        let weight = (1.0 - (manual - floor.min(0.27)).max(0.0) / 0.4).max(0.0);
        if weight == 0.0 {
            return;
        }
        if manual <= floor {
            pad.right_x = 0.0;
            pad.right_y = 0.0;
        }
        let fraction = ((speed - MIN_RATE) * gain).min(1.0);
        let scale = weight * (floor + (1.0 - floor) * fraction) / speed;
        let right = (pad.right_x + scale * x, pad.right_y + scale * y);
        let divisor = right.0.hypot(right.1).max(1.0);
        pad.right_x = right.0 / divisor;
        pad.right_y = right.1 / divisor;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_by_default_and_unknown_names_do_not_read_sensors() {
        for s in ["", "off", "NaN", "0", "2", "true"] {
            assert_eq!(gain(s), None);
        }
        assert!(gain("gentle").unwrap() < gain(" Normal ").unwrap());
        assert!(gain("1").unwrap() < gain("quick").unwrap());
    }

    fn trim(aim: &mut Aim, sample: Option<Sample>, now: Instant, right_x: f32) -> PadState {
        let mut pad = PadState {
            left_trigger: 0.7,
            right_x,
            buttons: 1,
            ..PadState::default()
        };
        aim.mix(&mut pad, sample, now, 0.55, 0.25);
        assert_eq!(pad.left_trigger, 0.7);
        assert_eq!(pad.buttons, 1);
        pad
    }

    #[test]
    fn sensor_sign_deadband_and_strong_manual_turns() {
        let now = Instant::now();
        let run = |rate, stick| {
            trim(
                &mut Aim::default(),
                Sample::update(None, 1, rate, now),
                now,
                stick,
            )
        };
        let pad = run([1.0, 1.0, 0.0], 0.0);
        assert!(pad.right_x < -0.25 && pad.right_y > 0.25);
        assert!(pad.right_x.hypot(pad.right_y) <= 1.0);
        let pad = run([20.0, -20.0, 0.1], 0.0);
        assert!((pad.right_x.hypot(pad.right_y) - 1.0).abs() < 0.00001);
        for rate in [[0.01, -0.01, 2.0], [f32::NAN, 1.0, 0.0], [200.0, 0.0, 0.0]] {
            assert_eq!(run(rate, 0.1).right_x, 0.1);
        }
        assert_eq!(run([0.0, 1.0, 0.0], 0.85).right_x, 0.85);
    }

    #[test]
    fn full_stick_survives_a_large_custom_deadzone() {
        let now = Instant::now();
        let mut pad = PadState {
            right_x: 1.0,
            ..PadState::default()
        };
        let motion = Sample::update(None, 42, [0.0, 1.0, 0.0], now);
        Aim::default().mix(&mut pad, motion, now, 0.85, 0.9);
        assert_eq!(pad.right_x, 1.0);
    }

    #[test]
    fn frozen_data_release_and_reconnection_cannot_carry_motion() {
        let mut aim = Aim::default();
        let now = Instant::now();
        let later = now + MAX_AGE + Duration::from_millis(1);
        let rate = [1.0, 0.0, 0.0];
        let first = Sample::update(None, 5, rate, now);
        assert!(trim(&mut aim, first, now, 0.0).right_y > 0.0);
        let frozen = Sample::update(first, 5, rate, later);
        assert_eq!(trim(&mut aim, frozen, later, 0.0).right_y, 0.0);
        let next = Sample::update(frozen, 6, rate, later);
        assert!(trim(&mut aim, next, later, 0.0).right_y > 0.0);
        assert_eq!(trim(&mut aim, None, later, 0.0).right_y, 0.0);
        let down = Sample::update(next, 6, [-1.0, 0.0, 0.0], later);
        assert!(trim(&mut aim, down, later, 0.0).right_y < 0.0);
        assert!(trim(&mut aim, Sample::update(next, 7, rate, later), later, 0.0).right_y > 0.0);
    }
}
