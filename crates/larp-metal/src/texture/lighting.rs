//! Paired R32Uint/RGB9E5Float layouts. Keep both textures independent.
//! A raw blit through a buffer works without a format view or swizzle.
use super::*;
use larp_formats::{rgb9e5, texture::Swizzle};

pub(super) fn alias_plan(desc: TextureDesc) -> Result<Plan> {
    ensure!(desc.format == 42, "packed lighting needs R32_UINT writes");
    let source = Plan::new(desc)?;
    let sampled = Plan::new(TextureDesc { format: 67, ..desc })?;
    ensure!(
        source.regions() == sampled.regions() && source.staging_len() == sampled.staging_len(),
        "packed lighting layouts differ"
    );
    Ok(source)
}

pub(super) const ROUNDS: usize = 3;
pub(super) const PER_ROUND: usize = 96 * 64 + 48 * 32 + 24 * 16;
pub(super) const TEXELS: usize = PER_ROUND * ROUNDS;

pub(super) fn fixture() -> TextureDesc {
    TextureDesc {
        dimension: Dimension::Tex2d,
        width: 96,
        height: 64,
        depth_or_array: 1,
        mips: 3,
        format: 42,
        samples: 1,
        swizzle: Swizzle::SW_4KB_S,
    }
}

/// One constant block per mip. All records include a distinct global
/// output range, so a stale level or earlier write cannot pass.
pub(super) fn dispatches(plan: &Plan, round: usize) -> Result<Vec<[u32; 4]>> {
    ensure!(
        round < ROUNDS && plan.description() == fixture(),
        "wrong lighting test input"
    );
    let mut first = round * PER_ROUND;
    let mut result = Vec::new();
    for r in plan.regions() {
        let [width, height, depth] = r.extent;
        ensure!(
            width.is_multiple_of(8) && height.is_multiple_of(8) && depth == 1,
            "lighting dispatch needs whole 8x8 groups"
        );
        result.push([width as u32, height as u32, r.level as u32, first as u32]);
        first += width * height;
    }
    ensure!(
        first == (round + 1) * PER_ROUND,
        "unexpected lighting test size"
    );
    Ok(result)
}

fn expected(i: usize) -> [u32; 4] {
    let packed = (i as u32).wrapping_mul(2_654_435_761);
    rgb9e5::unpack(packed).map(f32::to_bits)
}

pub(super) fn verify(colors: &[[u32; 4]]) -> Result<()> {
    ensure!(
        colors.len() == TEXELS,
        "incomplete packed lighting readback"
    );
    for (i, &pixel) in colors.iter().enumerate() {
        ensure!(
            pixel == expected(i),
            "packed lighting mismatch at texel {i}"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_footprints_for_odd_arrays_and_volumes() {
        for dimension in [Dimension::Tex2d, Dimension::Tex3d] {
            let plan = alias_plan(TextureDesc {
                dimension,
                width: 67,
                height: 39,
                depth_or_array: 5,
                mips: 4,
                ..fixture()
            })
            .unwrap();
            let mut end = 0;
            for r in plan.regions() {
                assert_eq!(r.offset, end);
                assert_eq!(r.row_bytes, 4 * r.extent[0]);
                assert!(r.pitch.is_multiple_of(256));
                end += r.length;
            }
            assert_eq!(end, plan.staging_len());
        }
        for format in [28, 41, 43, 67, 71] {
            assert!(
                alias_plan(TextureDesc {
                    format,
                    ..fixture()
                })
                .is_err()
            );
        }
        assert!(
            alias_plan(TextureDesc {
                samples: 2,
                ..fixture()
            })
            .is_err()
        );
    }

    #[test]
    fn each_round_checks_all_levels_and_rejects_stale_colors() {
        let plan = alias_plan(fixture()).unwrap();
        let mut pixels = Vec::new();
        for pass in 0..ROUNDS {
            let groups = dispatches(&plan, pass).unwrap();
            assert_eq!(groups.len(), 3);
            for (level, [width, height, mip, start]) in groups.into_iter().enumerate() {
                assert_eq!(mip as usize, level);
                assert_eq!(start as usize, pixels.len());
                pixels.extend((start..start + width * height).map(|i| expected(i as usize)));
            }
        }
        assert!(dispatches(&plan, ROUNDS).is_err());
        assert_eq!(pixels.len(), 24192);
        verify(&pixels).unwrap();
        assert!(verify(&pixels[1..]).is_err());
        for [_, _, _, first] in dispatches(&plan, 2).unwrap() {
            let i = first as usize;
            pixels[i] = pixels[i - PER_ROUND];
            assert!(verify(&pixels).is_err());
            pixels[i] = expected(i);
        }
        pixels[TEXELS - 1][3] = 0;
        assert!(verify(&pixels).is_err());
    }
}
