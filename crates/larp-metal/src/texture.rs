//! CPU staging for typed Metal textures. DXGI dimensions describe texels,
//! while the console layout counts elements (4×4 blocks for BC). Keep both
//! units explicit: Metal blits take the texel extent and a byte pitch.
use anyhow::{Context, Result, anyhow, ensure};
use larp_formats::texture::{Dimension, Layout, Texture, TextureDesc, format};

#[cfg(target_os = "macos")]
mod apple;
#[cfg(any(test, target_os = "macos"))]
mod validation;
#[cfg(any(test, target_os = "macos"))]
mod lighting;
#[cfg(target_os = "macos")]
pub use apple::{PackedLight, ResidentTexture, check_lighting, check_sampling, check_textures};

// List only typed, byte-compatible formats. In particular do not guess the
// interpretation of typeless, depth/stencil, XR bias or video planes.
macro_rules! pixel_formats {
    ($($dxgi:literal => $metal:ident),+ $(,)?) => {
        const SUPPORTED: &[u32] = &[$($dxgi),+];
        #[cfg(target_os = "macos")]
        fn pixel_format(dxgi: u32) -> objc2_metal::MTLPixelFormat {
            match dxgi {
                $($dxgi => objc2_metal::MTLPixelFormat::$metal,)+
                _ => unreachable!("validated texture plan"),
            }
        }
    };
}
pixel_formats! {
    2 => RGBA32Float, 3 => RGBA32Uint, 4 => RGBA32Sint,
    10 => RGBA16Float, 11 => RGBA16Unorm, 12 => RGBA16Uint, 13 => RGBA16Snorm, 14 => RGBA16Sint,
    16 => RG32Float, 17 => RG32Uint, 18 => RG32Sint,
    24 => RGB10A2Unorm, 25 => RGB10A2Uint, 26 => RG11B10Float,
    28 => RGBA8Unorm, 29 => RGBA8Unorm_sRGB, 30 => RGBA8Uint, 31 => RGBA8Snorm, 32 => RGBA8Sint,
    34 => RG16Float, 35 => RG16Unorm, 36 => RG16Uint, 37 => RG16Snorm, 38 => RG16Sint,
    41 => R32Float, 42 => R32Uint, 43 => R32Sint,
    49 => RG8Unorm, 50 => RG8Uint, 51 => RG8Snorm, 52 => RG8Sint,
    54 => R16Float, 56 => R16Unorm, 57 => R16Uint, 58 => R16Snorm, 59 => R16Sint,
    61 => R8Unorm, 62 => R8Uint, 63 => R8Snorm, 64 => R8Sint,
    67 => RGB9E5Float, 87 => BGRA8Unorm, 91 => BGRA8Unorm_sRGB,
    71 => BC1_RGBA, 72 => BC1_RGBA_sRGB, 74 => BC2_RGBA, 75 => BC2_RGBA_sRGB,
    77 => BC3_RGBA, 78 => BC3_RGBA_sRGB, 80 => BC4_RUnorm, 81 => BC4_RSnorm,
    83 => BC5_RGUnorm, 84 => BC5_RGSnorm, 95 => BC6H_RGBUfloat, 96 => BC6H_RGBFloat,
    98 => BC7_RGBAUnorm, 99 => BC7_RGBAUnorm_sRGB,
}

/// One buffer-to-texture region, in D3D subresource order (mip varies fastest).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub slice: usize,
    pub level: usize,
    pub extent: [usize; 3],
    pub offset: usize,
    pub row_bytes: usize,
    pub rows: usize,
    pub pitch: usize,
    pub image_pitch: usize,
    pub length: usize,
}

/// Validated geometry and pitches for a whole resource. No GPU or input
/// bytes are needed to compute sizes. Unsupported layouts fail before any
/// allocation of staging buffers or driver calls.
pub struct Plan {
    desc: TextureDesc,
    layout: Layout,
    regions: Vec<Region>,
    staging_len: usize,
}

impl Plan {
    pub fn new(desc: TextureDesc) -> Result<Self> {
        let volume = desc.dimension == Dimension::Tex3d;
        ensure!(
            volume || desc.dimension == Dimension::Tex2d,
            "expected a 2D array or volume"
        );
        ensure!(
            desc.samples == 1,
            "resolve multisampled textures before transfer"
        );
        let side = if volume { 2048 } else { 16384 };
        ensure!(
            (1..=side).contains(&desc.width)
                && (1..=side).contains(&desc.height)
                && (1..=2048).contains(&desc.depth_or_array),
            "invalid Metal texture dimensions"
        );
        let max_dim = desc
            .width
            .max(desc.height)
            .max(if volume { desc.depth_or_array } else { 1 });
        ensure!(
            desc.mips <= max_dim.ilog2() + 1,
            "mip count exceeds the full chain"
        );
        ensure!(
            SUPPORTED.contains(&desc.format),
            "unsupported typed DXGI format {}",
            desc.format
        );
        let f = format(desc.format).context("unknown texel size")?;
        if f.block != 1 {
            ensure!(
                !volume
                    && desc.width.is_multiple_of(f.block)
                    && desc.height.is_multiple_of(f.block),
                "BC uploads require a block-aligned 2D base level"
            );
        }
        let texture = Texture::new(&desc).map_err(|e| anyhow!("console texture layout: {e:?}"))?;
        let layout = texture
            .planes
            .into_iter()
            .next()
            .context("missing color plane")?
            .layout;
        ensure!(layout.addressable(), "unaddressable console swizzle");
        let mut regions = Vec::new();
        let mut offset = 0usize;
        for slice in 0..if volume {
            1
        } else {
            desc.depth_or_array as usize
        } {
            for (level, mip) in layout.mips.iter().enumerate() {
                let row_bytes = mip.width as usize * f.bytes as usize;
                let rows = mip.height as usize;
                let pitch = row_bytes.next_multiple_of(256);
                let image_pitch = pitch.checked_mul(rows).context("image pitch overflow")?;
                let length = image_pitch
                    .checked_mul(mip.depth as usize)
                    .context("region overflow")?;
                let extent = [
                    (desc.width >> level).max(1) as usize,
                    (desc.height >> level).max(1) as usize,
                    mip.depth as usize,
                ];
                regions.push(Region {
                    slice,
                    level,
                    extent,
                    offset,
                    row_bytes,
                    rows,
                    pitch,
                    image_pitch,
                    length,
                });
                offset = offset
                    .checked_add(length)
                    .context("staging buffer overflow")?;
            }
        }
        Ok(Self {
            desc,
            layout,
            regions,
            staging_len: offset,
        })
    }

    pub fn description(&self) -> TextureDesc {
        self.desc
    }
    pub fn regions(&self) -> &[Region] {
        &self.regions
    }
    pub fn tiled_len(&self) -> u64 {
        self.layout.size
    }
    pub fn staging_len(&self) -> usize {
        self.staging_len
    }

    fn validate_sizes(&self, tiled: usize, staging: usize) -> Result<()> {
        ensure!(tiled as u64 >= self.tiled_len(), "truncated tiled texture");
        ensure!(staging >= self.staging_len(), "short Metal staging buffer");
        Ok(())
    }

    /// Populate active row bytes. Padding remains owned by the caller.
    pub fn detile(&self, tiled: &[u8], staging: &mut [u8]) -> Result<()> {
        self.validate_sizes(tiled.len(), staging.len())?;
        for r in self.regions() {
            self.layout
                .detile(
                    tiled,
                    r.level as u32,
                    r.slice as u32,
                    &mut staging[r.offset..][..r.length],
                    r.pitch,
                    r.image_pitch,
                )
                .map_err(|e| anyhow!("detile slice {} level {}: {e:?}", r.slice, r.level))?;
        }
        Ok(())
    }

    /// Write active texels back, preserving padding and unaddressed tiles.
    pub fn tile(&self, staging: &[u8], tiled: &mut [u8]) -> Result<()> {
        self.validate_sizes(tiled.len(), staging.len())?;
        for r in self.regions() {
            self.layout
                .tile(
                    tiled,
                    r.level as u32,
                    r.slice as u32,
                    &staging[r.offset..][..r.length],
                    r.pitch,
                    r.image_pitch,
                )
                .map_err(|e| anyhow!("tile slice {} level {}: {e:?}", r.slice, r.level))?;
        }
        Ok(())
    }
}
