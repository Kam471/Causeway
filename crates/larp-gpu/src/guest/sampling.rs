//! Dispatch actual GFX10 samples lowered to DXIL. Verify filtering at
//! mip boundaries, coordinate lanes, offset sign and sampler selection.
use super::*;
use larp_shader::emit;

const CASES: usize = 13;
const LANES: usize = 32;
const RESULTS: usize = CASES * LANES;
const BYTES: u64 = RESULTS as u64 * 4;
const MIPS: u16 = 4;
const SIDE: usize = 16;
const PITCH: usize = 64; // words per row
const STRIDE: usize = SIDE * PITCH;

fn texel(mip: usize, x: usize, y: usize) -> f32 {
    // Exact binary fractions. Opposite halves of a quad must compare
    // differently in the level-zero comparison case.
    let high = usize::from(mip == 0 && x >= 8) * 768;
    (high + 1 + x + y * SIDE + mip * SIDE * SIDE) as f32 / 1024.0
}

fn expected(case: usize, lane: usize) -> f32 {
    // Unbiased gradients span 2 texels on a 16x16 texture, giving mip 1.
    // An explicit level, a bias of 1 or a minimum of 2 selects mip 2.
    let level = match case {
        2 | 3 => 1,
        12 => 0,
        _ => 2,
    };
    let side = SIDE >> level;
    let x = (4 + (lane & 1)) * side / 8 - 1;
    let y = (2 + ((lane >> 1) & 1)) * side / 8 + 2;
    let value = texel(level, x, y);
    if case == 12 {
        f32::from(0.75 < value)
    } else {
        value
    }
}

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

fn upload_pixels(device: &ID3D12Device) -> Result<ID3D12Resource> {
    let mut words = vec![0; STRIDE * MIPS as usize + RESULTS];
    for level in 0..MIPS as usize {
        for y in 0..SIDE >> level {
            for x in 0..SIDE >> level {
                words[STRIDE * level + y * PITCH + x] = texel(level, x, y).to_bits();
            }
        }
    }
    words[STRIDE * MIPS as usize..].fill(f32::NAN.to_bits());
    upload(device, &words)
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
) -> Result<ID3D12DescriptorHeap> {
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    let heap = heap(device, kind, 1 + CASES)?;
    // SAFETY: one full texture and one distinct 32-float range per case.
    unsafe {
        let step = device.GetDescriptorHandleIncrementSize(kind) as usize;
        let mut slot = heap.GetCPUDescriptorHandleForHeapStart();
        device.CreateShaderResourceView(texture, None, slot);
        for i in 0..CASES {
            slot.ptr += step;
            device.CreateUnorderedAccessView(
                out,
                None,
                Some(&D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV {
                            FirstElement: (i * LANES) as u64,
                            NumElements: LANES as u32,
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
    let root = root(device)?;
    let pipelines = emit::offset_programs()?
        .into_iter()
        .map(|program| compute_pipeline(device, &root, program))
        .collect::<Result<Vec<_>>>()?;
    ensure!(pipelines.len() == CASES, "wrong sample offset case count");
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
    let pixels = upload_pixels(device)?;
    let output = buffer(device, gpu, dst, BYTES)?;
    let readback = buffer(device, D3D12_HEAP_TYPE_READBACK, dst, BYTES)?;
    let views = views(device, &texture, &output)?;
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
            let words = [i as u32 * 128, u32::from(i == CASES - 1) * 16, 0, 0];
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
    for (i, got) in observed.into_iter().enumerate() {
        let (case, lane) = (i / LANES, i % LANES);
        let want = expected(case, lane);
        ensure!(
            got == want,
            "sample offset case {case} lane {lane} gave {got}, expected {want}"
        );
    }
    println!("D3D12: sample offsets matched {RESULTS} values in {CASES} programs.");
    Ok(())
}

#[test]
fn the_sample_cases_distinguish_level_and_quad_position() {
    let quad = |case| [0, 1, 2, 3].map(|lane| expected(case, lane));
    assert_eq!(quad(12), [0., 1., 0., 1.]);
    assert_eq!(quad(2), quad(3));
    assert_eq!(quad(8), quad(6));
    assert_ne!(quad(8), quad(2));
    assert_ne!(quad(2)[0], quad(2)[2]);
    assert_ne!(quad(2)[0], quad(2)[1]);
}
