//! Static 48 kHz, mono float objects mixed into interleaved stereo.
//! No dynamic objects or HRTF. An untouched plane contributes silence.
use std::f32::consts::FRAC_1_SQRT_2 as HALF_POWER;

pub(super) use crate::pcm_buffer::FRAMES;
pub(super) type Block = [[f32; 2]; FRAMES];

struct Speaker {
    gains: [f32; 2],
    position: [i8; 3],
}

const fn speaker(gains: [f32; 2], x: i8, y: i8, z: i8) -> Speaker {
    Speaker {
        gains,
        position: [x, y, z],
    }
}

// Index i corresponds to AudioObjectType bit i + 1. Bit 0 is dynamic.
// Coordinates use the listener's right, up and back as positive axes.
const SPEAKERS: [Speaker; 17] = [
    speaker([1., 0.], -1, 0, -1),
    speaker([0., 1.], 1, 0, -1),
    speaker([HALF_POWER; 2], 0, 0, -1),
    speaker([0.5; 2], 0, 0, 0),
    speaker([HALF_POWER, 0.], -1, 0, 0),
    speaker([0., HALF_POWER], 1, 0, 0),
    speaker([HALF_POWER, 0.], -1, 0, 1),
    speaker([0., HALF_POWER], 1, 0, 1),
    speaker([0.5, 0.], -1, 1, -1),
    speaker([0., 0.5], 1, 1, -1),
    speaker([0.5, 0.], -1, 1, 1),
    speaker([0., 0.5], 1, 1, 1),
    speaker([0.5, 0.], -1, -1, -1),
    speaker([0., 0.5], 1, -1, -1),
    speaker([0.5, 0.], -1, -1, 1),
    speaker([0., 0.5], 1, -1, 1),
    speaker([0.5; 2], 0, 0, 1),
];
pub(super) const MASK: i32 = (2 << SPEAKERS.len()) - 2;

fn index(kind: i32) -> Option<usize> {
    (kind & MASK == kind && kind.count_ones() == 1).then(|| kind.trailing_zeros() as usize - 1)
}

pub(super) fn position(kind: i32) -> Option<[f32; 3]> {
    let p = SPEAKERS[index(kind)?].position.map(f32::from);
    let length = p.iter().map(|x| x * x).sum::<f32>().sqrt().max(1.);
    Some(p.map(|x| x / length))
}

struct Channel {
    generation: u64,
    live: bool,
    used: bool,
    volume: f32,
    end: Option<usize>,
    // Keep the address handed to GetBuffer stable across other activations.
    samples: Box<[f32; FRAMES]>,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            generation: 0,
            live: false,
            used: false,
            volume: 1.,
            end: None,
            samples: Box::new([0.; FRAMES]),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Voice {
    index: usize,
    generation: u64,
}

#[derive(Default)]
pub(super) struct Mixer {
    updating: bool,
    channels: [Channel; SPEAKERS.len()],
}

impl Mixer {
    pub fn activate(&mut self, kind: i32) -> Option<Voice> {
        let index = index(kind)?;
        let slot = &mut self.channels[index];
        if slot.live || slot.used {
            return None;
        }
        slot.generation = slot.generation.wrapping_add(1);
        slot.live = true;
        slot.volume = 1.;
        slot.end = None;
        Some(Voice {
            index,
            generation: slot.generation,
        })
    }

    fn channel(&mut self, voice: Voice) -> Option<&mut Channel> {
        let slot = &mut self.channels[voice.index];
        (slot.live && slot.generation == voice.generation).then_some(slot)
    }

    pub fn release(&mut self, voice: Voice) {
        if let Some(slot) = self.channel(voice) {
            slot.live = false;
        }
    }

    pub fn active(&mut self, voice: Voice) -> bool {
        self.channel(voice).is_some()
    }

    pub fn volume(&mut self, voice: Voice, gain: f32) -> Option<()> {
        if !(0.0..=1.0).contains(&gain) {
            return None;
        }
        self.channel(voice)?.volume = gain;
        Some(())
    }

    pub fn trim(&mut self, voice: Voice, frames: usize) -> Option<()> {
        if !self.updating || frames > FRAMES {
            return None;
        }
        self.channel(voice)?.end = Some(frames);
        Some(())
    }

    pub fn updating(&self) -> bool {
        self.updating
    }

    pub fn begin(&mut self) -> Option<()> {
        if self.updating {
            return None;
        }
        self.updating = true;
        Some(())
    }

    pub fn buffer(&mut self, voice: Voice) -> Option<&mut [f32; FRAMES]> {
        if !self.updating {
            return None;
        }
        let slot = self.channel(voice)?;
        if !slot.used {
            slot.samples.fill(0.);
            slot.used = true;
        }
        Some(&mut slot.samples)
    }

    pub fn finish(&mut self) -> Option<Block> {
        if !std::mem::take(&mut self.updating) {
            return None;
        }
        let mut stereo = [[0.; 2]; FRAMES];
        for (slot, speaker) in self.channels.iter_mut().zip(SPEAKERS) {
            let frames = slot.end.take().map_or(FRAMES, |n| {
                slot.live = false;
                n
            });
            if !std::mem::take(&mut slot.used) {
                continue;
            }
            let [l, r] = speaker.gains.map(|g| g * slot.volume);
            for (out, &sample) in stereo.iter_mut().zip(&slot.samples[..frames]) {
                if sample.is_finite() {
                    let value = sample.clamp(-1., 1.);
                    out[0] += l * value;
                    out[1] += r * value;
                }
            }
        }
        for frame in &mut stereo {
            *frame = frame.map(|v| v.clamp(-1., 1.));
        }
        Some(stereo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_advertised_channel_has_a_position_and_exactly_one_plane() {
        let mut m = Mixer::default();
        for invalid in [0, 1, 3, 6, 1 << 18, -1, i32::MIN] {
            assert!(position(invalid).is_none());
            assert!(m.activate(invalid).is_none());
        }
        for i in 1..=17 {
            let kind = 1 << i;
            let p = position(kind).unwrap();
            let power = p.iter().map(|v| v * v).sum::<f32>();
            assert!((power - if i == 4 { 0. } else { 1. }).abs() < 0.00001);
            let voice = m.activate(kind).unwrap();
            assert!(m.active(voice));
            assert!(m.activate(kind).is_none());
        }
        assert_eq!(MASK.count_ones(), 17);
    }

    #[test]
    fn stereo_order_volume_surround_clipping_and_silence() {
        let mut m = Mixer::default();
        let [left, right, center, side] = [2, 4, 8, 64].map(|mask| m.activate(mask).unwrap());
        assert!(m.buffer(left).is_none());
        assert!(m.finish().is_none());
        m.begin().unwrap();
        assert!(m.begin().is_none());
        m.buffer(left).unwrap()[..4].copy_from_slice(&[0.5, 1., f32::NAN, -1.]);
        m.buffer(right).unwrap()[..4].copy_from_slice(&[-1., 1., f32::INFINITY, -0.5]);
        m.buffer(center).unwrap()[1] = 1.;
        m.buffer(side).unwrap()[2] = -0.5;
        m.volume(right, 0.5).unwrap();
        for invalid in [-1., 1.1, f32::NAN] {
            assert!(m.volume(right, invalid).is_none());
        }
        let block = m.finish().unwrap();
        assert_eq!(block[0], [0.5, -0.5]);
        assert_eq!(block[1], [1., 1.]);
        assert_eq!(block[2], [0., -0.5 * HALF_POWER]);
        assert_eq!(block[3], [-1., -0.25]);
        m.begin().unwrap();
        assert_eq!(m.buffer(right).unwrap()[0], 0.);
        assert_eq!(m.finish().unwrap(), [[0.; 2]; FRAMES]);
    }

    #[test]
    fn trim_and_release_cannot_reuse_an_outstanding_buffer() {
        let mut m = Mixer::default();
        let a = m.activate(2).unwrap();
        let b = m.activate(4).unwrap();
        m.begin().unwrap();
        m.buffer(a).unwrap().fill(0.25);
        m.buffer(b).unwrap().fill(-0.75);
        m.release(b);
        assert!(m.activate(4).is_none());
        assert!(m.trim(a, FRAMES + 1).is_none());
        m.trim(a, 1).unwrap();
        let block = m.finish().unwrap();
        assert_eq!(block[0], [0.25, -0.75]);
        assert_eq!(block[1], [0., -0.75]);
        assert!(!m.active(a));
        let c = m.activate(2).unwrap();
        m.release(a);
        assert!(m.active(c));
        m.begin().unwrap();
        assert!(m.buffer(a).is_none());
        m.finish().unwrap();
    }
}
