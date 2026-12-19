//! Offscreen rasterization only. This fixture deliberately uses two passes
//! so the second one must preserve the first pass's stored pixels.
use std::ptr::NonNull;

use anyhow::{Context, Result, anyhow};
use objc2::rc::autoreleasepool;
use objc2_foundation::NSString;
use objc2_metal::*;

use crate::fixture::{HEIGHT, WIDTH, image};
use crate::target::Target;

const DRAW: &str = r#"
#include <metal_stdlib>
using namespace metal;
vertex float4 rect_vertex(constant float2 *vertices [[buffer(0)]], uint i [[vertex_id]]) {
    return float4(vertices[i], 0, 1);
}
fragment uint4 rect_pixel(float4 position [[position]], constant uint &mask [[buffer(0)]]) {
    uint2 p = uint2(position.xy);
    return uint4(p.x ^ mask, p.y, p.x ^ p.y, 255);
}
"#;

/// Draw two triangles from the layer's rectangle expansion. The six vertices
/// are pairs of little-endian f32 clip-space coordinates. Return the device
/// name after checking every pixel, without collecting any timing samples.
pub fn draw_rect(vertices: &[u8; 48]) -> Result<String> {
    autoreleasepool(|_| {
        let device = MTLCreateSystemDefaultDevice().context("No Metal device found")?;
        let library = device
            .newLibraryWithSource_options_error(&NSString::from_str(DRAW), None)
            .map_err(|e| anyhow!("Metal compiler: {e}"))?;
        let vertex = library
            .newFunctionWithName(&NSString::from_str("rect_vertex"))
            .context("Missing Metal vertex shader")?;
        let fragment = library
            .newFunctionWithName(&NSString::from_str("rect_pixel"))
            .context("Missing Metal fragment shader")?;
        let desc = MTLRenderPipelineDescriptor::new();
        desc.setVertexFunction(Some(&vertex));
        desc.setFragmentFunction(Some(&fragment));
        // SAFETY: Color attachment zero exists on every Metal device.
        unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) }
            .setPixelFormat(MTLPixelFormat::RGBA8Uint);
        let pipeline = device
            .newRenderPipelineStateWithDescriptor_error(&desc)
            .map_err(|e| anyhow!("Metal render pipeline: {e}"))?;
        let mut target = Target::new(&device, MTLTextureUsage::RenderTarget)?;
        let queue = device.newCommandQueue().context("Metal queue")?;
        let command = queue.commandBuffer().context("Metal command buffer")?;
        let split = WIDTH / 2;
        for (x, width, mask, load) in [
            (0, split, 0u32, MTLLoadAction::Clear),
            (split, WIDTH - split, 255u32, MTLLoadAction::Load),
        ] {
            let pass = MTLRenderPassDescriptor::renderPassDescriptor();
            // SAFETY: Same attachment index and pixel format as the pipeline.
            let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
            color.setTexture(Some(&target.texture));
            color.setLoadAction(load);
            color.setStoreAction(MTLStoreAction::Store);
            let encoder = command
                .renderCommandEncoderWithDescriptor(&pass)
                .context("Metal render encoder")?;
            encoder.setRenderPipelineState(&pipeline);
            encoder.setScissorRect(MTLScissorRect {
                x,
                y: 0,
                width,
                height: HEIGHT,
            });
            // SAFETY: Metal copies both byte slices into slot zero of their
            // respective stages. Exactly six float2 values and one uint match
            // DRAW. The draw uses only vertex indices zero through five.
            unsafe {
                encoder.setVertexBytes_length_atIndex(
                    NonNull::from(vertices).cast(),
                    vertices.len(),
                    0,
                );
                encoder.setFragmentBytes_length_atIndex(
                    NonNull::from(&mask).cast(),
                    std::mem::size_of_val(&mask),
                    0,
                );
                encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 6);
            }
            encoder.endEncoding();
        }
        let expected = image(|x| if (x as usize) < split { 0 } else { 255 });
        target.finish(&command, &expected)?;
        Ok(device.name().to_string())
    })
}
