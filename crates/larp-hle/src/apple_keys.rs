//! Secondary function keys for a Mac keyboard, derived solely from the
//! foreground key states already read by GameInput. Never record text or
//! request system-wide events. Only the number row with left Option counts.
const OPTION: u8 = 0xa4; // VK_LMENU
const NUMBERS: [u8; 3] = *b"290";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Pointer,
    Performance,
    Settings,
}

const COMMANDS: [Command; 3] = [Command::Pointer, Command::Performance, Command::Settings];

fn number(vk: u8) -> u8 {
    match vk {
        b'2' => 1,
        b'9' => 2,
        b'0' => 4,
        _ => 0,
    }
}

#[derive(Default)]
pub(crate) struct Shortcuts {
    held: u8,
    consumed: u8,
    option: bool,
}

impl Shortcuts {
    /// A chord fires once on the digit's rising edge. Releasing Option
    /// first must not turn a held shortcut into a game action. Conversely
    /// pressing Option late never steals an existing movement key.
    pub(crate) fn update(&mut self, keys: impl Iterator<Item = u8>) -> Option<Command> {
        let mut option = false;
        let mut modified = false;
        let mut numbers = 0u8;
        for key in keys {
            match key {
                OPTION => option = true,
                // Cmd, Shift, Ctrl and right Option (which can be AltGr).
                0x5b | 0x5c | 0x10 | 0x11 | 0xa0..=0xa3 | 0xa5 => modified = true,
                _ => numbers |= number(key),
            }
        }
        let down = numbers & !self.held;
        self.held = numbers;
        self.consumed &= numbers;
        self.option &= option;
        if !option || modified || !numbers.is_power_of_two() || down == 0 {
            return None;
        }
        self.consumed |= down;
        self.option = true;
        Some(COMMANDS[down.trailing_zeros() as usize])
    }

    pub(crate) fn consumed(&self, vk: u8) -> bool {
        (vk == OPTION && self.option) || self.consumed & number(vk) != 0
    }
}

/// Exercise press, repeat and both release orders, then reject late
/// modifiers, ambiguous chords and modified text-input combinations.
/// No events are sent and no window, cursor or menu state is changed.
pub(crate) fn verify() -> std::io::Result<usize> {
    let mut count = 0;
    for (digit, command) in NUMBERS.into_iter().zip(COMMANDS) {
        for release in [OPTION, digit] {
            let mut state = Shortcuts::default();
            let other = if release == OPTION { digit } else { OPTION };
            if state.update([OPTION, digit, b'W'].into_iter()) != Some(command)
                || !state.consumed(OPTION)
                || !state.consumed(digit)
                || state.consumed(b'W')
                || state.update([digit, OPTION].into_iter()).is_some()
                || state.update([other].into_iter()).is_some()
                || !state.consumed(other)
                || state.consumed(release)
                || state.update(std::iter::empty()).is_some()
                || state.consumed(other)
                || state.update([digit].into_iter()).is_some()
                || state.update([digit, OPTION].into_iter()).is_some()
                || state.consumed(digit)
            {
                return Err(std::io::Error::other(
                    "Mac shortcut press or release mismatch",
                ));
            }
            count += 1;
        }
        for modifier in [
            0xa0,
            0xa1,
            0xa2,
            0xa3,
            0xa5,
            0x5b,
            0x5c,
            if digit == b'2' { b'9' } else { b'2' },
        ] {
            let mut state = Shortcuts::default();
            if state
                .update([OPTION, digit, modifier].into_iter())
                .is_some()
                || state.consumed(digit)
                || state.consumed(OPTION)
                || state.update([OPTION, digit].into_iter()).is_some()
            {
                return Err(std::io::Error::other(
                    "Modified key intercepted as a Mac shortcut",
                ));
            }
            count += 1;
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn foreground_shortcuts_require_left_option_and_a_fresh_number() {
        assert_eq!(verify().unwrap(), 30);
        for digit in 0..=u8::MAX {
            let mut chord = Shortcuts::default();
            assert!(chord.update([0xa5, digit].into_iter()).is_none());
            let mut chord = Shortcuts::default();
            assert_eq!(
                chord.update([OPTION, digit].into_iter()).is_some(),
                NUMBERS.contains(&digit)
            );
        }
    }

    #[test]
    fn can_issue_a_second_command_without_lifting_option() {
        let mut state = Shortcuts::default();
        assert_eq!(
            state.update([OPTION, b'2'].into_iter()),
            Some(Command::Pointer)
        );
        assert_eq!(state.update([OPTION].into_iter()), None);
        assert_eq!(
            state.update([OPTION, b'0'].into_iter()),
            Some(Command::Settings)
        );
        assert!(!state.consumed(b'2'));
        assert_eq!(state.update([OPTION, b'9', b'0'].into_iter()), None);
        assert_eq!(state.update([OPTION, b'9'].into_iter()), None);
    }
}
