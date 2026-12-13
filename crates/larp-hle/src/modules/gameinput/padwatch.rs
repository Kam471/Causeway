//! What a console does with the pad that the title does not: a notice when
//! the controller in use goes away, and the performance panel on a pad.
//!
//! - `LARP_PAD_LOST_NOTICE` (on; `0`/`off` = no notice, as before): every
//!   host pad gone for [`LOST_AFTER`] while a pad was the last input shows
//!   "Controller disconnected" at the bottom of the screen until one comes
//!   back (then "Controller connected" for a moment). The game is not
//!   paused: that would need the title's own pause.
//! - `LARP_PERF_PAD` (on; `0`/`off` = no pad combo, as before): L3 + R3 held
//!   together for [`HOLD`] steps the performance panel as F9 does. Clear of
//!   sixm's shortcuts (LB or RB with the d-pad). The title still sees the
//!   two presses.

use std::time::{Duration, Instant};

use super::{LEFT_STICK, LastInput, PadState, RIGHT_STICK};

/// How long every pad must be gone before the notice: a wireless pad can
/// drop for a moment.
pub(super) const LOST_AFTER: Duration = Duration::from_secs(1);
/// How long L3 + R3 are held for the panel.
pub(super) const HOLD: Duration = Duration::from_secs(1);

/// What the notice is to do.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Notice {
    Lost,
    Back,
    /// The player went on with the keyboard: the notice goes, quietly.
    Gone,
}

/// The pads' presence, poll by poll.
#[derive(Default)]
pub(super) struct Lost {
    gone_since: Option<Instant>,
    shown: bool,
}

impl Lost {
    /// `present`: a host pad is there; `pad_last`: the last input was a pad's.
    pub(super) fn step(&mut self, present: bool, pad_last: bool, now: Instant) -> Option<Notice> {
        if present {
            self.gone_since = None;
            return std::mem::take(&mut self.shown).then_some(Notice::Back);
        }
        if !pad_last {
            self.gone_since = None;
            return std::mem::take(&mut self.shown).then_some(Notice::Gone);
        }
        if self.shown {
            return None;
        }
        let since = *self.gone_since.get_or_insert(now);
        if now.duration_since(since) >= LOST_AFTER {
            self.shown = true;
            return Some(Notice::Lost);
        }
        None
    }
}

/// L3 + R3, poll by poll.
#[derive(Default)]
pub(super) struct Combo {
    since: Option<Instant>,
    fired: bool,
}

impl Combo {
    /// True once per hold of L3 + R3 for [`HOLD`].
    pub(super) fn step(&mut self, pad: &PadState, now: Instant) -> bool {
        let held = pad.buttons & (LEFT_STICK | RIGHT_STICK) == LEFT_STICK | RIGHT_STICK;
        if !held {
            *self = Combo::default();
            return false;
        }
        let since = *self.since.get_or_insert(now);
        if !self.fired && now.duration_since(since) >= HOLD {
            self.fired = true;
            return true;
        }
        false
    }
}

struct Watch {
    lost: Lost,
    combo: Combo,
}

static WATCH: std::sync::Mutex<Watch> =
    std::sync::Mutex::new(Watch { lost: Lost { gone_since: None, shown: false }, combo: Combo { since: None, fired: false } });

/// One poll: `present`, a host pad is there (before any is hidden); `pad`,
/// the host's pads joined.
pub(super) fn poll(present: bool, pad: &PadState) {
    static NOTICE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static COMBO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let notice = *NOTICE.get_or_init(|| larp_core::switch_on("LARP_PAD_LOST_NOTICE"));
    let combo = *COMBO.get_or_init(|| larp_core::switch_on("LARP_PERF_PAD"));
    if !notice && !combo {
        return;
    }
    let now = Instant::now();
    let mut w = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    if notice {
        let pad_last = matches!(super::last_input(), Some(LastInput::Pad | LastInput::PlayStationPad));
        match w.lost.step(present, pad_last, now) {
            Some(Notice::Lost) => larp_gpu::overlay::notice::show(
                "pad",
                &["Controller disconnected", "Reconnect it to keep playing"],
                None,
            ),
            Some(Notice::Back) => larp_gpu::overlay::notice::show("pad", &["Controller connected"], Some(Duration::from_secs(2))),
            Some(Notice::Gone) => larp_gpu::overlay::notice::clear("pad"),
            None => {}
        }
    }
    if combo && w.combo.step(pad, now) {
        larp_gpu::overlay::perf::toggle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_waits_shows_once_and_clears() {
        let t = Instant::now();
        let mut l = Lost::default();
        assert_eq!(l.step(true, true, t), None);
        assert_eq!(l.step(false, true, t), None);
        assert_eq!(l.step(false, true, t + LOST_AFTER / 2), None);
        assert_eq!(l.step(false, true, t + LOST_AFTER), Some(Notice::Lost));
        assert_eq!(l.step(false, true, t + LOST_AFTER * 3), None);
        assert_eq!(l.step(true, true, t + LOST_AFTER * 4), Some(Notice::Back));
        assert_eq!(l.step(true, true, t + LOST_AFTER * 5), None);
    }

    #[test]
    fn a_keyboard_player_or_a_short_drop_gets_no_notice() {
        let t = Instant::now();
        let mut l = Lost::default();
        assert_eq!(l.step(false, false, t), None);
        assert_eq!(l.step(false, false, t + LOST_AFTER * 9), None);
        let mut l = Lost::default();
        assert_eq!(l.step(false, true, t), None);
        assert_eq!(l.step(true, true, t + LOST_AFTER / 2), None);
        assert_eq!(l.step(false, true, t + LOST_AFTER), None);
        assert_eq!(l.step(false, true, t + LOST_AFTER * 2), Some(Notice::Lost));
        assert_eq!(l.step(false, false, t + LOST_AFTER * 3), Some(Notice::Gone));
        assert_eq!(l.step(false, false, t + LOST_AFTER * 4), None);
    }

    #[test]
    fn l3_r3_held_fires_once_per_hold() {
        let t = Instant::now();
        let both = PadState { buttons: LEFT_STICK | RIGHT_STICK, ..Default::default() };
        let one = PadState { buttons: LEFT_STICK, ..Default::default() };
        let mut c = Combo::default();
        assert!(!c.step(&both, t));
        assert!(!c.step(&one, t + HOLD));
        assert!(!c.step(&both, t + HOLD));
        assert!(c.step(&both, t + HOLD * 2));
        assert!(!c.step(&both, t + HOLD * 5));
        assert!(!c.step(&PadState::default(), t + HOLD * 6));
        assert!(!c.step(&both, t + HOLD * 6));
        assert!(c.step(&both, t + HOLD * 7));
    }
}
