//! Record a translated mesh as a compute stage followed by a vertex
//! pull. Both stages see a private, recording-local group buffer. The
//! original pixel program and the caller's graphics state are retained.
use super::{GraphicsState, host_blend, probe_graphics, root_signature};
use crate::d3dmetal::Backend;
use crate::host::transition;
use anyhow::{Context, Result, ensure};
use larp_shader::emit::{MESH_REPLAY_SLOT, MeshReplay, ROOT_CBV_SPACE};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D12::*;

pub(crate) mod indirect;
use indirect::Commands;

#[derive(Clone, Copy)]
enum Work<'a> {
    Direct(u32),
    Indirect {
        commands: &'a Commands,
        arguments: &'a ID3D12Resource,
        at: u64,
    },
}

/// Maximum retained per list that needs replay. A direct call asks for
/// just the space it will use, up to this many bytes.
pub(crate) const BUFFER_BYTES: u32 = 16 << 20;
pub(crate) const MAX_GROUPS: u32 = 65535;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Batches {
    groups: u32,
    pub(crate) capacity: u32,
    pub(crate) count: u32,
    pub(crate) bytes: u32,
}

impl Batches {
    fn new(group_bytes: u32, groups: u32) -> Option<Self> {
        Self::within(group_bytes, groups, BUFFER_BYTES)
    }

    fn within(group_bytes: u32, groups: u32, limit: u32) -> Option<Self> {
        if limit > BUFFER_BYTES
            || !(1..=MAX_GROUPS).contains(&groups)
            || !(1..=limit).contains(&group_bytes)
        {
            return None;
        }
        let capacity = groups.min(limit / group_bytes);
        Some(Self {
            groups,
            capacity,
            count: groups.div_ceil(capacity),
            bytes: capacity * group_bytes,
        })
    }

    fn ranges(self) -> impl Iterator<Item = (u32, u32)> {
        (0..self.count).map(move |i| {
            let base = i * self.capacity;
            (base, self.capacity.min(self.groups - base))
        })
    }

    pub(crate) fn upload_bytes(self) -> u64 {
        u64::from(self.count) * 16
    }

    /// # Safety
    /// The caller has mapped upload_bytes() writable bytes.
    pub(crate) unsafe fn write_bases(self, data: *mut u8) {
        for (i, (base, _)) in self.ranges().enumerate() {
            // SAFETY: one 16-byte raw SRV per batch inside the upload.
            unsafe {
                data.add(i * 16)
                    .cast::<[u32; 4]>()
                    .write_unaligned([base, 0, 0, 0])
            };
        }
    }
}

pub(crate) struct Pipeline {
    pub(crate) graphics_root: ID3D12RootSignature,
    pub(crate) draw: ID3D12PipelineState,
    pub(crate) compute_root: ID3D12RootSignature,
    pub(crate) compute: ID3D12PipelineState,
    pub(crate) output: u32,
    vertices: u32,
    group_bytes: u32,
    corners: u32,
    pub(crate) reads_base: bool,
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
    pub(crate) fn batches(&self, groups: u32) -> Option<Batches> {
        Batches::new(self.group_bytes, groups)
    }

    pub(super) fn new(
        device: &ID3D12Device,
        mut pair: MeshReplay,
        pixel: &[u8],
        state: &GraphicsState,
        mask: u32,
        params: &[D3D12_ROOT_PARAMETER1],
        samplers: &[D3D12_STATIC_SAMPLER_DESC],
    ) -> Result<Self> {
        ensure!(
            crate::d3dmetal::replay_pixel(pixel),
            "mesh replay needs a pixel signature independent of SV_PrimitiveID"
        );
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
    /// The signatures must be set and the caller retains the upload and
    /// output for all batches. Each returns the buffer to COMMON.
    pub(crate) unsafe fn record_batches(
        &self,
        list: &ID3D12GraphicsCommandList,
        output: &ID3D12Resource,
        bases: u64,
        batches: Batches,
    ) {
        for (i, (_, n)) in batches.ranges().enumerate() {
            // SAFETY: the batch size is bounded by the output capacity.
            unsafe { self.record(list, output, bases + i as u64 * 16, Work::Direct(n)) };
        }
    }

    /// # Safety
    /// An open direct list with both signatures and all original arguments
    /// set. The caller retains scratch in COMMON state with capacity for
    /// all the groups, and supplies a base word when the guest reads it.
    unsafe fn record(
        &self,
        list: &ID3D12GraphicsCommandList,
        scratch: &ID3D12Resource,
        base: u64,
        work: Work<'_>,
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
            match work {
                Work::Direct(groups) => list.Dispatch(groups, 1, 1),
                Work::Indirect {
                    commands,
                    arguments,
                    at,
                } => list.ExecuteIndirect(&commands.dispatch, 1, arguments, at + 4, None, 0),
            }
            list.ResourceBarrier(&[transition(scratch, write, read)]);
            list.SetPipelineState(&self.draw);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.SetGraphicsRootShaderResourceView(self.vertices, address);
            match work {
                Work::Direct(groups) => list.DrawInstanced(self.corners, groups, 0, 0),
                Work::Indirect {
                    commands,
                    arguments,
                    at,
                } => list.ExecuteIndirect(&commands.draw, 1, arguments, at + 16, None, 0),
            }
            list.ResourceBarrier(&[transition(scratch, read, common)]);
        }
    }
}

/// Title-free check uses the original over-budget signature and pixel
/// consumer. These objects are kept with the submitted command list.
pub(crate) struct Probe {
    pub(crate) pipeline: Pipeline,
    pub(crate) weights: bool,
    scratch: ID3D12Resource,
    bases: ID3D12Resource,
    batches: Batches,
    indirect: Option<indirect::probe::Test>,
}

impl Probe {
    pub(crate) fn new(
        device: &ID3D12Device,
        pixel: &[u8],
        indirect: bool,
        weights: bool,
    ) -> Result<Self> {
        use larp_shader::emit;
        let source = if weights {
            emit::mesh_weights_source()
        } else {
            emit::mesh_batch_source()
        };
        let mesh = emit::translate(&source).context("translate grouped mesh")?;
        let channels;
        let (pair, pixel) = if weights {
            let ps = emit::mesh_weights_pixel();
            let original = emit::translate(&ps).context("translate native triangle weights")?;
            let (pair, mut code) = emit::mesh_replay_weights(&source, &mesh, &ps, &original, false)
                .context("translate triangle weights without barycentrics")?;
            Backend::D3DMetal
                .identify_shader(&mut code)
                .map_err(anyhow::Error::msg)?;
            channels = code;
            (pair, channels.as_slice())
        } else {
            (
                emit::mesh_replay(&source, &mesh)
                    .context("translate mesh as compute and vertex")?,
                pixel,
            )
        };
        ensure!(
            pair.reads_base && mesh.user_data.is_empty(),
            "unexpected synthetic mesh binding"
        );
        let pipeline = Pipeline::new(device, pair, pixel, &probe_graphics(), u32::MAX, &[], &[])?;
        // Groups 0 and 1 are black. Only group 2 in the final batch is
        // green. Missing or double-applying the chunk base fails readback.
        let batches = Batches::within(pipeline.group_bytes, 3, pipeline.group_bytes * 2)
            .context("size synthetic mesh batches")?;
        let scratch = crate::guest::buffer(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_STATE_COMMON,
            batches.bytes.into(),
        )?;
        let bases = crate::guest::buffer(
            device,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            batches.upload_bytes(),
        )?;
        // SAFETY: the upload is exactly the size of all the base records.
        unsafe {
            let mut address = std::ptr::null_mut();
            bases.Map(
                0,
                Some(&D3D12_RANGE { Begin: 0, End: 0 }),
                Some(&mut address),
            )?;
            ensure!(!address.is_null(), "missing mesh upload");
            batches.write_bases(address.cast());
            bases.Unmap(0, None);
        }
        Ok(Self {
            pipeline,
            weights,
            scratch,
            bases,
            batches,
            indirect: indirect
                .then(|| indirect::probe::Test::new(device, batches))
                .transpose()?,
        })
    }

    /// # Safety
    /// The graphics root signature must be set on a direct list. Keep
    /// this probe alive until its submission has signalled completion.
    pub(crate) unsafe fn record(&self, list: &ID3D12GraphicsCommandList) -> Result<()> {
        if let Some(test) = &self.indirect {
            // SAFETY: the test owns all additional inputs and commands.
            return unsafe { test.record(list, &self.pipeline, &self.scratch) };
        }
        // SAFETY: the base records and output belong to this probe.
        unsafe {
            list.SetComputeRootSignature(&self.pipeline.compute_root);
            self.pipeline.record_batches(
                list,
                &self.scratch,
                self.bases.GetGPUVirtualAddress(),
                self.batches,
            );
        }
        Ok(())
    }

    pub(crate) fn check(&self) -> Result<&'static str> {
        if self.weights {
            ensure!(
                self.indirect.is_none(),
                "unexpected indirect triangle check"
            );
            Ok("mesh triangle weights")
        } else if let Some(test) = &self.indirect {
            test.check()?;
            Ok("indirect mesh replay")
        } else {
            Ok("compute mesh replay")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_batches_cover_each_group_once_with_nonoverlapping_base_records() {
        for bytes in [16, 80, 4096, 33280, 67584] {
            for groups in [1, 4, 512, 513, MAX_GROUPS] {
                let batches = Batches::new(bytes, groups).unwrap();
                assert!(batches.bytes <= BUFFER_BYTES);
                let mut data = vec![u32::MAX; batches.upload_bytes() as usize / 4];
                // SAFETY: allocated for all slots above.
                unsafe {
                    batches.write_bases(data.as_mut_ptr().cast());
                }
                let mut next = 0;
                for (i, (base, count)) in batches.ranges().enumerate() {
                    assert_eq!(base, next);
                    assert_eq!(&data[4 * i..4 * i + 4], &[base, 0, 0, 0]);
                    assert!(count > 0 && count * bytes <= batches.bytes);
                    next += count;
                }
                assert_eq!(next, groups);
            }
        }
        assert!(Batches::new(16, 0).is_none());
        assert!(Batches::new(16, MAX_GROUPS + 1).is_none());
        assert!(Batches::new(0, 1).is_none());
        assert!(Batches::new(BUFFER_BYTES + 1, 1).is_none());
    }
}
