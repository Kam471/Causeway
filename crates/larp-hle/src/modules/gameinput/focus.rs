//! When another Mac app is in front the Wine process can keep receiving
//! XInput and HID state. Send neutral readings while preserving real device
//! presence. On return, wait for each already-held control to be released.
use super::{KeyState, PADS, PadState, RUMBLE_SET, host, menumouse, mnk, mouse, playstation};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static BACKGROUND: AtomicBool = AtomicBool::new(false);

pub(super) fn background() -> bool {
    BACKGROUND.load(Ordering::Acquire)
}

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_loader::rosetta_wine() && larp_core::switch_on("LARP_ROSETTA_FOCUS"))
}

fn shortcuts_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_loader::rosetta_wine() && larp_core::switch_on("LARP_ROSETTA_KEYS"))
}

pub(super) fn pointer_free() -> bool {
    larp_gpu::cursor_free() && shortcuts_enabled()
}

#[derive(Default)]
struct Held {
    buttons: u32,
    left_trigger: bool,
    right_trigger: bool,
    left_stick: bool,
    right_stick: bool,
}

impl Held {
    fn filter(&mut self, pad: &mut PadState, returned: bool) {
        // Treat a stick as one control. Neutral on one axis alone is
        // insufficient. Match the existing GameInput activity threshold.
        let block = |held: &mut bool, active| {
            *held = (returned || *held) && active;
            *held
        };
        if returned {
            self.buttons = pad.buttons;
        }
        self.buttons &= pad.buttons;
        pad.buttons &= !self.buttons;
        if block(&mut self.left_trigger, pad.left_trigger > 0.25) {
            pad.left_trigger = 0.0;
        }
        if block(&mut self.right_trigger, pad.right_trigger > 0.25) {
            pad.right_trigger = 0.0;
        }
        if block(
            &mut self.left_stick,
            pad.left_x.abs().max(pad.left_y.abs()) > 0.25,
        ) {
            pad.left_x = 0.0;
            pad.left_y = 0.0;
        }
        if block(
            &mut self.right_stick,
            pad.right_x.abs().max(pad.right_y.abs()) > 0.25,
        ) {
            pad.right_x = 0.0;
            pad.right_y = 0.0;
        }
    }
}

#[derive(Default)]
pub(super) struct Guard {
    away: bool,
    pads: [Held; PADS],
    held_keys: [u64; 4],
    shortcuts: crate::apple_keys::Shortcuts,
    free: bool,
}

impl Guard {
    /// A controller-only sample supplies an empty keyboard. Do not count
    /// that as a release while waiting for a real post-focus key-up.
    pub(super) fn allow_extra(&self) -> bool {
        !self.away && self.held_keys == [0; 4]
    }

    /// Poll only GameInput's foreground state, after the app-switch filter.
    /// Keep F9's asynchronous fallback independent of this separate chord.
    pub(super) fn shortcuts(&mut self, keys: &mut Vec<KeyState>) -> bool {
        use crate::apple_keys::Command;
        if !shortcuts_enabled() {
            return false;
        }
        let free = larp_gpu::cursor_free();
        if self.free != free {
            mnk::discard_pending();
            mouse::discard_pending();
            menumouse::discard_pending();
            self.free = free;
        }
        let pressed = self
            .shortcuts
            .update(keys.iter().map(|key| key.virtual_key));
        keys.retain(|key| !self.shortcuts.consumed(key.virtual_key));
        match pressed {
            Some(Command::Pointer) => larp_gpu::ask_cursor_toggle(),
            Some(Command::Performance) => larp_gpu::overlay::perf::toggle(),
            Some(Command::Settings) => return true,
            None => {}
        }
        false
    }

    fn update(
        &mut self,
        focused: bool,
        pads: &mut [Option<PadState>; PADS],
        keys: &mut Vec<KeyState>,
    ) {
        let returned = self.away && focused;
        self.away = !focused;
        if !focused {
            for pad in pads.iter_mut().flatten() {
                *pad = PadState::default();
            }
            keys.clear();
            return;
        }
        for (slot, pad) in self.pads.iter_mut().zip(pads) {
            if let Some(pad) = pad {
                slot.filter(pad, returned);
            } else {
                *slot = Held::default();
            }
        }
        if returned || self.held_keys != [0; 4] {
            let mut still_held = [0u64; 4];
            keys.retain(|key| {
                let vk = usize::from(key.virtual_key);
                let bit = 1u64 << (vk % 64);
                if returned || self.held_keys[vk / 64] & bit != 0 {
                    still_held[vk / 64] |= bit;
                    false
                } else {
                    true
                }
            });
            self.held_keys = still_held;
        }
    }

    pub(super) fn poll(
        &mut self,
        pads: &mut [Option<PadState>; PADS],
        keys: &mut Vec<KeyState>,
        rumble: &AtomicU64,
    ) {
        if !enabled() {
            return;
        }
        let before = self.away;
        self.update(host::focused(), pads, keys);
        if self.away != before {
            if self.away {
                BACKGROUND.store(true, Ordering::Release);
            }
            // Throw away the last motor request on either transition. The
            // rumble worker owns all potentially blocking driver calls.
            rumble.store(RUMBLE_SET, Ordering::Release);
            if playstation::enabled() {
                playstation::set_levels(0.0, 0.0);
            }
            mnk::discard_pending();
            mouse::discard_pending();
            menumouse::discard_pending();
            if !self.away {
                BACKGROUND.store(false, Ordering::Release);
            }
        }
    }
}

/// Return the next host motor write. Suppressing a request during a
/// focus loss must never re-play it on the next foreground poll.
pub(super) fn motors(
    state: &mut (u64, bool),
    wanted: u64,
    enabled: bool,
    away: bool,
) -> Option<u64> {
    if away {
        state.0 = 0;
    } else if wanted & RUMBLE_SET != 0 {
        state.0 = wanted;
    }
    let still = away || !enabled;
    let send = if still {
        (!state.1).then_some(0)
    } else {
        (wanted & RUMBLE_SET != 0 || state.1).then_some(state.0)
    };
    state.1 = still;
    send
}

/// Exercise the actual conversion and focus filters using generated data.
/// This route never creates a Hub, queries key states or calls a motor API.
pub(crate) fn verify_input() -> std::io::Result<()> {
    use super::{A, B, LastInput, drop_pause};
    use std::io::Error;
    use windows_sys::Win32::UI::Input::XboxController::XINPUT_GAMEPAD;

    let splits = crate::apple_scroll::verify()?;
    println!(
        "Input: {splits} wheel splits matched (Rosetta scrolling {}).",
        mouse::precise_wheel()
    );
    let shortcuts = crate::apple_keys::verify()?;
    println!(
        "Input: {shortcuts} shortcut cases matched (Rosetta keys {}).",
        shortcuts_enabled()
    );
    // Four face buttons and ten navigation, shoulder and stick buttons.
    // Bits 10 and 11 are reserved.
    for bits in 0..16384u16 {
        let mask = bits & 0x03ff | (bits & 0x3c00) << 2;
        let input = XINPUT_GAMEPAD {
            wButtons: mask,
            sThumbLX: i16::MIN,
            sThumbRY: i16::MAX,
            bRightTrigger: u8::MAX,
            ..Default::default()
        };
        let pad = host::convert(&input);
        if host::xinput_buttons(pad.buttons) != mask
            || pad.left_x != -1.0
            || pad.right_y != 1.0
            || pad.left_trigger != 0.0
            || pad.right_trigger != 1.0
        {
            return Err(Error::other("XInput button or axis conversion failed"));
        }
    }
    let mut guard = Guard::default();
    let pad = PadState {
        buttons: A,
        left_trigger: 1.0,
        right_y: 0.95,
        ..Default::default()
    };
    let key = |virtual_key| KeyState {
        virtual_key,
        ..Default::default()
    };
    let mut pads = [None; PADS];
    let mut keys = vec![key(0x79)];
    pads[0] = Some(pad);
    guard.update(true, &mut pads, &mut keys);
    if pads[0] != Some(pad) || keys != [key(0x79)] {
        return Err(Error::other("Foreground reading changed"));
    }
    let mut connections = drop_pause::DropPause::default();
    let present = |pads: &[Option<PadState>; PADS]| drop_pause::Seen {
        any_pad: pads.iter().any(Option::is_some),
        last: Some(LastInput::Pad),
        blocked: false,
    };
    connections.poll(present(&pads));
    for focus in [false, false, true] {
        pads[0] = Some(pad);
        keys = vec![key(0x79)];
        guard.update(focus, &mut pads, &mut keys);
        if pads[0] != Some(PadState::default())
            || !keys.is_empty()
            || connections.poll(present(&pads))
        {
            return Err(Error::other(
                "Focus transition leaked a control or lost a controller",
            ));
        }
    }
    pads[0] = Some(PadState {
        buttons: A | B,
        right_trigger: 1.0,
        ..pad
    });
    keys = vec![key(0x79), key(b'X')];
    guard.update(true, &mut pads, &mut keys);
    if pads[0]
        != Some(PadState {
            buttons: B,
            right_trigger: 1.0,
            ..Default::default()
        })
        || keys != [key(b'X')]
    {
        return Err(Error::other(
            "New controls were blocked while an old key was held",
        ));
    }
    let t0 = std::time::Instant::now();
    let t_gone = t0 + std::time::Duration::from_millis(drop_pause::GONE_MS + 10);
    pads[0] = None;
    keys.clear();
    guard.update(true, &mut pads, &mut keys);
    // Debounce absorbs brief USB<->BT swaps at t0, then holds once gone past GONE_MS.
    let _ = connections.poll_at(present(&pads), t0);
    if !connections.poll_at(present(&pads), t_gone) {
        return Err(Error::other("Disconnected controller remained active"));
    }
    pads[0] = Some(pad);
    keys = vec![key(0x79)];
    guard.update(true, &mut pads, &mut keys);
    if connections.poll_at(present(&pads), t_gone) || pads[0] != Some(pad) || keys != [key(0x79)] {
        return Err(Error::other(
            "Reconnected controller or fresh key was blocked",
        ));
    }

    let mut state = (0, false);
    let effect = RUMBLE_SET | 0x4321_1234;
    if motors(&mut state, effect, true, false) != Some(effect)
        || motors(&mut state, effect, true, true) != Some(0)
        || motors(&mut state, effect, true, true).is_some()
        || motors(&mut state, 0, true, false) != Some(0)
        || motors(&mut state, effect, true, false) != Some(effect)
    {
        return Err(Error::other("Stale motor request survived focus loss"));
    }
    println!(
        "Input: 16384 button combinations, focus, reconnect and motor reset matched (Rosetta focus {}).",
        enabled()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_controller_keyboard_and_rumble() {
        verify_input().unwrap();
    }

    #[test]
    fn controller_only_polls_wait_for_a_real_key_release_after_focus_returns() {
        let mut guard = Guard::default();
        let mut pads = [None; PADS];
        let mut keys = Vec::new();
        assert!(guard.allow_extra());
        guard.update(false, &mut pads, &mut keys);
        assert!(!guard.allow_extra());
        for vk in [0x75, 0x79] {
            guard.update(false, &mut pads, &mut keys);
            for _ in 0..3 {
                keys.push(KeyState {
                    virtual_key: vk,
                    ..Default::default()
                });
                guard.update(true, &mut pads, &mut keys);
                assert!(keys.is_empty());
                assert!(!guard.allow_extra());
            }
            guard.update(true, &mut pads, &mut keys);
            assert!(guard.allow_extra());
        }
    }

    #[test]
    fn every_key_waits_for_its_own_release() {
        let key = |virtual_key| KeyState {
            virtual_key,
            ..Default::default()
        };
        let mut guard = Guard::default();
        let mut pads = [None; PADS];
        let mut keys = Vec::new();
        guard.update(false, &mut pads, &mut keys);
        keys = (0..=255).map(key).collect();
        guard.update(true, &mut pads, &mut keys);
        assert!(keys.is_empty());
        keys = (0..=255).step_by(2).map(key).collect();
        guard.update(true, &mut pads, &mut keys);
        assert!(keys.is_empty());
        keys = (0..=255).map(key).collect();
        guard.update(true, &mut pads, &mut keys);
        assert_eq!(keys, (1..=255).step_by(2).map(key).collect::<Vec<_>>());
    }

    #[test]
    fn axes_wait_for_rest_on_one_slot_without_suppressing_another() {
        let mut guard = Guard::default();
        let mut pads = [None; PADS];
        let mut keys = Vec::new();
        guard.update(false, &mut pads, &mut keys);
        let held = PadState {
            left_x: -1.0,
            right_trigger: 0.6,
            ..Default::default()
        };
        pads[0] = Some(held);
        guard.update(true, &mut pads, &mut keys);
        let rotated = PadState {
            left_x: 0.0,
            left_y: 0.75,
            ..held
        };
        pads[0] = Some(rotated);
        pads[1] = Some(held);
        guard.update(true, &mut pads, &mut keys);
        assert_eq!(pads[0], Some(PadState::default()));
        assert_eq!(pads[1], Some(held));
        guard.update(true, &mut pads, &mut keys);
        pads[0] = Some(held);
        guard.update(true, &mut pads, &mut keys);
        assert_eq!(pads[0], Some(held));
    }

    #[test]
    fn a_manual_rumble_toggle_keeps_the_last_foreground_request() {
        let mut state = (0, false);
        assert_eq!(motors(&mut state, 0, true, false), None);
        assert_eq!(motors(&mut state, RUMBLE_SET | 42, false, false), Some(0));
        assert_eq!(motors(&mut state, RUMBLE_SET | 73, false, false), None);
        assert_eq!(motors(&mut state, 0, true, false), Some(RUMBLE_SET | 73));
    }
}
