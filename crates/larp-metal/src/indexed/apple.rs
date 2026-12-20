//! Offscreen validation of draw-indexed argument conversion, vertex and
//! instance addressing, render state changes and multisample resolves.
use std::{mem::size_of_val, ptr::NonNull};

use anyhow::{Context, Result, anyhow, ensure};
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_foundation::NSString;
use objc2_metal::*;

mod compute;
use super::{IndexedBatch, Indices, generated, scene};
use crate::fixture::{HEIGHT, WIDTH};
use crate::target::Target;

const _: () =
    assert!(IndexedBatch::STRIDE == size_of::<MTLDrawIndexedPrimitivesIndirectArguments>());
const DEPTH: MTLPixelFormat = MTLPixelFormat::Depth32Float_Stencil8;

type Device = ProtocolObject<dyn MTLDevice>;
type Buffer = ProtocolObject<dyn MTLBuffer>;
type Texture = ProtocolObject<dyn MTLTexture>;
type Pipeline = ProtocolObject<dyn MTLRenderPipelineState>;
type DepthState = ProtocolObject<dyn MTLDepthStencilState>;

fn upload(device: &Device, bytes: &[u8]) -> Result<Retained<Buffer>> {
    ensure!(!bytes.is_empty(), "empty Metal draw buffer");
    // SAFETY: Metal copies the whole initialized slice before returning.
    unsafe {
        device.newBufferWithBytes_length_options(
            NonNull::from(bytes).cast(),
            bytes.len(),
            MTLResourceOptions::StorageModeShared,
        )
    }
    .context("Metal draw buffer")
}

fn attachment(
    device: &Device,
    format: MTLPixelFormat,
    samples: usize,
) -> Result<Retained<Texture>> {
    // SAFETY: One mip, fixed positive size and a renderable color or depth
    // format. Only sample counts reported by this device reach this function.
    let desc = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            format, WIDTH, HEIGHT, false,
        )
    };
    desc.setUsage(MTLTextureUsage::RenderTarget);
    desc.setStorageMode(MTLStorageMode::Private);
    if samples > 1 {
        desc.setTextureType(MTLTextureType::Type2DMultisample);
        // SAFETY: The texture type is multisampled, with one mip and slice.
        unsafe { desc.setSampleCount(samples) };
    }
    device
        .newTextureWithDescriptor(&desc)
        .context("Metal render attachment")
}

fn pipeline(
    device: &Device,
    library: &ProtocolObject<dyn MTLLibrary>,
    samples: usize,
) -> Result<Retained<Pipeline>> {
    let shader = |name| {
        library
            .newFunctionWithName(&NSString::from_str(name))
            .with_context(|| format!("Missing Metal shader {name}"))
    };
    let vertex = shader("indexed_vertex")?;
    let fragment = shader("indexed_pixel")?;
    let desc = MTLRenderPipelineDescriptor::new();
    desc.setVertexFunction(Some(&vertex));
    desc.setFragmentFunction(Some(&fragment));
    desc.setRasterSampleCount(samples);
    desc.setDepthAttachmentPixelFormat(DEPTH);
    desc.setStencilAttachmentPixelFormat(DEPTH);
    // SAFETY: The render pass binds color attachment zero.
    let color = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
    color.setPixelFormat(MTLPixelFormat::RGBA8Unorm);
    color.setBlendingEnabled(true);
    color.setSourceRGBBlendFactor(MTLBlendFactor::SourceAlpha);
    color.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    color.setSourceAlphaBlendFactor(MTLBlendFactor::One);
    color.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    device
        .newRenderPipelineStateWithDescriptor_error(&desc)
        .map_err(|e| anyhow!("Metal indexed pipeline: {e}"))
}

fn depth_state(
    device: &Device,
    reverse: bool,
    write: bool,
    masked: bool,
) -> Result<Retained<DepthState>> {
    let stencil = MTLStencilDescriptor::new();
    stencil.setStencilCompareFunction(if masked {
        MTLCompareFunction::Equal
    } else {
        MTLCompareFunction::Always
    });
    stencil.setDepthStencilPassOperation(if write {
        MTLStencilOperation::Replace
    } else {
        MTLStencilOperation::Keep
    });
    let desc = MTLDepthStencilDescriptor::new();
    desc.setDepthCompareFunction(if reverse {
        MTLCompareFunction::Greater
    } else {
        MTLCompareFunction::Less
    });
    desc.setDepthWriteEnabled(write);
    desc.setFrontFaceStencil(Some(&stencil));
    desc.setBackFaceStencil(Some(&stencil));
    device
        .newDepthStencilStateWithDescriptor(&desc)
        .context("Metal depth/stencil state")
}

struct Pass<'a> {
    device: &'a Device,
    queue: &'a ProtocolObject<dyn MTLCommandQueue>,
    pipeline: Retained<Pipeline>,
    depth: Retained<Texture>,
    multisample: Option<Retained<Texture>>,
    target: Target,
}

impl Pass<'_> {
    fn render(
        &mut self,
        format: Indices,
        reverse: bool,
        kernels: Option<&compute::Kernels>,
    ) -> Result<()> {
        use scene::{CLIPS, COLOURS, DEPTHS, POSITIONS, STENCIL};

        let (mut indices, records) = scene::batch(format)?;
        ensure!(
            records.bytes().len() == CLIPS.len() * IndexedBatch::STRIDE,
            "indexed command count does not match render states"
        );
        let index_type = match format {
            Indices::U16 => MTLIndexType::UInt16,
            Indices::U32 => MTLIndexType::UInt32,
        };
        let command = self.queue.commandBuffer().context("Metal command buffer")?;
        if kernels.is_some() {
            generated::append_boundary(&mut indices, format);
        }
        let index_buffer = upload(self.device, &indices)?;
        let prepared = kernels
            .map(|gpu| {
                let bounds = generated::plan(&indices, format, reverse)?;
                gpu.encode(self.device, &command, &index_buffer, &bounds, reverse)
            })
            .transpose()?;
        let arguments = match &prepared {
            Some(generated) => generated.arguments.clone(),
            None => upload(self.device, records.bytes())?,
        };
        let depths = DEPTHS.map(|z| if reverse { 1. - z } else { z });
        let opaque = depth_state(self.device, reverse, true, false)?;
        let alpha = depth_state(self.device, reverse, false, false)?;
        let masked = depth_state(self.device, reverse, false, true)?;

        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        // SAFETY: This pass and pipeline both bind RGBA8Unorm at slot zero.
        let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        color.setLoadAction(MTLLoadAction::Clear);
        if let Some(ms) = &self.multisample {
            color.setTexture(Some(ms));
            color.setResolveTexture(Some(&self.target.texture));
            color.setStoreAction(MTLStoreAction::MultisampleResolve);
        } else {
            color.setTexture(Some(&self.target.texture));
            color.setStoreAction(MTLStoreAction::Store);
        }
        let depth = pass.depthAttachment();
        depth.setTexture(Some(&self.depth));
        depth.setClearDepth(if reverse { 0. } else { 1. });
        depth.setLoadAction(MTLLoadAction::Clear);
        depth.setStoreAction(MTLStoreAction::DontCare);
        let stencil = pass.stencilAttachment();
        stencil.setTexture(Some(&self.depth));
        stencil.setClearStencil(0);
        stencil.setLoadAction(MTLLoadAction::Clear);
        stencil.setStoreAction(MTLStoreAction::DontCare);

        let encoder = command
            .renderCommandEncoderWithDescriptor(&pass)
            .context("Metal indexed encoder")?;
        encoder.setRenderPipelineState(&self.pipeline);
        // SAFETY: The three arrays have the float2, float4 and float layouts
        // declared by indexed_vertex. Each fits in an inline Metal binding.
        // The batch validated indices and base instances against these sizes.
        unsafe {
            encoder.setVertexBytes_length_atIndex(
                NonNull::from(&POSITIONS).cast(),
                size_of_val(&POSITIONS),
                0,
            );
            encoder.setVertexBytes_length_atIndex(
                NonNull::from(&COLOURS).cast(),
                size_of_val(&COLOURS),
                1,
            );
            encoder.setVertexBytes_length_atIndex(
                NonNull::from(&depths).cast(),
                size_of_val(&depths),
                2,
            );
        }
        // Only the known-safe draws and the count-clipped sentinel
        // reach the renderer. Invalid test records are compute-only.
        let slots = (0..CLIPS.len()).chain(prepared.is_some().then_some(generated::RECORDS - 1));
        for i in slots {
            let state_slot = i.min(CLIPS.len() - 1);
            let [x, y, width, height] = CLIPS[state_slot];
            let state = match i {
                0 | 1 => &opaque,
                3 => &masked,
                _ => &alpha,
            };
            encoder.setDepthStencilState(Some(state));
            encoder.setStencilReferenceValue(STENCIL[state_slot]);
            encoder.setScissorRect(MTLScissorRect {
                x,
                y,
                width,
                height,
            });
            // SAFETY: Checked 20-byte records at four-byte aligned
            // offsets. Each nonempty draw stays inside the uploaded index
            // buffer. Both immutable buffers live until readback completes.
            unsafe {
                encoder.drawIndexedPrimitives_indexType_indexBuffer_indexBufferOffset_indirectBuffer_indirectBufferOffset(
                    MTLPrimitiveType::Triangle, index_type, &index_buffer, 0, &arguments, i * IndexedBatch::STRIDE,
                )
            };
        }
        encoder.endEncoding();
        scene::verify(self.target.readback(&command)?)?;
        if let Some(generated) = prepared {
            generated.verify(&records)?;
        }
        Ok(())
    }
}

/// Verify all supported combinations using the same CPU reference for
/// both depth directions and both index widths. Does not collect timings.
pub fn check() -> Result<String> {
    run(false)
}

/// Generate, validate and draw indirect arguments on the same GPU queue.
pub fn check_generated() -> Result<String> {
    run(true)
}

fn run(on_gpu: bool) -> Result<String> {
    autoreleasepool(|_| {
        let device = MTLCreateSystemDefaultDevice().context("No Metal device found")?;
        let queue = device.newCommandQueue().context("Metal queue")?;
        let source = if on_gpu {
            concat!("#define GPU_INDEXED 1\n", include_str!("../draw.metal"))
        } else {
            include_str!("../draw.metal")
        };
        let library = device
            .newLibraryWithSource_options_error(&NSString::from_str(source), None)
            .map_err(|e| anyhow!("Metal compiler: {e}"))?;
        let kernels = on_gpu
            .then(|| compute::Kernels::new(&device, &library))
            .transpose()?;
        let mut counts = Vec::new();
        for samples in [1, 2, 4, 8] {
            if samples != 1 && !device.supportsTextureSampleCount(samples) {
                continue;
            }
            let mut pass = Pass {
                device: &device,
                queue: &queue,
                pipeline: pipeline(&device, &library, samples)?,
                depth: attachment(&device, DEPTH, samples)?,
                multisample: (samples > 1)
                    .then(|| attachment(&device, MTLPixelFormat::RGBA8Unorm, samples))
                    .transpose()?,
                target: Target::unorm(&device)?,
            };
            for format in [Indices::U16, Indices::U32] {
                for reverse in [false, true] {
                    pass.render(format, reverse, kernels.as_ref())
                        .with_context(|| format!("{samples}× {format:?} reversed={reverse}"))?;
                }
            }
            counts.push(format!("{samples}×"));
        }
        Ok(format!(
            "{} {}indexed render cases matched on {} ({}).",
            counts.len() * 4,
            if on_gpu { "GPU-generated " } else { "" },
            device.name(),
            counts.join(", ")
        ))
    })
}
