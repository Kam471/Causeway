//! Optional host-controller tuning. Applied before the keyboard is mixed
//! in so an equivalent virtual button or a key never changes with this pad.
use super::{A, B, PadState, X, Y};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tune {
    left: f32,
    right: f32,
    trigger: f32,
    smooth: bool,
}

fn parse(input: &str) -> Option<Tune> {
    let value = input.trim();
    let mut pieces = value.strip_suffix('s').unwrap_or(value).split('x');
    let mut cutoff = || {
        let s = pieces.next()?;
        if s.len() > 2 || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n = s.parse::<u8>().ok()?;
        (n <= 90).then_some(f32::from(n) / 100.0)
    };
    let tune = Tune {
        left: cutoff()?,
        right: cutoff()?,
        trigger: cutoff()?,
        smooth: value.ends_with('s'),
    };
    pieces.next().is_none().then_some(tune)
}

pub(super) fn configured() -> Option<Tune> {
    static TUNE: OnceLock<Option<Tune>> = OnceLock::new();
    *TUNE.get_or_init(|| {
        let text = std::env::var("LARP_PAD_TUNE").ok()?;
        let result = parse(&text);
        if let Some(tune) = result {
            tracing::info!(?tune, "input: custom gamepad thresholds (LARP_PAD_TUNE)");
        } else if !matches!(text.trim(), "" | "0" | "off") {
            tracing::warn!("input: expected three percentages such as 8x8x4, using the usual dead zone");
        }
        result
    })
}

fn magnitude(x: f32, cutoff: f32, smooth: bool) -> f32 {
    if !x.is_finite() || x <= cutoff {
        0.0
    } else if smooth && x < 1.0 {
        (x - cutoff) / (1.0 - cutoff)
    } else {
        x
    }
}

fn stick(x: f32, y: f32, cutoff: f32, smooth: bool) -> (f32, f32) {
    let r = x.hypot(y);
    let out = magnitude(r, cutoff, smooth);
    if out == 0.0 {
        (0.0, 0.0)
    } else if out == r {
        (x, y)
    } else {
        let factor = out / r;
        (x * factor, y * factor)
    }
}

impl Tune {
    pub(super) fn trigger(self, pressure: f32) -> f32 {
        magnitude(pressure, self.trigger, self.smooth)
    }

    // The gyro adds motion before the hub applies this filter. Translate
    // its minimum output through the inverse ramp, exactly once.
    pub(super) fn gyro_floor(self, base: f32) -> f32 {
        if self.smooth {
            self.right + base * (1.0 - self.right)
        } else {
            self.right.max(base)
        }
    }

    pub(super) fn apply(self, mut pad: PadState) -> PadState {
        (pad.left_x, pad.left_y) = stick(pad.left_x, pad.left_y, self.left, self.smooth);
        (pad.right_x, pad.right_y) = stick(pad.right_x, pad.right_y, self.right, self.smooth);
        pad.left_trigger = self.trigger(pad.left_trigger);
        pad.right_trigger = self.trigger(pad.right_trigger);
        pad
    }
}

// VODKA #4665 suggested swapping the pairs for Nintendo-style layouts.
// Either pair is independent. This operates only on host pad buttons.
fn face_pairs(input: &str) -> u32 {
    match input.trim() {
        "ab" => A,
        "xy" => X,
        "both" => A | X,
        _ => 0,
    }
}

fn swap(buttons: u32, low: u32) -> u32 {
    let flips = (buttons ^ (buttons >> 1)) & low;
    buttons ^ flips ^ (flips << 1)
}

pub(super) fn face_map(mut pad: PadState) -> PadState {
    static LOW: OnceLock<u32> = OnceLock::new();
    let low = *LOW.get_or_init(|| std::env::var("LARP_PAD_FACE").map_or(0, |s| face_pairs(&s)));
    pad.buttons = swap(pad.buttons, low);
    pad
}

const _: () = assert!(A << 1 == B && X << 1 == Y);

// A single ceiling for both XInput/SDL motors and DualSense audio output.
// Independent of the adaptive trigger force and F10's source gain.
fn attenuation(v: &str) -> f32 {
    let n = v.trim();
    if n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit())
        && let Ok(value @ 0..=100) = n.parse::<u8>()
    {
        return f32::from(value) / 100.0;
    }
    1.0
}

pub(super) fn vibration() -> f32 {
    static LEVEL: OnceLock<f32> = OnceLock::new();
    *LEVEL.get_or_init(|| attenuation(&std::env::var("LARP_PAD_VIBRATION").unwrap_or_default()))
}

pub(super) fn motor(level: f32, strength: f32) -> u16 {
    (level.clamp(0.0, 1.0) * strength * f32::from(u16::MAX)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_validate_and_never_replace_the_legacy_fallback_on_bad_input() {
        for bad in ["", "0", "1x2", "5x6x7x", "91x0x0", "10x99x1", "9x2x007", "2x-1x3", "1x2x3ss", "1x2x3.5"] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        let tune = parse(" 8x12x5s ").unwrap();
        assert_eq!(tune, Tune { left: 0.08, right: 0.12, trigger: 0.05, smooth: true });
        assert!(!parse("90x90x90").unwrap().smooth);
    }

    #[test]
    fn each_stick_is_radial_and_the_triggers_are_independent() {
        let pad = PadState {
            buttons: B | super::super::RIGHT, left_x: 0.08, left_y: 0.06,
            right_x: -0.08, right_y: -0.06, left_trigger: 0.05, right_trigger: 0.051,
        };
        let out = parse("12x9x5").unwrap().apply(pad);
        assert_eq!(out, PadState { left_x: 0.0, left_y: 0.0, left_trigger: 0.0, ..pad });
        assert_eq!(parse("0x0x0").unwrap().apply(pad), pad);
        assert_eq!(stick(f32::NAN, 0.2, 0.1, true), (0.0, 0.0));
        assert_eq!(stick(0.0, f32::INFINITY, 0.2, false), (0.0, 0.0));
    }

    #[test]
    fn smooth_cutoffs_preserve_direction_full_range_and_order() {
        for dz in 0..=90 {
            let t = dz as f32 / 100.0;
            let mut last = 0.0;
            for i in 0..=1000 {
                let r = i as f32 / 1000.0;
                let (x, y) = stick(-0.6 * r, 0.8 * r, t, true);
                assert!((x * 4.0 + y * 3.0).abs() < 1e-5);
                let output = x.hypot(y);
                assert!(output.is_finite() && output >= last && output <= 1.000001);
                last = output;
            }
            assert_eq!(magnitude(t, t, true), 0.0);
            assert_eq!(magnitude(1.0, t, true), 1.0);
            assert_eq!(stick(1.0, -1.0, t, true), (1.0, -1.0));
        }
    }

    #[test]
    fn gyro_activation_uses_filtered_pressure_and_preserves_the_minimum_turn() {
        for i in 0..=90 {
            let t = parse(&format!("0x{i}x{i}s")).unwrap();
            let base = 0.265;
            let dead = i as f32 / 100.0;
            assert_eq!(t.trigger(dead), 0.0);
            assert!((t.trigger((1.0 + dead) * 0.5) - 0.5).abs() < 1e-5);
            let floor = t.gyro_floor(base);
            assert!((stick(floor, 0.0, dead, true).0 - base).abs() < 1e-5);
        }
        assert_eq!(parse("0x8x5").unwrap().gyro_floor(0.25), 0.25);
        assert_eq!(parse("0x40x5").unwrap().gyro_floor(0.25), 0.40);
    }

    #[test]
    fn vibration_ceilings_cannot_boost_the_motors() {
        for s in ["", "101", "-1", "1000", "1.0", "nan", "+9", "25%", "0000"] {
            assert_eq!(attenuation(s), 1.0);
        }
        assert_eq!(attenuation("0"), 0.0);
        assert_eq!(attenuation("65"), 0.65);
        assert_eq!(motor(2.0, attenuation("50")), u16::MAX / 2);
        assert_eq!(motor(f32::NAN, 0.5), 0);
        for i in 0..=u16::MAX {
            let normal = f32::from(i) / f32::from(u16::MAX);
            let old = (normal.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
            assert_eq!(motor(normal, 1.0), old);
            assert!(motor(normal, 0.65) <= old);
            assert_eq!(motor(normal, 0.0), 0);
        }
    }

    #[test]
    fn all_chords_and_other_bits_survive_a_double_swap() {
        assert_eq!(swap(A | X, face_pairs("ab")), B | X);
        assert_eq!(swap(A | X, face_pairs("xy")), A | Y);
        assert_eq!(swap(A | X, face_pairs("both")), B | Y);
        for key in ["ab", "xy", "both", "0", "wrong"] {
            let low = face_pairs(key);
            for buttons in 0..=u16::MAX {
                let raw = u32::from(buttons);
                let mapped = swap(raw, low);
                assert_eq!(mapped & !(A | B | X | Y), raw & !(A | B | X | Y));
                assert_eq!(swap(mapped, low), raw);
                assert_eq!(mapped.count_ones(), raw.count_ones());
            }
        }
    }
}
