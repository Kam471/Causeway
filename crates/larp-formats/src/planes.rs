//! Independent CPU reference for the present planes. Each source row is
//! an exact multiple of the required 256-byte D3D12 pitch.

const WIDTH: usize = 64;
const HEIGHT: usize = 36;
pub const WHITE: f32 = 200.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Case {
    Smaller,
    Ultrawide,
    Centred,
    Hdr,
}

pub const CASES: [Case; 4] = [Case::Smaller, Case::Ultrawide, Case::Centred, Case::Hdr];

impl Case {
    pub fn width(self) -> usize {
        if self == Self::Ultrawide {
            2 * WIDTH
        } else {
            WIDTH
        }
    }

    pub fn height(self) -> usize {
        if self == Self::Centred { 40 } else { HEIGHT }
    }

    pub fn count(self) -> usize {
        self.width() * self.height()
    }

    pub fn overlay_size(self) -> [usize; 2] {
        match self {
            Self::Smaller => [3 * WIDTH, 3 * HEIGHT],
            // A 32:9 HUD at 1.5x the output in both dimensions.
            Self::Ultrawide => [3 * WIDTH, 3 * HEIGHT / 2],
            _ => [WIDTH, HEIGHT],
        }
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

    pub fn scene_size(self) -> [usize; 2] {
        if self == Self::Smaller {
            self.overlay_size()
        } else {
            [self.width(), self.height()]
        }
    }

    pub fn background(self) -> Vec<u32> {
        let bits = if self == Self::Hdr { 10 } else { 8 };
        let [width, height] = self.scene_size();
        (0..width * height)
            .map(|i| {
                let (x, y) = (i % width, i / width);
                let [r, g, b] = if self == Self::Smaller {
                    // Both layers shrink when presentation is capped. The
                    // centre of each 3x3 block is 8 levels above the mean
                    // and its eight neighbours are one below the mean.
                    let extra = if (x % 3, y % 3) == (1, 1) { 9 } else { 0 };
                    self.scene(x / 3, y / 3)
                        .map(|c| c.clamp(1, 247) - 1 + extra)
                } else {
                    self.scene(x, y)
                };
                r | (g << bits) | (b << (2 * bits)) | (u32::MAX << (3 * bits))
            })
            .collect()
    }

    fn ink(self, x: usize, y: usize) -> [u8; 4] {
        let rgba = ink(x, y);
        if self == Self::Ultrawide {
            // A fixed-point sampler can round each axis separately. At
            // 1.5x, multiples of 16 make both quarter-texel lerps exact,
            // including alpha. Keep the one-level tolerance for blending.
            rgba.map(|c| c & 0xf0)
        } else {
            rgba
        }
    }

    pub fn overlay(self) -> Vec<u32> {
        let [width, height] = self.overlay_size();
        (0..width * height)
            .map(|i| u32::from_le_bytes(self.ink(i % width, i / width)))
            .collect()
    }

    // Exact 1D weights, independent of either shader's sampling math.
    // At 3:2, an even pixel covers one source texel and half the next.
    // Sampling only its centre instead gives weights of 3/4 and 1/4.
    // For odd pixels the weights reverse.
    fn taps(self, p: usize, area: bool) -> (usize, &'static [u32]) {
        match self {
            Self::Smaller if area => (3 * p, &[1, 1, 1]),
            Self::Smaller => (3 * p + 1, &[1]),
            Self::Ultrawide => {
                let taps = match (area, p % 2) {
                    (true, 0) => &[2, 1],
                    (true, _) => &[1, 2],
                    (false, 0) => &[3, 1],
                    (false, _) => &[1, 3],
                };
                (3 * p / 2, taps)
            }
            _ => (p, &[1]),
        }
    }

    fn coverage(self, x: usize, y: usize, area: bool) -> [f64; 4] {
        let border = (self.height() - HEIGHT) / 2;
        if !(border..border + HEIGHT).contains(&y) {
            return [0.0; 4];
        }
        let (left, xs) = self.taps(x, area);
        let (top, ys) = self.taps(y - border, area);
        let mut sum = [0u32; 4];
        let mut total = 0;
        for (j, &vertical) in ys.iter().enumerate() {
            for (i, &horizontal) in xs.iter().enumerate() {
                let weight = horizontal * vertical;
                for (dst, component) in sum.iter_mut().zip(self.ink(left + i, top + j)) {
                    *dst += u32::from(component) * weight;
                }
                total += weight;
            }
        }
        sum.map(|c| f64::from(c) / (255.0 * f64::from(total)))
    }

    fn expected(self, i: usize, area: bool, premult: bool) -> [u32; 4] {
        let (x, y) = (i % self.width(), i / self.width());
        let background = self.scene(x, y).map(|v| {
            if self == Self::Smaller {
                v.clamp(1, 247) + if area { 0 } else { 8 }
            } else {
                v
            }
        });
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
        if output.len() != self.count() {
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
                    i % self.width(),
                    i / self.width()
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
    fn both_fractional_filters_reach_the_last_texel_without_crossing_rows() {
        let case = Case::Ultrawide;
        assert_eq!(case.count(), 4608);
        assert_eq!(case.overlay_size(), [192, 54]);
        assert!(case.overlay().iter().all(|word| word & 0x0f0f0f0f == 0));
        for x in 0..case.width() {
            for y in 0..case.height() {
                for channel in case.coverage(x, y, false) {
                    assert!((channel * 255.0).fract() == 0.0);
                }
            }
        }
        for (area, first, last) in [(true, [2, 1], [1, 2]), (false, [3, 1], [1, 3])] {
            assert_eq!(case.taps(0, area), (0, first.as_slice()));
            assert_eq!(case.taps(127, area), (190, last.as_slice()));
            assert_eq!(case.taps(35, area), (52, last.as_slice()));
        }
        // The top-left 2x2 includes one partially covered sample at (0,1).
        // Top row alpha is 240, bottom row alpha is [128,0].
        assert_eq!(
            case.coverage(0, 0, true)[3],
            (6. * 240. + 2. * 128.) / (9. * 255.)
        );
        assert_eq!(
            case.coverage(0, 0, false)[3],
            (12. * 240. + 3. * 128.) / (16. * 255.)
        );
    }

    #[test]
    fn a_capped_scene_has_distinct_centre_and_area_values() {
        let case = Case::Smaller;
        let pixels = case.background();
        let [width, height] = case.scene_size();
        assert_eq!([width, height], [3 * WIDTH, 3 * HEIGHT]);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let start = y * 3 * width + x * 3;
                for (index, expected) in case.scene(x, y).into_iter().enumerate() {
                    let read = |offset: usize| (pixels[start + offset] >> (8 * index)) & 255;
                    let sum: u32 = (0..9).map(|i| read((i / 3) * width + i % 3)).sum();
                    assert_eq!(sum, 9 * expected.clamp(1, 247));
                    assert_eq!(read(width + 1), sum / 9 + 8);
                }
            }
        }
    }

    #[test]
    fn every_channel_and_case_is_checked_including_the_centre_and_the_edges() {
        for case in CASES {
            let pixels = case.count();
            assert_eq!(
                case.background().len(),
                case.scene_size().into_iter().product::<usize>()
            );
            assert_eq!(
                case.overlay().len(),
                case.overlay_size().into_iter().product::<usize>()
            );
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
            if matches!(case, Case::Smaller | Case::Ultrawide) {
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
