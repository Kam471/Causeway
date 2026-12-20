//! Native Metal counterparts to the D3D12 presentation checks. Draw both
//! planes and let fixed-function blending compose them before the CPU reads
//! any pixels back. No window, EDR setting or display colour profile is used.
use std::{mem::size_of_val, ptr::NonNull};

use anyhow::{Context, Result, anyhow, ensure};
use larp_formats::planes::{CASES, Case, WHITE};
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_foundation::NSString;
use objc2_metal::*;

use crate::target::Target;

type Device = ProtocolObject<dyn MTLDevice>;
type Texture = ProtocolObject<dyn MTLTexture>;
type Pipeline = ProtocolObject<dyn MTLRenderPipelineState>;

fn source(
    device: &Device,
    format: MTLPixelFormat,
    [width, height]: [usize; 2],
    pixels: &[u32],
) -> Result<Retained<Texture>> {
    ensure!(
        matches!(
            format,
            MTLPixelFormat::RGBA8Unorm | MTLPixelFormat::RGB10A2Unorm
        ) && pixels.len() == width * height,
        "Wrong Metal plane layout"
    );
    // SAFETY: The two input formats are four bytes per texel. Each source
    // has one mip and the dimensions of its matching synthetic image.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            format, width, height, false,
        )
    };
    descriptor.setUsage(MTLTextureUsage::ShaderRead);
    descriptor.setStorageMode(MTLStorageMode::Shared);
    let texture = device
        .newTextureWithDescriptor(&descriptor)
        .context("Metal plane texture")?;
    let region = MTLRegion {
        origin: MTLOrigin { x: 0, y: 0, z: 0 },
        size: MTLSize {
            width,
            height,
            depth: 1,
        },
    };
    // SAFETY: The shared texture is idle and replaceRegion copies the whole
    // contiguous 2D source synchronously before the slice is dropped.
    unsafe {
        texture.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
            region,
            0,
            NonNull::from(pixels).cast(),
            width * 4,
        )
    }
    Ok(texture)
}

fn pipeline(
    device: &Device,
    library: &ProtocolObject<dyn MTLLibrary>,
    format: MTLPixelFormat,
) -> Result<Retained<Pipeline>> {
    let vertex = library
        .newFunctionWithName(&NSString::from_str("plane_vertex"))
        .context("Missing Metal plane vertex function")?;
    let pixel = library
        .newFunctionWithName(&NSString::from_str("plane_pixel"))
        .context("Missing Metal plane fragment function")?;
    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setVertexFunction(Some(&vertex));
    descriptor.setFragmentFunction(Some(&pixel));
    // SAFETY: Colour attachment zero is present and matches the render pass.
    let color = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    color.setPixelFormat(format);
    color.setBlendingEnabled(true);
    color.setSourceRGBBlendFactor(MTLBlendFactor::One);
    color.setSourceAlphaBlendFactor(MTLBlendFactor::One);
    color.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    color.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .map_err(|e| anyhow!("Metal plane pipeline: {e}"))
}

fn draw(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    texture: &Texture,
    place: [f32; 4],
    modes: [u32; 2],
) {
    // SAFETY: The shader consumes texture zero and copies a float4 and a
    // uint2 from these two fragment slots. A single triangle needs no buffers.
    unsafe {
        encoder.setFragmentTexture_atIndex(Some(texture), 0);
        encoder.setFragmentBytes_length_atIndex(
            NonNull::from(&place).cast(),
            size_of_val(&place),
            0,
        );
        encoder.setFragmentBytes_length_atIndex(
            NonNull::from(&modes).cast(),
            size_of_val(&modes),
            1,
        );
        encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
    }
}

pub fn check_planes() -> Result<String> {
    autoreleasepool(|_| {
        let device = MTLCreateSystemDefaultDevice().context("No Metal device found")?;
        let queue = device.newCommandQueue().context("Metal plane queue")?;
        let library = device
            .newLibraryWithSource_options_error(
                &NSString::from_str(concat!(
                    "#define CAUSEWAY_PLANE_TEST 1\n",
                    include_str!("draw.metal")
                )),
                None,
            )
            .map_err(|e| anyhow!("Metal plane compiler: {e}"))?;
        let sdr = pipeline(&device, &library, MTLPixelFormat::RGBA8Unorm)?;
        let hdr = pipeline(&device, &library, MTLPixelFormat::RGB10A2Unorm)?;
        let mut checked = 0;
        let mut passes = 0;
        for case in CASES {
            let mut target = Target::plane(&device, case)?;
            let size = [case.width(), case.height()];
            let format = target.texture.pixelFormat();
            let scene = source(&device, format, case.scene_size(), &case.background())?;
            let overlay = source(
                &device,
                MTLPixelFormat::RGBA8Unorm,
                case.overlay_size(),
                &case.overlay(),
            )?;
            let (pipeline, white) = if case == Case::Hdr {
                (&hdr, WHITE)
            } else {
                (&sdr, 0.0)
            };
            let [width, height] = size.map(|n| n as f32);
            let ui_height = if case == Case::Centred {
                case.overlay_size()[1] as f32
            } else {
                height
            };
            let filters: &[(bool, bool)] = match case {
                Case::Smaller | Case::Ultrawide => &[(true, true), (false, true)],
                Case::Hdr => &[(true, true), (true, false)],
                Case::Centred => &[(true, true)],
            };
            for &(area, premult) in filters {
                let command = queue.commandBuffer().context("Metal plane command")?;
                let pass = MTLRenderPassDescriptor::renderPassDescriptor();
                // SAFETY: Same format as the pipeline. The first draw is
                // opaque. The overlay must preserve uncovered scene pixels.
                let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
                color.setTexture(Some(&target.texture));
                color.setLoadAction(MTLLoadAction::Clear);
                color.setStoreAction(MTLStoreAction::Store);
                let encoder = command
                    .renderCommandEncoderWithDescriptor(&pass)
                    .context("Metal plane encoder")?;
                encoder.setRenderPipelineState(pipeline);
                draw(
                    &encoder,
                    &scene,
                    [width, height, 0.0, 0.0],
                    [u32::from(area), 0],
                );
                draw(
                    &encoder,
                    &overlay,
                    [width, ui_height, (height - ui_height) * 0.5, white],
                    [u32::from(area), u32::from(premult)],
                );
                encoder.endEncoding();
                // Both output widths have a 256-byte aligned row pitch.
                let bytes = target.readback(&command)?;
                ensure!(
                    bytes.len() == case.count() * 4,
                    "Unexpected Metal plane pitch"
                );
                let pixels = bytes
                    .chunks_exact(4)
                    .map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
                    .collect::<Vec<_>>();
                case.verify(&pixels, area, premult).map_err(|error| {
                    anyhow!("Metal planes (area={area}, premult={premult}): {error}")
                })?;
                checked += case.count();
                passes += 1;
            }
        }
        ensure!(
            checked == 20992 && passes == 7,
            "Incomplete Metal composition check"
        );
        Ok(format!(
            "{checked} composited pixels matched across {passes} passes."
        ))
    })
}

#[cfg(test)]
#[test]
#[ignore = "requires Metal"]
fn native_compositor_matches_reference() {
    assert_eq!(
        check_planes().unwrap(),
        "20992 composited pixels matched across 7 passes."
    );
}
