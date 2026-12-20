//! The diagnostics use a private four-byte colour target and a shared readback
//! with padding. A new command may reuse them only after the last one finished.
use anyhow::{Context, Result, ensure};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_metal::*;

use crate::fixture::{HEIGHT, WIDTH, verify};

pub(super) struct Target {
    pub texture: Retained<ProtocolObject<dyn MTLTexture>>,
    output: Retained<ProtocolObject<dyn MTLBuffer>>,
    size: MTLSize,
    pitch: usize,
}

impl Target {
    pub fn new(device: &ProtocolObject<dyn MTLDevice>, usage: MTLTextureUsage) -> Result<Self> {
        Self::allocate(device, usage, MTLPixelFormat::RGBA8Uint, WIDTH, HEIGHT)
    }

    pub fn unorm(device: &ProtocolObject<dyn MTLDevice>) -> Result<Self> {
        Self::allocate(
            device,
            MTLTextureUsage::RenderTarget,
            MTLPixelFormat::RGBA8Unorm,
            WIDTH,
            HEIGHT,
        )
    }

    pub fn plane(
        device: &ProtocolObject<dyn MTLDevice>,
        case: larp_formats::planes::Case,
    ) -> Result<Self> {
        let format = if case == larp_formats::planes::Case::Hdr {
            MTLPixelFormat::RGB10A2Unorm
        } else {
            MTLPixelFormat::RGBA8Unorm
        };
        Self::allocate(
            device,
            MTLTextureUsage::RenderTarget,
            format,
            case.width(),
            case.height(),
        )
    }

    // Only fixed four-byte formats and test dimensions enter here.
    fn allocate(
        device: &ProtocolObject<dyn MTLDevice>,
        usage: MTLTextureUsage,
        format: MTLPixelFormat,
        width: usize,
        height: usize,
    ) -> Result<Self> {
        let size = MTLSize {
            width,
            height,
            depth: 1,
        };
        let pitch = (width * 4).next_multiple_of(256);
        let output = device
            .newBufferWithLength_options(pitch * height, MTLResourceOptions::StorageModeShared)
            .context("Metal readback buffer")?;
        // SAFETY: No command references this shared allocation yet. Initialize
        // even the padding outside the blit's active pixels before reading it.
        unsafe {
            output
                .contents()
                .cast::<u8>()
                .as_ptr()
                .write_bytes(0, pitch * height)
        };
        // SAFETY: Fixed, valid dimensions and format. Only mip zero is used.
        let desc = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                format, width, height, false,
            )
        };
        desc.setUsage(usage);
        desc.setStorageMode(MTLStorageMode::Private);
        let texture = device
            .newTextureWithDescriptor(&desc)
            .context("Metal texture")?;
        Ok(Self {
            texture,
            output,
            size,
            pitch,
        })
    }

    pub fn finish(
        &mut self,
        command: &ProtocolObject<dyn MTLCommandBuffer>,
        expected: &[u8],
    ) -> Result<()> {
        verify(expected, self.readback(command)?)
    }

    pub fn readback(&mut self, command: &ProtocolObject<dyn MTLCommandBuffer>) -> Result<&[u8]> {
        let blit = command.blitCommandEncoder().context("Metal blit encoder")?;
        let origin = MTLOrigin { x: 0, y: 0, z: 0 };
        // SAFETY: Full 2D texture, aligned pitch >= width * 4, buffer of exactly
        // pitch * height bytes. Encoders use tracked resources on one queue.
        unsafe {
            blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                &self.texture, 0, 0, origin, self.size, &self.output, 0, self.pitch, 0,
            );
        }
        blit.endEncoding();
        complete(command)?;
        // SAFETY: The initialized shared allocation is alive and no longer in
        // use by the GPU. The slice never escapes to a subsequent transfer.
        let readback = unsafe {
            std::slice::from_raw_parts(
                self.output.contents().cast::<u8>().as_ptr(),
                self.pitch * self.size.height,
            )
        };
        Ok(readback)
    }
}

pub(super) fn complete(command: &ProtocolObject<dyn MTLCommandBuffer>) -> Result<()> {
    command.commit();
    command.waitUntilCompleted();
    ensure!(
        command.status() == MTLCommandBufferStatus::Completed,
        "Metal command failed: {:?}",
        command.error()
    );
    Ok(())
}
