//! The return path for optional Apple controller motors. No device name,
//! controller identity, input data, or network address crosses this pipe.
//! A reply names the input sequence it belongs to, so the host can discard
//! a late request instead of driving a newly connected controller.
use crate::apple_pad::{CHECKS, Stream};

pub const SIZE: usize = 24;
pub const PREFIX: &str = "Causeway feedback-";
pub const PIPE: &str = "motors";
pub const SCOPE: &str = "CAUSEWAY_PAD_REPLY";

pub fn valid_scope(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn header(kind: Stream) -> &'static [u8; 8] {
    match kind {
        Stream::Live => b"CWRMB001",
        Stream::Check => b"CWRCK001",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pulse {
    pub sequence: u64,
    /// Left (low frequency), right (high frequency).
    pub levels: [u16; 2],
}

impl Pulse {
    pub fn encode(self, kind: Stream) -> [u8; SIZE] {
        let mut bytes = [0; SIZE];
        bytes[..8].copy_from_slice(header(kind));
        bytes[8..16].copy_from_slice(&self.sequence.to_le_bytes());
        for (out, value) in bytes[16..20].chunks_exact_mut(2).zip(self.levels) {
            out.copy_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    pub fn decode(bytes: &[u8; SIZE], kind: Stream) -> Option<Self> {
        if &bytes[..8] != header(kind) || bytes[20..] != [0; 4] {
            return None;
        }
        Some(Self {
            sequence: u64::from_le_bytes(bytes[8..16].try_into().ok()?),
            levels: [
                u16::from_le_bytes(bytes[16..18].try_into().ok()?),
                u16::from_le_bytes(bytes[18..20].try_into().ok()?),
            ],
        })
    }

    /// Only for a launcher-owned diagnostic pipe. Never sent to a motor.
    pub fn check(sequence: u64) -> Self {
        let n = sequence as u16;
        let levels = if sequence == CHECKS - 1 {
            [0, 0]
        } else {
            [n.wrapping_mul(2003), !n.wrapping_mul(2053)]
        };
        Self { sequence, levels }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_private_session_basename_can_select_the_return_pipe() {
        let good = "0123ABCDabcd5678";
        assert!(valid_scope(&format!("{PREFIX}{good}")));
        for tail in [
            "",
            ".",
            "..",
            "A00000/000000000",
            "A00000:000000000",
            "A00000\\000000000",
            "00000000000000000",
        ] {
            assert!(!valid_scope(&format!("{PREFIX}{tail}")));
        }
        assert!(!valid_scope(good));
    }

    #[test]
    fn live_and_synthetic_feedback_are_disjoint_and_preserve_both_motors() {
        for i in 0..CHECKS {
            let pulse = Pulse::check(i);
            for (mode, other) in [(Stream::Live, Stream::Check), (Stream::Check, Stream::Live)] {
                let mut bytes = pulse.encode(mode);
                assert_eq!(Pulse::decode(&bytes, mode), Some(pulse));
                assert_eq!(Pulse::decode(&bytes, other), None);
                bytes[20] = 1;
                assert!(Pulse::decode(&bytes, mode).is_none());
            }
        }
        assert_eq!(Pulse::check(0).levels, [0, u16::MAX]);
        assert_eq!(Pulse::check(CHECKS - 1).levels, [0; 2]);
    }
}
