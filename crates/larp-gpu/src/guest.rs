//! Explicit, title-free D3D12 smoke test for Wine and Windows. Exercise the
//! same adapter selection and shader compiler as the layer. Keep the draw
//! independent of enhanced barriers so a missing feature is distinguishable
//! from a broken graphics path.
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::{
            Direct3D::{D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST},
            Direct3D12::*,
            Dxgi::{Common::*, *},
        },
        UI::WindowsAndMessaging::*,
    },
    core::{Interface, s, w},
};

use crate::host;

const WIDTH: u32 = 257;
const HEIGHT: u32 = 129;
const PITCH: u32 = (WIDTH * 4).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
const LENGTH: usize = (PITCH * HEIGHT) as usize;
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const SAMPLE: DXGI_SAMPLE_DESC = DXGI_SAMPLE_DESC {
    Count: 1,
    Quality: 0,
};

const SOURCE: &str = r#"
float4 vertex(uint id : SV_VertexID) : SV_Position {
    return float4(float2(id & 1, id >> 1) * 4.0 - 1.0, 0, 1);
}
float4 pixel() : SV_Target { return float4(0, 1, 0, 1); }
"#;

/// The compositor can report success with no pixels drawn. Check the
/// untouched clear, both sides of the scissor, and every active row.
fn verify_row(row: &[u8], y: usize) -> Result<()> {
    ensure!(row.len() == WIDTH as usize * 4, "incomplete D3D12 row");
    for (x, pixel) in row.chunks_exact(4).enumerate() {
        let expected = if x < (WIDTH / 2) as usize {
            [0, 0, 255, 255]
        } else {
            [0, 255, 0, 255]
        };
        ensure!(
            pixel == expected,
            "pixel mismatch at ({x}, {y}): got {pixel:?}, expected {expected:?}"
        );
    }
    Ok(())
}

struct Window(HWND);

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: created on this thread; DXGI resources drop before it.
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

impl Window {
    fn new() -> Result<Self> {
        // SAFETY: built-in static control, no class registration or user data.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("Causeway D3D12 check"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                480,
                300,
                None,
                None,
                None,
                None,
            )
        }?;
        Ok(Self(hwnd))
    }
}

pub(crate) fn resource(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    desc: &D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource> {
    let mut result = None;
    // SAFETY: one committed resource with a compatible heap, layout and state.
    unsafe {
        device.CreateCommittedResource(
            &D3D12_HEAP_PROPERTIES {
                Type: heap,
                CreationNodeMask: 1,
                VisibleNodeMask: 1,
                ..Default::default()
            },
            D3D12_HEAP_FLAG_NONE,
            desc,
            state,
            None,
            &mut result,
        )?;
    }
    result.context("D3D12 returned no resource")
}

/// Submit one self-contained diagnostic. The caller must move all objects
/// the list references into the keep-alive tuple.
pub(crate) unsafe fn submit<T>(
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    keep: T,
) -> Result<T> {
    // SAFETY: the caller supplies an open list, a new fence and the
    // resources required by the submission through fence completion.
    unsafe {
        list.Close()?;
        queue.ExecuteCommandLists(&[Some(list.cast()?)]);
        // This is a one-shot CLI. On timeout or a failed signal the GPU
        // might still reference our resources. Leave cleanup to process
        // teardown in that case instead of releasing in-flight objects.
        let signal = queue.Signal(&fence, 1);
        let start = Instant::now();
        loop {
            let value = fence.GetCompletedValue();
            ensure!(value != u64::MAX, "device removed during fence wait");
            if value >= 1 {
                break;
            }
            if signal.is_err() || start.elapsed() >= Duration::from_secs(15) {
                std::mem::forget((queue, fence, allocator, list, keep));
                signal.context("signal D3D12 fence")?;
                anyhow::bail!("D3D12 fence timed out");
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    Ok(keep)
}

fn pipeline(device: &ID3D12Device, root: &ID3D12RootSignature) -> Result<ID3D12PipelineState> {
    let vs = host::compile(SOURCE, s!("vertex"), s!("vs_5_0")).context("compile vertex shader")?;
    let ps = host::compile(SOURCE, s!("pixel"), s!("ps_5_0")).context("compile pixel shader")?;
    let code = |b: &[u8]| D3D12_SHADER_BYTECODE {
        pShaderBytecode: b.as_ptr().cast(),
        BytecodeLength: b.len(),
    };
    // SAFETY: the signature is borrowed for the synchronous create call.
    // ManuallyDrop matches the COM fields in the Windows descriptors.
    let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        pRootSignature: unsafe { std::mem::transmute_copy(root) },
        VS: code(&vs),
        PS: code(&ps),
        SampleMask: u32::MAX,
        RasterizerState: D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        },
        PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
        NumRenderTargets: 1,
        SampleDesc: SAMPLE,
        ..Default::default()
    };
    desc.RTVFormats[0] = FORMAT;
    desc.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
    // SAFETY: both shader buffers and the root signature outlive this call.
    Ok(unsafe { device.CreateGraphicsPipelineState(&desc) }?)
}

fn draw(device: &ID3D12Device, window: Option<&Window>) -> Result<()> {
    let root = host::root_signature_from_params(device, &[]).context("empty root signature")?;
    let pipeline = pipeline(device, &root).context("graphics pipeline")?;
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    // SAFETY: all COM inputs are kept alive through completion. The only
    // mapped read is after the fence, and uses exactly the allocated size.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: direct,
            ..Default::default()
        })?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, &pipeline)?;
        let swap = if let Some(window) = window {
            let factory: IDXGIFactory2 = CreateDXGIFactory1()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: WIDTH,
                Height: HEIGHT,
                Format: FORMAT,
                SampleDesc: SAMPLE,
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                ..Default::default()
            };
            Some(
                factory
                    .CreateSwapChainForHwnd(&queue, window.0, &desc, None, None)
                    .context("create swap chain")?,
            )
        } else {
            None
        };
        let color: ID3D12Resource = if let Some(swap) = &swap {
            let buffer = swap.GetBuffer(0)?;
            list.ResourceBarrier(&[host::transition(
                &buffer,
                D3D12_RESOURCE_STATE_PRESENT,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            )]);
            buffer
        } else {
            resource(
                device,
                D3D12_HEAP_TYPE_DEFAULT,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: u64::from(WIDTH),
                    Height: HEIGHT,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: FORMAT,
                    SampleDesc: SAMPLE,
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            )?
        };
        let readback = resource(
            device,
            D3D12_HEAP_TYPE_READBACK,
            &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: LENGTH as u64,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: SAMPLE,
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            },
            D3D12_RESOURCE_STATE_COPY_DEST,
        )?;
        let heap: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: 1,
                ..Default::default()
            })?;
        let rtv = heap.GetCPUDescriptorHandleForHeapStart();
        device.CreateRenderTargetView(&color, None, rtv);
        list.SetGraphicsRootSignature(&root);
        list.OMSetRenderTargets(1, Some(&rtv), false, None);
        list.ClearRenderTargetView(rtv, &[0., 0., 1., 1.], None);
        list.RSSetViewports(&[D3D12_VIEWPORT {
            Width: WIDTH as f32,
            Height: HEIGHT as f32,
            MaxDepth: 1.,
            ..Default::default()
        }]);
        list.RSSetScissorRects(&[RECT {
            left: (WIDTH / 2) as i32,
            top: 0,
            right: WIDTH as i32,
            bottom: HEIGHT as i32,
        }]);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        list.DrawInstanced(3, 1, 0, 0);
        list.ResourceBarrier(&[host::transition(
            &color,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);
        let src = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&color),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: 0,
            },
        };
        let dst = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&readback),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: FORMAT,
                        Width: WIDTH,
                        Height: HEIGHT,
                        Depth: 1,
                        RowPitch: PITCH,
                    },
                },
            },
        };
        list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
        if swap.is_some() {
            list.ResourceBarrier(&[host::transition(
                &color,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_PRESENT,
            )]);
        }
        let (_, _, _, readback, _, swap) = submit(
            queue,
            fence,
            allocator,
            list,
            (pipeline, root, color, readback, heap, swap),
        )?;
        let mut ptr = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "readback returned a null pointer");
        // CopyTextureRegion need not write the padding after each row.
        let result = (0..HEIGHT as usize).try_for_each(|y| {
            let row = ptr.cast::<u8>().add(y * PITCH as usize);
            verify_row(std::slice::from_raw_parts(row, WIDTH as usize * 4), y)
        });
        readback.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        result?;
        println!(
            "D3D12: draw, fence and readback matched all {} pixels.",
            WIDTH * HEIGHT
        );
        if let Some(swap) = &swap {
            let status = swap.Present(1, DXGI_PRESENT(0));
            status.ok().context("present")?;
            ensure!(status.0 == 0, "Present returned {status:?} instead of S_OK");
            println!("DXGI: Present accepted the frame.");
        }
    }
    Ok(())
}

/// A successful simple draw alone cannot establish layer compatibility.
pub fn check(present: bool) -> Result<()> {
    let (device, full) = match host::host_device() {
        Ok(device) => (device, true),
        Err(error) => {
            println!(
                "D3D12: feature level 12.0 failed ({error}). Trying the default adapter at 11.0 for diagnostics only."
            );
            let mut device = None;
            // SAFETY: output is an initialized, writable COM slot.
            unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_11_0, &mut device) }
                .context("create diagnostic D3D12 device at feature level 11.0")?;
            (device.context("no diagnostic device")?, false)
        }
    };
    let level = if full { "12.0" } else { "11.0" };
    println!(
        "D3D12: feature level {level} device created (Wine: {}).",
        host::on_wine()
    );
    println!(
        "D3D12: compatibility profile {:?}.",
        crate::d3dmetal::backend()
    );
    // Ask exactly what the layer asks when it builds real pipelines. A
    // triangle using the legacy compiler alone needs none of these features.
    let caps = crate::hostcaps::of(&device);
    let barriers = host::enhanced_barriers(&device);
    let shader = if caps.shader_model == 0 {
        "unknown".to_string()
    } else {
        format!("{}.{}", caps.shader_model >> 4, caps.shader_model & 15)
    };
    println!(
        "D3D12: shader model {shader}, enhanced barriers {}, binding tier 3 {}, typed UAV loads {}.",
        barriers.is_ok(),
        caps.binding_tier3,
        caps.typed_uav_loads
    );
    println!(
        "D3D12: wave operations {} ({} to {} lanes), 64-bit integers {}, mesh shaders {}.",
        caps.wave_ops, caps.waves.0, caps.waves.1, caps.int64, caps.mesh
    );
    println!(
        "D3D12: DXR tier 1.1 {}, barycentrics {}, stencil reference output {}, GPU upload heaps {}.",
        caps.rt_tier >= D3D12_RAYTRACING_TIER_1_1.0,
        caps.barycentrics,
        caps.stencil_ref,
        caps.upload_heaps
    );
    let mut missing = caps.missing();
    if !full {
        missing.push("feature level 12.0");
    }
    if barriers.is_err() {
        missing.push("enhanced barriers");
    }
    if !caps.mesh {
        missing.push("mesh shaders (mesh draws would be dropped)");
    }
    if !missing.is_empty() {
        println!(
            "D3D12: unavailable or unreported layer features: {}.",
            missing.join(", ")
        );
    }
    let window = present.then(Window::new).transpose()?;
    draw(&device, window.as_ref()).context("synthetic D3D12 frame")?;
    println!(
        "D3D12: Wine shader helpers {}.",
        crate::wine_hlsl::enabled()
    );
    crate::planes::check_pipeline(&device).context("screen composition pipelines")?;
    crate::overlay::blend::check_pipeline(&device).context("overlay blend pipeline")?;
    println!("D3D12: composition and overlay pipelines created.");
    crate::indirect::check(&device).context("bound synthetic indirect arguments")?;
    ensure!(
        missing.is_empty(),
        "layer graphics requirements unmet: {}",
        missing.join(", ")
    );
    Ok(())
}

#[test]
fn checks_both_regions_and_ignores_padding() {
    let mut bytes = vec![0xa5; LENGTH];
    let verify = |bytes: &[u8]| -> Result<()> {
        ensure!(bytes.len() == LENGTH, "wrong size");
        bytes
            .chunks_exact(PITCH as usize)
            .enumerate()
            .try_for_each(|(y, row)| verify_row(&row[..WIDTH as usize * 4], y))
    };
    for row in bytes.chunks_exact_mut(PITCH as usize) {
        for (x, pixel) in row[..WIDTH as usize * 4].chunks_exact_mut(4).enumerate() {
            pixel.copy_from_slice(if x < WIDTH as usize / 2 {
                &[0, 0, 255, 255]
            } else {
                &[0, 255, 0, 255]
            });
        }
    }
    verify(&bytes).unwrap();
    assert!(verify(&bytes[1..]).is_err());
    assert!(verify_row(&bytes[..WIDTH as usize * 4 - 1], 0).is_err());
    for index in [
        0,
        WIDTH as usize / 2 * 4,
        LENGTH - PITCH as usize + WIDTH as usize * 4 - 1,
    ] {
        bytes[index] ^= 1;
        assert!(verify(&bytes).is_err());
        bytes[index] ^= 1;
    }
}
