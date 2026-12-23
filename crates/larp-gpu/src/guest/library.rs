//! Check the same single-PSO library path used by Play and Prepare. Drop
//! the original PSO and its library before recording either command list.
//! A load failure here must never fall back to an ordinary create.
use super::{FIRST, Geometry, buffer, draw_frame, pipeline, submit};
use crate::{host, pipeline::metal_library::Library};
use anyhow::{Context, Result, ensure};
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::s;

const CODE: &str = r"
RWByteAddressBuffer output : register(u0);
[numthreads(64,1,1)]
void main(uint3 id : SV_DispatchThreadID) {
    output.Store(4 * id.x, 11 * id.x + 7);
}
";

pub(super) fn check(device: &ID3D12Device, warp: bool) -> Result<()> {
    let library = match Library::new(device) {
        Ok(lib) => lib,
        Err(error) if warp && !advertised(device) => {
            println!("D3D12: WARP does not offer pipeline libraries ({error}).");
            return Ok(());
        }
        Err(error) => return Err(error).context("open an empty pipeline library"),
    };
    #[cfg(test)]
    if warp {
        crate::pipeline::metal_library::check_library_disk(device);
    }
    compute(device, &library).context("reload the compute pipeline")?;
    let root = host::root_signature_from_params(device, &[])?;
    let pso = pipeline(device, &root, Some(&library)).context("reload the graphics pipeline")?;
    // SAFETY: a private direct queue. draw_frame owns the submitted work.
    let queue = unsafe { device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())? };
    draw_frame(device, &queue, &root, &pso, Geometry::Vertex, None, FIRST)?;
    println!(
        "D3D12: pipeline libraries reloaded 64 words and {} pixels.",
        FIRST.width * FIRST.height
    );
    Ok(())
}

fn advertised(device: &ID3D12Device) -> bool {
    let mut caps = D3D12_FEATURE_DATA_SHADER_CACHE::default();
    // SAFETY: writable feature structure with the matching byte count.
    unsafe {
        device
            .CheckFeatureSupport(
                D3D12_FEATURE_SHADER_CACHE,
                (&raw mut caps).cast(),
                size_of_val(&caps) as u32,
            )
            .is_ok()
            && caps
                .SupportFlags
                .contains(D3D12_SHADER_CACHE_SUPPORT_LIBRARY)
    }
}

fn compute(device: &ID3D12Device, library: &Library) -> Result<()> {
    let root = host::root_signature_from_params(
        device,
        &[host::root_param_descriptor(
            D3D12_ROOT_PARAMETER_TYPE_UAV,
            0,
        )],
    )?;
    let shader = host::compile(CODE, s!("main"), s!("cs_5_0"))?;
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        // SAFETY: the descriptor borrows the root through creation and load.
        pRootSignature: unsafe { std::mem::transmute_copy(&root) },
        CS: D3D12_SHADER_BYTECODE {
            pShaderBytecode: shader.as_ptr().cast(),
            BytecodeLength: shader.len(),
        },
        ..Default::default()
    };
    const BYTES: u64 = size_of::<[u32; 64]>() as u64;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let copy = D3D12_RESOURCE_STATE_COPY_SOURCE;
    let output = buffer(device, D3D12_HEAP_TYPE_DEFAULT, write, BYTES)?;
    let readback = buffer(
        device,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        BYTES,
    )?;
    // SAFETY: the descriptor, code, and root stay live for both calls.
    // A single group fills all 64 words. submit retains the resources
    // and reloaded state through the fence before mapping the result.
    unsafe {
        let original = device.CreateComputePipelineState(&desc)?;
        let pso = library.roundtrip("compute", &[&shader], original, |lib, key| {
            lib.LoadComputePipeline(key, &desc)
        })?;
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())?;
        let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, &pso)?;
        list.SetComputeRootSignature(&root);
        list.SetComputeRootUnorderedAccessView(0, output.GetGPUVirtualAddress());
        list.Dispatch(1, 1, 1);
        list.ResourceBarrier(&[host::transition(&output, write, copy)]);
        list.CopyBufferRegion(&readback, 0, &output, 0, BYTES);
        let (readback, ..) = submit(queue, fence, allocator, list, (readback, output, root, pso))?;
        let mut ptr = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "null library readback");
        let valid = std::slice::from_raw_parts(ptr.cast::<u32>(), 64)
            .iter()
            .copied()
            .eq((0..64).map(|i| 11 * i + 7));
        readback.Unmap(0, Some(&D3D12_RANGE::default()));
        ensure!(valid, "wrong compute output after reload");
    }
    Ok(())
}
