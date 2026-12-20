//! macOS memory pressure sent over the launcher's private pipe. A versioned
//! header distinguishes the combined input from old controller-only frames.
//! No addresses, working set sizes, or system identifiers cross this pipe.
use crate::apple_pad::{Frame, SIZE, Stream};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Level {
    #[default]
    Normal = 0,
    Warning = 1,
    Critical = 2,
}

impl Level {
    pub fn decode(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Normal),
            1 => Some(Self::Warning),
            2 => Some(Self::Critical),
            _ => None,
        }
    }

    /// Dispatch can coalesce notifications. Prefer the more urgent one.
    pub fn from_dispatch(flags: usize) -> Self {
        if flags & 4 != 0 {
            Self::Critical
        } else if flags & 2 != 0 {
            Self::Warning
        } else {
            Self::Normal
        }
    }

    pub fn pressed(self) -> bool {
        self != Self::Normal
    }

    pub fn critical(self) -> bool {
        self == Self::Critical
    }
}

/// Long enough for several 200 ms heartbeats. Expire missed alerts even if
/// Wine delays delivery, the launcher is suspended or its clock changes.
pub const EXPIRY_MS: u64 = 2_000;
pub const CHECKS: [Level; 8] = [
    Level::Normal,
    Level::Warning,
    Level::Critical,
    Level::Normal,
    Level::Critical,
    Level::Warning,
    Level::Critical,
    Level::Normal,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Update {
    pub frame: Frame,
    pub level: Level,
}

fn header(kind: Stream) -> &'static [u8; 7] {
    match kind {
        Stream::Live => b"CWMAC01",
        Stream::Check => b"CWMCK01",
    }
}

impl Update {
    pub fn encode(self, kind: Stream) -> [u8; SIZE] {
        let mut bytes = self.frame.encode(kind);
        bytes[..7].copy_from_slice(header(kind));
        bytes[7] = self.level as u8;
        bytes
    }

    pub fn decode(mut bytes: [u8; SIZE], kind: Stream) -> Option<Self> {
        if &bytes[..7] != header(kind) {
            return None;
        }
        let level = Level::decode(bytes[7])?;
        bytes[..8].copy_from_slice(kind.header());
        Some(Self {
            frame: Frame::decode(&bytes, kind)?,
            level,
        })
    }

    pub fn current(self, now: u64) -> Level {
        if self.frame.millis.abs_diff(now) <= EXPIRY_MS {
            self.level
        } else {
            Level::Normal
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_protocol_input_and_age_independently() {
        for (i, level) in CHECKS.into_iter().enumerate() {
            let mut frame = Frame::check(i as u64);
            frame.millis = 8000;
            let original = Update { frame, level };
            for stream in [Stream::Live, Stream::Check] {
                let bytes = original.encode(stream);
                let other = if stream == Stream::Live {
                    Stream::Check
                } else {
                    Stream::Live
                };
                assert_eq!(Update::decode(bytes, stream), Some(original));
                assert_eq!(Update::decode(bytes, other), None);
                assert_eq!(Update::decode(frame.encode(stream), stream), None);
                assert_eq!(Frame::decode(&bytes, stream), None);
                for offset in [0, 7, 8, 25, 95] {
                    let mut bad = bytes;
                    bad[offset] ^= 0x80;
                    assert!(Update::decode(bad, stream).is_none());
                }
            }
            assert_eq!(original.current(8000 + EXPIRY_MS), level);
            assert_eq!(original.current(8001 + EXPIRY_MS), Level::Normal);
            assert_eq!(original.current(7999 - EXPIRY_MS), Level::Normal);
            assert_eq!(original.current(u64::MAX), Level::Normal);
        }
    }

    #[test]
    fn dispatch_levels_and_coalescing() {
        use Level::*;
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 6, 7, 8].map(Level::from_dispatch),
            [
                Normal, Normal, Warning, Warning, Critical, Critical, Critical, Critical, Normal
            ]
        );
        assert_eq!(
            CHECKS.map(Level::pressed),
            [false, true, true, false, true, true, true, false]
        );
        assert_eq!(
            CHECKS.map(Level::critical),
            [false, false, true, false, true, false, true, false]
        );
    }
}
