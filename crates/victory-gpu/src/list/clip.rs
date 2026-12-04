//! Texture to texture copies whose region does not fit the destination
//! level, cut to what fits (`VICTORY_COPY_CLIP`, on).
//!
//! The title compresses its baked decorations block by block into a 32x32
//! R32G32_UINT (BC1) or R32G32B32A32_UINT (BC3, BC7) scratch texture for
//! every level of the result, and copies the whole scratch, with no box,
//! into each level of the block-compressed texture, the 16x16 to 2x2 block
//! levels too. The host does not allow such a copy (the source region must
//! fit the destination subresource), so those levels kept whatever title
//! memory held when the texture was first uploaded: other textures' bytes,
//! a skin colour that differs from run to run (a prison guard's tattooed
//! arm in jaxe's runs). That the console cuts such a copy to the
//! destination is a reading of what the title does, not something measured
//! on a console.
//!
//! From jaxe's main (there after upstream 7377418 by edsuuu, GPL-3.0).

/// Whether a texture to texture copy whose region does not fit its
/// destination level is cut to what fits (on; `VICTORY_COPY_CLIP=0`:
/// passed on whole, as before).
#[cfg(windows)]
pub(super) fn copy_clip() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_COPY_CLIP").is_none_or(|v| v != "0"))
}

/// Copies cut to their destination level and copies left out because
/// nothing of them fit, since the start.
#[cfg(windows)]
pub(crate) static CLIPPED_COPIES: [std::sync::atomic::AtomicU64; 2] =
    [std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicU64::new(0)];

/// A texture's shape for [`clip_to_destination`]: its DXGI format, width,
/// height, depth or array size, levels and whether it is 3D.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shape {
    pub(super) format: u32,
    pub(super) width: u64,
    pub(super) height: u32,
    pub(super) depth_or_array: u32,
    pub(super) levels: u32,
    pub(super) volume: bool,
}

impl Shape {
    /// The width, height and depth of subresource `sub`, in texels.
    fn level(&self, sub: u32) -> [u64; 3] {
        let level = sub % self.levels.max(1);
        let depth = if self.volume { (u64::from(self.depth_or_array) >> level).max(1) } else { 1 };
        [(self.width >> level).max(1), (u64::from(self.height) >> level).max(1), depth]
    }

    /// The shape of a host texture's description.
    #[cfg(windows)]
    pub(super) fn of(d: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC) -> Shape {
        use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DIMENSION_TEXTURE3D;
        Shape {
            format: d.Format.0 as u32,
            width: d.Width,
            height: d.Height,
            depth_or_array: u32::from(d.DepthOrArraySize),
            levels: u32::from(d.MipLevels),
            volume: d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D,
        }
    }
}

/// The source box of a texture to texture copy of `source`'s subresource
/// `src_sub` (`source_box`, `None` for all of it) into `destination`'s
/// `dst_sub` at `at`, cut to what fits that level: `Some(None)` or the box
/// given when it fits as it is, `Some(Some(box))` cut, `None` when nothing
/// fits. Sizes are compared in elements (blocks of a block-compressed
/// format, texels of another), as the host copies between a compressed
/// format and an uncompressed one of the block's size: one texel to one
/// block. Formats [`crate::resource::element`] does not know are left as
/// they are.
pub(super) fn clip_to_destination(
    destination: Shape,
    dst_sub: u32,
    at: [u32; 3],
    source: Shape,
    src_sub: u32,
    source_box: Option<[u32; 6]>,
) -> Option<Option<[u32; 6]>> {
    let (Some((_, to_block)), Some((_, from_block))) =
        (crate::resource::element(destination.format), crate::resource::element(source.format))
    else {
        return Some(source_box);
    };
    let to_level = destination.level(dst_sub);
    let from_level = source.level(src_sub);
    // (Depth is never in blocks.)
    let to_blocks = [to_block, to_block, 1];
    let from_blocks = [from_block, from_block, 1];
    let whole = [0, 0, 0, from_level[0] as u32, from_level[1] as u32, from_level[2] as u32];
    let given = source_box.unwrap_or(whole);
    let mut cut = given;
    for axis in 0..3 {
        // Elements of the destination level from the corner on.
        let room = to_level[axis].div_ceil(to_blocks[axis]).saturating_sub(u64::from(at[axis]) / to_blocks[axis]);
        if room == 0 {
            return None;
        }
        let (start, end) = (u64::from(given[axis]), u64::from(given[axis + 3]));
        let elements = end.saturating_sub(start).div_ceil(from_blocks[axis]);
        if elements > room {
            // The source's own level edge stays the end where it comes first
            // (a block-compressed level smaller than a block).
            cut[axis + 3] = (start + room * from_blocks[axis]).min(from_level[axis]) as u32;
        }
    }
    Some((cut != given).then_some(cut).or(source_box))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(format: u32, side: u32, levels: u32) -> Shape {
        Shape { format, width: u64::from(side), height: side, depth_or_array: 1, levels, volume: false }
    }

    /// (From jaxe's main, after upstream 7377418.)
    #[test]
    fn a_compression_scratch_is_cut_to_the_level_it_is_copied_into() {
        // The decoration bake's BC1 result (128x128, 8 levels) and its
        // 32x32 R32G32_UINT scratch, copied whole into every level.
        let bc1 = flat(71, 128, 8);
        let scratch = flat(17, 32, 1);
        // Level 0: 32x32 blocks, it fits.
        assert_eq!(clip_to_destination(bc1, 0, [0; 3], scratch, 0, None), Some(None));
        // Level 1 (64x64 texels, 16x16 blocks) and level 5 (4x4 texels, a
        // block): only that many scratch texels.
        assert_eq!(clip_to_destination(bc1, 1, [0; 3], scratch, 0, None), Some(Some([0, 0, 0, 16, 16, 1])));
        assert_eq!(clip_to_destination(bc1, 5, [0; 3], scratch, 0, None), Some(Some([0, 0, 0, 1, 1, 1])));
        // Levels smaller than a block take one: a 1x1 scratch fits as it is.
        let one = flat(17, 1, 1);
        assert_eq!(clip_to_destination(bc1, 7, [0; 3], one, 0, None), Some(None));
        // A box of its own is cut the same way; one that fits is kept.
        let given = Some([0, 0, 0, 66, 66, 1]);
        assert_eq!(clip_to_destination(flat(71, 4224, 1), 0, [0, 528, 0], flat(17, 66, 1), 0, given), Some(given));
        assert_eq!(clip_to_destination(bc1, 2, [16, 0, 0], scratch, 0, given), Some(Some([0, 0, 0, 4, 8, 1])));
        // Nothing fits past the level's edge.
        assert_eq!(clip_to_destination(bc1, 2, [32, 0, 0], scratch, 0, None), None);
        // Block-compressed to block-compressed: the source's own edge.
        let small = flat(71, 8, 2);
        assert_eq!(clip_to_destination(flat(71, 4, 1), 0, [0; 3], small, 1, None), Some(None));
        assert_eq!(clip_to_destination(flat(71, 4, 1), 0, [0; 3], small, 0, None), Some(Some([0, 0, 0, 4, 4, 1])));
        // A format the element table does not know is left as given.
        assert_eq!(clip_to_destination(flat(0, 4, 1), 0, [0; 3], flat(17, 32, 1), 0, None), Some(None));
    }

    /// A 3D texture's depth halves with its levels; the copy's depth is cut
    /// to it.
    #[test]
    fn a_volume_copy_is_cut_in_depth_too() {
        let volume = Shape { format: 28, width: 16, height: 16, depth_or_array: 16, levels: 5, volume: true };
        let source = Shape { format: 28, width: 16, height: 16, depth_or_array: 16, levels: 1, volume: true };
        assert_eq!(clip_to_destination(volume, 0, [0; 3], source, 0, None), Some(None));
        assert_eq!(clip_to_destination(volume, 2, [0; 3], source, 0, None), Some(Some([0, 0, 0, 4, 4, 4])));
    }
}
