//! Prepare the two ExecuteIndirect records for each batch on the GPU.
//! The guest's count and the clamped dispatch records stay on the device.
//! Only the offline probe has a readback.
use super::{Batches, Pipeline, bytecode, root_signature};
use crate::d3dmetal::Backend;
use crate::host::transition;
use anyhow::{Context, Result};
use larp_shader::emit::{ROOT_CBV_SPACE, USER_DATA_SPACE};
use windows::Win32::Graphics::Direct3D12::*;

pub(super) mod probe;

const RECORD_BYTES: u64 = 32;
/// Bound the number of host commands for a single execution, independently
/// of group counts in the device buffer and of the GPU-side work budget.
const MAX_PAIRS: u32 = 4096;
pub(crate) const MAX_BYTES: u64 = MAX_PAIRS as u64 * RECORD_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) batches: Batches,
    records: u32,
    stride: u32,
    pairs: u32,
}

impl Plan {
    pub(crate) fn new(batches: Batches, records: u32, stride: u32) -> Option<Self> {
        let pairs = records.checked_mul(batches.count)?;
        if !(1..=MAX_PAIRS).contains(&pairs) || stride < 12 || !stride.is_multiple_of(4) {
            return None;
        }
        stride.checked_mul(records)?;
        Some(Self {
            batches,
            records,
            stride,
            pairs,
        })
    }

    pub(crate) fn bytes(self) -> u64 {
        u64::from(self.pairs) * RECORD_BYTES
    }

    fn inputs(
        self,
        corners: u32,
        src: (&ID3D12Resource, u64),
        count: Option<(&ID3D12Resource, u64)>,
    ) -> Option<Inputs> {
        let (source, offset) = range(src, self.stride * self.records)?;
        let (counter, count_offset) = match count {
            Some(location) => range(location, 4)?,
            None => (source, offset),
        };
        let constants = [
            self.stride,
            self.records,
            self.batches.capacity,
            self.batches.count,
            corners,
            count.is_some() as u32,
            offset,
            count_offset,
        ];
        Some(Inputs {
            source,
            counter,
            constants,
        })
    }
}

/// Prefer resource-relative byte offsets. Rebase only when the shader's
/// 32-bit arithmetic cannot address the last word of the range.
fn range((buffer, at): (&ID3D12Resource, u64), bytes: u32) -> Option<(u64, u32)> {
    // SAFETY: the caller retains both buffer objects.
    let (address, desc) = unsafe { (buffer.GetGPUVirtualAddress(), buffer.GetDesc()) };
    let end = at.checked_add(bytes.into())?;
    if address == 0
        || !at.is_multiple_of(4)
        || end > desc.Width
        || desc.Dimension != D3D12_RESOURCE_DIMENSION_BUFFER
    {
        return None;
    }
    if end <= u64::from(u32::MAX) {
        Some((address, at as u32))
    } else {
        Some((address.checked_add(at)?, 0))
    }
}

struct Inputs {
    source: u64,
    counter: u64,
    constants: [u32; 8],
}

fn descriptor(kind: D3D12_ROOT_PARAMETER_TYPE, register: u32) -> D3D12_ROOT_PARAMETER1 {
    D3D12_ROOT_PARAMETER1 {
        ParameterType: kind,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                ShaderRegister: register,
                RegisterSpace: ROOT_CBV_SPACE,
                Flags: D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    }
}

fn signature(
    device: &ID3D12Device,
    kind: D3D12_INDIRECT_ARGUMENT_TYPE,
    stride: u32,
) -> Result<ID3D12CommandSignature> {
    let argument = D3D12_INDIRECT_ARGUMENT_DESC {
        Type: kind,
        ..Default::default()
    };
    let desc = D3D12_COMMAND_SIGNATURE_DESC {
        ByteStride: stride,
        NumArgumentDescs: 1,
        pArgumentDescs: &argument,
        NodeMask: 0,
    };
    let mut result = None;
    // SAFETY: one matching dispatch or draw argument and no root changes.
    unsafe {
        device.CreateCommandSignature(&desc, None::<&ID3D12RootSignature>, &mut result)?;
    }
    result.context("no replay command signature")
}

pub(crate) struct Commands {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    pub(super) dispatch: ID3D12CommandSignature,
    pub(super) draw: ID3D12CommandSignature,
}

impl Commands {
    pub(super) fn new(device: &ID3D12Device) -> Result<Self> {
        let params = [
            D3D12_ROOT_PARAMETER1 {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER1_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: USER_DATA_SPACE,
                        Num32BitValues: 8,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
            descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
        ];
        let (root, _) = root_signature(device, &params, &[], true)?;
        let mut program = larp_shader::emit::mesh_argument_program();
        Backend::D3DMetal
            .identify_shader(&mut program)
            .map_err(anyhow::Error::msg)?;
        // SAFETY: borrowed root and program bytes outlive the synchronous call.
        let pipeline = unsafe {
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: bytecode(&program),
                ..Default::default()
            })?
        };
        Ok(Self {
            root,
            pipeline,
            dispatch: signature(device, D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, 12)?,
            draw: signature(device, D3D12_INDIRECT_ARGUMENT_TYPE_DRAW, 16)?,
        })
    }

    /// The host has one D3D12 device. The standalone probe creates its
    /// own Commands so no test-only device enters the session cache.
    pub(crate) fn host() -> Option<&'static Self> {
        static COMMANDS: std::sync::OnceLock<Option<Commands>> = std::sync::OnceLock::new();
        COMMANDS.get_or_init(|| {
            let device = &crate::host::host()?.device;
            Self::new(device).inspect_err(|error| tracing::warn!(%error,"compute mesh: cannot prepare indirect arguments")).ok()
        }).as_ref()
    }

    /// # Safety
    /// An open direct list after the guest arguments and count are ready.
    /// All resources are kept alive by the caller. The private destination
    /// starts in COMMON and is available for plan.bytes() bytes.
    pub(crate) unsafe fn generate(
        &self,
        list: &ID3D12GraphicsCommandList,
        pipeline: &Pipeline,
        plan: Plan,
        src: (&ID3D12Resource, u64),
        count: Option<(&ID3D12Resource, u64)>,
        destination: &ID3D12Resource,
    ) -> Option<()> {
        let data = plan.inputs(pipeline.corners, src, count)?;
        let common = D3D12_RESOURCE_STATE_COMMON;
        let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        // SAFETY: private resource, bounded writes and reads checked above.
        unsafe {
            list.ResourceBarrier(&[transition(destination, common, write)]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRoot32BitConstants(0, 8, data.constants.as_ptr().cast(), 0);
            list.SetComputeRootShaderResourceView(1, data.source);
            list.SetComputeRootShaderResourceView(2, data.counter);
            list.SetComputeRootUnorderedAccessView(3, destination.GetGPUVirtualAddress());
            list.Dispatch(plan.pairs.div_ceil(64), 1, 1);
            list.ResourceBarrier(&[transition(destination, write, READ)]);
        }
        Some(())
    }
}

const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATES(
    D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT.0 | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE.0,
);

impl Pipeline {
    /// # Safety
    /// After generate, with the mesh inputs rebound to the graphics and
    /// compute signatures. Caller retains the buffers and both pipelines.
    pub(crate) unsafe fn record_indirect(
        &self,
        list: &ID3D12GraphicsCommandList,
        commands: &Commands,
        plan: Plan,
        arguments: &ID3D12Resource,
        output: &ID3D12Resource,
    ) {
        // SAFETY: the generated pairs cover exactly this allocation.
        unsafe {
            let gpu = arguments.GetGPUVirtualAddress();
            for i in 0..plan.pairs {
                let at = u64::from(i) * RECORD_BYTES;
                let work = super::Work::Indirect {
                    commands,
                    arguments,
                    at,
                };
                self.record(list, output, gpu + at, work);
            }
            list.ResourceBarrier(&[transition(arguments, READ, D3D12_RESOURCE_STATE_COMMON)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_the_expanded_work_and_require_a_complete_mesh_record() {
        let b = Batches::within(256, 9, 1024).unwrap();
        let p = Plan::new(b, 7, 20).unwrap();
        assert_eq!(p.bytes(), 7 * 3 * 32);
        for (records, stride) in [
            (1, 8),
            (1, 13),
            (0, 12),
            (MAX_PAIRS / 3 + 1, 12),
            (u32::MAX, 16),
            (2, u32::MAX - 3),
        ] {
            assert!(Plan::new(b, records, stride).is_none());
        }
    }
}
