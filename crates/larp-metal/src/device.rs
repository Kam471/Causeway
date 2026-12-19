//! A synchronous diagnostic, run off the UI thread. All inputs are synthetic.
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use crate::measure::{Timings, measure};

use anyhow::{Context, Result, anyhow, ensure};
use objc2::rc::autoreleasepool;
use objc2_foundation::NSString;
use objc2_metal::*;

use crate::fixture::{Fixture, HEIGHT, PITCH, WIDTH};

// Required for MTLCreateSystemDefaultDevice in a command-line process.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {}

const KERNEL: &str = r#"
#include <metal_stdlib>
using namespace metal;
kernel void detile(device const uchar4 *pixels [[buffer(0)]],
                   device const uint *offsets [[buffer(1)]],
                   texture2d<uint, access::write> out [[texture(0)]],
                   uint2 pos [[thread_position_in_grid]]) {
    if (pos.x >= out.get_width() || pos.y >= out.get_height()) return;
    uint i = pos.y * out.get_width() + pos.x;
    out.write(uint4(pixels[offsets[i]]), pos);
}
"#;

#[derive(Debug)]
pub struct Report {
    pub device: String,
    pub unified_memory: bool,
    pub setup: Duration,
    pub timings: Timings,
}

/// Compile a compute shader, detile into a texture, blit it to a shared
/// buffer, wait for completion and compare every pixel with the Rust input.
pub fn check(warmup: usize, samples: usize) -> Result<Report> {
    autoreleasepool(|_| run(warmup, samples))
}

fn run(warmup: usize, samples: usize) -> Result<Report> {
    let start = Instant::now();
    let device = MTLCreateSystemDefaultDevice().context("No Metal device found")?;
    let library = device
        .newLibraryWithSource_options_error(&NSString::from_str(KERNEL), None)
        .map_err(|e| anyhow!("Metal compiler: {e}"))?;
    let function = library
        .newFunctionWithName(&NSString::from_str("detile"))
        .context("Missing Metal kernel")?;
    let pipeline = device
        .newComputePipelineStateWithFunction_error(&function)
        .map_err(|e| anyhow!("Metal compute pipeline: {e}"))?;
    let data = [Fixture::new(0)?, Fixture::new(255)?];
    let shared = MTLResourceOptions::StorageModeShared;
    let upload = |fixture: &Fixture| {
        // SAFETY: Metal immediately copies the non-empty, initialized input.
        unsafe {
            device.newBufferWithBytes_length_options(
                NonNull::from(fixture.tiled.as_slice()).cast(),
                fixture.tiled.len(),
                shared,
            )
        }
        .context("Metal input")
    };
    let inputs = [upload(&data[0])?, upload(&data[1])?];
    let indices = data[0].offsets.as_slice();
    // SAFETY: Both patterns have the same layout. These initialized u32 indices
    // are copied immediately, with their byte length rather than element count.
    let offsets = unsafe {
        device.newBufferWithBytes_length_options(
            NonNull::from(indices).cast(),
            std::mem::size_of_val(indices),
            shared,
        )
    }
    .context("Metal offsets")?;
    let output = device
        .newBufferWithLength_options(PITCH * HEIGHT, shared)
        .context("Metal readback buffer")?;
    // SAFETY: Fixed, valid dimensions and format. Only mip zero is used.
    let desc = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::RGBA8Uint,
            WIDTH,
            HEIGHT,
            false,
        )
    };
    desc.setUsage(MTLTextureUsage::ShaderWrite);
    desc.setStorageMode(MTLStorageMode::Private);
    let texture = device
        .newTextureWithDescriptor(&desc)
        .context("Metal texture")?;

    let queue = device.newCommandQueue().context("Metal queue")?;
    let setup = start.elapsed();
    let timings = measure(warmup, samples, |pattern| {
        autoreleasepool(|_| {
            let pixels = &inputs[pattern];
            let command = queue.commandBuffer().context("Metal command buffer")?;
            let compute = command
                .computeCommandEncoder()
                .context("Metal compute encoder")?;
            compute.setComputePipelineState(&pipeline);
            // SAFETY: Slots and types match KERNEL. The kernel skips partial groups'
            // extra threads. Fixture::new checks every lookup into pixels. Resources
            // stay alive until the command completes.
            unsafe {
                compute.setBuffer_offset_atIndex(Some(pixels), 0, 0);
                compute.setBuffer_offset_atIndex(Some(&offsets), 0, 1);
                compute.setTexture_atIndex(Some(&texture), 0);
            }
            compute.dispatchThreadgroups_threadsPerThreadgroup(
                MTLSize {
                    width: WIDTH.div_ceil(8),
                    height: HEIGHT.div_ceil(8),
                    depth: 1,
                },
                MTLSize {
                    width: 8,
                    height: 8,
                    depth: 1,
                },
            );
            compute.endEncoding();
            let blit = command.blitCommandEncoder().context("Metal blit encoder")?;
            // SAFETY: Full 2D texture, aligned pitch >= width * 4, buffer of exactly
            // pitch * height bytes. Both encoders use tracked resources on one queue.
            unsafe {
                blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
            &texture, 0, 0, MTLOrigin { x: 0, y: 0, z: 0 },
            MTLSize { width: WIDTH, height: HEIGHT, depth: 1 }, &output, 0, PITCH, 0,
        );
            }
            blit.endEncoding();
            command.commit();
            command.waitUntilCompleted();
            ensure!(
                command.status() == MTLCommandBufferStatus::Completed,
                "Metal command failed: {:?}",
                command.error()
            );
            // SAFETY: The shared allocation is still alive and no longer in use by
            // the GPU. Metal zero-initializes new buffers, including row padding.
            let readback = unsafe {
                std::slice::from_raw_parts(output.contents().cast::<u8>().as_ptr(), PITCH * HEIGHT)
            };
            data[pattern].verify(readback)
        })
    })?;
    Ok(Report {
        device: device.name().to_string(),
        unified_memory: device.hasUnifiedMemory(),
        setup,
        timings,
    })
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let t = &self.timings;
        let ms = |d: Duration| d.as_secs_f64() * 1_000.0;
        writeln!(
            f,
            "{} (unified memory: {})",
            self.device, self.unified_memory
        )?;
        writeln!(
            f,
            "Synthetic {WIDTH}×{HEIGHT} RGBA8 transfers. All {} pixels matched on every pass.",
            WIDTH * HEIGHT
        )?;
        writeln!(
            f,
            "Setup {:.3} ms, first transfer {:.3} ms, {} warmups",
            ms(self.setup),
            ms(t.transfers[0]),
            t.warmup
        )?;
        write!(
            f,
            "{} timed transfers, wall time in ms (includes CPU check)\np50 {:.3}, p95 {:.3}, p99 {:.3}, max {:.3}",
            t.transfers.len() - t.warmup - 1,
            ms(t.p50),
            ms(t.p95),
            ms(t.p99),
            ms(t.worst)
        )
    }
}

#[test]
#[ignore = "requires a Metal device and the runtime shader compiler"]
fn gpu_matches_reference() {
    println!("{}", check(2, 10).unwrap());
}
