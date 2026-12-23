//! Opt-in check of GPU-only tiled geometry on D3DMetal. Never opt another
//! Wine backend into sparse binding or relax an explicit Wine policy.
use super::{Op, TILE, raw_tier, tiles, update};
use crate::{d3dmetal, guest, host};
use anyhow::{Context, Result, ensure};
use windows::{
    Win32::Graphics::{
        Direct3D12::*,
        Dxgi::{Common::DXGI_SAMPLE_DESC, *},
    },
    core::{Interface, s},
};

const BYTES: u64 = tiles::COUNT as u64 * 4;
const _: () = assert!(TILE == tiles::WORDS as u64 * 4);
const READ: &str = r"
ByteAddressBuffer source : register(t0);
RWByteAddressBuffer outputData : register(u0);
[numthreads(64,1,1)]
void main(uint3 id : SV_DispatchThreadID) {
    outputData.Store(4 * id.x, source.Load(4 * id.x));
}";

pub(crate) fn requested() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        tiles::requested(
            d3dmetal::backend() == d3dmetal::Backend::D3DMetal,
            std::env::var("LARP_METAL_TILES").ok().as_deref(),
        )
    })
}

fn vendor(device: &ID3D12Device) -> Option<u32> {
    // SAFETY: read-only queries against the adapter that owns this device.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(device.GetAdapterLuid()).ok()?;
        Some(adapter.GetDesc1().ok()?.VendorId)
    }
}

pub(crate) fn check(device: &ID3D12Device) -> Result<i32> {
    ensure!(requested(), "D3DMetal geometry tiles not selected");
    let tier = raw_tier(device);
    ensure!(
        tiles::allowed(
            larp_core::virtual_cpu::process().rosetta_wine(),
            tier,
            std::env::var_os("LARP_RT_WHOLE").is_some(),
            std::env::var_os("LARP_WINE_NO_SPARSE").is_some(),
            vendor(device),
        ),
        "Requires Rosetta, a non-NVIDIA tier 2 adapter and the default Wine buffer policy."
    );
    exercise(device, true)?;
    Ok(tier)
}

fn reserved(device: &ID3D12Device) -> Result<(ID3D12Resource, ID3D12Heap)> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: BYTES,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    // SAFETY: one row-major buffer and its four aligned default heap tiles.
    unsafe {
        let mut resource = None;
        device.CreateReservedResource(&desc, D3D12_RESOURCE_STATE_COMMON, None, &mut resource)?;
        let mut heap = None;
        device.CreateHeap(
            &D3D12_HEAP_DESC {
                SizeInBytes: BYTES,
                Properties: D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_DEFAULT,
                    CreationNodeMask: 1,
                    VisibleNodeMask: 1,
                    ..Default::default()
                },
                Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
                ..Default::default()
            },
            &mut heap,
        )?;
        Ok((
            resource.context("no tiled buffer")?,
            heap.context("no tile heap")?,
        ))
    }
}

// Keep the copy queue behind the mappings, as for large geometry uploads.
// On a failed wait or signal, keep objects referenced by outstanding
// commands alive until process exit.
fn upload(
    device: &ID3D12Device,
    direct: &ID3D12CommandQueue,
    target: &ID3D12Resource,
    heap: Option<&ID3D12Heap>,
    data: &[u32],
) -> Result<()> {
    let src = guest::upload(device, data)?;
    let copy = D3D12_COMMAND_LIST_TYPE_COPY;
    // SAFETY: both resources cover every copied tile. The reserved path
    // tests a late copy to NULL only at tier 2 or higher. Buffers promote
    // and decay on the copy queue. The fence includes the direct queue wait.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: copy,
            ..Default::default()
        })?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(copy)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, copy, &allocator, None)?;
        let ready: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let done = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        for i in 0..data.len() / tiles::WORDS {
            let at = i as u64 * TILE;
            list.CopyBufferRegion(target, at, &src, at, TILE);
        }
        list.Close()?;
        let lists = [Some(list.cast::<ID3D12CommandList>()?)];
        direct.Signal(&ready, 1)?;
        if let Err(error) = queue.Wait(&ready, 1) {
            std::mem::forget((direct.clone(), ready));
            return Err(error.into());
        }
        guest::submit_lists(
            queue,
            done,
            allocator,
            lists,
            &d3dmetal::volume::Cuts::default(),
            (direct.clone(), ready, src, target.clone(), heap.cloned()),
        )?;
    }
    Ok(())
}

fn exercise(device: &ID3D12Device, sparse: bool) -> Result<()> {
    let common = D3D12_RESOURCE_STATE_COMMON;
    let dest = D3D12_RESOURCE_STATE_COPY_DEST;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let (input, heap) = if sparse {
        let (resource, heap) = reserved(device)?;
        (resource, Some(heap))
    } else {
        // Committed control for drivers without tiled resources.
        (
            guest::buffer(device, D3D12_HEAP_TYPE_DEFAULT, common, BYTES)?,
            None,
        )
    };
    let root = host::root_signature_from_params(
        device,
        &[
            host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
        ],
    )?;
    let code = host::compile(READ, s!("main"), s!("cs_5_0"))?;
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    let sentinel = guest::upload(device, &vec![u32::MAX; tiles::COUNT])?;
    // SAFETY: pipeline and resources stay live across each fence. No work
    // on the next mapping starts before the previous readback completes.
    unsafe {
        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())?;
        let pso: ID3D12PipelineState =
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: code.as_ptr().cast(),
                    BytecodeLength: code.len(),
                },
                ..Default::default()
            })?;
        let address = input.GetGPUVirtualAddress();
        ensure!(address != 0, "no geometry buffer address");
        for (step, map) in tiles::MAPS.iter().enumerate() {
            let output = guest::buffer(device, D3D12_HEAP_TYPE_DEFAULT, dest, BYTES)?;
            let readback = guest::buffer(device, D3D12_HEAP_TYPE_READBACK, dest, BYTES)?;
            let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, direct, &allocator, None)?;
            let remap = sparse && step != 2;
            if remap && step != 0 {
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_ALIASING,
                    ..Default::default()
                }]);
            }
            list.CopyBufferRegion(&output, 0, &sentinel, 0, BYTES);
            list.ResourceBarrier(&[
                host::transition(
                    &input,
                    common,
                    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                ),
                host::transition(&output, dest, write),
            ]);
            list.SetComputeRootSignature(&root);
            list.SetPipelineState(&pso);
            list.SetComputeRootShaderResourceView(0, address);
            list.SetComputeRootUnorderedAccessView(1, output.GetGPUVirtualAddress());
            list.Dispatch(tiles::COUNT as u32 / 64, 1, 1);
            list.ResourceBarrier(&[host::transition(
                &output,
                write,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);
            list.CopyBufferRegion(&readback, 0, &output, 0, BYTES);
            list.Close()?;
            let lists = [Some(list.cast::<ID3D12CommandList>()?)];
            if let Some(heap) = heap.as_ref().filter(|_| remap) {
                let mut ops: Vec<_> = map
                    .iter()
                    .enumerate()
                    .map(|(i, physical)| Op {
                        resource: input.clone(),
                        tile: i as u32,
                        tiles: 1,
                        heap: physical.map(|at| (heap.clone(), at)),
                    })
                    .collect();
                update(&queue, &mut ops);
            }
            let data = tiles::upload(step, sparse);
            if !data.is_empty()
                && let Err(error) = upload(device, &queue, &input, heap.as_ref(), &data)
            {
                // A mapping may already be in flight.
                if remap {
                    std::mem::forget((queue, input, heap));
                }
                return Err(error);
            }
            let (readback, ..) = guest::submit_lists(
                queue.clone(),
                fence,
                allocator,
                lists,
                &d3dmetal::volume::Cuts::default(),
                (
                    readback,
                    input.clone(),
                    heap.clone(),
                    output,
                    sentinel.clone(),
                    root.clone(),
                    pso.clone(),
                ),
            )?;
            ensure!(
                input.GetGPUVirtualAddress() == address,
                "geometry address changed"
            );
            let mut ptr = std::ptr::null_mut();
            readback.Map(0, None, Some(&mut ptr))?;
            ensure!(!ptr.is_null(), "no geometry readback");
            let ok = tiles::matches(
                step,
                std::slice::from_raw_parts(ptr.cast::<u32>(), tiles::COUNT),
            );
            readback.Unmap(0, Some(&D3D12_RANGE::default()));
            ensure!(ok, "geometry contents differ on pass {}", step + 1);
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn warp(device: &ID3D12Device) -> Result<()> {
    exercise(device, false)?;
    let tier = raw_tier(device);
    if tier >= 2 && !host::on_wine() {
        exercise(device, true)?;
        println!("D3D12: WARP geometry tiles tier {tier} verified 262144 words.");
    } else {
        println!("D3D12: WARP geometry committed control passed, tiled tier {tier}.");
    }
    Ok(())
}

#[test]
#[ignore = "requires D3D12, committed control only"]
fn committed_control() -> Result<()> {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: fresh device, no application work or sparse binding.
    unsafe {
        D3D12CreateDevice(None, D3D_FEATURE_LEVEL_11_0, &mut device)?;
    }
    exercise(&device.context("no D3D12 device")?, false)?;
    println!("D3D12: committed geometry control verified 262144 words.");
    Ok(())
}
