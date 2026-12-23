use super::*;
use larp_formats::texture::Swizzle;

pub(super) fn cases() -> [TextureDesc; 6] {
    let array = TextureDesc {
        dimension: Dimension::Tex2d,
        width: 259,
        height: 137,
        depth_or_array: 3,
        mips: 0,
        format: 30,
        samples: 1,
        swizzle: Swizzle::SW_64KB_S,
    };
    let bc = TextureDesc {
        width: 260,
        height: 132,
        format: 71,
        depth_or_array: 2,
        ..array
    };
    [
        array,
        TextureDesc {
            width: 67,
            height: 37,
            mips: 4,
            swizzle: Swizzle::SW_4KB_S,
            ..array
        },
        TextureDesc {
            width: 193,
            height: 1,
            format: 87,
            depth_or_array: 1,
            swizzle: Swizzle::LINEAR,
            ..array
        },
        TextureDesc {
            dimension: Dimension::Tex3d,
            width: 31,
            height: 17,
            depth_or_array: 9,
            format: 10,
            ..array
        },
        bc,
        TextureDesc { format: 98, ..bc },
    ]
}

// Make every byte depend on its subresource, coordinates and iteration.
// The Metal path compares against this pattern directly, independently
// of the tiled layout, buffer offsets and contents of the upload.
fn byte(r: &Region, x: usize, y: usize, z: usize, seed: u8) -> u8 {
    ((x * 13 + y * 23 + z * 47 + r.level * 71 + r.slice * 101) as u8) ^ seed
}

pub(super) fn reference(parts: [&Region; 2], seed: u8) -> Vec<u8> {
    use crate::fixture::{HEIGHT, WIDTH};
    let mut output = Vec::with_capacity(WIDTH * HEIGHT * 4);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let region = parts[usize::from(x >= WIDTH / 2)];
            let (u, v) = (x % region.extent[0], y % region.extent[1]);
            output.extend((0..4).map(|c| byte(region, u * 4 + c, v, 0, seed)));
        }
    }
    output
}

pub(super) fn fixture(plan: &Plan, seed: u8) -> Result<Vec<u8>> {
    let mut linear = vec![0; plan.staging_len()];
    for r in plan.regions() {
        for z in 0..r.extent[2] {
            for y in 0..r.rows {
                let start = r.offset + z * r.image_pitch + y * r.pitch;
                for (x, b) in linear[start..][..r.row_bytes].iter_mut().enumerate() {
                    *b = byte(r, x, y, z, seed);
                }
            }
        }
    }
    let mut tiled = vec![0; usize::try_from(plan.tiled_len())?];
    plan.tile(&linear, &mut tiled)?;
    Ok(tiled)
}

pub(super) fn verify(plan: &Plan, output: &[u8], seed: u8) -> Result<()> {
    ensure!(
        output.len() == plan.staging_len(),
        "incomplete Metal readback"
    );
    for r in plan.regions() {
        for z in 0..r.extent[2] {
            for y in 0..r.rows {
                let start = r.offset + z * r.image_pitch + y * r.pitch;
                for (x, b) in output[start..][..r.row_bytes].iter().enumerate() {
                    ensure!(
                        *b == byte(r, x, y, z, seed),
                        "transfer mismatch at slice {}, mip {}, z {z}, row {y}, byte {x}",
                        r.slice,
                        r.level
                    );
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(desc: TextureDesc) -> Result<()> {
        let plan = Plan::new(desc)?;
        let mut scratch = vec![0x5a; plan.staging_len()];
        for seed in [0, 255] {
            let tiled = fixture(&plan, seed)?;
            plan.detile(&tiled, &mut scratch)?;
            verify(&plan, &scratch, seed)?;
            for region in plan.regions() {
                assert!(region.offset.is_multiple_of(256));
                assert!(region.pitch.is_multiple_of(256));
                let bytes = &scratch[region.offset..][..region.length];
                for row in bytes.chunks_exact(region.pitch) {
                    assert!(row[region.row_bytes..].iter().all(|&b| b == 0x5a));
                }
            }
            assert!(verify(&plan, &scratch, !seed).is_err());
        }
        Ok(())
    }

    #[test]
    fn odd_arrays_compressed_mip_tails_and_volumes() {
        for desc in cases() {
            round_trip(desc).unwrap_or_else(|e| panic!("{desc:?}: {e}"));
        }
        let array = Plan::new(cases()[0]).unwrap();
        assert_eq!(array.regions().len(), 3 * 9);
        assert_eq!(array.regions()[9].extent, [259, 137, 1]);
        assert_eq!(array.regions()[9].slice, 1);
        let volume = Plan::new(cases()[3]).unwrap();
        assert_eq!(volume.regions()[1].extent, [15, 8, 4]);
        let bc = Plan::new(cases()[4]).unwrap();
        assert_eq!(bc.regions()[1].extent, [130, 66, 1]);
        assert_eq!(bc.regions()[1].row_bytes, 33 * 8);
        assert_eq!(bc.regions()[1].rows, 17);
        assert_eq!(bc.regions()[8].row_bytes, 8);
        assert_eq!(bc.regions()[8].rows, 1);
    }

    #[test]
    fn all_typed_mappings_round_trip() {
        for &format in SUPPORTED {
            let desc = TextureDesc {
                width: 20,
                height: 12,
                depth_or_array: 2,
                format,
                ..cases()[0]
            };
            round_trip(desc).unwrap_or_else(|e| panic!("DXGI {format}: {e}"));
        }
    }

    #[test]
    fn rendered_reference_tracks_the_scissor_mip_and_array_binding() {
        use crate::fixture::{HEIGHT, WIDTH};
        let plan = Plan::new(cases()[1]).unwrap();
        let parts = [&plan.regions()[0], &plan.regions()[10]];
        let expected = reference(parts, 0);
        assert_eq!(expected.len(), WIDTH * HEIGHT * 4);
        assert_eq!(expected[(WIDTH / 2 - 1) * 4], (64 * 4 * 13) as u8);
        // Right side reads array index 2, level 2 (16x9), tiled across the target.
        assert_eq!(expected[WIDTH / 2 * 4], (4 * 13 + 2 * 71 + 2 * 101) as u8);
        assert_eq!(
            expected[WIDTH / 2 * 4],
            expected[(9 * WIDTH + WIDTH / 2 + 16) * 4]
        );
        assert_ne!(expected, reference(parts, 255));
    }

    #[test]
    fn invalid_descriptors_and_truncated_views_cannot_write() {
        let base = cases()[0];
        for desc in [
            TextureDesc { width: 0, ..base },
            TextureDesc {
                height: u32::MAX,
                ..base
            },
            TextureDesc { mips: 10, ..base },
            TextureDesc { samples: 2, ..base },
            TextureDesc {
                depth_or_array: 0,
                ..base
            },
            TextureDesc {
                depth_or_array: 2049,
                ..base
            },
            TextureDesc { format: 27, ..base },
            TextureDesc { format: 45, ..base },
            TextureDesc { format: 89, ..base },
            TextureDesc { format: 71, ..base },
            TextureDesc {
                swizzle: Swizzle(u32::MAX),
                ..base
            },
        ] {
            assert!(Plan::new(desc).is_err(), "{desc:?}");
        }
        let plan = Plan::new(base).unwrap();
        let mut tiled = vec![1; plan.tiled_len() as usize];
        let mut bytes = vec![2; plan.staging_len()];
        assert!(plan.tile(&bytes[1..], &mut tiled).is_err());
        assert!(plan.detile(&tiled[1..], &mut bytes).is_err());
        assert!(tiled.iter().all(|&v| v == 1));
        assert!(bytes.iter().all(|&v| v == 2));
    }
}
