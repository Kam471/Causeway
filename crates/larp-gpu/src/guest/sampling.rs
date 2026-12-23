//! Dispatch actual GFX10 samples lowered to DXIL. Verify filtering at
//! mip boundaries, coordinate lanes, offset sign and sampler selection.
use super::*;
use larp_shader::emit;

use larp_formats::sampling::{self, CASES, LANES, MIPS, PITCH, RESULTS, SIDE, STRIDE};

const BYTES: u64 = RESULTS as u64 * 4;

fn root(device: &ID3D12Device) -> Result<ID3D12RootSignature> {
    let table = |register: u8| D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                ShaderRegister: register.into(),
                RegisterSpace: emit::ROOT_CBV_SPACE,
                Flags: D3D12_ROOT_DESCRIPTOR_FLAG_DATA_STATIC,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let user = D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 0,
                RegisterSpace: 0,
                Num32BitValues: 4,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    indexed_signature(
        device,
        &[user, table(emit::SLOT_TABLES), table(emit::SLOT_SHIFTS)],
        D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED,
    )
}

fn heap(
    device: &ID3D12Device,
    kind: D3D12_DESCRIPTOR_HEAP_TYPE,
    n: usize,
) -> Result<ID3D12DescriptorHeap> {
    // SAFETY: a visible sampler or view heap, sized for all dispatches.
    Ok(unsafe {
        device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: kind,
            NumDescriptors: n as u32,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            ..Default::default()
        })?
    })
}

fn samplers(device: &ID3D12Device) -> Result<ID3D12DescriptorHeap> {
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER;
    let heap = heap(device, kind, 2)?;
    // SAFETY: two valid samplers, written before any use of this heap.
    unsafe {
        let step = device.GetDescriptorHandleIncrementSize(kind) as usize;
        let mut slot = heap.GetCPUDescriptorHandleForHeapStart();
        for filter in [
            D3D12_FILTER_MIN_MAG_MIP_POINT,
            D3D12_FILTER_COMPARISON_MIN_MAG_MIP_POINT,
        ] {
            device.CreateSampler(
                &D3D12_SAMPLER_DESC {
                    Filter: filter,
                    AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                    AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                    AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                    MaxAnisotropy: 1,
                    ComparisonFunc: D3D12_COMPARISON_FUNC_LESS,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                slot,
            );
            slot.ptr += step;
        }
    }
    Ok(heap)
}

fn views(
    device: &ID3D12Device,
    texture: &ID3D12Resource,
    out: &ID3D12Resource,
    cases: usize,
    per_case: usize,
) -> Result<ID3D12DescriptorHeap> {
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    let heap = heap(device, kind, 1 + cases)?;
    // SAFETY: one full texture and one distinct raw range per case.
    unsafe {
        let step = device.GetDescriptorHandleIncrementSize(kind) as usize;
        let mut slot = heap.GetCPUDescriptorHandleForHeapStart();
        device.CreateShaderResourceView(texture, None, slot);
        for i in 0..cases {
            slot.ptr += step;
            device.CreateUnorderedAccessView(
                out,
                None,
                Some(&D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV {
                            FirstElement: (i * per_case) as u64,
                            NumElements: per_case as u32,
                            Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                            ..Default::default()
                        },
                    },
                }),
                slot,
            );
        }
    }
    Ok(heap)
}

pub(super) fn check(device: &ID3D12Device) -> Result<()> {
    let programs = emit::offset_programs()?;
    ensure!(programs.len() == CASES, "wrong sample offset case count");
    let observed = dispatch(device, programs, true)?;
    if let Some((case, lane, got, want)) = sampling::mismatch(&observed) {
        anyhow::bail!("sample offset case {case} lane {lane} gave {got}, expected {want}");
    }
    println!("D3D12: sample offsets matched {RESULTS} values in {CASES} programs.");
    Ok(())
}

pub(super) fn gradients(device: &ID3D12Device, offsets: bool) -> Result<()> {
    use larp_formats::sampling::{GRADIENT_CASES, GRADIENT_RESULTS, PLAIN_GRADIENT_CASES};
    let programs = emit::gradient_programs(offsets)?;
    let count = if offsets {
        GRADIENT_CASES
    } else {
        PLAIN_GRADIENT_CASES
    };
    ensure!(programs.len() == count, "wrong gradient case count");
    let observed = dispatch(device, programs, false)?;
    let gradient = observed[..GRADIENT_RESULTS].try_into().unwrap();
    if let Some((case, lane, got, want)) = sampling::gradient_mismatch(gradient, offsets) {
        anyhow::bail!("explicit gradient case {case} lane {lane} gave {got}, expected {want}");
    }
    println!(
        "D3D12: explicit gradients matched {} values in {count} programs.",
        count * LANES
    );
    Ok(())
}

/// Dispatch the translated gather-at-level programs and compare every
/// texel with the common sampling oracle. `enabled` selects the exact
/// D3DMetal footprint calculation; its boundary coordinates distinguish it
/// from the original f32 path.
pub(super) fn gather(device: &ID3D12Device, enabled: bool) -> Result<()> {
    let cases = emit::gather_cases();
    let programs = emit::gather_programs(enabled)?;
    ensure!(
        !programs.is_empty() && programs.len() == cases.len(),
        "wrong gather case count"
    );
    let count = cases.len();
    let per_case = LANES * 4;
    let bytes = (count * per_case * 4) as u64;
    let root = root(device)?;
    let pipelines = programs
        .into_iter()
        .map(|program| compute_pipeline(device, &root, program))
        .collect::<Result<Vec<_>>>()?;
    let dst = D3D12_RESOURCE_STATE_COPY_DEST;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let gpu = D3D12_HEAP_TYPE_DEFAULT;
    let texture = resource(
        device,
        gpu,
        &D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: SIDE as u64,
            Height: SIDE as u32,
            DepthOrArraySize: 1,
            MipLevels: MIPS,
            Format: DXGI_FORMAT_R32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..Default::default()
        },
        dst,
    )?;
    let mut words = sampling::input();
    let need = STRIDE * usize::from(MIPS) + (bytes as usize / 4).max(RESULTS);
    if words.len() < need {
        words.resize(need, f32::NAN.to_bits());
    }
    let pixels = upload(device, &words)?;
    let output = buffer(device, gpu, dst, bytes)?;
    let readback = buffer(device, D3D12_HEAP_TYPE_READBACK, dst, bytes)?;
    let views = views(device, &texture, &output, count, per_case)?;
    let samplers = samplers(device)?;
    let mapping: Vec<u32> = (1..=count as u32).flat_map(|i| [0, 0, i, 0]).collect();
    let tables = upload(device, &mapping)?;
    let shifts = upload(device, &vec![0u32; count + 1])?;
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    // SAFETY: each mip copy has an aligned, disjoint footprint. The heaps
    // and root SRVs cover all slots. Resources stay live through the fence,
    // and the results are copied before Unmap.
    let observed: Vec<u32> = unsafe {
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let allocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, &pipelines[0])?;
        for mip in 0..u32::from(MIPS) {
            let side = SIDE as u32 >> mip;
            let source = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&pixels),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: u64::from(mip) * STRIDE as u64 * 4,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: DXGI_FORMAT_R32_FLOAT,
                            Width: side,
                            Height: side,
                            Depth: 1,
                            RowPitch: PITCH as u32 * 4,
                        },
                    },
                },
            };
            let mut target = images::texels(&texture);
            target.Anonymous.SubresourceIndex = mip;
            list.CopyTextureRegion(&target, 0, 0, 0, &source, None);
        }
        list.CopyBufferRegion(
            &output,
            0,
            &pixels,
            u64::from(MIPS) * STRIDE as u64 * 4,
            bytes,
        );
        list.ResourceBarrier(&[
            host::transition(
                &texture,
                dst,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            ),
            host::transition(&output, dst, write),
        ]);
        list.SetDescriptorHeaps(&[Some(views.clone()), Some(samplers.clone())]);
        list.SetComputeRootSignature(&root);
        list.SetComputeRootShaderResourceView(1, tables.GetGPUVirtualAddress());
        list.SetComputeRootShaderResourceView(2, shifts.GetGPUVirtualAddress());
        for (i, pipeline) in pipelines.iter().enumerate() {
            let words = [i as u32 * 128, 0, 0, 0];
            list.SetPipelineState(pipeline);
            list.SetComputeRoot32BitConstants(0, 4, words.as_ptr().cast(), 0);
            list.Dispatch(1, 1, 1);
        }
        list.ResourceBarrier(&[host::transition(
            &output,
            write,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);
        list.CopyBufferRegion(&readback, 0, &output, 0, bytes);
        let (_, _, _, _, _, _, _, _, _, readback) = submit(
            queue,
            fence,
            allocator,
            list,
            (
                texture, pixels, output, views, samplers, tables, shifts, root, pipelines, readback,
            ),
        )?;
        let mut ptr = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "missing gather results");
        let result = std::slice::from_raw_parts(ptr.cast::<u32>(), count * per_case).to_vec();
        readback.Unmap(0, Some(&D3D12_RANGE::default()));
        result
    };
    for (case_index, case) in cases.iter().enumerate() {
        let offset = if case.with_offset {
            case.offset
        } else {
            [0, 0]
        };
        let want = sampling::gather_values(case.lod as u32, case.u, case.v, offset);
        for lane in 0..LANES {
            let at = case_index * per_case + lane * 4;
            let got: [f32; 4] = std::array::from_fn(|k| f32::from_bits(observed[at + k]));
            ensure!(
                got == want,
                "gather case {case_index} lane {lane} gave {got:?}, expected {want:?}"
            );
        }
    }
    println!(
        "D3D12: gather positions matched {} values in {count} programs.",
        count * per_case
    );
    Ok(())
}

// The two checks share the texture and a 13-slot UAV layout. Initialize
// even unused ranges to NaN before running the selected programs.
fn dispatch(
    device: &ID3D12Device,
    programs: Vec<Vec<u8>>,
    comparison: bool,
) -> Result<[f32; RESULTS]> {
    ensure!(
        (1..=CASES).contains(&programs.len()),
        "invalid sampling batch"
    );
    let root = root(device)?;
    let written = programs.len() * LANES;
    let pipelines = programs
        .into_iter()
        .map(|program| compute_pipeline(device, &root, program))
        .collect::<Result<Vec<_>>>()?;
    let dst = D3D12_RESOURCE_STATE_COPY_DEST;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let gpu = D3D12_HEAP_TYPE_DEFAULT;
    let texture = resource(
        device,
        gpu,
        &D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: SIDE as u64,
            Height: SIDE as u32,
            DepthOrArraySize: 1,
            MipLevels: MIPS,
            Format: DXGI_FORMAT_R32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..Default::default()
        },
        dst,
    )?;
    let pixels = upload(device, &sampling::input())?;
    let output = buffer(device, gpu, dst, BYTES)?;
    let readback = buffer(device, D3D12_HEAP_TYPE_READBACK, dst, BYTES)?;
    let views = views(device, &texture, &output, CASES, LANES)?;
    let samplers = samplers(device)?;
    // Each address selects two translated descriptors 64 bytes apart.
    // Every texture maps to slot 0 and each buffer to its own UAV slot.
    let mapping: Vec<u32> = (1..=CASES as u32).flat_map(|i| [0, 0, i, 0]).collect();
    let tables = upload(device, &mapping)?;
    let shifts = upload(device, &[0; CASES + 1])?;
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    // SAFETY: each mip copy has an aligned, disjoint footprint. The two
    // heaps and root SRVs cover all slots. All referenced objects stay live
    // through the fence, and the mapped results are copied before Unmap.
    let observed: [f32; RESULTS] = unsafe {
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let allocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, &pipelines[0])?;
        for mip in 0..u32::from(MIPS) {
            let side = SIDE as u32 >> mip;
            let source = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&pixels),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: u64::from(mip) * STRIDE as u64 * 4,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: DXGI_FORMAT_R32_FLOAT,
                            Width: side,
                            Height: side,
                            Depth: 1,
                            RowPitch: PITCH as u32 * 4,
                        },
                    },
                },
            };
            let mut target = images::texels(&texture);
            target.Anonymous.SubresourceIndex = mip;
            list.CopyTextureRegion(&target, 0, 0, 0, &source, None);
        }
        list.CopyBufferRegion(
            &output,
            0,
            &pixels,
            u64::from(MIPS) * STRIDE as u64 * 4,
            BYTES,
        );
        list.ResourceBarrier(&[
            host::transition(
                &texture,
                dst,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            ),
            host::transition(&output, dst, write),
        ]);
        list.SetDescriptorHeaps(&[Some(views.clone()), Some(samplers.clone())]);
        list.SetComputeRootSignature(&root);
        list.SetComputeRootShaderResourceView(1, tables.GetGPUVirtualAddress());
        list.SetComputeRootShaderResourceView(2, shifts.GetGPUVirtualAddress());
        for (i, pipeline) in pipelines.iter().enumerate() {
            let words = [
                i as u32 * 128,
                u32::from(comparison && i == CASES - 1) * 16,
                0,
                0,
            ];
            list.SetPipelineState(pipeline);
            list.SetComputeRoot32BitConstants(0, 4, words.as_ptr().cast(), 0);
            list.Dispatch(1, 1, 1);
        }
        list.ResourceBarrier(&[host::transition(
            &output,
            write,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);
        list.CopyBufferRegion(&readback, 0, &output, 0, BYTES);
        let (_, _, _, _, _, _, _, _, _, readback) = submit(
            queue,
            fence,
            allocator,
            list,
            (
                texture, pixels, output, views, samplers, tables, shifts, root, pipelines, readback,
            ),
        )?;
        let mut ptr = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "missing texture sample results");
        let result = ptr.cast::<[f32; RESULTS]>().read();
        readback.Unmap(0, None);
        result
    };
    ensure!(
        observed[written..].iter().all(|v| v.is_nan()),
        "write outside sample cases"
    );
    Ok(observed)
}
