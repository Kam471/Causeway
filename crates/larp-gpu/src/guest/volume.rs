//! Four alternating UAV writes and SRV reads of one 3D texture. Record each
//! transition in the consumer list, just as the layer does. Both modes use
//! exactly one fence and keep every result until it completes.
use super::*;
use crate::d3dmetal::{Backend, volume::Cuts};

const WIDTH: u32 = 32;
const HEIGHT: u32 = 16;
const DEPTH: u16 = 8;
const VOXELS: usize = (WIDTH * HEIGHT) as usize * DEPTH as usize;
const PATTERNS: [u32; 4] = [31, 43, 71, 113];
const WORDS: usize = VOXELS * PATTERNS.len();

fn verify(values: &[u32]) -> Result<()> {
    ensure!(values.len() == WORDS, "incomplete volume readback");
    for (round, chunk) in values.chunks_exact(VOXELS).enumerate() {
        for (index, word) in chunk.iter().enumerate() {
            let expected = index as u32 * 65537 + PATTERNS[round];
            ensure!(
                *word == expected,
                "volume read {}, texel {index} was {word}, expected {expected}",
                round + 1
            );
        }
    }
    Ok(())
}

fn pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    write: bool,
) -> Result<ID3D12PipelineState> {
    let mut program = larp_shader::emit::volume_program(write);
    Backend::D3DMetal
        .identify_shader(&mut program)
        .map_err(anyhow::Error::msg)?;
    // SAFETY: both borrowed inputs remain live through creation.
    Ok(unsafe {
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: program.as_ptr().cast(),
                BytecodeLength: program.len(),
            },
            ..Default::default()
        })?
    })
}

pub(super) fn check(device: &ID3D12Device, split: bool) -> Result<()> {
    let root = images::root(device, true)?;
    let writer = pipeline(device, &root, true).context("create volume writer")?;
    let reader = pipeline(device, &root, false).context("create volume reader")?;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let dst = D3D12_RESOURCE_STATE_COPY_DEST;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D,
        Width: WIDTH as u64,
        Height: HEIGHT,
        DepthOrArraySize: DEPTH,
        MipLevels: 1,
        Format: DXGI_FORMAT_R32_UINT,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let texture = resource(device, D3D12_HEAP_TYPE_DEFAULT, &desc, write)?;
    let bytes = 4 * WORDS as u64;
    let output = buffer(device, D3D12_HEAP_TYPE_DEFAULT, write, bytes)?;
    let readback = buffer(device, D3D12_HEAP_TYPE_READBACK, dst, bytes)?;
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    let mut cuts = Cuts::default();
    let mut lists = Vec::with_capacity(PATTERNS.len() * 2);
    // SAFETY: both views cover the same typed texture at its single
    // mip. Dispatch covers each voxel exactly once and writes a disjoint
    // result range per round. No allocator or resource is reused or
    // released until submission is over.
    unsafe {
        let heap: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: 2,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                ..Default::default()
            })?;
        let mut slot = heap.GetCPUDescriptorHandleForHeapStart();
        device.CreateUnorderedAccessView(&texture, None, None, slot);
        slot.ptr += device.GetDescriptorHandleIncrementSize(kind) as usize;
        device.CreateShaderResourceView(&texture, None, slot);
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: direct,
            ..Default::default()
        })?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
        for (i, salt) in PATTERNS.into_iter().enumerate() {
            let constants = [WIDTH, HEIGHT, salt, 0];
            for (read, pso) in [(false, &writer), (true, &reader)] {
                let list: ID3D12GraphicsCommandList =
                    device.CreateCommandList(0, direct, &allocator, pso)?;
                if read || i > 0 {
                    let list7: ID3D12GraphicsCommandList7 = list.cast()?;
                    let cut = crate::barriers::diagnostic_volume(&list7, &texture, read);
                    ensure!(cut == read, "wrong volume boundary");
                    if cut && split {
                        cuts.before(lists.len());
                    }
                }
                list.SetDescriptorHeaps(&[Some(heap.clone())]);
                list.SetComputeRootSignature(&root);
                list.SetComputeRootUnorderedAccessView(
                    0,
                    output.GetGPUVirtualAddress() + (4 * i * VOXELS) as u64,
                );
                list.SetComputeRoot32BitConstants(1, 4, constants.as_ptr().cast(), 0);
                list.Dispatch(WIDTH / 4, HEIGHT / 4, u32::from(DEPTH) / 4);
                if read && i + 1 == PATTERNS.len() {
                    list.ResourceBarrier(&[host::transition(
                        &output,
                        write,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                    )]);
                    list.CopyBufferRegion(&readback, 0, &output, 0, bytes);
                }
                list.Close()?;
                lists.push(Some(list.cast()?));
            }
        }
        let (_, _, _, _, _, _, readback) = submit_lists(
            queue,
            fence,
            allocator,
            lists,
            &cuts,
            (writer, reader, root, heap, texture, output, readback),
        )?;
        let mut ptr = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "volume readback could not be mapped");
        let result = verify(std::slice::from_raw_parts(ptr.cast(), WORDS));
        readback.Unmap(0, Some(&D3D12_RANGE::default()));
        result?;
    }
    println!(
        "D3D12: volume reads matched all {WORDS} texels across {} writes (split {split}).",
        PATTERNS.len()
    );
    Ok(())
}

#[test]
fn detects_a_stale_volume_and_a_single_lost_texel() {
    let mut data: Vec<_> = PATTERNS
        .into_iter()
        .flat_map(|salt| (0..VOXELS).map(move |i| salt + 65537 * i as u32))
        .collect();
    verify(&data).unwrap();
    let last = data[WORDS - 1];
    data[WORDS - 1] = 0;
    assert!(verify(&data).is_err());
    data[WORDS - 1] = last;
    data.copy_within(..VOXELS, VOXELS);
    assert!(verify(&data).is_err());
    assert!(verify(&data[..VOXELS]).is_err());
}
