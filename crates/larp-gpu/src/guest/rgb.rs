//! Exercise the translated typed-buffer instructions, including scalar
//! descriptor size reads. A different table order and alignment on each
//! side catch confusing a host slot with a descriptor's table index.
use super::*;
use crate::descriptor::host::{rgb32_kind, rgb32_window};
use larp_shader::emit;

const INPUT: usize = 29;
const OUTPUT: usize = 27;
const WORDS: usize = 128; // 32 RGBA records or 42 triples plus two words
const ECHO: usize = 32 * 8;
const GUARD: u32 = 0xbad0_cafe;
const RESULT: usize = WORDS + ECHO;

#[derive(Clone, Copy, Debug)]
struct Case {
    format: DXGI_FORMAT,
    uav: bool,
    d16: bool,
}

impl Case {
    fn control(self) -> bool {
        self.format == DXGI_FORMAT_R32G32B32A32_FLOAT
    }

    fn start(self, dst: bool) -> usize {
        if self.control() {
            return 4;
        }
        let shift = usize::from(self.uav) + 2 * usize::from(self.d16);
        4 + if dst { 3 - shift } else { shift }
    }

    /// Return one original channel, the corresponding D16 register
    /// half, and the word after writing it back in the same format.
    fn channel(self, k: usize) -> (u32, u32, u32) {
        let k = k as u32;
        let (word, half, wide) = match self.format {
            DXGI_FORMAT_R32G32B32_UINT => {
                let half = 0x8000 + k;
                (0x1234_0000 | half, half, half)
            }
            DXGI_FORMAT_R32G32B32_SINT => {
                let half = if k & 1 == 0 { 0x8020 + k } else { k };
                (0xfedc_0000 | half, half, i32::from(half as i16) as u32)
            }
            _ => {
                // Exactly representable in both float formats.
                let sign = (k & 1) << 15;
                let half = sign | (0x3c00 + k);
                let word = (sign << 16) | (0x3f80_0000 + (k << 13));
                (word, half, word)
            }
        };
        (word, half, if self.d16 { wide } else { word })
    }

    fn vectors(self) -> ([u32; WORDS], [u32; RESULT]) {
        let mut input = [GUARD; WORDS];
        let mut expected = [GUARD; RESULT];
        let channels = if self.control() { 4 } else { 3 };
        let (dst, echo) = expected.split_at_mut(WORDS);
        for (lane, row) in echo.chunks_exact_mut(8).enumerate() {
            let mut regs = [0; 4];
            if lane < INPUT {
                for (ch, reg) in regs[..channels].iter_mut().enumerate() {
                    let index = channels * lane + ch;
                    let (word, half, wide) = self.channel(index);
                    input[self.start(false) + index] = word;
                    if lane < OUTPUT {
                        dst[self.start(true) + index] = wide;
                    }
                    *reg = if self.d16 { half } else { word };
                }
                if channels == 3 {
                    regs[3] = match (self.format, self.d16) {
                        (DXGI_FORMAT_R32G32B32_FLOAT, false) => 1f32.to_bits(),
                        (DXGI_FORMAT_R32G32B32_FLOAT, true) => 0x3c00,
                        _ => 1,
                    };
                }
            }
            if self.d16 {
                row[0] = regs[0] | (regs[1] << 16);
                row[1] = regs[2] | (regs[3] << 16);
            } else {
                row[..4].copy_from_slice(&regs);
            }
            row[4..].copy_from_slice(&[INPUT as u32, OUTPUT as u32, 0, 0]);
        }
        (input, expected)
    }

    fn verify(self, actual: &[u32]) -> Result<()> {
        ensure!(actual.len() == RESULT, "short RGB32 readback");
        for (i, (a, b)) in actual.iter().zip(self.vectors().1).enumerate() {
            ensure!(*a == b, "RGB32 {self:?}, word {i}: {a:#x}, expected {b:#x}");
        }
        Ok(())
    }
}

fn signature(device: &ID3D12Device) -> Result<ID3D12RootSignature> {
    let input = |slot: u8| D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                ShaderRegister: u32::from(slot),
                RegisterSpace: emit::ROOT_CBV_SPACE,
                Flags: D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let constants = D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 0,
                RegisterSpace: emit::USER_DATA_SPACE,
                Num32BitValues: 4,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    heap_signature(
        device,
        &[
            constants,
            input(emit::SLOT_TABLES),
            input(emit::SLOT_SHIFTS),
        ],
    )
}

/// The three views are input, output and a raw echo of the registers.
/// The last one is at host slot zero, despite being table entry two.
unsafe fn view(
    device: &ID3D12Device,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
    buffer: &ID3D12Resource,
    case: Case,
    entry: usize,
) -> Result<u32> {
    let dst = entry == 1;
    let uav = entry != 0 || case.uav;
    let count = if dst { OUTPUT } else { INPUT } as u32;
    let (first, count, tag) = if entry == 2 {
        (0, ECHO as u32, 0)
    } else if case.control() {
        (1, count, 0)
    } else {
        let kind = rgb32_kind(case.format, 0, false, uav, true);
        ensure!(kind != 0, "missing RGB32 view kind");
        let (first, count, word) =
            rgb32_window(4 * case.start(dst) as u64, 0, count, 4 * WORDS as u64)
                .context("invalid RGB32 window")?;
        (first, count, word | kind)
    };
    let raw = entry == 2 || tag != 0;
    let format = if raw {
        DXGI_FORMAT_R32_TYPELESS
    } else {
        case.format
    };
    // SAFETY: views are contained in the supplied resource and the
    // caller owns the heap slots until the submission has completed.
    unsafe {
        if uav {
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        FirstElement: first,
                        NumElements: count,
                        Flags: if raw {
                            D3D12_BUFFER_UAV_FLAG_RAW
                        } else {
                            D3D12_BUFFER_UAV_FLAG_NONE
                        },
                        ..Default::default()
                    },
                },
            };
            device.CreateUnorderedAccessView(buffer, None, Some(&desc), at);
        } else {
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        FirstElement: first,
                        NumElements: count,
                        Flags: if raw {
                            D3D12_BUFFER_SRV_FLAG_RAW
                        } else {
                            D3D12_BUFFER_SRV_FLAG_NONE
                        },
                        ..Default::default()
                    },
                },
            };
            device.CreateShaderResourceView(buffer, Some(&desc), at);
        }
    }
    Ok(tag)
}

fn dispatch(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    pso: &ID3D12PipelineState,
    case: Case,
) -> Result<()> {
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    let dst = D3D12_RESOURCE_STATE_COPY_DEST;
    let src = D3D12_RESOURCE_STATE_COPY_SOURCE;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let read = if case.uav {
        write
    } else {
        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE
    };
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    let readback = buffer(device, D3D12_HEAP_TYPE_READBACK, dst, 4 * RESULT as u64)?;
    let input = upload(device, &case.vectors().0)?;
    let guard = upload(device, &[GUARD; ECHO])?;
    let slots = [1, 2, 0];
    let table = upload(device, &slots)?;
    // SAFETY: each of the three slots refers to its own buffer, initialized
    // before dispatch. Every GPU object is retained through fence completion.
    unsafe {
        let heap: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: 3,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: direct,
            ..Default::default()
        })?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, pso)?;
        let mut resources = Vec::new();
        let mut tags = [0; 3];
        for (i, slot) in slots.into_iter().enumerate() {
            let bytes = (if i == 2 { ECHO } else { WORDS }) as u64 * 4;
            let data = buffer(device, D3D12_HEAP_TYPE_DEFAULT, dst, bytes)?;
            list.CopyBufferRegion(&data, 0, if i == 0 { &input } else { &guard }, 0, bytes);
            list.ResourceBarrier(&[host::transition(
                &data,
                dst,
                if i == 0 { read } else { write },
            )]);
            let mut at = heap.GetCPUDescriptorHandleForHeapStart();
            at.ptr += (slot * device.GetDescriptorHandleIncrementSize(kind)) as usize;
            tags[slot as usize] = view(device, at, &data, case, i)?;
            resources.push((data, bytes));
        }
        let shifts = upload(device, &tags)?;
        list.SetDescriptorHeaps(&[Some(heap.clone())]);
        list.SetComputeRootSignature(root);
        list.SetComputeRoot32BitConstants(0, 4, [0u32; 4].as_ptr().cast(), 0);
        list.SetComputeRootShaderResourceView(1, table.GetGPUVirtualAddress());
        list.SetComputeRootShaderResourceView(2, shifts.GetGPUVirtualAddress());
        list.Dispatch(1, 1, 1);
        let mut offset = 0;
        for (data, bytes) in &resources[1..] {
            list.ResourceBarrier(&[host::transition(data, write, src)]);
            list.CopyBufferRegion(&readback, offset, data, 0, *bytes);
            offset += bytes;
        }
        let (_, readback) = submit(
            queue,
            fence,
            allocator,
            list,
            (
                (
                    root.clone(),
                    pso.clone(),
                    resources,
                    heap,
                    input,
                    guard,
                    table,
                    shifts,
                ),
                readback,
            ),
        )?;
        let mut ptr = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "missing RGB32 readback");
        let result = case.verify(std::slice::from_raw_parts(ptr.cast(), RESULT));
        readback.Unmap(0, Some(&D3D12_RANGE::default()));
        result
    }
}

fn formats(uav: bool, d16: bool) -> impl Iterator<Item = Case> {
    [
        DXGI_FORMAT_R32G32B32_FLOAT,
        DXGI_FORMAT_R32G32B32_UINT,
        DXGI_FORMAT_R32G32B32_SINT,
    ]
    .into_iter()
    .chain((!uav && !d16).then_some(DXGI_FORMAT_R32G32B32A32_FLOAT))
    .map(move |format| Case { format, uav, d16 })
}

pub(super) fn check(device: &ID3D12Device) -> Result<()> {
    let root = signature(device)?;
    let mut cases = 0;
    for uav in [false, true] {
        for d16 in [false, true] {
            let program = emit::rgb32_program(uav, d16)?;
            let pso = compute_pipeline(device, &root, program).context("create RGB32 pipeline")?;
            for case in formats(uav, d16) {
                dispatch(device, &root, &pso, case)?;
                cases += 1;
            }
        }
    }
    println!(
        "D3D12: RGB32 buffers matched {} words across {cases} cases.",
        RESULT * cases
    );
    Ok(())
}

#[test]
fn checks_biases_default_w_descriptor_lengths_and_guards() {
    for uav in [false, true] {
        for d16 in [false, true] {
            for case in formats(uav, d16) {
                let (_, mut data) = case.vectors();
                case.verify(&data).unwrap();
                assert_eq!(&data[WORDS + 4..WORDS + 8], &[29, 27, 0, 0]);
                let channels = if case.control() { 4 } else { 3 };
                let end = case.start(true) + OUTPUT * channels;
                assert_eq!(data[end], GUARD);
                for i in [0, end - 1, end, WORDS + 1, WORDS + 3, WORDS + 4, RESULT - 1] {
                    data[i] ^= 1;
                    assert!(case.verify(&data).is_err());
                    data[i] ^= 1;
                }
            }
        }
    }
}
