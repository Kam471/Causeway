//! Writable texture sizes. Some D3DMetal versions return zero for the
//! ordinary DXIL query. Verify through the same bindless heap, DXIL writer
//! and readback path used for the other guest tests.

use super::*;
use crate::d3dmetal::Backend;
use larp_shader::emit;

const LEVELS: u32 = 4;
const WIDTH: u32 = 515;
const HEIGHT: u32 = 259;
const BYTES: u64 = LEVELS as u64 * 8;

pub(super) fn check(device: &ID3D12Device, caps: &crate::hostcaps::Caps) -> Result<()> {
    let enabled = emit::metal_uav_size();
    println!("D3D12: explicit writable texture level {enabled}.");
    if caps.shader_model < D3D_SHADER_MODEL_6_6.0 || !caps.binding_tier3 {
        println!(
            "D3D12: writable texture check skipped, needs shader model 6.6 and binding tier 3."
        );
        return Ok(());
    }
    dimensions(device, enabled)
}

fn root(device: &ID3D12Device) -> Result<ID3D12RootSignature> {
    let output = D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                ShaderRegister: 0,
                RegisterSpace: emit::ROOT_CBV_SPACE,
                Flags: D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                NumParameters: 1,
                pParameters: &output,
                Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED,
                ..Default::default()
            },
        },
    };
    // SAFETY: the parameter outlives serialization and the blob remains
    // alive until the device has consumed its complete contents.
    unsafe {
        let mut blob = None;
        D3D12SerializeVersionedRootSignature(&desc, &mut blob, None)?;
        let blob = blob.context("missing image test root signature")?;
        let bytes =
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        Ok(device.CreateRootSignature(0, bytes)?)
    }
}

pub(super) fn dimensions(device: &ID3D12Device, level_zero: bool) -> Result<()> {
    let mut program = emit::image_dimensions_probe(level_zero);
    // Exercise both shader identifiers on WARP too. No cached data changes.
    Backend::D3DMetal
        .identify_shader(&mut program)
        .map_err(anyhow::Error::msg)?;
    let root = root(device)?;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let format = DXGI_FORMAT_R32G32B32A32_FLOAT;
    let texture = resource(
        device,
        D3D12_HEAP_TYPE_DEFAULT,
        &D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: WIDTH.into(),
            Height: HEIGHT,
            DepthOrArraySize: 1,
            MipLevels: LEVELS as u16,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        },
        write,
    )?;
    let output = buffer(device, D3D12_HEAP_TYPE_DEFAULT, write, BYTES)?;
    let readback = buffer(
        device,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        BYTES,
    )?;
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    // SAFETY: the pipeline borrows program and root only during creation.
    // Each descriptor selects a distinct, valid mip. The one thread writes
    // exactly eight u32s. The heap, resources and state objects stay alive
    // until the fence completes and the buffer is mapped only afterwards.
    let observed = unsafe {
        let pipeline: ID3D12PipelineState =
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: program.as_ptr().cast(),
                    BytecodeLength: program.len(),
                },
                ..Default::default()
            })?;
        let heap: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: LEVELS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                ..Default::default()
            })?;
        let mut slot = heap.GetCPUDescriptorHandleForHeapStart();
        let increment = device.GetDescriptorHandleIncrementSize(kind) as usize;
        for level in 0..LEVELS {
            let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_UAV {
                        MipSlice: level,
                        PlaneSlice: 0,
                    },
                },
            };
            device.CreateUnorderedAccessView(&texture, None, Some(&view), slot);
            slot.ptr += increment;
        }
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: direct,
            ..Default::default()
        })?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, &pipeline)?;
        list.SetDescriptorHeaps(&[Some(heap.clone())]);
        list.SetComputeRootSignature(&root);
        list.SetComputeRootUnorderedAccessView(0, output.GetGPUVirtualAddress());
        list.Dispatch(1, 1, 1);
        list.ResourceBarrier(&[host::transition(
            &output,
            write,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);
        list.CopyBufferRegion(&readback, 0, &output, 0, BYTES);
        let (_, _, _, _, _, readback) = submit(
            queue,
            fence,
            allocator,
            list,
            (pipeline, root, heap, texture, output, readback),
        )?;
        let mut address = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut address))?;
        ensure!(!address.is_null(), "missing texture size readback");
        let sizes = address
            .cast::<[[u32; 2]; LEVELS as usize]>()
            .read_unaligned();
        readback.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        sizes
    };
    verify(&observed)?;
    println!("D3D12: writable texture sizes matched all {LEVELS} mip views.");
    Ok(())
}

fn verify(observed: &[[u32; 2]; LEVELS as usize]) -> Result<()> {
    for (level, &size) in observed.iter().enumerate() {
        let expected = [WIDTH >> level, HEIGHT >> level];
        ensure!(
            size == expected,
            "writable mip {level} reported {size:?}, expected {expected:?}"
        );
    }
    Ok(())
}

#[test]
fn dimensions_follow_the_bound_view_and_reject_missing_sizes() {
    let expected = [[515, 259], [257, 129], [128, 64], [64, 32]];
    verify(&expected).unwrap();
    for i in 0..expected.len() {
        let mut wrong = expected;
        wrong[i] = [0, 0];
        assert!(verify(&wrong).is_err());
        wrong[i] = expected[(i + 1) % expected.len()];
        assert!(verify(&wrong).is_err());
    }
}
