//! Two ordered compute encoders followed by indirect rendering on one
//! command buffer. Tracked resources carry both dependencies. No CPU
//! mapping or extra submission between generation and the draw.

use super::*;
use crate::indexed::generated::{self, LANES, OUTPUT, RECORDS, SOURCE, STATUS};

type Compute = ProtocolObject<dyn MTLComputePipelineState>;

pub(super) struct Kernels {
    producer: Retained<Compute>,
    prepare: Retained<Compute>,
}

pub(super) struct Prepared {
    pub arguments: Retained<Buffer>,
    status: Retained<Buffer>,
}

impl Kernels {
    pub fn new(device: &Device, library: &ProtocolObject<dyn MTLLibrary>) -> Result<Self> {
        let kernel = |name: &str| {
            let function = library
                .newFunctionWithName(&NSString::from_str(name))
                .with_context(|| format!("Missing Metal compute kernel {name}"))?;
            let pipeline = device
                .newComputePipelineStateWithFunction_error(&function)
                .map_err(|e| anyhow!("{name}: {e}"))?;
            ensure!(
                pipeline.maxTotalThreadsPerThreadgroup() >= LANES,
                "Too few threads per group for {name}"
            );
            Ok(pipeline)
        };
        Ok(Self {
            producer: kernel("indexed_produce")?,
            prepare: kernel("indexed_prepare")?,
        })
    }

    pub fn encode(
        &self,
        device: &Device,
        command: &ProtocolObject<dyn MTLCommandBuffer>,
        indices: &Buffer,
        bounds: &[u32; 7],
        reversed: bool,
    ) -> Result<Prepared> {
        let private = |bytes| {
            device
                .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModePrivate)
                .context("Metal GPU-only argument buffer")
        };
        let source = private(SOURCE)?;
        let count = private(size_of::<u32>())?;
        // A known nonzero initial value catches omitted writes, even for
        // inactive slots. Poisoned arguments cannot be submitted as draws:
        // initialize all counts to zero and use status to detect stale data.
        let output = Prepared {
            arguments: upload(device, &[0; OUTPUT])?,
            status: upload(device, &[0xff; STATUS])?,
        };
        let size = |width| MTLSize {
            width,
            height: 1,
            depth: 1,
        };
        let generate = command
            .computeCommandEncoder()
            .context("Metal argument generator")?;
        generate.setComputePipelineState(&self.producer);
        let reversed = u32::from(reversed);
        // SAFETY: one thread per slot with the tail guarded. Private
        // allocations cover 13 records of 8 words and one count word.
        unsafe {
            generate.setBuffer_offset_atIndex(Some(&source), 0, 0);
            generate.setBuffer_offset_atIndex(Some(&count), 0, 1);
            generate.setBytes_length_atIndex(
                NonNull::from(&reversed).cast(),
                size_of_val(&reversed),
                2,
            );
        }
        generate
            .dispatchThreadgroups_threadsPerThreadgroup(size(RECORDS.div_ceil(LANES)), size(LANES));
        generate.endEncoding();

        let prepare = command
            .computeCommandEncoder()
            .context("Metal argument validation")?;
        prepare.setComputePipelineState(&self.prepare);
        // SAFETY: bounds describe this index buffer and source. Each group
        // owns one compact output command and one status word. The command
        // buffer retains all bound resources until it completes.
        unsafe {
            prepare.setBuffer_offset_atIndex(Some(&source), 0, 0);
            prepare.setBuffer_offset_atIndex(Some(&count), 0, 1);
            prepare.setBuffer_offset_atIndex(Some(indices), 0, 2);
            prepare.setBuffer_offset_atIndex(Some(&output.arguments), 0, 3);
            prepare.setBuffer_offset_atIndex(Some(&output.status), 0, 4);
            prepare.setBytes_length_atIndex(NonNull::from(bounds).cast(), size_of_val(bounds), 5);
        }
        prepare.dispatchThreadgroups_threadsPerThreadgroup(size(RECORDS), size(LANES));
        prepare.endEncoding();
        Ok(output)
    }
}

impl Prepared {
    /// Called only after the render target readback completed the entire
    /// command buffer. Neither allocation is reused by a later submission.
    pub fn verify(self, reference: &IndexedBatch) -> Result<()> {
        // SAFETY: these are shared buffers of exactly OUTPUT and STATUS bytes.
        // Metal buffer bases meet the u32 alignment requirement. Both were
        // fully initialized before encoding and the command has finished.
        unsafe {
            generated::verify(
                reference,
                std::slice::from_raw_parts(self.arguments.contents().cast::<u8>().as_ptr(), OUTPUT),
                std::slice::from_raw_parts(self.status.contents().cast::<u32>().as_ptr(), RECORDS),
            )
        }
    }
}
