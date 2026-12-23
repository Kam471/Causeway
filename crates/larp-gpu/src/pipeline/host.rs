//! Host pipelines for title pipelines (decision 0007, step 3): the
//! title's graphics state with the translated shaders, under a root
//! signature of our own that the translated shaders' bindings define
//! (`larp_shader::emit`): per stage one block of root constants for the
//! user data, root views for the title's root views, static samplers for
//! the immediate samplers, and directly indexed heaps.

use std::borrow::Cow;
use std::ffi::{CStr, CString};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, RwLock};

use larp_shader::emit::{ROOT_CBV_SPACE, SAMPLER_SPACE, USER_DATA_SPACE};
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, PCSTR};

use super::{Shader, Translated};
use crate::host::{FastMap, host};

/// `LARP_PIPELINE_LOOKUP_FAST` (default on; `0`/`off` restores allocating a
/// fresh root key and formatting the shader name at each use): Tequila v0.5.2.
fn lookup_fast_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch_on("LARP_PIPELINE_LOOKUP_FAST");
        crate::said_switch(
            "LARP_PIPELINE_LOOKUP_FAST",
            on,
            "pipeline creation: root-key lookup buffers are reused and shader names formatted once",
        )
    })
}

pub(crate) mod replay;

/// A stream's graphics state, owned (the title's stream lives only for the
/// creation call). Subobjects the stream leaves out keep D3D12's defaults.
pub(crate) struct GraphicsState {
    blend: D3D12_BLEND_DESC,
    sample_mask: u32,
    rasterizer: D3D12_RASTERIZER_DESC,
    /// The title's own `DepthBias` before 16-bit depth scaling.
    title_bias: i32,
    /// The title's depth-stencil format is 16-bit (`D16_S8`).
    d16: bool,
    depth: D3D12_DEPTH_STENCIL_DESC,
    depth_bounds: bool,
    /// Input elements, their names pointing into `names`.
    inputs: Vec<D3D12_INPUT_ELEMENT_DESC>,
    names: Vec<CString>,
    strip_cut: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE,
    pub(crate) topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE,
    pub(crate) targets: D3D12_RT_FORMAT_ARRAY,
    depth_format: DXGI_FORMAT,
    samples: DXGI_SAMPLE_DESC,
    described: OnceLock<String>,
}

impl Default for GraphicsState {
    fn default() -> Self {
        let target = D3D12_RENDER_TARGET_BLEND_DESC {
            SrcBlend: D3D12_BLEND_ONE,
            DestBlend: D3D12_BLEND_ZERO,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ONE,
            DestBlendAlpha: D3D12_BLEND_ZERO,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            LogicOp: D3D12_LOGIC_OP_NOOP,
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let keep = D3D12_DEPTH_STENCILOP_DESC {
            StencilFailOp: D3D12_STENCIL_OP_KEEP,
            StencilDepthFailOp: D3D12_STENCIL_OP_KEEP,
            StencilPassOp: D3D12_STENCIL_OP_KEEP,
            StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        };
        GraphicsState {
            blend: D3D12_BLEND_DESC {
                RenderTarget: [target; 8],
                ..Default::default()
            },
            sample_mask: u32::MAX,
            rasterizer: D3D12_RASTERIZER_DESC {
                FillMode: D3D12_FILL_MODE_SOLID,
                CullMode: D3D12_CULL_MODE_BACK,
                DepthClipEnable: true.into(),
                ..Default::default()
            },
            title_bias: 0,
            d16: false,
            depth: D3D12_DEPTH_STENCIL_DESC {
                DepthEnable: true.into(),
                DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
                DepthFunc: D3D12_COMPARISON_FUNC_LESS,
                StencilReadMask: 0xff,
                StencilWriteMask: 0xff,
                FrontFace: keep,
                BackFace: keep,
                ..Default::default()
            },
            depth_bounds: false,
            inputs: Vec::new(),
            names: Vec::new(),
            strip_cut: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE_DISABLED,
            topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE_UNDEFINED,
            targets: D3D12_RT_FORMAT_ARRAY::default(),
            depth_format: DXGI_FORMAT_UNKNOWN,
            samples: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            described: OnceLock::new(),
        }
    }
}


/// `LARP_LIVE_STATE_REUSE` (default on; `0` or `off` restores the old
/// behaviour): reuse identical graphics states during live pipeline
/// creation (VODKA PR #2946, skuza-oss/vodka, GPL-3.0-or-later). Live
/// stream creation formats a graphics state for the pipeline key before
/// knowing whether replay already supplied the pipeline, and different
/// shaders can leave identical states resident; sharing the recent
/// states per creation thread avoids the duplicated owned inputs/names.
fn live_state_reuse() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_LIVE_STATE_REUSE"))
}

/// Recent live stream states per creation thread, most recent first.
/// Keep a few strong references even if replay already supplied the
/// pending pipeline and the live creation drops its state immediately.
const RECENT_STATES: usize = 8;

impl GraphicsState {
    pub(crate) fn share_stream(self) -> Arc<Self> {
        thread_local! {
            static RECENT: std::cell::RefCell<Vec<Arc<GraphicsState>>> =
                const { std::cell::RefCell::new(Vec::new()) };
        }
        // Bound the variable part of the retained states as well. Larger
        // layouts still go through normal pipeline creation.
        if !live_state_reuse()
            || self.inputs.len() > 32
            || self.names.iter().any(|name| name.as_bytes().len() > 64)
        {
            return Arc::new(self);
        }
        RECENT.with_borrow_mut(|recent| {
            if let Some(i) = recent.iter().position(|state| self.same_state(state)) {
                recent[..=i].rotate_right(1);
                return Arc::clone(&recent[0]);
            }
            let state = Arc::new(self);
            if recent.len() == RECENT_STATES {
                recent.pop();
            }
            recent.insert(0, Arc::clone(&state));
            state
        })
    }

    fn same_state(&self, other: &Self) -> bool {
        // Compare decoded fields, ignoring padding and the addresses of
        // owned names. Preserve the float bits, including signed zero.
        let raster = |r: D3D12_RASTERIZER_DESC| {
            (
                r.DepthBiasClamp.to_bits(),
                r.SlopeScaledDepthBias.to_bits(),
                D3D12_RASTERIZER_DESC {
                    DepthBiasClamp: 0.0,
                    SlopeScaledDepthBias: 0.0,
                    ..r
                },
            )
        };
        let input = |e: &D3D12_INPUT_ELEMENT_DESC| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: PCSTR::null(),
            ..*e
        };
        let Self {
            blend,
            sample_mask,
            rasterizer,
            title_bias,
            d16,
            depth,
            depth_bounds,
            inputs,
            names,
            strip_cut,
            topology,
            targets,
            depth_format,
            samples,
            described: _,
        } = self;
        *sample_mask == other.sample_mask
            && *topology == other.topology
            && *targets == other.targets
            && *depth_format == other.depth_format
            && *samples == other.samples
            && *strip_cut == other.strip_cut
            && *depth_bounds == other.depth_bounds
            && *title_bias == other.title_bias
            && *d16 == other.d16
            && *depth == other.depth
            && raster(*rasterizer) == raster(other.rasterizer)
            && *blend == other.blend
            && *names == other.names
            && inputs.iter().map(input).eq(other.inputs.iter().map(input))
    }
}

/// Integer render target formats: D3D12 cannot blend into them.
fn integer_format(f: DXGI_FORMAT) -> bool {
    matches!(
        f,
        DXGI_FORMAT_R32G32B32A32_UINT
            | DXGI_FORMAT_R32G32B32A32_SINT
            | DXGI_FORMAT_R32G32B32_UINT
            | DXGI_FORMAT_R32G32B32_SINT
            | DXGI_FORMAT_R16G16B16A16_UINT
            | DXGI_FORMAT_R16G16B16A16_SINT
            | DXGI_FORMAT_R32G32_UINT
            | DXGI_FORMAT_R32G32_SINT
            | DXGI_FORMAT_R10G10B10A2_UINT
            | DXGI_FORMAT_R8G8B8A8_UINT
            | DXGI_FORMAT_R8G8B8A8_SINT
            | DXGI_FORMAT_R16G16_UINT
            | DXGI_FORMAT_R16G16_SINT
            | DXGI_FORMAT_R32_UINT
            | DXGI_FORMAT_R32_SINT
            | DXGI_FORMAT_R8G8_UINT
            | DXGI_FORMAT_R8G8_SINT
            | DXGI_FORMAT_R16_UINT
            | DXGI_FORMAT_R16_SINT
            | DXGI_FORMAT_R8_UINT
            | DXGI_FORMAT_R8_SINT
    )
}

/// The title's blend state as the host takes it: blending off on integer
/// render targets. The console ignores blending there, and titles leave it
/// on (the world sets it on an `R8_UINT` target), but D3D12 does not allow
/// it: vkd3d-proton refuses such a pipeline with `E_INVALIDARG` ("using
/// integer format is not supported"), and its draws are lost. With one
/// description for every target, each target gets its own copy so the
/// others keep theirs.
fn host_blend(blend: &D3D12_BLEND_DESC, targets: &D3D12_RT_FORMAT_ARRAY) -> D3D12_BLEND_DESC {
    let count = (targets.NumRenderTargets as usize).min(8);
    let per_target = blend.IndependentBlendEnable.as_bool();
    let blends = |i: usize| {
        blend.RenderTarget[if per_target { i } else { 0 }]
            .BlendEnable
            .as_bool()
    };
    if !(0..count).any(|i| integer_format(targets.RTFormats[i]) && blends(i)) {
        return *blend;
    }
    let mut host = *blend;
    if !per_target {
        host.IndependentBlendEnable = true.into();
        host.RenderTarget = [blend.RenderTarget[0]; 8];
    }
    for i in 0..count {
        if integer_format(targets.RTFormats[i]) {
            host.RenderTarget[i].BlendEnable = false.into();
        }
    }
    host
}

/// The console's 16-bit depth with stencil family (`D16_UNORM_S8_UINT` and
/// its planes) is hosted at 24-bit depth (`crate::resource::pc_format` maps
/// 118 -> 45, 119 -> 46 and 120 -> 47). Native PC formats 45-47 are not in it.
const D16_CONSOLE: std::ops::RangeInclusive<u32> = 118..=120;

/// Whether the guest's raw depth-stencil format (before `pc_format`) is one
/// of the console's 16-bit depth formats.
fn console_d16(f: u32) -> bool {
    D16_CONSOLE.contains(&f)
}

/// A title bias step is 256 host steps when 16-bit depth is hosted as 24-bit depth.
fn d16_bias(bias: i32) -> i32 {
    bias.saturating_mul(256)
}

/// `LARP_D16_BIAS`: unset / `1` = on, `0` / `off` (trimmed, any case) = off.
fn d16_bias_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_D16_BIAS"))
}

/// The host rasterizer's bias: a 16-bit depth bias is scaled by 256 when the
/// title's bias was in 16-bit depth units but the host draws to 24-bit depth.
/// Adapted from larp-more-better v0.8.1 (GPL-3.0-or-later; Beer's `D16_S8`
/// depth-bias scaling, clancy-larp `87084edf`).
fn host_depth_bias(d16: bool, title_bias: i32, scale: bool) -> i32 {
    if d16 && scale { d16_bias(title_bias) } else { title_bias }
}

impl GraphicsState {
    /// Applies the 16-bit depth-bias scaling once either the rasterizer or
    /// the depth format has been read, whichever comes last in the stream.
    fn scale_bias(&mut self) {
        let on = d16_bias_on();
        if self.d16 && on && self.title_bias != 0 {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::info!("pipeline: 16-bit depth bias scaled x256 (LARP_D16_BIAS=0 keeps the title's bias)")
            });
        }
        self.rasterizer.DepthBias = host_depth_bias(self.d16, self.title_bias, on);
    }

    /// Takes in one subobject of a stream: its type, then its data at +4
    /// (+8 for those holding pointers). Whether it took anything from it.
    ///
    /// # Safety
    /// `at` points at a whole subobject of type `kind`.
    pub(crate) unsafe fn read(&mut self, kind: u32, at: *const u8) -> bool {
        // SAFETY: the caller passes a whole subobject.
        unsafe {
            let data = at.add(4);
            match kind {
                8 => self.blend = data.cast::<D3D12_BLEND_DESC>().read_unaligned(),
                9 => self.sample_mask = data.cast::<u32>().read_unaligned(),
                10 => {
                    self.rasterizer = data.cast::<D3D12_RASTERIZER_DESC>().read_unaligned();
                    self.title_bias = self.rasterizer.DepthBias;
                    self.scale_bias();
                }
                11 => {
                    self.depth = data.cast::<D3D12_DEPTH_STENCIL_DESC>().read_unaligned();
                    self.depth_bounds = false;
                }
                21 => {
                    let d = data.cast::<D3D12_DEPTH_STENCIL_DESC1>().read_unaligned();
                    self.depth_bounds = d.DepthBoundsTestEnable.as_bool();
                    self.depth = D3D12_DEPTH_STENCIL_DESC {
                        DepthEnable: d.DepthEnable,
                        DepthWriteMask: d.DepthWriteMask,
                        DepthFunc: d.DepthFunc,
                        StencilEnable: d.StencilEnable,
                        StencilReadMask: d.StencilReadMask,
                        StencilWriteMask: d.StencilWriteMask,
                        FrontFace: d.FrontFace,
                        BackFace: d.BackFace,
                    };
                }
                12 => {
                    let layout = at.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned();
                    if layout.pInputElementDescs.is_null() {
                        return false;
                    }
                    let elements = std::slice::from_raw_parts(
                        layout.pInputElementDescs,
                        layout.NumElements as usize,
                    );
                    self.names = elements
                        .iter()
                        .map(|e| CStr::from_ptr(e.SemanticName.0.cast()).to_owned())
                        .collect();
                    self.inputs = elements
                        .iter()
                        .zip(&self.names)
                        .map(|(e, name)| D3D12_INPUT_ELEMENT_DESC {
                            SemanticName: PCSTR(name.as_ptr().cast()),
                            Format: DXGI_FORMAT(
                                crate::resource::pc_format(e.Format.0 as u32) as i32
                            ),
                            ..*e
                        })
                        .collect();
                }
                13 => {
                    self.strip_cut =
                        D3D12_INDEX_BUFFER_STRIP_CUT_VALUE(data.cast::<i32>().read_unaligned())
                }
                14 => {
                    self.topology =
                        D3D12_PRIMITIVE_TOPOLOGY_TYPE(data.cast::<i32>().read_unaligned())
                }
                15 => {
                    self.targets = data.cast::<D3D12_RT_FORMAT_ARRAY>().read_unaligned();
                    for f in &mut self.targets.RTFormats {
                        f.0 = crate::resource::target_format(crate::resource::pc_format(
                            f.0 as u32,
                        )) as i32;
                    }
                }
                16 => {
                    let f = data.cast::<u32>().read_unaligned();
                    self.depth_format = DXGI_FORMAT(crate::resource::pc_format(f) as i32);
                    self.d16 = console_d16(f);
                    self.scale_bias();
                }
                17 => self.samples = data.cast::<DXGI_SAMPLE_DESC>().read_unaligned(),
                _ => return false,
            }
        }
        self.described.take();
        true
    }

    /// Everything the state holds, as text: part of a pipeline's name in
    /// its blob on disk and of the key a title pipeline has across runs.
    pub(crate) fn describe(&self) -> &str {
        self.described.get_or_init(|| self.format_description())
    }

    fn format_description(&self) -> String {
        let inputs: Vec<String> = self
            .inputs
            .iter()
            .zip(&self.names)
            .map(|(e, name)| {
                format!(
                    "{name:?} {} {} {} {} {} {}",
                    e.SemanticIndex, e.Format.0, e.InputSlot, e.AlignedByteOffset, e.InputSlotClass.0, e.InstanceDataStepRate
                )
            })
            .collect();
        let bounds = if self.depth_bounds {
            " depth-bounds"
        } else {
            ""
        };
        format!(
            "{:?} {} {:?} {:?}{bounds} {inputs:?} {} {} {:?} {} {:?}",
            self.blend,
            self.sample_mask,
            self.rasterizer,
            self.depth,
            self.strip_cut.0,
            self.topology.0,
            self.targets,
            self.depth_format.0,
            self.samples
        )
    }

    /// Whether the draws are a pass over the screen (DILIH's `screen_pass`):
    /// no vertex input, no depth or stencil test, a target, triangles. Such
    /// passes fill what later passes and frames read, so one is never
    /// skipped while its pipeline is made (`make::ready`).
    pub(crate) fn screen_pass(&self) -> bool {
        self.inputs.is_empty()
            && (self.depth_format == DXGI_FORMAT_UNKNOWN
                || !self.depth.DepthEnable.as_bool() && !self.depth.StencilEnable.as_bool())
            && self.targets.NumRenderTargets > 0
            && self.topology == D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE
    }

    fn depth1(&self) -> D3D12_DEPTH_STENCIL_DESC1 {
        let d = &self.depth;
        D3D12_DEPTH_STENCIL_DESC1 {
            DepthEnable: d.DepthEnable,
            DepthWriteMask: d.DepthWriteMask,
            DepthFunc: d.DepthFunc,
            StencilEnable: d.StencilEnable,
            StencilReadMask: d.StencilReadMask,
            StencilWriteMask: d.StencilWriteMask,
            FrontFace: d.FrontFace,
            BackFace: d.BackFace,
            DepthBoundsTestEnable: self.depth_bounds.into(),
        }
    }

    /// The vertex buffer slots the input layout reads.
    fn slots(&self) -> u32 {
        self.inputs
            .iter()
            .fold(0, |m, e| m | 1 << e.InputSlot.min(31))
    }

    /// The input elements with their byte offsets worked out.
    fn elements(&self) -> Vec<Input> {
        let mut next = [0u32; 32];
        self.inputs
            .iter()
            .map(|e| {
                let slot = e.InputSlot.min(31) as usize;
                let format = e.Format.0 as u32;
                let offset = if e.AlignedByteOffset == D3D12_APPEND_ALIGNED_ELEMENT {
                    next[slot]
                } else {
                    e.AlignedByteOffset
                };
                let bytes = crate::resource::element(format).map_or(0, |(b, _)| b as u32);
                // Saturating: a catalog record can name an offset near
                // u32::MAX, which wrapped (or panicked in debug) here.
                next[slot] = offset.saturating_add(bytes);
                Input {
                    slot: slot as u32,
                    offset,
                    format,
                    per_instance: e.InputSlotClass == D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA,
                }
            })
            .collect()
    }
}

/// One input element: vertex buffer slot, byte offset, format.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Input {
    pub(crate) slot: u32,
    pub(crate) offset: u32,
    pub(crate) format: u32,
    pub(crate) per_instance: bool,
}

/// The console's own primitive topology types.
const RECTANGLES: i32 = 19;
const QUADS: i32 = 32;

/// One stage of a host pipeline and where its bindings go.
pub(crate) struct Stage {
    pub(crate) shader: Arc<Shader>,
    /// The root parameter of its user data, and its size in dwords.
    pub(crate) user_data: Option<(u32, u32)>,
    /// Root parameters of its root views: (title root parameter, ours).
    pub(crate) root_cbvs: Vec<(u8, u32)>,
    pub(crate) root_srvs: Vec<(u8, u32)>,
    /// Root UAVs: one-view tables.
    pub(crate) root_uavs: Vec<(u8, u32)>,
    /// The program walks structures by the sites table
    /// (`larp_shader::emit::sites::listed`) and binds no host structure
    /// view: what `crate::rt::walks_bound` is told of at each bind.
    pub(crate) walks_listed: bool,
    /// Its replacement picks structures from the view heap
    /// (`crate::shader_replace::heap_structures`): each bind keeps what the
    /// heap's structure slots show (`crate::rt::heap_structures`).
    pub(crate) heap_structures: bool,
    /// The stage runs its program's quad mask variant (`Shader::quad_translated`).
    pub(crate) quad: bool,
    /// What a bind reads of the stage's program ([`Plan`]).
    pub(crate) plan: Arc<Plan>,
}

/// What a bind of a stage reads of its program alone, laid out once when
/// the host pipeline is made (`crate::draw`'s `bind` and `table_lists`).
pub(crate) struct Plan {
    /// It reads its view tables through lists (`t<SLOT_TABLES>`).
    pub(crate) lists: bool,
    /// It reads title memory by address (`t<SLOT_MEMORY>`); it traces a
    /// host structure (a structure view's root SRV).
    pub(crate) memory: bool,
    pub(crate) structures: bool,
    /// The root SRV slots whose raw view's early bytes the shader adds
    /// (`USER_VIEW_BIAS`), one bit per slot.
    pub(crate) biased: [u64; 4],
    /// The user-data entry that holds structure view k's title address:
    /// (root parameter, dword).
    pub(crate) structure_user: [Option<(u8, u32)>; larp_shader::emit::sites::RTAS_VIEWS as usize],
    /// The used-resource entries read through tables.
    pub(crate) table_used: Vec<larp_shader::UsedResource>,
    /// The tables whose user-data dword the stage reads or whose entries it
    /// names, by root parameter in order.
    pub(crate) tables: Vec<TablePlan>,
}

/// One table of a [`Plan`].
pub(crate) struct TablePlan {
    pub(crate) slot: u8,
    /// Its used-resource entries.
    pub(crate) used: Vec<larp_shader::UsedResource>,
    /// The kind the stage names entry k as (its first used-resource entry
    /// there), for k up to the highest entry it names.
    pub(crate) named: Vec<Option<larp_shader::ResourceType>>,
    /// The entries it names, a bit each (entry k: bit k % 64 of word
    /// k / 64): what a bind tests a list's owed entries against.
    pub(crate) named_bits: Vec<u64>,
    /// The views it picks by a root constant (`root_indexed_views`).
    pub(crate) indexed: Vec<larp_shader::resource::RootIndexedView>,
    /// The entries the shader moves halves through (`half_views`), in order,
    /// each once; and their dwords as the shader gives them.
    pub(crate) halves: Vec<u32>,
    pub(crate) half_dwords: Vec<u32>,
    /// The entries whose dword the shader takes as a view's slot alone
    /// (`slot_views`), as bits (entry k is bit k % 64 of word k / 64);
    /// `every_slot`: every entry of the table. At the others a buffer
    /// view's bytes may be named by their place.
    pub(crate) slot_bits: Vec<u64>,
    pub(crate) every_slot: bool,
    /// The constant views in the table the shader reads (`constant_reads`):
    /// dword of the view, end of its reads at fixed offsets, reads at
    /// computed ones. Read by the host's table binding to bound raw views by
    /// the actual descriptor size (`LARP_PROMOTED_CBV_BOUNDS`).
    pub(crate) constant_reads: Vec<(u32, u32, u32)>,
}

impl Plan {
    pub(super) fn of(t: &Translated) -> Plan {
        use larp_shader::RootType;
        use larp_shader::emit::{SLOT_MEMORY, SLOT_TABLES, USER_VIEW_BIAS, sites};
        let host = &t.host;
        let mut biased = [0u64; 4];
        for u in host.user_data.iter().filter(|u| u.root == RootType::Other(USER_VIEW_BIAS)) {
            biased[usize::from(u.slot / 64)] |= 1 << (u.slot % 64);
        }
        let mut structure_user = [None; sites::RTAS_VIEWS as usize];
        for (k, user) in structure_user.iter_mut().enumerate() {
            *user = host
                .user_data
                .iter()
                .find(|u| u.root == RootType::Other(sites::USER_RTAS + k as u32))
                .map(|u| (u.slot, u.dword));
        }
        let table_used: Vec<_> = t.used.iter().filter(|u| u.root == RootType::Table).copied().collect();
        let mut slots: Vec<u8> = host
            .user_data
            .iter()
            .filter(|u| u.root == RootType::Table)
            .map(|u| u.slot)
            .chain(table_used.iter().map(|u| u.slot))
            .collect();
        slots.sort_unstable();
        slots.dedup();
        let tables = slots
            .into_iter()
            .map(|slot| {
                let used: Vec<_> = table_used.iter().filter(|u| u.slot == slot).copied().collect();
                let mut named = Vec::new();
                for u in &used {
                    let k = (u.table_offset_dwords / 8) as usize;
                    if named.len() <= k {
                        named.resize(k + 1, None);
                    }
                    named[k].get_or_insert(u.kind);
                }
                let mut named_bits = vec![0u64; named.len().div_ceil(64)];
                for (k, _) in named.iter().enumerate().filter(|(_, kind)| kind.is_some()) {
                    named_bits[k / 64] |= 1 << (k % 64);
                }
                let half_dwords: Vec<u32> = host.half_views.iter().filter(|h| h.0 == slot).map(|h| h.1).collect();
                let mut halves: Vec<u32> = half_dwords.iter().map(|d| d / 8).collect();
                halves.sort_unstable();
                halves.dedup();
                TablePlan {
                    slot,
                    used,
                    named,
                    named_bits,
                    indexed: host.root_indexed_views.iter().filter(|v| v.table_slot == slot).copied().collect(),
                    halves,
                    half_dwords,
                    slot_bits: {
                        let mut bits = Vec::new();
                        for v in host.slot_views.iter().filter(|v| v.0 == slot && v.1 != larp_shader::emit::EVERY_ENTRY) {
                            let at = v.1 as usize / 64;
                            if bits.len() <= at {
                                bits.resize(at + 1, 0u64);
                            }
                            bits[at] |= 1 << (v.1 % 64);
                        }
                        bits
                    },
                    every_slot: host.slot_views.contains(&(slot, larp_shader::emit::EVERY_ENTRY)),
                    constant_reads: host
                        .constant_reads
                        .iter()
                        .filter(|r| r.0 == slot)
                        .map(|&(_, dword, end, computed)| (dword, end, computed))
                        .collect(),
                }
            })
            .collect();
        Plan {
            lists: host.root_srvs.contains(&SLOT_TABLES),
            memory: host.root_srvs.contains(&SLOT_MEMORY),
            structures: host.root_srvs.iter().any(|&s| sites::is_rtas_slot(s)),
            biased,
            structure_user,
            table_used,
            tables,
        }
    }

    /// Whether the shader adds the early bytes of root SRV `slot`'s raw view.
    pub(crate) fn biased(&self, slot: u8) -> bool {
        self.biased[usize::from(slot / 64)] & 1 << (slot % 64) != 0
    }
}

impl Stage {
    pub(crate) fn translated(&self) -> &Translated {
        if self.quad { self.shader.quad_translated() } else { self.shader.translated() }
            .expect("host pipelines are made from translated shaders")
    }
}

/// Serializes the first `SetPipelineState` of each host PSO across threads.
///
/// With deferred lists several translation threads can bind the same new PSO
/// at the same moment. On NVIDIA drivers two concurrent first binds of one PSO
/// can race on internal driver state (`nvwgf2umx.dll` crash or `0xC0000409`
/// fast-fail). One thread binds first while others for that PSO wait; every
/// later bind skips the lock after a single acquire load. Striped by PSO
/// address so unrelated first binds stay parallel (ported from VIctory-MA
/// `d6e5ab1f`). `LARP_PSO_FIRST_BIND_LOCK=0` disables it.
#[derive(Default)]
pub(crate) struct FirstBind(AtomicBool);

const FIRST_BIND_STRIPES: usize = 64;

static FIRST_BIND_LOCKS: [Mutex<()>; FIRST_BIND_STRIPES] =
    [const { Mutex::new(()) }; FIRST_BIND_STRIPES];

fn first_bind_lock_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        parse_first_bind_lock(std::env::var("LARP_PSO_FIRST_BIND_LOCK").ok().as_deref())
    })
}

fn parse_first_bind_lock(raw: Option<&str>) -> bool {
    !raw.map(str::trim).is_some_and(|v| {
        ["0", "off", "false", "no"]
            .iter()
            .any(|off| v.eq_ignore_ascii_case(off))
    })
}

fn first_bind_stripe(key: usize) -> usize {
    let mixed = (key as u64 >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (mixed >> 58) as usize & (FIRST_BIND_STRIPES - 1)
}

impl FirstBind {
    pub(crate) fn run<R>(&self, key: usize, bind: impl FnOnce() -> R) -> R {
        if self.0.load(std::sync::atomic::Ordering::Acquire) || !first_bind_lock_enabled() {
            return bind();
        }
        self.run_locked(key, bind)
    }

    #[cold]
    #[inline(never)]
    fn run_locked<R>(&self, key: usize, bind: impl FnOnce() -> R) -> R {
        let _held = FIRST_BIND_LOCKS[first_bind_stripe(key)]
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let result = bind();
        self.0.store(true, std::sync::atomic::Ordering::Release);
        result
    }
}

pub(crate) struct HostPipeline {
    /// Whether its program is one of the hair colour-table resolves, which
    /// name the two colour textures whose uploads are snapshotted at
    /// recording (`crate::hairtables`).
    pub(crate) hair_resolve: bool,
    /// A compute pipeline (else graphics).
    pub(crate) compute: bool,
    /// A mesh pipeline (graphics without vertex input).
    pub(crate) mesh: bool,
    /// When present, this guest mesh runs on a compute and a vertex PSO.
    /// The graphics root still has the original stage parameter numbers.
    pub(crate) replay: Option<Box<replay::Pipeline>>,
    pub(crate) pso: ID3D12PipelineState,
    pub(crate) root: ID3D12RootSignature,
    /// The raw-reflection sibling PSO of a raw program's compute pipeline
    /// (`crate::rrraw`), when one was asked for and made or reserved (ported
    /// from LMB v0.8.1).
    pub(crate) sibling: Option<Sibling>,
    /// Vertex, then pixel stage, or the compute stage.
    pub(crate) stages: Vec<Stage>,
    /// The vertex buffer slots it reads (bit per slot).
    pub(crate) slots: u32,
    pub(crate) inputs: Vec<Input>,
    /// Has the geometry stage that completes the console's rectangles
    /// (`larp_shader::emit::rect_list_gs`): its rectangle draws go out
    /// as the title gives them, three vertices a rectangle.
    pub(crate) rects: bool,
    /// Its shaders, for reports of slow submissions.
    pub(crate) name: String,
    /// Its depth, stencil, cull and blend state in short, for the frame
    /// listing (empty for compute).
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    pub(crate) state: String,
    /// The title's sample count and sample mask for it (1 and all enabled for
    /// compute): what the quad sample mask is compared with
    /// (`crate::draw::State::quad_class`).
    pub(crate) samples: u32,
    pub(crate) sample_mask: u32,
    /// A quad mask variant (`super::quad_pipeline`) of a title pipeline with
    /// no pixel stage, which it was given (`super::quad_mask_stage`).
    pub(crate) quad_stage: bool,
    /// What the card's time spent in it goes under (`crate::cardzones::pipeline`): made at its
    /// first mark and kept for the run.
    pub(crate) card_name: std::sync::OnceLock<&'static str>,
    /// Whether any thread has finished binding the PSO yet ([`FirstBind`]).
    pub(crate) first_bind: FirstBind,
}

/// `LARP_REFUSE_PIPELINES=<hash>[:all],...` (a test switch): the compute programs whose
/// pipelines are taken as refused by the host, as a driver that will not take them refuses
/// them (`E_INVALIDARG`), without asking it: the first creation alone, or (`:all`) the
/// retry too ([`retry_conservative`]). The hash's `:all`, if the program is listed.
fn refusal_asked(hash: &str) -> Option<bool> {
    static LISTED: std::sync::OnceLock<Vec<(String, bool)>> = std::sync::OnceLock::new();
    LISTED
        .get_or_init(|| refusals(&std::env::var("LARP_REFUSE_PIPELINES").unwrap_or_default()))
        .iter()
        .find(|(h, _)| h == hash)
        .map(|&(_, all)| all)
}

/// The entries of `LARP_REFUSE_PIPELINES`: 16-digit hashes, each with whether `:all` follows.
fn refusals(value: &str) -> Vec<(String, bool)> {
    value
        .split(',')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .filter_map(|e| {
            let (hash, all) = e.strip_suffix(":all").map_or((e, false), |h| (h, true));
            let ok = hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit());
            if !ok {
                tracing::warn!(entry = e, "LARP_REFUSE_PIPELINES: expects 16-digit shader hashes, this one is ignored");
            }
            ok.then(|| (hash.to_ascii_lowercase(), all))
        })
        .collect()
}

/// After the host refused the pipeline of compute program `cs` (`first`): the pipeline
/// made once more, under the same root signature, from the program's conservative
/// translation (`larp_shader::emit::translate_conservative`: no wave-size pin where every
/// host wave has that size), which binds what the first one does. Said loudly either way,
/// with the program's name: a program without a host pipeline has its dispatches dropped,
/// and what it would have written is then guarded against (`crate::indirect::guard`).
fn retry_conservative(
    cs: &Shader,
    root: &ID3D12RootSignature,
    root_blob: &[u8],
    first: &windows::core::Error,
) -> Option<ID3D12PipelineState> {
    let host = host()?;
    let name = super::make::entry_name(&cs.container).unwrap_or("?");
    let give_up = |why: &str| {
        tracing::error!(
            hash = %cs.hash,
            name,
            first = %first,
            "host pipeline: REFUSED, compute program left without a host pipeline: {why}; its dispatches are \
             dropped and indirect executions are bounded from the first one on"
        );
        None
    };
    let t = cs.translated()?;
    if t.replaced {
        return give_up("its code is a replacement's, which has no conservative form");
    }
    let mut again = match crate::shader_cache::host_shader_conservative(&cs.container) {
        Ok(again) => again,
        Err(e) => return give_up(&format!("the conservative translation failed ({e})")),
    };
    if let Err(error) = crate::d3dmetal::backend().identify_shader(&mut again.dxil) {
        return give_up(error);
    }
    if again.dxil == t.host.dxil {
        return give_up("the conservative translation is the same (no wave-size pin it may leave out)");
    }
    if (larp_shader::emit::HostShader { dxil: t.host.dxil.clone(), ..again.clone() }) != t.host {
        return give_up("the conservative translation binds otherwise");
    }
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        // SAFETY: a borrowed pointer the description never releases.
        pRootSignature: unsafe { std::mem::transmute_copy(root) },
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: again.dxil.as_ptr().cast(), BytecodeLength: again.dxil.len() },
        ..Default::default()
    };
    let blob = super::blobs::name("compute", root_blob, &[&again.dxil], "conservative");
    let made = match refusal_asked(&cs.hash) {
        Some(true) => Err(windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG)),
        // SAFETY: the description points at live data; the cached blob outlives the call.
        _ => super::blobs::pipeline(
            &blob,
            "compute",
            |lib, key| unsafe { lib.LoadComputePipeline(key, &desc) },
            |cached| unsafe {
                host.device.CreateComputePipelineState(&*with_cached(&desc, cached, |d, c| d.CachedPSO = c))
            },
        ),
    };
    match made {
        Ok(pso) => {
            tracing::warn!(
                hash = %cs.hash,
                name,
                first = %first,
                "host pipeline: REFUSED by the host, made again from the conservative translation (no wave-size pin); \
                 the program runs"
            );
            Some(pso)
        }
        Err(e) => {
            host.log_messages();
            give_up(&format!("the conservative translation was refused too ({e})"))
        }
    }
}

/// Logs a pipeline that gets no host pipeline, once per reason.
fn refuse(reason: &'static str, shaders: &[Arc<Shader>]) -> Option<HostPipeline> {
    static SEEN: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&reason) {
        seen.push(reason);
        tracing::warn!(?shaders, "host pipeline: none for this pipeline, {reason}");
    }
    None
}

impl HostPipeline {
    /// The pipeline state bound for `token`: the raw-reflection sibling when
    /// one is published for the token's program and keep mask, else the
    /// stock pipeline (ported from LMB v0.8.1).
    #[inline]
    pub(crate) fn bound_pso(&self, token: crate::rrraw::state::Token) -> &ID3D12PipelineState {
        match &self.sibling {
            None => &self.pso,
            Some(Sibling::Raw(raw)) => raw.bound(token).unwrap_or(&self.pso),
        }
    }

    /// Before a raw frame is bound: makes the cull sibling for the keep mask
    /// asked for this frame (`LARP_RR_RAW_KEEP`), ported from LMB v0.8.1.
    pub(crate) fn prepare_raw_frame(&self) {
        let (Some(Sibling::Raw(raw)), Some(stage)) = (&self.sibling, self.stages.first()) else { return };
        if raw.program == crate::rrraw::state::CULL
            && let Some(keep) = crate::rrraw::state::keep_asked()
        {
            raw.make(stage, &self.root, keep);
        }
    }

    /// Notes what a dispatch of `program` under `token` executed with `pso`
    /// bound: the sibling when it was the raw PSO, or the absent-sibling taint
    /// when a raw token asked for one and none was bound (ported from LMB
    /// v0.8.1).
    pub(crate) fn raw_executed(
        &self,
        list: &crate::host::HostList,
        program: u64,
        token: crate::rrraw::state::Token,
        boot: Option<crate::rrraw::state::BootFrame>,
        pso: usize,
    ) {
        let sibling = matches!(&self.sibling, Some(Sibling::Raw(raw))
            if raw.bound(token).is_some_and(|sibling| sibling.as_raw() as usize == pso));
        if let Some(frame) = boot {
            use crate::rrraw::state::{BootNote, boot_note};
            boot_note(list, frame, BootNote::Dispatch { program, sibling });
            return;
        }
        match raw_dispatch(token, sibling) {
            RawDispatch::Sibling => crate::rrraw::state::note_bound(program, token),
            RawDispatch::Absent => raw_sibling_absent(),
            RawDispatch::Stock => {}
        }
    }

    /// The first stage's shader hash as a number, if it parses.
    pub(crate) fn raw_program(&self) -> Option<u64> {
        self.raw_programs().next()
    }

    /// Every stage's shader hash as a number, in stage order.
    pub(crate) fn raw_programs(&self) -> impl Iterator<Item = u64> + Clone + '_ {
        self.stages.iter().filter_map(|stage| u64::from_str_radix(&stage.shader.hash, 16).ok())
    }

    /// A host pipeline for vertex and pixel shaders with the graphics
    /// state `g`, or for one compute shader. With `quad`, the quad mask
    /// variant of the graphics one (`super::quad_pipeline`).
    pub(crate) fn new(shaders: &[Arc<Shader>], g: Option<&GraphicsState>, quad: bool) -> Option<HostPipeline> {
        let _zone = larp_tracy::zone!("host pipeline", "{shaders:?}");
        // For the report when the host device is removed: what this thread
        // has on disk from here on.
        let cached_name = lookup_fast_on().then(|| format!("{shaders:?}"));
        let shader_name = || cached_name.clone().unwrap_or_else(|| format!("{shaders:?}"));
        super::blobs::label(shader_name());
        let find = |stage| shaders.iter().find(|s| s.stage == stage);
        let compute = match shaders {
            [cs] if cs.stage == "compute" => Some(cs),
            _ => None,
        };
        if compute.is_none()
            && shaders
                .iter()
                .any(|s| !matches!(s.stage, "vertex" | "pixel" | "mesh"))
        {
            return refuse(
                "only vertex, mesh, pixel and compute stages are translated",
                shaders,
            );
        }
        let mesh = find("mesh");
        if quad && compute.is_some() {
            return refuse("a quad mask variant of a compute pipeline", shaders);
        }
        // The variant's pixel stage where the pipeline has none.
        let quad_stage = match (quad, find("pixel"), mesh.or(find("vertex"))) {
            (true, None, Some(first)) => Some(super::quad_mask_stage(first)?),
            _ => None,
        };
        // Each stage, and whether it runs its program's quad mask variant.
        let stages = if let Some(cs) = compute {
            vec![(cs, D3D12_SHADER_VISIBILITY_ALL, false)]
        } else {
            let first = match (mesh, find("vertex")) {
                (Some(ms), _) => (ms, D3D12_SHADER_VISIBILITY_MESH, false),
                (None, Some(vs)) => (vs, D3D12_SHADER_VISIBILITY_VERTEX, false),
                (None, None) => return refuse("no vertex or mesh shader", shaders),
            };
            let mut stages = vec![first];
            stages.extend(find("pixel").map(|ps| (ps, D3D12_SHADER_VISIBILITY_PIXEL, quad)));
            stages.extend(quad_stage.as_ref().map(|ps| (ps, D3D12_SHADER_VISIBILITY_PIXEL, false)));
            stages
        };
        let host = host()?;
        // What the card lacks (`crate::hostcaps`): said here once a reason, not left to the
        // driver's refusal of each pipeline.
        let caps = crate::hostcaps::of(&host.device);
        let mut replay_mesh = if mesh.is_some() {
            if !host.mesh_shaders() {
                if !caps.mesh_replay() {
                    return refuse("the host GPU has no mesh shaders (or no shader model 6.6)", shaders);
                }
                true
            } else {
                caps.mesh_replay_forced()
            }
        } else {
            false
        };
        fn translation(s: &Shader, quad: bool) -> Option<&Translated> {
            if quad { s.quad_translated() } else { s.translated() }
        }
        for &(s, _, quad) in &stages {
            translation(s, quad)?;
        }
        let mut supply_weights = false;
        let mut geometry_weights = false;
        for &(s, visibility, quad) in &stages {
            let features = crate::hostcaps::features(&translation(s, quad)?.host.dxil);
            if let Some(why) = caps.lacks(features) {
                if visibility == D3D12_SHADER_VISIBILITY_PIXEL && mesh.is_some()
                    && caps.needs_weights(features) && caps.mesh_weights()
                {
                    // Even a native mesh device may need the vertex stage
                    // to supply the triangle basis. Recheck the new PS below.
                    replay_mesh = true;
                    supply_weights = true;
                } else if visibility == D3D12_SHADER_VISIBILITY_PIXEL
                    && mesh.is_none()
                    && g.is_some_and(|g| g.topology == D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE)
                    && caps.needs_weights(features) && caps.triangle_weights()
                {
                    geometry_weights = true;
                } else {
                    return refuse(why, shaders);
                }
            }
        }
        let triangle = if geometry_weights {
            let vertex = stages[0].0.translated()?;
            let &(shader, _, masked) = stages.get(1)?;
            let pixel = translation(shader, masked)?;
            if vertex.replaced || pixel.replaced {
                return refuse("cannot add triangle weights to a replacement shader", shaders);
            }
            let Some(pair) = super::catch_translation(shader.stage, &shader.hash, masked, || {
                Ok(crate::d3dmetal::backend().triangle_pair(
                    &vertex.host.dxil, &shader.container, &pixel.host, masked,
                ))
            }).ok().flatten() else {
                return refuse("unsupported pass-through geometry or triangle inputs", shaders);
            };
            for stage in [&pair.0, &pair.1] {
                if let Some(why) = caps.lacks(crate::hostcaps::features(stage)) {
                    return refuse(why, shaders);
                }
            }
            Some(pair)
        } else {
            None
        };
        // Only a guarded PSO needs a second translation. Its bytecode is
        // owned for this call, including the blob key. The original
        // bindings and the shared, single-stage cache remain untouched.
        let linked = if let Some(ms) = mesh
            && !replay_mesh
            && let Some(bytes) = crate::d3dmetal::backend().mesh_overflow(&ms.translated()?.host.dxil)
        {
            let original = ms.translated()?;
            let pixel = match stages.get(1) {
                Some(&(s, _, quad)) => Some(translation(s, quad)?),
                None => None,
            };
            tracing::debug!(bytes, "D3DMetal: mesh outputs exceed 32 KiB");
            let retry = || {
                if original.replaced || pixel.is_some_and(|ps| ps.replaced) {
                    return None;
                }
                super::catch_translation(ms.stage, &ms.hash, false, || {
                    Ok(crate::d3dmetal::backend().try_mesh_link(
                        &ms.container, &original.host, pixel.map(|ps| ps.host.dxil.as_slice()),
                    ))
                }).ok().flatten()
            };
            if let Some(code) = retry() {
                if let Some(why) = caps.lacks(crate::hostcaps::features(&code)) {
                    return refuse(why, shaders);
                }
                Some(code)
            } else if caps.mesh_replay() {
                // The guard still prevents an oversized native dispatch.
                replay_mesh = true;
                None
            } else {
                return refuse("D3DMetal mesh outputs over 32 KiB can stall the queue, draw skipped", shaders);
            }
        } else {
            None
        };
        // The root signature the translated shaders' bindings define.
        let mut params: Vec<D3D12_ROOT_PARAMETER1> = Vec::new();
        // The ranges table parameters point at, alive until the root
        // signature is made.
        let mut ranges: Vec<Box<D3D12_DESCRIPTOR_RANGE1>> = Vec::new();
        let mut samplers = Vec::new();
        // Where the driver keeps these static samplers (`super::samplers`).
        let mut places = Vec::new();
        let mut bound = Vec::new();
        for &(shader, visibility, quad) in &stages {
            let translated = translation(shader, quad)?;
            let t = &translated.host;
            let mut stage = Stage {
                shader: shader.clone(),
                user_data: None,
                root_cbvs: Vec::new(),
                root_srvs: Vec::new(),
                root_uavs: Vec::new(),
                walks_listed: !t.root_srvs.iter().any(|&s| larp_shader::emit::sites::is_rtas_slot(s))
                    && u64::from_str_radix(&shader.hash, 16).is_ok_and(larp_shader::emit::sites::listed),
                heap_structures: crate::shader_replace::heap_structures(&shader.hash),
                quad,
                plan: translated.plan(),
            };
            let dwords = t.user_data_dwords();
            if dwords > 0 {
                stage.user_data = Some((params.len() as u32, dwords));
                params.push(D3D12_ROOT_PARAMETER1 {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER1_0 {
                        Constants: D3D12_ROOT_CONSTANTS {
                            ShaderRegister: 0,
                            RegisterSpace: USER_DATA_SPACE,
                            Num32BitValues: dwords,
                        },
                    },
                    ShaderVisibility: visibility,
                });
            }
            for (slots, kind, out) in [
                (
                    &t.root_cbvs,
                    D3D12_ROOT_PARAMETER_TYPE_CBV,
                    &mut stage.root_cbvs,
                ),
                (
                    &t.root_srvs,
                    D3D12_ROOT_PARAMETER_TYPE_SRV,
                    &mut stage.root_srvs,
                ),
                (
                    &t.root_uavs,
                    D3D12_ROOT_PARAMETER_TYPE_UAV,
                    &mut stage.root_uavs,
                ),
            ] {
                for &slot in slots {
                    let uav = kind == D3D12_ROOT_PARAMETER_TYPE_UAV;
                    // A one-view table: the title's root UAVs, a view of
                    // the buffer's host copy whose size bounds the shader's
                    // writes, and our table lists (`SLOT_TABLES`), which the
                    // view of the scratch chunk bounds. Everything else is a
                    // root descriptor: the title's root SRVs and constant
                    // views, at their bytes in the host copy
                    // (`crate::draw`), and ours (the tables of strides and
                    // of raw view shifts, the directory of title memory by
                    // address and its fault notes, ray tracing's).
                    let tabled = if uav {
                        !(slot == larp_shader::emit::SLOT_FAULTS
                            || slot == larp_shader::emit::sites::SLOT_RT_COUNTS
                            || crate::rt::is_positions_slot(slot))
                    } else {
                        kind == D3D12_ROOT_PARAMETER_TYPE_SRV && slot == larp_shader::emit::SLOT_TABLES
                    };
                    if tabled {
                        ranges.push(Box::new(D3D12_DESCRIPTOR_RANGE1 {
                            RangeType: if uav {
                                D3D12_DESCRIPTOR_RANGE_TYPE_UAV
                            } else {
                                D3D12_DESCRIPTOR_RANGE_TYPE_SRV
                            },
                            NumDescriptors: 1,
                            BaseShaderRegister: u32::from(slot),
                            RegisterSpace: ROOT_CBV_SPACE,
                            Flags: D3D12_DESCRIPTOR_RANGE_FLAG_DESCRIPTORS_VOLATILE
                                | D3D12_DESCRIPTOR_RANGE_FLAG_DATA_VOLATILE,
                            OffsetInDescriptorsFromTableStart: 0,
                        }));
                        let range: *const D3D12_DESCRIPTOR_RANGE1 = &**ranges.last()?;
                        out.push((slot, params.len() as u32));
                        params.push(D3D12_ROOT_PARAMETER1 {
                            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 {
                                    NumDescriptorRanges: 1,
                                    pDescriptorRanges: range,
                                },
                            },
                            ShaderVisibility: visibility,
                        });
                        continue;
                    }
                    out.push((slot, params.len() as u32));
                    params.push(D3D12_ROOT_PARAMETER1 {
                        ParameterType: kind,
                        Anonymous: D3D12_ROOT_PARAMETER1_0 {
                            Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                                ShaderRegister: u32::from(slot),
                                RegisterSpace: ROOT_CBV_SPACE,
                                Flags: D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
                            },
                        },
                        ShaderVisibility: visibility,
                    });
                }
            }
            // The player's anisotropic filtering raises the title's samplers,
            // not a replacement shader's.
            let static_samplers = super::samplers::applied(&t.static_samplers, translated.replaced);
            places.extend(super::samplers::places(&host.device, &static_samplers));
            for (n, s) in static_samplers.iter().enumerate() {
                samplers.push(D3D12_STATIC_SAMPLER_DESC {
                    Filter: D3D12_FILTER(s.filter as i32),
                    AddressU: D3D12_TEXTURE_ADDRESS_MODE(s.address[0] as i32),
                    AddressV: D3D12_TEXTURE_ADDRESS_MODE(s.address[1] as i32),
                    AddressW: D3D12_TEXTURE_ADDRESS_MODE(s.address[2] as i32),
                    MipLODBias: s.mip_lod_bias,
                    MaxAnisotropy: s.max_anisotropy,
                    ComparisonFunc: D3D12_COMPARISON_FUNC(s.comparison as i32),
                    BorderColor: D3D12_STATIC_BORDER_COLOR(s.border as i32),
                    MinLOD: s.min_lod,
                    MaxLOD: s.max_lod,
                    ShaderRegister: n as u32,
                    RegisterSpace: SAMPLER_SPACE,
                    ShaderVisibility: visibility,
                });
            }
            bound.push(stage);
        }
        if replay_mesh {
            let ms = mesh?;
            let original = ms.translated()?;
            let g = g?;
            let pixel = match stages.get(1) {
                Some(&(s, _, quad)) => Some(translation(s, quad)?),
                None => None,
            };
            if original.replaced || pixel.is_some_and(|ps| ps.replaced) {
                return refuse("a replacement shader has no matching compute mesh translation", shaders);
            }
            let linked_pixel;
            let (pair, ps) = if supply_weights {
                let &(shader, _, masked) = stages.get(1)?;
                let pixel = pixel?;
                let Some((pair, mut code)) = super::catch_translation(shader.stage, &shader.hash, masked, || {
                    Ok(larp_shader::emit::mesh_replay_weights(
                        &ms.container, &original.host, &shader.container, &pixel.host, masked,
                    ))
                }).ok().flatten() else {
                    return refuse("unsupported triangle weights or per-corner inputs", shaders);
                };
                if let Some(why) = caps.lacks(crate::hostcaps::features(&code)) {
                    return refuse(why, shaders);
                }
                if crate::d3dmetal::backend().identify_shader(&mut code).is_err() {
                    return refuse("could not identify triangle weight shader", shaders);
                }
                tracing::debug!(?shaders, "D3DMetal: supplying triangle weights through vertex outputs");
                linked_pixel = code;
                (pair, linked_pixel.as_slice())
            } else {
                let Some(pair) = super::catch_translation(ms.stage, &ms.hash, false, || {
                    Ok(larp_shader::emit::mesh_replay(&ms.container, &original.host))
                }).ok().flatten() else {
                    return refuse("unsupported compute mesh layout or input bindings", shaders);
                };
                (pair, pixel.map_or(&[][..], |ps| ps.host.dxil.as_slice()))
            };
            let mask = if quad { u32::MAX } else { g.sample_mask };
            let replay = match replay::Pipeline::new(&host.device, pair, ps, g, mask, &params, &samplers) {
                Ok(pipeline) => Box::new(pipeline),
                Err(error) => {
                    tracing::warn!(%error, ?shaders, "D3DMetal: refused compute mesh pipeline");
                    host.log_messages();
                    return None;
                }
            };
            tracing::debug!(?shaders, "D3DMetal: mesh translated to compute and vertex");
            crate::host::name(&replay.draw, || format!("{shaders:?} mesh replay"));
            return Some(HostPipeline {
                hair_resolve: false,
                compute: false,
                mesh: true,
                pso: replay.draw.clone(),
                root: replay.graphics_root.clone(),
                replay: Some(replay),
                sibling: None,
                stages: bound,
                name: format!("{shaders:?}"),
                slots: 0,
                inputs: Vec::new(),
                rects: false,
                state: String::new(),
                samples: g.samples.Count.max(1),
                sample_mask: g.sample_mask,
                quad_stage: quad_stage.is_some(),
                card_name: std::sync::OnceLock::new(),
                first_bind: FirstBind::default(),
            });
        }
        let (root, mut root_blob) = match root_signature(&host.device, &params, &samplers, compute.is_some()) {
            Ok(root) => root,
            Err(e) => {
                tracing::warn!(error = %e, ?shaders, "host root signature: refused");
                return None;
            }
        };
        // Only names the cached blobs from here on.
        root_blob.extend(places);
        let code = |i: usize| {
            stages.get(i).and_then(|&(s, _, quad)| translation(s, quad)).map_or(
                D3D12_SHADER_BYTECODE::default(),
                |t| {
                    let bytes = match (i, &linked, &triangle) {
                        (0, Some(ms), _) => ms,
                        (1, _, Some((_, pixel))) => pixel,
                        _ => &t.host.dxil,
                    };
                    D3D12_SHADER_BYTECODE {
                        pShaderBytecode: bytes.as_ptr().cast(),
                        BytecodeLength: bytes.len(),
                    }
                },
            )
        };
        if compute.is_some() {
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                // SAFETY: a borrowed pointer the description never releases.
                pRootSignature: unsafe { std::mem::transmute_copy(&root) },
                CS: code(0),
                ..Default::default()
            };
            let name = super::blobs::name("compute", &root_blob, &[&code_bytes(&code(0))], "");
            // Before the host compiles it: a crash in the driver's compiler
            // leaves this line without the "made" line after it.
            tracing::trace!(?shaders, "host pipeline: creating");
            let made = super::blobs::pipeline(
                &name,
                "compute",
                // SAFETY: the same live signature and code as for creation.
                |lib, key| unsafe { lib.LoadComputePipeline(key, &desc) },
                // SAFETY: the description points at live data; the cached
                // blob outlives the call.
                |cached| unsafe {
                    host.device.CreateComputePipelineState(&*with_cached(&desc, cached, |d, c| d.CachedPSO = c))
                },
            );
            // `LARP_REFUSE_PIPELINES`: the refusal of a driver that will not take it, for tests.
            let made = match refusal_asked(&shaders[0].hash) {
                Some(_) => Err(windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG)),
                None => made,
            };
            let pso = match made {
                Ok(pso) => pso,
                Err(e) => {
                    tracing::warn!(error = %e, ?shaders, "host pipeline: refused");
                    host.log_messages();
                    retry_conservative(&shaders[0], &root, &root_blob, &e)?
                }
            };
            tracing::trace!(?shaders, "host pipeline: made");
            crate::host::name(&pso, || shader_name());
            let raw_program = bound.first().and_then(|stage| stage.shader.rr_raw_wanted());
            let sibling = match (bound.first(), raw_program) {
                (Some(stage), Some(program)) => {
                    let blob = root_blob.clone();
                    let name = move |bytes: &[u8]| super::blobs::name("compute", &blob, &[bytes], "");
                    Some(Sibling::Raw(RawSibling::new(program, stage, &host.device, &root, Box::new(name))))
                }
                _ => None,
            };
            return Some(HostPipeline {
                hair_resolve: crate::hairtables::resolves(&shaders[0].hash),
                compute: true,
                mesh: false,
                replay: None,
                pso,
                root,
                sibling,
                stages: bound,
                name: shader_name(),
                slots: 0,
                inputs: Vec::new(),
                rects: false,
                state: String::new(),
                samples: 1,
                sample_mask: u32::MAX,
                quad_stage: false,
                card_name: std::sync::OnceLock::new(),
                first_bind: FirstBind::default(),
            });
        }
        let Some(g) = g else {
            return refuse("graphics state not kept (plain description)", shaders);
        };
        let depth_bounds = if g.depth_bounds {
            if host.depth_bounds() {
                true
            } else {
                static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                if SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
                    tracing::warn!(
                        "depth bounds test: a pipeline enables it and the host GPU does not support it, its draws pass \
                         at every depth"
                    );
                }
                false
            }
        } else {
            false
        };
        // The variant's sample mask: all enabled, the quad mask in its place.
        let sample_mask = if quad { u32::MAX } else { g.sample_mask };
        let state: Cow<'_, str> = if quad {
            Cow::Owned(format!("{} quad mask", g.describe()))
        } else {
            Cow::Borrowed(g.describe())
        };
        if mesh.is_some() {
            // "triangles": the stream names its topology (`mesh_pipeline`).
            let name = super::blobs::name(
                "mesh triangles",
                &root_blob,
                &[&code_bytes(&code(0)), &code_bytes(&code(1))],
                &state,
            );
            // Before the host compiles it: a crash in the driver's compiler
            // leaves this line without the "made" line after it.
            tracing::trace!(?shaders, "host pipeline: creating");
            let pso = match mesh_pipeline(&host.device, &root, code(0), code(1), g, sample_mask, depth_bounds, &name) {
                Ok(pso) => pso,
                // Its blob is on disk: not made now (`super::blobs::unless_on_disk`).
                Err(_) if super::blobs::passed_over() => return None,
                Err(e) => {
                    tracing::warn!(error = %e, ?shaders, "host mesh pipeline: refused");
                    host.log_messages();
                    return None;
                }
            };
            tracing::trace!(?shaders, "host mesh pipeline: made");
            crate::host::name(&pso, || shader_name());
            return Some(HostPipeline {
                hair_resolve: false,
                compute: false,
                mesh: true,
                replay: None,
                pso,
                root,
                sibling: None,
                stages: bound,
                name: shader_name(),
                slots: 0,
                inputs: Vec::new(),
                rects: false,
                state: String::new(),
                samples: g.samples.Count.max(1),
                sample_mask: g.sample_mask,
                quad_stage: quad_stage.is_some(),
                card_name: std::sync::OnceLock::new(),
                first_bind: FirstBind::default(),
            });
        }

        // A pipeline the title makes for rectangles gets a geometry stage
        // that completes each one from the three vertices the vertex
        // shader made. Without it (refused here or by the host) the draws
        // fall back on what `draw` does for rectangles.
        let mut rect_gs = None;
        if g.topology.0 == RECTANGLES {
            let ps = stages.get(1).and_then(|&(s, _, quad)| translation(s, quad));
            let vs = &stages[0].0.translated()?.host.dxil;
            match larp_shader::emit::rect_list_gs(vs, ps.map(|t| &t.host.dxil[..])) {
                Ok(mut gs) => match crate::d3dmetal::backend().identify_shader(&mut gs) {
                    Ok(()) => rect_gs = Some(gs),
                    Err(error) => tracing::warn!(error, "rectangle geometry stage: invalid generated shader"),
                },
                Err(e) => tracing::warn!(error = %e, ?shaders, "rectangle geometry stage: not made, the draws fall back"),
            }
        }
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            // SAFETY: a borrowed pointer the description never releases.
            pRootSignature: unsafe { std::mem::transmute_copy(&root) },
            VS: code(0),
            PS: code(1),
            GS: triangle.as_ref().map(|(gs, _)| gs).or(rect_gs.as_ref())
                .map_or(D3D12_SHADER_BYTECODE::default(), |gs| {
                D3D12_SHADER_BYTECODE {
                    pShaderBytecode: gs.as_ptr().cast(),
                    BytecodeLength: gs.len(),
                }
            }),
            BlendState: host_blend(&g.blend, &g.targets),
            SampleMask: sample_mask,
            RasterizerState: g.rasterizer,
            DepthStencilState: g.depth,
            InputLayout: D3D12_INPUT_LAYOUT_DESC {
                pInputElementDescs: g.inputs.as_ptr(),
                NumElements: g.inputs.len() as u32,
            },
            IBStripCutValue: g.strip_cut,
            // The console's rectangle and quad types draw as triangles on
            // the host (see `draw`).
            PrimitiveTopologyType: match g.topology.0 {
                RECTANGLES | QUADS => D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                _ => g.topology,
            },
            NumRenderTargets: g.targets.NumRenderTargets,
            RTVFormats: g.targets.RTFormats,
            DSVFormat: g.depth_format,
            SampleDesc: g.samples,
            ..Default::default()
        };
        // A pipeline with the geometry stage has a name of its own on
        // disk; the others keep theirs.
        // Only a rectangle may fall back to a PSO without its GS below.
        // The triangle PS requires the GS outputs for every draw.
        let name = |rect: Option<&Vec<u8>>| match triangle.as_ref().map(|(gs, _)| gs).or(rect) {
            Some(gs) => super::blobs::name(
                if triangle.is_some() { "graphics triangle weights" } else { "graphics rectangles" },
                &root_blob,
                &[&code_bytes(&code(0)), &code_bytes(&code(1)), &gs[..]],
                &state,
            ),
            None => super::blobs::name(
                "graphics",
                &root_blob,
                &[&code_bytes(&code(0)), &code_bytes(&code(1))],
                &state,
            ),
        };
        let make = |desc: &D3D12_GRAPHICS_PIPELINE_STATE_DESC, name: &str| {
            if depth_bounds {
                return graphics_depth_bounds_pipeline(&host.device, &root, desc, g.depth1(), name);
            }
            super::blobs::pipeline(
                name,
                "graphics",
                // SAFETY: the full descriptor remains live through the call.
                |lib, key| unsafe { lib.LoadGraphicsPipeline(key, desc) },
                // SAFETY: the description points at live data; the cached
                // blob outlives the call.
                |cached| unsafe {
                    host.device.CreateGraphicsPipelineState(&*with_cached(desc, cached, |d, c| d.CachedPSO = c))
                },
            )
        };
        // Before the host compiles it: a crash in the driver's compiler
        // leaves this line without the "made" line after it.
        tracing::trace!(?shaders, "host pipeline: creating");
        let mut made = make(&desc, &name(rect_gs.as_ref()));
        if made.is_err() && super::blobs::passed_over() {
            // Its blob is on disk: not made now (`super::blobs::unless_on_disk`).
            return None;
        }
        if made.is_err() && rect_gs.is_some() {
            // The host refused the geometry stage: once more without it.
            tracing::warn!(?shaders, "host pipeline: refused with the rectangle geometry stage, made again without it");
            host.log_messages();
            desc.GS = D3D12_SHADER_BYTECODE::default();
            rect_gs = None;
            made = make(&desc, &name(None));
        }
        let pso = match made {
            Ok(pso) => pso,
            Err(e) => {
                tracing::warn!(error = %e, ?shaders, "host pipeline: refused");
                host.log_messages();
                return None;
            }
        };
        tracing::trace!(?shaders, "host pipeline: made");
        crate::host::name(&pso, || shader_name());
        tracing::trace!(
            ?shaders,
            depth = ?g.depth,
            depth_bounds,
            dsv = g.depth_format.0,
            targets = ?&g.targets.RTFormats[..g.targets.NumRenderTargets.min(8) as usize],
            blend = ?g.blend.RenderTarget[0],
            cull = g.rasterizer.CullMode.0,
            "host pipeline: graphics state"
        );
        Some(HostPipeline {
            hair_resolve: false,
            compute: false,
            mesh: false,
            replay: None,
            pso,
            root,
            sibling: None,
            stages: bound,
            name: shader_name(),
            slots: g.slots(),
            inputs: g.elements(),
            rects: rect_gs.is_some(),
            samples: g.samples.Count.max(1),
            sample_mask: g.sample_mask,
            quad_stage: quad_stage.is_some(),
            card_name: std::sync::OnceLock::new(),
            first_bind: FirstBind::default(),
            state: {
                let (d, r, b) = (&g.depth, &g.rasterizer, &g.blend.RenderTarget[0]);
                let face = |f: &D3D12_DEPTH_STENCILOP_DESC| {
                    format!(
                        "fail {} depth-fail {} pass {} func {}",
                        f.StencilFailOp.0, f.StencilDepthFailOp.0, f.StencilPassOp.0, f.StencilFunc.0
                    )
                };
                let bounds = if depth_bounds { " bounds true" } else { "" };
                format!(
                    "depth {} write {} func {}{bounds}; stencil {} read {:#x} write {:#x} front [{}] back [{}]; cull {} front-ccw {}; blend {} src {} dst {} op {} mask {:#x}",
                    d.DepthEnable.as_bool(),
                    d.DepthWriteMask.0,
                    d.DepthFunc.0,
                    d.StencilEnable.as_bool(),
                    d.StencilReadMask,
                    d.StencilWriteMask,
                    face(&d.FrontFace),
                    face(&d.BackFace),
                    r.CullMode.0,
                    r.FrontCounterClockwise.as_bool(),
                    b.BlendEnable.as_bool(),
                    b.SrcBlend.0,
                    b.DestBlend.0,
                    b.BlendOp.0,
                    b.RenderTargetWriteMask
                )
            },
        })
    }
}

/// The raw-reflection sibling of a compute pipeline (ported from LMB v0.8.1;
/// no RR strip sibling in this fork). Only the raw form is ported.
pub(crate) enum Sibling {
    Raw(RawSibling),
}

/// How many keep-mask siblings one program keeps (the cull program's masks
/// from `LARP_RR_RAW_KEEP`).
const RAW_KEEP_SLOTS: usize = 4;

/// The blob-name closure of a raw sibling: the root signature and the variant
/// DXIL in, the blob's cache name out.
type RawName = Box<dyn Fn(&[u8]) -> String + Send + Sync>;

struct KeepSlot<T> {
    key: u16,
    made: OnceLock<Option<T>>,
}

struct KeepSlots<T>([OnceLock<KeepSlot<T>>; RAW_KEEP_SLOTS]);

impl<T> KeepSlots<T> {
    fn new() -> Self {
        Self(Default::default())
    }

    fn made(&self, key: u16) -> Option<&T> {
        self.0.iter().filter_map(OnceLock::get).find(|slot| slot.key == key)?.made.get()?.as_ref()
    }

    fn reserve(&self, key: u16) -> Option<&KeepSlot<T>> {
        self.0
            .iter()
            .map(|slot| slot.get_or_init(|| KeepSlot { key, made: OnceLock::new() }))
            .find(|slot| slot.key == key)
    }

    /// Reserves a slot for `key` and makes its program once; returns the
    /// maker's result, or `None` when another thread made or reserved it.
    fn fill(&self, key: u16, make: impl FnOnce() -> Result<T, crate::rrraw::state::Refusal>) -> Option<crate::rrraw::state::SiblingResult> {
        let Some(slot) = self.reserve(key) else {
            return Some(Err(crate::rrraw::state::Refusal::NoSlot));
        };
        let mut published = None;
        slot.made.get_or_init(|| {
            let made = make();
            published = Some(made.as_ref().map(|_| ()).map_err(|refusal| *refusal));
            made.ok()
        });
        published
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawDispatch {
    Sibling,
    Absent,
    Stock,
}

fn raw_dispatch(token: crate::rrraw::state::Token, sibling_bound: bool) -> RawDispatch {
    match (sibling_bound, token.raw) {
        (true, _) => RawDispatch::Sibling,
        (false, true) => RawDispatch::Absent,
        (false, false) => RawDispatch::Stock,
    }
}

/// The keep-mask key of `program`'s sibling: only the cull program's sibling
/// varies by keep mask; the others have one per program.
fn raw_key(program: u64, keep: u16) -> u16 {
    if program == crate::rrraw::state::CULL { keep } else { 0 }
}

fn raw_bound_key(program: u64, token: crate::rrraw::state::Token) -> Option<u16> {
    token.raw.then(|| raw_key(program, token.knobs.keep))
}

pub(crate) struct RawSibling {
    program: u64,
    device: ID3D12Device,
    name: RawName,
    made: KeepSlots<ID3D12PipelineState>,
}

impl RawSibling {
    fn new(program: u64, stage: &Stage, device: &ID3D12Device, root: &ID3D12RootSignature, name: RawName) -> Self {
        let sibling = Self { program, device: device.clone(), name, made: KeepSlots::new() };
        // Eager make (this fork has no cached-only pipeline warm pass): the
        // boot sibling is made as the stock pipeline is.
        sibling.make(stage, root, crate::rrraw::state::boot_keep());
        sibling
    }

    #[inline]
    fn bound(&self, token: crate::rrraw::state::Token) -> Option<&ID3D12PipelineState> {
        self.made.made(raw_bound_key(self.program, token)?)
    }

    fn make(&self, stage: &Stage, root: &ID3D12RootSignature, keep: u16) {
        let filled = self.made.fill(raw_key(self.program, keep), || rr_raw_sibling(stage, &self.device, root, &self.name, keep));
        if let Some(result) = filled {
            crate::rrraw::state::note_sibling(self.program, keep, result);
        }
    }
}

#[cold]
fn raw_sibling_absent() {
    crate::rrraw::state::taint(crate::rrraw::state::Taint::Refused(crate::rrraw::SIBLING_ABSENT));
}

/// The host shader fields a binding depends on, comparing stock and raw
/// variant (ported from LMB v0.8.1 `dual::abi_difference`; this fork's
/// `HostShader` fields).
fn abi_difference(a: &larp_shader::emit::HostShader, b: &larp_shader::emit::HostShader) -> Option<&'static str> {
    let fields: [(&'static str, bool); 9] = [
        ("stage", a.stage == b.stage),
        ("user_data", a.user_data == b.user_data),
        ("static_samplers", a.static_samplers == b.static_samplers),
        ("root_cbvs", a.root_cbvs == b.root_cbvs),
        ("root_srvs", a.root_srvs == b.root_srvs),
        ("root_uavs", a.root_uavs == b.root_uavs),
        ("root_indexed_views", a.root_indexed_views == b.root_indexed_views),
        ("half_views", a.half_views == b.half_views),
        ("slot_views", a.slot_views == b.slot_views),
    ];
    fields.iter().find(|(_, same)| !same).map(|(name, _)| *name)
}

/// Makes the raw-reflection sibling PSO of `stage`'s compute program with
/// keep mask `keep`: the variant DXIL under the same root signature, refused
/// when the stock program binds as other than its translation, when the
/// variant's bindings differ from the stock translation's, when its code is
/// empty or the same as stock, or when the host refuses it.
fn rr_raw_sibling(
    stage: &Stage,
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    name: &dyn Fn(&[u8]) -> String,
    keep: u16,
) -> Result<ID3D12PipelineState, crate::rrraw::state::Refusal> {
    use crate::rrraw::state::Refusal;
    let hash = &stage.shader.hash;
    let stock = stage.translated();
    if stage.quad || stock.replaced {
        return Err(Refusal::BoundOther);
    }
    let other_keep;
    let variant = if keep == crate::rrraw::state::boot_keep() {
        stage.shader.rr_raw_translated()
    } else {
        other_keep = stage.shader.rr_raw_translated_for(keep);
        other_keep.as_deref()
    }
    .ok_or(Refusal::NoDxil)?;
    if let Some(field) = abi_difference(&stock.host, &variant.host) {
        return Err(Refusal::Abi(field));
    }
    if stock.host.samplers != variant.host.samplers {
        return Err(Refusal::Abi("samplers"));
    }
    let code = variant.host.dxil.as_slice();
    if code.is_empty() {
        return Err(Refusal::NoDxil);
    }
    if stock.host.dxil.as_slice() == code {
        return Err(Refusal::SameAsStock);
    }
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        // SAFETY: a borrowed pointer the description never releases.
        pRootSignature: unsafe { std::mem::transmute_copy(root) },
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
        ..Default::default()
    };
    let made = super::blobs::pipeline(
        &name(code),
        "compute",
        // SAFETY: the same live signature and code as for creation.
        |lib, key| unsafe { lib.LoadComputePipeline(key, &desc) },
        // SAFETY: the description points at live data; the cached blob outlives the call.
        |cached| unsafe {
            device.CreateComputePipelineState(&*with_cached(&desc, cached, |d, c| d.CachedPSO = c))
        },
    );
    match made {
        Ok(pso) => {
            crate::host::name(&pso, || format!("{hash} rr raw {keep:03x}"));
            Ok(pso)
        }
        Err(error) => {
            tracing::warn!(%hash, keep, %error, "rr raw variant: refused, the stock program stays bound");
            Err(Refusal::PsoRefused)
        }
    }
}

/// The host's cached pipeline in `cached` (none: an empty one), as a
/// description or a stream gives it at creation (`pipeline::blobs`).
fn cached_pso(cached: Option<&[u8]>) -> D3D12_CACHED_PIPELINE_STATE {
    cached.map_or(D3D12_CACHED_PIPELINE_STATE::default(), |bytes| D3D12_CACHED_PIPELINE_STATE {
        pCachedBlob: bytes.as_ptr().cast(),
        CachedBlobSizeInBytes: bytes.len(),
    })
}

/// A copy of `desc` with `cached` set in it by `set` (`pipeline::blobs`).
/// Bit for bit, and never dropped: the description's root signature is a
/// borrowed pointer that neither copy releases.
fn with_cached<D>(
    desc: &D,
    cached: Option<&[u8]>,
    set: impl FnOnce(&mut D, D3D12_CACHED_PIPELINE_STATE),
) -> std::mem::ManuallyDrop<D> {
    // SAFETY: a plain description; the copy is never dropped (above).
    let mut copy = std::mem::ManuallyDrop::new(unsafe { std::ptr::read(desc) });
    set(&mut copy, cached_pso(cached));
    copy
}

/// A stream subobject: its type, then its description, pointer-aligned.
#[repr(C, align(8))]
struct Sub<T>(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, T);

fn stream_pipeline<S>(
    device: &ID3D12Device,
    stream: &mut S,
    name: &str,
    kind: &str,
) -> windows::core::Result<ID3D12PipelineState> {
    use windows::core::Interface;
    /// The stream with a cached pipeline after its subobjects
    /// (`pipeline::blobs`).
    #[repr(C)]
    struct Cached<S> {
        stream: std::mem::ManuallyDrop<S>,
        cached: Sub<D3D12_CACHED_PIPELINE_STATE>,
    }
    let desc = D3D12_PIPELINE_STATE_STREAM_DESC {
        SizeInBytes: size_of::<S>(),
        pPipelineStateSubobjectStream: std::ptr::from_mut(stream).cast(),
    };
    let device = device.cast::<ID3D12Device2>()?;
    super::blobs::pipeline(
        name,
        kind,
        // SAFETY: the original descriptor has no cached subobject and its
        // stream remains live, including for a mesh pipeline.
        |lib, key| unsafe { lib.cast::<ID3D12PipelineLibrary1>()?.LoadPipeline(key, &desc) },
        |cached| match cached {
            // SAFETY: the stream holds whole subobjects pointing at live data.
            None => unsafe { device.CreatePipelineState(&desc) },
            Some(_) => {
                let mut with = Cached {
                    // SAFETY: subobjects of plain data and borrowed
                    // pointers, copied bit for bit and never dropped.
                    stream: std::mem::ManuallyDrop::new(unsafe { std::ptr::read(&*stream) }),
                    cached: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_CACHED_PSO, cached_pso(cached)),
                };
                let desc = D3D12_PIPELINE_STATE_STREAM_DESC {
                    SizeInBytes: size_of::<Cached<S>>(),
                    pPipelineStateSubobjectStream: std::ptr::from_mut(&mut with).cast(),
                };
                // SAFETY: as above; the cached blob outlives the call.
                unsafe { device.CreatePipelineState(&desc) }
            }
        },
    )
}

/// A graphics pipeline enabling the depth bounds test: `D3D12_GRAPHICS_PIPELINE_STATE_DESC`
/// has no field for `DepthBoundsTestEnable`, so it is created and loaded as a
/// pipeline-state stream with `DEPTH_STENCIL1`.
fn graphics_depth_bounds_pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    d: &D3D12_GRAPHICS_PIPELINE_STATE_DESC,
    depth: D3D12_DEPTH_STENCIL_DESC1,
    name: &str,
) -> windows::core::Result<ID3D12PipelineState> {
    use windows::core::Interface;
    #[repr(C)]
    struct Stream {
        root: Sub<*mut std::ffi::c_void>,
        vs: Sub<D3D12_SHADER_BYTECODE>,
        ps: Sub<D3D12_SHADER_BYTECODE>,
        blend: Sub<D3D12_BLEND_DESC>,
        mask: Sub<u32>,
        raster: Sub<D3D12_RASTERIZER_DESC>,
        depth: Sub<D3D12_DEPTH_STENCIL_DESC1>,
        input: Sub<D3D12_INPUT_LAYOUT_DESC>,
        strip_cut: Sub<D3D12_INDEX_BUFFER_STRIP_CUT_VALUE>,
        topology: Sub<D3D12_PRIMITIVE_TOPOLOGY_TYPE>,
        targets: Sub<D3D12_RT_FORMAT_ARRAY>,
        dsv: Sub<DXGI_FORMAT>,
        samples: Sub<DXGI_SAMPLE_DESC>,
    }
    #[repr(C)]
    struct StreamGs {
        base: Stream,
        gs: Sub<D3D12_SHADER_BYTECODE>,
    }
    let targets = D3D12_RT_FORMAT_ARRAY {
        RTFormats: d.RTVFormats,
        NumRenderTargets: d.NumRenderTargets,
    };
    let base = Stream {
        root: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw()),
        vs: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_VS, d.VS),
        ps: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, d.PS),
        blend: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, d.BlendState),
        mask: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, d.SampleMask),
        raster: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, d.RasterizerState),
        depth: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL1, depth),
        input: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_INPUT_LAYOUT, d.InputLayout),
        strip_cut: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_IB_STRIP_CUT_VALUE, d.IBStripCutValue),
        topology: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY, d.PrimitiveTopologyType),
        targets: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, targets),
        dsv: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, d.DSVFormat),
        samples: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, d.SampleDesc),
    };
    if d.GS.pShaderBytecode.is_null() {
        let mut stream = base;
        stream_pipeline(device, &mut stream, name, "graphics")
    } else {
        let mut stream = StreamGs {
            base,
            gs: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_GS, d.GS),
        };
        stream_pipeline(device, &mut stream, name, "graphics")
    }
}

fn probe_graphics() -> GraphicsState {
    let mut g = GraphicsState::default();
    g.depth.DepthEnable = false.into();
    g.depth.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ZERO;
    g.rasterizer.CullMode = D3D12_CULL_MODE_NONE;
    g.targets.NumRenderTargets = 1;
    g.targets.RTFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;
    g
}

/// Reuse the real mesh pipeline stream in the title-free guest test.
/// The diagnostic device has no on-disk PSO store.
pub(crate) fn probe_mesh(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    mesh: &[u8],
    pixel: &[u8],
) -> windows::core::Result<ID3D12PipelineState> {
    let g = probe_graphics();
    let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE {
        pShaderBytecode: bytes.as_ptr().cast(),
        BytecodeLength: bytes.len(),
    };
    mesh_pipeline(device, root, code(mesh), code(pixel), &g, u32::MAX, false, "synthetic mesh")
}

/// A mesh pipeline from the title's graphics state: the pipeline-state
/// stream form (no input layout).
///
/// The stream names a triangle topology, which D3D12 does not need for a
/// mesh shader but the debug layer wants to agree with the shader (1323).
/// The translation makes triangle mesh shaders only (`mesh_prologue`
/// refuses others).
fn mesh_pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    ms: D3D12_SHADER_BYTECODE,
    ps: D3D12_SHADER_BYTECODE,
    g: &GraphicsState,
    sample_mask: u32,
    depth_bounds: bool,
    name: &str,
) -> windows::core::Result<ID3D12PipelineState> {
    use windows::core::Interface;
    #[repr(C)]
    struct Stream<D> {
        root: Sub<*mut std::ffi::c_void>,
        ms: Sub<D3D12_SHADER_BYTECODE>,
        ps: Sub<D3D12_SHADER_BYTECODE>,
        blend: Sub<D3D12_BLEND_DESC>,
        mask: Sub<u32>,
        raster: Sub<D3D12_RASTERIZER_DESC>,
        depth: Sub<D>,
        targets: Sub<D3D12_RT_FORMAT_ARRAY>,
        dsv: Sub<DXGI_FORMAT>,
        samples: Sub<DXGI_SAMPLE_DESC>,
        topology: Sub<D3D12_PRIMITIVE_TOPOLOGY_TYPE>,
    }
    let build = |depth: Sub<_>| {
        let mut stream = Stream {
            root: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw()),
            ms: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, ms),
            ps: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, ps),
            blend: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, host_blend(&g.blend, &g.targets)),
            mask: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, sample_mask),
            raster: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, g.rasterizer),
            depth,
            targets: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, g.targets),
            dsv: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, g.depth_format),
            samples: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, g.samples),
            topology: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY,
                D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            ),
        };
        stream_pipeline(device, &mut stream, name, "mesh")
    };
    if depth_bounds {
        let mut stream = Stream {
            root: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw()),
            ms: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, ms),
            ps: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, ps),
            blend: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, host_blend(&g.blend, &g.targets)),
            mask: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, sample_mask),
            raster: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, g.rasterizer),
            depth: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL1, g.depth1()),
            targets: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, g.targets),
            dsv: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, g.depth_format),
            samples: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, g.samples),
            topology: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY,
                D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            ),
        };
        stream_pipeline(device, &mut stream, name, "mesh")
    } else {
        build(Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL, g.depth))
    }
}

/// The bytes of shader code (none for an absent stage).
fn code_bytes(code: &D3D12_SHADER_BYTECODE) -> Vec<u8> {
    if code.pShaderBytecode.is_null() {
        return Vec::new();
    }
    // SAFETY: a translation's own bytes, alive while its shader is.
    unsafe { std::slice::from_raw_parts(code.pShaderBytecode.cast::<u8>(), code.BytecodeLength) }.to_vec()
}

/// One parameter of a root signature as the cache's key
/// ([`RootKey`]): its kind, its register, its stage, and a table's ranges.
#[derive(Debug, PartialEq, Eq, Hash)]
enum ParamKey {
    Constants { register: u32, space: u32, count: u32, visibility: i32 },
    Table { ranges: Vec<RangeKey>, visibility: i32 },
    Descriptor { kind: i32, register: u32, space: u32, flags: i32, visibility: i32 },
}

/// One descriptor range of a table.
#[derive(Debug, PartialEq, Eq, Hash)]
struct RangeKey {
    kind: i32,
    count: u32,
    register: u32,
    space: u32,
    flags: i32,
    offset: u32,
}

/// One static sampler: every field the description's serialised bytes hold.
#[derive(Debug, PartialEq, Eq, Hash)]
struct SamplerKey {
    filter: i32,
    address: [i32; 3],
    mip_lod_bias: u32,
    max_anisotropy: u32,
    comparison: i32,
    border: i32,
    min_lod: u32,
    max_lod: u32,
    register: u32,
    space: u32,
    visibility: i32,
}

/// A distinct root signature description: the device, the stage set
/// (compute's is the only flag difference) and every parameter and static
/// sampler ([`ParamKey`], [`SamplerKey`]).
#[derive(Default, Debug, PartialEq, Eq, Hash)]
struct RootKey {
    device: usize,
    compute: bool,
    params: Vec<ParamKey>,
    samplers: Vec<SamplerKey>,
}

// Reuse only the lookup buffers. No borrowed descriptor pointers survive a
// lookup; a miss moves the complete key into the map, where equality still
// checks every field.
thread_local! {
    static ROOT_SCRATCH: std::cell::Cell<RootKey> = std::cell::Cell::default();
}

/// A root signature the cache holds, with its serialised blob (the bytes
/// the pipeline blob's name is hashed from).
struct CachedRoot(ID3D12RootSignature, Vec<u8>);
// SAFETY: D3D12 root signatures are immutable, free-threaded COM objects.
unsafe impl Send for CachedRoot {}
// SAFETY: as above.
unsafe impl Sync for CachedRoot {}

/// `LARP_ROOTSIG_CACHE`: the root signatures made, by their description.
/// Off, the map stays empty and every pipeline creates its own.
static ROOT_CACHE: LazyLock<RwLock<FastMap<RootKey, CachedRoot>>> = LazyLock::new(RwLock::default);

/// The cache's key for the description ([`ROOT_CACHE`]). Two descriptions
/// that serialise to the same bytes have the same key; the reverse holds
/// because every field the serialisation writes is in it.
fn root_key(
    device: usize,
    params: &[D3D12_ROOT_PARAMETER1],
    samplers: &[D3D12_STATIC_SAMPLER_DESC],
    compute: bool,
) -> RootKey {
    let mut key = if lookup_fast_on() {
        ROOT_SCRATCH.with(|cell| cell.take())
    } else {
        RootKey::default()
    };
    key.device = device;
    key.compute = compute;
    key.params.clear();
    key.params.extend(params.iter().map(|p| {
        let visibility = p.ShaderVisibility.0;
        // SAFETY: the union arm read is the one `ParameterType` names,
        // and a table's ranges are alive while the description is (the
        // caller keeps them in `ranges`).
        unsafe {
            if p.ParameterType == D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS {
                let c = p.Anonymous.Constants;
                ParamKey::Constants {
                    register: c.ShaderRegister,
                    space: c.RegisterSpace,
                    count: c.Num32BitValues,
                    visibility,
                }
            } else if p.ParameterType == D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE {
                let t = p.Anonymous.DescriptorTable;
                let ranges = if t.pDescriptorRanges.is_null() || t.NumDescriptorRanges == 0 {
                    Vec::new()
                } else {
                    std::slice::from_raw_parts(t.pDescriptorRanges, t.NumDescriptorRanges as usize)
                        .iter()
                        .map(|r| RangeKey {
                            kind: r.RangeType.0,
                            count: r.NumDescriptors,
                            register: r.BaseShaderRegister,
                            space: r.RegisterSpace,
                            flags: r.Flags.0,
                            offset: r.OffsetInDescriptorsFromTableStart,
                        })
                        .collect()
                };
                ParamKey::Table { ranges, visibility }
            } else {
                let d = p.Anonymous.Descriptor;
                ParamKey::Descriptor {
                    kind: p.ParameterType.0,
                    register: d.ShaderRegister,
                    space: d.RegisterSpace,
                    flags: d.Flags.0,
                    visibility,
                }
            }
        }
    }));
    key.samplers.clear();
    key.samplers.extend(samplers.iter().map(|s| SamplerKey {
        filter: s.Filter.0,
        address: [s.AddressU.0, s.AddressV.0, s.AddressW.0],
        mip_lod_bias: s.MipLODBias.to_bits(),
        max_anisotropy: s.MaxAnisotropy,
        comparison: s.ComparisonFunc.0,
        border: s.BorderColor.0,
        min_lod: s.MinLOD.to_bits(),
        max_lod: s.MaxLOD.to_bits(),
        register: s.ShaderRegister,
        space: s.RegisterSpace,
        visibility: s.ShaderVisibility.0,
    }));
    key
}

fn root_signature(
    device: &ID3D12Device,
    params: &[D3D12_ROOT_PARAMETER1],
    samplers: &[D3D12_STATIC_SAMPLER_DESC],
    compute: bool,
) -> windows::core::Result<(ID3D12RootSignature, Vec<u8>)> {
    // (`LARP_ROOTSIG_CACHE`: one signature per distinct description, by
    // device, flags, parameters and samplers. The description below is what
    // the key covers, so the serialised bytes are the ones an uncached
    // signature has: no pipeline blob's name moves.)
    let mut key = crate::perf_flags::rootsig_cache().then(|| root_key(device.as_raw() as usize, params, samplers, compute));
    if let Some(k) = key.as_ref()
        && let Some(cached) = ROOT_CACHE.read().unwrap_or_else(|e| e.into_inner()).get(k)
    {
        let root = (cached.0.clone(), cached.1.clone());
        if lookup_fast_on() {
            ROOT_SCRATCH.set(key.take().expect("key"));
        }
        return Ok(root);
    }
    let input = if compute {
        D3D12_ROOT_SIGNATURE_FLAG_NONE
    } else {
        D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT
    };
    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: windows::Win32::Graphics::Direct3D12::D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                NumStaticSamplers: samplers.len() as u32,
                pStaticSamplers: samplers.as_ptr(),
                Flags: input
                    | D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED
                    | D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED,
            },
        },
    };
    // SAFETY: the description points at live arrays; the blob is read in
    // full before it is released.
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        let mut error: Option<ID3DBlob> = None;
        if let Err(e) = D3D12SerializeVersionedRootSignature(&desc, &mut blob, Some(&mut error)) {
            if let Some(error) = error {
                let text = std::slice::from_raw_parts(
                    error.GetBufferPointer().cast::<u8>(),
                    error.GetBufferSize(),
                );
                tracing::warn!("host root signature: not serialized: {}", String::from_utf8_lossy(text));
            }
            return Err(e);
        }
        let blob = blob.ok_or_else(windows::core::Error::empty)?;
        let bytes =
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
        let blob = bytes.to_vec();
        if let Some(key) = key {
            let mut cache = ROOT_CACHE.write().unwrap_or_else(|e| e.into_inner());
            cache.entry(key).or_insert_with(|| CachedRoot(root.clone(), blob.clone()));
        }
        Ok((root, blob))
    }
}

#[cfg(test)]
mod rr_raw_slot_tests {
    use super::{KeepSlots, RAW_KEEP_SLOTS, RawDispatch, raw_bound_key, raw_dispatch, raw_key};
    use crate::rrraw::state::{CULL, Knobs, MATERIAL, OPAQUE, Refusal, Token, WATER, WATER_SSR};

    fn token(raw: bool, keep: u16) -> Token {
        Token { title_frame: 7, serial: 3, raw, issued: true, knobs: Knobs { keep, ..Knobs::BOOT } }
    }

    #[test]
    fn rr_raw_only_the_cull_is_keyed_by_the_keep_mask() {
        assert_eq!(raw_key(CULL, 0x444), 0x444);
        assert_eq!(raw_key(CULL, 0x244), 0x244);
        for program in [OPAQUE, WATER, WATER_SSR, MATERIAL] {
            assert_eq!(raw_key(program, 0x444), raw_key(program, 0x244), "{program:016x}");
        }
    }

    #[test]
    fn rr_raw_stock_token_selects_no_sibling() {
        for program in [OPAQUE, WATER, WATER_SSR, CULL, MATERIAL] {
            assert_eq!(raw_bound_key(program, Token::STOCK), None, "{program:016x}");
            assert_eq!(raw_bound_key(program, token(false, 0x244)), None, "{program:016x}");
            assert_eq!(raw_bound_key(program, token(true, 0x244)), Some(raw_key(program, 0x244)), "{program:016x}");
        }
    }

    #[test]
    fn rr_raw_keep_slots_hold_one_program_per_mask_and_make_each_once() {
        let slots = KeepSlots::<u32>::new();
        assert_eq!(slots.made(0x444), None);
        assert_eq!(slots.fill(0x444, || Ok(1)), Some(Ok(())));
        assert_eq!(slots.fill(0x244, || Ok(2)), Some(Ok(())));
        assert_eq!(slots.made(0x444), Some(&1));
        assert_eq!(slots.made(0x244), Some(&2));
        assert_eq!(slots.made(0x144), None);
        assert_eq!(slots.fill(0x444, || panic!("a mask that has its program is not made again")), None);
        assert_eq!(slots.made(0x444), Some(&1));
    }

    #[test]
    fn rr_raw_refused_mask_stays_refused_and_binds_nothing() {
        let slots = KeepSlots::<u32>::new();
        assert_eq!(slots.fill(0x744, || Err(Refusal::Abi("user_data"))), Some(Err(Refusal::Abi("user_data"))));
        assert_eq!(slots.made(0x744), None);
        assert_eq!(slots.fill(0x744, || panic!("a refused mask is not tried again")), None);
        assert_eq!(slots.fill(0x444, || Ok(1)), Some(Ok(())));
        assert_eq!(slots.made(0x444), Some(&1));
    }

    #[test]
    fn rr_raw_keep_slot_is_reserved_before_its_program_is_made_and_only_the_maker_reports() {
        let slots = std::sync::Arc::new(KeepSlots::<u32>::new());
        let (entered, has_entered) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let first = {
            let slots = slots.clone();
            std::thread::spawn(move || {
                slots.fill(0x244, || {
                    entered.send(()).unwrap();
                    released.recv().unwrap();
                    Ok(1)
                })
            })
        };
        has_entered.recv().unwrap();
        assert_eq!(slots.made(0x244), None, "a reserved mask binds nothing until its program is published");
        assert_eq!(slots.fill(0x444, || Ok(2)), Some(Ok(())), "another mask takes the next slot meanwhile");
        let (started, has_started) = std::sync::mpsc::channel();
        let second = {
            let slots = slots.clone();
            std::thread::spawn(move || {
                started.send(()).unwrap();
                slots.fill(0x244, || panic!("a reserved mask is not made a second time"))
            })
        };
        has_started.recv().unwrap();
        release.send(()).unwrap();
        assert_eq!(first.join().unwrap(), Some(Ok(())), "the maker reports what it published");
        assert_eq!(second.join().unwrap(), None, "the caller that found the mask reserved reports nothing");
        assert_eq!((slots.made(0x244), slots.made(0x444)), (Some(&1), Some(&2)));
    }

    #[test]
    fn rr_raw_dispatch_under_a_raw_token_without_a_published_sibling_is_absent() {
        let raw = token(true, 0x244);
        let bound = |slots: &KeepSlots<u32>, token: Token| {
            raw_dispatch(token, raw_bound_key(CULL, token).and_then(|key| slots.made(key)).is_some())
        };
        let slots = KeepSlots::<u32>::new();
        assert_eq!(bound(&slots, raw), RawDispatch::Absent, "a mask nobody made");
        assert_eq!(slots.fill(0x244, || Err(Refusal::PsoRefused)), Some(Err(Refusal::PsoRefused)));
        assert_eq!(bound(&slots, raw), RawDispatch::Absent, "a refused mask");
        let full = KeepSlots::<u32>::new();
        for mask in 0..RAW_KEEP_SLOTS as u16 {
            full.fill(mask, || Ok(0));
        }
        assert_eq!(full.fill(0x244, || Ok(1)), Some(Err(Refusal::NoSlot)));
        assert_eq!(bound(&full, raw), RawDispatch::Absent, "a mask past the last slot");
        let made = KeepSlots::<u32>::new();
        made.fill(0x244, || Ok(1));
        assert_eq!(bound(&made, raw), RawDispatch::Sibling, "the control: a published mask binds");
        assert_eq!(bound(&made, token(false, 0x244)), RawDispatch::Stock, "a stock token is not absent and binds no sibling");
        assert_eq!(bound(&made, Token::STOCK), RawDispatch::Stock);
    }

    #[test]
    fn rr_raw_mask_past_the_last_slot_is_refused_without_being_made() {
        let slots = KeepSlots::<u32>::new();
        for mask in 0..RAW_KEEP_SLOTS as u16 {
            assert_eq!(slots.fill(mask, || Ok(u32::from(mask))), Some(Ok(())));
        }
        assert_eq!(slots.fill(0x444, || panic!("no slot is left to hold it")), Some(Err(Refusal::NoSlot)));
        assert_eq!(slots.made(0x444), None);
        assert_eq!(slots.made(1), Some(&1));
    }
}

#[cfg(test)]
mod root_key_tests {
    use super::*;

    fn constants(register: u32, count: u32) -> D3D12_ROOT_PARAMETER1 {
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Constants: D3D12_ROOT_CONSTANTS {
                    ShaderRegister: register,
                    RegisterSpace: USER_DATA_SPACE,
                    Num32BitValues: count,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        }
    }

    fn table(count: u32, len: u32, ranges: &mut Vec<Box<D3D12_DESCRIPTOR_RANGE1>>) -> D3D12_ROOT_PARAMETER1 {
        ranges.push(Box::new(D3D12_DESCRIPTOR_RANGE1 {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: len,
            BaseShaderRegister: 3,
            RegisterSpace: ROOT_CBV_SPACE,
            Flags: D3D12_DESCRIPTOR_RANGE_FLAG_DESCRIPTORS_VOLATILE | D3D12_DESCRIPTOR_RANGE_FLAG_DATA_VOLATILE,
            OffsetInDescriptorsFromTableStart: 0,
        }));
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 {
                    NumDescriptorRanges: count,
                    pDescriptorRanges: &**ranges.last().expect("the range just added"),
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        }
    }

    /// The descriptions are read without a device (the key takes its
    /// identity as a number): identical ones key the same, and each field
    /// that reaches the serialised bytes tells them apart.
    #[test]
    fn identical_descriptions_key_the_same_and_each_field_tells_them_apart() {
        let a = constants(0, 4);
        let b = constants(0, 5);
        let c = constants(1, 4);
        assert_eq!(root_key(1, &[a], &[], true), root_key(1, &[a], &[], true));
        assert_ne!(root_key(1, &[a], &[], true), root_key(1, &[b], &[], true), "a constant's count");
        assert_ne!(root_key(1, &[a], &[], true), root_key(1, &[c], &[], true), "a constant's register");
        assert_ne!(root_key(1, &[a], &[], true), root_key(1, &[a], &[], false), "the stage set");
        assert_ne!(root_key(1, &[a], &[], true), root_key(2, &[a], &[], true), "the device");
        assert_ne!(root_key(1, &[a, a], &[], true), root_key(1, &[a], &[], true), "a parameter more");
    }

    #[test]
    fn root_lookup_reuses_storage_but_clears_previous_layout() {
        if !lookup_fast_on() {
            return;
        }
        let a = constants(1, 4);
        let key = root_key(1, &[a], &[], true);
        let storage = (key.params.as_ptr(), key.samplers.as_ptr());
        ROOT_SCRATCH.with(|cell| cell.set(key));
        let empty = root_key(2, &[], &[], false);
        assert_eq!((empty.device, empty.compute), (2, false));
        assert!(empty.params.is_empty() && empty.samplers.is_empty());
        assert_eq!((empty.params.as_ptr(), empty.samplers.as_ptr()), storage);
        ROOT_SCRATCH.with(|cell| cell.set(empty));
        let again = root_key(1, &[a], &[], true);
        assert_eq!((again.params.as_ptr(), again.samplers.as_ptr()), storage);
        assert_eq!(again, root_key(1, &[a], &[], true));
    }

    #[test]
    fn a_table_keys_its_ranges() {
        let mut ranges = Vec::new();
        let one = table(1, 1, &mut ranges);
        let two = table(1, 2, &mut ranges);
        assert_eq!(root_key(1, &[one], &[], false), root_key(1, &[one], &[], false));
        assert_ne!(root_key(1, &[one], &[], false), root_key(1, &[two], &[], false), "a range's count");
    }
}

#[cfg(test)]
mod refusal_tests {
    // A list of refused programs and the three hashes read from it: title
    // data (`larp_title`; the stub's are made up).
    larp_title::items!("crates-larp-gpu-src-pipeline-host--tests");

    #[test]
    fn refusals_are_read_by_hash_with_their_retry() {
        let listed = super::refusals(REFUSAL_LIST);
        assert_eq!(
            listed,
            [
                (REFUSAL_FIRST.to_owned(), false),
                (REFUSAL_SECOND.to_owned(), true),
                (REFUSAL_THIRD.to_owned(), true),
            ]
        );
        assert!(super::refusals("").is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A state with one input element per record: `[semantic_index, format,
    /// input_slot, aligned_byte_offset, input_slot_class, instance_data_step_rate]`.
    fn state_with(fields: &[[u32; 6]]) -> GraphicsState {
        let mut graphics = GraphicsState::default();
        for f in fields {
            graphics.inputs.push(D3D12_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR::null(),
                SemanticIndex: f[0],
                Format: DXGI_FORMAT(f[1] as i32),
                InputSlot: f[2],
                AlignedByteOffset: f[3],
                InputSlotClass: D3D12_INPUT_CLASSIFICATION(f[4] as i32),
                InstanceDataStepRate: f[5],
            });
        }
        graphics
    }

    const PER_VERTEX: u32 = 0;


    fn push_named(state: &mut GraphicsState, name: &str, index: u32, slot: u32, offset: u32) {
        state.names.push(CString::new(name).unwrap());
        let ptr = state.names.last().unwrap().as_ptr().cast();
        state.inputs.push(D3D12_INPUT_ELEMENT_DESC {
            SemanticName: PCSTR(ptr),
            SemanticIndex: index,
            Format: DXGI_FORMAT_R32G32B32_FLOAT,
            InputSlot: slot,
            AlignedByteOffset: offset,
            InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
            InstanceDataStepRate: 0,
        });
    }

    #[test]
    fn live_stream_reuses_owned_inputs_and_preserves_the_key_text() {
        let make = |name: &str, index| {
            let mut state = GraphicsState::default();
            push_named(&mut state, name, index, 1, 8);
            state
        };
        let first = make("POSITION", 1).share_stream();
        let text = first.describe().to_owned();
        let another = make("POSITION", 1);
        assert_ne!(first.inputs[0].SemanticName, another.inputs[0].SemanticName);
        assert_eq!(text, another.describe());
        let again = another.share_stream();
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(
            again.inputs[0].SemanticName.0,
            again.names[0].as_ptr().cast()
        );
        assert!(!Arc::ptr_eq(&first, &make("NORMAL", 1).share_stream()));
        assert!(!Arc::ptr_eq(&first, &make("POSITION", 2).share_stream()));
        let many = || {
            let mut state = GraphicsState::default();
            for i in 0..33 {
                push_named(&mut state, "POSITION", i, 0, i * 12);
            }
            state.share_stream()
        };
        assert!(!Arc::ptr_eq(&many(), &many()));
        let long = "X".repeat(65);
        let large = make(&long, 0).share_stream();
        assert!(!Arc::ptr_eq(&large, &make(&long, 0).share_stream()));
        // VODKA PR #2946 switch parse: on by default, 0/off restores.
        assert!(crate::portswitch::on(None));
        assert!(!crate::portswitch::on(Some("0")));
        assert!(!crate::portswitch::on(Some("off")));
    }

    #[test]
    fn a_16_bit_depth_bias_counts_24_bit_steps() {
        assert_eq!(d16_bias(0), 0);
        assert_eq!(d16_bias(2), 512);
        assert_eq!(d16_bias(-4), -1024);
        assert_eq!(d16_bias(i32::MAX), i32::MAX);
        assert_eq!(d16_bias(i32::MIN), i32::MIN);
    }

    #[test]
    fn d16_bias_scales_only_for_on_16_bit_depth() {
        assert_eq!(host_depth_bias(true, -4, true), -1024);
        assert_eq!(host_depth_bias(true, -4, false), -4);
        assert_eq!(host_depth_bias(false, -4, true), -4);
        assert_eq!(host_depth_bias(true, 0, true), 0);
        assert!(console_d16(118) && console_d16(119) && console_d16(120));
        assert!(!console_d16(45) && !console_d16(46) && !console_d16(47));
        assert!(!console_d16(44) && !console_d16(121));
        // LARP_D16_BIAS: on by default, 0/off restores the title's bias.
        assert!(crate::portswitch::on(None));
        assert!(!crate::portswitch::on(Some("0")));
        assert!(!crate::portswitch::on(Some("off")));
    }

    #[test]
    fn d16_bias_uses_the_title_format_in_either_stream_order() {
        #[repr(C)]
        struct Raster {
            kind: u32,
            desc: D3D12_RASTERIZER_DESC,
        }
        let raster = Raster {
            kind: 10,
            desc: D3D12_RASTERIZER_DESC {
                DepthBias: -4,
                DepthBiasClamp: 0.5,
                SlopeScaledDepthBias: 1.5,
                ..Default::default()
            },
        };
        assert_eq!(std::mem::offset_of!(Raster, desc), 4);
        let scaled = if d16_bias_on() { d16_bias(-4) } else { -4 };
        for guest in 118..=120 {
            let d16 = [16, guest];
            let subobjects = [(10, std::ptr::from_ref(&raster).cast()), (16, d16.as_ptr().cast())];
            for order in [subobjects, [subobjects[1], subobjects[0]]] {
                let mut g = GraphicsState::default();
                for (kind, data) in order {
                    assert!(unsafe { g.read(kind, data) });
                }
                assert_eq!(g.depth_format.0 as u32, crate::resource::pc_format(guest));
                assert_eq!(g.rasterizer.DepthBias, scaled, "guest format {guest}");
                assert_eq!(g.rasterizer.DepthBiasClamp, 0.5);
                assert_eq!(g.rasterizer.SlopeScaledDepthBias, 1.5);
            }
        }
        // Native PC formats 45-47 (D24_UNORM_S8_UINT and its planes) never
        // trigger the console-16-bit scaling, nor does a title bias of zero.
        for native in 45..=47 {
            let d24 = [16, native];
            let subobjects = [(10, std::ptr::from_ref(&raster).cast()), (16, d24.as_ptr().cast())];
            for order in [subobjects, [subobjects[1], subobjects[0]]] {
                let mut g = GraphicsState::default();
                for (kind, data) in order {
                    assert!(unsafe { g.read(kind, data) });
                }
                assert_eq!(g.depth_format, DXGI_FORMAT(native as i32));
                assert_eq!(g.rasterizer.DepthBias, -4, "native format {native}");
            }
        }
    }

    #[test]
    fn live_stream_checks_every_state_field_before_sharing() {
        let original = GraphicsState::default().share_stream();
        let check = |change: fn(&mut GraphicsState)| {
            let mut state = GraphicsState::default();
            change(&mut state);
            assert!(!state.same_state(&original));
            let text = state.describe().to_owned();
            let shared = state.share_stream();
            assert!(!Arc::ptr_eq(&shared, &original));
            assert_eq!(shared.describe(), text);
        };
        check(|s| s.sample_mask = 0);
        check(|s| s.blend.RenderTarget[7].RenderTargetWriteMask = 0);
        check(|s| s.rasterizer.DepthBiasClamp = -0.0);
        check(|s| s.rasterizer.SlopeScaledDepthBias = -0.0);
        check(|s| s.rasterizer.DepthBias = 1);
        check(|s| s.title_bias = 1);
        check(|s| s.d16 = true);
        check(|s| s.depth.DepthEnable = false.into());
        check(|s| s.depth_bounds = true);
        check(|s| s.strip_cut = D3D12_INDEX_BUFFER_STRIP_CUT_VALUE_0xFFFF);
        check(|s| s.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE);
        check(|s| s.targets.RTFormats[7] = DXGI_FORMAT_R8G8B8A8_UNORM);
        check(|s| s.depth_format = DXGI_FORMAT_D32_FLOAT);
        check(|s| s.samples.Quality = 1);
    }

    #[test]
    fn live_stream_evicts_old_states_without_invalidating_held_ones() {
        let state = |mask| {
            GraphicsState {
                sample_mask: mask,
                ..Default::default()
            }
            .share_stream()
        };
        let held = state(0);
        let old = Arc::downgrade(&state(1));
        for mask in 2..RECENT_STATES as u32 {
            state(mask);
        }
        assert!(Arc::ptr_eq(&held, &state(0)));
        state(RECENT_STATES as u32);
        assert!(old.upgrade().is_none());
        assert!(Arc::ptr_eq(&held, &state(0)));
        for mask in 1..=RECENT_STATES as u32 {
            state(mask);
        }
        assert!(!Arc::ptr_eq(&held, &state(0)));
        assert_eq!(held.describe(), state(0).describe());
    }

    #[test]
    fn elements_keeps_the_offsets_of_valid_records() {
        // A 4-byte format at offset 16, then an appended 4-byte element: the
        // offsets the pre-fix code produced must be the ones it still produces.
        let graphics = state_with(&[
            [0, 41, 0, 16, PER_VERTEX, 0],
            [1, 41, 0, u32::MAX, PER_VERTEX, 0],
        ]);
        let elements = graphics.elements();
        assert_eq!(elements.len(), 2);
        assert_eq!(elements[0].offset, 16);
        assert_eq!(elements[1].offset, 20);
        assert_eq!(elements[0].slot, 0);
        assert_eq!(elements[1].slot, 0);
    }

    #[test]
    fn elements_saturates_the_running_offset_near_u32_max() {
        // A record with AlignedByteOffset = u32::MAX - 1 and a 4-byte format,
        // then an appended element: pre-fix the running offset panicked in
        // debug and wrapped to 2 in release, so the appended element read
        // offset 2; it must now saturate at u32::MAX.
        let graphics = state_with(&[
            [0, 41, 0, u32::MAX - 1, PER_VERTEX, 0],
            [1, 41, 0, u32::MAX, PER_VERTEX, 0],
        ]);
        let elements = graphics.elements();
        assert_eq!(elements.len(), 2);
        assert_eq!(elements[0].offset, u32::MAX - 1);
        assert_eq!(elements[1].offset, u32::MAX);
    }

    #[test]
    fn a_pass_over_the_screen_is_told_from_geometry() {
        let mut g = GraphicsState { topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE, ..Default::default() };
        g.targets.NumRenderTargets = 1;
        assert!(g.screen_pass());
        // Depth bound but not tested: still over the screen (the default tests it).
        g.depth_format = DXGI_FORMAT_D32_FLOAT;
        assert!(!g.screen_pass());
        g.depth.DepthEnable = false.into();
        assert!(g.screen_pass());
        g.depth.StencilEnable = true.into();
        assert!(!g.screen_pass(), "stencil tested: geometry");
        g.depth.StencilEnable = false.into();
        g.inputs.push(D3D12_INPUT_ELEMENT_DESC::default());
        assert!(!g.screen_pass(), "vertex input: geometry");
        g.inputs.clear();
        g.targets.NumRenderTargets = 0;
        assert!(!g.screen_pass(), "no target: a depth-only pass");
    }

    #[test]
    fn first_bind_lock_parses_and_stripes() {
        assert!(parse_first_bind_lock(None));
        assert!(parse_first_bind_lock(Some("")));
        assert!(parse_first_bind_lock(Some("1")));
        assert!(!parse_first_bind_lock(Some("0")));
        assert!(!parse_first_bind_lock(Some(" off ")));
        assert!(!parse_first_bind_lock(Some("FALSE")));
        assert!(!parse_first_bind_lock(Some("no")));
        for i in 0..256 {
            assert!(first_bind_stripe(i * 16) < FIRST_BIND_STRIPES);
        }
        let fb = FirstBind::default();
        assert!(!fb.0.load(std::sync::atomic::Ordering::Acquire));
        let first = fb.run(0x1000, || 42);
        assert_eq!(first, 42);
        assert!(fb.0.load(std::sync::atomic::Ordering::Acquire));
        assert_eq!(fb.run(0x1000, || 99), 99);
    }
}
