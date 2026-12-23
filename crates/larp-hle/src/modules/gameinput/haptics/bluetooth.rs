//! Wireless DualSense actuator output. Adapted from Kradnah's VODKA
//! #3878 (4f582bae, GPL-3.0-or-later). The report format is credited to
//! egormanga (SAxense) and Three-Dola (RenHDrum).
//! <https://github.com/trzz1214/RenHDrum/blob/main/docs/research/05-dualsense-audio-haptics.md>
//!
//! Causeway sends audio from its existing output thread, beside the motor
//! writes. SDL can keep reading the controller. Each report carries 32
//! stereo frames at 3 kHz from 512 frames of the 48 kHz pad mix.
//! No speaker, microphone or system audio device is opened here.

#![cfg_attr(not(windows), allow(dead_code))]

use std::time::{Duration, Instant};

/// HID output report id and size (with the id, without the HID header byte).
const REPORT_ID: u8 = 0x32;
pub(in super::super) const REPORT_SIZE: usize = 142;
/// Stereo frames per report at 3 kHz.
const FRAMES: usize = 32;
/// 48 kHz frames averaged into one 3 kHz frame.
const DECIMATION: usize = 16;
/// 48 kHz frames each report consumes.
const BLOCK: usize = FRAMES * DECIMATION;
/// 32 frames at 3 kHz.
const PERIOD: Duration = Duration::from_nanos(1_000_000_000 * FRAMES as u64 / 3000);
/// Default packet 0x11 byte 9: the pad's buffer target (`LARP_DS_BT_BUFFER_MS`,
/// lowered from SAxense's 0xFF ~200 ms target to 64 to cut wireless haptic lag).
const DEFAULT_BUFFER_LENGTH: u8 = 64;
const MIN_BUFFER_LENGTH: u8 = 8;
const MAX_BUFFER_LENGTH: u8 = 255;

/// Parses `LARP_DS_BT_BUFFER_MS` (default `64`, clamped `8..=255`).
fn parse_buffer_length(raw: Option<&str>) -> u8 {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => DEFAULT_BUFFER_LENGTH,
        Some(s) => match s.parse::<u32>() {
            Ok(v) => v.clamp(u32::from(MIN_BUFFER_LENGTH), u32::from(MAX_BUFFER_LENGTH)) as u8,
            Err(_) => DEFAULT_BUFFER_LENGTH,
        },
    }
}

/// Cached Bluetooth haptics buffer target (`LARP_DS_BT_BUFFER_MS`, default `64`,
/// clamped `8..=255`).
pub(in super::super) fn buffer_length() -> u8 {
    static LEN: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *LEN.get_or_init(|| {
        parse_buffer_length(std::env::var("LARP_DS_BT_BUFFER_MS").ok().as_deref())
    })
}
/// Consecutive silent reports sent after the last signal (about 2 s), so the
/// actuators come to rest, before the reader stops writing them.
const IDLE_REPORTS: u32 = 188;
/// How far behind schedule the writer may fall before it skips ahead rather
/// than sending a burst of late reports.
const MAX_LAG: Duration = Duration::from_nanos(PERIOD.as_nanos() as u64 / 2);

const PCM_OFFSET: usize = 13;
const CRC_OFFSET: usize = REPORT_SIZE - 4;

/// CRC-32 (IEEE) of a Sony Bluetooth output report, seeded with the `0xA2`
/// HID output header byte the report is sent behind.
fn crc32(data: &[u8]) -> u32 {
    super::super::playstation::crc32(&[&[0xA2], data])
}

/// One 3 kHz signed 8-bit sample from a 48 kHz block, after gain.
fn sample(block: &[[f32; 2]], side: usize, gain: f32, level: f32) -> i8 {
    let sum: f32 = block
        .iter()
        .map(|f| (f[side] * gain).clamp(-1.0, 1.0))
        .sum();
    // Zero-pad the tail so a partial group cannot amplify one sample.
    let mean = sum / DECIMATION as f32;
    (mean * level * 127.0).round().clamp(-128.0, 127.0) as i8
}

/// Builds report `0x32` from 48 kHz frames using [`buffer_length`].
#[cfg_attr(not(test), allow(dead_code))]
fn build(
    seq: u8,
    counter: u8,
    frames: &[[f32; 2]],
    gain: f32,
    level: f32,
    out: &mut [u8; REPORT_SIZE],
) -> bool {
    build_with_buffer(seq, counter, frames, gain, level, buffer_length(), None, out)
}

/// Builds report `0x32` from 48 kHz frames with an explicit buffer target and
/// optional 3 kHz synthesized rumble tones (`LARP_DS_RUMBLE_SYNTH=1`). `frames`
/// holds at most [`BLOCK`] frames; missing ones are silence. Returns whether
/// any sample is nonzero.
#[allow(clippy::too_many_arguments)]
fn build_with_buffer(
    seq: u8,
    counter: u8,
    frames: &[[f32; 2]],
    gain: f32,
    level: f32,
    buf_len: u8,
    synth_tones: Option<(&mut super::synth::Tones, f32, f32)>,
    out: &mut [u8; REPORT_SIZE],
) -> bool {
    out.fill(0);
    out[0] = REPORT_ID;
    out[1] = (seq & 0x0F) << 4;
    out[2] = 0x11 | 0x80; // packet 0x11, sized
    out[3] = 7;
    out[4] = 0xFE; // microphone session closed
    out[9] = buf_len;
    out[10] = counter;
    out[11] = 0x12 | 0x80; // packet 0x12, sized
    out[12] = (FRAMES * 2) as u8;
    let mut signal = false;
    let mut synth = synth_tones;
    let mut chunks = frames.chunks(DECIMATION);
    for i in 0..FRAMES {
        let block = chunks.next().unwrap_or(&[]);
        if let Some((tones, low, high)) = synth.as_mut() {
            let game = [
                block.iter().map(|f| (f[0] * gain).clamp(-1.0, 1.0)).sum::<f32>()
                    / DECIMATION as f32,
                block.iter().map(|f| (f[1] * gain).clamp(-1.0, 1.0)).sum::<f32>()
                    / DECIMATION as f32,
            ];
            let mixed = tones.mix_sample(game, *low, *high);
            for (side, val) in mixed.into_iter().enumerate() {
                let s = (val * level * 127.0).round().clamp(-128.0, 127.0) as i8;
                out[PCM_OFFSET + i * 2 + side] = s as u8;
                signal |= s != 0;
            }
        } else {
            for side in 0..2 {
                let s = sample(block, side, gain, level);
                out[PCM_OFFSET + i * 2 + side] = s as u8;
                signal |= s != 0;
            }
        }
    }
    let crc = crc32(&out[..CRC_OFFSET]);
    out[CRC_OFFSET..].copy_from_slice(&crc.to_le_bytes());
    signal
}

/// Per-pad state of the Bluetooth haptics stream, kept by its reader.
pub(in super::super) struct BtHaptics {
    seq: u8,
    counter: u8,
    next: Option<Instant>,
    idle: u32,
    frames: Box<[[f32; 2]; BLOCK]>,
    tones: super::synth::Tones,
}

impl Default for BtHaptics {
    fn default() -> Self {
        Self {
            seq: 0,
            counter: 0,
            next: None,
            idle: IDLE_REPORTS,
            frames: Box::new([[0.0; 2]; BLOCK]),
            tones: super::synth::Tones::new(),
        }
    }
}

impl BtHaptics {
    /// Wake at the next audio deadline, but check motor changes at least
    /// as often as the original thread. Do not catch up in a tight loop.
    pub(in super::super) fn wait(&self, now: Instant, maximum: Duration) -> Duration {
        self.next.map_or(maximum, |deadline| {
            deadline.saturating_duration_since(now).min(maximum)
        })
    }

    /// A final silent packet on handoff or shutdown, only if the controller
    /// was just playing an effect. A sleeping controller needs no wakeup.
    pub(in super::super) fn silence(&mut self, out: &mut [u8; REPORT_SIZE]) -> bool {
        if self.idle != 0 {
            return false;
        }
        self.idle = IDLE_REPORTS;
        build(self.seq, self.counter, &[], 1.0, 1.0, out);
        self.seq = (self.seq + 1) & 0x0F;
        self.counter = self.counter.wrapping_add(1);
        true
    }

    /// When a report is due at `now`, fills `out` from `take` (which writes
    /// up to [`BLOCK`] frames and returns how many, with the gain to apply,
    /// or `None` while haptics are off) and returns `true` if it should be
    /// written. Silence keeps being sent for about 2 s after the last
    /// signal, then nothing until the next one.
    pub(in super::super) fn poll(
        &mut self,
        now: Instant,
        out: &mut [u8; REPORT_SIZE],
        take: impl FnOnce(&mut [[f32; 2]]) -> Option<(usize, f32)>,
    ) -> bool {
        let due = *self.next.get_or_insert(now);
        if now < due {
            return false;
        }
        self.next = Some(if now - due > MAX_LAG {
            now + PERIOD
        } else {
            due + PERIOD
        });
        let taken = take(&mut self.frames[..]);
        let (got, gain) = taken.unwrap_or((0, 0.0));
        let got = got.min(BLOCK);
        let synth_on = taken.is_some()
            && super::synth::enabled()
            && super::super::rumble_enabled();
        let (synth_low, synth_high) = if synth_on {
            super::rumble_levels_for_synth()
        } else {
            (0.0, 0.0)
        };
        let synth_active = synth_low > 0.0 || synth_high > 0.0;
        if got == 0 && !synth_active && self.idle >= IDLE_REPORTS {
            return false;
        }
        let level = super::super::pad_tune::vibration();
        let synth_arg = if synth_on {
            Some((&mut self.tones, synth_low, synth_high))
        } else {
            None
        };
        let signal = build_with_buffer(
            self.seq,
            self.counter,
            &self.frames[..got],
            gain,
            level,
            buffer_length(),
            synth_arg,
            out,
        );
        if signal {
            self.idle = 0;
        } else if self.idle >= IDLE_REPORTS {
            return false;
        } else {
            self.idle += 1;
        }
        self.seq = (self.seq + 1) & 0x0F;
        self.counter = self.counter.wrapping_add(1);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_report_has_the_known_layout_and_crc() {
        let mut out = [0u8; REPORT_SIZE];
        assert!(!build_with_buffer(0, 0, &[], 1.0, 1.0, 0xFF, None, &mut out));
        assert_eq!(
            &out[..13],
            &[0x32, 0, 0x91, 7, 0xFE, 0, 0, 0, 0, 0xFF, 0, 0x92, 64]
        );
        assert!(out[13..CRC_OFFSET].iter().all(|&b| b == 0));
        // Same value as RenHDrum's `test_silent_report_matches_known_crc`.
        assert_eq!(
            u32::from_le_bytes(out[CRC_OFFSET..].try_into().unwrap()),
            0x26E2_0C96
        );
    }

    #[test]
    fn buffer_length_defaults_to_64_and_clamps_to_8_through_255() {
        assert_eq!(parse_buffer_length(None), 64);
        assert_eq!(parse_buffer_length(Some("")), 64);
        assert_eq!(parse_buffer_length(Some("invalid")), 64);
        assert_eq!(parse_buffer_length(Some("-5")), 64);
        assert_eq!(parse_buffer_length(Some("0")), 8);
        assert_eq!(parse_buffer_length(Some("7")), 8);
        assert_eq!(parse_buffer_length(Some("8")), 8);
        assert_eq!(parse_buffer_length(Some(" 32 ")), 32);
        assert_eq!(parse_buffer_length(Some("64")), 64);
        assert_eq!(parse_buffer_length(Some("255")), 255);
        assert_eq!(parse_buffer_length(Some("999")), 255);

        let mut out = [0u8; REPORT_SIZE];
        build(0, 0, &[], 1.0, 1.0, &mut out);
        assert_eq!(out[9], buffer_length());
    }

    #[test]
    fn pcm_is_the_block_mean_with_gain_and_clamped() {
        let mut frames = [[0.0f32; 2]; BLOCK];
        for (i, f) in frames.iter_mut().enumerate() {
            *f = [if i < DECIMATION { 0.5 } else { 0.0 }, -2.0];
        }
        let mut out = [0u8; REPORT_SIZE];
        assert!(build(3, 9, &frames, 1.5, 1.0, &mut out));
        assert_eq!(out[1], 3 << 4);
        assert_eq!(out[10], 9);
        assert_eq!(out[PCM_OFFSET] as i8, (0.75f32 * 127.0).round() as i8);
        assert_eq!(out[PCM_OFFSET + 1] as i8, -127);
        assert_eq!(out[PCM_OFFSET + 2] as i8, 0);
        let crc = crc32(&out[..CRC_OFFSET]);
        assert_eq!(&out[CRC_OFFSET..], &crc.to_le_bytes());
    }

    #[test]
    fn wireless_level_is_applied_after_clipping_before_rounding() {
        let frames = [[-4.0, 2.0]; DECIMATION];
        let mut out = [0u8; REPORT_SIZE];
        assert!(build(1, 2, &frames, 8.0, 0.5, &mut out));
        assert_eq!(out[PCM_OFFSET] as i8, -64);
        assert_eq!(out[PCM_OFFSET + 1] as i8, 64);
        assert!(!build(1, 2, &frames, 8.0, 0.0, &mut out));
        assert_eq!(&out[CRC_OFFSET..], &crc32(&out[..CRC_OFFSET]).to_le_bytes());
    }

    #[test]
    fn reports_are_paced_counted_and_stop_after_silence() {
        let start = Instant::now();
        let mut bt = BtHaptics::default();
        let mut out = [0u8; REPORT_SIZE];
        // Idle from the start: nothing is sent, though the clock advances.
        assert!(!bt.poll(start, &mut out, |_| Some((0, 1.0))));
        // A signal: sent, and not again before the period has passed.
        let loud = |f: &mut [[f32; 2]]| {
            f.fill([0.5, 0.5]);
            Some((f.len(), 1.0))
        };
        let t = start + PERIOD;
        assert!(bt.poll(t, &mut out, loud));
        assert_eq!(out[1], 0);
        assert!(!bt.poll(t + PERIOD / 2, &mut out, loud));
        let mut t = t + PERIOD;
        assert!(bt.poll(t, &mut out, loud));
        assert_eq!((out[1], out[10]), (1 << 4, 1));
        // Silence keeps going out for IDLE_REPORTS reports, then stops.
        for _ in 0..IDLE_REPORTS {
            t += PERIOD;
            assert!(bt.poll(t, &mut out, |_| None));
        }
        t += PERIOD;
        assert!(!bt.poll(t, &mut out, |_| None));
    }

    #[test]
    fn clocks_wrap_and_partial_samples_are_padded_with_silence() {
        let mut bt = BtHaptics {
            seq: 15,
            counter: 255,
            ..Default::default()
        };
        let mut out = [0u8; REPORT_SIZE];
        let start = Instant::now();
        assert!(!bt.silence(&mut out));
        assert!(bt.poll(start, &mut out, |f| {
            f[0] = [1.0, -1.0];
            Some((1, 1.0))
        }));
        assert_eq!((out[1], out[10]), (0xf0, 0xff));
        assert_eq!((out[13] as i8, out[14] as i8), (8, -8));
        assert!(out[15..CRC_OFFSET].iter().all(|&s| s == 0));
        assert_eq!(
            bt.wait(start, Duration::from_millis(5)),
            Duration::from_millis(5)
        );
        assert_eq!(
            bt.wait(start + PERIOD, Duration::from_millis(5)),
            Duration::ZERO
        );
        assert!(bt.silence(&mut out));
        assert_eq!((out[1], out[10]), (0, 0));
        assert!(out[13..CRC_OFFSET].iter().all(|&s| s == 0));
        assert!(!bt.silence(&mut out));
    }

    #[test]
    fn a_late_reader_skips_ahead_instead_of_bursting() {
        let start = Instant::now();
        let mut bt = BtHaptics::default();
        let mut out = [0u8; REPORT_SIZE];
        let loud = |f: &mut [[f32; 2]]| {
            f.fill([0.5, 0.5]);
            Some((f.len(), 1.0))
        };
        assert!(bt.poll(start, &mut out, loud));
        let late = start + Duration::from_millis(200);
        assert!(bt.poll(late, &mut out, loud));
        assert!(!bt.poll(late + Duration::from_millis(1), &mut out, loud));
        assert_eq!(bt.next, Some(late + PERIOD));
    }
}
