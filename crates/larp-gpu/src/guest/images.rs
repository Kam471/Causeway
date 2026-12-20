//! Synthetic writable images. Check both the return path through a raw
//! buffer and (for atomics) actual texels read back by the copy engine.
//! D3DMetal can report support yet produce zeros. See WinMac 9f4adbb9.

use super::*;
use larp_shader::emit;

const LEVELS: u32 = 4;
const WIDTH: u32 = 515;
const HEIGHT: u32 = 259;
const PITCH: u32 = D3D12_TEXTURE_DATA_PITCH_ALIGNMENT;
const PLANE_BYTES: u64 = PITCH as u64 * atomic::ROWS as u64;
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32G32_UINT;
const _: () = assert!(atomic::COLUMNS * 8 <= PITCH as usize);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Test {
    Size(bool),
    Atomic(AtomicMode),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AtomicMode {
    Native,
    Locks,
    Folded,
}

pub(super) fn atomic_support(device: &ID3D12Device) -> bool {
    let mut typed = D3D12_FEATURE_DATA_D3D12_OPTIONS9::default();
    let mut heap = D3D12_FEATURE_DATA_D3D12_OPTIONS11::default();
    // SAFETY: each query receives the complete, matching feature structure.
    let (typed, heap) = unsafe {
        let a = device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS9,
            (&raw mut typed).cast(),
            size_of_val(&typed) as u32,
        );
        let b = device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS11,
            (&raw mut heap).cast(),
            size_of_val(&heap) as u32,
        );
        (
            a.is_ok() && typed.AtomicInt64OnTypedResourceSupported.as_bool(),
            b.is_ok() && heap.AtomicInt64OnDescriptorHeapResourceSupported.as_bool(),
        )
    };
    println!("D3D12: 64-bit atomics on typed resources {typed}, on heap resources {heap}.");
    typed && heap
}

pub(super) fn check(device: &ID3D12Device, caps: &crate::hostcaps::Caps) -> Result<()> {
    let supported = atomic_support(device);
    let enabled = emit::metal_uav_size();
    let locked = emit::metal_atomic_locks();
    println!("D3D12: 64-bit image atomic emulation {locked}.");
    println!(
        "D3D12: image lock ballot {}.",
        locked && emit::metal_lock_ballot()
    );
    let folded = emit::metal_atomic_umax();
    println!("D3D12: combined image maxima {folded}.");
    println!("D3D12: explicit writable texture level {enabled}.");
    if caps.shader_model < D3D_SHADER_MODEL_6_6.0 || !caps.binding_tier3 {
        println!(
            "D3D12: writable texture check skipped, needs shader model 6.6 and binding tier 3."
        );
        return Ok(());
    }
    dimensions(device, enabled)?;
    if !caps.int64 {
        println!("D3D12: image atomics skipped, requires 64-bit shader integers.");
        return Ok(());
    }
    if locked {
        ensure!(
            caps.wave_ops && caps.typed_uav_loads,
            "64-bit image emulation needs wave operations and additional typed UAV loads"
        );
    } else {
        ensure!(
            supported,
            "64-bit atomics unavailable for typed heap images"
        );
    }
    let mode = if folded {
        AtomicMode::Folded
    } else if locked {
        AtomicMode::Locks
    } else {
        AtomicMode::Native
    };
    let recover = locked && crate::d3dmetal::atomics::recovery();
    with_recovery(device, mode, recover)?;
    if locked {
        println!("D3D12: shared image lock recovery {recover}.");
    }
    Ok(())
}

pub(super) fn root(device: &ID3D12Device, constants: bool) -> Result<ID3D12RootSignature> {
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
    let params = [
        output,
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Constants: D3D12_ROOT_CONSTANTS {
                    ShaderRegister: 0,
                    RegisterSpace: 0,
                    Num32BitValues: 4,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    heap_signature(device, &params[..1 + usize::from(constants)])
}

pub(super) fn dimensions(device: &ID3D12Device, level_zero: bool) -> Result<()> {
    run(device, Test::Size(level_zero), false)
}

#[cfg(test)]
pub(super) fn atomics(device: &ID3D12Device, mode: AtomicMode) -> Result<()> {
    with_recovery(device, mode, false)
}

pub(super) fn with_recovery(device: &ID3D12Device, mode: AtomicMode, recover: bool) -> Result<()> {
    ensure!(
        !recover || mode != AtomicMode::Native,
        "native image atomics have no locks"
    );
    if mode != AtomicMode::Native {
        // R32G32_UINT is individually optional even when the device
        // supports the additional typed load baseline.
        let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
            Format: FORMAT,
            ..Default::default()
        };
        // SAFETY: matching feature structure and byte count.
        unsafe {
            device.CheckFeatureSupport(
                D3D12_FEATURE_FORMAT_SUPPORT,
                (&raw mut support).cast(),
                size_of_val(&support) as u32,
            )
        }
        .context("query R32G32_UINT support for emulated image updates")?;
        ensure!(
            support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD.0 != 0
                && support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE.0 != 0,
            "64-bit image emulation needs R32G32_UINT UAV loads and stores"
        );
    }
    run(device, Test::Atomic(mode), recover)
}

/// The atomic upload contains three zero rows. Readback uses the same
/// footprint, followed by a pair of u64 return values for each thread.
/// Size queries use just a buffer of width/height pairs.
fn run(device: &ID3D12Device, test: Test, recover: bool) -> Result<()> {
    let (program, format, width, height, levels, groups, bytes, offset) = match test {
        Test::Size(level_zero) => (
            emit::image_dimensions_probe(level_zero),
            DXGI_FORMAT_R32G32B32A32_FLOAT,
            WIDTH,
            HEIGHT,
            LEVELS,
            1,
            LEVELS as u64 * 8,
            0,
        ),
        Test::Atomic(mode) => (
            match mode {
                AtomicMode::Folded => emit::image_atomic_umax_probe(),
                _ => emit::image_atomic_probe(mode == AtomicMode::Locks),
            },
            FORMAT,
            atomic::COLUMNS as u32,
            atomic::ROWS as u32,
            1,
            atomic::THREADS as u32 / 32,
            atomic::THREADS as u64 * 16,
            PLANE_BYTES,
        ),
    };
    let root = root(device, false)?;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let dst = D3D12_RESOURCE_STATE_COPY_DEST;
    let src = D3D12_RESOURCE_STATE_COPY_SOURCE;
    let lock_bytes = if matches!(test, Test::Atomic(AtomicMode::Locks | AtomicMode::Folded)) {
        u64::from(emit::LOCK_BYTES)
    } else {
        0
    };
    let locks = if recover {
        Some(
            crate::d3dmetal::atomics::exercise(device)
                .context("recover simulated abandoned image locks on shared memory")?,
        )
    } else {
        (lock_bytes > 0)
            .then(|| buffer(device, D3D12_HEAP_TYPE_DEFAULT, dst, lock_bytes))
            .transpose()?
    };
    let zeros = if matches!(test, Test::Atomic(_)) {
        let size = if recover {
            PLANE_BYTES
        } else {
            PLANE_BYTES.max(lock_bytes)
        };
        let upload = buffer(
            device,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            size,
        )?;
        // SAFETY: the buffer holds this many bytes. Initialize the complete mapping.
        unsafe {
            let mut address = std::ptr::null_mut();
            upload.Map(
                0,
                Some(&D3D12_RANGE { Begin: 0, End: 0 }),
                Some(&mut address),
            )?;
            ensure!(!address.is_null(), "missing atomic texture upload");
            address.cast::<u8>().write_bytes(0, size as usize);
            upload.Unmap(0, None);
        }
        Some(upload)
    } else {
        None
    };
    let texture = resource(
        device,
        D3D12_HEAP_TYPE_DEFAULT,
        &D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: width.into(),
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: levels as u16,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        },
        if zeros.is_some() { dst } else { write },
    )?;
    let output = buffer(device, D3D12_HEAP_TYPE_DEFAULT, write, bytes)?;
    let readback = buffer(
        device,
        D3D12_HEAP_TYPE_READBACK,
        dst,
        offset + bytes + lock_bytes,
    )?;
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    // SAFETY: the pipeline borrows program and root only during creation.
    // Each descriptor selects a distinct valid mip. The shader writes
    // exactly `bytes` into its output. Keep every GPU resource alive until
    // fence completion. Map the readback only after it completes.
    unsafe {
        let pipeline = compute_pipeline(device, &root, program)?;
        let heap: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: levels + u32::from(locks.is_some()),
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                ..Default::default()
            })?;
        let mut slot = heap.GetCPUDescriptorHandleForHeapStart();
        let increment = device.GetDescriptorHandleIncrementSize(kind) as usize;
        for level in 0..levels {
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
        if let Some(words) = &locks {
            let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        NumElements: emit::LOCK_BYTES / 4,
                        Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                        ..Default::default()
                    },
                },
            };
            device.CreateUnorderedAccessView(words, None, Some(&view), slot);
        }
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: direct,
            ..Default::default()
        })?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, &pipeline)?;
        if let Some(upload) = &zeros {
            if let Some(words) = &locks {
                if recover {
                    // Preserve the exact allocation and contents tested by
                    // the CPU recovery path. No intervening zero upload.
                    list.ResourceBarrier(&[host::transition(
                        words,
                        D3D12_RESOURCE_STATE_COMMON,
                        write,
                    )]);
                } else {
                    list.CopyBufferRegion(words, 0, upload, 0, lock_bytes);
                    list.ResourceBarrier(&[host::transition(words, dst, write)]);
                }
            }
            list.CopyTextureRegion(&texels(&texture), 0, 0, 0, &rows(upload), None);
            list.ResourceBarrier(&[host::transition(&texture, dst, write)]);
        }
        list.SetDescriptorHeaps(&[Some(heap.clone())]);
        list.SetComputeRootSignature(&root);
        list.SetComputeRootUnorderedAccessView(0, output.GetGPUVirtualAddress());
        list.Dispatch(groups, 1, 1);
        if zeros.is_some() {
            list.ResourceBarrier(&[host::transition(&texture, write, src)]);
            list.CopyTextureRegion(&rows(&readback), 0, 0, 0, &texels(&texture), None);
        }
        list.ResourceBarrier(&[host::transition(&output, write, src)]);
        list.CopyBufferRegion(&readback, offset, &output, 0, bytes);
        if let Some(words) = &locks {
            list.ResourceBarrier(&[host::transition(words, write, src)]);
            list.CopyBufferRegion(&readback, offset + bytes, words, 0, lock_bytes);
        }
        let (_, _, _, _, _, _, _, readback) = submit(
            queue,
            fence,
            allocator,
            list,
            (
                pipeline, root, heap, texture, output, zeros, locks, readback,
            ),
        )?;
        let mut address = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut address))?;
        ensure!(!address.is_null(), "missing writable texture readback");
        let values = address.cast::<u8>().add(offset as usize);
        let result = match test {
            Test::Size(_) => {
                let sizes = values
                    .cast::<[[u32; 2]; LEVELS as usize]>()
                    .read_unaligned();
                verify(&sizes).map(|()| {
                    println!("D3D12: writable texture sizes matched all {LEVELS} mip views.")
                })
            }
            Test::Atomic(mode) => {
                let released = if mode != AtomicMode::Native {
                    let words =
                        std::slice::from_raw_parts(values.add(bytes as usize), lock_bytes as usize);
                    atomic::released(words)
                } else {
                    Ok(())
                };
                // Copy only the valid texels. Padding need not have been written.
                let rows = std::array::from_fn(|y| {
                    address
                        .cast::<u8>()
                        .add(y * PITCH as usize)
                        .cast::<[u64; atomic::COLUMNS]>()
                        .read_unaligned()
                });
                let old = values
                    .cast::<[[u64; 2]; atomic::THREADS]>()
                    .read_unaligned();
                // A missed lock and incorrect texels can both occur. Keep
                // the operation and column alongside the contention count.
                let verified = atomic::verify(&rows, &old);
                released
                    .map_err(|e| match &verified {
                        Err(mismatch) => format!("{e}, {mismatch}"),
                        Ok(()) => e,
                    })
                    .and(verified)
                    .map_err(anyhow::Error::msg)
                    .map(|()| {
                        println!(
                            "D3D12: 64-bit image atomics matched 24 texels and 512 return values."
                        )
                    })
            }
        };
        readback.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        result
    }
}

// The two borrowed copy descriptors only live through CopyTextureRegion.
pub(super) unsafe fn texels(texture: &ID3D12Resource) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: the caller keeps texture alive through the synchronous call.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            SubresourceIndex: 0,
        },
    }
}

unsafe fn rows(buffer: &ID3D12Resource) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: the caller keeps buffer alive through the synchronous call.
        pResource: unsafe { std::mem::transmute_copy(buffer) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: FORMAT,
                    Width: atomic::COLUMNS as u32,
                    Height: atomic::ROWS as u32,
                    Depth: 1,
                    RowPitch: PITCH,
                },
            },
        },
    }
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
