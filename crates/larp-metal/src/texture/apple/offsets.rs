//! Native equivalent of the translated sample-offset cases. This is an
//! independent Metal kernel, sharing only data and the CPU oracle with
//! the D3D12 probe. Both paths use the same mip offsets and row pitches.
use super::*;
use larp_formats::sampling::{
    self, CASES, GRADIENT_CASES, GRADIENT_RESULTS, LANES, MIPS, PITCH, RESULTS, SIDE, STRIDE,
};

const TOTAL: usize = RESULTS + GRADIENT_RESULTS;

const _: () =
    assert!(CASES == 13 && GRADIENT_CASES == 12 && LANES == 32 && SIDE == 16 && MIPS == 4);

fn texture(
    device: &ProtocolObject<dyn MTLDevice>,
    format: MTLPixelFormat,
    mips: usize,
) -> Result<Obj<dyn MTLTexture>> {
    let desc = MTLTextureDescriptor::new();
    desc.setStorageMode(MTLStorageMode::Private);
    desc.setUsage(MTLTextureUsage::ShaderRead);
    desc.setPixelFormat(format);
    // SAFETY: at most four levels of a 16x16 single-sample texture.
    unsafe {
        desc.setTextureType(MTLTextureType::Type2D);
        desc.setWidth(SIDE);
        desc.setHeight(SIDE);
        desc.setMipmapLevelCount(mips);
    }
    device
        .newTextureWithDescriptor(&desc)
        .context("Metal sample texture")
}

pub fn check_sampling() -> Result<String> {
    autoreleasepool(|_| {
        let device = MTLCreateSystemDefaultDevice().context("No Metal device found")?;
        let source = NSString::from_str(include_str!("../sample.metal"));
        let library = device
            .newLibraryWithSource_options_error(&source, None)
            .map_err(|e| anyhow!("Metal sampling compiler: {e}"))?;
        let function = library
            .newFunctionWithName(&NSString::from_str("sample_offsets"))
            .context("Missing sample_offsets kernel")?;
        let pipeline = device
            .newComputePipelineStateWithFunction_error(&function)
            .map_err(|e| anyhow!("Metal sampling pipeline: {e}"))?;
        ensure!(
            pipeline.maxTotalThreadsPerThreadgroup() >= LANES,
            "Metal sampling needs 32 threads"
        );
        let image = texture(&device, MTLPixelFormat::R32Float, MIPS.into())?;
        let depth = texture(&device, MTLPixelFormat::Depth32Float, 1)?;
        let mut words = sampling::input();
        words.resize(words.len() + GRADIENT_RESULTS, f32::NAN.to_bits());
        let bytes = size_of_val(words.as_slice());
        let shared = device
            .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
            .context("Metal sampling buffer")?;
        let output = STRIDE * usize::from(MIPS) * 4;
        ensure!(output + TOTAL * 4 == bytes, "unexpected sample footprint");
        // SAFETY: Metal aligns shared storage for u32. Copy the padded
        // mips and the disjoint poisoned result slots before submitting.
        unsafe {
            shared
                .contents()
                .cast::<u32>()
                .as_ptr()
                .copy_from_nonoverlapping(words.as_ptr(), words.len())
        }
        let queue = device.newCommandQueue().context("Metal sampling queue")?;
        let command = queue.commandBuffer().context("Metal sampling commands")?;
        let blit = command
            .blitCommandEncoder()
            .context("Metal sampling uploads")?;
        for (target, count) in [(&image, usize::from(MIPS)), (&depth, 1)] {
            for mip in 0..count {
                let extent = MTLSize {
                    width: SIDE >> mip,
                    height: SIDE >> mip,
                    depth: 1,
                };
                // SAFETY: whole subresources, 256-byte rows and aligned
                // offsets. Level zero contains normalized depth values.
                unsafe {
                    blit.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                        &shared, mip * STRIDE * 4, PITCH * 4, 0, extent,
                        target, 0, mip, MTLOrigin {x: 0, y: 0, z: 0});
                }
            }
        }
        blit.endEncoding();
        let compute = command
            .computeCommandEncoder()
            .context("Metal sampling encoder")?;
        compute.setComputePipelineState(&pipeline);
        // SAFETY: both textures are tracked by this queue, and every
        // thread writes one slot in each of the 25 result rows.
        unsafe {
            compute.setTexture_atIndex(Some(&image), 0);
            compute.setTexture_atIndex(Some(&depth), 1);
            compute.setBuffer_offset_atIndex(Some(&shared), output, 0);
        }
        let line = |width| MTLSize {
            width,
            height: 1,
            depth: 1,
        };
        compute.dispatchThreadgroups_threadsPerThreadgroup(line(1), line(LANES));
        compute.endEncoding();
        complete(&command)?;
        // SAFETY: all words were initialized, and the GPU finished writing
        // the last TOTAL floats of the shared buffer at a 256-byte boundary.
        let observed = unsafe {
            shared
                .contents()
                .cast::<u8>()
                .as_ptr()
                .add(output)
                .cast::<[f32; TOTAL]>()
                .read()
        };
        let (offsets, gradients) = observed.split_at(RESULTS);
        if let Some((case, lane, got, want)) = sampling::mismatch(offsets.try_into().unwrap()) {
            anyhow::bail!(
                "Metal sample offset case {case} lane {lane} gave {got}, expected {want}"
            );
        }
        if let Some((case, lane, got, want)) =
            sampling::gradient_mismatch(gradients.try_into().unwrap(), true)
        {
            anyhow::bail!("Metal gradient case {case} lane {lane} gave {got}, expected {want}");
        }
        Ok(format!(
            "{RESULTS} sample offset values matched across {CASES} cases. {GRADIENT_RESULTS} gradient values matched across {GRADIENT_CASES} cases."
        ))
    })
}

#[test]
#[ignore = "requires a Metal device and runtime compiler"]
fn gpu_sample_offsets() {
    println!("{}", check_sampling().unwrap());
}
