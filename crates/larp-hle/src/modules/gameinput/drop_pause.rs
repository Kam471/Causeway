//! Let the title see the pad in use drop out. The keyboard's stand-in pad stays connected when
//! the host has no pad, so when the last one went the title was handed no change and never
//! showed its own "controller disconnected" screen (which pauses play). Now, when the pad in
//! use goes, the stand-in is held back: the title has no gamepad and shows that screen. The
//! next use of the keyboard or mouse brings the stand-in back; a pad connecting again is the
//! title's to take.
//!
//! "In use" is the device the player used last, as the button prompts follow it
//! ([`super::last_input`]): a pad left idle, say switched off on its own while the keyboard
//! plays, changes nothing. Not while F10 or the pipeline hold owns input.
//!
//! `LARP_PAD_DROP_PAUSE` (default on, `0`/`off` restores). Source larp-city 09efe789 (tasoby),
//! GPL-3.0.

use std::time::{Duration, Instant};

use super::LastInput;

/// How long all pads must remain absent before the stand-in pad is held back,
/// so a USB<->Bluetooth cable hotplug never flickers the disconnect screen.
pub(super) const GONE_MS: u64 = 1000;

/// The host's input at one poll.
#[derive(Clone, Copy)]
pub(super) struct Seen {
    /// A host pad is connected.
    pub any_pad: bool,
    /// The device the player used last, this poll's input included.
    pub last: Option<LastInput>,
    /// F10 or the pipeline hold owns input.
    pub blocked: bool,
}

/// Whether the hold is on (read once).
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_PAD_DROP_PAUSE"))
}

#[derive(Default)]
pub(super) struct DropPause {
    had_pad: bool,
    held: bool,
    gone_since: Option<Instant>,
}

impl DropPause {
    /// One poll: whether the keyboard's stand-in pad is held back.
    pub(super) fn poll(&mut self, seen: Seen) -> bool {
        self.poll_at(seen, Instant::now())
    }

    /// One poll at an explicit timestamp (debounces drops by [`GONE_MS`]).
    pub(super) fn poll_at(&mut self, seen: Seen, now: Instant) -> bool {
        let lost = self.had_pad && !seen.any_pad;
        let found = !self.had_pad && seen.any_pad;
        self.had_pad = seen.any_pad;
        if self.held {
            self.gone_since = None;
            if found {
                tracing::info!("input: a pad connected after the pad in use dropped out");
                self.held = false;
            } else if seen.last == Some(LastInput::KeyboardMouse) {
                tracing::info!("input: keyboard or mouse used after the pad dropped out: the stand-in pad connects");
                self.held = false;
            }
            return self.held;
        }
        if seen.any_pad {
            if self.gone_since.take().is_some() {
                tracing::debug!("input: pad reconnected within {} ms debounce; no disconnect pause", GONE_MS);
            }
            return false;
        }
        if lost {
            if seen.blocked {
                tracing::info!("input: the pad in use is gone while F10 or the pipeline hold owns input: the stand-in pad stays");
                self.gone_since = None;
            } else if matches!(seen.last, None | Some(LastInput::KeyboardMouse)) {
                tracing::info!(last = ?seen.last, "input: a pad is gone, but it was not the device used last: the stand-in pad stays");
                self.gone_since = None;
            } else {
                self.gone_since = Some(now);
            }
        }
        if let Some(since) = self.gone_since {
            if seen.blocked || matches!(seen.last, None | Some(LastInput::KeyboardMouse)) {
                self.gone_since = None;
            } else if now.saturating_duration_since(since) >= Duration::from_millis(GONE_MS) {
                self.gone_since = None;
                tracing::info!(
                    "input: the pad in use is gone: the title is left with no gamepad (its own controller-disconnected \
                     screen) until the keyboard, mouse or a pad"
                );
                self.held = true;
            }
        }
        self.held
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAD: Seen = Seen { any_pad: true, last: Some(LastInput::Pad), blocked: false };
    const GONE: Seen = Seen { any_pad: false, ..PAD };
    const KBM: Seen = Seen { any_pad: false, last: Some(LastInput::KeyboardMouse), blocked: false };

    fn drop_past_debounce(p: &mut DropPause, seen: Seen, start: Instant) -> bool {
        assert!(!p.poll_at(seen, start));
        p.poll_at(seen, start + Duration::from_millis(GONE_MS))
    }

    #[test]
    fn the_pad_in_use_going_holds_the_stand_in_back_until_the_keyboard_or_mouse() {
        let t0 = Instant::now();
        let mut p = DropPause::default();
        assert!(!p.poll_at(PAD, t0));
        assert!(drop_past_debounce(&mut p, GONE, t0));
        let t1 = t0 + Duration::from_millis(GONE_MS);
        assert!((1..=1000).all(|i| p.poll_at(GONE, t1 + Duration::from_millis(i))));
        assert!(!p.poll_at(KBM, t1 + Duration::from_millis(1001)));
        assert!(!p.poll_at(KBM, t1 + Duration::from_millis(1002)));
    }

    #[test]
    fn hotplug_within_one_second_does_not_flicker_disconnect_pause() {
        let t0 = Instant::now();
        let mut p = DropPause::default();
        assert!(!p.poll_at(PAD, t0));
        assert!(!p.poll_at(GONE, t0 + Duration::from_millis(10)));
        assert!(!p.poll_at(GONE, t0 + Duration::from_millis(500)));
        assert!(!p.poll_at(GONE, t0 + Duration::from_millis(999)));
        // Pad comes back over the other transport before 1000 ms.
        assert!(!p.poll_at(PAD, t0 + Duration::from_millis(1000)));
        // Stays clear even if checked later.
        assert!(!p.poll_at(PAD, t0 + Duration::from_millis(2000)));
        // A real disconnect longer than GONE_MS still triggers.
        let t2 = t0 + Duration::from_millis(3000);
        assert!(drop_past_debounce(&mut p, GONE, t2));
    }

    #[test]
    fn every_kind_of_pad_counts_as_the_pad_in_use() {
        let t0 = Instant::now();
        for kind in [LastInput::Pad, LastInput::PlayStationPad] {
            let mut p = DropPause::default();
            p.poll_at(Seen { last: Some(kind), ..PAD }, t0);
            assert!(drop_past_debounce(&mut p, Seen { last: Some(kind), ..GONE }, t0), "{kind:?}");
        }
    }

    #[test]
    fn an_idle_pad_or_a_blocked_drop_changes_nothing() {
        let t0 = Instant::now();
        let mut p = DropPause::default();
        p.poll_at(Seen { last: Some(LastInput::KeyboardMouse), ..PAD }, t0);
        assert!(!p.poll_at(KBM, t0));
        assert!(!p.poll_at(KBM, t0 + Duration::from_millis(GONE_MS)));
        let mut p = DropPause::default();
        p.poll_at(PAD, t0);
        assert!(!p.poll_at(Seen { blocked: true, ..GONE }, t0));
        assert!(!p.poll_at(Seen { blocked: true, ..GONE }, t0 + Duration::from_millis(GONE_MS)));
    }

    #[test]
    fn a_pad_coming_back_ends_the_hold() {
        let t0 = Instant::now();
        let mut p = DropPause::default();
        p.poll_at(PAD, t0);
        assert!(drop_past_debounce(&mut p, GONE, t0));
        assert!(!p.poll_at(PAD, t0 + Duration::from_millis(GONE_MS + 10)));
    }
}
