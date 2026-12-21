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

mod atomic;
mod budget;
mod composite;
mod depth;
mod images;
mod lighting;
mod library;
mod runtime;
mod sampling;
mod rgb;
mod volume;

// Odd dimensions on both sides of a 256-byte pitch boundary. Change the
// scissor even when the size is identical so a stale back buffer fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frame {
    width: u32,
    height: u32,
    split: u32,
}

const FIRST: Frame = Frame {
    width: 257,
    height: 129,
    split: 128,
};
const LARGE: Frame = Frame {
    width: 389,
    height: 215,
    split: 124,
};
const SEQUENCE: [Frame; 4] = [
    FIRST,
    LARGE,
    Frame {
        split: 211,
        ..LARGE
    },
    Frame {
        split: 143,
        ..FIRST
    },
];

impl Frame {
    fn size(self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn pitch(self) -> u32 {
        (self.width * 4).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT)
    }

    fn length(self) -> usize {
        self.pitch() as usize * self.height as usize
    }
}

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
fn verify_row(frame: Frame, row: &[u8], y: usize) -> Result<()> {
    ensure!(
        row.len() == frame.width as usize * 4,
        "incomplete D3D12 row"
    );
    for (x, pixel) in row.chunks_exact(4).enumerate() {
        let expected = if x < frame.split as usize {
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

/// The generated clip-space corners (-1,-1), (3,-1), (-1,3) cover
/// the target after division by W (1, 2, 3). Red is the perspective i
/// weight, green is linear j and blue is the perspective interpolation
/// of 1/4, 1/2 and 3/4. Alpha holds the P1-P0 difference.
/// Allow one UNORM step for rasterizer arithmetic at a rounding boundary.
fn verify_weights(frame: Frame, row: &[u8], y: usize) -> Result<()> {
    ensure!(
        frame.width > 0 && y < frame.height as usize && row.len() == frame.width as usize * 4,
        "incomplete triangle weights row"
    );
    let j = 0.5 - (y as f64 + 0.5) / (2.0 * f64::from(frame.height));
    for (x, pixel) in row.chunks_exact(4).enumerate() {
        let i = (x as f64 + 0.5) / (2.0 * f64::from(frame.width));
        let reciprocal_w = (1.0 - i - j) + i / 2.0 + j / 3.0;
        let u = i / 2.0 / reciprocal_w;
        let v = j / 3.0 / reciprocal_w;
        let expected = [u, j, 0.25 + u * 0.25 + v * 0.5, 0.25]
            .map(|x| (x * 255.0).round() as u8);
        ensure!(pixel.iter().zip(expected).all(|(&got, want)| got.abs_diff(want) <= 1),
            "triangle weights mismatch at ({x}, {y}): got {pixel:?}, expected {expected:?}");
    }
    Ok(())
}

/// Two triangles share two vertices and carry different flat corner
/// differences. Even width and odd height avoid a center on the diagonal.
fn verify_indexed_weights(frame: Frame, row: &[u8], y: usize) -> Result<()> {
    ensure!(
        frame.width > 0 && y < frame.height as usize && row.len() == frame.width as usize * 4,
        "incomplete indexed triangle row"
    );
    let b = 1.0 - (y as f64 + 0.5) / f64::from(frame.height);
    for (x, pixel) in row.chunks_exact(4).enumerate() {
        let a = (x as f64 + 0.5) / f64::from(frame.width);
        let (j, w, color) = if a + b < 1.0 {
            (b, [1.0 - a - b, a / 2.0, b / 3.0], [0.25, 0.5, 0.75])
        } else {
            (1.0 - a, [(1.0 - b) / 2.0, (a + b - 1.0) / 4.0, (1.0 - a) / 3.0], [0.5, 1.0, 0.75])
        };
        let scale = w.iter().sum::<f64>();
        let scalar = w.iter().zip(color).map(|(t, c)| t * c).sum::<f64>() / scale;
        let expected = [w[1] / scale, j, scalar, color[1] - color[0]]
            .map(|x| (x * 255.0).round() as u8);
        ensure!(pixel.iter().zip(expected).all(|(&got, want)| got.abs_diff(want) <= 1),
            "indexed triangle weights mismatch at ({x}, {y}): got {pixel:?}, expected {expected:?}");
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

pub(crate) fn buffer(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    state: D3D12_RESOURCE_STATES,
    size: u64,
) -> Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: if heap == D3D12_HEAP_TYPE_DEFAULT {
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        } else {
            D3D12_RESOURCE_FLAG_NONE
        },
        ..Default::default()
    };
    resource(device, heap, &desc, state)
}

pub(crate) fn upload(device: &ID3D12Device, words: &[u32]) -> Result<ID3D12Resource> {
    let result = buffer(
        device,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
        std::mem::size_of_val(words) as u64,
    )?;
    let mut ptr = std::ptr::null_mut();
    // SAFETY: a newly allocated, write-only upload buffer of exactly this size.
    unsafe {
        result.Map(0, Some(&D3D12_RANGE::default()), Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "missing diagnostic upload");
        std::ptr::copy_nonoverlapping(words.as_ptr(), ptr.cast(), words.len());
        result.Unmap(0, None);
    }
    Ok(result)
}

fn heap_signature(
    device: &ID3D12Device,
    params: &[D3D12_ROOT_PARAMETER1],
) -> Result<ID3D12RootSignature> {
    indexed_signature(device, params, D3D12_ROOT_SIGNATURE_FLAG_NONE)
}

fn indexed_signature(
    device: &ID3D12Device,
    params: &[D3D12_ROOT_PARAMETER1],
    extra: D3D12_ROOT_SIGNATURE_FLAGS,
) -> Result<ID3D12RootSignature> {
    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED | extra,
                ..Default::default()
            },
        },
    };
    // SAFETY: the parameter outlives serialization and the blob remains
    // alive until the device has consumed its complete contents.
    unsafe {
        let mut blob = None;
        D3D12SerializeVersionedRootSignature(&desc, &mut blob, None)?;
        let blob = blob.context("missing diagnostic root signature")?;
        let bytes =
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        Ok(device.CreateRootSignature(0, bytes)?)
    }
}

fn compute_pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    mut program: Vec<u8>,
) -> Result<ID3D12PipelineState> {
    crate::d3dmetal::Backend::D3DMetal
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
        submit_lists(
            queue,
            fence,
            allocator,
            [Some(list.cast()?)],
            &crate::d3dmetal::volume::Cuts::default(),
            keep,
        )
    }
}

/// # Safety
/// All lists must be closed and use the supplied allocator. The caller
/// transfers resources needed by the lists and a fresh fence.
pub(crate) unsafe fn submit_lists<T>(
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    allocator: ID3D12CommandAllocator,
    lists: impl AsRef<[Option<ID3D12CommandList>]>,
    cuts: &crate::d3dmetal::volume::Cuts,
    keep: T,
) -> Result<T> {
    // SAFETY: same queue for all lists, one signal behind the final list.
    unsafe {
        cuts.execute(&queue, 0, lists.as_ref());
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
                std::mem::forget((queue, fence, allocator, lists, keep));
                signal.context("signal D3D12 fence")?;
                anyhow::bail!("D3D12 fence timed out");
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    Ok(keep)
}

fn pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    library: Option<&crate::pipeline::metal_library::Library>,
) -> Result<ID3D12PipelineState> {
    let vs = host::compile(SOURCE, s!("vertex"), s!("vs_5_0")).context("compile vertex shader")?;
    let ps = host::compile(SOURCE, s!("pixel"), s!("ps_5_0")).context("compile pixel shader")?;
    draw_pipeline(device, root, &vs, &ps, &[], library)
}

fn draw_pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    vs: &[u8],
    ps: &[u8],
    gs: &[u8],
    library: Option<&crate::pipeline::metal_library::Library>,
) -> Result<ID3D12PipelineState> {
    let code = |b: &[u8]| D3D12_SHADER_BYTECODE {
        pShaderBytecode: b.as_ptr().cast(),
        BytecodeLength: b.len(),
    };
    // SAFETY: the signature is borrowed for the synchronous create call.
    // ManuallyDrop matches the COM fields in the Windows descriptors.
    let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        pRootSignature: unsafe { std::mem::transmute_copy(root) },
        VS: code(vs),
        PS: code(ps),
        GS: if gs.is_empty() { D3D12_SHADER_BYTECODE::default() } else { code(gs) },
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
    // SAFETY: the shader buffers and the root signature outlive this call.
    let pso = unsafe { device.CreateGraphicsPipelineState(&desc) }?;
    if let Some(library) = library {
        return Ok(library.roundtrip("graphics", &[vs, ps, gs], pso, |lib, key| {
            // SAFETY: the original shader bytes and root are still live.
            unsafe { lib.LoadGraphicsPipeline(key, &desc) }
        })?);
    }
    Ok(pso)
}

enum Geometry {
    Vertex,
    Triangle(ID3D12Resource),
    Mesh,
    Replay(Box<crate::pipeline::host::replay::Probe>),
}

/// Exercise two triangles sharing indices through the geometry path.
/// No native mesh or barycentric feature is requested.
fn triangle_probe(device: &ID3D12Device, queue: &ID3D12CommandQueue) -> Result<()> {
    use crate::d3dmetal::Backend;
    use larp_shader::emit;
    let metal = Backend::D3DMetal;
    let mut vs = emit::triangle_weights_vertex();
    metal.identify_shader(&mut vs).map_err(anyhow::Error::msg)?;
    let source = emit::mesh_weights_pixel();
    let original = emit::translate(&source).context("translate triangle pixel shader")?;
    let (gs, ps) = metal.triangle_pair(&vs, &source, &original, false)
        .context("link geometry and pixel shaders")?;
    let root = host::root_signature_from_params(device, &[])?;
    let pipeline = draw_pipeline(device, &root, &vs, &ps, &gs, None).context("triangle weight pipeline")?;
    let indices = upload(device, &[0, 1, 2, 1, 3, 2])?;
    draw_frame(
        device, queue, &root, &pipeline, Geometry::Triangle(indices), None,
        Frame { width: 256, height: 129, split: 0 },
    )
}

/// Exercise the actual recompilation, signature linkage and D3D12 mesh
/// pipeline. Only the small linked version uses a native mesh stage.
/// The CPU side runs even on adapters without mesh support.
fn mesh_probe(
    device: &ID3D12Device,
    caps: &crate::hostcaps::Caps,
    replay: bool,
    check_weights: bool,
    check_triangle: bool,
) -> Result<()> {
    use crate::d3dmetal::Backend;
    let source = larp_shader::emit::mesh_probe_source();
    let ms = larp_shader::emit::translate(&source).context("translate synthetic mesh")?;
    let mut ps = larp_shader::emit::mesh_probe_pixel();
    let metal = Backend::D3DMetal;
    metal.identify_shader(&mut ps).map_err(anyhow::Error::msg)?;
    let linked = metal
        .linked(&source, &ms, Some(&ps))
        .context("link synthetic mesh")?;
    println!("D3D12: translated and linked the synthetic mesh.");
    // SAFETY: device remains live until the queue and frame are released.
    let queue: ID3D12CommandQueue = unsafe {
        device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
            ..Default::default()
        })?
    };
    if check_triangle && caps.replay_features() {
        triangle_probe(device, &queue).context("draw with the triangle geometry stage")?;
    }
    if replay && caps.replay_features() {
        for (indirect, weights) in [(false, false), (true, false), (false, true)] {
            if weights && !check_weights {
                continue;
            }
            let replay = crate::pipeline::host::replay::Probe::new(device, &ps, indirect, weights)?;
            let root = replay.pipeline.graphics_root.clone();
            let pipeline = replay.pipeline.draw.clone();
            draw_frame(
                device,
                &queue,
                &root,
                &pipeline,
                Geometry::Replay(Box::new(replay)),
                None,
                if weights { Frame { split: 0, ..FIRST } } else { FIRST },
            )
            .context("draw the compute mesh alternative")?;
        }
    }
    if !caps.mesh {
        println!(
            "D3D12: native mesh dispatch skipped, adapter lacks mesh shaders at shader model 6.6."
        );
        return Ok(());
    }
    let root = host::root_signature_from_params(device, &[])?;
    let pipeline = crate::pipeline::host::probe_mesh(device, &root, &linked, &ps)
        .context("create translated mesh pipeline")?;
    draw_frame(
        device,
        &queue,
        &root,
        &pipeline,
        Geometry::Mesh,
        None,
        FIRST,
    )
}

fn draw(device: &ID3D12Device, window: Option<&Window>) -> Result<()> {
    let root = host::root_signature_from_params(device, &[]).context("empty root signature")?;
    let pipeline = pipeline(device, &root, None).context("graphics pipeline")?;
    // SAFETY: The direct queue and window both outlive the entire flip chain.
    let mut queue: ID3D12CommandQueue = unsafe {
        device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
            ..Default::default()
        })?
    };
    let monitor = crate::d3dmetal::queue::enabled();
    if monitor {
        check_compute_queue(device)?;
    }
    let Some(window) = window else {
        if monitor {
            queue = crate::d3dmetal::queue::exercise(device, &queue)?;
        }
        return draw_frame(
            device,
            &queue,
            &root,
            &pipeline,
            Geometry::Vertex,
            None,
            FIRST,
        );
    };
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: FIRST.width,
        Height: FIRST.height,
        Format: FORMAT,
        SampleDesc: SAMPLE,
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
        ..Default::default()
    };
    // SAFETY: a live window on this thread, a direct queue and two flip buffers.
    let swap_chain = |queue: &ID3D12CommandQueue, frame: Frame| -> Result<IDXGISwapChain3> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: frame.width,
            Height: frame.height,
            ..desc
        };
        // SAFETY: the window lives through the last Present. The old
        // chain and all its buffers are released before a replacement.
        unsafe {
            let factory: IDXGIFactory2 = CreateDXGIFactory1()?;
            Ok(factory
                .CreateSwapChainForHwnd(queue, window.0, &desc, None, None)
                .context("create swap chain")?
                .cast()?)
        }
    };
    let mut swap = swap_chain(&queue, FIRST)?;
    let mut size = FIRST.size();
    for (i, frame) in SEQUENCE.into_iter().enumerate() {
        if monitor && i == 2 {
            queue = crate::d3dmetal::queue::exercise(device, &queue)?;
            drop(swap);
            swap =
                swap_chain(&queue, frame).context("recreate swap chain after queue replacement")?;
            size = frame.size();
        }
        if size != frame.size() {
            // draw_frame waits on a queue fence after Present, so this
            // resize and any swap-chain drop run only once the previous
            // Present has retired. Keep the check strict; no retry/skip.
            // SAFETY: The previous call returned after waiting on its direct
            // queue and the Present fence, dropping the list, RTV, readback
            // and all buffer references.
            unsafe {
                swap.ResizeBuffers(
                    2,
                    frame.width,
                    frame.height,
                    FORMAT,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )
            }
            .with_context(|| format!("resize swap chain to {}×{}", frame.width, frame.height))?;
            size = frame.size();
        }
        draw_frame(
            device,
            &queue,
            &root,
            &pipeline,
            Geometry::Vertex,
            Some(&swap),
            frame,
        )
        .with_context(|| format!("present frame {} ({}×{})", i + 1, frame.width, frame.height))?;
    }
    if monitor {
        println!(
            "D3D12: simulated queue loss recovered on direct and compute queues, swap chain recreated."
        );
    }
    println!("DXGI: Present accepted four frames across two buffer resizes.");
    Ok(())
}

fn check_compute_queue(device: &ID3D12Device) -> Result<()> {
    // SAFETY: dedicated to this diagnostic and contains no application work.
    let queue = unsafe {
        device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
            ..Default::default()
        })?
    };
    crate::d3dmetal::queue::exercise(device, &queue).context("compute queue recovery")?;
    Ok(())
}

fn draw_frame(
    device: &ID3D12Device,
    queue: &ID3D12CommandQueue,
    root: &ID3D12RootSignature,
    pipeline: &ID3D12PipelineState,
    geometry: Geometry,
    swap: Option<&IDXGISwapChain3>,
    frame: Frame,
) -> Result<()> {
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    // SAFETY: all COM inputs are kept alive through completion. The only
    // mapped read is after the fence, and uses exactly the allocated size.
    unsafe {
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, pipeline)?;
        let color: ID3D12Resource = if let Some(swap) = swap {
            let index = swap.GetCurrentBackBufferIndex();
            ensure!(index < 2, "invalid back buffer index {index}");
            let buffer: ID3D12Resource = swap.GetBuffer(index)?;
            let actual = buffer.GetDesc();
            ensure!(
                actual.Width == u64::from(frame.width)
                    && actual.Height == frame.height
                    && actual.Format == FORMAT,
                "DXGI returned a back buffer with the wrong size or format"
            );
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
                    Width: u64::from(frame.width),
                    Height: frame.height,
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
                Width: frame.length() as u64,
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
        list.SetGraphicsRootSignature(root);
        list.OMSetRenderTargets(1, Some(&rtv), false, None);
        list.ClearRenderTargetView(rtv, &[0., 0., 1., 1.], None);
        list.RSSetViewports(&[D3D12_VIEWPORT {
            Width: frame.width as f32,
            Height: frame.height as f32,
            MaxDepth: 1.,
            ..Default::default()
        }]);
        list.RSSetScissorRects(&[RECT {
            left: frame.split as i32,
            top: 0,
            right: frame.width as i32,
            bottom: frame.height as i32,
        }]);
        match geometry {
            Geometry::Triangle(ref indices) => {
                list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
                    BufferLocation: indices.GetGPUVirtualAddress(),
                    SizeInBytes: 24,
                    Format: DXGI_FORMAT_R32_UINT,
                }));
                list.DrawIndexedInstanced(6, 1, 0, 0, 0);
            }
            Geometry::Vertex => {
                list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                list.DrawInstanced(3, 1, 0, 0);
            }
            Geometry::Replay(ref replay) => replay.record(&list)?,
            Geometry::Mesh => list
                .cast::<ID3D12GraphicsCommandList6>()?
                .DispatchMesh(1, 1, 1),
        }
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
                        Width: frame.width,
                        Height: frame.height,
                        Depth: 1,
                        RowPitch: frame.pitch(),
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
        let (_, _, _, readback, _, _, geometry) = submit(
            queue.clone(),
            fence,
            allocator,
            list,
            (
                pipeline.clone(),
                root.clone(),
                color,
                readback,
                heap,
                swap.cloned(),
                geometry,
            ),
        )?;
        let mut ptr = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "readback returned a null pointer");
        // CopyTextureRegion need not write the padding after each row.
        let result = (0..frame.height as usize).try_for_each(|y| {
            let row = ptr.cast::<u8>().add(y * frame.pitch() as usize);
            let row = std::slice::from_raw_parts(row, frame.width as usize * 4);
            if matches!(&geometry, Geometry::Triangle(_)) {
                verify_indexed_weights(frame, row, y)
            } else if matches!(&geometry, Geometry::Replay(probe) if probe.weights) {
                verify_weights(frame, row, y)
            } else {
                verify_row(frame, row, y)
            }
        });
        readback.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        result?;
        let stage = match geometry {
            Geometry::Vertex => "draw",
            Geometry::Triangle(_) => "indexed triangle weights",
            Geometry::Mesh => "translated mesh dispatch",
            Geometry::Replay(ref replay) => replay.check()?,
        };
        println!(
            "D3D12: {stage}, fence and readback matched all {} pixels.",
            frame.width * frame.height
        );
        if let Some(swap) = swap {
            let status = swap.Present(1, DXGI_PRESENT(0));
            status.ok().context("present")?;
            ensure!(status.0 == 0, "Present returned {status:?} instead of S_OK");
            // D3DMetal's Present is still running after Present returns.
            // Wait on a fresh queue fence before returning so the next
            // ResizeBuffers or swap-chain drop cannot race PresentMTL4.
            let present_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            let signal = queue.Signal(&present_fence, 1);
            let start = Instant::now();
            loop {
                let value = present_fence.GetCompletedValue();
                ensure!(value != u64::MAX, "device removed during Present fence wait");
                if value >= 1 {
                    break;
                }
                if signal.is_err() || start.elapsed() >= Duration::from_secs(15) {
                    std::mem::forget(present_fence);
                    signal.context("signal D3D12 fence after Present")?;
                    anyhow::bail!("D3D12 fence timed out after Present");
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
    Ok(())
}

/// A successful simple draw alone cannot establish layer compatibility.
fn diagnostic_device() -> Result<(ID3D12Device, bool)> {
    Ok(match host::host_device() {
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
    })
}

/// Keep library evidence even if both attempts to open the device fail.
pub fn check(present: bool) -> Result<()> {
    let result = diagnostic_device();
    runtime::report();
    println!(
        "D3D12: compatibility profile {:?}.",
        crate::d3dmetal::backend()
    );
    let (device, full) = result?;
    let level = if full { "12.0" } else { "11.0" };
    println!(
        "D3D12: feature level {level} device created (Wine: {}).",
        host::on_wine()
    );
    println!(
        "D3D12: view heap protection {}.",
        crate::d3dmetal::view_batches().active()
    );
    budget::check(&device).context("shared graphics memory accounting")?;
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
    let rays = crate::rt::choice::configure(caps);
    println!("D3D12: ray walk mode {}.", rays.label());
    let mut missing = caps.missing();
    if crate::pipeline::metal_library::requested()
        && let Err(error) = library::check(&device, false)
    {
        println!("D3D12: pipeline library unavailable. Disable Pipeline libraries. {error:#}");
        missing.push("reusable pipeline libraries");
    }
    if crate::sparse::metal::requested() {
        match crate::sparse::metal::check(&device) {
            Ok(tier) => println!("D3D12: geometry tiles tier {tier} verified 262144 words."),
            Err(error) => {
                println!("D3D12: geometry tiles unavailable. Disable Sparse geometry. {error}");
                missing.push("verified sparse geometry");
            }
        }
    }
    if rays == crate::rt::choice::Path::Missing
        && crate::d3dmetal::backend() == crate::d3dmetal::Backend::D3DMetal
    {
        missing.push("DXR tier 1.1 or software ray walks");
    }
    if !full {
        missing.push("feature level 12.0");
    }
    if barriers.is_err() {
        missing.push("enhanced barriers");
    }
    let replay = caps.mesh_replay();
    let weights = caps.mesh_weights();
    let triangle = caps.triangle_weights();
    println!("D3D12: geometry weight fallback {triangle}.");
    println!("D3D12: triangle weight fallback {weights}.");
    println!("D3D12: compute mesh fallback {replay}.");
    if !caps.mesh && !replay {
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
    if caps.shader_model >= D3D_SHADER_MODEL_6_6.0 && caps.binding_tier3
        && !depth::check(&device).context("depth copies and shader reads")?
    {
        println!("D3D12: depth results disagree. On D3DMetal, compare the D24 and D32 paths and check the runtime version.");
        missing.push("correct D24 and D32 depth copies and shader reads");
    }
    println!(
        "D3D12: Wine shader helpers {}.",
        crate::wine_hlsl::enabled()
    );
    composite::check(&device).context("screen composition pixel comparison")?;
    crate::overlay::blend::check_pipeline(&device).context("overlay blend pipeline")?;
    println!("D3D12: composition and overlay pipelines created.");
    crate::indirect::check(&device).context("bound synthetic indirect arguments")?;
    mesh_probe(&device, caps, replay, weights, triangle).context("translated mesh check")?;
    images::check(&device, caps).context("writable texture checks")?;
    if caps.shader_model >= D3D_SHADER_MODEL_6_6.0 {
        if caps.binding_tier3 && !lighting::check(&device).context("packed lighting views")? {
            println!("D3D12: packed light mismatch. If the copy passed on D3DMetal, try Copy packed lighting.");
            missing.push("correct packed light aliases");
        }
        if caps.binding_tier3 && larp_shader::emit::metal_sample_offsets() {
            sampling::check(&device).context("translated texture offsets")?;
        }
        if caps.binding_tier3 && larp_shader::emit::metal_gradients() {
            sampling::gradients(&device, larp_shader::emit::metal_sample_offsets())
                .context("translated explicit gradients")?;
        }
        if caps.binding_tier3 && larp_shader::emit::metal_gather() {
            sampling::gather(&device, true).context("translated gather positions")?;
        }
        if caps.binding_tier3 && larp_shader::emit::metal_rgb32() {
            rgb::check(&device).context("three-channel buffer reads and writes")?;
        }
        if barriers.is_ok() && caps.binding_tier3 {
            volume::check(&device, crate::d3dmetal::volume::enabled())
                .context("volume read after compute writes")?;
        }
        match rays {
            crate::rt::choice::Path::Software => crate::rt::probe::software(&device)?,
            crate::rt::choice::Path::Hardware => crate::rt::probe::check(&device)?,
            _ => {}
        }
    }
    ensure!(
        missing.is_empty(),
        "layer graphics requirements unmet: {}",
        missing.join(", ")
    );
    Ok(())
}

#[test]
fn the_shared_edge_has_distinct_corner_numbers_on_each_side() {
    let frame = Frame { width: 2, height: 1, split: 0 };
    let row = [59, 128, 118, 64, 40, 64, 161, 128];
    verify_indexed_weights(frame, &row, 0).unwrap();
    for channel in 0..8 {
        let mut invalid = row;
        invalid[channel] = 0;
        assert!(verify_indexed_weights(frame, &invalid, 0).is_err());
    }
    assert!(verify_indexed_weights(frame, &row[..4], 0).is_err());
    assert!(verify_indexed_weights(frame, &row, 1).is_err());
}

#[test]
fn checks_clip_w_linear_y_and_the_corner_difference_independently() {
    let frame = Frame { width: 2, height: 1, split: 0 };
    // i = 1/8 and 3/8, j = 1/4. Normalized perspective weights
    // (i, j) are (3/37, 4/37) and (9/31, 4/31) respectively.
    let samples = [21, 64, 83, 64, 74, 64, 99, 64];
    verify_weights(frame, &samples, 0).unwrap();
    for channel in 0..samples.len() {
        let mut pixels = samples;
        pixels[channel] += 1;
        verify_weights(frame, &pixels, 0).unwrap();
        pixels[channel] += 1;
        assert!(verify_weights(frame, &pixels, 0).is_err());
    }
    assert!(verify_weights(frame, &samples[..4], 0).is_err());
    assert!(verify_weights(frame, &samples, 1).is_err());
}

#[test]
fn checks_every_frame_and_ignores_padding() {
    assert_ne!(FIRST.pitch(), LARGE.pitch());
    assert_eq!(
        SEQUENCE
            .windows(2)
            .filter(|w| w[0].size() != w[1].size())
            .count(),
        2
    );
    for frame in SEQUENCE {
        let length = frame.length();
        let pitch = frame.pitch() as usize;
        let width = frame.width as usize * 4;
        let split = frame.split as usize * 4;
        assert!(split > 0 && split < width && width < pitch);
        let mut bytes = vec![0xa5; length];
        let verify = |bytes: &[u8]| -> Result<()> {
            ensure!(bytes.len() == length, "wrong size");
            bytes
                .chunks_exact(pitch)
                .enumerate()
                .try_for_each(|(y, row)| verify_row(frame, &row[..width], y))
        };
        for row in bytes.chunks_exact_mut(pitch) {
            for (x, pixel) in row[..width].chunks_exact_mut(4).enumerate() {
                pixel.copy_from_slice(if x * 4 < split {
                    &[0, 0, 255, 255]
                } else {
                    &[0, 255, 0, 255]
                });
            }
        }
        verify(&bytes).unwrap();
        assert!(verify(&bytes[1..]).is_err());
        assert!(verify_row(frame, &bytes[..width - 1], 0).is_err());
        assert!(
            verify_row(
                Frame {
                    split: frame.split + 1,
                    ..frame
                },
                &bytes[..width],
                0
            )
            .is_err()
        );
        for index in [0, split - 1, split, length - pitch + width - 1] {
            bytes[index] ^= 1;
            assert!(verify(&bytes).is_err());
            bytes[index] ^= 1;
        }
    }
}

#[test]
#[ignore = "requires Windows WARP"]
fn warp_checks_translated_gather() -> Result<()> {
    // SAFETY: the adapter lives through creation and the output slot is valid.
    let mut device: Option<ID3D12Device> = None;
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        let warp: IDXGIAdapter1 = factory.EnumWarpAdapter()?;
        D3D12CreateDevice(&warp, D3D_FEATURE_LEVEL_11_0, &mut device)?;
    }
    let device = device.context("no WARP device")?;
    let caps = crate::hostcaps::of(&device);
    ensure!(
        caps.shader_model >= D3D_SHADER_MODEL_6_6.0 && caps.binding_tier3,
        "WARP lacks Shader Model 6.6 or binding tier 3"
    );
    sampling::gather(&device, true).context("WARP translated gather positions")?;
    // The boundary cases must reject the old f32 rounding path.
    ensure!(
        sampling::gather(&device, false).is_err(),
        "legacy f32 gather unexpectedly matched the exact boundary cases"
    );
    Ok(())
}

#[test]
#[ignore = "requires Windows WARP"]
fn warp_checks_translated_mesh() -> Result<()> {
    // SAFETY: the adapter lives through creation and the output slot is
    // valid. A runner with an older WARP can still check translation.
    let mut device: Option<ID3D12Device> = None;
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        let warp: IDXGIAdapter1 = factory.EnumWarpAdapter()?;
        D3D12CreateDevice(&warp, D3D_FEATURE_LEVEL_11_0, &mut device)?;
    }
    let device = device.context("no WARP device")?;
    runtime::report();
    library::check(&device, true)?;
    crate::sparse::metal::warp(&device)?;
    budget::check(&device)?;
    check_compute_queue(&device)?;
    composite::check(&device)?;
    // SAFETY: private WARP queue, with no application work.
    let queue = unsafe { device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())? };
    crate::d3dmetal::queue::exercise(&device, &queue)?;
    println!("D3D12: simulated queue loss recovered on WARP direct and compute queues.");
    let caps = crate::hostcaps::of(&device);
    if caps.shader_model >= D3D_SHADER_MODEL_6_6.0 && caps.binding_tier3 {
        sampling::check(&device).context("WARP translated texture offsets")?;
        for offsets in [false, true] {
            sampling::gradients(&device, offsets).context("WARP explicit gradients")?;
        }
        sampling::gather(&device, true).context("WARP translated gather positions")?;
        ensure!(depth::check(&device)?, "WARP depth readback differs");
        ensure!(lighting::check(&device)?, "WARP packed light readback differs");
        if host::enhanced_barriers(&device).is_ok() {
            volume::check(&device, false)?;
            volume::check(&device, true)?;
        }
        rgb::check(&device)?;
        crate::rt::probe::warp(&device)?;
        images::dimensions(&device, false)?;
        images::dimensions(&device, true)?;
        if caps.int64 && images::atomic_support(&device) {
            images::atomics(&device, images::AtomicMode::Native)?;
        }
        if caps.int64 && caps.wave_ops && caps.typed_uav_loads {
            // Contention failures can depend on wave scheduling. Require
            // every dispatch to return all values and release every lock.
            images::with_recovery(&device, images::AtomicMode::Locks, true)?;
            println!("D3D12: shared image lock recovery on WARP passed.");
            const ROUNDS: u32 = 64;
            println!("D3D12: WARP wave range {:?}.", caps.waves);
            for round in 1..=ROUNDS {
                images::atomics(&device, images::AtomicMode::Locks)
                    .with_context(|| format!("emulated image update check {round} of {ROUNDS}"))?;
                images::atomics(&device, images::AtomicMode::Folded)
                    .with_context(|| format!("combined image maximum check {round} of {ROUNDS}"))?;
            }
        }
    }
    mesh_probe(&device, caps, true, true, true)
}
