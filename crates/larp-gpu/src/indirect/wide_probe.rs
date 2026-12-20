//! Run only the bounded arguments already verified by the CPU in the
//! clamp check. Read every group's local ID back from its global slot.
//! The last direct dispatch checks that the production loop restored zero.
use super::{PART, split};
use crate::{guest, host};
use anyhow::{Context, Result, ensure};
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::s;

const CODE: &str = r"
cbuffer Limits : register(b0) { uint checkAt; uint first; };
RWByteAddressBuffer seen : register(u0);
[numthreads(1,1,1)]
void main(uint3 group : SV_GroupID) {
    if (checkAt != 0u) {
        seen.Store(checkAt, first);
    } else {
        seen.Store(4u * (first + group.x), group.x + 1u);
    }
}
";

pub(super) fn groups(parts: u32) -> u32 {
    if parts == 4 { 259_200 } else { 100_000 }
}

const UNTOUCHED: u32 = u32::MAX;

fn verify(words: &[u32], parts: u32) -> Result<()> {
    let total = (PART * parts) as usize;
    ensure!(words.len() == total + 1, "incomplete group readback");
    for (i, &value) in words[..total].iter().enumerate() {
        let expected = if (i as u32) < groups(parts) {
            i as u32 % PART + 1
        } else {
            UNTOUCHED
        };
        ensure!(value == expected, "indirect group mismatch at {i}");
    }
    ensure!(words[total] == 0, "indirect group origin was not reset");
    Ok(())
}

/// # Safety
/// The caller has completed and verified the entire clamp output,
/// including every three-word argument at and after the supplied offset.
pub(super) unsafe fn check(
    device: &ID3D12Device,
    checked: ID3D12Resource,
    offset: u64,
) -> Result<()> {
    let parts = split();
    let total = (parts * PART) as usize;
    let bytes = ((total + 1) * 4) as u64;
    let src = D3D12_RESOURCE_STATE_COPY_SOURCE;
    let dest = D3D12_RESOURCE_STATE_COPY_DEST;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let upload = guest::upload(device, &vec![UNTOUCHED; total + 1])?;
    let output = guest::buffer(device, D3D12_HEAP_TYPE_DEFAULT, dest, bytes)?;
    let readback = guest::buffer(device, D3D12_HEAP_TYPE_READBACK, dest, bytes)?;
    let root = host::root_signature_from_params(
        device,
        &[
            host::root_param_constants(0, 2),
            host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
        ],
    )?;
    let code = host::compile(CODE, s!("main"), s!("cs_5_0"))?;
    let arg = D3D12_INDIRECT_ARGUMENT_DESC {
        Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH,
        ..Default::default()
    };
    let desc = D3D12_COMMAND_SIGNATURE_DESC {
        ByteStride: 12,
        NumArgumentDescs: 1,
        pArgumentDescs: &arg,
        NodeMask: 0,
    };
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    // SAFETY: A fresh list and fence. The caller validated each argument.
    // All groups write disjoint dwords within the initialized output. The
    // last dword belongs to the separate one-group origin check. Submit
    // keeps every referenced object through fence completion.
    unsafe {
        let mut signature = None;
        device.CreateCommandSignature(&desc, None::<&ID3D12RootSignature>, &mut signature)?;
        let signature: ID3D12CommandSignature = signature.context("no dispatch signature")?;
        let pso: ID3D12PipelineState =
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: code.as_ptr().cast(),
                    BytecodeLength: code.len(),
                },
                ..Default::default()
            })?;
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: direct,
            ..Default::default()
        })?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, None)?;
        list.CopyBufferRegion(&output, 0, &upload, 0, bytes);
        // Buffers decay to COMMON after the previous ExecuteCommandLists.
        list.ResourceBarrier(&[
            host::transition(&output, dest, write),
            host::transition(
                &checked,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
            ),
        ]);
        list.SetComputeRootSignature(&root);
        list.SetPipelineState(&pso);
        list.SetComputeRoot32BitConstant(0, 0, 0);
        list.SetComputeRootUnorderedAccessView(1, output.GetGPUVirtualAddress());
        super::wide::execute(&list, &signature, &checked, offset, 0, 1);
        list.SetComputeRoot32BitConstant(0, (total * 4) as u32, 0);
        list.Dispatch(1, 1, 1);
        list.ResourceBarrier(&[host::transition(&output, write, src)]);
        list.CopyBufferRegion(&readback, 0, &output, 0, bytes);
        let (readback, ..) = guest::submit(
            queue,
            fence,
            allocator,
            list,
            (readback, output, checked, upload, signature, root, pso),
        )?;
        let mut ptr = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "null group readback address");
        let result = verify(
            std::slice::from_raw_parts(ptr.cast::<u32>(), total + 1),
            parts,
        );
        readback.Unmap(0, Some(&D3D12_RANGE::default()));
        result?;
    }
    println!(
        "D3D12: verified {} indirect groups in {parts} parts and restored group zero.",
        groups(parts)
    );
    Ok(())
}

#[test]
fn check_each_boundary_the_tail_and_the_next_origin() {
    for parts in [2, 4] {
        let mut words = vec![UNTOUCHED; (PART * parts + 1) as usize];
        for i in 0..groups(parts) {
            words[i as usize] = i % PART + 1;
        }
        *words.last_mut().unwrap() = 0;
        verify(&words, parts).unwrap();
        for i in [
            0,
            PART - 1,
            PART,
            groups(parts) - 1,
            groups(parts),
            parts * PART,
        ] {
            words[i as usize] ^= 1;
            assert!(verify(&words, parts).is_err());
            words[i as usize] ^= 1;
        }
        assert!(verify(&words[1..], parts).is_err());
    }
}
