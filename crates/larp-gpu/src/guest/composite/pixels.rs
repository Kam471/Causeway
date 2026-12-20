//! Independent CPU reference for the present planes. Each source row is
//! an exact multiple of the required 256-byte D3D12 pitch.

pub(super) const WIDTH: usize = 64;
pub(super) const HEIGHT: usize = 36;
pub(super) const WHITE: f32 = 200.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Case {
    Smaller,
    Centred,
    Hdr,
}

pub(super) const CASES: [Case; 3] = [Case::Smaller, Case::Centred, Case::Hdr];

impl Case {
    pub fn height(self) -> usize {
        if self == Self::Centred { 40 } else { HEIGHT }
    }

    pub fn scale(self) -> usize {
        if self == Self::Smaller { 3 } else { 1 }
    }

    fn scene(self, x: usize, y: usize) -> [u32; 3] {
        // Both axes vary. Even a vertical inversion changes the reference.
        let max = if self == Self::Hdr { 1023 } else { 255 };
        [
            (x * 13 + 41) as u32,
            (y * 23 + 34) as u32,
            (x + 9 * y + 77) as u32,
        ]
        .map(|c| c & max)
    }

    pub fn background(self) -> Vec<u32> {
        let bits = if self == Self::Hdr { 10 } else { 8 };
        (0..WIDTH * self.height())
            .map(|i| {
                let [r, g, b] = self.scene(i % WIDTH, i / WIDTH);
                r | (g << bits) | (b << (2 * bits)) | (u32::MAX << (3 * bits))
            })
            .collect()
    }

    pub fn overlay(self) -> Vec<u32> {
        let width = WIDTH * self.scale();
        (0..width * HEIGHT * self.scale())
            .map(|i| u32::from_le_bytes(ink(i % width, i / width)))
            .collect()
    }

    fn coverage(self, x: usize, y: usize, area: bool) -> [f64; 4] {
        let border = (self.height() - HEIGHT) / 2;
        if !(border..border + HEIGHT).contains(&y) {
            return [0.0; 4];
        }
        let scale = self.scale();
        let x = x * scale;
        let y = (y - border) * scale;
        if scale == 1 || !area {
            return ink(x + scale / 2, y + scale / 2).map(|c| f64::from(c) / 255.0);
        }
        // The output footprint covers exactly 3 by 3 complete source texels.
        let mut sum = [0u32; 4];
        for j in y..y + scale {
            for i in x..x + scale {
                for (dst, component) in sum.iter_mut().zip(ink(i, j)) {
                    *dst += u32::from(component);
                }
            }
        }
        sum.map(|c| f64::from(c) / (255.0 * (scale * scale) as f64))
    }

    fn expected(self, i: usize, area: bool, premult: bool) -> [u32; 4] {
        let (x, y) = (i % WIDTH, i / WIDTH);
        let background = self.scene(x, y);
        let [r, g, b, a] = self.coverage(x, y, area);
        let mut result = [0; 4];
        let (fg, max, alpha) = if self == Self::Hdr {
            let scale = if premult { a } else { 1.0 };
            let linear = [r, g, b].map(|c| (c / scale.max(1e-6)).min(1.0).powf(2.2));
            let pq = [
                [0.6274039, 0.3292830, 0.0433131],
                [0.0690973, 0.9195404, 0.0113623],
                [0.0163914, 0.0880133, 0.8955953],
            ]
            .map(|row| {
                let c: f64 = row.into_iter().zip(linear).map(|(k, v)| k * v).sum();
                let p = (c * f64::from(WHITE) / 10000.0).powf(2610.0 / 16384.0);
                let encoded = (3424.0 + 2413.0 * 32.0 * p) / (4096.0 + 2392.0 * 32.0 * p);
                scale * encoded.powf(2523.0 / 32.0)
            });
            (pq, 1023.0, 3)
        } else {
            ([r, g, b], 255.0, 255)
        };
        for n in 0..3 {
            let blended = fg[n] * max + f64::from(background[n]) * (1.0 - a);
            result[n] = blended.clamp(0.0, max).round() as u32;
        }
        result[3] = alpha;
        result
    }

    pub fn verify(self, output: &[u32], area: bool, premult: bool) -> Result<(), String> {
        if output.len() != WIDTH * self.height() {
            return Err("wrong composition size".into());
        }
        let (bits, tolerance) = if self == Self::Hdr { (10, 3) } else { (8, 1) };
        let mask = (1 << bits) - 1;
        for (i, &word) in output.iter().enumerate() {
            let rgba = [
                word & mask,
                (word >> bits) & mask,
                (word >> (2 * bits)) & mask,
                word >> (3 * bits),
            ];
            let expected = self.expected(i, area, premult);
            if rgba[3] != expected[3] || (0..3).any(|n| rgba[n].abs_diff(expected[n]) > tolerance) {
                return Err(format!(
                    "{self:?} at ({}, {}), got {rgba:?}, expected {expected:?}",
                    i % WIDTH,
                    i / WIDTH
                ));
            }
        }
        Ok(())
    }
}

fn ink(x: usize, y: usize) -> [u8; 4] {
    // Transparent gaps, thin coloured lines and partial coverage.
    match (x + 3 * y) % 11 {
        0 | 1 => [161, 222, 33, 255],
        3 | 5 | 7 => [18, 46, 102, 128],
        8 => [26, 12, 39, 64],
        _ => [0; 4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_channel_and_case_is_checked_including_the_centre_and_the_edges() {
        for case in CASES {
            let pixels = WIDTH * case.height();
            assert_eq!(case.background().len(), pixels);
            assert_eq!(case.overlay().len(), WIDTH * HEIGHT * case.scale().pow(2));
            let bits = if case == Case::Hdr { 10 } else { 8 };
            let mut output = (0..pixels)
                .map(|i| {
                    let [r, g, b, a] = case.expected(i, true, true);
                    r | g << bits | b << (2 * bits) | a << (3 * bits)
                })
                .collect::<Vec<_>>();
            case.verify(&output, true, true).unwrap();
            assert!(case.verify(&output[..pixels - 1], true, true).is_err());
            for i in [0, pixels / 2, pixels - 1] {
                for c in 0..4 {
                    let diff = if c == 3 { 1 << 31 } else { 16 << (bits * c) };
                    output[i] ^= diff;
                    assert!(case.verify(&output, true, true).is_err());
                    output[i] ^= diff;
                }
            }
            assert!(case.verify(&case.background(), true, true).is_err());
            if case == Case::Smaller {
                assert!(case.verify(&output, false, true).is_err());
            }
            if case == Case::Hdr {
                assert!(case.verify(&output, true, false).is_err());
            }
            if case == Case::Centred {
                for y in [0, 1, 38, 39] {
                    let i = WIDTH * y;
                    assert_eq!(output[i..i + WIDTH], case.background()[i..i + WIDTH]);
                }
            }
        }
    }
}
