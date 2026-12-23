//! Latest Apple gamepad readings carried on the Wine child's private
//! stdin pipe. Fixed-width little-endian packets, no pointers or device
//! identifiers. Never accept diagnostic packets during play.
use std::time::{SystemTime, UNIX_EPOCH};

pub const SLOTS: usize = 4;
pub const SIZE: usize = 96;
pub const CHECKS: u64 = 32;
pub const AGE_MS: u64 = 350;
const BUTTONS: u16 = 0xf3ff;

pub type Pads = [Option<Pad>; SLOTS];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    pub buttons: u16,
    pub triggers: [u8; 2],
    /// Left x, left y, right x and right y. Up is positive.
    pub axes: [i16; 4],
}

/// Map the positions of the extended profile to the standard XInput
/// bits. These include both stick clicks and exclude the system button.
impl Pad {
    /// The host's initial activity threshold, before guest calibration.
    /// The Windows reader scales triggers by 255 and sticks by 32767.
    pub fn active(&self) -> bool {
        self.buttons != 0
            || self.triggers.iter().any(|&v| v >= 64)
            || self.axes.iter().any(|v| v.unsigned_abs() >= 8192)
    }

    pub fn extended(buttons: [bool; 14], triggers: [f32; 2], axes: [f32; 4]) -> Self {
        let buttons = buttons
            .into_iter()
            .zip([
                1u16, 2, 4, 8, 16, 32, 64, 128, 256, 512, 4096, 8192, 16384, 32768,
            ])
            .fold(0, |mask, (down, bit)| if down { mask | bit } else { mask });
        let triggers = triggers.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        let axes = axes.map(|v| {
            let scale = if v < 0.0 { 32768.0 } else { 32767.0 };
            (v.clamp(-1.0, 1.0) * scale).round() as i16
        });
        Self {
            buttons,
            triggers,
            axes,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Live,
    Check,
}

impl Stream {
    pub(crate) fn header(self) -> &'static [u8; 8] {
        match self {
            Self::Live => b"CWPAD001",
            Self::Check => b"CWCHK001",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub sequence: u64,
    pub millis: u64,
    pub pads: Pads,
}

pub fn millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl Frame {
    pub fn live(sequence: u64, pads: Pads) -> Self {
        Self {
            sequence,
            millis: millis(),
            pads,
        }
    }

    pub fn fresh(&self, now: u64) -> bool {
        self.millis.abs_diff(now) <= AGE_MS
    }

    pub fn encode(&self, stream: Stream) -> [u8; SIZE] {
        let mut bytes = [0; SIZE];
        bytes[..8].copy_from_slice(stream.header());
        bytes[8..16].copy_from_slice(&self.sequence.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.millis.to_le_bytes());
        for (slot, pad) in bytes[24..88].chunks_exact_mut(16).zip(self.pads) {
            if let Some(pad) = pad {
                slot[0] = 1;
                slot[2..4].copy_from_slice(&pad.buttons.to_le_bytes());
                slot[4..6].copy_from_slice(&pad.triggers);
                for (dst, v) in slot[6..14].chunks_exact_mut(2).zip(pad.axes) {
                    dst.copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        bytes[88..].copy_from_slice(&self.sequence.to_le_bytes());
        bytes
    }

    pub fn decode(bytes: &[u8; SIZE], stream: Stream) -> Option<Self> {
        if &bytes[..8] != stream.header() || bytes[8..16] != bytes[88..] {
            return None;
        }
        let sequence = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
        let millis = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
        let mut pads = [None; SLOTS];
        for (src, dst) in bytes[24..88].chunks_exact(16).zip(&mut pads) {
            if src == [0; 16] {
                continue;
            }
            let buttons = u16::from_le_bytes([src[2], src[3]]);
            if src[..2] != [1, 0] || src[14..] != [0, 0] || buttons & !BUTTONS != 0 {
                return None;
            }
            *dst = Some(Pad {
                buttons,
                triggers: [src[4], src[5]],
                axes: std::array::from_fn(|i| i16::from_le_bytes([src[6 + 2 * i], src[7 + 2 * i]])),
            });
        }
        Some(Self {
            sequence,
            millis,
            pads,
        })
    }

    /// Exercise connection, reordering, full scale, opposing axes and
    /// independent buttons on all four slots. No physical input is read.
    pub fn check(sequence: u64) -> Self {
        let pads = std::array::from_fn(|slot| {
            let n = sequence as usize + slot;
            (!n.is_multiple_of(4)).then(|| {
                Pad::extended(
                    std::array::from_fn(|i| (i + n).is_multiple_of(3)),
                    [(n % 5) as f32 / 4.0, (n % 3) as f32 / 2.0],
                    [-1.0, 1.0, (n % 9) as f32 / 4.0 - 1.0, -(n as f32 / 36.0)],
                )
            })
        });
        Self {
            sequence,
            millis: 0,
            pads,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_and_triggers_clamp_and_round() {
        let sample = Pad::extended([true; 14], [0.5, 1.1], [-3.0, -0.5, 0.5, 1.0]);
        assert_eq!(
            sample,
            Pad {
                buttons: 0xf3ff,
                triggers: [128, 255],
                axes: [-32768, -16384, 16384, 32767]
            }
        );
        assert_eq!(
            Pad::extended([false; 14], [-1.0, f32::NAN], [f32::NAN; 4]),
            Pad::default()
        );
    }

    #[test]
    fn frames_have_a_strict_version_and_stream_kind() {
        for n in 0..CHECKS {
            let frame = Frame::check(n);
            let bytes = frame.encode(Stream::Check);
            assert_eq!(Frame::decode(&bytes, Stream::Check), Some(frame));
            assert_eq!(Frame::decode(&bytes, Stream::Live), None);
        }
        let mut frame = Frame::check(0);
        frame.millis = 8000;
        assert!(frame.fresh(8000 + AGE_MS));
        assert!(!frame.fresh(8001 + AGE_MS));
        assert!(!frame.fresh(7999 - AGE_MS));
        let bytes = frame.encode(Stream::Live);
        assert_eq!(Frame::decode(&bytes, Stream::Live), Some(frame));
        for (index, bits) in [(0, 1), (9, 1), (27, 1), (40, 4), (43, 4), (55, 2), (95, 1)] {
            let mut bad = bytes;
            bad[index] ^= bits;
            assert_eq!(Frame::decode(&bad, Stream::Live), None, "byte {index}");
        }
    }
}
