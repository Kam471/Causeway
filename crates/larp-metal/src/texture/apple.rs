//! A private, shader-readable texture plus a reusable shared transfer buffer.
//! Staging is synchronous for now. A single owner may reuse the staging
//! memory only after the preceding GPU command has completed.
use std::ptr::NonNull;

use anyhow::{Context, Result, anyhow, ensure};
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_foundation::NSString;
use objc2_metal::*;

use super::{Dimension, Plan, Region, TextureDesc, pixel_format, validation};
use crate::fixture::{HEIGHT, WIDTH};
use crate::target::{Target, complete};

type Obj<T> = Retained<ProtocolObject<T>>;

mod lighting;
mod offsets;
pub use offsets::check_sampling;
pub use lighting::{PackedLight, check_lighting};

fn private_texture(
    device: &ProtocolObject<dyn MTLDevice>,
    plan: &Plan,
    format: u32,
    usage: MTLTextureUsage,
) -> Result<Obj<dyn MTLTexture>> {
    let desc = plan.description();
    let descriptor = MTLTextureDescriptor::new();
    descriptor.setStorageMode(MTLStorageMode::Private);
    descriptor.setUsage(usage);
    descriptor.setPixelFormat(pixel_format(format));
    // SAFETY: Plan bounds the dimensions, array length and mip levels
    // before any Apple API calls. All textures are single-sampled.
    unsafe {
        descriptor.setWidth(desc.width as usize);
        descriptor.setHeight(desc.height as usize);
        if desc.dimension == Dimension::Tex3d {
            descriptor.setTextureType(MTLTextureType::Type3D);
            descriptor.setDepth(desc.depth_or_array as usize);
        } else if desc.depth_or_array > 1 {
            descriptor.setTextureType(MTLTextureType::Type2DArray);
            descriptor.setArrayLength(desc.depth_or_array as usize);
        } else {
            descriptor.setTextureType(MTLTextureType::Type2D);
        }
        descriptor.setMipmapLevelCount(plan.layout.mips.len());
    }
    let texture = device
        .newTextureWithDescriptor(&descriptor)
        .context("Metal texture allocation")?;
    Ok(texture)
}

/// Record a whole-resource copy using a validated layout. Callers keep
/// both resources live and use one tracked command queue.
fn encode_blit(
    command: &ProtocolObject<dyn MTLCommandBuffer>,
    plan: &Plan,
    texture: &ProtocolObject<dyn MTLTexture>,
    staging: &ProtocolObject<dyn MTLBuffer>,
    upload: bool,
) -> Result<()> {
    let blit = command.blitCommandEncoder().context("Metal texture blit")?;
    for region in plan.regions() {
        let [width, height, depth] = region.extent;
        let extent = MTLSize {
            width,
            height,
            depth,
        };
        let origin = MTLOrigin { x: 0, y: 0, z: 0 };
        let image = if plan.desc.dimension == Dimension::Tex3d {
            region.image_pitch
        } else {
            0
        };
        // SAFETY: each whole mip has a checked subrange of staging.
        // Array layers are separate copies. Only 3D uses a depth pitch.
        // The blit and staging resources live through complete().
        unsafe {
            if upload {
                blit.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                    staging, region.offset, region.pitch, image, extent,
                    texture, region.slice, region.level, origin);
            } else {
                blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                    texture, region.slice, region.level, origin, extent,
                    staging, region.offset, region.pitch, image);
            }
        }
    }
    blit.endEncoding();
    Ok(())
}

pub struct ResidentTexture {
    plan: Plan,
    texture: Obj<dyn MTLTexture>,
    staging: Obj<dyn MTLBuffer>,
    queue: Obj<dyn MTLCommandQueue>,
}

impl ResidentTexture {
    pub fn new(queue: &Obj<dyn MTLCommandQueue>, desc: TextureDesc) -> Result<Self> {
        let plan = Plan::new(desc)?;
        let device = queue.device();
        ensure!(
            plan.staging_len() <= device.maxBufferLength(),
            "Metal staging size exceeds max buffer length"
        );
        if plan.layout.desc.block == 4 {
            ensure!(
                device.supportsBCTextureCompression(),
                "Metal device has no BC texture support"
            );
        }
        let texture = private_texture(&device, &plan, desc.format, MTLTextureUsage::ShaderRead)?;
        let staging = device
            .newBufferWithLength_options(plan.staging_len(), MTLResourceOptions::StorageModeShared)
            .context("Metal texture staging allocation")?;
        // SAFETY: exclusive access to a fresh, shared allocation. Initialize
        // padding as well as texels so later readback slices are fully valid.
        unsafe {
            staging
                .contents()
                .cast::<u8>()
                .as_ptr()
                .write_bytes(0, plan.staging_len())
        };
        Ok(Self {
            plan,
            texture,
            staging,
            queue: queue.clone(),
        })
    }

    /// Use this texture in later commands on the same queue. Keep the
    /// standard tracked hazard mode when handing off to a render encoder.
    pub fn texture(&self) -> &ProtocolObject<dyn MTLTexture> {
        &self.texture
    }

    /// Detile directly into shared memory and populate the complete texture.
    pub fn upload(&mut self, tiled: &[u8]) -> Result<()> {
        // SAFETY: private staging, no submitted transfer is in flight.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(
                self.staging.contents().cast::<u8>().as_ptr(),
                self.plan.staging_len(),
            )
        };
        self.plan.detile(tiled, bytes)?;
        self.transfer(true)
    }

    /// Download active rows and return them to their original tiled layout.
    pub fn download(&mut self, tiled: &mut [u8]) -> Result<()> {
        ensure!(
            tiled.len() as u64 >= self.plan.tiled_len(),
            "short tiled destination"
        );
        self.transfer(false)?;
        self.plan.tile(self.bytes(), tiled)
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: initialized shared memory, retained for this borrow.
        // Another transfer needs &mut self, and all transfers wait.
        unsafe {
            std::slice::from_raw_parts(
                self.staging.contents().cast::<u8>().as_ptr(),
                self.plan.staging_len(),
            )
        }
    }

    fn transfer(&mut self, upload: bool) -> Result<()> {
        let command = self
            .queue
            .commandBuffer()
            .context("Metal texture command")?;
        encode_blit(&command, &self.plan, &self.texture, &self.staging, upload)?;
        complete(&command)
    }
}

fn sampling_pipeline(
    device: &ProtocolObject<dyn MTLDevice>,
) -> Result<Obj<dyn MTLRenderPipelineState>> {
    let source = NSString::from_str(include_str!("sample.metal"));
    let library = device
        .newLibraryWithSource_options_error(&source, None)
        .map_err(|e| anyhow!("Metal array compiler: {e}"))?;
    let vertex = library
        .newFunctionWithName(&NSString::from_str("sample_vertex"))
        .context("Missing sample_vertex")?;
    let fragment = library
        .newFunctionWithName(&NSString::from_str("read_array"))
        .context("Missing read_array")?;
    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setVertexFunction(Some(&vertex));
    descriptor.setFragmentFunction(Some(&fragment));
    // SAFETY: Metal always exposes color attachment zero.
    unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) }
        .setPixelFormat(MTLPixelFormat::RGBA8Uint);
    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .map_err(|e| anyhow!("Metal texture sampling pipeline: {e}"))
}

fn render(
    source: &ResidentTexture,
    pipeline: &ProtocolObject<dyn MTLRenderPipelineState>,
    target: &mut Target,
    seed: u8,
) -> Result<()> {
    ensure!(
        source.plan.desc.format == 30
            && source.plan.desc.depth_or_array == 3
            && source.plan.layout.mips.len() >= 3,
        "array draw requires a three-layer RGBA8Uint mip chain"
    );
    let regions = source.plan.regions();
    let parts: [&Region; 2] = [&regions[0], &regions[2 * source.plan.layout.mips.len() + 2]];
    let command = source.queue.commandBuffer().context("Metal array draw")?;
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    // SAFETY: matches the pipeline attachment above.
    let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
    color.setTexture(Some(&target.texture));
    color.setLoadAction(MTLLoadAction::Clear);
    color.setStoreAction(MTLStoreAction::Store);
    let encoder = command
        .renderCommandEncoderWithDescriptor(&pass)
        .context("Metal array render encoder")?;
    encoder.setRenderPipelineState(pipeline);
    // SAFETY: the shader reads slot zero as a 2D array of unsigned texels.
    unsafe { encoder.setFragmentTexture_atIndex(Some(source.texture()), 0) };
    let split = WIDTH / 2;
    for (x, width, region) in [(0, split, parts[0]), (split, WIDTH - split, parts[1])] {
        encoder.setScissorRect(MTLScissorRect {
            x,
            y: 0,
            width,
            height: HEIGHT,
        });
        let params = [region.slice as u32, region.level as u32];
        // SAFETY: the two initialized u32 values are copied by Metal. They
        // select an existing layer and mip. Vertex IDs range from 0 to 2.
        unsafe {
            encoder.setFragmentBytes_length_atIndex(
                NonNull::from(&params).cast(),
                size_of_val(&params),
                0,
            );
            encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
        }
    }
    encoder.endEncoding();
    target.finish(&command, &validation::reference(parts, seed))
}

/// Rebind two differently sized arrays, exercise mip tails and volumes,
/// and verify BC block copies on devices where Metal supports them.
pub fn check_textures() -> Result<String> {
    autoreleasepool(|_| {
        let device = MTLCreateSystemDefaultDevice().context("No Metal device found")?;
        let queue = device.newCommandQueue().context("Metal texture queue")?;
        let pipeline = sampling_pipeline(&device)?;
        let mut target = Target::new(&device, MTLTextureUsage::RenderTarget)?;
        let bc = device.supportsBCTextureCompression();
        let mut count = 0;
        for desc in validation::cases() {
            if super::format(desc.format).is_some_and(|f| f.block == 4) && !bc {
                continue;
            }
            let mut resident = ResidentTexture::new(&queue, desc)
                .with_context(|| format!("Create Metal texture {desc:?}"))?;
            for seed in [0, 255] {
                let mut tiled = validation::fixture(&resident.plan, seed)?;
                resident.upload(&tiled).context("Metal mip upload")?;
                if desc.format == 30 {
                    render(&resident, &pipeline, &mut target, seed)
                        .context("Metal array sampling")?;
                }
                // A missing download must not pass by re-reading the upload.
                // SAFETY: upload and render have both finished, and private
                // staging is not accessible by any other command.
                unsafe {
                    resident
                        .staging
                        .contents()
                        .cast::<u8>()
                        .as_ptr()
                        .write_bytes(0xa5, resident.plan.staging_len())
                };
                tiled.fill(0);
                resident
                    .download(&mut tiled)
                    .context("Metal mip download")?;
                validation::verify(&resident.plan, resident.bytes(), seed)
                    .with_context(|| format!("DXGI format {}, pattern {seed}", desc.format))?;
                let mut checked = vec![0; resident.plan.staging_len()];
                resident.plan.detile(&tiled, &mut checked)?;
                validation::verify(&resident.plan, &checked, seed).context("tiled writeback")?;
                count += resident.plan.regions().len();
            }
        }
        let blocks = if bc {
            "BC1 and BC7 included"
        } else {
            "BC unavailable, skipped"
        };
        Ok(format!(
            "{} · {count} subresources matched, including array sampling and volume transfers. {blocks}.",
            device.name()
        ))
    })
}

#[test]
#[ignore = "requires a Metal device and runtime compiler"]
fn gpu_mip_arrays_and_volumes() {
    println!("{}", check_textures().unwrap());
}
