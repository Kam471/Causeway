//! Opt-in ducked rumble synthesizer (`LARP_DS_RUMBLE_SYNTH=1`, default off).
//!
//! When audio haptics owns a DualSense's actuators, sending classic rumble
//! commands over HID sets the pad's "disable audio haptics" bit. When enabled,
//! this module synthesizes motor rumble directly into the actuator stream so
//! rumble and game haptics blend cleanly on the same voice coils:
//!
//! - [`Fused`] (USB 48 kHz): 52–68 Hz heavy motor + 2nd harmonic, 145–185 Hz
//!   light motor + 1.62x overtone, 4 ms attack / 18 ms release envelope, ducks
//!   to 35% when game haptics peak >= 0.35, `tanh` soft limiter with knee 0.75.
//! - [`Tones`] (Bluetooth 3 kHz): 90 Hz heavy / 180 Hz light with `sqrt()`
//!   loudness curve and `tanh` soft clip with knee 0.80.

use std::f32::consts::TAU;
use std::sync::OnceLock;

/// Whether the ducked rumble synthesizer is enabled (`LARP_DS_RUMBLE_SYNTH=1`).
pub(in super::super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_DS_RUMBLE_SYNTH").ok().is_some_and(|v| {
            matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
        })
    })
}

/// Smooth soft limiter: linear up to `knee`, `tanh` compression beyond `knee`
/// bounded within `[-1.0, 1.0]`.
pub(in super::super) fn soft_limit(x: f32, knee: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let ax = x.abs();
    if ax <= knee {
        return x;
    }
    let headroom = (1.0 - knee).max(1e-4);
    let excess = (ax - knee) / headroom;
    x.signum() * (knee + headroom * excess.tanh())
}

const USB_RATE: f32 = 48_000.0;
const BT_RATE: f32 = 3_000.0;
const DUCK_PEAK_THRESHOLD: f32 = 0.35;
const DUCK_LEVEL: f32 = 0.35;
const FUSED_KNEE: f32 = 0.75;
const TONES_KNEE: f32 = 0.80;
const ENVELOPE_FLOOR: f32 = 1e-4;

fn exp_coeff(time_secs: f32, rate: f32) -> f32 {
    1.0 - (-1.0 / (time_secs * rate)).exp()
}

/// USB 48 kHz ducked rumble synthesizer.
pub(in super::super) struct Fused {
    phase_heavy: f32,
    phase_light: f32,
    env_heavy: f32,
    env_light: f32,
    duck_gain: f32,
    attack: f32,
    release: f32,
    duck_attack: f32,
    duck_release: f32,
}

impl Default for Fused {
    fn default() -> Self {
        Self::new()
    }
}

impl Fused {
    pub(in super::super) fn new() -> Self {
        Self {
            phase_heavy: 0.0,
            phase_light: 0.0,
            env_heavy: 0.0,
            env_light: 0.0,
            duck_gain: 1.0,
            attack: exp_coeff(0.004, USB_RATE),
            release: exp_coeff(0.018, USB_RATE),
            duck_attack: exp_coeff(0.004, USB_RATE),
            duck_release: exp_coeff(0.060, USB_RATE),
        }
    }

    pub(in super::super) fn is_active(&self, low: f32, high: f32) -> bool {
        low > 0.0 || high > 0.0 || self.env_heavy > ENVELOPE_FLOOR || self.env_light > ENVELOPE_FLOOR
    }

    /// Mixes synthesized rumble into `frames` (stereo 48 kHz) alongside game
    /// haptics, ducking to 35% when the block's game-haptic peak is >= 0.35
    /// and soft-limiting the result with knee 0.75.
    pub(in super::super) fn mix(&mut self, frames: &mut [[f32; 2]], low: f32, high: f32) {
        let low = low.clamp(0.0, 1.0);
        let high = high.clamp(0.0, 1.0);
        let game_peak = frames
            .iter()
            .fold(0.0f32, |acc, f| acc.max(f[0].abs()).max(f[1].abs()));
        let duck_target = if game_peak >= DUCK_PEAK_THRESHOLD {
            DUCK_LEVEL
        } else {
            1.0
        };
        let duck_step = if duck_target < self.duck_gain {
            self.duck_attack
        } else {
            self.duck_release
        };
        let f_heavy = 52.0 + 16.0 * low;
        let f_light = 145.0 + 40.0 * high;
        let d_heavy = f_heavy / USB_RATE;
        let d_light = f_light / USB_RATE;

        for frame in frames.iter_mut() {
            let h_coeff = if low > self.env_heavy { self.attack } else { self.release };
            let l_coeff = if high > self.env_light { self.attack } else { self.release };
            self.env_heavy += (low - self.env_heavy) * h_coeff;
            self.env_light += (high - self.env_light) * l_coeff;
            if low == 0.0 && self.env_heavy < ENVELOPE_FLOOR {
                self.env_heavy = 0.0;
            }
            if high == 0.0 && self.env_light < ENVELOPE_FLOOR {
                self.env_light = 0.0;
            }
            self.duck_gain += (duck_target - self.duck_gain) * duck_step;

            if self.env_heavy == 0.0 && self.env_light == 0.0 {
                frame[0] = soft_limit(frame[0], FUSED_KNEE);
                frame[1] = soft_limit(frame[1], FUSED_KNEE);
                continue;
            }

            let heavy_wave = (self.phase_heavy * TAU).sin() * 0.80
                + (self.phase_heavy * 2.0 * TAU).sin() * 0.20;
            let light_wave = (self.phase_light * TAU).sin() * 0.77
                + (self.phase_light * 1.62 * TAU).sin() * 0.23;

            let heavy = heavy_wave * self.env_heavy * 0.70;
            let light = light_wave * self.env_light * 0.45;
            let duck = self.duck_gain;

            // Slight L/R tilt matches left (heavy) and right (light) grips.
            let left = (heavy * 0.90 + light * 0.35) * duck;
            let right = (heavy * 0.50 + light * 0.90) * duck;

            frame[0] = soft_limit(frame[0] + left, FUSED_KNEE);
            frame[1] = soft_limit(frame[1] + right, FUSED_KNEE);

            self.phase_heavy = (self.phase_heavy + d_heavy) % 1.0;
            self.phase_light = (self.phase_light + d_light) % 1.0;
        }
    }
}

/// Bluetooth 3 kHz dual-tone rumble synthesizer.
pub(in super::super) struct Tones {
    phase_heavy: f32,
    phase_light: f32,
}

impl Default for Tones {
    fn default() -> Self {
        Self::new()
    }
}

impl Tones {
    pub(in super::super) fn new() -> Self {
        Self {
            phase_heavy: 0.0,
            phase_light: 0.0,
        }
    }

    /// Generates one stereo sample at 3 kHz using 90 Hz heavy / 180 Hz light
    /// tones with a `sqrt()` loudness curve, soft-clipped at knee 0.80.
    pub(in super::super) fn next_sample(&mut self, low: f32, high: f32) -> [f32; 2] {
        let low = low.clamp(0.0, 1.0).sqrt();
        let high = high.clamp(0.0, 1.0).sqrt();
        if low == 0.0 && high == 0.0 {
            return [0.0, 0.0];
        }
        let heavy = (self.phase_heavy * TAU).sin() * low * 0.65;
        let light = (self.phase_light * TAU).sin() * high * 0.45;
        self.phase_heavy = (self.phase_heavy + 90.0 / BT_RATE) % 1.0;
        self.phase_light = (self.phase_light + 180.0 / BT_RATE) % 1.0;
        [
            soft_limit(heavy * 0.90 + light * 0.35, TONES_KNEE),
            soft_limit(heavy * 0.50 + light * 0.90, TONES_KNEE),
        ]
    }

    /// Mixes one synthesized 3 kHz sample onto an existing sample with ducking
    /// and soft clipping at knee 0.80.
    pub(in super::super) fn mix_sample(&mut self, game: [f32; 2], low: f32, high: f32) -> [f32; 2] {
        let synth = self.next_sample(low, high);
        if synth == [0.0, 0.0] {
            return [soft_limit(game[0], TONES_KNEE), soft_limit(game[1], TONES_KNEE)];
        }
        let peak = game[0].abs().max(game[1].abs());
        let duck = if peak >= DUCK_PEAK_THRESHOLD { DUCK_LEVEL } else { 1.0 };
        [
            soft_limit(game[0] + synth[0] * duck, TONES_KNEE),
            soft_limit(game[1] + synth[1] * duck, TONES_KNEE),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_limit_is_linear_below_knee_and_bounded_above() {
        assert_eq!(soft_limit(0.0, 0.75), 0.0);
        assert_eq!(soft_limit(0.5, 0.75), 0.5);
        assert_eq!(soft_limit(-0.75, 0.75), -0.75);
        assert_eq!(soft_limit(f32::NAN, 0.75), 0.0);
        for x in [0.9, 1.5, 5.0, 100.0] {
            let p = soft_limit(x, 0.75);
            let n = soft_limit(-x, 0.75);
            assert!(p > 0.75 && p <= 1.0, "x={x} -> {p}");
            assert!(n < -0.75 && n >= -1.0, "x={x} -> {n}");
            assert!((p + n).abs() < 1e-6);
        }
    }

    #[test]
    fn fused_is_silent_at_zero_rumble() {
        let mut fused = Fused::new();
        let mut frames = [[0.0f32; 2]; 512];
        fused.mix(&mut frames, 0.0, 0.0);
        assert!(frames.iter().all(|f| f[0] == 0.0 && f[1] == 0.0));
        assert!(!fused.is_active(0.0, 0.0));
    }

    #[test]
    fn fused_ducks_when_game_haptics_peak_high() {
        let mut loud_game = Fused::new();
        let mut quiet_game = Fused::new();

        // Warm up envelopes identically on silence first.
        let mut warm_a = [[0.0f32; 2]; 512];
        let mut warm_b = [[0.0f32; 2]; 512];
        loud_game.mix(&mut warm_a, 1.0, 0.0);
        quiet_game.mix(&mut warm_b, 1.0, 0.0);

        let mut with_game = [[0.5f32, 0.5f32]; 2048];
        let mut without_game = [[0.0f32, 0.0f32]; 2048];
        loud_game.mix(&mut with_game, 1.0, 0.0);
        quiet_game.mix(&mut without_game, 1.0, 0.0);

        // Measure synthesized delta over the tail once ducking has settled.
        let synth_ducked_rms = (with_game[1024..]
            .iter()
            .map(|f| (f[0] - 0.5).powi(2))
            .sum::<f32>()
            / 1024.0)
            .sqrt();
        let synth_open_rms = (without_game[1024..]
            .iter()
            .map(|f| f[0].powi(2))
            .sum::<f32>()
            / 1024.0)
            .sqrt();
        assert!(synth_open_rms > 0.1, "open rms {synth_open_rms}");
        assert!(
            synth_ducked_rms < synth_open_rms * 0.55,
            "expected ducking: ducked={synth_ducked_rms}, open={synth_open_rms}"
        );
    }

    #[test]
    fn fused_respects_limiter_bounds_on_full_scale_sum() {
        let mut fused = Fused::new();
        let mut frames = [[2.0f32, -2.0f32]; 512];
        fused.mix(&mut frames, 1.0, 1.0);
        assert!(frames.iter().all(|f| f[0].abs() <= 1.0 && f[1].abs() <= 1.0));
    }

    #[test]
    fn tones_is_silent_at_zero_and_uses_sqrt_curve_and_limiter() {
        let mut tones = Tones::new();
        assert_eq!(tones.next_sample(0.0, 0.0), [0.0, 0.0]);

        let mut quiet = Tones::new();
        let mut loud = Tones::new();
        let peak_quarter = (0..100).fold(0.0f32, |m, _| m.max(quiet.next_sample(0.25, 0.0)[0].abs()));
        let peak_full = (0..100).fold(0.0f32, |m, _| m.max(loud.next_sample(1.0, 0.0)[0].abs()));
        // sqrt(0.25) = 0.5, so quarter input should be roughly half of full peak.
        let ratio = peak_quarter / peak_full;
        assert!((ratio - 0.5).abs() < 0.05, "ratio={ratio}");

        let mixed = tones.mix_sample([0.9, -0.9], 1.0, 1.0);
        assert!(mixed[0].abs() <= 1.0 && mixed[1].abs() <= 1.0);
    }
}
