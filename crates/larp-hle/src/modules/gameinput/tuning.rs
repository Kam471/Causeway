//! Live F10 multipliers relative to the player's bindings. The UI and the
//! input thread need no shared lock or file read on a mouse movement.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("LARP_LIVE_MOUSE").map_or(true, |v| {
            v.trim() != "0" && !v.trim().eq_ignore_ascii_case("off")
        })
    })
}

struct Speeds {
    look: AtomicU32,
    aim: AtomicU32,
}

impl Speeds {
    const fn new() -> Self {
        Self { look: AtomicU32::new(1f32.to_bits()), aim: AtomicU32::new(1f32.to_bits()) }
    }

    fn set(&self, aiming: bool, value: Option<f64>) {
        let scale = value.filter(|v| (0.25..=2.0).contains(v)).unwrap_or(1.0) as f32;
        let slot = if aiming { &self.aim } else { &self.look };
        slot.store(scale.to_bits(), Relaxed);
    }

    fn read(&self, binding: f32) -> Scale {
        Scale {
            look: f32::from_bits(self.look.load(Relaxed)),
            aim: (binding * f32::from_bits(self.aim.load(Relaxed))).clamp(0.1, 2.0),
        }
    }
}

static SPEEDS: Speeds = Speeds::new();

pub(crate) fn set(aiming: bool, value: Option<f64>) {
    if enabled() {
        SPEEDS.set(aiming, value);
    }
}

#[derive(Clone, Copy)]
pub(super) struct Scale {
    look: f32,
    pub aim: f32,
}

impl Scale {
    pub fn factor(self, aiming: bool) -> f32 {
        if aiming { self.look * self.aim } else { self.look }
    }

    // Standard controls use the aim trigger as the brake in a car. Avoid
    // reading the seat during normal movement or with an unchanged scale.
    pub fn standard(self, trigger: f32, on_foot: impl FnOnce() -> bool) -> f32 {
        self.factor(trigger > 0.0 && self.aim != 1.0 && on_foot())
    }
}

pub(super) fn scale(ads_binding: f32) -> Scale {
    SPEEDS.read(ads_binding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_are_relative_and_reset_each_axis_independently() {
        let s = Speeds::new();
        assert_eq!(s.read(0.8).factor(true), 0.8);
        s.set(false, Some(1.5));
        s.set(true, Some(0.5));
        let now = s.read(0.8);
        assert_eq!(now.factor(false), 1.5);
        assert!((now.factor(true) - 0.6).abs() < 0.0001);
        s.set(false, None);
        assert_eq!(s.read(0.8).factor(true), 0.4);
        s.set(true, None);
        assert_eq!(s.read(0.8).factor(true), 0.8);
    }

    #[test]
    fn aiming_changes_neither_braking_nor_ordinary_movement() {
        let s = Speeds::new();
        assert_eq!(s.read(1.0).standard(1.0, || panic!("unneeded seat read")), 1.0);
        s.set(true, Some(0.7));
        let now = s.read(1.0);
        assert_eq!(now.standard(0.0, || panic!("unneeded seat read")), 1.0);
        assert_eq!(now.standard(0.4, || false), 1.0);
        assert_eq!(now.standard(0.4, || true), 0.7);
    }

    #[test]
    fn invalid_edit_returns_to_profile_and_preserves_aim_limits() {
        let s = Speeds::new();
        s.set(false, Some(f64::NAN));
        s.set(true, Some(0.25));
        assert_eq!(s.read(0.1).factor(true), 0.1);
        s.set(true, Some(2.0));
        assert_eq!(s.read(2.0).factor(true), 2.0);
        s.set(true, Some(9.0));
        assert_eq!(s.read(0.7).factor(true), 0.7);
    }
}
