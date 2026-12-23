//! Title-independent Metal transfers and draws. Layouts and indirect command
//! conversion also run on hosts without Metal.

pub mod indexed;
pub mod texture;

#[cfg(any(test, target_os = "macos"))]
mod measure;
#[cfg(target_os = "macos")]
pub use measure::Timings;
#[cfg(target_os = "macos")]
mod device;
#[cfg(target_os = "macos")]
pub use device::{Report, check};
#[cfg(target_os = "macos")]
mod draw;
#[cfg(target_os = "macos")]
pub use draw::draw_rect;
#[cfg(target_os = "macos")]
mod planes;
#[cfg(target_os = "macos")]
pub use planes::check_planes;
#[cfg(target_os = "macos")]
mod target;
#[cfg(any(target_os = "macos", test))]
mod info;
#[cfg(target_os = "macos")]
pub use info::{SystemInfo, system_info};

#[cfg(any(test, target_os = "macos"))]
mod fixture {
    use anyhow::{Result, anyhow, ensure};
    use larp_formats::texture::{Desc, Dimension, Layout, Swizzle};

    // Cross tile and threadgroup boundaries and leave padding in every readback row.
    pub const WIDTH: usize = 131;
    pub const HEIGHT: usize = 73;
    pub const ROW: usize = WIDTH * 4;
    pub const PITCH: usize = ROW.next_multiple_of(256);

    pub struct Fixture {
        pub tiled: Vec<u8>,
        pub offsets: Vec<u32>,
        pub expected: Vec<u8>,
    }

    pub fn image(mask: impl Copy + Fn(u8) -> u8) -> Vec<u8> {
        (0..HEIGHT as u8)
            .flat_map(|y| (0..WIDTH as u8).flat_map(move |x| [x ^ mask(x), y, x ^ y, 255]))
            .collect()
    }

    impl Fixture {
        pub fn new(mask: u8) -> Result<Self> {
            let layout = Layout::new(&Desc {
                dimension: Dimension::Tex2d,
                width: WIDTH as u32,
                height: HEIGHT as u32,
                depth: 1,
                mips: 1,
                element_bytes: 4,
                block: 1,
                samples: 1,
                swizzle: Swizzle::SW_64KB_S,
            })
            .map_err(|e| anyhow!("texture layout: {e:?}"))?;
            let expected = image(|_| mask);
            ensure!(layout.size >= 4, "invalid texture size");
            let mut tiled = vec![0; layout.size as usize];
            layout
                .tile(&mut tiled, 0, 0, &expected, ROW, expected.len())
                .map_err(|e| anyhow!("tiling the test image: {e:?}"))?;
            // Send a checked texel index per pixel. This deliberately tests the transfer
            // without duplicating the format crate's addressing rules in a shader.
            let mut offsets = Vec::with_capacity(WIDTH * HEIGHT);
            for y in 0..HEIGHT as u32 {
                for x in 0..WIDTH as u32 {
                    let byte = layout
                        .offset(0, x, y, 0)
                        .map_err(|e| anyhow!("texture address: {e:?}"))?;
                    ensure!(
                        byte.is_multiple_of(4) && byte <= layout.size - 4,
                        "invalid texel offset"
                    );
                    offsets.push(u32::try_from(byte / 4)?);
                }
            }
            Ok(Self {
                tiled,
                offsets,
                expected,
            })
        }
    }

    pub fn verify(expected: &[u8], readback: &[u8]) -> Result<()> {
        ensure!(expected.len() == ROW * HEIGHT, "invalid reference image");
        ensure!(
            readback.len() == PITCH * HEIGHT,
            "incomplete texture readback"
        );
        for (y, row) in readback.chunks_exact(PITCH).enumerate() {
            let expected = &expected[y * ROW..][..ROW];
            if let Some(i) = row[..ROW].iter().zip(expected).position(|(a, b)| a != b) {
                anyhow::bail!("texture mismatch at ({}, {y}), channel {}", i / 4, i % 4);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::*;

    #[test]
    fn tiled_input_and_padded_readback_agree() {
        let data = Fixture::new(0).unwrap();
        let mut buffer = vec![0xa5; PITCH * HEIGHT];
        assert_eq!(data.offsets.len(), WIDTH * HEIGHT);
        assert!(
            data.offsets
                .iter()
                .enumerate()
                .any(|(i, &offset)| i != offset as usize)
        );
        for (i, &texel) in data.offsets.iter().enumerate() {
            let start = i / WIDTH * PITCH + i % WIDTH * 4;
            buffer[start..start + 4].copy_from_slice(&data.tiled[texel as usize * 4..][..4]);
        }
        verify(&data.expected, &buffer).unwrap();
        assert!(
            verify(&Fixture::new(255).unwrap().expected, &buffer).is_err(),
            "stale readback"
        );
        assert!(verify(&data.expected, &buffer[..buffer.len() - 1]).is_err());
        buffer[PITCH + 2] ^= 1;
        assert!(
            verify(&data.expected, &buffer)
                .unwrap_err()
                .to_string()
                .contains("(0, 1), channel 2")
        );
    }
}
