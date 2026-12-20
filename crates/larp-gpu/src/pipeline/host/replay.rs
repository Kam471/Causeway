//! Record a translated mesh as a compute stage followed by a vertex
//! pull. Both stages see a private, recording-local group buffer. The
//! original pixel program and the caller's graphics state are retained.
use super::{GraphicsState, host_blend, probe_graphics, root_signature};
use crate::d3dmetal::Backend;
use crate::host::transition;
use anyhow::{Context, Result, ensure};
use larp_shader::emit::{HostShader, MESH_REPLAY_SLOT, MeshReplay, ROOT_CBV_SPACE};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D12::*;

pub(crate) struct Pipeline {
    pub(crate) graphics_root: ID3D12RootSignature,
    pub(crate) draw: ID3D12PipelineState,
    compute_root: ID3D12RootSignature,
    compute: ID3D12PipelineState,
    output: u32,
    vertices: u32,
    group_bytes: u32,
    corners: u32,
    reads_base: bool,
}

fn descriptor(
    kind: D3D12_ROOT_PARAMETER_TYPE,
    visibility: D3D12_SHADER_VISIBILITY,
) -> D3D12_ROOT_PARAMETER1 {
    D3D12_ROOT_PARAMETER1 {
        ParameterType: kind,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                ShaderRegister: u32::from(MESH_REPLAY_SLOT),
                RegisterSpace: ROOT_CBV_SPACE,
                Flags: D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
            },
        },
        ShaderVisibility: visibility,
    }
}

fn bytecode(bytes: &[u8]) -> D3D12_SHADER_BYTECODE {
    if bytes.is_empty() {
        return D3D12_SHADER_BYTECODE::default();
    }
    D3D12_SHADER_BYTECODE {
        pShaderBytecode: bytes.as_ptr().cast(),
        BytecodeLength: bytes.len(),
    }
}

impl Pipeline {
    pub(super) fn new(
        device: &ID3D12Device,
        mut pair: MeshReplay,
        pixel: &[u8],
        state: &GraphicsState,
        mask: u32,
        params: &[D3D12_ROOT_PARAMETER1],
        samplers: &[D3D12_STATIC_SAMPLER_DESC],
    ) -> Result<Self> {
        for program in [&mut pair.compute, &mut pair.vertex] {
            Backend::D3DMetal
                .identify_shader(program)
                .map_err(anyhow::Error::msg)?;
        }
        // Retain the same root parameter numbers on the graphics side.
        // The first stage is always the mesh. Replay its arguments into
        // the matching compute slots without touching the pixel bindings.
        let mesh = D3D12_SHADER_VISIBILITY_MESH;
        let vertex = D3D12_SHADER_VISIBILITY_VERTEX;
        let all = D3D12_SHADER_VISIBILITY_ALL;
        let count = params
            .iter()
            .take_while(|p| p.ShaderVisibility == mesh)
            .count();
        ensure!(
            params[count..]
                .iter()
                .all(|p| p.ShaderVisibility == D3D12_SHADER_VISIBILITY_PIXEL),
            "unexpected mesh parameter order"
        );
        let mut cs = params[..count].to_vec();
        for p in &mut cs {
            p.ShaderVisibility = all;
        }
        let output = cs.len() as u32;
        cs.push(descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, all));
        if pair.reads_base {
            cs.push(descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, all));
        }
        let mut gfx = params.to_vec();
        for p in &mut gfx[..count] {
            p.ShaderVisibility = vertex;
        }
        let vertices = gfx.len() as u32;
        gfx.push(descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, vertex));
        let mut gfx_static = samplers.to_vec();
        let mut cs_static = Vec::new();
        for sampler in &mut gfx_static {
            if sampler.ShaderVisibility == mesh {
                let mut copy = *sampler;
                copy.ShaderVisibility = all;
                cs_static.push(copy);
                sampler.ShaderVisibility = vertex;
            }
        }
        let (compute_root, _) = root_signature(device, &cs, &cs_static, true)
            .context("create mesh compute root signature")?;
        let (graphics_root, _) = root_signature(device, &gfx, &gfx_static, false)
            .context("create mesh vertex root signature")?;
        // SAFETY: both COM references are borrowed through the synchronous
        // creation calls. The signatures and byte slices outlive the calls.
        let (compute, draw) = unsafe {
            let compute = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&compute_root),
                    CS: bytecode(&pair.compute),
                    ..Default::default()
                })
                .context("create mesh compute stage")?;
            let draw = device
                .CreateGraphicsPipelineState(&D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&graphics_root),
                    VS: bytecode(&pair.vertex),
                    PS: bytecode(pixel),
                    BlendState: host_blend(&state.blend, &state.targets),
                    SampleMask: mask,
                    RasterizerState: state.rasterizer,
                    DepthStencilState: state.depth,
                    PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                    NumRenderTargets: state.targets.NumRenderTargets,
                    RTVFormats: state.targets.RTFormats,
                    DSVFormat: state.depth_format,
                    SampleDesc: state.samples,
                    ..Default::default()
                })
                .context("create mesh vertex and pixel stages")?;
            (compute, draw)
        };
        Ok(Self {
            graphics_root,
            draw,
            compute_root,
            compute,
            output,
            vertices,
            group_bytes: pair.group_bytes,
            corners: pair.corners,
            reads_base: pair.reads_base,
        })
    }

    /// # Safety
    /// An open direct list with both signatures and all original arguments
    /// set. The caller retains scratch in COMMON state with capacity for
    /// all the groups, and supplies a base word when the guest reads it.
    unsafe fn direct(
        &self,
        list: &ID3D12GraphicsCommandList,
        scratch: &ID3D12Resource,
        base: u64,
        groups: u32,
    ) {
        let common = D3D12_RESOURCE_STATE_COMMON;
        let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        // SAFETY: the caller's list, binding and storage guarantees apply
        // to both phases. Each transition orders the preceding accesses.
        unsafe {
            let address = scratch.GetGPUVirtualAddress();
            list.ResourceBarrier(&[transition(scratch, common, write)]);
            list.SetPipelineState(&self.compute);
            list.SetComputeRootUnorderedAccessView(self.output, address);
            if self.reads_base {
                list.SetComputeRootShaderResourceView(self.output + 1, base);
            }
            list.Dispatch(groups, 1, 1);
            list.ResourceBarrier(&[transition(scratch, write, read)]);
            list.SetPipelineState(&self.draw);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.SetGraphicsRootShaderResourceView(self.vertices, address);
            list.DrawInstanced(self.corners, groups, 0, 0);
            list.ResourceBarrier(&[transition(scratch, read, common)]);
        }
    }
}

/// Title-free check uses the original over-budget signature and pixel
/// consumer. These objects are kept with the submitted command list.
pub(crate) struct Probe {
    pub(crate) pipeline: Pipeline,
    scratch: ID3D12Resource,
}

impl Probe {
    pub(crate) fn new(
        device: &ID3D12Device,
        source: &[u8],
        mesh: &HostShader,
        pixel: &[u8],
    ) -> Result<Self> {
        let pair = larp_shader::emit::mesh_replay(source, mesh)
            .context("translate mesh as compute and vertex")?;
        ensure!(
            !pair.reads_base && mesh.user_data.is_empty(),
            "unexpected synthetic mesh binding"
        );
        let pipeline = Pipeline::new(device, pair, pixel, &probe_graphics(), u32::MAX, &[], &[])?;
        let scratch = crate::guest::buffer(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_STATE_COMMON,
            u64::from(pipeline.group_bytes),
        )?;
        Ok(Self { pipeline, scratch })
    }

    /// # Safety
    /// The graphics root signature must be set on a direct list. Keep
    /// this probe alive until its submission has signalled completion.
    pub(crate) unsafe fn record(&self, list: &ID3D12GraphicsCommandList) {
        // SAFETY: one group of private scratch, no guest inputs or base.
        unsafe {
            list.SetComputeRootSignature(&self.pipeline.compute_root);
            self.pipeline.direct(list, &self.scratch, 0, 1);
        }
    }
}
