//! Check the packed-light alias with three distinct writes at each mip.
//! The fallback records the layer's buffer copies. If supported, compare
//! a direct SRV of the written texture against the same CPU reference.
use super::*;
use crate::{formatviews, texture::Through};

const WIDTH: u32 = 96;
const HEIGHT: u32 = 64;
const LEVELS: u16 = 3;
const ROUNDS: usize = 3;
const TEXELS: usize = ROUNDS * (96 * 64 + 48 * 32 + 24 * 16);
const BYTES: u64 = (TEXELS * 16) as u64;
const UINT: DXGI_FORMAT = DXGI_FORMAT_R32_UINT;
const LIGHT: DXGI_FORMAT = DXGI_FORMAT_R9G9B9E5_SHAREDEXP;

fn desc(format: DXGI_FORMAT) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: WIDTH as u64,
        Height: HEIGHT,
        DepthOrArraySize: 1,
        MipLevels: LEVELS,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Flags: if format == UINT {
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        } else {
            D3D12_RESOURCE_FLAG_NONE
        },
        ..Default::default()
    }
}

fn castable(device: &ID3D12Device10) -> Result<ID3D12Resource> {
    let d = desc(UINT);
    let formats = formatviews::casts_for(UINT.0 as u32, d.Flags.0 as u32, 1, &[]);
    ensure!(formats == [LIGHT.0 as u32], "missing packed light cast");
    let info = D3D12_RESOURCE_DESC1 {
        Dimension: d.Dimension,
        Width: d.Width,
        Height: d.Height,
        DepthOrArraySize: d.DepthOrArraySize,
        MipLevels: d.MipLevels,
        Format: d.Format,
        SampleDesc: d.SampleDesc,
        Flags: d.Flags,
        ..Default::default()
    };
    let mut image = None;
    // SAFETY: a single compatible cast, matching the live resource path.
    unsafe {
        device.CreateCommittedResource3(
            &D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                CreationNodeMask: 1,
                VisibleNodeMask: 1,
                ..Default::default()
            },
            D3D12_HEAP_FLAG_NONE,
            &info,
            D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS,
            None,
            None::<&ID3D12ProtectedResourceSession>,
            Some(&[LIGHT]),
            &mut image,
        )?;
    }
    image.context("no castable image")
}

fn count_matches(words: &[[u32; 4]]) -> usize {
    words
        .iter()
        .enumerate()
        .filter(|(i, actual)| {
            let word = (*i as u32).wrapping_mul(2_654_435_761);
            let expected = larp_formats::rgb9e5::unpack(word);
            **actual == expected.map(f32::to_bits)
        })
        .count()
}

fn run(device: &ID3D12Device, cast: Option<ID3D12Resource>) -> Result<usize> {
    let root = images::root(device, true)?;
    let writer = compute_pipeline(device, &root, larp_shader::emit::lighting_program(true))?;
    let reader = compute_pipeline(device, &root, larp_shader::emit::lighting_program(false))?;
    let staging = D3D12_RESOURCE_STATE_COMMON;
    let src = D3D12_RESOURCE_STATE_COPY_SOURCE;
    let dst = D3D12_RESOURCE_STATE_COPY_DEST;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let sample = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    let gpu = D3D12_HEAP_TYPE_DEFAULT;
    let (source, view, copy) = if let Some(image) = cast {
        (image.clone(), image, None)
    } else {
        let a = desc(UINT);
        let b = desc(LIGHT);
        let source = resource(device, gpu, &a, write)?;
        let view = resource(device, gpu, &b, dst)?;
        let copy = Through::new(device, &a, &b, |bytes| {
            buffer(device, gpu, staging, bytes).ok()
        })
        .context("cannot prepare the packed light copy")?;
        (source, view, Some(copy))
    };
    let output = buffer(device, gpu, write, BYTES)?;
    let readback = buffer(device, D3D12_HEAP_TYPE_READBACK, dst, BYTES)?;
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    // SAFETY: two immutable descriptors per mip, bound for the full list.
    // All resources and the alias plan outlive submission. Writes never
    // overlap and every read follows the matching copy or transition.
    unsafe {
        let heap: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: 2 * u32::from(LEVELS),
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                ..Default::default()
            })?;
        let step = device.GetDescriptorHandleIncrementSize(kind) as usize;
        let mut slot = heap.GetCPUDescriptorHandleForHeapStart();
        for mip in 0..u32::from(LEVELS) {
            let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: UINT,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_UAV {
                        MipSlice: mip,
                        PlaneSlice: 0,
                    },
                },
            };
            let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: LIGHT,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV {
                        MostDetailedMip: mip,
                        MipLevels: 1,
                        ..Default::default()
                    },
                },
            };
            device.CreateUnorderedAccessView(&source, None, Some(&uav), slot);
            slot.ptr += step;
            device.CreateShaderResourceView(&view, Some(&srv), slot);
            slot.ptr += step;
        }
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let allocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, &writer)?;
        list.SetDescriptorHeaps(&[Some(heap.clone())]);
        list.SetComputeRootSignature(&root);
        list.SetComputeRootUnorderedAccessView(0, output.GetGPUVirtualAddress());
        let mut index = 0;
        for round in 0..ROUNDS {
            if round != 0 {
                if copy.is_some() {
                    list.ResourceBarrier(&[
                        host::transition(&source, src, write),
                        host::transition(&view, sample, dst),
                    ]);
                } else {
                    list.ResourceBarrier(&[host::transition(&source, sample, write)]);
                }
            }
            for read in [false, true] {
                if read {
                    if let Some(plan) = &copy {
                        list.ResourceBarrier(&[host::transition(&source, write, src)]);
                        plan.record(&list, &source, &view);
                        list.ResourceBarrier(&[host::transition(&view, dst, sample)]);
                    } else {
                        list.ResourceBarrier(&[host::transition(&source, write, sample)]);
                    }
                }
                list.SetPipelineState(if read { &reader } else { &writer });
                let mut first = index;
                for mip in 0..u32::from(LEVELS) {
                    let (w, h) = (WIDTH >> mip, HEIGHT >> mip);
                    let constants = [w, 2 * mip + u32::from(read), first, 0];
                    list.SetComputeRoot32BitConstants(1, 4, constants.as_ptr().cast(), 0);
                    list.Dispatch(w / 8, h / 8, 1);
                    first += w * h;
                }
                if read {
                    index = first;
                }
            }
        }
        ensure!(index as usize == TEXELS, "wrong packed light dispatch size");
        list.ResourceBarrier(&[host::transition(&output, write, src)]);
        list.CopyBufferRegion(&readback, 0, &output, 0, BYTES);
        let (_, _, _, _, _, _, _, _, readback) = submit(
            queue,
            fence,
            allocator,
            list,
            (
                source, view, copy, root, writer, reader, heap, output, readback,
            ),
        )?;
        let mut ptr = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "cannot map packed light results");
        let count = count_matches(std::slice::from_raw_parts(ptr.cast(), TEXELS));
        readback.Unmap(0, Some(&D3D12_RANGE::default()));
        Ok(count)
    }
}

pub(super) fn check(device: &ID3D12Device) -> Result<bool> {
    let copy = run(device, None).context("copy packed light")?;
    println!("D3D12: packed light copy matched {copy} of {TEXELS} texels across {LEVELS} mips.");
    let (capable, _, _) = formatviews::query(device);
    let path = if crate::d3dmetal::light_copy() {
        "forced"
    } else if let Some(device10) = capable {
        if let Ok(texture) = castable(&device10) {
            let cast = run(device, Some(texture)).context("cast packed light")?;
            println!(
                "D3D12: packed light cast matched {cast} of {TEXELS} texels across {LEVELS} mips."
            );
            println!("D3D12: packed light path cast.");
            return Ok(copy == TEXELS && cast == TEXELS);
        }
        "refused"
    } else {
        "copy"
    };
    println!("D3D12: packed light path {path}.");
    Ok(copy == TEXELS)
}
