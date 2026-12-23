//! A GPU-only bridge for a writable uint texture sampled as packed light.
//! Reuse the private buffer across updates. No read-write format alias or
//! readback is required to use the texture in a later encoder.
use super::*;
use crate::texture::lighting::{self, ROUNDS, TEXELS};

pub struct PackedLight {
    plan: Plan,
    written: Obj<dyn MTLTexture>,
    sampled: Obj<dyn MTLTexture>,
    scratch: Obj<dyn MTLBuffer>,
}

impl PackedLight {
    /// Supply the DXGI R32_UINT description of the written texture.
    pub fn new(device: &ProtocolObject<dyn MTLDevice>, desc: TextureDesc) -> Result<Self> {
        let plan = lighting::alias_plan(desc)?;
        ensure!(
            plan.staging_len() <= device.maxBufferLength(),
            "packed light scratch exceeds the Metal buffer limit"
        );
        let written = private_texture(
            device,
            &plan,
            desc.format,
            MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite,
        )?;
        let sampled = private_texture(device, &plan, 67, MTLTextureUsage::ShaderRead)?;
        let scratch = device
            .newBufferWithLength_options(plan.staging_len(), MTLResourceOptions::StorageModePrivate)
            .context("Metal packed light scratch")?;
        Ok(Self {
            plan,
            written,
            sampled,
            scratch,
        })
    }

    pub fn written(&self) -> &ProtocolObject<dyn MTLTexture> {
        &self.written
    }

    pub fn sampled(&self) -> &ProtocolObject<dyn MTLTexture> {
        &self.sampled
    }

    /// Record between the last writer and first reader. Separate encoders
    /// let Metal track the scratch buffer dependency without a CPU fence.
    ///
    /// # Safety
    /// Use a recording command buffer from the same device. End previous
    /// encoders first. Keep all uses on one tracked queue and retain these
    /// resources through completion.
    pub unsafe fn encode_copy(&self, command: &ProtocolObject<dyn MTLCommandBuffer>) -> Result<()> {
        encode_blit(command, &self.plan, &self.written, &self.scratch, false)?;
        encode_blit(command, &self.plan, &self.sampled, &self.scratch, true)
    }
}

fn kernel(
    device: &ProtocolObject<dyn MTLDevice>,
    library: &ProtocolObject<dyn MTLLibrary>,
    name: &str,
) -> Result<Obj<dyn MTLComputePipelineState>> {
    let f = library
        .newFunctionWithName(&NSString::from_str(name))
        .with_context(|| format!("Missing Metal lighting kernel {name}"))?;
    let pipeline = device
        .newComputePipelineStateWithFunction_error(&f)
        .map_err(|e| anyhow!("{name}: {e}"))?;
    ensure!(
        pipeline.maxTotalThreadsPerThreadgroup() >= 64,
        "lighting needs 64 threads per group"
    );
    Ok(pipeline)
}

/// Exercise three writes and reads of every mip in one command buffer
/// before mapping an independent shared output. Compare every component.
pub fn check_lighting() -> Result<String> {
    autoreleasepool(|_| {
        let device = MTLCreateSystemDefaultDevice().context("No Metal device found")?;
        let light = PackedLight::new(&device, lighting::fixture())?;
        let source = NSString::from_str(include_str!("../sample.metal"));
        let library = device
            .newLibraryWithSource_options_error(&source, None)
            .map_err(|e| anyhow!("Metal lighting compiler: {e}"))?;
        let writer = kernel(&device, &library, "light_write")?;
        let reader = kernel(&device, &library, "light_read")?;
        let bytes = TEXELS * size_of::<[u32; 4]>();
        let results = device
            .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
            .context("Metal packed light results")?;
        // SAFETY: this shared buffer is newly allocated. Poison it so a
        // missing write cannot accidentally pass, including texel zero.
        unsafe {
            results
                .contents()
                .cast::<u8>()
                .as_ptr()
                .write_bytes(0xff, bytes)
        };
        let queue = device.newCommandQueue().context("Metal lighting queue")?;
        let command = queue.commandBuffer().context("Metal lighting command")?;
        let tile = |width, height| MTLSize {
            width,
            height,
            depth: 1,
        };
        for round in 0..ROUNDS {
            let dispatches = lighting::dispatches(&light.plan, round)?;
            for read in [false, true] {
                let (pipeline, texture) = if read {
                    // SAFETY: the preceding writer has ended. Both views,
                    // the buffer and the command use this one queue.
                    unsafe { light.encode_copy(&command)? };
                    (&reader, light.sampled())
                } else {
                    (&writer, light.written())
                };
                let compute = command
                    .computeCommandEncoder()
                    .context("Metal lighting encoder")?;
                compute.setComputePipelineState(pipeline);
                // SAFETY: both kernels take a 2D texture at zero. Only the
                // reader writes results. Every mip uses its own checked range.
                unsafe {
                    compute.setTexture_atIndex(Some(texture), 0);
                    if read {
                        compute.setBuffer_offset_atIndex(Some(&results), 0, 1);
                    }
                }
                for block in &dispatches {
                    let [width, height, _, _] = *block;
                    // SAFETY: one copied uint4, alive through the call.
                    unsafe {
                        compute.setBytes_length_atIndex(
                            NonNull::from(block).cast(),
                            size_of_val(block),
                            0,
                        );
                    }
                    compute.dispatchThreadgroups_threadsPerThreadgroup(
                        tile(width as usize / 8, height as usize / 8),
                        tile(8, 8),
                    );
                }
                compute.endEncoding();
            }
        }
        complete(&command)?;
        // SAFETY: Metal aligns the shared buffer to at least u32, all
        // bytes were initialized, and no GPU writes remain outstanding.
        lighting::verify(unsafe {
            std::slice::from_raw_parts(results.contents().cast::<[u32; 4]>().as_ptr(), TEXELS)
        })?;
        Ok(format!(
            "{TEXELS} packed light texels matched across 3 mips and {ROUNDS} writes."
        ))
    })
}

#[test]
#[ignore = "requires a Metal device and runtime compiler"]
fn gpu_packed_lighting() {
    println!("{}", check_lighting().unwrap());
}
