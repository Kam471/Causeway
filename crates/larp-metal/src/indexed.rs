//! Checked host-side conversion for CPU-visible draw-indexed records.
//! D3D12 and Metal both use five little-endian words. The source stride,
//! count limit, signed base vertex and range of each buffer still matter.
//! Only active records are copied. These checks require immutable input
//! snapshots and do not replace a GPU barrier on GPU-generated arguments.

use anyhow::{Result, ensure};

#[cfg(target_os = "macos")]
mod apple;
#[cfg(any(test, target_os = "macos"))]
mod generated;
#[cfg(target_os = "macos")]
pub use apple::{check, check_generated};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indices {
    U16,
    U32,
}

impl Indices {
    fn width(self) -> usize {
        match self {
            Self::U16 => 2,
            Self::U32 => 4,
        }
    }

    fn value(self, bytes: &[u8]) -> u32 {
        match self {
            Self::U16 => u16::from_le_bytes(bytes.try_into().unwrap()).into(),
            Self::U32 => u32::from_le_bytes(bytes.try_into().unwrap()),
        }
    }
}

/// Index data beginning at the bound offset and the available vertex and
/// instance counts. Each complete index is relative to the first vertex.
pub struct Geometry<'a> {
    pub indices: &'a [u8],
    pub format: Indices,
    pub vertices: u32,
    pub instances: u32,
}

/// A compact Metal indirect buffer. Its valid offsets are multiples of
/// [`Self::STRIDE`]. The first count word, when supplied, can only reduce
/// the number of active records.
pub struct IndexedBatch {
    bytes: Vec<u8>,
}

impl IndexedBatch {
    pub const STRIDE: usize = 20;

    pub fn from_records(
        source: &[u8],
        stride: usize,
        maximum: u32,
        count: Option<u32>,
        geometry: &Geometry<'_>,
    ) -> Result<Self> {
        ensure!(
            stride >= Self::STRIDE && stride.is_multiple_of(4),
            "invalid argument stride"
        );
        let n = maximum.min(count.unwrap_or(maximum)) as usize;
        if n == 0 {
            return Ok(Self { bytes: Vec::new() });
        }
        let end = (n - 1)
            .checked_mul(stride)
            .and_then(|i| i.checked_add(Self::STRIDE));
        ensure!(
            end.is_some_and(|v| v <= source.len()),
            "truncated argument records"
        );
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(n * Self::STRIDE)?;
        let width = geometry.format.width();
        for record in source.chunks(stride).take(n) {
            let word = |i: usize| u32::from_le_bytes(record[i..i + 4].try_into().unwrap());
            let (indices, instances, first, base, start) =
                (word(0), word(4), word(8), word(12) as i32, word(16));
            if indices == 0 || instances == 0 {
                // A no-op must not forward stale offsets to validation.
                bytes.extend_from_slice(&[0; Self::STRIDE]);
                continue;
            }
            ensure!(
                start
                    .checked_add(instances)
                    .is_some_and(|end| end <= geometry.instances),
                "instance range outside buffer"
            );
            let limit = first.checked_add(indices);
            ensure!(
                limit.is_some_and(|i| i as usize <= geometry.indices.len() / width),
                "index range outside buffer"
            );
            let range = first as usize * width..limit.unwrap() as usize * width;
            for index in geometry.indices[range].chunks_exact(width) {
                let vertex = i64::from(geometry.format.value(index)) + i64::from(base);
                ensure!(
                    (0..i64::from(geometry.vertices)).contains(&vertex),
                    "base vertex outside buffer"
                );
            }
            bytes.extend_from_slice(&record[..Self::STRIDE]);
        }
        Ok(Self { bytes })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(any(test, target_os = "macos"))]
mod scene {
    use super::*;
    use crate::fixture::{HEIGHT, PITCH, ROW, WIDTH};

    // Two quads with different signed base vertices. Both address exactly
    // vertices 1..=4 of the same vertex buffer. The first two indices are
    // unused. Colours live in a separate buffer indexed by base instance.
    pub const POSITIONS: [[f32; 2]; 5] = [[0., 0.], [-1., -1.], [1., -1.], [-1., 1.], [1., 1.]];
    pub const COLOURS: [[f32; 4]; 6] = [
        [1., 1., 1., 1.],
        [0., 0., 120. / 255., 1.],
        [160. / 255., 0., 0., 1.],
        [0., 120. / 255., 0., 0.5],
        [80. / 255., 80. / 255., 200. / 255., 0.5],
        [1., 1., 1., 1.],
    ];
    pub const DEPTHS: [f32; 6] = [0., 0.75, 0.25, 0.5, 0.125, 0.];
    pub const CLIPS: [[usize; 4]; 5] = [
        [0, 0, WIDTH, HEIGHT],
        [9, 7, 70, 60],
        [0, 11, WIDTH, HEIGHT - 11],
        [0, 40, WIDTH, HEIGHT - 40],
        [0, 0, WIDTH, HEIGHT],
    ];
    pub const STENCIL: [u32; 5] = [1, 2, 0, 2, 0];

    pub fn batch(format: Indices) -> Result<(Vec<u8>, IndexedBatch)> {
        let mut indices = Vec::new();
        for index in [0u32, 0, 0, 1, 2, 2, 1, 3, 4, 5, 6, 6, 5, 7] {
            indices.extend_from_slice(&index.to_le_bytes()[..format.width()]);
        }
        let mut records = Vec::new();
        for i in 0..5u32 {
            let (start, base) = if i.is_multiple_of(2) {
                (2, 1)
            } else {
                (8, (-3i32) as u32)
            };
            let instances = u32::from(i != 4);
            for word in [6, instances, start, base, i + 1] {
                records.extend_from_slice(&word.to_le_bytes());
            }
            records.extend_from_slice(&[0xa5; 12]);
        }
        // The sixth record is deliberately absent. Count five must keep
        // the fetch inside the allocation.
        let batch = IndexedBatch::from_records(
            &records,
            32,
            6,
            Some(5),
            &Geometry {
                indices: &indices,
                format,
                vertices: POSITIONS.len() as u32,
                instances: COLOURS.len() as u32,
            },
        )?;
        Ok((indices, batch))
    }

    pub fn pixel(x: usize, y: usize) -> [u8; 4] {
        match ((9..79).contains(&x) && (7..67).contains(&y), y) {
            (true, 40..) => [120, 40, 100, 255], // stencil equal, blended over red
            (true, _) => [160, 0, 0, 255],       // nearer red occludes green
            (false, 11..) => [0, 60, 60, 255],   // green over blue
            (false, _) => [0, 0, 120, 255],
        }
    }

    pub fn verify(data: &[u8]) -> Result<()> {
        ensure!(data.len() == PITCH * HEIGHT, "incomplete indexed readback");
        for (y, row) in data.chunks_exact(PITCH).enumerate() {
            for (x, rgba) in row[..ROW].chunks_exact(4).enumerate() {
                let expected = pixel(x, y);
                // UNORM blending and the multisample resolve can round
                // differently by one code point. Alpha must stay opaque.
                ensure!(
                    rgba[3] == 255
                        && rgba[..3]
                            .iter()
                            .zip(expected)
                            .all(|(&got, want)| got.abs_diff(want) <= 1),
                    "indexed pixel ({x}, {y}) was {rgba:?}, expected {expected:?}"
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{HEIGHT, PITCH, WIDTH};

    fn record(values: [u32; 5]) -> Vec<u8> {
        values.into_iter().flat_map(u32::to_le_bytes).collect()
    }

    const SMALL: Geometry<'static> = Geometry {
        indices: &[3, 0, 4, 0, 5, 0],
        format: Indices::U16,
        vertices: 3,
        instances: 4,
    };

    #[test]
    fn packs_padded_draws_up_to_the_lower_of_count_and_maximum() {
        let first = record([3, 2, 0, (-3i32) as u32, 2]);
        let second = record([1, 1, 1, (-2i32) as u32, 1]);
        let mut source = first.clone();
        source.extend_from_slice(&[0xcc; 8]);
        source.extend_from_slice(&second);
        let expected = [first.as_slice(), second.as_slice()].concat();
        for (limit, count) in [(2, None), (3, Some(2)), (2, Some(u32::MAX))] {
            assert_eq!(
                IndexedBatch::from_records(&source, 28, limit, count, &SMALL)
                    .unwrap()
                    .bytes(),
                expected
            );
        }
        assert_eq!(
            IndexedBatch::from_records(&source, 28, 2, Some(1), &SMALL)
                .unwrap()
                .bytes(),
            first
        );
        assert!(
            IndexedBatch::from_records(&[], 28, u32::MAX, Some(0), &SMALL)
                .unwrap()
                .bytes()
                .is_empty()
        );
        assert!(IndexedBatch::from_records(&source[..47], 28, 2, None, &SMALL).is_err());
    }

    #[test]
    fn rejects_bad_strides_truncation_and_overflow_before_allocation() {
        for (stride, count) in [
            (0, 1),
            (16, 1),
            (21, 1),
            (20, 2),
            (20, u32::MAX),
            (usize::MAX - 3, 2),
            (usize::MAX - 3, 3),
        ] {
            assert!(IndexedBatch::from_records(&[0; 20], stride, count, None, &SMALL).is_err());
        }
        for (indices, instances) in [(0, 0), (0, u32::MAX), (u32::MAX, 0)] {
            let input = record([indices, instances, u32::MAX, u32::MAX, u32::MAX]);
            assert_eq!(
                IndexedBatch::from_records(&input, 20, 1, None, &SMALL)
                    .unwrap()
                    .bytes(),
                &[0; 20]
            );
        }
    }

    #[test]
    fn checks_all_indices_and_base_instances_without_wrapping() {
        let base = (-3i32) as u32;
        for words in [
            [3, 1, 0, base - 1, 0], // first vertex negative
            [3, 1, 0, base + 1, 0], // final vertex out of range
            [3, 1, 1, base, 0],
            [1, 1, u32::MAX, base, 0],
            [1, 2, 0, base, 3],
            [1, u32::MAX, 0, base, 1],
        ] {
            assert!(IndexedBatch::from_records(&record(words), 20, 1, None, &SMALL).is_err());
        }
        let wide = Geometry {
            indices: &[255; 4],
            format: Indices::U32,
            ..SMALL
        };
        assert!(IndexedBatch::from_records(&record([1, 1, 0, 1, 0]), 20, 1, None, &wide).is_err());
    }

    #[test]
    fn both_index_widths_produce_the_same_commands_and_valid_render_states() {
        let (narrow, a) = scene::batch(Indices::U16).unwrap();
        let (wide, b) = scene::batch(Indices::U32).unwrap();
        assert_eq!(narrow.len() * 2, wide.len());
        assert_eq!(a.bytes(), b.bytes());
        assert_eq!(a.bytes().len(), scene::CLIPS.len() * IndexedBatch::STRIDE);
        assert_eq!(&a.bytes()[80..], &[0; 20]);
        assert_eq!(scene::DEPTHS.len(), scene::COLOURS.len());
        assert_eq!(scene::STENCIL[1], scene::STENCIL[3]);
        for [x, y, w, h] in scene::CLIPS {
            assert!(x + w <= WIDTH && y + h <= HEIGHT);
        }
    }

    #[test]
    fn compares_all_pixels_but_ignores_padding_and_one_unit_rgb_rounding() {
        assert_eq!(scene::pixel(8, 7), [0, 0, 120, 255]);
        assert_eq!(scene::pixel(9, 39), [160, 0, 0, 255]);
        assert_eq!(scene::pixel(78, 66), [120, 40, 100, 255]);
        assert_eq!(scene::pixel(78, 67), [0, 60, 60, 255]);
        let mut data = vec![0xcc; PITCH * HEIGHT];
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let i = y * PITCH + x * 4;
                data[i..i + 4].copy_from_slice(&scene::pixel(x, y));
            }
        }
        let i = (HEIGHT - 1) * PITCH + (WIDTH - 1) * 4;
        data[i] += 1;
        scene::verify(&data).unwrap();
        assert!(scene::verify(&data[..data.len() - 1]).is_err());
        data[i] += 1;
        assert!(
            scene::verify(&data)
                .unwrap_err()
                .to_string()
                .contains("(130, 72)")
        );
        data[i] = 0;
        data[3] -= 1;
        assert!(scene::verify(&data).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires a Metal device and the runtime shader compiler"]
    fn gpu_indexed_rendering() {
        println!("{}", check().unwrap());
        println!("{}", check_generated().unwrap());
    }
}
