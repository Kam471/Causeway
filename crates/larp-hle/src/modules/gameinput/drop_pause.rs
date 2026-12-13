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

use super::LastInput;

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
}

impl DropPause {
    /// One poll: whether the keyboard's stand-in pad is held back.
    pub(super) fn poll(&mut self, seen: Seen) -> bool {
        let lost = self.had_pad && !seen.any_pad;
        let found = !self.had_pad && seen.any_pad;
        self.had_pad = seen.any_pad;
        if self.held {
            if found {
                tracing::info!("input: a pad connected after the pad in use dropped out");
                self.held = false;
            } else if seen.last == Some(LastInput::KeyboardMouse) {
                tracing::info!("input: keyboard or mouse used after the pad dropped out: the stand-in pad connects");
                self.held = false;
            }
        } else if lost {
            if seen.blocked {
                tracing::info!("input: the pad in use is gone while F10 or the pipeline hold owns input: the stand-in pad stays");
            } else if matches!(seen.last, None | Some(LastInput::KeyboardMouse)) {
                tracing::info!(last = ?seen.last, "input: a pad is gone, but it was not the device used last: the stand-in pad stays");
            } else {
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

    #[test]
    fn the_pad_in_use_going_holds_the_stand_in_back_until_the_keyboard_or_mouse() {
        let mut p = DropPause::default();
        assert!(!p.poll(PAD));
        assert!((0..1000).all(|_| p.poll(GONE)));
        assert!(!p.poll(KBM));
        assert!(!p.poll(KBM));
    }

    #[test]
    fn every_kind_of_pad_counts_as_the_pad_in_use() {
        for kind in [LastInput::Pad, LastInput::PlayStationPad] {
            let mut p = DropPause::default();
            p.poll(Seen { last: Some(kind), ..PAD });
            assert!(p.poll(Seen { last: Some(kind), ..GONE }), "{kind:?}");
        }
    }

    #[test]
    fn an_idle_pad_or_a_blocked_drop_changes_nothing() {
        let mut p = DropPause::default();
        p.poll(Seen { last: Some(LastInput::KeyboardMouse), ..PAD });
        assert!(!p.poll(KBM));
        let mut p = DropPause::default();
        p.poll(PAD);
        assert!(!p.poll(Seen { blocked: true, ..GONE }));
    }

    #[test]
    fn a_pad_coming_back_ends_the_hold() {
        let mut p = DropPause::default();
        p.poll(PAD);
        assert!(p.poll(GONE));
        assert!(!p.poll(PAD));
    }
}
