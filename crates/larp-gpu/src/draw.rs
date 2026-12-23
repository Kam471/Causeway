//! Draws on the host GPU (decision 0007, step 3). A list keeps the state
//! the title sets for its draws (pipeline, descriptor heaps, root
//! arguments, vertex and index buffers, targets); each draw then brings the
//! host list up to date: the host pipeline and our root signature, the
//! user data the translated shaders read, the host copies of the buffers
//! and descriptors they read, and the states of the textures involved.
//! State the host keeps across draws (viewports, scissors, blend factor,
//! stencil reference, topology, targets) is set on the host list as the
//! title sets it.

use std::sync::atomic::{AtomicU64, Ordering};

use larp_shader::{ResourceType, RootType, UsedResource};

use crate::askwhy::{Ask, Who};
use crate::descriptor::View;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Interface;

use crate::host::HostList;
use crate::object::This;
use crate::pipeline::host::HostPipeline;
use crate::tablefill::Described;

/// Most root-constant dwords kept inside the root argument (64 bytes, one
/// cache line). Longer sets keep them in a vector.
const INLINE_CONST_WORDS: usize = 16;

/// A root's constant words (`LARP_CONST_WORDS=1`, off unless asked): up to
/// [`INLINE_CONST_WORDS`] inline, so the resets and updates of the lists that
/// set no more than that allocate nothing; a longer set is a vector, as
/// before.
#[derive(Debug, Clone)]
enum ConstWords {
    Inline {
        len: u8,
        data: [u32; INLINE_CONST_WORDS],
    },
    Heap(Vec<u32>),
}

/// `LARP_CONST_WORDS=1` (off unless asked; the thanos build keeps them so):
/// a root's constants up to [`INLINE_CONST_WORDS`] dwords stay inside the
/// root argument. Off, every set is a vector, as before.
fn inline_const_words() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_CONST_WORDS").is_ok_and(|v| v.trim() == "1");
        tracing::info!(on, "root constants: up to 16 dwords kept inline (LARP_CONST_WORDS)");
        on
    })
}

impl Default for ConstWords {
    fn default() -> Self {
        if inline_const_words() {
            Self::Inline {
                len: 0,
                data: [0; INLINE_CONST_WORDS],
            }
        } else {
            Self::Heap(Vec::new())
        }
    }
}

impl std::ops::Deref for ConstWords {
    type Target = [u32];

    fn deref(&self) -> &[u32] {
        match self {
            Self::Inline { len, data } => &data[..usize::from(*len)],
            Self::Heap(v) => v.as_slice(),
        }
    }
}

impl std::ops::DerefMut for ConstWords {
    fn deref_mut(&mut self) -> &mut [u32] {
        match self {
            Self::Inline { len, data } => &mut data[..usize::from(*len)],
            Self::Heap(v) => v.as_mut_slice(),
        }
    }
}

impl ConstWords {
    /// Grows to `new_len` words, filling the new ones with `fill`, or
    /// shortens.
    fn resize(&mut self, new_len: usize, fill: u32) {
        match self {
            Self::Inline { len, data } => {
                let old = usize::from(*len);
                if new_len <= INLINE_CONST_WORDS {
                    if new_len > old {
                        data[old..new_len].fill(fill);
                    }
                    *len = new_len as u8;
                } else {
                    let mut v = Vec::with_capacity(new_len);
                    v.extend_from_slice(&data[..old]);
                    v.resize(new_len, fill);
                    *self = Self::Heap(v);
                }
            }
            Self::Heap(v) => v.resize(new_len, fill),
        }
    }
}

/// A root argument as the title set it.
#[derive(Debug, Clone, Default)]
enum Root {
    #[default]
    None,
    /// A descriptor table's first descriptor (an address in a heap).
    Table(u64),
    Constants(ConstWords),
    /// A root view's GPU address, and the size the engine's setter stored
    /// for it right before the bind (`crate::rootsize`; 0: none).
    View(u64, u64),
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct VertexView {
    address: u64,
    size: u32,
    stride: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct IndexView {
    address: u64,
    size: u32,
    format: u32,
}

/// Sets `views` into the slots from `start`; whether any slot changed.
fn set_vertex_slots(slots: &mut [VertexView], start: usize, views: &[VertexView]) -> bool {
    let mut changed = false;
    for (i, v) in views.iter().enumerate() {
        if let Some(slot) = slots.get_mut(start + i) {
            changed |= *slot != *v;
            *slot = *v;
        }
    }
    changed
}

/// What a depth view does with its texture ([`depth_state`]): writes it
/// or only tests it, as the legacy state of each
/// (`crate::host::HostList::uses`).
const DEPTH_WRITE: u32 = 0x10;
const DEPTH_READ: u32 = 0x20;

thread_local! {
    /// While a stage's tables are walked (`State::bind`): whether that
    /// stage's shader can store to buffers (`Translated::stores`).
    static STORES: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// The grid of pixels last read after a draw on this thread
    /// (`State::cells_after`): the host list, the target and the grid's
    /// first slot. The next draw there takes it as its "before".
    #[cfg(feature = "diagnostics")]
    static CELLS_READ: std::cell::Cell<(usize, usize, u64)> = const { std::cell::Cell::new((0, 0, 0)) };
    /// While a draw or dispatch is prepared (`State::bind`): the title
    /// textures its views move to unordered access, and those it reads
    /// through a view in another format that is a view of the texture
    /// itself (`crate::formatviews`).
    static CAST_USE: std::cell::RefCell<CastUse> = const {
        std::cell::RefCell::new(CastUse {
            written: Vec::new(),
            #[cfg(feature = "diagnostics")]
            read: Vec::new(),
            #[cfg(feature = "diagnostics")]
            both: false,
        })
    };
}

// The decoration bake's pixel shaders by hash (`BAKE_PIXEL_SHADERS`): title data (`larp_title`).
larp_title::items!("crates-larp-gpu-src-draw");

// A buffer range a shader names through an unordered access view is given
// to shaders as written (snapshot before the submission, compare and write
// back after) only if that shader's code can store to buffers. The title
// binds buffers its shaders only read through such views, and every range
// declared costs a snapshot and a compare of its bytes: 3.97 GB a frame in
// 31 submissions, 0.49 s of snapshots and 0.28 s of comparing.

/// What the quad sample mask does to a draw ([`State::quad_class`]).
#[derive(Clone, Copy)]
enum Quad {
    /// Every pixel of the quad as the pipeline's own sample mask has it: drawn
    /// with the pipeline.
    Whole,
    /// Bit `(x & 1) | (y & 1) << 1` set: the pixel at window position (x, y)
    /// has a sample enabled; and whether a pixel has some of its samples but
    /// not all (drawn as if all were: the variant kills whole pixels).
    Pixels(u32, bool),
}

/// Diagnostics: the quad sample mask's counts ([`quad_report`]).
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
enum QuadN {
    /// Per frame: masks set, of them not all enabled, of those put back by a
    /// pipeline set before a draw used them, and of those a draw used (of
    /// several set before one draw, the last).
    Set,
    SetOther,
    ResetUnused,
    UsedSets,
    /// Per frame: draws with a mask other than their pipeline's, by the
    /// pixels of the quad it enables (none: drawn for what their first stage
    /// stores), then 1 to 4.
    Pixels0,
    Pixels1,
    Pixels2,
    Pixels3,
    Pixels4,
    /// Per frame: of those, drawn with the variant, drawn whole, and with a
    /// pixel of only some of its samples; draws not recorded (no pixel).
    Variant,
    Whole,
    Partial,
    Skipped,
    /// Since the start: pixel programs' variants translated, of programs the
    /// console depth-tests before they run, of those storing through views;
    /// variant pipelines made, of them given a pixel stage.
    Translated,
    TranslatedFirst,
    TranslatedFirstStores,
    Made,
    MadeStage,
}

#[cfg(feature = "diagnostics")]
static QUAD: [AtomicU64; 18] = [const { AtomicU64::new(0) }; 18];

#[cfg(feature = "diagnostics")]
fn quad_count(n: impl Into<usize>, by: u64) {
    QUAD[n.into()].fetch_add(by, Ordering::Relaxed);
}

#[cfg(feature = "diagnostics")]
impl From<QuadN> for usize {
    fn from(n: QuadN) -> usize {
        n as usize
    }
}

/// Diagnostics: a pixel program's quad mask variant was translated; whether the
/// console depth-tests the program before it runs, and whether it stores.
#[cfg(feature = "diagnostics")]
pub(crate) fn quad_variant_translated(first: bool, stores: bool) {
    quad_count(QuadN::Translated, 1);
    if first {
        quad_count(QuadN::TranslatedFirst, 1);
        if stores {
            quad_count(QuadN::TranslatedFirstStores, 1);
        }
    }
}

/// Diagnostics: a quad mask variant pipeline was made; whether it was given a
/// pixel stage.
#[cfg(feature = "diagnostics")]
pub(crate) fn quad_variant_made(stage: bool) {
    quad_count(QuadN::Made, 1);
    if stage {
        quad_count(QuadN::MadeStage, 1);
    }
}

/// Diagnostics: each distinct quad sample mask value, the first time it is set
/// (at most 1,024 of them).
#[cfg(feature = "diagnostics")]
fn quad_value_seen(mask: u64) {
    static SEEN: std::sync::Mutex<Option<crate::host::FastSet<u64>>> = std::sync::Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_with(Default::default);
    if seen.len() < 1024 && seen.insert(mask) {
        let fields = [0, 1, 2, 3].map(|i| format!("{:#06x}", (mask >> (16 * i)) & 0xffff));
        tracing::debug!(
            frame = crate::frame::current(),
            "quad sample mask: first set: {mask:#018x} (by pixel of the quad, x even y even, x odd y even, x even y \
             odd, x odd y odd: {})",
            fields.join(" ")
        );
    }
}

/// The quad sample mask lines (diagnostics), per frame and since the start.
#[cfg(feature = "diagnostics")]
fn quad_report(frames: f64) {
    use QuadN::*;
    let take = |n: QuadN| QUAD[n as usize].swap(0, Ordering::Relaxed) as f64 / frames;
    let [set, other, reset, used] = [Set, SetOther, ResetUnused, UsedSets].map(take);
    let [p0, p1, p2, p3, p4] = [Pixels0, Pixels1, Pixels2, Pixels3, Pixels4].map(take);
    let [variant, whole, partial, skipped] = [Variant, Whole, Partial, Skipped].map(take);
    let total = |n: QuadN| QUAD[n as usize].load(Ordering::Relaxed);
    tracing::debug!(
        "  quad sample mask, per frame: {set:.1} set ({other:.1} not all enabled, {used:.1} of those used by a draw, \
         {reset:.1} put back by a pipeline set before any draw used them); draws with a mask other than their \
         pipeline's: {:.1} by the pixels of the quad enabled: 1 {p1:.1}, 2 {p2:.1}, 3 {p3:.1}, 4 (fewer samples) \
         {p4:.1}, none {p0:.1} (drawn for their stores); {variant:.1} drawn with the variant, {whole:.1} drawn whole \
         (its variant not made yet, or none), {partial:.1} with a pixel of only some of its samples enabled (drawn as \
         all of them); {skipped:.1} draws not recorded (no pixel enabled); since the start: {} pixel programs' \
         variants translated ({} of programs the console depth-tests before they run, {} of those storing through \
         views, which the variant runs for pixels the depth test rejects), {} variant pipelines made ({} given a pixel \
         stage)",
        p0 + p1 + p2 + p3 + p4,
        total(Translated),
        total(TranslatedFirst),
        total(TranslatedFirstStores),
        total(Made),
        total(MadeStage),
    );
}

/// The indirect lines (diagnostics): root views inside list blocks, per
/// frame.
#[cfg(feature = "diagnostics")]
pub(crate) fn window_report(frames: f64) {
    split_report(frames);
    quad_report(frames);
    let views = UPLOAD_VIEWS[0].swap(0, Ordering::Relaxed);
    let bytes = UPLOAD_VIEWS[1].swap(0, Ordering::Relaxed);
    if views > 0 {
        tracing::debug!(
            "  root views inside a block their list handed out (the list's allocation method): {:.1} a frame, {:.3} MB \
             a frame of blocks shown from the list's upload memory, no copy of title memory",
            views as f64 / frames,
            bytes as f64 / 1e6 / frames,
        );
    }
}

/// Diagnostics: an unordered access view a command binds, as
/// [`State::note_views`] tells them apart: title memory `[start, end)`, or a
/// texture by the title's resource (a placed one by its memory's address).
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewKey {
    Range(u64, u64),
    Texture(usize),
}

#[cfg(feature = "diagnostics")]
impl ViewKey {
    /// Whether the two name memory in common.
    fn meets(&self, other: &ViewKey) -> bool {
        match (self, other) {
            (ViewKey::Range(a, b), ViewKey::Range(c, d)) => a < d && c < b,
            (ViewKey::Texture(a), ViewKey::Texture(b)) => a == b,
            _ => false,
        }
    }
}

/// Diagnostics: a view bound in a host list: the title's barrier calls
/// ordering execute-indirect recorded into the list before its last bind,
/// and the barrier calls of any kind before its last bind by a command
/// that may store, if one did (`crate::barriers::epochs`).
#[cfg(feature = "diagnostics")]
struct Bound {
    key: ViewKey,
    ordering: u64,
    stored: Option<u64>,
}

/// Diagnostics: the unordered access views bound in one host list (its
/// number, [`HostList::id`]), whether an indirect execution of the title's
/// record was recorded into it, and the keys of the command in hand.
#[cfg(feature = "diagnostics")]
#[derive(Default)]
struct Views {
    list: u64,
    bound: Vec<Bound>,
    indirect: bool,
    keys: Vec<ViewKey>,
}

#[cfg(feature = "diagnostics")]
impl crate::host::Reuse for Views {
    fn reuse(&mut self) {
        self.list = 0;
        self.bound.reuse();
        self.indirect = false;
        self.keys.reuse();
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires D3D12; two real shader-visible heaps, no title"]
fn every_rebound_stride_table_lives_until_the_list_is_released() {
    let list = crate::host::host().unwrap().new_list().unwrap();
    let heaps = [crate::descriptor::test_view_heap(), crate::descriptor::test_view_heap()];
    let mut state = Box::<State>::default();
    for heap in &heaps {
        state.set_heaps(&[std::ptr::from_ref(heap.as_ref()).cast()]);
        let host = heap.host().unwrap();
        assert_eq!(state.heap_buffers(&list), host.strides_gpu());
    }
    for heap in &heaps {
        assert!(list.kept_for_test(heap.host().unwrap().strides_buffer().unwrap()));
    }
    list.close();
    list.release();
    for heap in &heaps {
        assert!(!list.kept_for_test(heap.host().unwrap().strides_buffer().unwrap()));
    }
    let host_pointers: Vec<usize> = heaps
        .iter()
        .map(|heap| std::ptr::from_ref(heap.host().unwrap()) as usize)
        .collect();
    {
        let mut guard = HEAP_PICKS.lock().unwrap_or_else(|e| e.into_inner());
        let picks = guard.get_or_insert_with(Default::default);
        for &at in &host_pointers {
            picks.entry(at).or_insert_with(Picks::default);
        }
    }
    drop(heaps);
    let guard = HEAP_PICKS.lock().unwrap_or_else(|e| e.into_inner());
    for &at in &host_pointers {
        assert!(
            !guard.as_ref().is_some_and(|picks| picks.contains_key(&at)),
            "a destroyed heap's picks must go"
        );
    }
}

type RawBinding = (crate::rrraw::state::Token, Option<crate::rrraw::state::BootFrame>);

/// What one title list has set, and what its host list was last given.
#[derive(Default)]
pub(crate) struct State {
    pipeline: usize,
    /// Only armed RR dispatches need the binding. Reuse its allocation until reset
    /// (ported from LMB v0.8.1).
    raw_binding: Option<Box<RawBinding>>,
    /// View heap, sampler heap.
    heaps: [usize; 2],
    graphics: Vec<Root>,
    compute: Vec<Root>,
    vertex: [VertexView; 32],
    index: IndexView,
    /// Bound render target and depth resources, for their host states.
    targets: Vec<usize>,
    depth: usize,
    /// The bound targets as one number, for the zones of the card's time
    /// (`crate::cardzones::mark`): another set, another zone.
    targets_key: u64,
    /// What the bound depth view needs of its texture ([`depth_state`]):
    /// `DEPTH_WRITE` or `DEPTH_READ`.
    depth_state: u32,
    /// The host list's last uses of its textures (`HostList::uses_key`)
    /// and the depth view's use when the targets were last noted as used:
    /// while both are the same they are not noted again
    /// ([`State::targets_used`]). Dropped whenever the targets are set.
    targets_noted: Option<((u64, u64), u32)>,
    /// The title's primitive topology (the host's may differ).
    topology: u32,
    /// What the title set that goes straight onto the host list, kept for
    /// the host list that continues this one after a cut ([`State::replay`]):
    /// whether a topology was set, the render target and depth handles, the
    /// viewports, the scissors, the blend factor and the stencil reference.
    topology_set: bool,
    target_handles: Vec<u64>,
    depth_handle: u64,
    targets_set: bool,
    /// The views those handles named when the title set the targets: what
    /// the host list is given when the targets are set on it again
    /// ([`State::set_again`]), whatever the title wrote into the
    /// descriptors since.
    target_views: Vec<crate::descriptor::RtvRecord>,
    depth_view: Option<crate::descriptor::RtvRecord>,
    viewports: Vec<D3D12_VIEWPORT>,
    scissors: Vec<RECT>,
    blend: Option<[f32; 4]>,
    stencil: Option<u32>,
    depth_bounds: Option<[f32; 2]>,
    /// The quad sample mask the title set since it last set a pipeline
    /// ([`State::set_quad_mask`]); none: the pipeline's own sample mask on all
    /// four pixels of the quad. A host list that continues this one after a
    /// cut needs nothing of it: every draw picks its pipeline and sets the
    /// mask's dword ([`State::quad_pipeline`]).
    quad_mask: Option<u64>,
    /// What the mask does to a draw with the host pipeline at this address
    /// ([`State::quad_class`]), until the title sets a mask or a pipeline.
    quad_classed: Option<(usize, Quad)>,
    /// The pixels of the quad the draw being bound enables, for its pixel
    /// stage's dword (`larp_shader::emit::USER_QUAD_MASK`).
    quad_bits: u32,
    /// The host list's scissors are empty for the draw being recorded: its
    /// quad mask enables at most one pixel and its mask variant is not made
    /// yet ([`State::quad_pipeline_hiding`]). The title's scissors are set
    /// back at the next draw, scissor change or replay.
    quad_hidden: bool,
    /// Diagnostics: a quad sample mask not all enabled was set and no draw has
    /// used it yet.
    #[cfg(feature = "diagnostics")]
    quad_unused: bool,
    /// Diagnostics: the unordered access views bound in the host list
    /// ([`State::note_views`]).
    #[cfg(feature = "diagnostics")]
    views: Views,
    /// What the host list has: pipeline, root signature, heaps.
    host_pipeline: usize,
    /// Graphics, compute.
    host_roots: [usize; 2],
    /// The root arguments the host list has under those root signatures.
    sent: Sent,
    host_heaps: [usize; 2],
    /// The host list ([`HostList::id`]) and the view heap's table (its GPU
    /// address) that [`State::heap_buffers`] and [`State::view_shifts`] last
    /// asked the list about: a bind of the same takes no lock of the list's.
    /// Cached `(list_id, heaps, gpu)` for `heap_buffers` ([0]) and `view_shifts` ([1]).
    heap_tables: [(u64, [usize; 2], u64); 2],
    /// The dynamic slots the list holds: title heap, first, count; given
    /// back when the list has run, is reset or released.
    dynamic: Vec<(usize, u32, u32)>,
    /// The host resources of the views made at single slots of the list's
    /// own that its tables' lists name (views not staged, unsigned twins):
    /// held until the list has run.
    held: Vec<HeldResource>,
    /// The state's place in the order of lists
    /// (`crate::descriptor::stage::Live`): live from its first bind of
    /// tables through lists until the list has run or is reset, so the
    /// staged slots its lists name stay what they show meanwhile, with
    /// nothing held for them.
    live: crate::descriptor::stage::Live,
    /// The staged slots the host list's tables named and made readable
    /// ([`Seen`]).
    seen: Seen,
    /// Root UAVs bound as one-view tables in this list: (title heap, title
    /// address; 0 for none, 0) → dynamic slot, and the host copy the slot
    /// shows: later draws of the list bring that one up to date, whatever
    /// copy the address would find by then (`shadow.rs` `tails`).
    root_uav_slots: crate::host::FastMap<(usize, u64, u64), RootSlot>,
    /// Graphics, compute: by root parameter, the view table the title bound
    /// there last, what describes it, and the list of a transient one
    /// ([`SlotTable`]).
    table_slots: [Vec<SlotTable>; 2],
    /// The lists of the title's persistent tables, by the table's index in
    /// its array (`crate::tablefill`): a persistent table is bound again
    /// at whatever slot with no fill, and its list stands while nothing
    /// wrote into it.
    persistent: crate::host::FastMap<u32, Box<Built>>,
    /// (`LARP_CPU_WAVE1`, vodka 8d16ed3) The lists of persistent tables
    /// with an index below [`PERSISTENT_FAST`], by index with no map
    /// lookup; the others stay in [`State::persistent`].
    persistent_fast: Vec<Option<Box<Built>>>,
    /// Recycled [`Built`] allocations for [`State::persistent`], capped so
    /// idle lists do not retain per-table scratch buffers indefinitely.
    built_pool: Vec<Box<Built>>,
    /// What stands in a list's place while [`State::stand`] has it: a list
    /// is taken out and put back by its pointer, at every bind of a table.
    lent: Option<Box<Built>>,
    /// Single dynamic slots the list took and has not used yet, and the
    /// title heap they are of.
    singles: (usize, Vec<u32>),
    /// The raw view of each scratch chunk that holds lists, by the title
    /// heap and the chunk's buffer: its dynamic slot; under chunk 0, the
    /// slot that reads zeros for null constant views
    /// ([`State::null_constants`]).
    list_views: crate::host::FastMap<(usize, usize), u32>,
    /// (`LARP_CPU_WAVE1`) The last [`State::list_views`] entry a draw used,
    /// (heap, chunk, slot): a draw's lists mostly lie in the chunk the
    /// draw before it used. Chunk 0: none.
    last_list_view: (usize, usize, u32),
    /// Per list, the single slot a fed-heap `bytes` entry's view was made in
    /// ([`State::view_entry`], `LARP_VODKA_BYTE_VIEWS`), by `(heap_key, the
    /// handle's record words, kind)`: the same record in the same list is
    /// the same view, so its slot and held resource are made once.
    byte_views: crate::host::FastMap<(usize, [u64; 4], u8), u32>,
    /// The list ran and its dynamic slots were given back.
    tables_gone: bool,
    /// The blocks the list handed out to the title (`list.rs`,
    /// `allocate_upload`) since its reset.
    upload_blocks: Vec<UploadBlock>,
    /// The host lists the recording was continued on (cuts at waits).
    part: u64,
    /// Vectors a bind fills and empties again ([`Scratch`]).
    scratch: Scratch,
    /// Host copies the list's draws found by address ([`Memo`]).
    memo: Memo,
    /// What the host list's vertex buffers and its index buffer were recorded
    /// from ([`InputKey`]); none: the next draw that reads them records them.
    input_vertex: Option<InputKey>,
    input_index: Option<InputKey>,
    /// The host copies those recordings named (whether the index buffer's,
    /// the copy, the address and bytes asked): a draw that records nothing
    /// again still notes its use of each ([`crate::shadow::Shadow::used_by`]).
    input_copies: Vec<(bool, std::sync::Arc<crate::shadow::Shadow>, u64, u64)>,
    /// What the host list's input assembler holds as last set here
    /// ([`IaMirror`]): a recording that resolves to the views already there
    /// skips the `IASet*` call.
    ia_mirror: IaMirror,
    /// The fixed-function state the host list has from our sends
    /// (`LARP_FF_DEDUP`, [`HostFixed`]).
    fixed: HostFixed,
}

/// From bandaid (dsvk/bandaid, GPL-3.0; via SomeRandomGame cc9760c,
/// `LARP_FF_DEDUP=1`): the fixed-function state the host list
/// ([`HostList::id`]) has from the translation's sends, so a set call the
/// list has already is not sent again. Nothing is known at another list,
/// after [`HostFixed::forget`] (a new host list after a cut, a pass of the
/// layer's or foreign code that set its own state: `State::set_again`) and
/// at the state's clear.
#[derive(Default)]
struct HostFixed {
    list: u64,
    topology: Option<i32>,
    viewports: Option<Vec<[u32; 6]>>,
    scissors: Option<Vec<[i32; 4]>>,
    blend: Option<Option<[u32; 4]>>,
    stencil: Option<u32>,
    depth_bounds: Option<[u32; 2]>,
}

impl HostFixed {
    /// Whether set calls the host list has already are left out
    /// (`LARP_FF_DEDUP=1`), read once.
    fn on() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| {
            let on = std::env::var_os("LARP_FF_DEDUP").is_some_and(|v| v == "1");
            if on {
                tracing::info!(
                    "host lists: topology, viewports, scissors, blend factor, stencil reference and depth bounds are \
                     sent only when the host list has other ones (LARP_FF_DEDUP=1)"
                );
            }
            on
        })
    }

    fn forget(&mut self) {
        let list = self.list;
        *self = HostFixed { list, ..Default::default() };
    }

    #[inline]
    fn at(&mut self, list: &HostList) -> &mut Self {
        let id = list.id();
        if self.list != id {
            self.forget();
            self.list = id;
        }
        self
    }

    /// Whether to send: always with dedupe off; else when the list has another.
    #[inline]
    fn send(same: bool) -> bool {
        !(same && Self::on())
    }

    fn topology(&mut self, list: &HostList, host: i32) {
        let f = self.at(list);
        if Self::send(f.topology == Some(host)) {
            f.topology = Some(host);
            // SAFETY: an open list.
            unsafe { list.list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY(host)) };
        }
    }

    fn viewports(&mut self, list: &HostList, v: &[D3D12_VIEWPORT]) {
        let bits = |v: &D3D12_VIEWPORT| [v.TopLeftX, v.TopLeftY, v.Width, v.Height, v.MinDepth, v.MaxDepth].map(f32::to_bits);
        let f = self.at(list);
        let same = f.viewports.as_ref().is_some_and(|had| had.len() == v.len() && had.iter().zip(v).all(|(h, v)| *h == bits(v)));
        if Self::send(same) {
            let had = f.viewports.get_or_insert_with(Vec::new);
            had.clear();
            had.extend(v.iter().map(bits));
            viewports(list, v);
        }
    }

    fn scissors(&mut self, list: &HostList, r: &[RECT]) {
        let words = |r: &RECT| [r.left, r.top, r.right, r.bottom];
        let f = self.at(list);
        let same = f.scissors.as_ref().is_some_and(|had| had.len() == r.len() && had.iter().zip(r).all(|(h, r)| *h == words(r)));
        if Self::send(same) {
            let had = f.scissors.get_or_insert_with(Vec::new);
            had.clear();
            had.extend(r.iter().map(words));
            scissors(list, r);
        }
    }

    fn blend(&mut self, list: &HostList, factor: Option<&[f32; 4]>) {
        let bits = factor.map(|f| f.map(f32::to_bits));
        let f = self.at(list);
        if Self::send(f.blend == Some(bits)) {
            f.blend = Some(bits);
            blend_factor(list, factor);
        }
    }

    fn stencil(&mut self, list: &HostList, reference: u32) {
        let f = self.at(list);
        if Self::send(f.stencil == Some(reference)) {
            f.stencil = Some(reference);
            stencil_ref(list, reference);
        }
    }

    fn depth_bounds(&mut self, list: &HostList, min: f32, max: f32) {
        let bits = [min.to_bits(), max.to_bits()];
        let f = self.at(list);
        if Self::send(f.depth_bounds == Some(bits)) {
            f.depth_bounds = Some(bits);
            depth_bounds(list, min, max);
        }
    }
}

/// Whether input assembler sets that change nothing on the host list are
/// skipped ([`IaMirror::vertex_needs_set`]): on unless `LARP_IA_DEDUP` says
/// `0`, `off`, `false` or `no` (every recording sets them, as before).
/// Ported from recompdev/tequila v0.3.0 (GPL-3.0; commit 64ef212).
fn ia_dedup() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("LARP_IA_DEDUP")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    })
}

/// The slot bits of `0..count` (`count` within `0..=32`).
fn slots_below(count: usize) -> u32 {
    if count >= 32 { u32::MAX } else { (1u32 << count) - 1 }
}

fn vertex_view_eq(a: &D3D12_VERTEX_BUFFER_VIEW, b: &D3D12_VERTEX_BUFFER_VIEW) -> bool {
    (a.BufferLocation, a.SizeInBytes, a.StrideInBytes) == (b.BufferLocation, b.SizeInBytes, b.StrideInBytes)
}

/// What the host list's input assembler holds, as last set by
/// [`State::input_buffers`]: a draw that records its inputs again (a new
/// [`InputKey`], which the list's refresh epoch, the frame and the buffer
/// change count move many times a frame) but resolves them to the views
/// already there skips `IASetVertexBuffers` / `IASetIndexBuffer`. Kept for
/// one host list (`HostList::id`, fresh at every reset), and forgotten
/// ([`Self::forget`]) wherever something else may have set the list's
/// inputs: a foreign recording, our rectangle expansion, a state clear, the
/// list's tables done. Ported from recompdev/tequila v0.3.0 (GPL-3.0;
/// `VertexInput`'s host mirror, commit 64ef212).
#[derive(Default)]
struct IaMirror {
    host_list: u64,
    /// Slots whose view on the host list is known (`views`).
    known: u32,
    views: [D3D12_VERTEX_BUFFER_VIEW; 32],
    /// The index buffer view on the host list (address, size, format).
    index: Option<(u64, u32, i32)>,
}

impl IaMirror {
    /// Nothing is known of the host list's input assembler.
    fn forget(&mut self) {
        self.host_list = 0;
        self.known = 0;
        self.index = None;
    }

    /// The mirror describes host list `list` (another list: nothing known).
    fn host_on(&mut self, list: u64) {
        if self.host_list != list {
            self.forget();
            self.host_list = list;
        }
    }

    /// Whether `views` (slots `0..views.len()`) must be set on host list
    /// `list`: false when every one is known there with the same view. When
    /// true, the mirror takes them as set (the caller sets them).
    fn vertex_needs_set(&mut self, list: u64, views: &[D3D12_VERTEX_BUFFER_VIEW]) -> bool {
        self.host_on(list);
        let bits = slots_below(views.len());
        if self.known & bits == bits && self.views.iter().zip(views).all(|(a, b)| vertex_view_eq(a, b)) {
            return false;
        }
        self.views[..views.len()].copy_from_slice(views);
        self.known |= bits;
        true
    }

    /// Whether index buffer `view` must be set on host list `list`; when
    /// true, the mirror takes it as set (the caller sets it).
    fn index_needs_set(&mut self, list: u64, view: &D3D12_INDEX_BUFFER_VIEW) -> bool {
        self.host_on(list);
        let key = (view.BufferLocation, view.SizeInBytes, view.Format.0);
        if self.index == Some(key) {
            return false;
        }
        self.index = Some(key);
        true
    }
}

/// What a recording of the vertex buffers or the index buffer on a host list
/// rests on, beside the title's own set calls (which empty the note): the
/// list and its refreshes ([`HostList::refresh_key`]: another host list has
/// nothing set, and after the list's refreshes were emptied each copy is
/// asked again), the count of changes and the frame the host copies were
/// found at (as [`Memo`] keeps its answers), and the pipeline's vertex slots
/// (0 for the index buffer).
type InputKey = ((u64, u64), u64, u64, u32);

/// The host resource (and optional `directslab` slice lease) of a view made
/// at a single slot of a list's own ([`State::held`]).
struct HeldResource(
    #[allow(dead_code)] ID3D12Resource,
    #[allow(dead_code)] Option<std::sync::Arc<crate::directslab::DirectLease>>,
);
// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for HeldResource {}

/// The repeat check found a skipped push of `what` (at `at`, under the
/// note `note`) missing: counted, the first 16 said.
#[cfg(feature = "diagnostics")]
fn repeat_differs(what: &str, at: u64, note: u64) {
    use crate::descriptor::host::drawstat;
    drawstat::add(drawstat::REPEAT_DIFFERENT, 1);
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.fetch_add(1, Ordering::Relaxed) < 16 {
        tracing::warn!(
            at = format_args!("{at:#x}"),
            note,
            "bind path check: {what} was skipped as a repeat but its list does not have it (the first 16 are said)"
        );
    }
}

/// Who asks the bind path for a host copy by address, for the counts
/// (`drawstat::FINDS` + this, but for the last).
#[derive(Clone, Copy)]
enum Asker {
    Vertex,
    Index,
    RootCbv,
    ViewBias,
    Constants,
    Indirect,
    /// A buffer view of a table, resolved by `buffer_copy` (one or two
    /// finds).
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    TableView,
    /// Counted apart (`drawstat::FIND_ROOT_SRV`).
    RootSrv,
}

impl Asker {
    #[cfg(feature = "diagnostics")]
    fn words(self) -> &'static str {
        match self {
            Asker::Vertex => "a vertex buffer",
            Asker::Index => "an index buffer",
            Asker::RootCbv => "a root constant view",
            Asker::RootSrv => "a root shader resource view",
            Asker::ViewBias => "a root view's bias",
            Asker::Constants => "a table's constant view",
            Asker::Indirect => "indirect arguments or count",
            Asker::TableView => "a table's buffer view",
        }
    }
}

/// Persistent tables whose lists [`State::persistent_fast`] holds by index.
const PERSISTENT_FAST: usize = 256;

/// Slots of a [`Memo`].
const MEMO_SLOTS: usize = 64;

/// Buffer spans a [`Memo`] keeps, the one used last first
/// (`LARP_CPU_WAVE1`, vodka 8d16ed3).
const MEMO_SPANS: usize = 8;

/// The span of asks one title buffer's copy answers
/// (`crate::shadow::find_with_span`): `[address, address + len)` with
/// `from <= address < until` and `address + len <= end`.
struct MemoSpan {
    from: u64,
    until: u64,
    end: u64,
    shadow: std::sync::Arc<crate::shadow::Shadow>,
}

/// The host copies `crate::shadow::find` gave a list's draws, by (address,
/// length), one per slot by a hash of the two (a later answer takes the
/// slot); bytes of the fed heap are answered ahead of it ([`Memo::find`]). An answer stands while no change was told
/// (`crate::descriptor::stage::buffer_seq`: every change of what `find` answers
/// for an address is told, `crate::shadow`), in the frame it was given in.
/// Emptied when the count moves or the frame changes (at the next ask), and
/// when the list's tables are done or its state cleared: it holds copies no
/// longer than the list's own refreshes do, and never keeps a window of
/// memory outside buffers from being let go once its list has run
/// (`crate::shadow::let_go_idle` lets one go only when nothing else holds
/// it).
#[derive(Default)]
struct Memo {
    /// (`LARP_CPU_WAVE1`) Buffer spans, the one used last first: an ask at
    /// any offset inside one is answered with no hash or lookup. Emptied
    /// with the slots.
    spans: Vec<MemoSpan>,
    slots: Vec<Option<(u64, u64, std::sync::Arc<crate::shadow::Shadow>)>>,
    /// Slots that hold an answer.
    filled: usize,
    /// The count of changes and the frame the answers were given at.
    seq: u64,
    frame: u64,
}

impl Memo {
    fn clear(&mut self) {
        self.spans.clear();
        if self.filled > 0 {
            self.slots.iter_mut().for_each(|s| *s = None);
            self.filled = 0;
        }
    }

    /// The copy `crate::shadow::find(address, len)` gives now: kept, or
    /// found and kept.
    #[track_caller]
    fn find(&mut self, address: u64, len: u64, asker: Asker) -> Option<std::sync::Arc<crate::shadow::Shadow>> {
        #[cfg(feature = "diagnostics")]
        use crate::descriptor::host::drawstat;
        #[cfg(not(feature = "diagnostics"))]
        let _ = asker;
        // Bytes of the fed heap: its one copy, which every title buffer in
        // the heap answers with and no change replaces
        // (`crate::descriptor::host::fed_bytes`): no lookup, nothing kept.
        if let Some(fed) = crate::heapfeed::copy_holding(address, len) {
            #[cfg(feature = "diagnostics")]
            {
                drawstat::add(drawstat::RESOLVED_FED, 1);
                let stamp = crate::descriptor::stage::seq();
                let fresh = crate::shadow::find(address, len);
                resolved_check::compare(
                    asker.words(),
                    "the fed heap",
                    address,
                    len,
                    stamp,
                    None,
                    Some((fed, address, len)),
                    fresh.as_ref().map(|f| (f, address, len)),
                );
            }
            return Some(fed.clone());
        }
        // Before the find: a change it does not see moves the count after.
        let seq = crate::descriptor::stage::buffer_seq();
        let frame = crate::frame::current();
        if seq != self.seq || frame != self.frame {
            self.clear();
            self.seq = seq;
            self.frame = frame;
        }
        let spans = crate::perf_flags::cpu_wave1();
        if spans && !crate::pieces::holds(address, len) {
            let end = address.saturating_add(len.max(1));
            if let Some(k) = self.spans.iter().position(|r| r.from <= address && address < r.until && end <= r.end) {
                if k != 0 {
                    self.spans[..=k].rotate_right(1);
                }
                let shadow = &self.spans[0].shadow;
                #[cfg(feature = "diagnostics")]
                {
                    drawstat::add(drawstat::RESOLVED_MEMO, 1);
                    let fresh = crate::shadow::find(address, len);
                    resolved_check::compare(
                        asker.words(),
                        "the draw state's memo spans",
                        address,
                        len,
                        self.seq,
                        None,
                        Some((shadow, address, len)),
                        fresh.as_ref().map(|f| (f, address, len)),
                    );
                }
                shadow.used_again();
                return Some(shadow.clone());
            }
        }
        if self.slots.is_empty() {
            self.slots.resize_with(MEMO_SLOTS, || None);
        }
        let h = (address ^ address >> 17 ^ len.rotate_left(29)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let i = (h >> 58) as usize % MEMO_SLOTS;
        if let Some((a, l, shadow)) = &self.slots[i]
            && *a == address
            && *l == len
        {
            #[cfg(feature = "diagnostics")]
            {
                drawstat::add(drawstat::RESOLVED_MEMO, 1);
                let fresh = crate::shadow::find(address, len);
                resolved_check::compare(
                    asker.words(),
                    "the draw state's memo",
                    address,
                    len,
                    self.seq,
                    None,
                    Some((shadow, address, len)),
                    fresh.as_ref().map(|f| (f, address, len)),
                );
            }
            shadow.used_again();
            return Some(shadow.clone());
        }
        #[cfg(feature = "diagnostics")]
        drawstat::add(
            match asker {
                Asker::RootSrv => drawstat::FIND_ROOT_SRV,
                asker => drawstat::FINDS + asker as usize,
            },
            1,
        );
        let found = if spans {
            let (found, from, until, end) = crate::shadow::find_with_span(address, len)?;
            // A whole buffer's span (more than the ask's own address): kept
            // first, in the place of the oldest when all are taken.
            if until > address.saturating_add(1) {
                if self.spans.len() == MEMO_SPANS {
                    self.spans.pop();
                }
                self.spans.insert(0, MemoSpan { from, until, end, shadow: found.clone() });
                return Some(found);
            }
            Some(found)
        } else {
            crate::shadow::find(address, len)
        };
        if let Some(shadow) = &found {
            if self.slots[i].is_none() {
                self.filled += 1;
            }
            self.slots[i] = Some((address, len, shadow.clone()));
        }
        found
    }
}

/// Diagnostics builds: every kept answer
/// used is compared with the one found now; differences counted, the first
/// few said.
#[cfg(feature = "diagnostics")]
mod resolved_check {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use crate::descriptor::host::drawstat;
    use crate::shadow::Shadow;

    /// A kept answer (`kept`: copy, address, bytes) against the one found
    /// now (`fresh`), for `asker`, kept by `cache` with the count of
    /// changes at `stamp`: a memo's (`range` none: any change since empties
    /// it), or a staged view's, the count up to which no change told met
    /// its `range`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn compare(
        asker: &str,
        cache: &str,
        address: u64,
        len: u64,
        stamp: u64,
        range: Option<(u64, u64)>,
        kept: Option<(&Arc<Shadow>, u64, u64)>,
        fresh: Option<(&Arc<Shadow>, u64, u64)>,
    ) {
        drawstat::add(drawstat::CHECK_COMPARED, 1);
        let same = match (kept, fresh) {
            (Some(k), Some(f)) => Arc::ptr_eq(k.0, f.0) && k.1 == f.1 && k.2 == f.2,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        // A change told since the stamp that could account for it: the
        // kept answer may be one a change on another thread replaced
        // meanwhile. None: a change of the answer was not told (the
        // premise of the kept answers).
        let now = crate::descriptor::stage::seq();
        let told = match range {
            Some(range) => crate::descriptor::stage::met_since(stamp, range),
            None => now != stamp,
        };
        drawstat::add(if told { drawstat::CHECK_DIFFERENT_TOLD } else { drawstat::CHECK_DIFFERENT }, 1);
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Relaxed) < 16 {
            let copy = |c: Option<(&Arc<Shadow>, u64, u64)>| match c {
                Some((s, a, l)) => {
                    let (start, bytes) = s.span();
                    format!("copy {} of {start:#x}+{bytes:#x} ({}), read {a:#x}+{l:#x}", s.id(), s.placement())
                }
                None => "none".into(),
            };
            tracing::warn!(
                address = format_args!("{address:#x}"),
                len,
                stamp,
                now,
                told,
                "bind path check: {cache} kept for {asker} another host copy than a find gives now: kept {}, found {} \
                 (the first 16 are said)",
                copy(kept),
                copy(fresh),
            );
        }
    }
}

/// The temporaries of a bind, kept with the list's state so that a bind
/// allocates none (a run's profile: heap allocation 6% of the recording
/// threads' samples). Each is emptied where it is filled; what one holds
/// between binds is never read.
#[derive(Default)]
struct Scratch {
    /// A stage's user-data dwords ([`State::bind`]).
    values: Vec<u32>,
    /// The tables' user-data dwords of a stage that reads its tables
    /// through lists, by root parameter ([`State::table_lists`]).
    made: Vec<(u8, u32)>,
    /// [`State::memory_ready`]: the root views' addresses and the root
    /// constants.
    addresses: Vec<u64>,
    constants: Vec<u32>,
    /// [`State::set_targets`]: the host's render target views.
    rtvs: Vec<D3D12_CPU_DESCRIPTOR_HANDLE>,
    /// [`State::table_lists`]: the words of the stage's own lists, where
    /// the stage reads each table's list, and the entries one table
    /// selects.
    words: Vec<u32>,
    starts: Vec<Placed>,
    selected: Vec<u32>,
    /// Reused per-table buffers for [`State::stage_lists`] when
    /// `LARP_DRAW_SCRATCH=1`: unsigned half twins, their layout kinds, and
    /// byte-addressed slot views.
    twins: Vec<(u32, View, View)>,
    kinds: Vec<Option<ResourceType>>,
    viewed: Vec<(u32, ResourceType)>,
}

impl Scratch {
    fn clear(&mut self) {
        use crate::host::Reuse;
        let Scratch {
            values,
            made,
            addresses,
            constants,
            rtvs,
            words,
            starts,
            selected,
            twins,
            kinds,
            viewed,
        } = self;
        values.reuse();
        made.reuse();
        addresses.reuse();
        constants.reuse();
        rtvs.reuse();
        words.reuse();
        starts.reuse();
        selected.reuse();
        twins.reuse();
        kinds.reuse();
        viewed.reuse();
    }
}

/// Memory the list handed out for the CPU to write and the GPU to read at
/// the same address, the list's until its reset: ours, from our heap, not
/// title memory. A root view bound inside it shows the block's bytes as
/// they are when the list is submitted, in the host list's upload memory;
/// no copy of title memory is made for it.
struct UploadBlock {
    start: u64,
    len: u64,
    /// The block's bytes in the host list's upload memory: the buffer, the
    /// offset there and the host GPU address. Made at the first bind, and
    /// again after a cut (the part before keeps its own memory).
    copy: Option<(ID3D12Resource, u64, u64)>,
}

/// Root views bound inside a list's upload block, and their bytes, since
/// the last report.
#[cfg(feature = "diagnostics")]
static UPLOAD_VIEWS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

impl Drop for State {
    fn drop(&mut self) {
        for &(heap, first, n) in &self.dynamic {
            crate::descriptor::release_dynamic(heap, first, n);
        }
    }
}

impl State {
    /// The list's submission has run (submissions are waited for): the
    /// dynamic slots its lists and root views took, and what those slots
    /// show, are given back, not kept until the title resets the list.
    /// shortcut: a list the title runs a second time without a reset then
    /// reads slots others may have taken (logged once).
    pub(crate) fn tables_done(&mut self) {
        self.memo.clear();
        self.input_vertex = None;
        self.input_index = None;
        self.ia_mirror.forget();
        self.input_copies.clear();
        // The staged slots its lists named may be given back.
        self.live.end();
        if self.tables_gone && self.dynamic.is_empty() {
            return;
        }
        if self.tables_gone {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tracing::warn!("descriptor tables: a list ran again after they were given back"));
        }
        for (heap, first, n) in self.dynamic.drain(..) {
            crate::descriptor::release_dynamic(heap, first, n);
        }
        self.held.clear();
        self.root_uav_slots.clear();
        // The lists name the slots given back: built again at their next
        // bind (the tables stay described).
        self.table_slots.iter_mut().flatten().for_each(|s| s.built.reuse());
        for mut b in self.persistent.drain().map(|(_, b)| b).chain(self.persistent_fast.iter_mut().filter_map(Option::take)) {
            b.reuse();
            if self.built_pool.len() < BUILT_POOL_MOST {
                self.built_pool.push(b);
            }
        }
        crate::host::Reuse::reuse(&mut self.persistent);
        self.singles.1.clear();
        self.list_views.clear();
        self.last_list_view = (0, 0, 0);
        self.byte_views.clear();
        self.tables_gone = true;
    }
}

/// A table slot index. `tablefill::INDEX` is the complete index field in
/// an entry, so the byte-slot lists need no wider integer.
type TableSlot = u16;
const _: () = assert!(crate::tablefill::INDEX <= TableSlot::MAX as u32);

/// A view table's list of host view slots ([`State::table_lists`]): a word
/// per slot of the table, the slot its entry's record names
/// ([`State::list_entry`]) for an entry its layout names and the null slot
/// for one it does not (the title does not write such a slot: it holds the
/// page's earlier bytes). Built once at the first draw or dispatch
/// that reads the table, from its description (`crate::tablefill`): a
/// transient table is not written after its fill, so a later bind finds
/// the list where it lies and reads nothing of the table.
///
/// The list stands in the part of the title's list it was built in
/// ([`State::replay`]), in the host list it was built for (its words lie in
/// that list's scratch memory and name the slots it holds), while the state
/// is live as it was then ([`State::live`]: the staged slots it names stay
/// what they show), for the view heap it names slots
/// of, and for a persistent table while nothing wrote into the table
/// (`crate::tablefill::writes`); otherwise it is built again.
///
/// The list's words are the table's: every stage that reads the table reads
/// them (or its own copy of them with some entries replaced,
/// [`State::stage_lists`]). Making an entry's memory readable is the
/// reading stage's work, done for the entries that stage names or selects
/// and no others (a table holds views its stages do not all read, and a
/// view with no steady answer is made readable at every use); an entry
/// named by its bytes' place has the list's read of the fed heap noted at
/// the build, whoever reads it ([`bytes_word`]). So each entry keeps whether that work is
/// owed ([`OWED`]): not done yet, or done with no steady answer (`readable`:
/// unordered access through a copy whose writes do not stay, a view the
/// title placed, a depth texture, unordered access to a texture), and how
/// long the work done stands ([`Lasts`], at [`LASTS_SHIFT`]). A bind does
/// it for the owed entries its stage reads, through the entry's view with
/// nothing taken ([`State::read_entry`]), and reads nothing else; with no
/// entry owed (`owed`), it reads no entry at all. Which those are it finds
/// without a look at the table's other entries: the owed entries are bits
/// by slot (`owing`), and so are the entries a stage names
/// (`TablePlan::named_bits`).
///
/// What undoes that work is an event of the host list, told by the counts
/// the state keeps: the list's bits of buffer views or of texture views
/// emptied ([`Seen`]), after which the work of the entries that lasts
/// until then ([`Lasts::Counts`]) is owed again; a write lock on a buffer
/// object opened, after which the work of the entries of buffer objects'
/// copies is ([`Lasts::Opening`]); and a staged view's slot that may have
/// moved (`stage::moved`), after which the entries are taken again by the
/// function that built them. An entry whose copy's card buffer is the
/// layer's ([`Lasts::List`]) owes nothing more while the list stands: the
/// host list holds the copy, which is all it needs of it.
///
/// A transient table is filled anew for nearly every draw, and most of a
/// fill's records are those of the fill before at the same root slot (the
/// title's flush fills a table whole when one of its slots was bound). So
/// where the list of the fill before would stand but for the new fill, the
/// new list is built from it ([`State::stand`]): an entry whose record's
/// 32 bytes are the ones its word was found from keeps its word, its owed
/// work and how long that lasts, exactly as in a list that stands. The
/// others are found as a build finds them; so is a constant view whose
/// place holds bytes taken when it was made (a copy on the card, scratch
/// memory): only constants the card reads in place are carried, since a
/// fill is at another point of the list than the fill before. A single
/// slot of the list's own is taken again for the same record, as at a walk
/// again. A list no word of which changed keeps its place too.
/// A persistent table's copy in a list that goes this many list resets unused is given back.
const IDLE_RESETS: u8 = 16;

#[derive(Default)]
struct Built {
    /// It holds a list.
    made: bool,
    /// List resets since this copy was last built (a persistent table's copy not used for
    /// [`IDLE_RESETS`] resets is freed: each list kept every copy it ever made).
    idle: u8,
    /// Where it stands: the part of the title's list, the host list
    /// ([`HostList::id`]), the state's serial in the order of lists
    /// ([`State::live`]), the view heap (`heap_key`), the persistent
    /// table's writes (else 0).
    part: u64,
    list: u64,
    live: u64,
    heap: usize,
    writes: u64,
    /// The counts its entries' words and work stand under.
    counts: Counts,
    /// The table's size in slots.
    count: u32,
    /// The entries its layout names, each its index in the table, its class
    /// (`crate::tablefill::CLASS_SHIFT`), how long its work done stands
    /// ([`Lasts`], at [`LASTS_SHIFT`]), whether its work is owed again at
    /// its next use ([`OWED`]) and what its word is ([`Own`], at
    /// [`OWN_SHIFT`]).
    entries: Vec<u32>,
    /// How many of `entries` are [`OWED`], and which, a bit by the entry's
    /// slot of the table.
    owed: u32,
    owing: Vec<u64>,
    /// By slot of the table, its entry's place in `entries` plus one (0: the
    /// layout names none there).
    at: Vec<u16>,
    /// The list: a word per slot, at least one.
    words: Vec<u32>,
    /// The slots whose word names bytes of the fed heap by their place
    /// ([`bytes_word`]): a stage whose program takes one as a slot alone
    /// reads a view of them at it, in a list of its own
    /// ([`State::stage_lists`]).
    bytes: Vec<TableSlot>,
    /// Where its words lie: the scratch chunk (its buffer, as a number) and
    /// the byte offset there.
    chunk: usize,
    offset: u64,
    /// A transient table's, for a build from the list of the fill before
    /// at this root slot ([`State::stand`]): whether a list stood here when
    /// the fill now bound was bound ([`State::set_table`]), the layout the
    /// list was built from, and by entry the 32 bytes of the record its
    /// word was found from (none past the heap's end).
    prior: bool,
    layout: u64,
    records: Vec<Option<[u64; 4]>>,
    /// The entries and the bytes' slots of the list before, while a build
    /// reads them (kept for their room).
    before: Vec<u32>,
    before_bytes: Vec<TableSlot>,
    /// During the bind that built the list from the list before: the
    /// entries the build found anew, a bit by the entry's slot of the table
    /// (their work was done by the build; the carried ones' is owed work).
    found: Vec<u64>,
    /// Entries of the table whose constant views must stay out of the title
    /// heap raw view (`LARP_PROMOTED_CBV_BOUNDS`): their reads at computed
    /// offsets or past the view's size are bounded by a raw view of the exact
    /// descriptor size instead of reading neighbouring title memory.
    bounds: Vec<u32>,
}

/// The counts a list's entries were walked under ([`Built`]):
/// `stage::moved`, and [`Seen`]'s of the bits of buffer views, of texture
/// views and of buffer objects' views emptied.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Counts {
    moved: u64,
    buffers: u64,
    textures: u64,
    objects: u64,
}

/// The entries of a table a stage reads: those it names (`TablePlan::named`,
/// by entry, and as bits) and those a bind selects beside them (by a root
/// constant, or moved halves through), in order.
#[derive(Clone, Copy)]
struct Reads<'a> {
    named: &'a [Option<ResourceType>],
    bits: &'a [u64],
    picks: &'a [u32],
}

impl Reads<'_> {
    fn names(&self, k: u32) -> bool {
        self.named.get(k as usize).is_some_and(Option::is_some)
    }

    fn has(&self, k: u32) -> bool {
        self.names(k) || self.picks.binary_search(&k).is_ok()
    }
}

/// The view table a root parameter has, as the title last bound it there:
/// its address, what describes it, and its list if it is a transient table
/// (a persistent table's is the state's, [`State::persistent`]).
#[derive(Default)]
struct SlotTable {
    table: u64,
    described: Described,
    built: Box<Built>,
}

/// Max capacity kept per vector inside a [`Built`] across list resets.
const BUILT_KEEP_BYTES: usize = 4 << 10;
/// Max recycled [`Built`] boxes kept per idle [`State`].
const BUILT_POOL_MOST: usize = 8;

fn reuse_built_vec<T>(v: &mut Vec<T>) {
    if v.capacity().saturating_mul(std::mem::size_of::<T>()) > BUILT_KEEP_BYTES {
        *v = Vec::new();
    } else {
        v.clear();
    }
}

impl Built {
    /// Empties the built list and drops oversized per-vector capacities so
    /// idle command lists do not retain megabytes of descriptor-table scratch.
    fn reuse(&mut self) {
        self.made = false;
        self.prior = false;
        self.owed = 0;
        self.idle = 0;
        reuse_built_vec(&mut self.entries);
        reuse_built_vec(&mut self.owing);
        reuse_built_vec(&mut self.at);
        reuse_built_vec(&mut self.words);
        reuse_built_vec(&mut self.bytes);
        reuse_built_vec(&mut self.records);
        reuse_built_vec(&mut self.before);
        reuse_built_vec(&mut self.before_bytes);
        reuse_built_vec(&mut self.found);
        reuse_built_vec(&mut self.bounds);
    }
}

impl SlotTable {
    fn forget(&mut self) {
        self.table = 0;
        self.described = Described::None;
        self.built.reuse();
    }
}

/// What an entry's word in a list is, for a walk again of the list
/// ([`State::list_entry`]): a staged view's slot or the null slot, found
/// again at every walk; or the list's own, which stands: a single slot
/// with a view of the entry's record made in it, a single slot with the
/// null view made for a view staging refused, the place of a constant
/// view's constants or of a view's bytes ([`bytes_word`]).
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum Own {
    None = 0,
    View = 1,
    Refused = 2,
    Place = 3,
}

const OWN_SHIFT: u32 = 30;
/// In an entry of [`Built::entries`]: making its memory readable is owed at
/// its next read by a stage ([`Built`]).
const OWED: u32 = 1 << 29;
/// In an entry of [`Built::entries`]: where its [`Lasts`] is (two bits).
const LASTS_SHIFT: u32 = 27;

/// How long the work of making an entry's memory readable stands in its
/// list ([`Built`], [`Seen`]): until the list's bits of the view's kind are
/// emptied (a mirrored copy, a texture); until a write
/// lock on a buffer object opens (a buffer object's copy, whose read under
/// an open lock the list must note, `crate::bufobj::opened`); while the
/// list stands (a copy whose card buffer is the layer's, held by the list;
/// a constant view's place; the null slot).
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum Lasts {
    Counts = 0,
    Opening = 1,
    List = 2,
}

impl Lasts {
    fn of(entry: u32) -> Lasts {
        match entry >> LASTS_SHIFT & 3 {
            1 => Lasts::Opening,
            2 => Lasts::List,
            _ => Lasts::Counts,
        }
    }
}

impl Own {
    fn of(entry: u32) -> Own {
        match entry >> OWN_SHIFT {
            1 => Own::View,
            2 => Own::Refused,
            3 => Own::Place,
            _ => Own::None,
        }
    }
}

/// An entry of a list ([`State::list_entry`]): its word, whether its
/// memory's work is owed again at its next use, how long the work done
/// stands, and what the word is.
struct Entry {
    word: u32,
    owed: bool,
    lasts: Lasts,
    own: Own,
}

/// Where a table's list is, for [`State::built_mut`]: in the root slot,
/// or the state's for a persistent table.
#[derive(Clone, Copy)]
enum At {
    Slot(u8),
    Persistent(u32),
}

/// Where a stage's bind reads a table's list ([`State::table_lists`]): the
/// root parameter, the list's words (the table's, or the stage's own: the
/// table's with unsigned twins in place, or longer than the table), and
/// where they lie.
struct Placed {
    slot: u8,
    source: Source,
    len: usize,
    chunk: usize,
    offset: u64,
}

#[derive(Clone, Copy)]
enum Source {
    Table(At),
    /// From this word of `Scratch::words` on.
    Own(usize),
}

/// The staged slots (`crate::descriptor::stage::numbered`) a draw state's
/// tables named in its host list, a bit each: named (the state's lists
/// named the slot since it was made live, [`State::live`]), and made
/// readable with nothing left to do at a later use in the list
/// ([`Steady`]). A slot named is the same view, of the same copy, while the
/// state stays live, so the bits are emptied when it is made live again (a
/// new serial); the made-readable bits also at another host list (a
/// reset, a cut). Within the list: the bits of a copy whose card buffer is
/// the layer's (`owned_read`, `owned_write`) stand, as the list holds the
/// copy; those of a buffer object's copy (`object_read`) are emptied when
/// a write lock on an object has opened since (`crate::bufobj::opened`,
/// looked at before a bind's first entry); those of the other buffer
/// views when the list's refreshes are emptied (a title copy,
/// `HostList::refresh_key`); the textures' when a texture of the list goes
/// from another use to one that writes it (`HostList::texture_writes`).
#[derive(Default)]
struct Seen {
    /// The state's serial in the order of lists the bits stand under.
    live: u64,
    list: u64,
    refresh: u64,
    textures: u64,
    /// `crate::bufobj::opened` as last looked at.
    opened: u64,
    named: Bits,
    /// Buffer views ready for a read, for unordered access; texture views
    /// ready for a read.
    read: Bits,
    write: Bits,
    texture: Bits,
    /// Buffer views of a copy whose card buffer is the layer's, held by the
    /// list: ready for a read, for any use (the fed heap's, whose shader
    /// writes stay in it).
    owned_read: Bits,
    owned_write: Bits,
    /// Buffer views of a buffer object's copy ready for a read.
    object_read: Bits,
    /// How often the buffer views' bits (`read`, `write`), the texture
    /// views' (`texture`) and the buffer objects' (`object_read`) were
    /// emptied, each with `named` too: while one stands, every bit of its
    /// kind set since stays set ([`Counts`]).
    buffers_emptied: u64,
    textures_emptied: u64,
    objects_emptied: u64,
}

/// What a later use of a view made readable needs in the same list
/// (`readable`'s answer): nothing until the list's refreshes are emptied, for
/// a read ([`Steady::Read`]) or any use ([`Steady::Any`]: a view of
/// nothing); nothing while the
/// list stands, for a read or (`writes`: the fed heap's) any use
/// ([`Steady::Held`]: a copy whose card buffer is the layer's, which the
/// list holds); nothing until a write lock on a buffer object opens, for a
/// read ([`Steady::Object`]); nothing until a texture of the list is
/// written, for a read ([`Steady::Texture`]).
#[derive(Clone, Copy)]
enum Steady {
    Read,
    Any,
    Held { writes: bool },
    Object,
    Texture,
}

impl Steady {
    fn lasts(self) -> Lasts {
        match self {
            Steady::Read | Steady::Any | Steady::Texture => Lasts::Counts,
            Steady::Held { .. } => Lasts::List,
            Steady::Object => Lasts::Opening,
        }
    }
}

impl Seen {
    fn clear(&mut self) {
        (self.live, self.list, self.refresh, self.textures) = (0, 0, 0, 0);
        self.named.clear();
        self.empty_list_bits();
    }

    /// Every made-readable bit, at another host list or serial.
    fn empty_list_bits(&mut self) {
        self.read.clear();
        self.write.clear();
        self.texture.clear();
        self.owned_read.clear();
        self.owned_write.clear();
        self.object_read.clear();
        self.buffers_emptied += 1;
        self.textures_emptied += 1;
        self.objects_emptied += 1;
    }

    /// Before a bind of `list`'s tables, the state live with serial `live`.
    fn begin(&mut self, list: &HostList, live: u64) {
        if self.live != live {
            self.clear();
            self.live = live;
        }
        let id = list.id();
        if self.list != id {
            self.list = id;
            self.empty_list_bits();
            self.refresh = list.refresh_key().1;
            self.textures = list.texture_writes();
        }
    }

    /// Whether slot `n`'s view was made readable for a use of `kind` in
    /// `list`, with nothing left to do now, and how long that stands;
    /// `texture`: it views a texture.
    fn ready(&mut self, list: &HostList, n: usize, kind: ResourceType, texture: bool) -> Option<Lasts> {
        if texture {
            (kind == ResourceType::Srv && {
                self.textures_now(list);
                self.texture.test(n)
            })
            .then_some(Lasts::Counts)
        } else if kind == ResourceType::Uav {
            if self.owned_write.test(n) {
                return Some(Lasts::List);
            }
            self.refreshes_now(list);
            self.write.test(n).then_some(Lasts::Counts)
        } else {
            if self.owned_read.test(n) {
                return Some(Lasts::List);
            }
            if self.object_read.test(n) {
                return Some(Lasts::Opening);
            }
            self.refreshes_now(list);
            self.read.test(n).then_some(Lasts::Counts)
        }
    }

    /// Slot `n`'s view was made readable in `list`, `steady` so.
    fn made_ready(&mut self, list: &HostList, n: usize, steady: Steady) {
        match steady {
            Steady::Held { writes } => {
                self.owned_read.set(n);
                if writes {
                    self.owned_write.set(n);
                }
            }
            Steady::Object => self.object_read.set(n),
            Steady::Read | Steady::Any => {
                self.refreshes_now(list);
                self.read.set(n);
                if matches!(steady, Steady::Any) {
                    // (A view of nothing is a texture view to `quick` too.)
                    self.textures_now(list);
                    self.write.set(n);
                    self.texture.set(n);
                }
            }
            Steady::Texture => {
                self.textures_now(list);
                self.texture.set(n);
            }
        }
    }

    fn refreshes_now(&mut self, list: &HostList) {
        let epoch = list.refresh_key().1;
        if epoch != self.refresh {
            self.refresh = epoch;
            self.read.clear();
            self.write.clear();
            self.buffers_emptied += 1;
        }
    }

    fn textures_now(&mut self, list: &HostList) {
        let writes = list.texture_writes();
        if writes != self.textures {
            self.textures = writes;
            self.texture.clear();
            self.textures_emptied += 1;
        }
    }

    /// Before a bind's first entry (and only then: an ask of a buffer
    /// object's copy at that bind saw every lock this count includes).
    fn objects_now(&mut self) {
        let opened = crate::bufobj::opened();
        if opened != self.opened {
            self.opened = opened;
            self.object_read.clear();
            self.objects_emptied += 1;
        }
    }
}

/// The answers `readable` gave for a view without a staged slot (`LARP_LOOKED`; from
/// `Androtim/MiniXS` 8b03945), per host list and kind: what a later use in the same list needs
/// ([`Steady`]) while the list and the epochs the answer stands under do. [`Seen`]'s bits are for
/// numbered staged slots, which these views have none of.
mod looked {
    use super::*;
    use crate::lookedmemo::Memo;
    use std::cell::RefCell;

    struct Looked {
        live: u64,
        list: u64,
        refresh: u64,
        textures: u64,
        memo: Memo<View, Steady>,
    }

    impl Looked {
        const fn new() -> Looked {
            Looked { live: 0, list: 0, refresh: 0, textures: 0, memo: Memo::new() }
        }

        fn clear(&mut self) {
            (self.live, self.list, self.refresh, self.textures) = (0, 0, 0, 0);
            self.memo.clear();
        }

        fn begin(&mut self, list: &HostList, live: u64) {
            if self.live != live {
                self.clear();
                self.live = live;
            }
            self.when(list);
        }

        /// Another list forgets all; the list's refreshes or texture writes moving forget all
        /// but the answers the list holds.
        fn when(&mut self, list: &HostList) {
            let id = list.id();
            if self.list != id {
                self.list = id;
                self.memo.clear();
                self.refresh = list.refresh_key().1;
                self.textures = list.texture_writes();
                return;
            }
            let refresh = list.refresh_key().1;
            let textures = list.texture_writes();
            if refresh != self.refresh || textures != self.textures {
                self.refresh = refresh;
                self.textures = textures;
                self.memo.retain(|steady| matches!(steady, Steady::Held { .. }));
            }
        }
    }

    thread_local! {
        static MEMO: RefCell<Looked> = const { RefCell::new(Looked::new()) };
    }

    fn kind_word(kind: ResourceType) -> u16 {
        match kind {
            ResourceType::Srv => 0,
            ResourceType::Sampler => 1,
            ResourceType::Cbv => 2,
            ResourceType::Uav => 3,
            ResourceType::Other(n) => 4 + u16::from(n),
        }
    }

    pub(super) fn begin(list: &HostList, live: u64) {
        if crate::lookedmemo::enabled() {
            MEMO.with_borrow_mut(|m| m.begin(list, live));
        }
    }

    pub(super) fn clear() {
        if crate::lookedmemo::enabled() {
            MEMO.with_borrow_mut(Looked::clear);
        }
    }

    pub(super) fn ready(list: &HostList, view: &View, kind: ResourceType) -> Option<Steady> {
        if !crate::lookedmemo::enabled() {
            return None;
        }
        MEMO.with_borrow_mut(|m| {
            m.when(list);
            m.memo.find(view, kind_word(kind))
        })
    }

    pub(super) fn done(list: &HostList, view: &View, kind: ResourceType, steady: Steady) {
        // (An answer that lasts only while no write lock opens on an object is not kept.)
        if !crate::lookedmemo::enabled() || matches!(steady, Steady::Object) {
            return;
        }
        MEMO.with_borrow_mut(|m| {
            m.when(list);
            m.memo.add(view, kind_word(kind), steady);
        });
    }
}

/// A staged entry of a list, for the report's counts (diagnostics builds):
/// its slot answered by the kept views' table, by the slot its record
/// carried, by the fallback (the binding thread's views of per-frame
/// memory, the views of placed memory kept by address), made now; the
/// list's first sight of the slot, a later one.
#[derive(Clone, Copy)]
enum Sight {
    Table,
    Carried,
    Fallback,
    Made,
    First,
    Repeat,
}

#[cfg_attr(not(feature = "diagnostics"), allow(unused_variables))]
fn count_view(sight: Sight) {
    #[cfg(feature = "diagnostics")]
    crate::descriptor::host::drawstat::add(crate::descriptor::host::drawstat::SIGHTS + sight as usize, 1);
}

/// Bits by number, grown as set; emptied by the words set since.
#[derive(Default)]
struct Bits {
    words: Vec<u64>,
    set: Vec<u32>,
}

impl Bits {
    fn test(&self, n: usize) -> bool {
        self.words.get(n / 64).is_some_and(|w| w & 1 << (n % 64) != 0)
    }

    fn set(&mut self, n: usize) {
        let at = n / 64;
        if at >= self.words.len() {
            self.words.resize(at + 1, 0);
        }
        if self.words[at] == 0 {
            self.set.push(at as u32);
        }
        self.words[at] |= 1 << (n % 64);
    }

    fn clear(&mut self) {
        for at in self.set.drain(..) {
            self.words[at as usize] = 0;
        }
    }
}

/// Single dynamic slots a list takes at a time (`State::single`).
const SINGLES_AT_ONCE: u32 = 16;

/// The most entries a table's list has: a selected entry past it (an index
/// from a root constant) is not written.
const LIST_MOST: u32 = 1 << 14;

/// How many of the entries of `table`, a handle that lies in `heap`
/// ([`crate::descriptor::Heap::index`]), lie in the heap: the first so
/// many. Entry k, at `table` + 32·k, is at or past the heap's start as
/// `table` is, so it lies in the heap exactly when it is below the heap's
/// end ([`crate::descriptor::Heap::end`]): when k < ceil((end − table) / 32).
/// Found once for a table, so that no entry's test divides; past these, an
/// entry has no record (`State::list_entry` names the null slot).
fn entries_in(heap: &crate::descriptor::Heap, table: u64) -> u32 {
    u32::try_from(heap.end().saturating_sub(table).div_ceil(32)).unwrap_or(u32::MAX)
}

/// A table's constant view of `size` bytes at `address` inside a piece
/// (`crate::pieces`), not on 256 bytes of its buffer: where no program was
/// declared to write the piece, its bytes are its system copy's, read into
/// the list's scratch memory now, and the view reads them there. A piece's
/// system copy is final while the piece lives (a placed buffer's from its
/// place to its release; a vertex copy is not filled again after a bind).
/// None where a program was declared to write it (the card's bytes are not
/// the system copy's) or with no scratch memory: the copy on the card is
/// kept.
fn piece_constants(list: &HostList, address: u64, size: u32) -> Option<Constants> {
    let Some(from) = crate::pieces::readable_unwritten(address, u64::from(size), crate::pieces::Reader::Constants) else {
        count_card_constants(Some(10));
        return None;
    };
    let Some((buffer, offset, _, to)) = list.scratch_view(u64::from(size)) else {
        count_card_constants(Some(11));
        return None;
    };
    if crate::perf_flags::fed_cbv_snapshot() {
        // SAFETY: scratch_view allocated the aligned range (size rounded to 256).
        unsafe { zero_cbv_tail(to, size as usize, u64::from(size).next_multiple_of(256) as usize) };
    }
    // SAFETY: `size` bytes of the list's scratch memory, which it holds
    // until its reset.
    let into = unsafe { std::slice::from_raw_parts_mut(to, size as usize) };
    if !crate::host::read_title(from as *const u8, into) {
        return None;
    }
    Some(Constants::At(buffer.to_owned(), offset))
}

/// Where a draw reads the constants of a table's constant view
/// ([`table_constants`]).
enum Constants {
    /// In the heap view (`HostHeap::heap_view`), at this offset in units of
    /// 16 bytes: the card reads the fed heap's bytes where they are.
    InHeap(u32),
    /// At this byte of a buffer of the host's, on 256 bytes with room for
    /// the view: a raw view is made of them at a slot of the list's own.
    At(ID3D12Resource, u64),
}

/// Where an unaligned fed-heap CBV's bytes come from: the fed card buffer
/// inline (a GPU writer owns them or this list writes them), the transient
/// pool from title memory at submission, or a prelude snapshot from the
/// fed card buffer for CPU-written frame-heap bytes (`LARP_FED_CBV_SNAPSHOT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FedCbvCopy {
    GpuWritten,
    FrameSnapshot,
    TransientFill,
}

fn fed_cbv_copy(cards_own: bool, same_list_write: bool, flight_writes: bool, execute_read: bool) -> FedCbvCopy {
    if cards_own || same_list_write || flight_writes {
        FedCbvCopy::GpuWritten
    } else if execute_read {
        FedCbvCopy::TransientFill
    } else {
        FedCbvCopy::FrameSnapshot
    }
}

/// SAFETY: `to` must be writable for `need` bytes.
unsafe fn zero_cbv_tail(to: *mut u8, copy_len: usize, need: usize) {
    assert!(copy_len <= need);
    if copy_len < need {
        // SAFETY: the tail lies within the caller's allocation.
        unsafe { std::ptr::write_bytes(to.add(copy_len), 0, need - copy_len) };
    }
}

/// Whether an upload block can supply the whole aligned root CBV view.
fn cbv_upload_fits(gpu: u64, block_left: u64, len: u64) -> bool {
    gpu.is_multiple_of(256) && block_left >= len.next_multiple_of(256)
}

/// The fed-heap branch of [`table_constants`] for a CBV that is neither in
/// the heap view nor directly bindable on 256 bytes (`LARP_FED_CBV_SNAPSHOT`):
/// GPU-written ranges copy from the fed card buffer inline, the transient
/// pool defers a title fill, and CPU-written frame-heap ranges snapshot from
/// the fed card buffer in the list's prelude. Never falls back to a
/// submission-time deferred title read for a frame heap.
fn fed_table_constants(
    list: &HostList,
    shadow: &std::sync::Arc<crate::shadow::Shadow>,
    address: u64,
    size: u32,
) -> Option<Constants> {
    let len = u64::from(size);
    let need = len.next_multiple_of(256);
    let copy = fed_cbv_copy(
        crate::heapfeed::touches_cards_own(address, len),
        list.defers_gpu_write(address as usize, size as usize),
        crate::host::late() && crate::host::flights_write(address as usize, address.saturating_add(len) as usize),
        crate::regions::in_execute_read(address as usize, size as usize),
    );
    shadow.refresh(list, address, len, Ask::sized(Who::TableCbv, len));
    match copy {
        FedCbvCopy::GpuWritten => list
            .card_constants_at(shadow, address, len)
            .map(|(buffer, at)| Constants::At(buffer, at)),
        FedCbvCopy::TransientFill => {
            let (buffer, offset, _, to) = list.scratch_view(len)?;
            // SAFETY: scratch_view allocated the aligned range (`need`).
            unsafe { zero_cbv_tail(to, size as usize, need as usize) };
            list.defer_fill(to, address as *const u8, size as usize, crate::host::StepFrom::FillTable);
            Some(Constants::At(buffer.to_owned(), offset))
        }
        FedCbvCopy::FrameSnapshot => {
            if let Some((buffer, offset)) = list.prelude_card_snapshot(shadow, address, len, need) {
                Some(Constants::At(buffer, offset))
            } else {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| {
                    tracing::warn!(
                        address = format_args!("{address:#x}"),
                        size,
                        "fed frame-heap CBV snapshot unavailable; binding zeros instead of deferred read"
                    );
                });
                None
            }
        }
    }
}

/// Whether a table's constant view at `dword` (`entry k` is dword `k * 8`)
/// is read where its actual descriptor size cannot bound it: at an offset
/// the code computes, or at a fixed offset past `size`. The console range-
/// checks a table CBV against the view's size and reads zeros past it; the
/// title heap raw view and the old 256-byte-rounded raw copy would return
/// the neighbouring bytes instead (`LARP_PROMOTED_CBV_BOUNDS`).
#[cfg(test)]
fn constant_needs_bound(reads: &[(u32, u32, u32)], dword: u32, size: u32) -> bool {
    reads
        .iter()
        .any(|&(d, end, computed)| d == dword && (computed > 0 || end > size))
}

/// Entries (`k`, dword `k * 8`) of a table whose constant views need a raw
/// view bounded by their actual descriptor size: reads at computed offsets
/// or past the view's size.
fn constant_bounds_for(reads: &[(u32, u32, u32)], view: impl Fn(u32) -> Option<View>) -> Vec<u32> {
    let mut bounds = Vec::new();
    for &(dword, end, computed) in reads {
        if dword % 8 != 0 {
            continue;
        }
        let k = dword / 8;
        let Some(View::Constant(_, size)) = view(k) else {
            continue;
        };
        if computed > 0 || end > size {
            bounds.push(k);
        }
    }
    bounds.sort_unstable();
    bounds.dedup();
    bounds
}

/// [`constant_bounds_for`], empty with `LARP_PROMOTED_CBV_BOUNDS` off.
fn constant_bounds(reads: &[(u32, u32, u32)], view: impl Fn(u32) -> Option<View>) -> Vec<u32> {
    if !crate::perf_flags::promoted_cbv_bounds() {
        return Vec::new();
    }
    constant_bounds_for(reads, view)
}

/// Bytes a raw view of a table's constant view is made with: the view's
/// actual descriptor size with the bounds fix on, else the old 256-byte
/// window each host source reserves (`LARP_PROMOTED_CBV_BOUNDS`).
fn constant_raw_len_for(size: u32, bounds: bool) -> u64 {
    if bounds {
        u64::from(size)
    } else {
        u64::from(size).next_multiple_of(256)
    }
}

fn constant_raw_len(size: u32) -> u64 {
    constant_raw_len_for(size, crate::perf_flags::promoted_cbv_bounds())
}

#[cfg(test)]
mod constant_view_bounds_tests {
    use super::{View, constant_bounds_for, constant_needs_bound, constant_raw_len_for};

    fn constant(size: u32) -> Option<View> {
        Some(View::Constant(0x1000_0000, size))
    }

    #[test]
    fn a_constant_view_is_bounded_only_when_its_reads_leave_its_size() {
        let reads = [(0, 16, 0), (8, 260, 0), (16, 20, 2), (24, 256, 0)];
        assert!(!constant_needs_bound(&reads, 0, 16));
        assert!(!constant_needs_bound(&reads, 0, 32));
        assert!(constant_needs_bound(&reads, 0, 8), "end 16 past size 8");
        assert!(constant_needs_bound(&reads, 8, 16), "fixed read past the view");
        assert!(!constant_needs_bound(&reads, 8, 260));
        assert!(constant_needs_bound(&reads, 16, 64), "computed offset read");
        assert!(!constant_needs_bound(&reads, 24, 256));
        assert!(!constant_needs_bound(&reads, 32, 16), "unread entry");
    }

    #[test]
    fn bounds_name_the_constant_view_entries_with_unbounded_reads() {
        let reads = [(0, 16, 0), (8, 260, 0), (16, 20, 2), (24, 64, 0)];
        let sizes = [16u32, 16, 64, 64];
        let view = |k: u32| constant(*sizes.get(k as usize)?);
        // Entry 1 (dword 8): fixed 260 > size 16; entry 2: computed read.
        assert_eq!(constant_bounds_for(&reads, view), [1, 2]);
        // A non-constant view at the same entry is not a constant-view bound.
        let non_constant = |k: u32| (k == 1).then_some(View::Shader(0x1000, None)).or_else(|| view(k));
        assert_eq!(constant_bounds_for(&reads, non_constant), [2]);
        // Deduplicated and sorted even if a reads list repeats a dword.
        let repeated = [(0, 16, 0), (8, 300, 0), (8, 260, 0)];
        assert_eq!(constant_bounds_for(&repeated, view), [1]);
        assert!(constant_bounds_for(&[], view).is_empty());
    }

    #[test]
    fn raw_view_length_is_the_view_size_with_bounds_else_256_rounded() {
        assert_eq!(constant_raw_len_for(16, true), 16);
        assert_eq!(constant_raw_len_for(16, false), 256);
        assert_eq!(constant_raw_len_for(256, true), 256);
        assert_eq!(constant_raw_len_for(256, false), 256);
        assert_eq!(constant_raw_len_for(300, true), 300);
        assert_eq!(constant_raw_len_for(300, false), 512);
        assert_eq!(constant_raw_len_for(65536, true), 65536);
    }
}

/// Where a table's constant view of `size` bytes at `address` reads its
/// constants for a draw of `list`: in the heap view of `host`, the title's
/// graphics heap fed in the card's memory; the copy on the card where
/// flights write them; the host copy of memory the GPU owns (inside a
/// piece, off 256 bytes: the list's scratch memory, filled now from the
/// piece's system copy); else the list's scratch memory, filled
/// when it is submitted (none without scratch memory). With `bounded`, the
/// view's reads leave its descriptor size (`LARP_PROMOTED_CBV_BOUNDS`), so
/// the title heap's in-place view (which has no end) is not used: a raw
/// view of the exact bytes is made instead.
fn table_constants(
    list: &HostList,
    host: &crate::descriptor::host::HostHeap,
    memo: &mut Memo,
    address: u64,
    size: u32,
    bounded: bool,
) -> Option<Constants> {
    #[cfg(feature = "diagnostics")]
    use crate::descriptor::host::drawstat;
    // Fed in the card's memory (`crate::heapfeed`): read where it is, at its
    // offset in the heap view. Its bytes are complete before the list is
    // closed (announced before, and the list's submission goes behind their
    // copies). The ask for its refresh moves no bytes: the submission reads
    // it as the list's read of that memory.
    if crate::heapfeed::holds(address, u64::from(size))
        && let Some(shadow) = memo.find(address, u64::from(size), Asker::Constants)
        && shadow.fed()
    {
        if !bounded
            && let Some(units) = host.heap_view(address, size)
        {
            shadow.refresh(list, address, u64::from(size), Ask::sized(Who::TableCbv, u64::from(size)));
            count_card_constants(None);
            #[cfg(feature = "diagnostics")]
            drawstat::add(drawstat::CONSTANTS_OFF_256, u64::from(!address.is_multiple_of(256)));
            return Some(Constants::InHeap(units));
        }
        // No heap view: on 256 bytes with the view's room, bound in the card
        // buffer where it is, as a root view is; else filled from title
        // memory below.
        if shadow.room(address) >= u64::from(size).next_multiple_of(256)
            && shadow
                .offset_in(address)
                .map(|_| shadow.buffer_offset(address))
                .is_some_and(|at| at.is_multiple_of(256))
        {
            shadow.refresh(list, address, u64::from(size), Ask::sized(Who::TableCbv, u64::from(size)));
            let offset = shadow.buffer_offset(address);
            return Some(Constants::At(shadow.buffer.clone(), offset));
        }
        #[cfg(feature = "diagnostics")]
        drawstat::add(drawstat::CONSTANTS_NOT_VIEWED, 1);
        if crate::perf_flags::fed_cbv_snapshot() {
            return fed_table_constants(list, &shadow, address, size);
        }
    }
    // Memory whose bytes are in a buffer on the card (what flights' shaders
    // write, or memory the GPU owns): read there. On 256 bytes with the
    // view's room they are read where they are, as the console reads them
    // and as a root view is (`root_view`): the title's barriers order the
    // read behind the write. Elsewhere the bytes are copied on the card
    // into the list's constants buffer, a copy between two transitions
    // behind a wait for every earlier store; or, inside a piece no program
    // writes, read on the CPU from its system copy.
    let on_card = |shadow: &std::sync::Arc<crate::shadow::Shadow>, which: usize| {
        shadow.refresh(list, address, u64::from(size), Ask::sized(Who::TableCbv, u64::from(size)));
        let gpu = shadow.gpu_untracked(address);
        let reason = if !gpu.is_multiple_of(256) {
            if address.is_multiple_of(256) {
                count_card_constants(Some(7));
            }
            // Inside a piece: its system copy's bytes, read on the CPU with
            // no copy on the card where no program writes the piece
            // ([`piece_constants`]).
            if shadow.pieces_buffer() {
                count_card_constants(Some(8));
                if let Some(at) = piece_constants(list, address, size) {
                    count_card_constants(Some(9));
                    return Some(at);
                }
            }
            count_card_constants(Some(which + 1));
            "not on 256 bytes of the host buffer"
        } else if shadow.room(address) < u64::from(size).next_multiple_of(256) {
            count_card_constants(Some(which + 2));
            "no room for the view in the host buffer"
        } else if shadow
            .offset_in(address)
            .map(|_| shadow.buffer_offset(address))
            .is_some_and(|at| at.is_multiple_of(256))
        {
            count_card_constants(Some(which));
            let offset = shadow.buffer_offset(address);
            return Some(Constants::At(shadow.buffer.clone(), offset));
        } else {
            "not on 256 bytes of the host buffer's own bytes"
        };
        // The first copies in each 64 KiB of title memory, named: what the
        // title keeps there says what would let the view be bound.
        static NAMED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
        let (start, len) = shadow.span();
        let mut named = NAMED.lock().unwrap_or_else(|e| e.into_inner());
        if named.len() < 32 && !named.contains(&(address >> 16)) {
            named.push(address >> 16);
            tracing::debug!(
                "constant view: copied on the card ({reason}): title {address:#x}, {size} bytes, {:#x} bytes into \
                 the copy of {start:#x}+{len:#x}",
                address - start,
            );
        }
        drop(named);
        list.card_constants_at(shadow, address, u64::from(size)).map(|(buffer, at)| Constants::At(buffer, at))
    };
    if crate::host::late()
        && crate::host::flights_write(address as usize, address as usize + size as usize)
        && let Some(shadow) = memo.find(address, u64::from(size), Asker::Constants)
        && !shadow.writes_stay()
        && crate::host::flights_write_only(&shadow, address as usize, address as usize + size as usize)
        && let Some(at) = on_card(&shadow, 0)
    {
        return Some(at);
    }
    if (crate::regions::owned(address as usize, size as usize) || crate::pieces::holds(address, u64::from(size)))
        && let Some(shadow) = memo.find(address, u64::from(size), Asker::Constants)
        && shadow.owned()
        && let Some(at) = on_card(&shadow, 3)
    {
        return Some(at);
    }
    if crate::regions::touches_owned(address as usize, size as usize) {
        crate::regions::refused(crate::regions::Refused::Constants, address as usize, size as usize);
    }
    let (buffer, offset, _, to) = list.scratch_view(u64::from(size))?;
    if crate::perf_flags::fed_cbv_snapshot() {
        // SAFETY: scratch_view allocated the aligned range (size rounded to 256).
        unsafe { zero_cbv_tail(to, size as usize, u64::from(size).next_multiple_of(256) as usize) };
    }
    list.defer_fill(to, address as *const u8, size as usize, crate::host::StepFrom::FillTable);
    #[cfg(feature = "diagnostics")]
    drawstat::add(drawstat::CONSTANTS_FILLED, 1);
    Some(Constants::At(buffer.to_owned(), offset))
}

/// Diagnostics: the hash of the program of `pipeline` translated as `t`.
#[cfg(feature = "diagnostics")]
fn program_of(pipeline: usize, t: &crate::pipeline::Translated) -> String {
    crate::pipeline::host_pipeline(pipeline as This)
        .and_then(|p| p.stages.iter().find(|s| std::ptr::eq(s.translated(), t)))
        .map_or_else(|| "?".to_owned(), |s| s.shader.hash.to_string())
}

/// Draws and dispatches run on the host, counted in shards of their own
/// line each (`LARP_CPU_WAVE2`, vodka 45c0aaf): the recording threads each
/// count in theirs instead of all writing one line at every draw. With the
/// switch off every thread counts in the first.
#[repr(align(128))]
struct RunCounts {
    drawn: AtomicU64,
    dispatched: AtomicU64,
}

/// Shards of [`RunCounts`].
const RUN_COUNT_SHARDS: usize = 16;

static RUN_COUNTS: [RunCounts; RUN_COUNT_SHARDS] =
    [const { RunCounts { drawn: AtomicU64::new(0), dispatched: AtomicU64::new(0) } }; RUN_COUNT_SHARDS];

/// The calling thread's shard of [`RUN_COUNTS`].
fn run_counts() -> &'static RunCounts {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    thread_local! {
        static SHARD: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
    }
    let shard = SHARD.with(|c| {
        if c.get() == usize::MAX {
            let n = if crate::perf_flags::cpu_wave2() { NEXT.fetch_add(1, Ordering::Relaxed) } else { 0 };
            c.set(n % RUN_COUNT_SHARDS);
        }
        c.get()
    });
    &RUN_COUNTS[shard]
}

/// Counts a draw run on the host.
fn count_drawn() {
    run_counts().drawn.fetch_add(1, Ordering::Relaxed);
}

/// Counts a dispatch run on the host.
fn count_dispatched() {
    run_counts().dispatched.fetch_add(1, Ordering::Relaxed);
}

/// A draw that reads no vertex slot and no index buffer (a full-screen
/// triangle from vertex ids): `input_buffers` has nothing to do for it.
fn slotless_draw(slots: u32, indexed: bool) -> bool {
    slots == 0 && !indexed
}

/// `LARP_SLOTLESS_DRAW` (default on; `0` or `off` restores the old path).
fn slotless_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_SLOTLESS_DRAW", "vertex-less draws skip the input buffer pass")
}

/// Draws run on the host so far.
pub(crate) fn drawn() -> u64 {
    RUN_COUNTS.iter().map(|c| c.drawn.load(Ordering::Relaxed)).sum()
}

/// Counts constant views of `crate::host`'s [`crate::host::CARD_CONSTANTS`]
/// (and [`crate::host::CONSTANTS_IN_PLACE`] at `None`), which only the
/// meter's debug lines read: with `LARP_CPU_WAVE2` (vodka 45c0aaf) not
/// counted while those lines are off.
fn count_card_constants(which: Option<usize>) {
    if crate::perf_flags::cpu_wave2()
        && !cfg!(feature = "diagnostics")
        && !tracing::enabled!(target: "larp_gpu::host::meter", tracing::Level::DEBUG)
    {
        return;
    }
    match which {
        Some(i) => crate::host::CARD_CONSTANTS[i].fetch_add(1, Ordering::Relaxed),
        None => crate::host::CONSTANTS_IN_PLACE.fetch_add(1, Ordering::Relaxed),
    };
}

/// The draws traced since the last present (diagnostics builds, with
/// debug logging for this module): logged when the frame comes out black.
#[cfg(feature = "diagnostics")]
static FRAME: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// The draws traced since the last call.
#[cfg(feature = "diagnostics")]
pub(crate) fn take_frame() -> Vec<String> {
    std::mem::take(&mut *FRAME.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Draws, mesh dispatches and dispatches recorded but not run on the host
/// (no host pipeline) since the last call.
pub(crate) fn take_dropped() -> u64 {
    DROPPED.swap(0, Ordering::Relaxed)
}

/// Draws and dispatches dropped since the last [`take_dropped`].
pub(crate) fn dropped_now() -> u64 {
    DROPPED.load(Ordering::Relaxed)
}

/// Draws, mesh dispatches and dispatches not run on the host since the
/// start ([`take_dropped`] takes its count back, this does not).
/// (Legend v0.3.0 4357d25, GPL-3.0-or-later.)
pub(crate) fn dropped_total() -> u64 {
    DROPPED_TOTAL.load(Ordering::Relaxed)
}
/// A root SRV's dynamic slot in a list, and the host copy it shows.
type RootSlot = (u32, Option<std::sync::Arc<crate::shadow::Shadow>>);

/// Buffer views of the heap whose slot showed another host buffer than
/// the copy the pass brought up to date for them, since the start
/// (diagnostics; for the memory line). It stays 0 while the pass and the
/// slots agree.
#[cfg(feature = "diagnostics")]
pub(crate) static HEAP_VIEWS_ELSEWHERE: AtomicU64 = AtomicU64::new(0);
/// Draws that recorded their vertex buffers or index buffer on the host
/// list, and draws that found both as recorded ([`State::input_buffers`]).
#[cfg(feature = "diagnostics")]
static INPUT_SETS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// The diagnostics report's line of [`INPUT_SETS`].
#[cfg(feature = "diagnostics")]
pub(crate) fn input_report(frames: f64) {
    let n = |k: usize| INPUT_SETS[k].swap(0, Ordering::Relaxed) as f64 / frames;
    tracing::debug!(
        "vertex and index buffers per frame: draws that recorded them on their host list {:.0}, draws that found them as \
         recorded {:.0}",
        n(0),
        n(1)
    );
}
/// Passes over the view heap's buffer views for shaders that pick them by
/// index ([`State::heap_buffers`]), and the microseconds they took.
pub(crate) static HEAP_BUFFER_PASSES: AtomicU64 = AtomicU64::new(0);
pub(crate) static HEAP_BUFFER_MICROS: AtomicU64 = AtomicU64::new(0);
/// Buffer views the pass looked at, and the host copies it refreshed.
pub(crate) static HEAP_PASS_VIEWS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Of the views looked at, by what named them: the slot was written; a
/// release ended its view; the host copies of its memory changed; a pass
/// over every slot (a heap's first, or after more releases or changes than
/// their logs keep); in a diagnostics build, the sweep's share
/// (`SWEEP_PASSES`).
pub(crate) static HEAP_PASS_WHY: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
/// What the sweep's looks found that none of the events had named
/// ([`Picks::unheard`]): a view that had ended; a view whose memory has no
/// copy any more; a copy where there was none; another copy; another range
/// of the same copy. While these stay 0 the events name every slot whose
/// answer changes, and the sweep finds nothing.
#[cfg(feature = "diagnostics")]
pub(crate) static HEAP_SWEEP_FOUND: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
/// Passes in which the sweep comes round to every buffer view of the heap
/// once.
#[cfg(feature = "diagnostics")]
const SWEEP_PASSES: usize = 16;

/// What the pass over the buffer views shaders pick by index
/// ([`State::heap_buffers`]) keeps of a title slot from pass to pass.
struct Picked<T = crate::shadow::Shadow> {
    /// The host copy the slot's view reads and the range `[from, to)` it
    /// reads there; none while its memory has no copy.
    copy: Option<(std::sync::Arc<T>, u64, u64)>,
    /// The title memory whose host copies decide `copy`
    /// (`descriptor::host::buffer_copy_watched`).
    watch: (u64, u64),
    /// Loose windows depend on adjacent takes even while no copy is available.
    window: bool,
    /// The view table's entry the slot's record names, if it names one.
    entry: Option<u32>,
}

impl<T> Picked<T> {
    fn same(&self, other: &Self) -> bool {
        self.entry == other.entry
            && self.watch == other.watch
            && self.window == other.window
            && match (&self.copy, &other.copy) {
                (None, None) => true,
                (Some(a), Some(b)) => std::sync::Arc::ptr_eq(&a.0, &b.0) && a.1 == b.1 && a.2 == b.2,
                _ => false,
            }
    }
}

/// Result of resolving one slot inside the parallel heap pass.
#[derive(Default)]
enum ResolvedSlot<T> {
    /// Held descriptor: the pass drops its kept pick, as the serial path does.
    #[default]
    Held,
    /// Resolved descriptor (possibly `None` if removed or without a copy).
    Resolved { pick: Option<Picked<T>>, retry: bool },
}

/// Joined once per pass, separately so ordinary writes only meet exact watches.
struct JoinedChanges {
    ranges: Vec<(u64, u64)>,
    taken: Vec<(u64, u64)>,
}

impl JoinedChanges {
    fn new(changes: crate::descriptor::stage::Changes) -> Self {
        Self { ranges: joined(changes.ranges), taken: joined(changes.taken) }
    }

    fn names(&self, watch: (u64, u64), window: bool) -> bool {
        meets(&self.ranges, watch)
            || (window && !self.taken.is_empty() && meets(&self.taken, crate::shadow::window_watch(watch)))
    }
}

/// The pass's slots of one host heap, with what names the ones to look at
/// again: a release by the entry of the view it ends, a change of host
/// copies by the memory it is told for.
struct Picks<T = crate::shadow::Shadow> {
    passes: u64,
    /// The counts of copy changes (`descriptor::stage::seq`) and of ended
    /// views (`descriptor::ended_count`) the last pass began at.
    seq: u64,
    ended: u64,
    /// Where the sweep's next share begins.
    #[cfg(feature = "diagnostics")]
    cursor: u32,
    slots: crate::host::FastMap<u32, Picked<T>>,
    /// (entry, slot) of the slots whose record names a table entry.
    by_entry: std::collections::BTreeSet<(u32, u32)>,
    /// Group by exact range and whether adjacent changes can move the backing.
    by_watch: crate::host::FastMap<((u64, u64), bool), std::collections::BTreeSet<u32>>,
    /// Backing changes blocked by an earlier list, distinct from title writes.
    retry: Vec<u32>,
    /// The watched ranges of [`Picks::by_watch`] in buckets (`LARP_PICKS_BUCKETS`; empty when off).
    watch_index: crate::watchbuckets::WatchIndex,
    /// Per host copy that slots' views read (by the copy's address): what
    /// they read of it ([`Span`]). Kept as slots are taken and put: a pass
    /// refreshes each copy over the span its views cover, and working the
    /// spans out from every slot at every pass was most of the pass (some
    /// 80,000 slots for 6,400 copies, each hashed into a map made anew).
    spans: crate::host::FastMap<usize, Span<T>>,
    /// The slots whose view reads a copy.
    views: u32,
    /// Reusable per-slot output buffer for the parallel heap pass.
    out: Vec<ResolvedSlot<T>>,
}

/// The views of [`Picks`]' slots that read one host copy: where they begin
/// and end in title memory, each with the number of views there. The span
/// they cover is from the lowest beginning to the highest end.
struct Span<T = crate::shadow::Shadow> {
    shadow: std::sync::Arc<T>,
    ends: SpanEnds,
}

/// `LARP_HEAP_LOCK_ALLOC` (on unless `0` or `off`): a span keeps its outer
/// endpoints inline (from vodka pull request 2834, GPL-3.0-or-later), so a
/// newly tracked host copy made under the heap lock allocates no tree nodes
/// when every view covers the same range; only distinct interior endpoints
/// go into a tree. Off is the old two BTreeMaps per span, exactly.
fn heap_lock_alloc() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch_on("LARP_HEAP_LOCK_ALLOC"))
}

/// Count the outer endpoint inline. Reversing the ends makes the largest
/// end sort first. Only distinct interior endpoints need a tree.
struct Endpoints<K> {
    outer: K,
    count: u32,
    rest: std::collections::BTreeMap<K, u32>,
}

impl<K: Ord + Copy> Endpoints<K> {
    fn new(outer: K) -> Self {
        Self { outer, count: 1, rest: Default::default() }
    }

    /// Returns whether the published bound changed.
    fn insert(&mut self, at: K) -> bool {
        if self.count == 0 {
            self.outer = at;
            self.count = 1;
            self.rest.clear();
            true
        } else if at == self.outer {
            self.count += 1;
            false
        } else if at < self.outer {
            self.rest.insert(self.outer, self.count);
            self.outer = at;
            self.count = 1;
            true
        } else {
            *self.rest.entry(at).or_default() += 1;
            false
        }
    }

    /// Replaces one `old` with one `new`, adding `new` before removing `old`
    /// so a one-view endpoint set is never transiently empty.
    fn shift(&mut self, old: K, new: K) {
        if old == new {
            return;
        }
        self.insert(new);
        if old != self.outer {
            if let std::collections::btree_map::Entry::Occupied(mut entry) = self.rest.entry(old) {
                *entry.get_mut() -= 1;
                if *entry.get() == 0 {
                    entry.remove();
                }
            }
            return;
        }
        self.count -= 1;
        if self.count == 0
            && let Some((next, count)) = self.rest.pop_first()
        {
            self.outer = next;
            self.count = count;
        }
    }

    /// Losing the last reference to the bound exposes the next one or
    /// leaves the span empty. Neither case can reuse the published slice.
    fn remove(&mut self, at: K) -> bool {
        if at != self.outer {
            if let std::collections::btree_map::Entry::Occupied(mut entry) = self.rest.entry(at) {
                *entry.get_mut() -= 1;
                if *entry.get() == 0 { entry.remove(); }
            }
            return false;
        }
        self.count -= 1;
        if self.count != 0 { return false; }
        if let Some((next, count)) = self.rest.pop_first() {
            self.outer = next;
            self.count = count;
        }
        true
    }
}

/// One span's view ends, either the old pair of trees or the inline outer
/// endpoints (both keep the counts the old maps kept).
enum SpanEnds {
    Legacy { from: std::collections::BTreeMap<u64, u32>, to: std::collections::BTreeMap<u64, u32> },
    Inline { starts: Endpoints<u64>, ends: Endpoints<std::cmp::Reverse<u64>> },
}

impl SpanEnds {
    /// A span holding the one view `(from, to)`.
    fn new(inline: bool, from: u64, to: u64) -> Self {
        if inline {
            Self::Inline { starts: Endpoints::new(from), ends: Endpoints::new(std::cmp::Reverse(to)) }
        } else {
            let mut from_map = std::collections::BTreeMap::new();
            from_map.insert(from, 1);
            let mut to_map = std::collections::BTreeMap::new();
            to_map.insert(to, 1);
            Self::Legacy { from: from_map, to: to_map }
        }
    }

    fn insert(&mut self, from: u64, to: u64) {
        match self {
            Self::Legacy { from: from_map, to: to_map } => {
                *from_map.entry(from).or_default() += 1;
                *to_map.entry(to).or_default() += 1;
            }
            Self::Inline { starts, ends } => {
                starts.insert(from);
                ends.insert(std::cmp::Reverse(to));
            }
        }
    }

    /// Replaces one view `(old_from, old_to)` with `(new_from, new_to)`.
    fn shift(&mut self, old_from: u64, old_to: u64, new_from: u64, new_to: u64) {
        match self {
            Self::Legacy { from: from_map, to: to_map } => {
                if old_from != new_from {
                    *from_map.entry(new_from).or_default() += 1;
                    if let Some(n) = from_map.get_mut(&old_from) {
                        *n -= 1;
                        if *n == 0 {
                            from_map.remove(&old_from);
                        }
                    }
                }
                if old_to != new_to {
                    *to_map.entry(new_to).or_default() += 1;
                    if let Some(n) = to_map.get_mut(&old_to) {
                        *n -= 1;
                        if *n == 0 {
                            to_map.remove(&old_to);
                        }
                    }
                }
            }
            Self::Inline { starts, ends } => {
                starts.shift(old_from, new_from);
                ends.shift(std::cmp::Reverse(old_to), std::cmp::Reverse(new_to));
            }
        }
    }

    /// Takes one view back out. True when no view is left in the span.
    fn remove(&mut self, from: u64, to: u64) -> bool {
        match self {
            Self::Legacy { from: from_map, to: to_map } => {
                if let Some(n) = from_map.get_mut(&from) {
                    *n -= 1;
                    if *n == 0 { from_map.remove(&from); }
                }
                if let Some(n) = to_map.get_mut(&to) {
                    *n -= 1;
                    if *n == 0 { to_map.remove(&to); }
                }
                from_map.is_empty()
            }
            Self::Inline { starts, ends } => {
                starts.remove(from);
                ends.remove(std::cmp::Reverse(to));
                starts.count == 0
            }
        }
    }

    /// The span the views cover: lowest beginning to highest end, `None`
    /// when no view is left.
    fn range(&self) -> Option<(u64, u64)> {
        match self {
            Self::Legacy { from: from_map, to: to_map } => Some((*from_map.keys().next()?, *to_map.keys().next_back()?)),
            Self::Inline { starts, ends } => (starts.count != 0).then_some((starts.outer, ends.outer.0)),
        }
    }
}

/// Per host view heap: what each slot's buffer view reads, kept from pass to
/// pass ([`Picks`]). A heap's entry is dropped with the heap
/// ([`forget_heap`]). Without that, entries for destroyed heaps outlive them
/// for the run, and a recycled `HostHeap` address would reuse stale passes,
/// slots, spans and copies — the stale state is the worse half of the bug.
static HEAP_PICKS: std::sync::Mutex<Option<std::collections::HashMap<usize, Picks>>> =
    std::sync::Mutex::new(None);

/// Drops the per-heap buffer-view cache when a title descriptor heap's
/// `HostHeap` is destroyed (`crate::descriptor::Heap::drop`).
pub(crate) fn forget_heap(host: &crate::descriptor::host::HostHeap) {
    forget_heap_at(std::ptr::from_ref(host) as usize);
}

/// [`forget_heap`] by the address `heap_buffers` keys `Picks` by.
fn forget_heap_at(host_ptr: usize) {
    // Take the entry out under the lock and drop it after: a large view
    // heap's `Picks` holds tens of thousands of entries and `Arc<Shadow>`s,
    // and every recording thread passes through this mutex.
    let gone = HEAP_PICKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|kept| kept.remove(&host_ptr));
    drop(gone);
}

impl<T> Default for Picks<T> {
    fn default() -> Self {
        Self {
            passes: 0,
            seq: 0,
            ended: 0,
            #[cfg(feature = "diagnostics")]
            cursor: 0,
            slots: Default::default(),
            by_entry: Default::default(),
            by_watch: Default::default(),
            retry: Vec::new(),
            watch_index: Default::default(),
            spans: Default::default(),
            views: 0,
            out: Vec::new(),
        }
    }
}

impl Picks<crate::shadow::Shadow> {
    fn resolved(
        host: &crate::descriptor::host::HostHeap,
        index: u32,
        installed: crate::descriptor::host::BufferPick,
    ) -> (Option<Picked>, bool) {
        let Some(ranges) = installed.watch else {
            return (None, false);
        };
        let watch = ranges.watch;
        let retry = installed.retry;
        // A failed loose lookup has no Shadow to ask. Keep watching the
        // possible window until a successful lookup proves it registered.
        let window = installed.shadow.as_ref().is_none_or(|s| s.window());
        let copy = installed.shadow.and_then(|shadow| {
            let (address, len) = ranges.checked_read(|address| shadow.offset_in(address))?;
            Some((shadow, address, address + len))
        });
        #[cfg(feature = "diagnostics")]
        if let Some((shadow, _, _)) = &copy
            && host.shows(index, &shadow.buffer) == Some(false)
        {
            HEAP_VIEWS_ELSEWHERE.fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(not(feature = "diagnostics"))]
        let _ = (host, index);
        (Some(Picked { window, copy, watch, entry: installed.entry }), retry)
    }

    fn resolve(
        &mut self,
        host: &crate::descriptor::host::HostHeap,
        index: u32,
        installed: crate::descriptor::host::BufferPick,
    ) -> Option<Picked> {
        let (now, retry) = Self::resolved(host, index, installed);
        if retry {
            self.retry.push(index);
        }
        now
    }
}

impl<T> Picks<T> {
    fn remove_span(&mut self, shadow: &std::sync::Arc<T>, from: u64, to: u64) {
        let key = std::sync::Arc::as_ptr(shadow) as usize;
        if let Some(span) = self.spans.get_mut(&key) {
            if span.ends.remove(from, to) {
                self.spans.remove(&key);
            }
            self.views -= 1;
        }
    }

    fn add_span(&mut self, shadow: &std::sync::Arc<T>, from: u64, to: u64) {
        let key = std::sync::Arc::as_ptr(shadow) as usize;
        match self.spans.entry(key) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(Span { shadow: shadow.clone(), ends: SpanEnds::new(heap_lock_alloc(), from, to) });
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                entry.get_mut().ends.insert(from, to);
            }
        }
        self.views += 1;
    }

    /// Replaces `(old_from, old_to)` with `(new_from, new_to)` on the same copy.
    fn shift_span(&mut self, shadow: &std::sync::Arc<T>, old_from: u64, old_to: u64, new_from: u64, new_to: u64) {
        if old_from == new_from && old_to == new_to {
            return;
        }
        let key = std::sync::Arc::as_ptr(shadow) as usize;
        let Some(span) = self.spans.get_mut(&key) else {
            self.add_span(shadow, new_from, new_to);
            return;
        };
        span.ends.shift(old_from, old_to, new_from, new_to);
    }

    fn remove_watch(&mut self, watch: (u64, u64), window: bool, slot: u32) {
        let key = (watch, window);
        if let Some(at) = self.by_watch.get_mut(&key) {
            at.remove(&slot);
            if at.is_empty() {
                self.by_watch.remove(&key);
                if crate::watchbuckets::enabled()
                    && !self.by_watch.contains_key(&(watch, true))
                    && !self.by_watch.contains_key(&(watch, false))
                {
                    self.watch_index.remove(watch);
                }
            }
        }
    }

    fn add_watch(&mut self, watch: (u64, u64), window: bool, slot: u32) {
        let fresh = !self.by_watch.contains_key(&(watch, true))
            && !self.by_watch.contains_key(&(watch, false));
        self.by_watch.entry((watch, window)).or_default().insert(slot);
        if fresh && crate::watchbuckets::enabled() {
            self.watch_index.add(watch);
        }
    }

    fn take(&mut self, slot: u32) -> Option<Picked<T>> {
        let was = self.slots.remove(&slot)?;
        if let Some(entry) = was.entry {
            self.by_entry.remove(&(entry, slot));
        }
        if let Some((shadow, from, to)) = &was.copy {
            self.remove_span(shadow, *from, *to);
        }
        self.remove_watch(was.watch, was.window, slot);
        Some(was)
    }

    fn put(&mut self, slot: u32, picked: Picked<T>) {
        if let Some(entry) = picked.entry {
            self.by_entry.insert((entry, slot));
        }
        if let Some((shadow, from, to)) = &picked.copy {
            self.add_span(shadow, *from, *to);
        }
        self.add_watch(picked.watch, picked.window, slot);
        self.slots.insert(slot, picked);
    }

    /// [`Picks::update`] without its shortcut: the slot is taken and put
    /// again even where nothing changed.
    #[cfg(test)]
    fn replace_always(&mut self, slot: u32, now: Option<Picked<T>>) {
        self.take(slot);
        if let Some(now) = now {
            self.put(slot, now);
        }
    }

    /// Updates `slot` to `now`, skipping unchanged indexes and updating
    /// same-copy spans in place without reallocating their maps.
    fn update(&mut self, slot: u32, now: Option<Picked<T>>) {
        let Some(next) = now else {
            self.take(slot);
            return;
        };
        let Some(existing) = self.slots.get_mut(&slot) else {
            self.put(slot, next);
            return;
        };
        if existing.same(&next) {
            return;
        }
        let same_copy = match (&existing.copy, &next.copy) {
            (None, None) => true,
            (Some((a, _, _)), Some((b, _, _))) => std::sync::Arc::ptr_eq(a, b),
            _ => false,
        };
        let new_entry = next.entry;
        let new_watch = next.watch;
        let new_window = next.window;
        let new_range = next.copy.as_ref().map(|(_, from, to)| (*from, *to));
        let was = std::mem::replace(existing, next);
        if was.entry != new_entry {
            if let Some(entry) = was.entry {
                self.by_entry.remove(&(entry, slot));
            }
            if let Some(entry) = new_entry {
                self.by_entry.insert((entry, slot));
            }
        }
        if same_copy {
            if let (Some((old_s, old_from, old_to)), Some((new_from, new_to))) = (&was.copy, new_range) {
                let old_s = old_s.clone();
                self.shift_span(&old_s, *old_from, *old_to, new_from, new_to);
            }
        } else {
            if let Some((old_s, old_from, old_to)) = &was.copy {
                self.remove_span(old_s, *old_from, *old_to);
            }
            if let Some((new_s, new_from, new_to)) = self.slots.get(&slot).and_then(|p| p.copy.as_ref()) {
                let new_s = new_s.clone();
                let (new_from, new_to) = (*new_from, *new_to);
                self.add_span(&new_s, new_from, new_to);
            }
        }
        if was.watch != new_watch || was.window != new_window {
            self.remove_watch(was.watch, was.window, slot);
            self.add_watch(new_watch, new_window, slot);
        }
    }

    fn name_changed(&self, slots: &mut Vec<u32>, changes: crate::descriptor::stage::Changes) {
        if changes.ranges.is_empty() {
            return;
        }
        let changes = JoinedChanges::new(changes);
        for (&(watch, window), at) in &self.by_watch {
            if changes.names(watch, window) {
                slots.extend(at.iter().copied());
            }
        }
    }

    /// What a look at a slot no event named found changed, as an index of
    /// [`HEAP_SWEEP_FOUND`]: `before` and `now` what was kept of the slot
    /// and what is, `alive` whether its record names a view now.
    #[cfg(feature = "diagnostics")]
    fn unheard(before: Option<&Picked<T>>, alive: bool, now: Option<&Picked<T>>) -> Option<usize> {
        let had = before.and_then(|p| p.copy.as_ref());
        let has = now.and_then(|p| p.copy.as_ref());
        match (had, has) {
            (_, None) if before.is_some() && !alive => Some(0),
            (Some(_), None) => Some(1),
            (None, Some(_)) => Some(2),
            (Some(a), Some(b)) if !std::sync::Arc::ptr_eq(&a.0, &b.0) => Some(3),
            (Some(a), Some(b)) if (a.1, a.2) != (b.1, b.2) => Some(4),
            _ => None,
        }
    }
}

/// `ranges` in order, those that meet joined.
fn joined(mut ranges: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    ranges.sort_unstable();
    // Reuse the change snapshot under the heap lock (from vodka a99e7d9,
    // GPL-3.0-or-later). Write each span only when complete, always
    // behind the next unread range.
    let Some(&(mut start, mut end)) = ranges.first() else {
        return ranges;
    };
    let mut kept = 0;
    for i in 1..ranges.len() {
        let (from, to) = ranges[i];
        if from <= end {
            end = end.max(to);
        } else {
            ranges[kept] = (start, end);
            kept += 1;
            (start, end) = (from, to);
        }
    }
    ranges[kept] = (start, end);
    ranges.truncate(kept + 1);
    ranges
}

/// Whether one of the ranges of [`joined`] meets `[start, end)`.
fn meets(joined: &[(u64, u64)], (start, end): (u64, u64)) -> bool {
    // The first that ends past `start`: they are apart, so in order by
    // their ends too.
    let k = joined.partition_point(|r| r.1 <= start);
    joined.get(k).is_some_and(|r| r.0 < end)
}
static DROPPED: AtomicU64 = AtomicU64::new(0);
/// Every draw and dispatch counted in [`DROPPED`] since the start, never
/// taken back (the performance panel's integrity row, [`dropped_total`]).
static DROPPED_TOTAL: AtomicU64 = AtomicU64::new(0);

/// A draw, mesh dispatch or dispatch not run on the host: counted for
/// [`take_dropped`] and for [`dropped_total`]. Only drop paths pay for it.
fn note_dropped() {
    DROPPED.fetch_add(1, Ordering::Relaxed);
    DROPPED_TOTAL.fetch_add(1, Ordering::Relaxed);
}

/// Marks the last traced draw as not run on the host.
#[cfg(feature = "diagnostics")]
fn dropped(pipeline: usize) {
    crate::pipeline::note_drop(pipeline as This);
    if let Some(last) = FRAME.lock().unwrap_or_else(|e| e.into_inner()).last_mut() {
        last.push_str(" DROPPED");
    }
}

/// Dispatches run on the host so far.
pub(crate) fn dispatched() -> u64 {
    RUN_COUNTS.iter().map(|c| c.dispatched.load(Ordering::Relaxed)).sum()
}

/// No live backing for a root constant view (LARP_ROOT_BIND_VALID): the
/// caller stops the draw instead of binding a stale or zero address.
struct RootBindUnavailable;

/// The host address of a root constant buffer view: its buffer's host
/// copy, or for a constant buffer not 256-byte aligned there (the console
/// needs 16) a copy in upload memory.
/// shortcut: a root view has no size; constant buffers are taken as 64 KiB
/// (cut at their buffer's end).
///
/// `size`: what the engine's setter stored for the view (0: nothing).
fn root_view(list: &HostList, memo: &mut Memo, address: u64, size: u64) -> Result<Option<u64>, RootBindUnavailable> {
    // A root view at a null address: a buffer of zeros, what a null view
    // reads, and no copy of the memory from 0 on.
    if crate::shadow::in_null_page(address) {
        return Ok(crate::shadow::zeros());
    }
    let Some(shadow) = memo.find(address, 1, Asker::RootCbv) else {
        return Ok(None);
    };
    let len = shadow.left(address).min(1 << 16);
    let gpu = shadow.gpu_untracked(address);
    // Who asks: with the engine's size, it is what the reader may read.
    let ask = if size != 0 { Ask::sized(Who::RootCbv, size) } else { Ask::sizeless(Who::RootCbv) };
    if gpu % 256 == 0 {
        shadow.refresh(list, address, len, ask);
        if shadow.offset_in(address).is_none() {
            list.hold(Box::new(shadow));
        }
        return Ok(Some(gpu));
    }
    // Memory the GPU owns: from its host copy, on the card where the list
    // stands.
    if shadow.owned() {
        shadow.refresh(list, address, len, ask);
        if let Some(gpu) = list.card_constants(&shadow, address, len) {
            count_card_constants(Some(6));
            return Ok(Some(gpu));
        }
        crate::regions::refused(crate::regions::Refused::Constants, address as usize, len as usize);
        if crate::perf_flags::root_bind_valid() {
            // The CPU copy may be stale while the GPU owns this range:
            // stop instead of uploading it from scratch below. With the
            // switch off this falls through exactly as before.
            return Err(RootBindUnavailable);
        }
    }
    let Some((gpu, to)) = list.scratch(len) else {
        return if crate::perf_flags::root_bind_valid() {
            Err(RootBindUnavailable)
        } else {
            Ok(None)
        };
    };
    list.defer_fill(to, address as *const u8, len as usize, crate::host::StepFrom::FillRoot);
    Ok(Some(gpu))
}

/// The user-data dword `USER_VIEW_BIAS` of the root view at `slot` of
/// `roots`: the bytes it begins past 16 in the host copy `find` gives for
/// its address (`State::root_uav`, `State::root_srv`), or in a block
/// of `blocks` the list handed out (on 16 bytes in title memory and in the
/// list's upload memory alike).
/// shortcut: found again here, not taken from the list's slot.
fn view_bias(
    roots: &[Root],
    blocks: &[UploadBlock],
    slot: u8,
    find: impl FnOnce(u64) -> Option<std::sync::Arc<crate::shadow::Shadow>>,
) -> u32 {
    let Some(&Root::View(address, _)) = roots.get(usize::from(slot)) else {
        return 0;
    };
    if blocks.iter().any(|b| b.start <= address && address - b.start < b.len) {
        return (address & 15) as u32;
    }
    find(address).map_or(0, |s| {
        // SAFETY: a live buffer.
        let base = unsafe { s.buffer.GetGPUVirtualAddress() };
        ((s.gpu(address) - base) & 15) as u32
    })
}

/// Brings a root shader resource view at `address` in `shadow` up to date
/// for a draw: with a `size` from the engine's setter (`crate::rootsize`)
/// that many bytes, copied whole at submission with nothing asked of the
/// guards (`Shadow::refresh_exact`); without one `len` bytes from there,
/// as root views always were. Counted either way (diagnostics).
fn refresh_root_srv(list: &HostList, shadow: &std::sync::Arc<crate::shadow::Shadow>, address: u64, size: u64, len: u64) {
    let left = shadow.left(address);
    if size != 0 {
        let len = size.min(left);
        #[cfg(feature = "diagnostics")]
        {
            crate::rootsize::used(false, address, size, len, left);
            crate::finals::view_bound(address as usize, len as usize);
        }
        shadow.refresh_exact(list, address, len, Ask::sized(Who::RootSrvSized, size));
        return;
    }
    #[cfg(feature = "diagnostics")]
    crate::rootsize::used(false, address, size, len, left);
    shadow.refresh(list, address, len, Ask::sizeless(Who::RootSrv));
}

/// The address a root read binds: the view's own, or the buffer of zeros
/// when it has none. With LARP_ROOT_BIND_VALID on, a failed allocation
/// (no address at all) and address zero are refused for every read, and
/// a constant buffer address must be 256-byte aligned; with it off the
/// address is taken unchecked, exactly as before.
#[inline]
fn read_address(kind: Arg, gpu: Option<u64>, zeros: impl FnOnce() -> Option<u64>, on: bool) -> Option<u64> {
    let gpu = gpu.or_else(zeros)?;
    if !on {
        return Some(gpu);
    }
    (gpu != 0 && (kind == Arg::Srv || (kind == Arg::Cbv && gpu % 256 == 0))).then_some(gpu)
}

/// Binds host address `gpu` as the root SRV at `param`, or with none the
/// buffer of zeros (`crate::shadow::zeros`): what a null view reads. False
/// if there is nothing to bind.
fn root_srv_at(sent: &mut Sent, list: &HostList, gpu: Option<u64>, param: u32, compute: bool) -> bool {
    let Some(gpu) = read_address(Arg::Srv, gpu, crate::shadow::zeros, crate::perf_flags::root_bind_valid()) else {
        return false;
    };
    // SAFETY: an open list; the address is in a buffer the list holds, or
    // in the buffer of zeros, which lives as long as the process.
    unsafe { sent.set(list, compute, param, Arg::Srv, gpu) };
    true
}

/// The bytes of a vertex or index view of `size` bytes that its host copy
/// has, `left` bytes from the view's address to the copy's end: a view
/// longer than its buffer is invalid on the host.
fn backed_view_bytes(size: u32, left: u64) -> u32 {
    u32::try_from(left).map_or(size, |left| size.min(left))
}

/// Binds host address `gpu` as the root constant buffer view at `param`, or
/// with none the buffer of zeros (`crate::shadow::zeros`). False if there is
/// nothing to bind.
fn root_cbv_zeros_at(sent: &mut Sent, list: &HostList, gpu: Option<u64>, param: u32, compute: bool) -> bool {
    let Some(gpu) = read_address(Arg::Cbv, gpu, crate::shadow::zeros, crate::perf_flags::root_bind_valid()) else {
        return false;
    };
    // SAFETY: an open list; the address is in a buffer the list holds, or
    // in the buffer of zeros, which lives as long as the process.
    unsafe { sent.set(list, compute, param, Arg::Cbv, gpu) };
    true
}

/// Binds a root read of either kind at `param` through the validated
/// helpers above. False (the draw stops) when there is no live backing.
fn root_read_at(sent: &mut Sent, list: &HostList, gpu: Option<u64>, param: u32, compute: bool, kind: Arg) -> bool {
    match kind {
        Arg::Srv => root_srv_at(sent, list, gpu, param, compute),
        Arg::Cbv => root_cbv_zeros_at(sent, list, gpu, param, compute),
        _ => false,
    }
}

/// A kind of root argument a bind sends a host list ([`Sent`]).
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Arg {
    Srv = 1,
    Cbv,
    Uav,
    Table,
    Constants,
}

/// One root parameter's argument as the host list has it.
#[derive(Default)]
struct Had {
    /// 0 while not known, else the [`Arg`].
    kind: u8,
    /// A view's address or a table's handle.
    value: u64,
    /// A block of constants.
    words: Vec<u32>,
}

/// The root arguments the host list has, by bind point (graphics, compute)
/// and root parameter, as the binds sent them under the root signature set
/// there ([`State::host_roots`]): a bind sends an argument only if it is
/// another than the list has. A list keeps its root arguments from draw to
/// draw while the root signature stays, and vkd3d-proton does not compare
/// them: every set marks its parameter dirty, and the next draw sends the
/// driver what is dirty (the constants, the tables' offsets, the root
/// descriptors), equal or not.
///
/// Known from the root signature's set on ([`Sent::begin`]). Whatever else
/// sets root arguments on the list, a pass of the layer's, sets its own
/// root signature for them, after which the next bind sets the pipeline's
/// again (`State::host_compute_lost`, `State::set_again`). A dword written
/// alone into a block of constants leaves the block not known
/// ([`Sent::forget`]).
#[derive(Default)]
struct Sent {
    had: [Vec<Had>; 2],
}

impl Sent {
    /// A root signature was set at the bind point: none of its arguments is
    /// known.
    fn begin(&mut self, compute: bool) {
        self.had[usize::from(compute)].iter_mut().for_each(|h| h.kind = 0);
    }

    fn forget(&mut self, compute: bool, param: u32) {
        if let Some(h) = self.had[usize::from(compute)].get_mut(param as usize) {
            h.kind = 0;
        }
    }

    fn at(&mut self, compute: bool, param: u32) -> &mut Had {
        let had = &mut self.had[usize::from(compute)];
        if had.len() <= param as usize {
            had.resize_with(param as usize + 1, Had::default);
        }
        &mut had[param as usize]
    }

    /// Sets the view at address `value`, or the table at handle `value`, at
    /// root parameter `param`, unless the list has it there.
    ///
    /// # Safety
    /// An open list with the root signature of `param` set; the address is
    /// in memory that lives until the list has run, the handle in the bound
    /// heap.
    unsafe fn set(&mut self, list: &HostList, compute: bool, param: u32, kind: Arg, value: u64) {
        use crate::tablefill::{N, add};
        let table = kind == Arg::Table;
        let had = self.at(compute, param);
        if (had.kind, had.value) == (kind as u8, value) {
            add(if table { N::RootTablesSame } else { N::RootViewsSame }, 1);
            return;
        }
        (had.kind, had.value) = (kind as u8, value);
        add(if table { N::RootTables } else { N::RootViews }, 1);
        let l = &list.list;
        // SAFETY: the caller's.
        unsafe {
            match (kind, compute) {
                (Arg::Srv, false) => l.SetGraphicsRootShaderResourceView(param, value),
                (Arg::Srv, true) => l.SetComputeRootShaderResourceView(param, value),
                (Arg::Cbv, false) => l.SetGraphicsRootConstantBufferView(param, value),
                (Arg::Cbv, true) => l.SetComputeRootConstantBufferView(param, value),
                (Arg::Uav, false) => l.SetGraphicsRootUnorderedAccessView(param, value),
                (Arg::Uav, true) => l.SetComputeRootUnorderedAccessView(param, value),
                (Arg::Table, false) => l.SetGraphicsRootDescriptorTable(param, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: value }),
                (Arg::Table, true) => l.SetComputeRootDescriptorTable(param, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: value }),
                (Arg::Constants, _) => unreachable!("constants use Sent::constants"),
            }
        }
    }

    /// Update the same per-list state used by begin and forget, returning
    /// the word range the caller must write at this bind point.
    fn update_constants(&mut self, compute: bool, param: u32, values: &[u32]) -> std::ops::Range<usize> {
        let had = self.at(compute, param);
        let previous = (had.kind == Arg::Constants as u8).then_some(had.words.as_slice());
        let range = constant_span(previous, values);
        if range.is_empty() {
            return range;
        }
        had.kind = Arg::Constants as u8;
        let changed = &values[range.clone()];
        if had.words.len() == values.len() {
            had.words[range.clone()].copy_from_slice(changed);
        } else {
            had.words.clear();
            had.words.extend_from_slice(values);
        }
        range
    }

    /// Sets the constants `values`, the whole of root parameter `param`,
    /// unless the list has them there.
    ///
    /// # Safety
    /// An open list with the root signature of `param` set; `values` covers
    /// the parameter.
    unsafe fn constants(&mut self, list: &HostList, compute: bool, param: u32, values: &[u32]) {
        use crate::tablefill::{N, add};
        let range = self.update_constants(compute, param, values);
        if range.is_empty() {
            add(N::RootConstantsSame, 1);
            return;
        }
        let changed = &values[range.clone()];
        add(N::RootConstants, 1);
        let (l, count, offset) = (&list.list, changed.len() as u32, range.start as u32);
        // SAFETY: the caller covers the parameter. Words outside the span are
        // already set on this list for this signature and bind point.
        unsafe {
            if compute {
                l.SetComputeRoot32BitConstants(param, count, changed.as_ptr().cast(), offset);
            } else {
                l.SetGraphicsRoot32BitConstants(param, count, changed.as_ptr().cast(), offset);
            }
        }
    }
}

// D3D12 preserves untouched root constants. Keep one call even when
// unchanged words separate the first and last changed word.
fn constant_span(old: Option<&[u32]>, new: &[u32]) -> std::ops::Range<usize> {
    let Some(old) = old.filter(|v| v.len() == new.len()) else {
        return 0..new.len();
    };
    if old == new {
        return 0..0;
    }
    let first = old.iter().zip(new).position(|(a, b)| a != b).unwrap();
    let tail = old[first + 1..]
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    first..new.len() - tail
}

/// Whether the vertex range `[first, first + count)` fits a buffer of `size`
/// bytes at `stride` bytes per vertex. The sum is taken in u64: added in u32,
/// `first + count` wraps, and a wrapped range would hand the GPU a tiny
/// vertex span for a huge draw.
fn vertices_fit(first: u32, count: u32, stride: u64, size: u64) -> bool {
    let last = u64::from(first) + u64::from(count);
    match last.checked_mul(stride) {
        Some(len) => len <= size,
        None => false,
    }
}

#[cfg(test)]
mod vertices_fit_tests {
    use super::vertices_fit;

    /// The guard's `first + count` was added in u32: a near-max `first` plus
    /// a small `count` wraps to a small range, so the guard passed and the
    /// GPU was handed a tiny vertex span for a draw whose vertices are at the
    /// end of the buffer. The helper must add in u64 and refuse.
    #[test]
    fn rectangles_vertices_fit_refuses_wrapping_range() {
        // Pre-fix, `first + count` wraps to 0x10, `0x10 * 4 = 64 <= 4096`,
        // so the u32 sum passed the guard.
        let (first, count, stride, size) = (0xFFFF_FFF0u32, 0x20u32, 4u64, 4096u64);
        assert_eq!(
            u64::from(first.wrapping_add(count)) * stride,
            64,
            "the pre-fix wrapped product must fit the buffer"
        );
        assert!(
            !vertices_fit(first, count, stride, size),
            "a range that wraps in u32 must be refused, not drawn"
        );
        // A well-formed draw keeps passing: no behavior change in range.
        assert!(vertices_fit(100, 300, 16, 6400));
        // A product that overflows u64 is refused too.
        assert!(!vertices_fit(u32::MAX, u32::MAX, u64::MAX, u64::MAX));
    }
}
#[cfg(test)]
mod constant_span_tests {
    use super::{State, constant_span};

    #[test]
    fn root_changes_and_list_reset_invalidate_cached_words() {
        let mut state = State::default();
        let a = [1, 2, 3, 4];
        let b = [1, 9, 3, 4];
        // Stand in only for the D3D12 call. Use the real signature cache,
        // invalidation operations and range selection on both bind points.
        state.bind_root_if_changed(false, 1, || {});
        state.bind_root_if_changed(true, 1, || {});
        assert_eq!(state.sent.update_constants(false, 0, &a), 0..4);
        assert_eq!(state.sent.update_constants(false, 1, &a), 0..4);
        assert_eq!(state.sent.update_constants(true, 0, &a), 0..4);
        state.bind_root_if_changed(false, 1, || panic!("same signature rebound"));
        assert_eq!(state.sent.update_constants(false, 0, &b), 1..2);
        assert_eq!(state.sent.update_constants(false, 0, &b), 0..0);

        // An isolated word write invalidates just its parameter.
        state.sent.forget(false, 0);
        assert_eq!(state.sent.update_constants(false, 0, &b), 0..4);
        assert_eq!(state.sent.update_constants(false, 1, &a), 0..0);

        // A graphics signature change leaves the compute arguments intact.
        state.bind_root_if_changed(false, 2, || {});
        assert_eq!(state.sent.update_constants(false, 0, &a), 0..4);
        assert_eq!(state.sent.update_constants(false, 1, &a), 0..4);
        assert_eq!(state.sent.update_constants(true, 0, &b), 1..2);
        state.host_compute_lost();
        state.bind_root_if_changed(true, 1, || {});
        assert_eq!(state.sent.update_constants(true, 0, &b), 0..4);
        assert_eq!(state.sent.update_constants(false, 0, &a), 0..0);

        // Reset and reuse the same list, signatures and values.
        state.reset(std::ptr::null());
        state.bind_root_if_changed(false, 2, || {});
        state.bind_root_if_changed(true, 1, || {});
        assert_eq!(state.sent.update_constants(false, 0, &a), 0..4);
        assert_eq!(state.sent.update_constants(true, 0, &b), 0..4);
    }

    #[test]
    fn root_invalidation_and_constant_span() {
        let a = [1, 2, 3, 4, 5, 6];
        let b = [1, 7, 3, 8, 5, 6];
        assert_eq!(constant_span(None, &a), 0..6);
        assert_eq!(constant_span(Some(&a[..3]), &a), 0..6);
        assert_eq!(constant_span(Some(&a), &a), 0..0);
        assert_eq!(constant_span(Some(&a), &b), 1..4);
    }
    #[test]
    fn changing_constants_reconstruct_every_word() {
        let mut seed = 23u64;
        for len in 1..=64 {
            let mut old = vec![0; len];
            for i in 0..500 {
                let mut new = old.clone();
                for _ in 0..i % 9 {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                    new[(seed >> 32) as usize % len] = seed as u32;
                }
                let r = constant_span((i % 13 != 0).then_some(old.as_slice()), &new);
                if i % 13 == 0 {
                    assert_eq!(r, 0..len);
                }
                old[r.clone()].copy_from_slice(&new[r]);
                assert_eq!(old, new);
            }
        }
    }
}

macro_rules! once {
    ($($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!($($arg)*));
    }};
}

mod mesh;

/// The scratch (or vertex-range) size `rects * factor * stride`, refusing
/// overflow instead of wrapping: a wrapped size would hand the GPU a tiny
/// buffer for a huge draw.
fn rects_scratch_len(rects: u64, factor: u64, stride: u64) -> Option<u64> {
    rects.checked_mul(factor)?.checked_mul(stride)
}

/// Whether a list can be built from the list before it ([`State::stand`]):
/// the layout, read now, names the same entries in the same order (each
/// its index and class), and the list before holds a record for each. The
/// last is the list's own invariant, and a list that breaks it is built
/// whole: a build from it would read and write records it does not have.
fn names_the_same(entries: &[u32], before: &[u32], records: usize) -> bool {
    const SHAPE: u32 = crate::tablefill::INDEX | 3 << crate::tablefill::CLASS_SHIFT;
    entries.len() == before.len()
        && records == entries.len()
        && entries.iter().zip(before).all(|(e, old)| (e ^ old) & SHAPE == 0)
}

/// Whether the words of the list before, and the places of their entries,
/// are sized as a whole build sizes them for a table of `count` slots (a
/// word and a place for each slot, one of each for an empty table). A build
/// from the list before reads and writes both by an entry's index, so a
/// list whose sizes are others is built whole, as one short of records is.
fn sized_for(count: u32, words: usize, at: usize) -> bool {
    words == count.max(1) as usize && at == words
}

#[cfg(test)]
mod names_the_same_tests {
    use super::{OWED, names_the_same, sized_for};
    use crate::tablefill::{CBV, CLASS_SHIFT, SRV, UAV};

    fn entry(k: u32, class: u32) -> u32 {
        k | class << CLASS_SHIFT
    }

    #[test]
    fn the_same_entries_with_a_record_each_carry() {
        let now = [entry(0, SRV), entry(1, SRV), entry(4, UAV), entry(7, CBV)];
        // (The list before keeps its entries' other bits: they are not the shape.)
        let before =
            [entry(0, SRV) | OWED, entry(1, SRV), entry(4, UAV) | 1 << 30, entry(7, CBV)];
        assert!(names_the_same(&now, &before, 4));
        assert!(names_the_same(&[], &[], 0));
    }

    #[test]
    fn another_index_class_or_length_does_not_carry() {
        let now = [entry(0, SRV), entry(1, SRV)];
        assert!(!names_the_same(&now, &[entry(0, SRV), entry(2, SRV)], 2));
        assert!(!names_the_same(&now, &[entry(0, SRV), entry(1, UAV)], 2));
        assert!(!names_the_same(&now, &[entry(0, SRV)], 2));
    }

    /// Issue 3844: seven entries and seven before them, with six records,
    /// was built from the list before and wrote a seventh record.
    #[test]
    fn a_list_before_short_of_records_does_not_carry() {
        let now: Vec<u32> = (0..7).map(|k| entry(k, SRV)).collect();
        assert!(!names_the_same(&now, &now, 6));
        assert!(!names_the_same(&now, &now, 8));
        assert!(names_the_same(&now, &now, 7));
    }

    /// The words and the places are read and written by an entry's index
    /// in the same build: a list before whose sizes are not a whole build's
    /// for the table does not carry either.
    #[test]
    fn words_or_places_of_another_size_do_not_carry() {
        assert!(sized_for(7, 7, 7));
        assert!(sized_for(0, 1, 1));
        assert!(!sized_for(7, 6, 6));
        assert!(!sized_for(7, 8, 8));
        assert!(!sized_for(7, 7, 6));
        assert!(!sized_for(0, 0, 0));
    }
}

#[cfg(test)]
mod heap_bind_missing_tests {
    use super::heap_bind_missing;

    #[test]
    fn retry_off_never_drops_and_never_asks() {
        assert!(!heap_bind_missing(&[1, 2], false, |_| true, |_| panic!("not asked")));
    }

    #[test]
    fn retry_on_drops_only_for_an_eligible_missing_heap() {
        // Both present: bind proceeds.
        assert!(!heap_bind_missing(&[1, 2], true, |_| true, |_| true));
        // Zero slots are not heaps.
        assert!(!heap_bind_missing(&[0, 0], true, |_| true, |_| false));
        // An ineligible heap (never gets a host heap) does not drop the draw.
        assert!(!heap_bind_missing(&[1, 0], true, |_| false, |_| false));
        // Eligible and missing, in either slot: drop.
        assert!(heap_bind_missing(&[1, 0], true, |_| true, |_| false));
        assert!(heap_bind_missing(&[0, 2], true, |h| h == 2, |_| false));
        // One present, the other eligible and missing: drop.
        assert!(heap_bind_missing(&[1, 2], true, |_| true, |h| h == 1));
    }
}

/// Whether State::bind must drop this draw/dispatch before mutating any
/// host-heap state: with LARP_DESCRIPTOR_HEAP_RETRY on, a bound heap that
/// is eligible for a host heap but has none yet (a failed make resting, or
/// one in flight that returned none). Dropping here, before SetDescriptorHeaps
/// and before host_heaps is cached, means a later draw in the same list can
/// bind the heaps normally once a retry publishes one, instead of drawing
/// with no (or a subset of) descriptor heaps bound. Retry off: never, the
/// old partial bind stands.
fn heap_bind_missing(
    heaps: &[usize; 2],
    retry: bool,
    eligible: impl Fn(usize) -> bool,
    mut present: impl FnMut(usize) -> bool,
) -> bool {
    retry && heaps.iter().any(|&h| h != 0 && eligible(h) && !present(h))
}
fn set(roots: &mut Vec<Root>, slot: u32, root: Root) {
    let slot = slot as usize;
    if roots.len() <= slot {
        roots.resize(slot + 1, Root::None);
    }
    roots[slot] = root;
}

/// Minimum named slot count before [`State::heap_pass`] fans out to
/// [`HeapPassPool`].
const HEAP_PASS_MIN_PARALLEL: usize = 192;
/// Number of `slots` indices claimed per `fetch_add` by each thread.
const HEAP_PASS_CHUNK: usize = 32;

fn parse_parallel_heap_pass(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// `LARP_HEAP_PASS_PARALLEL` (default on; `0`, `off`, `false` or `no` turns it
/// off back to serial). Tequila v0.5.1 calls the same switch
/// `LARP_PARALLEL_HEAP_PASS`.
fn parallel_heap_pass() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_parallel_heap_pass(std::env::var("LARP_HEAP_PASS_PARALLEL").ok().as_deref());
        tracing::info!(
            on,
            "heap pass: persistent work-stealing pool, 32-slot chunks (LARP_HEAP_PASS_PARALLEL, default on; 0 disables)"
        );
        on
    })
}

fn parse_heap_pass_trace_us(value: Option<&str>) -> u64 {
    value
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .map_or(0, |ms| (ms * 1000.0) as u64)
}

/// `LARP_HEAP_PASS_TRACE_MS` (default 0 / off): logs `heap_pass slow` when a
/// [`State::heap_pass`] takes at least this many milliseconds.
fn heap_pass_trace_us() -> u64 {
    static US: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *US.get_or_init(|| parse_heap_pass_trace_us(std::env::var("LARP_HEAP_PASS_TRACE_MS").ok().as_deref()))
}

fn log_slow_heap_pass(elapsed_us: u64, slots: usize, why: [u64; 5], all: bool, parallel: bool) {
    let trace_us = heap_pass_trace_us();
    if trace_us > 0 && elapsed_us >= trace_us {
        tracing::info!(
            ms = format_args!("{:.2}", elapsed_us as f64 / 1000.0),
            slots,
            written = why[0],
            released = why[1],
            changed = why[2],
            all,
            parallel,
            "heap_pass slow"
        );
    }
}

fn heap_pass_worker_count() -> usize {
    let cpus = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get);
    (cpus / 3).clamp(3, 6)
}

#[derive(Clone, Copy)]
struct PoolJob {
    call: unsafe fn(*const ()),
    data: *const (),
    workers: usize,
}

// SAFETY: `HeapPassPool::map_chunks` builds `PoolJob` only from `F: Fn() + Sync`
// and waits until every active worker exits `call` (even on unwind) before
// returning and letting `data` go out of scope.
unsafe impl Send for PoolJob {}
unsafe impl Sync for PoolJob {}

struct DisjointMut<T>(*mut T);

impl<T> DisjointMut<T> {
    #[inline]
    fn ptr(&self) -> *mut T {
        self.0
    }
}

// SAFETY: `HeapPassPool::map_chunks` assigns disjoint `[start, end)` sub-ranges
// via `AtomicUsize::fetch_add` and joins all workers before releasing `&mut [T]`.
unsafe impl<T: Send> Send for DisjointMut<T> {}
unsafe impl<T: Send> Sync for DisjointMut<T> {}

struct PoolState {
    epoch: u64,
    job: Option<PoolJob>,
    active_workers: usize,
    panicked: Option<Box<dyn std::any::Any + Send + 'static>>,
    #[cfg(test)]
    stop: bool,
}

/// Persistent work-stealing thread pool used by the parallel heap pass.
struct HeapPassPool {
    /// Serializes concurrent callers so at most one job occupies `state`.
    /// Lock order: `HEAP_PICKS` -> `dispatch` -> `state`.
    dispatch: std::sync::Mutex<()>,
    state: std::sync::Mutex<PoolState>,
    work_cv: std::sync::Condvar,
    done_cv: std::sync::Condvar,
    workers: std::sync::atomic::AtomicUsize,
}

impl HeapPassPool {
    fn new(requested: usize) -> std::sync::Arc<Self> {
        let pool = std::sync::Arc::new(Self {
            dispatch: std::sync::Mutex::new(()),
            state: std::sync::Mutex::new(PoolState {
                epoch: 0,
                job: None,
                active_workers: 0,
                panicked: None,
                #[cfg(test)]
                stop: false,
            }),
            work_cv: std::sync::Condvar::new(),
            done_cv: std::sync::Condvar::new(),
            workers: std::sync::atomic::AtomicUsize::new(0),
        });
        let mut spawned = 0usize;
        for id in 0..requested {
            let shared = std::sync::Arc::clone(&pool);
            let built = std::thread::Builder::new()
                .name(format!("larp-heap-pass-{spawned}"))
                .spawn(move || shared.worker_loop(spawned));
            if built.is_ok() {
                spawned += 1;
            } else {
                tracing::warn!(worker = id, "heap_pass: failed to spawn worker thread");
            }
        }
        pool.workers.store(spawned, Ordering::Release);
        pool
    }

    fn worker_loop(&self, worker_id: usize) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                GetCurrentThread, SetThreadInformation, SetThreadPriority, ThreadPowerThrottling,
                THREAD_POWER_THROTTLING_CURRENT_VERSION, THREAD_POWER_THROTTLING_EXECUTION_SPEED,
                THREAD_POWER_THROTTLING_STATE, THREAD_PRIORITY_ABOVE_NORMAL,
            };
            // Keep parallel heap-pass workers off EcoQoS and above normal so a
            // preempted worker never stalls the owner and every closing list.
            // SAFETY: plain calls on our own thread; the struct outlives the call.
            unsafe {
                let thread = GetCurrentThread();
                let _ = SetThreadPriority(thread, THREAD_PRIORITY_ABOVE_NORMAL);
                let mut throttle = THREAD_POWER_THROTTLING_STATE {
                    Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
                    ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
                    StateMask: 0,
                };
                let _ = SetThreadInformation(
                    thread,
                    ThreadPowerThrottling,
                    std::ptr::addr_of_mut!(throttle).cast(),
                    std::mem::size_of::<THREAD_POWER_THROTTLING_STATE>() as u32,
                );
            }
        }
        let mut seen_epoch = 0u64;
        loop {
            let (epoch, job) = {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    #[cfg(test)]
                    if state.stop {
                        return;
                    }
                    if state.epoch != seen_epoch && state.job.is_some() {
                        break;
                    }
                    state = self.work_cv.wait(state).unwrap_or_else(|e| e.into_inner());
                }
                let job = state.job.expect("checked Some above");
                (state.epoch, job)
            };
            seen_epoch = epoch;
            if worker_id >= job.workers {
                continue;
            }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // SAFETY: `job.data` remains valid until `active_workers` reaches 0
                // and `WaitGuard::drop` clears `state.job`.
                unsafe { (job.call)(job.data) };
            }));
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(payload) = result
                && state.panicked.is_none()
            {
                state.panicked = Some(payload);
            }
            state.active_workers -= 1;
            if state.active_workers == 0 {
                self.done_cv.notify_one();
            }
        }
    }

    /// Runs `work(idx, &mut ctx)` for every `idx` in `0..len` across the owner
    /// thread and up to `self.workers` pool workers, stealing chunks of
    /// `chunk_size` via `AtomicUsize::fetch_add` and writing each result into
    /// its disjoint slot `out[idx]`. Returns `true` when at least one worker
    /// participated.
    fn map_chunks<T: Send, G>(
        &self,
        len: usize,
        chunk_size: usize,
        out: &mut [T],
        init: impl Fn() -> G + Sync,
        work: impl Fn(usize, &mut G) -> T + Sync,
    ) -> bool {
        assert!(len <= out.len());
        assert!(chunk_size > 0);
        if len == 0 {
            return false;
        }
        let workers = self.workers.load(Ordering::Acquire);
        let chunks = len.div_ceil(chunk_size);
        let use_workers = workers.min(chunks.saturating_sub(1));
        if use_workers == 0 {
            let mut ctx = init();
            for (i, dst) in out[..len].iter_mut().enumerate() {
                *dst = work(i, &mut ctx);
            }
            return false;
        }
        let _dispatch = self.dispatch.lock().unwrap_or_else(|e| e.into_inner());
        let next = std::sync::atomic::AtomicUsize::new(0);
        let base = DisjointMut(out.as_mut_ptr());
        let run_thread = || {
            let mut ctx = init();
            loop {
                let start = next.fetch_add(chunk_size, Ordering::Relaxed);
                if start >= len {
                    break;
                }
                let end = (start + chunk_size).min(len);
                // SAFETY: `fetch_add` assigns strictly disjoint `[start, end)`
                // ranges inside `0..len <= out.len()`, and `out` is not touched
                // again directly until `WaitGuard` observes `active_workers == 0`.
                let slice = unsafe { std::slice::from_raw_parts_mut(base.ptr().add(start), end - start) };
                for (offset, dst) in slice.iter_mut().enumerate() {
                    *dst = work(start + offset, &mut ctx);
                }
            }
        };
        fn make_job<F: Fn() + Sync>(f: &F, workers: usize) -> PoolJob {
            unsafe fn call<F: Fn() + Sync>(data: *const ()) {
                // SAFETY: `WaitGuard` guarantees `data` stays alive until every
                // active worker finishes executing `call`.
                unsafe { (&*data.cast::<F>())() };
            }
            PoolJob { call: call::<F>, data: std::ptr::from_ref(f).cast::<()>(), workers }
        }
        struct WaitGuard<'a>(&'a HeapPassPool);
        impl Drop for WaitGuard<'_> {
            fn drop(&mut self) {
                let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
                while state.active_workers > 0 {
                    state = self.0.done_cv.wait(state).unwrap_or_else(|e| e.into_inner());
                }
                state.job = None;
            }
        }
        let run_ref = &run_thread;
        let guard = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.panicked = None;
            state.active_workers = use_workers;
            state.job = Some(make_job(run_ref, use_workers));
            state.epoch = state.epoch.wrapping_add(1);
            self.work_cv.notify_all();
            WaitGuard(self)
        };
        let owner_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run_ref));
        drop(guard);
        let worker_panic = self.state.lock().unwrap_or_else(|e| e.into_inner()).panicked.take();
        if let Err(payload) = owner_result {
            std::panic::resume_unwind(payload);
        }
        if let Some(payload) = worker_panic {
            std::panic::resume_unwind(payload);
        }
        true
    }

    #[cfg(test)]
    fn shutdown(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.stop = true;
        self.work_cv.notify_all();
    }
}

fn heap_pass_pool() -> &'static HeapPassPool {
    static POOL: std::sync::OnceLock<std::sync::Arc<HeapPassPool>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| HeapPassPool::new(heap_pass_worker_count())).as_ref()
}

fn resolve_heap_slot(
    host: &crate::descriptor::host::HostHeap,
    buffers: Option<&crate::descriptor::host::BufferPass<'_>>,
    picked_path: bool,
    index: u32,
    handle: Option<u64>,
) -> ResolvedSlot<crate::shadow::Shadow> {
    if host.buffer_slot_held(index) {
        return ResolvedSlot::Held;
    }
    if picked_path {
        let (view, installed) = match (buffers, handle) {
            (Some(buffers), Some(h)) => buffers.pick_buffer(index, h),
            _ => (None, crate::descriptor::host::BufferPick::default()),
        };
        if installed.held {
            // A free raced the pre-check. Returning the slot names it again.
            return ResolvedSlot::Held;
        }
        if view.is_none() {
            return ResolvedSlot::Resolved { pick: None, retry: false };
        }
        let (pick, retry) = Picks::resolved(host, index, installed);
        return ResolvedSlot::Resolved { pick, retry };
    }
    let (view, watched) = match handle {
        Some(handle) => host.mirror_for_heap_pass_watched(index, handle),
        None => (None, None),
    };
    // (Freed and held since the look above: the making left it.)
    if view.is_none() && host.buffer_slot_held(index) {
        return ResolvedSlot::Held;
    }
    let pick = match (&view, handle) {
        (Some(view), Some(handle)) => {
            // The copy the slot shows (`buffer_copy`), not the one
            // the view's range alone would find.
            let resolved = watched.or_else(|| {
                crate::descriptor::host::buffer_copy_watched(view).map(|(found, watch)| {
                    let copy = found.map(|((shadow, address, len), _)| (shadow.shared(), address, len));
                    (copy, watch)
                })
            });
            resolved.map(|(copy, watch)| {
                let copy = copy.map(|(shadow, address, len)| {
                    #[cfg(feature = "diagnostics")]
                    if host.shows(index, &shadow.buffer) == Some(false) {
                        HEAP_VIEWS_ELSEWHERE.fetch_add(1, Ordering::Relaxed);
                    }
                    #[cfg(not(feature = "diagnostics"))]
                    let _ = (host, index);
                    (shadow, address, address + len)
                });
                Picked { window: false, copy, watch, entry: crate::descriptor::entry_at(handle) }
            })
        }
        _ => None,
    };
    ResolvedSlot::Resolved { pick, retry: false }
}

impl State {
    fn bind_root_if_changed(&mut self, compute: bool, root: usize, set: impl FnOnce()) {
        if self.host_roots[usize::from(compute)] != root {
            set();
            self.host_roots[usize::from(compute)] = root;
            self.sent.begin(compute);
        }
    }

    pub(crate) fn reset(&mut self, pipeline: This) {
        self.clear();
        self.pipeline = pipeline as usize;
    }

    /// What dropping it and taking `State::default()` did, keeping the
    /// containers' capacity (`crate::host::Reuse`): the dynamic slots given
    /// back first, as [`Drop`] does, then each field in the order of its
    /// declaration, the order they were dropped in (what the slots showed,
    /// `held`, the state's place in the order of lists and the root slots'
    /// copies, goes after the slots).
    pub(crate) fn clear(&mut self) {
        use crate::host::Reuse;
        let State {
            pipeline,
            raw_binding,
            heaps,
            graphics,
            compute,
            vertex,
            index,
            targets,
            depth,
            targets_key,
            depth_state,
            targets_noted,
            topology,
            topology_set,
            target_handles,
            depth_handle,
            targets_set,
            target_views,
            depth_view,
            viewports,
            scissors,
            blend,
            stencil,
            depth_bounds,
            quad_mask,
            quad_classed,
            quad_bits,
            quad_hidden,
            #[cfg(feature = "diagnostics")]
            quad_unused,
            #[cfg(feature = "diagnostics")]
            views,
            host_pipeline,
            host_roots,
            sent: _,
            host_heaps,
            heap_tables,
            dynamic,
            held,
            live,
            seen,
            root_uav_slots,
            table_slots,
            persistent,
            persistent_fast,
            built_pool,
            lent,
            singles,
            list_views,
            last_list_view,
            byte_views,
            tables_gone,
            upload_blocks,
            part,
            scratch,
            memo,
            input_vertex,
            input_index,
            input_copies,
            ia_mirror,
            fixed,
        } = self;
        fixed.forget();
        for &(heap, first, n) in dynamic.iter() {
            crate::descriptor::release_dynamic(heap, first, n);
        }
        *pipeline = 0;
        *raw_binding = None;
        *heaps = [0; 2];
        graphics.reuse();
        compute.reuse();
        *vertex = [VertexView::default(); 32];
        *index = IndexView::default();
        targets.reuse();
        *depth = 0;
        *targets_key = 0;
        *depth_state = 0;
        *targets_noted = None;
        *topology = 0;
        *topology_set = false;
        target_handles.reuse();
        *depth_handle = 0;
        *targets_set = false;
        target_views.reuse();
        *depth_view = None;
        viewports.reuse();
        scissors.reuse();
        *blend = None;
        *stencil = None;
        *depth_bounds = None;
        *quad_mask = None;
        *quad_classed = None;
        *quad_bits = 0;
        *quad_hidden = false;
        #[cfg(feature = "diagnostics")]
        {
            *quad_unused = false;
        }
        #[cfg(feature = "diagnostics")]
        views.reuse();
        *host_pipeline = 0;
        *host_roots = [0; 2];
        *host_heaps = [0; 2];
        *heap_tables = [(0, [0; 2], 0); 2];
        dynamic.reuse();
        held.reuse();
        live.end();
        seen.clear();
        looked::clear();
        root_uav_slots.reuse();
        // (Kept with bounded vectors' room: a list reset forgets them.)
        table_slots.iter_mut().flatten().for_each(SlotTable::forget);
        // GIMZZY idle backstop: a recycled allocation no list has used for
        // [`IDLE_RESETS`] resets is freed (the pool itself is capped, but the
        // idle free keeps a long-idle state from holding its boxes for the run).
        for b in built_pool.iter_mut() {
            b.idle = b.idle.saturating_add(1);
        }
        built_pool.retain(|b| b.idle < IDLE_RESETS);
        for mut b in persistent.drain().map(|(_, b)| b).chain(persistent_fast.iter_mut().filter_map(Option::take)) {
            b.reuse();
            if built_pool.len() < BUILT_POOL_MOST {
                built_pool.push(b);
            }
        }
        persistent.reuse();
        if let Some(b) = lent.as_mut() {
            b.reuse();
        }
        singles.0 = 0;
        singles.1.reuse();
        list_views.reuse();
        *last_list_view = (0, 0, 0);
        byte_views.reuse();
        *tables_gone = false;
        upload_blocks.reuse();
        *part = 0;
        scratch.clear();
        memo.clear();
        *input_vertex = None;
        *input_index = None;
        ia_mirror.forget();
        input_copies.reuse();
    }

    /// The list handed `[at, at + len)` out to the title (`list.rs`,
    /// `allocate_upload`).
    pub(crate) fn upload_block(&mut self, at: u64, len: u64) {
        if len > 0 {
            self.upload_blocks.push(UploadBlock { start: at, len, copy: None });
        }
    }

    /// Whether `address` lies in a block the list handed out.
    fn in_upload_block(&self, address: u64) -> bool {
        self.upload_blocks.iter().any(|b| b.start <= address && address - b.start < b.len)
    }

    /// For a root view at `address` inside a block the list handed out:
    /// the buffer of `list`'s upload memory that holds the block's bytes,
    /// the offset of `address` there, its host GPU address and the bytes
    /// of the block from there on. The bytes are filled when the list is
    /// submitted, once per block and host list.
    fn upload_view(&mut self, list: &HostList, address: u64) -> Option<(ID3D12Resource, u64, u64, u64)> {
        let block = self.upload_blocks.iter_mut().find(|b| b.start <= address && address - b.start < b.len)?;
        if block.copy.is_none() {
            let (buffer, offset, gpu, to) = list.scratch_view(block.len)?;
            list.defer_fill(to, block.start as *const u8, block.len as usize, crate::host::StepFrom::FillUpload);
            block.copy = Some((buffer.to_owned(), offset, gpu));
        }
        let (buffer, offset, gpu) = block.copy.as_ref()?;
        let into = address - block.start;
        #[cfg(feature = "diagnostics")]
        {
            UPLOAD_VIEWS[0].fetch_add(1, Ordering::Relaxed);
            UPLOAD_VIEWS[1].fetch_add(block.len - into, Ordering::Relaxed);
        }
        Some((buffer.clone(), offset + into, gpu + into, block.len - into))
    }

    /// The title's topology; console-only ones become host lists (see
    /// [`crate::primitive`]).
    pub(crate) fn set_topology(&mut self, list: &HostList, topology: u32) {
        self.topology = topology;
        self.topology_set = true;
        let host = match topology {
            RECTANGLES => 4,
            TRIANGLE_FAN | LINE_LOOP | QUADS | QUAD_STRIP => {
                once!(topology, "topology: a console topology is drawn as a triangle list");
                4
            }
            t => t,
        };
        // Sent unless the host list has it (`LARP_FF_DEDUP`).
        self.fixed.topology(list, host as i32);
    }

    pub(crate) fn set_pipeline(&mut self, pipeline: This) {
        self.pipeline = pipeline as usize;
        // A pipeline set puts its own sample mask back on the four pixels of
        // the quad.
        #[cfg(feature = "diagnostics")]
        if std::mem::take(&mut self.quad_unused) {
            quad_count(QuadN::ResetUnused, 1);
        }
        self.quad_mask = None;
        self.quad_classed = None;
    }

    /// The title's quad sample mask (slot 142, vt+0x470): sixteen bits of
    /// sample enables for each pixel of a 2 x 2 quad, from the low bits up the
    /// pixels at (x even, y even), (x odd, y even), (x even, y odd) and (x odd,
    /// y odd) of the window. In place of the pipeline's sample mask until the
    /// next pipeline set. (The order of the four is inferred from the
    /// hardware's layout of these masks, not read in code.)
    pub(crate) fn set_quad_mask(&mut self, mask: u64) {
        self.quad_mask = Some(mask);
        self.quad_classed = None;
        #[cfg(feature = "diagnostics")]
        {
            quad_count(QuadN::Set, 1);
            if mask != u64::MAX {
                quad_count(QuadN::SetOther, 1);
                self.quad_unused = true;
            }
            quad_value_seen(mask);
        }
    }

    /// What the quad sample mask does to a draw with `p`.
    fn quad_class(&mut self, p: &HostPipeline) -> Quad {
        let Some(mask) = self.quad_mask else {
            return Quad::Whole;
        };
        // The mask and the pipeline's samples and sample mask say it all: kept
        // until the title sets either.
        let key = std::ptr::from_ref(p) as usize;
        if let Some((k, class)) = self.quad_classed
            && k == key
        {
            return class;
        }
        let class = Self::quad_class_of(mask, p);
        self.quad_classed = Some((key, class));
        class
    }

    fn quad_class_of(mask: u64, p: &HostPipeline) -> Quad {
        // Only the target's samples count: bit 0 alone for one sample.
        let all = if p.samples >= 16 { 0xffff } else { (1u32 << p.samples) - 1 };
        let fields = [0, 1, 2, 3].map(|i| (mask >> (16 * i)) as u32 & all);
        if fields.iter().all(|&f| f == p.sample_mask & all) {
            return Quad::Whole;
        }
        let pixels = fields.iter().enumerate().fold(0, |b, (i, &f)| b | u32::from(f != 0) << i);
        Quad::Pixels(pixels, fields.iter().any(|&f| f != 0 && f != all))
    }

    /// A draw with the bound pipeline whose quad sample mask enables no pixel
    /// and whose first stage stores nothing, or ([`quad_faint_skip`]) enables
    /// at most one pixel while its mask variant is not made yet and stores
    /// nothing: it is not recorded (no pixel of it exists, and its vertices
    /// leave nothing behind).
    fn masked_out(&mut self) -> bool {
        if self.quad_mask.is_none() {
            return false;
        }
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            return false;
        };
        let out = match self.quad_class(p) {
            Quad::Pixels(pixels, _) if pixels.count_ones() <= 1 => {
                let stores = p.stages.first().is_some_and(|s| s.translated().stores || s.translated().stores_images);
                let made = Self::quad_variant_made(self.pipeline as This, p);
                faint_quad_skip(pixels, stores, made, quad_faint_hide())
            }
            _ => false,
        };
        #[cfg(feature = "diagnostics")]
        if out {
            quad_count(QuadN::Skipped, 1);
            self.quad_used();
        }
        out
    }

    /// Whether the quad mask variant for `p` is already made (same geometry
    /// stage and mesh kind as the draw was checked for).
    fn quad_variant_made(this: This, p: &HostPipeline) -> bool {
        crate::pipeline::quad_pipeline(this).is_some_and(|v| v.rects == p.rects && v.mesh == p.mesh)
    }

    /// The host pipeline a draw with `p`, the bound pipeline's, runs with:
    /// its quad mask variant (`crate::pipeline::quad_pipeline`) when the quad
    /// sample mask leaves out pixels of the quad, with their bits for its
    /// pixel stage; `p` itself otherwise, and while the variant is being made
    /// or when it cannot be (drawn whole, as without the mask).
    fn quad_pipeline<'p>(&mut self, p: &'p HostPipeline) -> &'p HostPipeline {
        #[cfg(feature = "diagnostics")]
        if self.quad_mask.is_some() {
            self.quad_used();
        }
        let Quad::Pixels(pixels, _partial) = self.quad_class(p) else {
            return p;
        };
        #[cfg(feature = "diagnostics")]
        {
            quad_count(QuadN::Pixels0 as usize + pixels.count_ones() as usize, 1);
            if _partial {
                quad_count(QuadN::Partial, 1);
            }
        }
        match crate::pipeline::quad_pipeline(self.pipeline as This) {
            // (the same geometry stage, or none, as the draw was checked for)
            Some(v) if v.rects == p.rects && v.mesh == p.mesh => {
                #[cfg(feature = "diagnostics")]
                quad_count(QuadN::Variant, 1);
                self.quad_bits = pixels;
                v
            }
            _ => {
                #[cfg(feature = "diagnostics")]
                quad_count(QuadN::Whole, 1);
                p
            }
        }
    }

    /// [`Self::quad_pipeline`], and whether the draw must draw no pixel:
    /// its quad mask enables at most one pixel and it falls back to the base
    /// pipeline (so its fade variant is not made yet; its vertex stage still
    /// runs and stores, with empty scissors). From Tequila 0.4.2 (e39ba54 /
    /// e3a51c1), GPL-3.0-or-later.
    fn quad_pipeline_hiding<'p>(&mut self, p: &'p HostPipeline) -> (&'p HostPipeline, bool) {
        let faint = quad_faint_hide() && matches!(self.quad_class(p), Quad::Pixels(bits, _) if bits.count_ones() <= 1);
        let made = faint && Self::quad_variant_made(self.pipeline as This, p);
        let chosen = self.quad_pipeline(p);
        (chosen, faint_quad_hidden(faint, made) && std::ptr::eq(chosen, p))
    }

    /// Puts the title's scissors back on `list` after a draw hidden with
    /// empty scissors ([`State::quad_hidden`]).
    fn restore_quad_scissors(&mut self, list: &HostList) {
        if std::mem::take(&mut self.quad_hidden) {
            let rects = std::mem::take(&mut self.scissors);
            self.fixed.scissors(list, &rects);
            self.scissors = rects;
        }
    }

    /// Diagnostics: a draw used the quad sample mask set last.
    #[cfg(feature = "diagnostics")]
    fn quad_used(&mut self) {
        if std::mem::take(&mut self.quad_unused) {
            quad_count(QuadN::UsedSets, 1);
        }
    }

    pub(crate) fn set_heaps(&mut self, heaps: &[This]) {
        self.heaps = [0; 2];
        self.heap_tables = Default::default();
        for &h in heaps {
            if !h.is_null() {
                let samplers = crate::descriptor::heap(h).samplers();
                self.heaps[usize::from(samplers)] = h as usize;
            }
        }
    }

    fn roots(&mut self, compute: bool) -> &mut Vec<Root> {
        if compute {
            &mut self.compute
        } else {
            &mut self.graphics
        }
    }

    /// The title binds the view table at `handle` at root parameter `slot`:
    /// the slot takes what describes it (`crate::tablefill`). A table the
    /// thread has just filled is a new table with that fill's layout,
    /// whatever the slot had. With no fill before it, the address the slot
    /// had last is the table it had (the title binds a table again with no
    /// fill only within the list it filled it in) and nothing changes;
    /// another address is a persistent table's or nothing described it,
    /// and a slot nothing described asks again at its next bind (the
    /// persistent tables are read once the title has made them).
    pub(crate) fn set_table(&mut self, compute: bool, slot: u32, handle: u64) {
        let slots = &mut self.table_slots[usize::from(compute)];
        let s = slot as usize;
        if slots.len() <= s {
            slots.resize_with(s + 1, SlotTable::default);
        }
        let at = &mut slots[s];
        if let Some(layout) = crate::tablefill::noted(handle) {
            // (Whether the list of the fill before stands: a build from it.)
            at.built.prior = at.built.made;
            (at.table, at.described, at.built.made) = (handle, Described::Transient(layout), false);
        } else if at.table != handle || at.described == Described::None {
            (at.table, at.described, at.built.made) = (handle, crate::tablefill::unfilled(handle), false);
        }
        set(self.roots(compute), slot, Root::Table(handle));
    }

    pub(crate) fn set_view(&mut self, compute: bool, slot: u32, address: u64, size: u64) {
        set(self.roots(compute), slot, Root::View(address, size));
    }

    pub(crate) fn set_constants(&mut self, compute: bool, slot: u32, values: &[u32], offset: u32) {
        let roots = self.roots(compute);
        let s = slot as usize;
        if !matches!(roots.get(s), Some(Root::Constants(_))) {
            set(roots, slot, Root::Constants(ConstWords::default()));
        }
        if let Root::Constants(c) = &mut roots[s] {
            let end = offset as usize + values.len();
            if c.len() < end {
                c.resize(end, 0);
            }
            c[offset as usize..end].copy_from_slice(values);
        }
    }

    pub(crate) fn set_vertex_buffers(&mut self, start: u32, views: &[VertexView]) {
        let changed = set_vertex_slots(&mut self.vertex, start as usize, views);
        if changed || !crate::perf_flags::vodka_vbib_dedup() {
            self.input_vertex = None;
        }
    }

    pub(crate) fn clear_vertex_buffers(&mut self, start: u32, count: u32) {
        let mut changed = false;
        let zero = VertexView::default();
        for slot in self.vertex.iter_mut().skip(start as usize).take(count as usize) {
            changed |= *slot != zero;
            *slot = zero;
        }
        if changed || !crate::perf_flags::vodka_vbib_dedup() {
            self.input_vertex = None;
        }
    }

    pub(crate) fn set_index_buffer(&mut self, view: Option<&IndexView>) {
        let next = view.copied().unwrap_or_default();
        // `LARP_VODKA_VBIB_DEDUP`: the same view again leaves the recording
        // as it stands (its key still moves when what it rests on moves).
        if self.index != next || !crate::perf_flags::vodka_vbib_dedup() {
            self.input_index = None;
        }
        self.index = next;
    }

    /// Render targets and depth, set on the host list at once.
    pub(crate) fn set_targets(&mut self, list: &HostList, handles: &[u64], depth: u64) {
        if crate::host::host().is_none() {
            return;
        }
        self.target_handles.clear();
        self.target_handles.extend_from_slice(handles);
        self.depth_handle = depth;
        self.targets_set = true;
        self.target_views.clear();
        for &h in handles {
            match crate::descriptor::rtv_record(h) {
                Some(record) => self.target_views.push(record),
                None => once!(
                    handle = format_args!("{h:#x}"),
                    "render target: no recorded view"
                ),
            }
        }
        self.depth_view = crate::descriptor::dsv_record(depth);
        if self.depth_view.is_some_and(|record| crate::resource::depth_and_unordered(record.resource)) {
            crate::resource::DEPTH_UNORDERED[1].fetch_add(1, Ordering::Relaxed);
        }
        self.targets_viewed(list);
    }

    /// The targets the title set last, set on `list`: host views of the
    /// views its handles named then.
    fn targets_viewed(&mut self, list: &HostList) {
        let Some(host) = crate::host::host() else {
            return;
        };
        #[cfg(feature = "diagnostics")]
        CELLS_READ.with(|c| c.set((0, 0, 0)));
        self.targets_noted = None;
        self.targets.clear();
        let mut rtvs = std::mem::take(&mut self.scratch.rtvs);
        rtvs.clear();
        // DLSS Ray Reconstruction's G-buffer (`crate::gbuffer`): the colour
        // formats with depth's (0: none) and the title's targets by slot.
        let watch_gbuffer = crate::gbuffer::watching();
        let mut gbuffer = ([0u32; 9], [0usize; 8]);
        for record in &self.target_views {
            let Some(texture) = crate::resource::host_resource(record.resource) else {
                // A typed null view (or a target without a host copy) still
                // takes its slot: left out, the next live target would move
                // into it and the pixel shader's outputs reach the wrong
                // targets.
                // shortcut: a view without a description or a format has no
                // null view to stand for it and is left out, as before.
                let null = record
                    .desc()
                    .filter(|d| d.Format.0 != 0 && d.ViewDimension.0 != 0);
                if let Some(desc) = null {
                    rtvs.push(host.rtv(rtvs.len() as u32, None, Some(&desc)));
                }
                continue;
            };
            self.targets.push(record.resource as usize);
            #[cfg(feature = "diagnostics")]
            crate::capture::note_target(record.resource);
            if watch_gbuffer && let Some(slot) = gbuffer.0.get_mut(rtvs.len()) {
                *slot = record.desc().map(|d| d.Format).filter(|f| f.0 != 0).unwrap_or_else(|| {
                    // SAFETY: a live texture.
                    unsafe { texture.GetDesc() }.Format
                }).0 as u32;
                gbuffer.1[rtvs.len()] = record.resource as usize;
            }
            rtvs.push(host.rtv(rtvs.len() as u32, Some(texture), record.desc().as_ref()));
        }
        self.depth = 0;
        self.depth_state = DEPTH_WRITE;
        let dsv = self.depth_view.and_then(|record| {
            let texture = crate::resource::host_resource(record.resource)?;
            self.depth = record.resource as usize;
            self.depth_state = depth_state(texture, record.depth_desc().as_ref());
            #[cfg(feature = "diagnostics")]
            crate::capture::note_target(record.resource);
            Some(host.dsv(texture, record.depth_desc().as_ref()))
        });
        if watch_gbuffer {
            gbuffer.0[8] = u32::from(self.depth != 0);
            crate::gbuffer::targets_bound_with_depth(&gbuffer.0, &gbuffer.1, self.depth);
        }
        self.targets_key = self.targets.iter().fold(self.depth as u64, |key, &t| key.rotate_left(17) ^ t as u64) << 2 | 2;
        // SAFETY: an open list; the views were just made.
        unsafe {
            list.list.OMSetRenderTargets(
                rtvs.len() as u32,
                (!rtvs.is_empty()).then_some(rtvs.as_ptr()),
                false,
                dsv.as_ref().map(std::ptr::from_ref),
            )
        };
        self.scratch.rtvs = rtvs;
    }

    /// The bound targets for a zone's name (`crate::cardzones`): the size
    /// of the first one's texture (the depth texture's with none), and how
    /// many there are.
    fn targets_name(&self) -> std::borrow::Cow<'static, str> {
        let first = self.targets.first().copied().or((self.depth != 0).then_some(self.depth));
        let Some(texture) = first.and_then(|t| crate::resource::host_resource(t as crate::object::This)) else {
            return "draws, no target".into();
        };
        // SAFETY: a live host texture.
        let desc = unsafe { texture.GetDesc() };
        let depth = if self.depth != 0 { " and depth" } else { "" };
        match self.targets.len() {
            0 => format!("draws {}x{}, depth only", desc.Width, desc.Height).into(),
            1 => format!("draws {}x{}, 1 target{depth}", desc.Width, desc.Height).into(),
            n => format!("draws {}x{}, {n} targets{depth}", desc.Width, desc.Height).into(),
        }
    }

    /// Viewports, scissors, the blend factor and the stencil reference: set
    /// on the host list at once, and kept for [`State::replay`].
    pub(crate) fn set_viewports(&mut self, list: &HostList, viewports: &[D3D12_VIEWPORT]) {
        self.viewports.clear();
        self.viewports.extend_from_slice(viewports);
        // Sent unless the host list has them (`LARP_FF_DEDUP`); the same below.
        self.fixed.viewports(list, viewports);
    }

    pub(crate) fn set_scissors(&mut self, list: &HostList, rects: &[RECT]) {
        self.quad_hidden = false;
        self.scissors.clear();
        self.scissors.extend_from_slice(rects);
        self.fixed.scissors(list, rects);
    }

    pub(crate) fn set_blend_factor(&mut self, list: &HostList, factor: Option<&[f32; 4]>) {
        self.blend = factor.copied();
        self.fixed.blend(list, factor);
    }

    pub(crate) fn set_stencil_ref(&mut self, list: &HostList, reference: u32) {
        self.stencil = Some(reference);
        self.fixed.stencil(list, reference);
    }

    pub(crate) fn set_depth_bounds(&mut self, list: &HostList, min: f32, max: f32) {
        self.depth_bounds = Some([min, max]);
        self.fixed.depth_bounds(list, min, max);
    }

    /// Work of the layer's recorded on the host list set its own compute root signature and
    /// pipeline (`crate::rt`): the next dispatch sets the title's again.
    pub(crate) fn host_compute_lost(&mut self) {
        self.host_pipeline = 0;
        self.host_roots[1] = 0;
    }

    /// `list` is a new host list that continues the title's list (it was
    /// cut at a wait for a memory value, `crate::list::cut`): a new host
    /// list has nothing set, so what the title set so far is set again.
    /// The pipeline, the root signatures and the heaps are set by the next
    /// draw or dispatch (`bind`, which is told here that the host list has
    /// none); root arguments, vertex and index buffers are set by every
    /// draw anyway. The dynamic descriptor slots and the lists that name
    /// them stay: the parts before the cut have not run yet, and they are
    /// given back when the title's list has run or is reset.
    pub(crate) fn replay(&mut self, list: &HostList) {
        crate::cardzones::own(list, crate::cardzones::START);
        self.part += 1;
        for block in &mut self.upload_blocks {
            block.copy = None;
        }
        self.set_again(list);
    }

    /// Something not of ours recorded into `list` and left it in a state of
    /// its own (NGX, `crate::dlss`): as for a new list ([`Self::replay`]),
    /// the next draw or dispatch sets the heaps, root signatures and
    /// pipeline, and the fixed-function state the title set is set again.
    pub(crate) fn after_foreign(&mut self, list: &HostList) {
        self.set_again(list);
    }

    /// After a draw recorded into `list`: where it was one of the title's
    /// final composites, larp's picture pass on its first target
    /// (`crate::postfx`), before the title draws anything more there.
    fn after_composite(&mut self, list: &HostList) {
        if !crate::postfx::on() {
            return;
        }
        let composite = crate::pipeline::host_pipeline(self.pipeline as This)
            .is_some_and(|p| p.stages.iter().any(|s| s.shader.composite));
        let Some(record) = self.target_views.first().copied().filter(|_| composite) else { return };
        let Some(target) = crate::resource::host_resource(record.resource) else { return };
        if crate::postfx::record(list, target, record.desc()) {
            self.after_foreign(list);
        }
    }

    /// The host list has none of the state the title set: the pipeline, root
    /// signatures and heaps are set by the next bind, the rest here.
    fn set_again(&mut self, list: &HostList) {
        // The host list has none of what was sent before.
        self.fixed.forget();
        self.quad_hidden = false;
        self.host_pipeline = 0;
        self.host_roots = [0; 2];
        self.host_heaps = [0; 2];
        self.input_vertex = None;
        self.input_index = None;
        self.ia_mirror.forget();
        // A compute-type host list (`LARP_ASYNC_COMPUTE=1`) takes none of
        // the graphics fixed-function state below: an OMSetRenderTargets,
        // IASet*, RSSet* or OMSet* call on it makes its Close fail. It
        // never draws, so nothing needs that state on it.
        if list.compute {
            return;
        }
        if self.topology_set {
            self.set_topology(list, self.topology);
        }
        if self.targets_set {
            self.targets_viewed(list);
        } else {
            // The title set none: none of ours stays set (the depth target
            // of the pass that draws a twin into its depth plane).
            // SAFETY: an open list.
            unsafe { list.list.OMSetRenderTargets(0, None, false, None) };
        }
        if !self.viewports.is_empty() {
            crate::draw::viewports(list, &self.viewports);
        }
        if !self.scissors.is_empty() {
            let rects = std::mem::take(&mut self.scissors);
            self.set_scissors(list, &rects);
        }
        if let Some(factor) = self.blend {
            crate::draw::blend_factor(list, Some(&factor));
        }
        if let Some(reference) = self.stencil {
            crate::draw::stencil_ref(list, reference);
        }
        if let Some([min, max]) = self.depth_bounds {
            crate::draw::depth_bounds(list, min, max);
        }
    }

    /// The user-data value of a root argument, as translated shaders read
    /// it: a table's byte offset in its heap, a constant's value.
    fn user_value(&self, compute: bool, slot: u8, root: RootType, dword: u32) -> u32 {
        match (self.roots_ref(compute).get(usize::from(slot)), root) {
            (Some(Root::Table(handle)), RootType::Table) => match self.heap_of(*handle) {
                Some(heap) => (handle - heap.start) as u32,
                None => {
                    once!(
                        handle = format_args!("{handle:#x}"),
                        "descriptor table: outside the bound heaps, read as 0"
                    );
                    0
                }
            },
            (Some(Root::Constants(c)), RootType::Constants) => {
                c.get(dword as usize).copied().unwrap_or(0)
            }
            // The host's own ([`Self::host_word`]): no root argument.
            (_, RootType::Other(_)) => 0,
            _ => {
                once!(
                    slot,
                    ?root,
                    "root argument: a shader reads one the title did not set, it reads 0"
                );
                0
            }
        }
    }

    /// The title address of the ray-tracing structure the view at dword `dword` of the
    /// descriptor table of root parameter `slot` names (`crate::bvh::structure_view`).
    fn structure_view_address(&self, compute: bool, slot: u8, dword: u32) -> Option<u64> {
        let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(slot)) else {
            return None;
        };
        crate::descriptor::view(table + u64::from(dword) * 4).as_ref().and_then(crate::bvh::structure_view)
    }

    /// A user-data dword the host computes for a translated shader
    /// (`larp_shader::emit::USER_MEMORY_BASE`, `USER_VIEW_ADDRESS`).
    fn host_word(
        &self,
        compute: bool,
        kind: u32,
        slot: u8,
        dword: u32,
        memory: Option<&crate::memory::Ready>,
    ) -> u32 {
        use larp_shader::emit::{
            USER_GROUP_BASE, USER_MEMORY_BASE, USER_QUAD_MASK, USER_VIEW_ADDRESS, USER_VIEW_BIAS,
            USER_ZERO,
        };
        // Set between the parts of a large dispatch (`group_base`).
        if kind == USER_GROUP_BASE {
            return 0;
        }
        // Added to the row of every other user-data read on NVIDIA with
        // `LARP_NV_USER_ZERO=1` (`USER_ZERO`).
        if kind == USER_ZERO {
            return 0;
        }
        // The pixels of the quad the draw enables ([`State::quad_pipeline`]).
        if kind == USER_QUAD_MASK {
            return self.quad_bits;
        }
        if kind == USER_MEMORY_BASE {
            return memory.map_or(0, |m| m.base);
        }
        if kind == USER_VIEW_BIAS {
            // ([`view_bias`]; a bind takes it with the list's memo,
            // `State::bind`.)
            return view_bias(self.roots_ref(compute), &self.upload_blocks, slot, |a| crate::shadow::find(a, 1));
        }
        if kind.wrapping_sub(larp_shader::emit::sites::USER_RTAS) < u32::from(larp_shader::emit::sites::RTAS_VIEWS) {
            // The host structure view a ray query traces (`bind` binds it); the shader
            // does not read the dword.
            return 0;
        }
        if kind != USER_VIEW_ADDRESS && kind != USER_VIEW_ADDRESS + 1 {
            once!(kind, "host value: a shader reads one this build does not know, it reads 0");
            return 0;
        }
        // The title address of the buffer view at that dword of the table,
        // or of the ray-tracing structure a view names (the passes that walk
        // structures read the view's address dwords as numbers).
        let view = match self.roots_ref(compute).get(usize::from(slot)) {
            Some(&Root::Table(table)) => crate::descriptor::view(table + u64::from(dword) * 4),
            _ => None,
        };
        let address = view
            .as_ref()
            .and_then(|view| {
                crate::descriptor::host::buffer_range(view)
                    .map(|range| range.0)
                    .or_else(|| crate::bvh::structure_view(view))
            })
            .unwrap_or(0);
        if address == 0 {
            once!(slot, dword, view = ?view, "buffer view address: a shader takes it of a view that is not there, it reads 0");
        }
        if kind == USER_VIEW_ADDRESS {
            address as u32
        } else {
            (address >> 32) as u32
        }
    }

    /// For a shader that reads title memory by address
    /// ([`crate::memory`]): its directory, fault notes and view slots,
    /// with the pages of the root views the list has set made ready.
    fn memory_ready(
        &mut self,
        list: &HostList,
        compute: bool,
        writes: bool,
    ) -> Option<crate::memory::Ready> {
        let heap = match self.heaps[0] {
            0 => None,
            h => crate::descriptor::heap(h as This).host(),
        }?;
        let mut addresses = std::mem::take(&mut self.scratch.addresses);
        let mut constants = std::mem::take(&mut self.scratch.constants);
        addresses.clear();
        constants.clear();
        for root in self.roots_ref(compute) {
            match root {
                Root::View(address, _) => addresses.push(*address),
                Root::Constants(values) => constants.extend_from_slice(values),
                _ => {}
            }
        }
        let ready = crate::memory::ready(list, heap, &addresses, &constants, writes);
        self.scratch.addresses = addresses;
        self.scratch.constants = constants;
        ready
    }

    /// The bound heap holding `handle`.
    fn heap_of(&self, handle: u64) -> Option<&'static crate::descriptor::Heap> {
        self.heaps
            .iter()
            .filter(|&&h| h != 0)
            .map(|&h| crate::descriptor::heap(h as This))
            .find(|h| h.index(handle).is_some())
    }

    /// Remember the two colour textures bound by the hair resolve.
    fn note_hair_tables(&self) {
        if let Some(&Root::Table(first)) = self.compute.first() {
            crate::hairtables::note_with(|| {
                crate::hairtables::VIEWS_AT.map(|at| {
                    let handle = first.checked_add(at)?;
                    self.heap_of(handle)?;
                    crate::descriptor::view(handle)
                })
            });
        }
    }

    /// Brings the host list up to date for a draw; false if the draw cannot
    /// run on the host.
    fn prepare(&mut self, list: &HostList, indexed: bool) -> bool {
        Self::current_draw(self.pipeline)
            .and_then(|p| self.prepare_for(list, indexed, false, p))
            .is_some()
    }

    fn current_draw<'p>(pipeline: usize) -> Option<&'p HostPipeline> {
        if crate::pipeline::is_skipped(pipeline as This) {
            return None;
        }
        crate::pipeline::host_pipeline(pipeline as This)
    }

    /// As State::prepare, returning the actual (possibly quad-masked)
    /// variant whose root arguments are now on the graphics list.
    fn prepare_for<'p>(
        &mut self,
        list: &HostList,
        indexed: bool,
        mesh: bool,
        p: &'p HostPipeline,
    ) -> Option<&'p HostPipeline> {
        if p.compute || p.mesh != mesh {
            once!(mesh, "draw: a draw or mesh dispatch with another kind of pipeline is dropped");
            return None;
        }
        if p.rects && self.topology != RECTANGLES {
            // Its geometry stage would turn each triangle into a rectangle.
            once!("rectangle pipeline: drawn with another topology");
        }
        self.restore_quad_scissors(list);
        let (p, hide) = self.quad_pipeline_hiding(p);
        self.prepare_selected(list, indexed, p, hide).then_some(p)
    }

    fn prepare_selected(&mut self, list: &HostList, indexed: bool, p: &HostPipeline, hide: bool) -> bool {
        if !self.bind(list, p, false) {
            return false;
        }
        if !self.input_buffers(list, p.slots, indexed) {
            return false;
        }
        if hide {
            // The title's mask leaves at most one pixel of each quad and the
            // variant that applies it is still being made: the draw runs its
            // vertex stage (what it stores still lands) and draws no pixel,
            // instead of drawing its whole surface.
            let empty = [RECT { left: 0, top: 0, right: 0, bottom: 0 }; 16];
            let n = self.scissors.len().clamp(1, 16);
            self.fixed.scissors(list, &empty[..n]);
            self.quad_hidden = true;
        }
        self.targets_used(list);
        #[cfg(feature = "diagnostics")]
        {
            use std::hash::{Hash, Hasher};
            let mut key = std::collections::hash_map::DefaultHasher::new();
            (&self.target_handles, self.depth_handle).hash(&mut key);
            crate::barriers::drawn(list, key.finish());
        }
        true
    }

    /// The vertex buffers the pipeline's input layout reads (`slots`) and,
    /// for an indexed draw, the index buffer, on the host list, each brought
    /// up to date when the list is submitted. Recorded where the title set
    /// them anew or what a recording rests on moved ([`InputKey`]); a draw
    /// that finds both as recorded notes its use of the copies and records
    /// nothing. False if the index buffer has no host copy (the draw is
    /// dropped).
    fn input_buffers(&mut self, list: &HostList, slots: u32, indexed: bool) -> bool {
        // `LARP_SLOTLESS_DRAW`: a draw whose layout reads no vertex slot and has
        // no index buffer has nothing to bind or note; the recorded views stand
        // for the next draw that reads some (mothercore a59c696).
        if slotless_draw(slots, indexed) && slotless_on() {
            return true;
        }
        let l = &list.list;
        // Before the finds: a change they do not see moves the count after.
        let at = (list.refresh_key(), crate::descriptor::stage::buffer_seq(), crate::frame::current());
        let vertex_key = (at.0, at.1, at.2, slots);
        let index_key = (at.0, at.1, at.2, 0);
        let vertex_stands = self.input_vertex == Some(vertex_key);
        let index_stands = !indexed || self.input_index == Some(index_key);
        // What stands: its copies' use noted. A copy of no buffer object has
        // had its use stamped by the find that gave it (`Memo::find`) and has
        // no write lock to track, so `used_by` has nothing left to do for it
        // (`LARP_VODKA_SKIP_USED_BY`, VODKA 9ac7af7; `0`/`off` notes all).
        let skip_plain = skip_plain_used_by();
        for (index, shadow, address, len) in &self.input_copies {
            let (stands, who) = if *index { (indexed && index_stands, Who::Index) } else { (vertex_stands, Who::Vertex) };
            if stands && (!skip_plain || cfg!(feature = "diagnostics") || shadow.uploaded()) {
                shadow.used_by(list, *address, *len, Ask::sized(who, *len));
            }
        }
        #[cfg(feature = "diagnostics")]
        INPUT_SETS[usize::from(vertex_stands && index_stands)].fetch_add(1, Ordering::Relaxed);
        if !vertex_stands {
            self.input_vertex = None;
            self.input_copies.retain(|c| c.0);
            // Whether every slot the layout reads got its host copy (one
            // without is asked again by the next draw).
            let mut whole = true;
            let mut views = [D3D12_VERTEX_BUFFER_VIEW::default(); 32];
            let mut count = 0;
            for (slot, (view, &v)) in views.iter_mut().zip(&self.vertex).enumerate() {
                if slots & 1 << slot == 0 {
                    continue;
                }
                count = slot + 1;
                if v.address == 0 || v.size == 0 {
                    continue;
                }
                let Some(shadow) = self.memo.find(v.address, u64::from(v.size), Asker::Vertex) else {
                    whole = false;
                    continue;
                };
                // `LARP_VIEW_CUT`: a view longer than its host copy is cut to the
                // copy's bytes (a view past its buffer is invalid on the host).
                let size = if crate::perf_flags::view_cut() {
                    backed_view_bytes(v.size, shadow.left(v.address))
                } else {
                    v.size
                };
                if size == 0 {
                    once!("vertex buffer view: left unbound, its host copy has no bytes at its address");
                    whole = false;
                    continue;
                }
                if size < v.size {
                    once!("vertex buffer view: cut to the bytes its host copy has");
                }
                shadow.refresh(list, v.address, u64::from(size), Ask::sized(Who::Vertex, u64::from(size)));
                *view = D3D12_VERTEX_BUFFER_VIEW {
                    BufferLocation: shadow.gpu_untracked(v.address),
                    SizeInBytes: size,
                    StrideInBytes: v.stride,
                };
                self.input_copies.push((false, shadow, v.address, u64::from(size)));
            }
            // SAFETY: an open list; the views name live host buffers.
            unsafe {
                if count > 0 && (!ia_dedup() || self.ia_mirror.vertex_needs_set(list.id(), &views[..count])) {
                    l.IASetVertexBuffers(0, Some(&views[..count]));
                }
            }
            if whole {
                self.input_vertex = Some(vertex_key);
            }
        }
        if !index_stands {
            self.input_index = None;
            self.input_copies.retain(|c| !c.0);
            let v = self.index;
            let Some(shadow) = self.memo.find(v.address, u64::from(v.size), Asker::Index) else {
                return false;
            };
            // `LARP_VIEW_CUT`: no bytes behind the address drops the draw
            // (whatever size the title set); a longer view is cut to the copy.
            let size = if crate::perf_flags::view_cut() {
                let left = shadow.left(v.address);
                if left == 0 {
                    once!("index buffer view: dropped the draw, its host copy has no bytes at its address");
                    return false;
                }
                backed_view_bytes(v.size, left)
            } else {
                v.size
            };
            if size < v.size {
                once!("index buffer view: cut to the bytes its host copy has");
            }
            shadow.refresh(list, v.address, u64::from(size), Ask::sized(Who::Index, u64::from(size)));
            let view = D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: shadow.gpu_untracked(v.address),
                SizeInBytes: size,
                Format: DXGI_FORMAT(v.format as i32),
            };
            if !ia_dedup() || self.ia_mirror.index_needs_set(list.id(), &view) {
                // SAFETY: an open list; the view names a live host buffer.
                unsafe { l.IASetIndexBuffer(Some(&view)) };
            }
            self.input_copies.push((true, shadow, v.address, u64::from(size)));
            self.input_index = Some(index_key);
        }
        true
    }

    /// The render targets and the depth texture noted as the draw uses
    /// them (`HostList::uses`: the title's barriers have them in the
    /// layouts it needs), unless the list's last uses are as the last note
    /// of these targets left them.
    fn targets_used(&mut self, list: &HostList) {
        #[cfg(feature = "diagnostics")]
        use crate::descriptor::host::drawstat;
        const RENDER_TARGET: u32 = 0x4;
        let depth_state = if self.depth == 0 { 0 } else { self.depth_state };
        if self.targets_noted == Some((list.uses_key(), depth_state)) {
            #[cfg(feature = "diagnostics")]
            {
                drawstat::add(drawstat::TARGETS_SKIPPED, 1);
                self.check_targets(list, RENDER_TARGET, depth_state);
            }
            return;
        }
        for &t in &self.targets {
            crate::list::uses(list, t as This, RENDER_TARGET);
        }
        if self.depth != 0 {
            crate::list::uses(list, self.depth as This, depth_state);
        }
        self.targets_noted = Some((list.uses_key(), depth_state));
        #[cfg(feature = "diagnostics")]
        drawstat::add(drawstat::TARGETS_NOTED, 1);
    }

    /// Diagnostics builds, at skipped notes: each target and the
    /// depth texture looked up in the list's last uses; one whose last use
    /// is another than the draw's counted, the first 16 said.
    #[cfg(feature = "diagnostics")]
    fn check_targets(&self, list: &HostList, target_state: u32, depth_state: u32) {
        use crate::descriptor::host::drawstat;
        let wanted = self
            .targets
            .iter()
            .map(|&t| (t, target_state))
            .chain((self.depth != 0).then_some((self.depth, depth_state)));
        for (t, state) in wanted {
            let Some(copy) = crate::resource::host_copy_made(t as This) else { continue };
            drawstat::add(drawstat::TARGETS_COMPARED, 1);
            let want = crate::host::use_class(crate::host::legal_for(copy.flags(), state));
            let found = list.last_use(&copy);
            if found == Some(want) {
                continue;
            }
            drawstat::add(drawstat::TARGETS_DIFFERENT, 1);
            static SAID: AtomicU64 = AtomicU64::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 16 {
                tracing::warn!(
                    texture = format_args!("{t:#x}"),
                    wanted = format_args!("{want:#x}"),
                    found = ?found,
                    key = ?list.uses_key(),
                    "bind path check: a draw skipped the note of its targets with a target last used otherwise (the \
                     first 16 are said)"
                );
            }
        }
    }

    /// A descriptor a shader reads through a table: its host slot made if
    /// it changed, constant data copied, textures made readable.
    /// What draws and dispatches share: heaps, our root signature, the
    /// pipeline, and per stage the user data, root views and the
    /// descriptors its tables hold.
    /// False if the draw or dispatch must not run: a root SRV it reads
    /// could not be given a view.
    pub(crate) fn bind(&mut self, list: &HostList, p: &HostPipeline, compute: bool) -> bool {
        let _zone = larp_tracy::zone_fine!("draw: bind (pipeline, roots, tables)");
        let _memo = crate::descriptor::host::memo_scope(list.id() as usize);
        // The pass that gave a depth plane what shaders wrote to its twin
        // (`HostList::twin_out`) left the list with state of its own.
        if list.pass_state_left() {
            self.set_again(list);
        }
        if compute || crate::cardzones::draws_by_pipeline() {
            crate::cardzones::mark(list, p.pso.as_raw() as u64, || crate::cardzones::pipeline(p));
        } else {
            crate::cardzones::mark(list, self.targets_key | 2, || self.targets_name());
        }
        let raw_token = self.raw_bind_token(p, compute);
        let l = &list.list;
        CAST_USE.with_borrow_mut(CastUse::clear);
        #[cfg(feature = "diagnostics")]
        self.watch_picks(p, compute);
        // Heaps first: a root signature with directly indexed heaps must be
        // set after them.
        if self.host_heaps != self.heaps {
            // Retry on: drop before SetDescriptorHeaps / caching host_heaps
            // when a bound eligible heap has no host heap yet, so a retry
            // publishing later in this list still binds heaps (see
            // heap_bind_missing). Retry off never drops here: old behaviour.
            if heap_bind_missing(
                &self.heaps,
                crate::descriptor::retry_on(),
                |h| crate::descriptor::heap(h as This).host_eligible(),
                |h| crate::descriptor::heap(h as This).host().is_some(),
            ) {
                once!("draw: dropped, a bound descriptor heap has no host heap yet");
                return false;
            }
            let mut heaps: [Option<ID3D12DescriptorHeap>; 2] = [None, None];
            let mut n = 0usize;
            for &h in &self.heaps {
                if h != 0
                    && let Some(host_heap) = crate::descriptor::heap(h as This).host()
                {
                    list.keep(&host_heap.heap);
                    if n < heaps.len() {
                        heaps[n] = Some(host_heap.heap.clone());
                        n += 1;
                    }
                }
            }
            // SAFETY: an open list and shader-visible heaps.
            unsafe { l.SetDescriptorHeaps(&heaps[..n]) };
            self.host_heaps = self.heaps;
            self.host_roots = [0; 2];
        }
        let root = p.root.as_raw() as usize;
        self.bind_root_if_changed(compute, root, || {
            // SAFETY: an open list and a live root signature.
            unsafe {
                if compute {
                    l.SetComputeRootSignature(&p.root);
                } else {
                    l.SetGraphicsRootSignature(&p.root);
                }
            }
        });
        // By host object: a title pipeline released and another made at its
        // address is another host pipeline (the list keeps the old one).
        let pso = p.bound_pso(raw_token);
        if self.host_pipeline != pso.as_raw() as usize {
            // SAFETY: an open list and a live pipeline. A PSO's first bind is
            // serialized across deferred list threads (`FirstBind`).
            p.first_bind.run(pso.as_raw() as usize, || unsafe { l.SetPipelineState(pso) });
            self.host_pipeline = pso.as_raw() as usize;
            list.used_pipeline(&p.name);
            // The title may release the pipeline before it submits the list.
            if crate::perf_flags::draw_fast() {
                list.keep_pair(pso, &p.root);
                crate::perf_flags::note_fast();
            } else {
                list.keep(pso);
                list.keep(&p.root);
            }
        }
        for stage in &p.stages {
            let t = stage.translated();
            let plan = &stage.plan;
            // Diagnostics, with the fed heap's check: what the stage's roots
            // and tables ask of the fed heap is this program's.
            #[cfg(feature = "diagnostics")]
            let _fed = crate::heapfeed::Binding::stage(stage.shader.stage, &stage.shader.hash);
            #[cfg(feature = "diagnostics")]
            if plan.memory || plan.structures {
                crate::bvh::walker_bound(&stage.shader.hash);
            }
            if stage.walks_listed {
                crate::rt::walks_bound(&stage.shader.hash);
            }
            // Structures it picks from the view heap: kept for the list, or the dispatch is
            // dropped before the host side is ready.
            if stage.heap_structures && !crate::rt::heap_structures(list, &stage.shader.hash) {
                return false;
            }
            // A program that reads title memory by address and traces no host structure walks
            // the console's structures, which nothing builds.
            if plan.memory && !plan.structures {
                crate::rt::walks_unbuilt(&stage.shader.hash);
            }
            STORES.set(t.stores);
            #[cfg(feature = "diagnostics")]
            crate::nullviews::begin();
            // A stage that reads a view descriptor through a table reads
            // its view tables through lists (`t<SLOT_TABLES>`).
            let mut made = std::mem::take(&mut self.scratch.made);
            made.clear();
            let list_view = if plan.lists {
                match self.table_lists(list, t, plan, compute, &mut made) {
                    Some(view) => Some(view),
                    None => {
                        made.clear();
                        made.push((0, u32::MAX));
                        None
                    }
                }
            } else {
                #[cfg(feature = "diagnostics")]
                if !plan.table_used.is_empty() {
                    crate::descriptor::host::drawstat::add(crate::descriptor::host::drawstat::LIST_NONE, 1);
                }
                self.sampler_tables(list, &plan.table_used, compute);
                None
            };
            #[cfg(feature = "diagnostics")]
            crate::nullviews::end(stage.shader.stage, &stage.shader.hash);
            STORES.set(true);
            if made.iter().any(|m| m.1 == u32::MAX) {
                once!(
                    "draw: dropped, its tables' lists could not be made (a table nothing described, no scratch memory or \
                     no free slot)"
                );
                return false;
            }
            // What the shader stores through root views and raw addresses is
            // copied back into title memory afterwards.
            let writes = t.stores;
            // Title memory by address: what the shader finds it by.
            let memory = if plan.memory {
                // A shader that stores only through its views declares no copy of title memory
                // by address written (every one was, each list: GBs a frame compared on the
                // CPU).
                let writes = writes && t.stores_by_address;
                let Some(ready) = self.memory_ready(list, compute, writes) else {
                    once!("draw: dropped, its shader reads title memory by address and no view heap holds its views");
                    return false;
                };
                Some(ready)
            } else {
                None
            };
            if let Some((param, dwords)) = stage.user_data {
                let mut values = std::mem::take(&mut self.scratch.values);
                values.clear();
                values.resize(dwords as usize, 0);
                for u in &t.host.user_data {
                    if u.root == RootType::Other(larp_shader::emit::USER_VIEW_BIAS) {
                        let roots = if compute { &self.compute } else { &self.graphics };
                        values[u.index as usize] = view_bias(roots, &self.upload_blocks, u.slot, |a| {
                            self.memo.find(a, 1, Asker::ViewBias)
                        });
                        continue;
                    }
                    if let RootType::Other(kind) = u.root {
                        values[u.index as usize] =
                            self.host_word(compute, kind, u.slot, u.dword, memory.as_ref());
                        continue;
                    }
                    let listed = made
                        .iter()
                        .find(|m| m.0 == u.slot && u.root == RootType::Table);
                    values[u.index as usize] = match listed {
                        Some(&(_, offset)) => offset,
                        None => self.user_value(compute, u.slot, u.root, u.dword),
                    };
                }
                // SAFETY: an open list; `values` covers the parameter.
                unsafe { self.sent.constants(list, compute, param, &values) };
                self.scratch.values = values;
            }
            self.scratch.made = made;
            // The instance arrays of the top levels bound to the structure views (`crate::rt`).
            let mut arrays = [None; larp_shader::emit::sites::RTAS_VIEWS as usize];
            for (views, srv) in [(&stage.root_cbvs, false), (&stage.root_srvs, true)] {
                for &(slot, param) in views {
                    if srv && slot == larp_shader::emit::SLOT_MEMORY {
                        // Ours: the directory of title memory by address.
                        if let Some(m) = &memory {
                            // SAFETY: an open list; the directory lives as
                            // long as the process and the list holds it.
                            unsafe { self.sent.set(list, compute, param, Arg::Srv, m.directory) };
                        }
                        continue;
                    }
                    if srv && larp_shader::emit::sites::is_rtas_slot(slot) {
                        // Ours: the host top level of the structure view the shader's
                        // query traces (`crate::rt`).
                        let k = u32::from(slot - larp_shader::emit::sites::SLOT_RTAS);
                        let title = plan.structure_user[k as usize]
                            .and_then(|(slot, dword)| self.structure_view_address(compute, slot, dword));
                        let Some((gpu, array)) = crate::rt::structure(list, title, &stage.shader.hash, k) else {
                            return false;
                        };
                        // (its instance array, from the same look-up, for `u<SLOT_INSTANCES + k>`)
                        arrays[k as usize] = Some(array);
                        // SAFETY: an open list; the structure lives while the list holds it.
                        unsafe { self.sent.set(list, compute, param, Arg::Srv, gpu) };
                        continue;
                    }
                    if srv && slot == larp_shader::emit::SLOT_TABLES {
                        // Ours: the stage's table lists, a one-view table of
                        // the scratch chunk that holds them.
                        if let Some(handle) = list_view {
                            // SAFETY: an open list; the slot is in the bound
                            // view heap and the list holds the chunk.
                            unsafe { self.sent.set(list, compute, param, Arg::Table, handle.ptr) };
                        }
                        continue;
                    }
                    if srv
                        && matches!(slot, larp_shader::emit::SLOT_STRIDES | larp_shader::emit::SLOT_SHIFTS)
                    {
                        if crate::perf_flags::root_bind_valid() {
                            // The shader indexes this metadata, so no
                            // generic buffer can stand in for a missing
                            // table: drop the draw instead of leaving the
                            // previous root argument to be read.
                            let Some(gpu) = self.heap_metadata(list, slot) else {
                                once!(slot, "draw: dropped, required view heap metadata unavailable");
                                return false;
                            };
                            // SAFETY: an open list. The metadata lookup holds the
                            // selected heap's buffer through list release.
                            unsafe { self.sent.set(list, compute, param, Arg::Srv, gpu) };
                            continue;
                        }
                        if slot == larp_shader::emit::SLOT_STRIDES {
                            // Ours, not the title's: the shader picks buffers
                            // from the view heap by an index it computes.
                            match self.heap_buffers(list) {
                                // SAFETY: an open list; the table lives as long
                                // as the heap the list holds.
                                Some(gpu) => unsafe { self.sent.set(list, compute, param, Arg::Srv, gpu) },
                                None => once!("view heap: a shader picks buffers from one that is not set"),
                            }
                        } else {
                            // Ours, not the title's: the bytes each raw buffer
                            // view of the bound view heap begins before the
                            // title's view, which the shader adds to its offsets.
                            match self.view_shifts(list) {
                                // SAFETY: an open list; the list holds the table.
                                Some(gpu) => unsafe { self.sent.set(list, compute, param, Arg::Srv, gpu) },
                                None => once!("view heap: a shader reads buffers through one that is not set"),
                            }
                        }
                        continue;
                    }
                    let Some(&Root::View(address, size)) = self.roots_ref(compute).get(usize::from(slot))
                    else {
                        once!(slot, "root view: a shader reads one the title did not set");
                        // A root view left unset is undefined: zeros.
                        if srv && !root_srv_at(&mut self.sent, list, None, param, compute) {
                            return false;
                        }
                        // `LARP_ROOT_CBV_ZEROS`: an unset constant buffer view
                        // reads zeros, not what the slot last held.
                        if !srv
                            && crate::perf_flags::root_cbv_zeros()
                            && !root_cbv_zeros_at(&mut self.sent, list, None, param, compute)
                        {
                            return false;
                        }
                        continue;
                    };
                    if srv {
                        #[cfg(feature = "diagnostics")]
                        crate::nullviews::clear();
                        // The shader adds the bytes a raw view begins early by.
                        let gpu = self.root_srv(list, address, size, plan.biased(slot));
                        if !root_srv_at(&mut self.sent, list, gpu, param, compute) {
                            return false;
                        }
                        #[cfg(feature = "diagnostics")]
                        crate::nullviews::root_made(stage.shader.stage, &stage.shader.hash);
                        continue;
                    }
                    // A constant buffer view inside a block the list handed
                    // out: the block's bytes (on 256 bytes of it only).
                    let gpu = if crate::perf_flags::fed_cbv_snapshot() && size != 0 && self.in_upload_block(address) {
                        match self.upload_view(list, address) {
                            Some((_, _, gpu, block_left)) if cbv_upload_fits(gpu, block_left, size) => Some(gpu),
                            Some((_, _, _, block_left)) => {
                                // A short or unaligned block cannot supply the
                                // whole aligned root view: copy only the block's
                                // bytes and zero the tail.
                                let copy_len = block_left.min(size);
                                let need = size.next_multiple_of(256);
                                list.scratch_view(need).and_then(|(_, _, gpu, to)| {
                                    // SAFETY: scratch_view allocated `need` bytes.
                                    unsafe { zero_cbv_tail(to, copy_len as usize, need as usize) };
                                    list.defer_fill(
                                        to,
                                        address as *const u8,
                                        copy_len as usize,
                                        crate::host::StepFrom::FillUpload,
                                    );
                                    Some(gpu)
                                })
                            }
                            None => None,
                        }
                    } else {
                        let block = self
                            .upload_view(list, address)
                            .map(|(_, _, gpu, _)| gpu)
                            .filter(|gpu| gpu % 256 == 0);
                        match block {
                            Some(gpu) => Some(gpu),
                            None => match root_view(list, &mut self.memo, address, size) {
                                Ok(view) => view,
                                Err(_) => return false,
                            },
                        }
                    };
                    let Some(gpu) = gpu else {
                        // `LARP_ROOT_CBV_ZEROS`: one no host copy backs reads zeros.
                        if crate::perf_flags::root_cbv_zeros() {
                            once!(slot, "root view: a constant buffer view reads memory with no host copy");
                            if !root_cbv_zeros_at(&mut self.sent, list, None, param, compute) {
                                return false;
                            }
                        }
                        continue;
                    };
                    if crate::perf_flags::root_bind_valid() {
                        if !root_read_at(&mut self.sent, list, Some(gpu), param, compute, Arg::Cbv) {
                            return false;
                        }
                    } else {
                        // SAFETY: an open list; the address is in live memory.
                        unsafe { self.sent.set(list, compute, param, Arg::Cbv, gpu) };
                    }
                }
            }
            for &(slot, param) in &stage.root_uavs {
                if crate::rt::is_positions_slot(slot) {
                    // Ours: the positions' pool, or the instance array of the top level bound
                    // to structure view k (`crate::rt`; a replacement that declares positions).
                    let gpu = match crate::rt::instances_view(slot) {
                        Some(k) => arrays[k],
                        None => crate::rt::pool(),
                    };
                    let Some(gpu) = gpu else {
                        once!(slot, "dispatch: dropped, its shader reads positions the host side does not have (or its structure view is not bound)");
                        return false;
                    };
                    // SAFETY: an open list; the pool lives as long as the process, the array
                    // while the list holds it.
                    unsafe { self.sent.set(list, compute, param, Arg::Uav, gpu) };
                    continue;
                }
                if slot == larp_shader::emit::sites::SLOT_RT_COUNTS {
                    // Ours: comparison mode's counters (`crate::rt`).
                    let Some(gpu) = crate::rt::counters() else { return false };
                    // SAFETY: an open list; the buffer lives as long as the process.
                    unsafe { self.sent.set(list, compute, param, Arg::Uav, gpu) };
                    continue;
                }
                if slot == larp_shader::emit::SLOT_FAULTS {
                    // Ours: where shaders note the pages they found empty.
                    if let Some(m) = &memory {
                        // SAFETY: an open list; the buffer lives as long as
                        // the process and the list holds it.
                        unsafe { self.sent.set(list, compute, param, Arg::Uav, m.faults) };
                    }
                    continue;
                }
                let address = match self.roots_ref(compute).get(usize::from(slot)) {
                    Some(&Root::View(address, _)) => Some(address),
                    _ => {
                        once!(slot, "root view: a shader writes through one the title did not set");
                        None
                    }
                };
                #[cfg(feature = "diagnostics")]
                crate::nullviews::clear();
                if !self.root_uav(list, address, param, compute, writes) {
                    return false;
                }
                #[cfg(feature = "diagnostics")]
                crate::nullviews::root_made(stage.shader.stage, &stage.shader.hash);
            }
        }
        #[cfg(feature = "diagnostics")]
        if CAST_USE.with_borrow(|c| c.both) {
            crate::formatviews::both_ways(&p.name);
        }
        true
    }

    /// Binds a root UAV: a raw unordered access view of the title buffer's
    /// host copy from `address` on, as a one-view table (a null view
    /// without an address, without a host copy shaders can write, or at an
    /// address not on 16 bytes). With `writes`, what the shader stored is copied
    /// back into title memory when the list has run. False if the draw
    /// must be dropped.
    /// shortcut: a root view has no size: the view, the refresh and the
    /// copy back cover all that is left of the title's buffer.
    fn root_uav(&mut self, list: &HostList, address: Option<u64>, param: u32, compute: bool, writes: bool) -> bool {
        const UNORDERED: i32 = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0;
        let find = |a: u64| {
            let s = crate::shadow::find(a, 1)?;
            let flags = s.host_shape().1;
            if flags.0 & UNORDERED == 0 {
                once!("root UAV: of a buffer whose host copy shaders cannot write");
                return None;
            }
            Some(s)
        };
        let ready = |a: u64, s: &std::sync::Arc<crate::shadow::Shadow>| {
            let len = s.left(a);
            #[cfg(feature = "diagnostics")]
            crate::rootsize::used(true, a, 0, len, s.left(a));
            s.refresh(list, a, len, Ask::sizeless(Who::RootUav));
            if writes {
                s.gpu_writes(list, a, len);
            }
        };
        let heap = match self.heaps[0] {
            0 => None,
            h => Some(crate::descriptor::heap(h as This)),
        };
        let Some((heap, host)) = heap.and_then(|h| Some((h, h.host()?))) else {
            once!("draw: dropped, a root UAV without a bound view heap");
            return false;
        };
        let key = (std::ptr::from_ref(heap) as usize, address.unwrap_or(0), 0);
        let (index, shadow) = match self.root_uav_slots.get(&key) {
            Some((index, shadow)) => (*index, address.zip(shadow.clone())),
            None => {
                let shadow = address.and_then(|a| find(a).map(|s| (a, s)));
                let Some(index) = host.dynamic(1) else {
                    return false;
                };
                #[cfg(feature = "diagnostics")]
                crate::descriptor::host::drawstat::add(crate::descriptor::host::drawstat::SLOTS_ROOT_UAVS, 1);
                self.dynamic.push((key.0, index, 1));
                if let Some((a, s)) = &shadow {
                    // SAFETY: a live buffer.
                    let base = unsafe { s.buffer.GetGPUVirtualAddress() };
                    let offset = s.gpu(*a) - base;
                    // Raw views start on 16 bytes: from the 16 bytes
                    // below, and the shader adds the rest to its offsets
                    // (`larp_shader::emit::USER_VIEW_BIAS`).
                    let bias = offset & 15;
                    let len = s.left(*a);
                    host.raw_uav_at(index, &s.buffer, offset - bias, len + bias);
                }
                if shadow.is_none() {
                    host.null_raw_uav_at(index);
                    #[cfg(feature = "diagnostics")]
                    if let Some(a) = address {
                        use crate::descriptor::host::buffer_null as w;
                        crate::nullviews::path(crate::nullviews::PATH_ROOT);
                        crate::nullviews::made_null(if crate::shadow::find(a, 1).is_some() { w::NOT_WRITABLE } else { w::NO_COPY });
                    }
                }
                self.root_uav_slots
                    .insert(key, (index, shadow.as_ref().map(|(_, s)| s.clone())));
                (index, shadow)
            }
        };
        if let Some((a, s)) = &shadow {
            ready(*a, s);
        }
        let handle = host.gpu_handle(index);
        // SAFETY: an open list; the slot is in the bound view heap.
        unsafe { self.sent.set(list, compute, param, Arg::Table, handle.ptr) };
        true
    }

    /// The host address a root SRV at `address` is bound at
    /// ([`root_srv_at`]): of its bytes in a block the list handed out
    /// (`UploadBlock`: the block's bytes in this host list's upload memory,
    /// no copy of title memory, nothing to bring up to date), or in the
    /// title buffer's host copy, brought up to date and held by the list
    /// ([`refresh_root_srv`]); from the 16 bytes below for a shader that
    /// adds the rest (`larp_shader::emit::USER_VIEW_BIAS`). None, for
    /// zeros: a null address, no host copy, or an address not on 16 bytes
    /// of a shader that adds nothing (its every read would be shifted).
    ///
    /// A root descriptor, not a view: the title binds a root SRV at every
    /// draw by its address alone, and a descriptor is that address in the
    /// host copy, with no slot taken and no view made for a bind. Nothing
    /// bounds the shader's reads; the copy reaches to its buffer's end.
    /// shortcut: a root view has no size; without the engine's
    /// (`crate::rootsize`) all that is left of its buffer is brought up to
    /// date. (Root views were taken as 1 MiB: 1,452 of the 2,021 mesh vertex
    /// streams of a cutscene frame reach further, and what lay past the
    /// first megabyte was never brought up to date - meshes without bodies,
    /// exploded triangles.)
    fn root_srv(&mut self, list: &HostList, address: u64, size: u64, biased: bool) -> Option<u64> {
        #[cfg(feature = "diagnostics")]
        let null = |why: u8| {
            crate::nullviews::path(crate::nullviews::PATH_ROOT);
            crate::nullviews::made_null(why);
        };
        #[cfg(feature = "diagnostics")]
        use crate::descriptor::host::buffer_null;
        if crate::shadow::in_null_page(address) {
            return None;
        }
        let (gpu, offset) = if self.in_upload_block(address) {
            let Some((_, offset, gpu, _)) = self.upload_view(list, address) else {
                #[cfg(feature = "diagnostics")]
                null(buffer_null::NO_COPY);
                return None;
            };
            (gpu, offset)
        } else {
            let Some(s) = self.memo.find(address, 1, Asker::RootSrv) else {
                #[cfg(feature = "diagnostics")]
                null(buffer_null::NO_COPY);
                return None;
            };
            refresh_root_srv(list, &s, address, size, s.left(address));
            // SAFETY: a live buffer.
            let base = unsafe { s.buffer.GetGPUVirtualAddress() };
            (s.gpu(address), s.gpu(address) - base)
        };
        match (biased, offset & 15) {
            (true, bias) => Some(gpu - bias),
            (false, 0) => Some(gpu),
            (false, _) => {
                once!(address = format_args!("{address:#x}"), "root SRV: not on 16 bytes, it reads zeros");
                #[cfg(feature = "diagnostics")]
                null(buffer_null::ROOT_OFF_16);
                None
            }
        }
    }

    /// `LARP_FAST_HEAP_TABLES=0` disables the early `(list.id(), heaps)` cache
    /// check in `heap_buffers` and `view_shifts` (default: on).
    #[inline]
    fn fast_heap_tables() -> bool {
        crate::perf_flags::fast_heap_tables()
    }

    /// The stride or shift table of the bound view heap, by slot. A
    /// generic zero buffer cannot replace either table (the shader
    /// indexes it), so a missing or zero address is no address.
    #[inline]
    fn heap_metadata(&mut self, list: &HostList, slot: u8) -> Option<u64> {
        match slot {
            larp_shader::emit::SLOT_STRIDES => self.heap_buffers(list),
            larp_shader::emit::SLOT_SHIFTS => self.view_shifts(list),
            _ => None,
        }
        .filter(|&gpu| gpu != 0)
    }

    /// For a shader that reads buffers through descriptors from tables or
    /// the view heap: the GPU address of the bound view heap's table of raw
    /// view shifts by host slot (`larp_shader::emit::SLOT_SHIFTS`), held
    /// by `list`.
    fn view_shifts(&mut self, list: &HostList) -> Option<u64> {
        let id = list.id();
        if Self::fast_heap_tables()
            && self.heap_tables[1].0 == id
            && self.heap_tables[1].1 == self.heaps
            && self.heap_tables[1].2 != 0
        {
            return Some(self.heap_tables[1].2);
        }
        let heap = self
            .heaps
            .iter()
            .filter(|&&h| h != 0)
            .map(|&h| crate::descriptor::heap(h as This))
            .find(|h| !h.samplers())?;
        let host = heap.host()?;
        let gpu = host.shifts_gpu()?;
        let asked = (id, self.heaps, gpu);
        if self.heap_tables[1] == asked {
            return Some(gpu);
        }
        self.heap_tables[1] = asked;
        // The list may outlive the title's heap object, which owns the table.
        if let Some(buffer) = host.shifts_buffer()
            && list.first_use(buffer.as_raw() as usize)
        {
            list.keep(buffer);
        }
        Some(gpu)
    }

    /// For a shader that picks buffers from the view heap by an index it
    /// computes (SM 6.6 dynamic resources): the GPU address of the heap's
    /// table of element strides, with every buffer view of the heap given
    /// its host slot and its memory brought up to date when `list` is
    /// submitted. Tables tell us which views a draw reads; nothing tells
    /// us which of the heap's a computed index names, so all of them are
    /// made ready, once per list.
    /// shortcut: the buffers are read, not written: what such a shader
    /// writes through a picked unordered access view stays in the host
    /// copy. A list refreshes them where it first runs such a shader;
    /// title writes recorded later in the same list are not seen.
    fn heap_buffers(&mut self, list: &HostList) -> Option<u64> {
        let _zone = larp_tracy::zone_fine!("draw: heap buffer views pass");
        let id = list.id();
        if Self::fast_heap_tables()
            && self.heap_tables[0].0 == id
            && self.heap_tables[0].1 == self.heaps
            && self.heap_tables[0].2 != 0
        {
            return Some(self.heap_tables[0].2);
        }
        let (object, heap) = self
            .heaps
            .iter()
            .filter(|&&h| h != 0)
            .map(|&h| (h, crate::descriptor::heap(h as This)))
            .find(|(_, h)| !h.samplers())?;
        let host = heap.host()?;
        let gpu = host.strides_gpu()?;
        let asked = (id, self.heaps, gpu);
        if self.heap_tables[0] == asked {
            return Some(gpu);
        }
        self.heap_tables[0] = asked;
        let first = if crate::perf_flags::desc_submit_rebind() {
            host.hold_buffers(list)
        } else {
            None
        };
        // The sweep is once per list, but every bound table must live until
        // execution, including a second heap bound after the first sweep.
        if let Some(buffer) = host.strides_buffer() {
            list.keep(buffer);
        }
        // One key per list, as textures have: no title resource is there.
        const ONCE: usize = crate::heapahead::ASKED;
        let buffers = if crate::perf_flags::desc_submit_rebind() {
            match first {
                Some(buffers) => Some(buffers),
                None => return Some(gpu),
            }
        } else {
            None
        };
        if !list.first_use(ONCE) {
            return Some(gpu);
        }
        // `crate::heapahead` (`LARP_VIEWPASS_AHEAD=1`): the frame's pass was made ahead of the frame
        // into a list of its own, which is sent before the first list that asked here.
        if crate::heapahead::serves(object) {
            return Some(gpu);
        }
        // The pass itself once per frame: per list it ran up to 51 times a
        // frame over 81,000 views and 4,100 host copies, 18 s of every
        // frame.
        // shortcut: what the title writes into such buffers between lists
        // of one frame is seen a frame late.
        static FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
        let frame = crate::frame::current();
        if FRAME.swap(frame, Ordering::Relaxed) == frame {
            return Some(gpu);
        }
        Self::heap_pass(heap, host, list, buffers);
        Some(gpu)
    }

    /// The pass of [`State::heap_buffers`] over the buffer views of `heap` (its host side `host`): what
    /// it asks to be brought up to date hangs on `list`, to be done when that is submitted. Inside the
    /// first list of a frame that asks, or ahead of the frame in a list of its own (`crate::heapahead`).
    pub(crate) fn heap_pass(
        heap: &crate::descriptor::Heap,
        host: &crate::descriptor::host::HostHeap,
        list: &HostList,
        buffers: Option<crate::descriptor::host::BufferPass<'_>>,
    ) {
        let frame = crate::frame::current();
        let started = std::time::Instant::now();
        // Diagnostics: the pass is a phase of its own (`crate::vmcalls`).
        let _phase = crate::vmcalls::enter(crate::vmcalls::Phase::HeapPass);
        // Per host heap: what each slot's buffer view reads, kept from pass
        // to pass ([`Picks`]; to look at all 83,000 slots takes 0.1 s at
        // best). A pass looks again at the slots something named since the
        // last one: the title wrote the slot (`HostHeap::buffer_changes`),
        // a release ended its view (`descriptor::ended_in`), or the host
        // copies of its memory changed (`descriptor::stage::changes_in`).
        // At a heap's first pass, and after more releases or changes than
        // their logs keep, it looks at all of them.
        let mut kept = HEAP_PICKS.lock().unwrap_or_else(|e| e.into_inner());
        let picks = kept
            .get_or_insert_with(Default::default)
            .entry(std::ptr::from_ref(host) as usize)
            .or_default();
        // The counts before anything is resolved: what this pass finds
        // shows every change and release up to them, and a later one names
        // its slots at the next pass.
        let seq = crate::descriptor::stage::seq();
        let ended = crate::descriptor::ended_count();
        let changes = crate::descriptor::stage::changes_in(picks.seq, seq);
        let entries = crate::descriptor::ended_in(picks.ended, ended);
        let mut slots = host.buffer_changes();
        let written0 = slots.len();
        let retried = picks.retry.len();
        slots.append(&mut picks.retry);
        let mut why = [0u64; 5];
        let all = match (picks.passes, changes, entries) {
            (1.., Some(changes), Some(entries)) => {
                let written = written0;
                for entry in entries {
                    slots.extend(picks.by_entry.range((entry, 0)..=(entry, u32::MAX)).map(|&(_, slot)| slot));
                }
                let released = slots.len();
                if !changes.ranges.is_empty() {
                    if crate::watchbuckets::enabled() && changes.taken.is_empty() {
                        let ranges = joined(changes.ranges);
                        let Picks { by_watch, watch_index, .. } = &mut *picks;
                        watch_index.meeting(&ranges, |watch| {
                            for window in [false, true] {
                                if let Some(at) = by_watch.get(&(watch, window)) {
                                    slots.extend(at.iter().copied());
                                }
                            }
                        });
                    } else {
                        picks.name_changed(&mut slots, changes);
                    }
                }
                why[0] = written as u64;
                why[1] = (released - written - retried) as u64;
                why[2] = (slots.len() - released) as u64;
                false
            }
            _ => {
                slots.extend(host.buffer_slots());
                slots.extend(picks.slots.keys().copied());
                true
            }
        };
        slots.sort_unstable();
        slots.dedup();
        if all {
            why[3] = slots.len() as u64;
        }
        picks.seq = seq;
        picks.ended = ended;
        picks.passes += 1;
        // In a diagnostics build, the sweep: a share of the heap's buffer
        // slots at every pass, named or not, so that each is looked at once
        // in `SWEEP_PASSES` passes. It checks the events above: a slot it
        // finds changed that none of them named is counted and said
        // (`HEAP_SWEEP_FOUND`), and brought up to date as a named one is.
        // (One run: none found in 45 reports, 16,000 slots swept a frame.)
        // Without it a slot is looked at when an event names it, and at no
        // other time.
        #[cfg(feature = "diagnostics")]
        let named = slots.len();
        #[cfg(feature = "diagnostics")]
        if !all {
            let share = host.buffer_slot_count().div_ceil(SWEEP_PASSES);
            let swept = host.buffer_slots_from(picks.cursor, share);
            picks.cursor = match swept.last() {
                Some(&last) if swept.len() == share => last.saturating_add(1),
                _ => 0,
            };
            for slot in swept {
                if slots[..named].binary_search(&slot).is_err() {
                    slots.push(slot);
                }
            }
            why[4] = (slots.len() - named) as u64;
        }
        for (count, n) in HEAP_PASS_WHY.iter().zip(why) {
            count.fetch_add(n, Ordering::Relaxed);
        }
        // Whether the device was there before the pass: a view that removes
        // it is named below.
        static GONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let list_id = list.id() as usize;
        #[cfg(feature = "diagnostics")]
        let parallel_len = named;
        #[cfg(not(feature = "diagnostics"))]
        let parallel_len = slots.len();
        let mut alive = !GONE.load(Ordering::Relaxed) && crate::descriptor::host::device_removed().is_none();
        let heap_geom = heap.handle(0).and_then(|start| {
            let end = heap.end();
            let step = heap.handle(1).map(|h1| h1 - start).unwrap_or_else(|| end.saturating_sub(start));
            (step > 0 && end > start).then_some((start, step, end))
        });
        let picked_path = crate::perf_flags::desc_submit_rebind() && buffers.is_some();
        let use_parallel = parallel_heap_pass()
            && parallel_len >= HEAP_PASS_MIN_PARALLEL
            && (heap_geom.is_some() || heap.handle(0).is_none());
        let mut used_parallel = false;
        if use_parallel {
            let mut out = std::mem::take(&mut picks.out);
            out.clear();
            out.resize_with(parallel_len, Default::default);
            let parallel_slots = &slots[..parallel_len];
            let buffers_ref = buffers.as_ref();
            used_parallel = heap_pass_pool().map_chunks(
                parallel_len,
                HEAP_PASS_CHUNK,
                &mut out,
                || crate::descriptor::host::memo_scope(list_id),
                |pos, _memo| {
                    let index = parallel_slots[pos];
                    let handle = heap_geom.and_then(|(start, step, end)| {
                        start.checked_add(u64::from(index).checked_mul(step)?).filter(|&h| h < end)
                    });
                    resolve_heap_slot(host, buffers_ref, picked_path, index, handle)
                },
            );
            if alive && let Some(why_gone) = crate::descriptor::host::device_removed() {
                alive = false;
                GONE.store(true, Ordering::Relaxed);
                tracing::error!(
                    why = why_gone,
                    slots = parallel_len,
                    "host device: removed while buffer views of the heap were made"
                );
                crate::host::log_removal_context();
            }
            for (&index, slot) in parallel_slots.iter().zip(out.iter_mut()) {
                match std::mem::take(slot) {
                    ResolvedSlot::Held => picks.update(index, None),
                    ResolvedSlot::Resolved { pick, retry } => {
                        if retry {
                            picks.retry.push(index);
                        }
                        picks.update(index, pick);
                    }
                }
            }
            out.clear();
            picks.out = out;
        }
        let serial_start = if use_parallel { parallel_len } else { 0 };
        {
            let _memo = crate::descriptor::host::memo_scope(list_id);
            for (offset, &index) in slots[serial_start..].iter().enumerate() {
                let n = serial_start + offset;
                let _before = picks.take(index);
                // A buffer view slot the title freed keeps what it reads until the title's pool has
                // it back (`HostHeap::buffer_slot_freeing`), for lists in flight that pick it: so
                // does its entry here, and the slot is looked at when the hold ends.
                if host.buffer_slot_held(index) {
                    continue;
                }
                // For a slot of the sweep's share: whether the title wrote it
                // since the pass began, and the counts now. Taken before the
                // look, which may make a copy itself.
                #[cfg(feature = "diagnostics")]
                let swept = (n >= named)
                    .then(|| (host.buffer_changed(index), crate::descriptor::stage::seq(), crate::descriptor::ended_count()));
                let handle = heap.handle(index);
                let (view, installed, watched) = if picked_path {
                    match (&buffers, handle) {
                        (Some(buffers), Some(h)) => {
                            let (view, pick) = buffers.pick_buffer(index, h);
                            (view, pick, None)
                        }
                        _ => (None, crate::descriptor::host::BufferPick::default(), None),
                    }
                } else {
                    let (view, watched) = match handle {
                        Some(h) => host.mirror_for_heap_pass_watched(index, h),
                        None => (None, None),
                    };
                    (view, crate::descriptor::host::BufferPick::default(), watched)
                };
                if installed.held {
                    // A free raced the pre-check. Returning the slot names it again.
                    continue;
                }
                // (Freed and held since the look above: the making left it.)
                if !picked_path && view.is_none() && host.buffer_slot_held(index) {
                    continue;
                }
                let now = match &view {
                    Some(view) => {
                        // Every 64 views while the device lives (a cheap query).
                        if alive
                            && n % 64 == 63
                            && let Some(why) = crate::descriptor::host::device_removed()
                        {
                            alive = false;
                            GONE.store(true, Ordering::Relaxed);
                            let last: Vec<String> = slots[n - 63..=n]
                                .iter()
                                .filter_map(|&i| crate::descriptor::view(heap.handle(i)?).map(|v| format!("{i}: {v:?}")))
                                .map(|s| s.chars().take(200).collect())
                                .collect();
                            tracing::error!(why, slot = index, "host device: removed while buffer views of the heap were made; one of: {last:#?}");
                            crate::host::log_removal_context();
                        }
                        // The copy the slot shows (`buffer_copy`), not the one
                        // the view's range alone would find.
                        if picked_path {
                            picks.resolve(host, index, installed)
                        } else {
                            let resolved = watched.or_else(|| {
                                crate::descriptor::host::buffer_copy_watched(view).map(|(found, watch)| {
                                    let copy = found.map(|((shadow, address, len), _)| (shadow.shared(), address, len));
                                    (copy, watch)
                                })
                            });
                            resolved.map(|(copy, watch)| {
                                let copy = copy.map(|(shadow, address, len)| {
                                    #[cfg(feature = "diagnostics")]
                                    if host.shows(index, &shadow.buffer) == Some(false) {
                                        HEAP_VIEWS_ELSEWHERE.fetch_add(1, Ordering::Relaxed);
                                    }
                                    (shadow, address, address + len)
                                });
                                Picked { window: false, copy, watch, entry: crate::descriptor::entry_at(handle.unwrap()) }
                            })
                        }
                    }
                    _ => None,
                };
                #[cfg(feature = "diagnostics")]
                if let Some((written, seq_then, ended_then)) = swept
                    && let before = &_before
                    && let Some(what) = Picks::unheard(before.as_ref(), view.is_some(), now.as_ref())
                    && !written
                {
                    // Named since the pass began, for the next pass: by a
                    // change of the copies of its memory, or by a release that
                    // ended its view. (A log that lost some counts as naming.)
                    let changed = crate::descriptor::stage::changes_in(seq, seq_then).is_none_or(|told| {
                        let told = JoinedChanges::new(told);
                        [before.as_ref(), now.as_ref()].into_iter().flatten().any(|p| told.names(p.watch, p.window))
                    });
                    let released = crate::descriptor::ended_in(ended, ended_then).is_none_or(|gone| {
                        before.as_ref().and_then(|p| p.entry).is_some_and(|entry| gone.contains(&entry))
                    });
                    if !changed && !released {
                        HEAP_SWEEP_FOUND[what].fetch_add(1, Ordering::Relaxed);
                        static SAID: AtomicU64 = AtomicU64::new(0);
                        if SAID.fetch_add(1, Ordering::Relaxed) < 32 {
                            const WHAT: [&str; 5] = [
                                "its view had ended",
                                "its memory has no copy any more",
                                "its memory has a copy where it had none",
                                "its memory has another copy",
                                "its view reads another range of the same copy",
                            ];
                            let text: String =
                                view.as_ref().map(|v| format!("{v:?}")).unwrap_or_default().chars().take(200).collect();
                            tracing::warn!(
                                slot = index,
                                found = WHAT[what],
                                watched = ?before.as_ref().map(|p| format!("{:#x}..{:#x}", p.watch.0, p.watch.1)),
                                entry = ?before.as_ref().and_then(|p| p.entry),
                                view = %text,
                                "buffer views picked by index: the sweep found a slot changed that no event had named (the \
                                 first 32 are said)"
                            );
                        }
                    }
                }
                if let Some(now) = now {
                    picks.put(index, now);
                }
            }
        }
        // Per host copy, the span its picked views cover ([`Picks`]' own).
        let views = picks.views;
        let spans: Vec<(std::sync::Arc<crate::shadow::Shadow>, u64, u64)> = picks
            .spans
            .values()
            .filter_map(|span| span.ends.range().map(|(from, to)| (span.shadow.clone(), from, to)))
            .collect();
        drop(kept);
        // Memory that is not write-watched is copied whole by every refresh.
        // It was once refreshed only every 120 frames (unmapped pages read
        // one by one cost 14 GB a frame in one run, before they were
        // remembered): streamed geometry then drew from stale buffers, and
        // the garbage ended runs (the card stopped answering 14-90 frames
        // into the opening cutscene; with every frame it ran on). The pass
        // costs some 30 ms a frame this way.
        static WHOLE: std::sync::Mutex<Option<crate::host::FastMap<usize, u64>>> = std::sync::Mutex::new(None);
        let mut whole = WHOLE.lock().unwrap_or_else(|e| e.into_inner());
        let whole = whole.get_or_insert_with(Default::default);
        for (shadow, from, to) in &spans {
            if shadow.unwatched() {
                // By the copy's number: a copy made where one let go was
                // (`shadow::let_go_idle`) has never been refreshed.
                let key = shadow.id() as usize;
                // At most one whole refresh of it a frame.
                const EVERY: u64 = 1;
                match whole.get(&key) {
                    Some(&last) if frame < last + EVERY => continue,
                    _ => {
                        whole.insert(key, frame);
                    }
                }
            }
            shadow.refresh(list, *from, to - from, Ask::sized(Who::HeapViews, to - from));
        }
        HEAP_PASS_VIEWS[0].fetch_add(slots.len() as u64, Ordering::Relaxed);
        HEAP_PASS_VIEWS[1].fetch_add(spans.len() as u64, Ordering::Relaxed);
        HEAP_BUFFER_PASSES.fetch_add(1, Ordering::Relaxed);
        let elapsed_us = started.elapsed().as_micros() as u64;
        HEAP_BUFFER_MICROS.fetch_add(elapsed_us, Ordering::Relaxed);
        log_slow_heap_pass(elapsed_us, slots.len(), why, all, used_parallel);
        static LOGGED: AtomicU64 = AtomicU64::new(0);
        // The first pass and every growth of the set by half.
        let seen = LOGGED.load(Ordering::Relaxed);
        if u64::from(views) > seen + seen / 2 {
            LOGGED.store(u64::from(views), Ordering::Relaxed);
            tracing::debug!(
                slots = slots.len(),
                views,
                copies = spans.len(),
                mb = spans.iter().map(|s| s.2 - s.1).sum::<u64>() >> 20,
                ms = elapsed_us / 1000,
                parallel = used_parallel,
                "buffer views picked by index: those of the heap made ready"
            );
        }
    }

    /// For the frame listing, after a dropped dispatch's line: its group
    /// counts and the compute root arguments it was recorded with (root
    /// constants as hex dwords, root views with the title buffer they
    /// point into). A program that does not translate has no bindings to
    /// list; these say which memory it would have read and written.
    #[cfg(feature = "diagnostics")]
    fn list_dropped_roots(&self, groups: [u32; 3]) {
        crate::capture::op(0, || {
            use std::fmt::Write;
            let [x, y, z] = groups;
            let mut text = format!("  its roots ({x}x{y}x{z}):");
            for (slot, root) in self.compute.iter().enumerate() {
                match root {
                    Root::None => {}
                    Root::Table(a) => {
                        let _ = write!(text, " {slot}=table {a:#x}");
                    }
                    Root::Constants(v) => {
                        let _ = write!(text, " {slot}=constants {:x?}", &v[..v.len().min(48)]);
                    }
                    Root::View(a, size) => {
                        let _ = write!(text, " {slot}=view {a:#x}");
                        if *size != 0 {
                            let _ = write!(text, " of {size} bytes");
                        }
                        match crate::shadow::extent(*a) {
                            Some((start, len)) => {
                                let _ = write!(text, " in buffer {start:#x}+{len:#x}");
                            }
                            None => text.push_str(" in no buffer"),
                        }
                    }
                }
            }
            text
        });
    }

    /// Diagnostics: a draw, dispatch or indirect execution was recorded
    /// into `list` (`compute`: with the compute roots). Its unordered access
    /// views ([`State::view_keys`]) are compared with those bound earlier in
    /// the host list (`crate::barriers` counts):
    /// - `indirect`, an indirect execution of the title's record: `None`
    ///   when clamped, else the record's range. As
    ///   [`crate::barriers::Execution`] has it: the record in a view bound
    ///   earlier in the list, and
    ///   whether a title barrier ordering execute-indirect stands after the
    ///   last such bind; or bound nowhere earlier in it.
    /// - Whether a command that may store bound one of the views earlier in
    ///   the list with no barrier call since: on the host nothing orders the
    ///   two (texture transitions the layer records at binds are not
    ///   counted as barrier calls: an upper bound).
    #[cfg(feature = "diagnostics")]
    fn note_views(&mut self, list: &HostList, compute: bool, indirect: Option<Option<(u64, u64)>>) {
        let (calls, ordering) = crate::barriers::epochs(list);
        let id = list.id();
        let mut views = std::mem::take(&mut self.views);
        if views.list != id {
            views.bound.clear();
            views.indirect = false;
            views.list = id;
        }
        views.keys.clear();
        let stores = self.view_keys(compute, &mut views.keys);
        if let Some(record) = indirect {
            use crate::barriers::Execution;
            let first = !std::mem::replace(&mut views.indirect, true);
            let e = match record {
                None => Execution::Clamped,
                Some((at, len)) => {
                    let r = ViewKey::Range(at, at.saturating_add(len.max(1)));
                    match views.bound.iter().filter(|b| b.key.meets(&r)).map(|b| b.ordering).max() {
                        Some(last) => Execution::Bound(last < ordering),
                        None => Execution::Elsewhere,
                    }
                }
            };
            crate::barriers::execution(e, first);
        }
        if views.keys.iter().any(|k| views.bound.iter().any(|b| b.stored == Some(calls) && b.key.meets(k))) {
            crate::barriers::unordered(indirect.is_some());
        }
        let Views { bound, keys, .. } = &mut views;
        for k in keys.iter() {
            match bound.iter_mut().find(|b| b.key == *k) {
                Some(b) => {
                    b.ordering = ordering;
                    if stores {
                        b.stored = Some(calls);
                    }
                }
                None => bound.push(Bound { key: *k, ordering, stored: stores.then_some(calls) }),
            }
        }
        self.views = views;
    }

    /// Diagnostics: the unordered access views the bound pipeline's stages
    /// name, into `keys`: root views by the title's address and the size
    /// its setter stored (4 bytes when none), the first view of each table
    /// entry the program reads as unordered access (buffers by the range
    /// they view, textures by resource); the layer's own slots and the views
    /// a program picks from the heap by index are not seen. Whether a stage
    /// may store.
    #[cfg(feature = "diagnostics")]
    fn view_keys(&self, compute: bool, keys: &mut Vec<ViewKey>) -> bool {
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            return false;
        };
        let roots = self.roots_ref(compute);
        let mut stores = false;
        for stage in &p.stages {
            let t = stage.translated();
            stores |= t.stores || t.stores_images;
            for &(slot, _) in &stage.root_uavs {
                if slot >= larp_shader::emit::sites::SLOT_RTAS {
                    continue;
                }
                if let Some(&Root::View(address, size)) = roots.get(usize::from(slot)) {
                    keys.push(ViewKey::Range(address, address.saturating_add(size.max(4))));
                }
            }
            for u in t.used.iter().filter(|u| u.root == RootType::Table && u.kind == ResourceType::Uav) {
                let Some(&Root::Table(table)) = roots.get(usize::from(u.slot)) else {
                    continue;
                };
                let Some(view) = crate::descriptor::view(table + u64::from(u.table_offset_dwords) * 4) else {
                    continue;
                };
                let key = match (crate::descriptor::host::buffer_range(&view), &view) {
                    (Some((at, len)), _) => ViewKey::Range(at, at.saturating_add(len.max(1))),
                    (None, View::Unordered(r, _, desc)) => match crate::resource::buffer_bytes(*r as This) {
                        Some((base, size)) if desc.is_none() => {
                            ViewKey::Range(base as u64, (base as u64).saturating_add(size.max(1)))
                        }
                        _ => ViewKey::Texture(*r),
                    },
                    (None, View::Placed(true, _, desc)) => {
                        ViewKey::Texture((u64::from(desc[10]) | u64::from(desc[11]) << 32) as usize)
                    }
                    _ => continue,
                };
                keys.push(key);
            }
        }
        stores
    }

    /// Runs a dispatch on the host. `threads`: x, y and z count threads
    /// (`DispatchX` with the hardware's `USE_THREAD_DIMENSIONS`), else
    /// thread groups.
    pub(crate) fn dispatch(&mut self, list: &HostList, x: u32, y: u32, z: u32, threads: bool) {
        if crate::pipeline::is_skipped(self.pipeline as This) {
            note_dropped();
            #[cfg(feature = "diagnostics")]
            crate::pipeline::note_drop(self.pipeline as This);
            return;
        }
        // The console's structure builder never runs (`crate::bvh`): reached only with its
        // calls not hooked.
        if crate::pipeline::is_builder(self.pipeline as This) {
            note_dropped();
            once!("ray-tracing structure builder: a stage of the console's is dispatched (its calls are not hooked), not run");
            #[cfg(feature = "diagnostics")]
            crate::pipeline::note_why_of(
                self.pipeline as This,
                "a stage of the console's ray-tracing structure builder, which never runs".to_owned(),
            );
            return;
        }
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            once!(
                pipeline = format_args!("{:#x}", self.pipeline),
                "dispatch: dropped, no host pipeline"
            );
            note_dropped();
            if let Some(shaders) = crate::pipeline::refused(self.pipeline as This) {
                crate::indirect::guard(&shaders);
            }
            #[cfg(feature = "diagnostics")]
            {
                crate::pipeline::note_drop(self.pipeline as This);
                self.list_dropped_roots([x, y, z]);
            }
            return;
        };
        if !p.compute {
            once!("dispatch: dropped, with a graphics pipeline");
            note_dropped();
            return;
        }
        if p.hair_resolve {
            self.note_hair_tables();
        }
        if !self.bind(list, p, true) {
            note_dropped();
            return;
        }
        if p.stages.first().is_some_and(|s| s.shader.hash == crate::rrhit::RESOLVE) {
            self.capture_resolve_camera(list, None, x != 0 && y != 0 && z != 0);
        }
        if crate::dlss::rr_active() && crate::rrhit::wanted() {
            let rr_hit_source = crate::rrhit::hit_source();
            let rr_hit_shader = match rr_hit_source {
                crate::rrhit::HitSource::PostSpatial => crate::rrhit::RESOLVE,
                crate::rrhit::HitSource::PreSpatial => crate::rrhit::SPATIAL,
            };
            if p.stages.first().is_some_and(|s| s.shader.hash == rr_hit_shader) {
                let frame = crate::frame::current();
                let lookup = match rr_hit_source {
                    crate::rrhit::HitSource::PostSpatial => self.rr_resolve_lookup(),
                    crate::rrhit::HitSource::PreSpatial => self.rr_prespatial_lookup().map(|s| (s, None)),
                };
                if let Some((source, cbv_refl_size)) = lookup {
                    crate::rrhit::snapshot(list, source, cbv_refl_size, frame);
                } else {
                    crate::rrhit::note_lookup_none(frame);
                    crate::rrhit::invalidate_for_frame(frame);
                }
            }
        }
        let asked = [x, y, z];
        let [x, y, z] = if threads { groups_of(p, asked) } else { asked };
        #[cfg(feature = "diagnostics")]
        if threads {
            let all = |n: [u32; 3]| n.iter().map(|n| u64::from(*n)).product();
            crate::list::note_dispatch_x(all(asked), all([x, y, z]));
        }
        #[cfg(feature = "diagnostics")]
        list.note_op(|| self.op_text(format!("dispatch {x}x{y}x{z}"), true));
        #[cfg(not(feature = "diagnostics"))]
        list.note_program(|| self.program_text("dispatch"));
        #[cfg(feature = "diagnostics")]
        let recorded = self.record_before(list, true, || format!("dispatch {x}x{y}x{z}"));
        match group_base(p) {
            Some((param, dword)) if x > crate::indirect::PART => {
                // More than the host runs in one dimension: in parts.
                // SAFETY: an open list with everything set; the parameter
                // and dword are the pipeline's.
                unsafe {
                    let mut base = 0;
                    while base < x {
                        list.list.SetComputeRoot32BitConstant(param, base, dword);
                        list.list.Dispatch((x - base).min(crate::indirect::PART), y, z);
                        base += crate::indirect::PART;
                    }
                    list.list.SetComputeRoot32BitConstant(param, 0, dword);
                }
                self.sent.forget(true, param);
            }
            // SAFETY: an open list with everything set.
            _ => unsafe { list.list.Dispatch(x, y, z) },
        }
        #[cfg(feature = "diagnostics")]
        crate::passrec::after(list, recorded);
        #[cfg(feature = "diagnostics")]
        self.note_views(list, true, None);
        count_dispatched();
        if crate::rrraw::armed() && x != 0 && y != 0 && z != 0 {
            self.raw_dispatched(list, p);
        }
    }

    fn raw_view(&self, compute: bool, slot: usize, dwords: u64) -> Option<crate::descriptor::View> {
        let heap = match self.heaps[0] {
            0 => return None,
            h => crate::descriptor::heap(h as This),
        };
        let (heap_start, heap_end) = heap.checked_view_bounds()?;
        let Root::Table(base) = self.roots_ref(compute).get(slot)? else {
            return None;
        };
        let handle = crate::rrhit::checked_descriptor_handle(*base, dwords, heap_start, heap_end)?;
        let view = crate::descriptor::view_safe(handle, heap.owns_memory())?;
        Some(crate::descriptor::host::placed_texture(&view).unwrap_or(view))
    }

    fn raw_bind_token(&mut self, p: &HostPipeline, compute: bool) -> crate::rrraw::state::Token {
        use crate::rrraw::state::{self, Token};
        if !compute || !crate::rrraw::armed() {
            return Token::STOCK;
        }
        let program = p.raw_program();
        let boot = program.filter(|program| state::role_of(*program).is_some()).and_then(|_| state::boot_frame());
        let token = match program.filter(|program| state::program_bit(*program) != 0) {
            Some(program) => boot.map_or_else(
                || crate::rrraw::bind_token(program, &|slot, dwords| self.raw_view(true, slot, dwords)),
                |frame| frame.token,
            ),
            None => Token::STOCK,
        };
        if let Some(binding) = self.raw_binding.as_deref_mut() {
            *binding = (token, boot);
        } else if token != Token::STOCK || boot.is_some() {
            self.raw_binding = Some(Box::new((token, boot)));
        }
        p.prepare_raw_frame();
        token
    }

    fn take_raw_binding(&mut self) -> RawBinding {
        let stock = (crate::rrraw::state::Token::STOCK, None);
        self.raw_binding.as_deref_mut().map_or(stock, |binding| std::mem::replace(binding, stock))
    }

    fn raw_dispatched(&mut self, list: &HostList, p: &HostPipeline) {
        let Some(program) = p.raw_program() else {
            return;
        };
        let (token, boot) = self.take_raw_binding();
        if crate::rrraw::state::program_bit(program) != 0 {
            p.raw_executed(list, program, token, boot, self.host_pipeline);
        }
        if crate::rrraw::dispatched(list, program, &|slot, dwords| self.raw_view(true, slot, dwords), boot) {
            self.set_again(list);
        }
    }

    fn raw_trace_drawn(&self, list: &HostList, p: &HostPipeline) {
        if crate::rrraw::trace_stages(p.raw_programs()) {
            crate::rrraw::trace_drawn(list, self.viewports.first().map(|v| [v.TopLeftX, v.TopLeftY, v.Width, v.Height]), &|slot, dwords| {
                self.raw_view(false, slot, dwords)
            });
        }
    }

    /// With the pass recorder on (`crate::passrec`), before an execution of
    /// the bound pipeline (`what`: the command as recorded): what it reads
    /// is recorded, and what [`crate::passrec::after`] copies of what it
    /// writes.
    #[cfg(feature = "diagnostics")]
    fn record_before(&self, list: &HostList, compute: bool, what: impl FnOnce() -> String) -> Option<crate::passrec::Token> {
        if !crate::passrec::on() {
            return None;
        }
        let p = crate::pipeline::host_pipeline(self.pipeline as This)?;
        let (targets, depth): (&[usize], _) =
            if compute { (&[], None) } else { (&self.targets, Some((self.depth, self.depth_state != DEPTH_READ))) };
        crate::passrec::before(list, p, what, || self.record_views(p, compute), targets, depth)
    }

    /// The views the tables of `p`'s stages name, as the title's records
    /// have them now: each table's entries the stage names and those it
    /// picks by a root constant (a range of several views is named by its
    /// first; a view the program reaches by a heap index it computes is not
    /// here).
    #[cfg(feature = "diagnostics")]
    fn record_views(&self, p: &HostPipeline, compute: bool) -> Vec<crate::passrec::Named> {
        let roots = self.roots_ref(compute);
        let mut out = Vec::new();
        for stage in &p.stages {
            for table_plan in &stage.plan.tables {
                let Some(&Root::Table(table)) = roots.get(usize::from(table_plan.slot)) else {
                    continue;
                };
                let mut entries: Vec<u32> = table_plan
                    .named
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n.is_some())
                    .map(|(k, _)| k as u32)
                    .collect();
                for index in &table_plan.indexed {
                    let constant = self.user_value(compute, index.constant_slot, RootType::Constants, index.constant_dword);
                    entries.push(index.byte_offset.wrapping_add(constant << index.shift) / 32);
                }
                entries.sort_unstable();
                entries.dedup();
                for k in entries.into_iter().filter(|&k| k < LIST_MOST) {
                    if let Some(view) = crate::descriptor::view(table + u64::from(k) * 32) {
                        out.push(crate::passrec::Named { stage: stage.shader.stage, slot: table_plan.slot, entry: k, view });
                    }
                }
            }
        }
        out
    }

    /// Before a draw in a frame whose targets are dumped: the grid of
    /// pixels of its first target (`capture::probe_cells`), read now or as
    /// the draw before it on this list left it. With the draw's line in the
    /// frame's operations, for [`State::cells_after`].
    #[cfg(feature = "diagnostics")]
    fn cells_before(&self, list: &HostList) -> Option<(u64, usize, u64)> {
        let target = *self.targets.first()?;
        let texture = crate::resource::host_made(target as This)?;
        let (on, of, slot) = CELLS_READ.with(std::cell::Cell::get);
        let before = if on == std::ptr::from_ref(list) as usize && of == target {
            slot
        } else {
            crate::capture::probe_cells(&list.list, texture)?
        };
        Some((crate::capture::last_op(), target, before))
    }

    /// After the draw [`State::cells_before`] was called for: reads the
    /// grid again and notes the two for the frame's `frame-<n>-cells.txt`.
    #[cfg(feature = "diagnostics")]
    fn cells_after(&self, list: &HostList, before: Option<(u64, usize, u64)>) {
        CELLS_READ.with(|c| c.set((0, 0, 0)));
        let Some((op, target, before)) = before else { return };
        let Some(texture) = crate::resource::host_made(target as This) else { return };
        let Some(after) = crate::capture::probe_cells(&list.list, texture) else { return };
        crate::capture::cells_of_draw(op, target, before, after);
        CELLS_READ.with(|c| c.set((std::ptr::from_ref(list) as usize, target, after)));
    }

    /// With `LARP_DUMP_DRAW_BYTES`, in a frame whose targets are dumped,
    /// after the draw's line in the frame's operations and before the draw:
    /// for each stage whose hash the switch names, the views its program
    /// reads, with where the host holds each one's bytes, to
    /// `capture::draw_bytes` (`frame-<n>-bytes.txt`).
    ///
    /// `arguments`: an indirect execution's record, read with the first
    /// named stage. Of a dispatch only that is read.
    #[cfg(feature = "diagnostics")]
    fn draw_bytes(&self, list: &HostList, arguments: Option<crate::capture::ByteView>) {
        let Some(wanted) = crate::capture::bytes_wanted() else { return };
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else { return };
        let mut arguments = arguments;
        // (The draw's line: the dump's own wait adds one.)
        let op = crate::capture::last_op();
        for stage in &p.stages {
            let hash = stage.shader.hash.to_ascii_lowercase();
            let mut entries = wanted.iter().filter(|w| hash.starts_with(w.hash.as_str())).peekable();
            if entries.peek().is_none() {
                continue;
            }
            let follows: Vec<&crate::capture::Follow> = entries.flat_map(|w| &w.follows).collect();
            let (notes, mut views) = if p.compute {
                (vec!["a dispatch: only its arguments are read".to_owned()], Vec::new())
            } else {
                self.bytes_of(stage, &follows)
            };
            if let Some(arguments) = arguments.take() {
                views.insert(0, arguments);
            }
            crate::capture::draw_bytes(list, op, stage.shader.hash.clone(), notes, views);
        }
    }

    /// [`State::draw_bytes`] for one stage of a draw: lines for what is not
    /// read, and the views to read (each with its name in the op record,
    /// its title address, and the host buffer and offset holding its bytes
    /// as the bind found them, or why none is read). Then, per follow, the
    /// source's word and the target's bytes at the offset it gives, or the
    /// bytes of the view its heap pick names.
    #[cfg(feature = "diagnostics")]
    fn bytes_of(
        &self,
        stage: &crate::pipeline::host::Stage,
        follows: &[&crate::capture::Follow],
    ) -> (Vec<String>, Vec<crate::capture::ByteView>) {
        use crate::capture::ByteView;
        // The host buffer, the offset in it, what it is, and the bytes of
        // it from there that hold the view's memory; or why none is read.
        type Host = Result<(ID3D12Resource, u64, String, u64), String>;
        let t = stage.translated();
        let mut notes = Vec::new();
        if t.host.root_srvs.contains(&larp_shader::emit::SLOT_MEMORY) {
            notes.push("reads title memory by address too: those reads are not listed".to_owned());
        }
        if t.host.root_srvs.contains(&larp_shader::emit::SLOT_STRIDES) {
            notes.push("picks buffers from the view heap by index too: only those user data names are listed".to_owned());
        }
        // A host copy at a title address: its buffer and the address's
        // offset there.
        let copy_at = |s: &crate::shadow::Shadow, address: u64| -> (ID3D12Resource, u64, String, u64) {
            // SAFETY: a live buffer.
            let base = unsafe { s.buffer.GetGPUVirtualAddress() };
            let what = format!("copy {} {}", s.id(), s.placement());
            (s.buffer.clone(), s.gpu(address) - base, what, s.left(address))
        };
        // A buffer view's host bytes: the copy the slot's making finds.
        let buffer_view = |view: &View| -> Option<(u64, u64, Host)> {
            let (address, len) = crate::descriptor::host::buffer_range(view)?;
            let host = match crate::descriptor::host::buffer_copy(view) {
                Some((s, a, _)) => Ok(copy_at(&s, a)),
                None if len == 0 => Err("an empty view".to_owned()),
                None => Err("no host copy".to_owned()),
            };
            Some((address, len, host))
        };
        // (name, title address, view bytes if known, host)
        let mut base: Vec<(String, u64, Option<u64>, Host)> = Vec::new();
        for (views, what) in [(&stage.root_cbvs, "cbv"), (&stage.root_srvs, "srv"), (&stage.root_uavs, "uav")] {
            for &(slot, _) in views {
                if slot >= larp_shader::emit::sites::SLOT_RTAS {
                    continue;
                }
                let name = format!("root{slot} {what}");
                let Some(&Root::View(address, size)) = self.roots_ref(false).get(usize::from(slot)) else {
                    notes.push(format!("{name}: not set"));
                    continue;
                };
                if crate::shadow::in_null_page(address) {
                    notes.push(format!("{name} {address:#x}: a null address (a buffer of zeros)"));
                    continue;
                }
                let block = self
                    .upload_blocks
                    .iter()
                    .find(|b| b.start <= address && address - b.start < b.len);
                let host: Host = match block {
                    // A view inside a block the list handed out: the
                    // block's bytes in the list's upload memory.
                    Some(UploadBlock { start, len, copy: Some((buffer, offset, gpu)) })
                        if what != "uav" && (what == "srv" || (gpu + address - start) % 256 == 0) =>
                    {
                        let into = address - start;
                        Ok((buffer.clone(), offset + into, "list upload block".to_owned(), len - into))
                    }
                    Some(UploadBlock { copy: None, .. }) if what != "uav" => {
                        Err("in a list upload block not yet copied".to_owned())
                    }
                    _ => match crate::shadow::find(address, 1) {
                        None => Err("no host copy".to_owned()),
                        // A root constant view not on 256 bytes of a copy
                        // the GPU does not own: filled in scratch (`root_view`).
                        Some(s) if what == "cbv" && s.gpu(address) % 256 != 0 && !s.owned() => Err(
                            "constants not on 256 bytes of their copy: filled from title memory into list scratch at \
                             submission"
                                .to_owned(),
                        ),
                        Some(s) => Ok(copy_at(&s, address)),
                    },
                };
                base.push((name, address, (size != 0).then_some(size), host));
            }
        }
        for u in t.used.iter().filter(|u| u.root == RootType::Table && u.kind != ResourceType::Sampler) {
            let kind = format!("{:?}", u.kind).to_ascii_lowercase();
            let name = format!("s{}+{} {kind}", u.slot, u.table_offset_dwords);
            let Some(Root::Table(table)) = self.roots_ref(false).get(usize::from(u.slot)) else {
                notes.push(format!("{name}: table not set"));
                continue;
            };
            match crate::descriptor::view(table + u64::from(u.table_offset_dwords) * 4) {
                None => notes.push(format!("{name}: no view in the title's slot")),
                Some(View::Constant(address, size)) => {
                    let len = u64::from(size);
                    let on_card = crate::shadow::find(address, len).filter(|s| {
                        let (a, end) = (address as usize, (address + len) as usize);
                        (crate::host::late()
                            && crate::host::flights_write(a, end)
                            && !s.writes_stay()
                            && crate::host::flights_write_only(s, a, end))
                            || ((crate::regions::owned(a, size as usize) || crate::pieces::holds(address, len))
                                && s.owned())
                    });
                    let host = match on_card {
                        // Copied on the card from its host copy, on the list.
                        Some(s) => Ok(copy_at(&s, address)),
                        None => Err("constants: filled from title memory into list scratch at submission".to_owned()),
                    };
                    base.push((name, address, Some(len), host));
                }
                Some(view) => {
                    if let Some((address, len, host)) = buffer_view(&view) {
                        base.push((name, address, Some(len), host));
                    }
                }
            }
        }
        // User data that names a slot of the view heap holding a buffer
        // view (as the op record reads them).
        let heap = (self.heaps[0] != 0).then(|| crate::descriptor::heap(self.heaps[0] as This));
        for u in &t.host.user_data {
            if let RootType::Other(_) = u.root {
                continue;
            }
            let v = self.user_value(false, u.slot, u.root, u.dword);
            let index = if u.root == RootType::Table { v / 32 } else { v };
            let Some(view) = heap.and_then(|h| h.handle(index)).and_then(crate::descriptor::view) else {
                continue;
            };
            if let Some((address, len, host)) = buffer_view(&view) {
                base.push((format!("u{} heap slot {index}", u.index), address, Some(len), host));
            }
        }
        // The host side of the bytes `by` past a view's first.
        let shift = |host: &Host, by: u64| -> Host {
            match host.clone()? {
                (_, _, what, left) if by >= left => Err(format!("{what}: {by:#x} is past the bytes it holds ({left:#x})")),
                (buffer, offset, what, left) => Ok((buffer, offset + by, what, left - by)),
            }
        };
        let mut views: Vec<ByteView> = base
            .iter()
            .map(|(name, address, len, host)| ByteView {
                label: name.clone(),
                address: *address,
                // A view of unknown length: its first 128 bytes.
                len: len.unwrap_or(128).min(crate::capture::BYTES_SLOT),
                note: len.map(|l| format!("view {l:#x}")).unwrap_or_default(),
                host: host.clone(),
            })
            .collect();
        let named = |n: &str| base.iter().find(|b| b.0.split(' ').next() == Some(n));
        // `len` bytes of a view from byte `by`, in pieces of what one read
        // holds.
        let pieces = |views: &mut Vec<ByteView>, label: &str, note: String, address: u64, host: &Host, by: u64, len: u64| {
            const PIECE: u64 = 128;
            for at in (0..len).step_by(PIECE as usize) {
                views.push(ByteView {
                    label: if at == 0 { label.to_owned() } else { format!("{label} +{at:#x}") },
                    address: address.wrapping_add(by + at),
                    len: (len - at).min(PIECE),
                    note: if at == 0 { note.clone() } else { String::new() },
                    host: shift(host, by + at),
                });
            }
        };
        for f in follows {
            if let Some(pick) = &f.pick {
                let spec = format!("heap@{}", f.source);
                let Some(u) = t
                    .host
                    .user_data
                    .iter()
                    .find(|u| u.index == pick.user && !matches!(u.root, RootType::Other(_)))
                else {
                    notes.push(format!("{spec}: the program has no such user data"));
                    continue;
                };
                let v = u64::from(self.user_value(false, u.slot, u.root, u.dword));
                let slot = v & pick.slot_mask;
                let picked = heap
                    .and_then(|h| h.handle(slot as u32))
                    .and_then(crate::descriptor::view)
                    .and_then(|view| buffer_view(&view));
                let Some((address, len, host)) = picked else {
                    notes.push(format!("{spec}: value {v:#x}, heap slot {slot} holds no buffer view"));
                    continue;
                };
                let by = ((v >> pick.shift) & pick.element_mask).wrapping_mul(f.scale);
                let note = format!(
                    "value {v:#x}: heap slot {slot}, view {address:#x} of {len:#x} bytes, from byte {by:#x}{}",
                    if by >= len { ", past its end" } else { "" }
                );
                pieces(&mut views, &spec, note, address, &host, by, f.len);
                continue;
            }
            let mut spec = format!("{}@{}.{}", f.target, f.source, f.word);
            if f.shift != 0 {
                spec.push_str(&format!(">>{}", f.shift));
            }
            if f.mask != u64::from(u32::MAX) {
                spec.push_str(&format!("&{}", f.mask));
            }
            spec.push_str(&format!("*{}", f.scale));
            if f.count != 1 {
                spec.push_str(&format!("^{}/{}", f.count, f.stride));
            }
            let Some(source) = named(&f.source) else {
                notes.push(format!("{spec}: the program reads no such view"));
                continue;
            };
            // `None`: the heap slot the value names (`slot@`).
            let target = if f.target == "slot" {
                None
            } else {
                let Some(target) = named(&f.target) else {
                    notes.push(format!("{spec}: the program reads no such view"));
                    continue;
                };
                Some(target)
            };
            // Per heap slot named, the elements that name it.
            let mut slots: std::collections::BTreeMap<u64, Vec<u64>> = std::collections::BTreeMap::new();
            let (mut spent, mut unreadable) = (0u64, 0u64);
            for e in 0..f.count {
                let at = e * f.stride + f.word * 4;
                let past = source.2.is_some_and(|l| at + 4 > l);
                if past && f.count > 1 {
                    notes.push(format!("{spec}: element {e} on is past the source view's end"));
                    break;
                }
                if f.count == 1 && target.is_some() {
                    views.push(ByteView {
                        label: format!("{} word {}", f.source, f.word),
                        address: source.1 + at,
                        len: 4,
                        note: if past { "past the view's end".to_owned() } else { String::new() },
                        host: shift(&source.3, at),
                    });
                }
                let mut word = [0u8; 4];
                if !crate::host::read_title((source.1 + at) as *const u8, &mut word) {
                    unreadable += 1;
                    continue;
                }
                let word = u64::from(u32::from_le_bytes(word));
                let by = ((word >> f.shift) & f.mask).wrapping_mul(f.scale);
                let Some(target) = target else {
                    slots.entry(by).or_default().push(e);
                    continue;
                };
                if spent + f.len > crate::capture::FOLLOW_MOST {
                    notes.push(format!("{spec}: elements from {e} on not read (more than the bytes one follow reads)"));
                    break;
                }
                spent += f.len;
                let note = format!(
                    "word {word:#x} -> {by:#x} into the view{}",
                    if target.2.is_some_and(|l| by >= l) { ", past its end" } else { "" }
                );
                let label = if f.count == 1 {
                    format!("{}@{}.{}", f.target, f.source, f.word)
                } else {
                    format!("{}@{}.{}[{e}]", f.target, f.source, f.word)
                };
                pieces(&mut views, &label, note, target.1, &target.3, by, f.len);
            }
            if unreadable > 0 {
                notes.push(format!("{spec}: the source's word is unreadable in {unreadable} element(s)"));
            }
            let view_heap = self
                .heaps
                .iter()
                .filter(|&&h| h != 0)
                .map(|&h| crate::descriptor::heap(h as This))
                .find(|h| !h.samplers());
            for (index, elements) in &slots {
                let mut named_by: Vec<String> = elements.iter().take(8).map(u64::to_string).collect();
                if elements.len() > 8 {
                    named_by.push(format!("and {} more", elements.len() - 8));
                }
                let what = match (u32::try_from(*index), view_heap) {
                    (Err(_), _) => "past any heap".to_owned(),
                    (_, None) => "no view heap set".to_owned(),
                    (Ok(index), Some(h)) => match h.host() {
                        Some(host) => host.describe_pick(index, h.handle(index)),
                        None => "the view heap has no host heap".to_owned(),
                    },
                };
                notes.push(format!(
                    "{spec}: heap slot {index} (named by {} element(s): {}): {what}",
                    elements.len(),
                    named_by.join(" ")
                ));
            }
        }
        (notes, views)
    }

    /// What a draw or dispatch runs, for the device-removed report of a
    /// build without diagnostics (`HostList::note_program`): its kind and
    /// the pipeline, whose name is its programs'.
    #[cfg(not(feature = "diagnostics"))]
    fn program_text(&self, kind: &str) -> String {
        match crate::pipeline::host_pipeline(self.pipeline as This) {
            Some(p) => format!("{kind} {}", p.name),
            None => kind.to_owned(),
        }
    }

    /// What a draw or dispatch runs, for the device-removed report
    /// (diagnostics): the pipeline, then per stage the user data it gets
    /// (with the view at that heap index, if one is), the host addresses
    /// of its root views and the views its tables name.
    #[cfg(feature = "diagnostics")]
    fn op_text(&self, kind: String, compute: bool) -> String {
        use std::fmt::Write;
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            return kind;
        };
        let mut text = format!("{kind} {}", p.name);
        // What it draws into (a dispatch writes through its views below).
        if !compute {
            let described = |t: usize| {
                crate::resource::host_made(t as This).map(|r| {
                    // SAFETY: a live resource.
                    let d = unsafe { r.GetDesc() };
                    format!("{t:#x} {}x{} f{}", d.Width, d.Height, d.Format.0)
                })
            };
            let targets: Vec<String> = self.targets.iter().filter_map(|&t| described(t)).collect();
            let _ = write!(text, " targets {targets:?} depth {:?} state [{}]", described(self.depth), p.state);
            // The title's scissor and viewport at this draw (the first of
            // each): the title draws what it sees through a
            // portal (a window, from inside a room) under the portal's
            // rectangle, and the listing did not say which draws those are.
            if let Some(r) = self.scissors.first() {
                let _ = write!(text, " scissor [{} {} {} {}]", r.left, r.top, r.right, r.bottom);
            }
            if let Some(v) = self.viewports.first() {
                let _ = write!(
                    text,
                    " viewport [{} {} {} {} depth {}..{}]",
                    v.TopLeftX, v.TopLeftY, v.Width, v.Height, v.MinDepth, v.MaxDepth
                );
            }
        }
        let views = (self.heaps[0] != 0)
            .then(|| crate::descriptor::heap(self.heaps[0] as This).host())
            .flatten();
        for stage in &p.stages {
            let t = stage.translated();
            let _ = write!(text, " | {}:", stage.shader.hash);
            for u in &t.host.user_data {
                let v = match u.root {
                    RootType::Other(kind) => self.host_word(compute, kind, u.slot, u.dword, None),
                    _ => self.user_value(compute, u.slot, u.root, u.dword),
                };
                let _ = write!(text, " u{}={v:#x}", u.index);
                let index = if u.root == RootType::Table { v / 32 } else { v };
                if let Some(slot) = views.and_then(|h| h.describe_slot(index)) {
                    let _ = write!(text, " [heap {index}: {slot}]");
                }
            }
            for &(slot, _) in stage.root_cbvs.iter().chain(&stage.root_srvs).chain(&stage.root_uavs) {
                if let Some(Root::View(address, _)) = self.roots_ref(compute).get(usize::from(slot)) {
                    let host = crate::shadow::find(*address, 1)
                        .map(|s| (s.gpu(*address), s.left(*address)));
                    let _ = write!(text, " root{slot}={address:#x} host {host:#x?}");
                }
            }
        }
        let _ = write!(text, " tables {:?}", self.reads(compute));
        let _ = write!(text, " {{mem {}}}", self.placements(&kind, compute).join(","));
        // The timing run's slowest programs: everything they bind, said in
        // the report (`crate::copystat::where_wanted`).
        if crate::host::timing_run()
            && let Some(key) = crate::copystat::where_wanted(&text)
        {
            crate::copystat::where_note(key, self.where_text(&kind, compute));
        }
        text
    }

    /// `LARP_WATCH_PICKS` (`crate::pickwatch`): for a stage of `p` that
    /// is the watched program, the slots it picks by the indices in its
    /// table, each with what the host heap holds there now, and the four
    /// floats of its constants.
    #[cfg(feature = "diagnostics")]
    fn watch_picks(&self, p: &HostPipeline, compute: bool) {
        use crate::pickwatch;
        let Some(w) = pickwatch::wanted() else { return };
        if self.heaps[0] == 0 {
            return;
        }
        let heap = crate::descriptor::heap(self.heaps[0] as This);
        let Some(host) = heap.host() else { return };
        // The view the listing names `s<slot>+<dword>`.
        let named = |(slot, dword): pickwatch::Named| match self.roots_ref(compute).get(usize::from(slot)) {
            Some(&Root::Table(table)) => crate::descriptor::view(table + u64::from(dword) * 4),
            _ => None,
        };
        for stage in &p.stages {
            let program = stage.shader.hash.to_string();
            if !program.starts_with(&w.hash) {
                continue;
            }
            let t = stage.translated();
            let Some(u) = t.host.user_data.iter().find(|u| u.index == w.user) else { continue };
            let offset = match u.root {
                RootType::Other(kind) => self.host_word(compute, kind, u.slot, u.dword, None),
                _ => self.user_value(compute, u.slot, u.root, u.dword),
            };
            let Some(View::Placed(_, _, desc)) = named(w.heap_view) else { continue };
            let table = (u64::from(desc[10]) | u64::from(desc[11]) << 32) + u64::from(offset);
            for &at in &w.offsets {
                let Some(slot) = pickwatch::peek::<u32>(table + u64::from(at)) else { continue };
                let handle = heap.handle(slot);
                if pickwatch::pick_changed(table, at, slot, host.pick_key(slot, handle)) {
                    pickwatch::say_pick(&program, table, at, slot, &host.describe_pick(slot, handle));
                }
            }
            // The floats' view: constants, or a buffer view (the glass reads
            // them from the first record of a buffer view of its draw).
            let floats_at = w.constants.and_then(|(view, byte)| {
                let address = match named(view)? {
                    View::Constant(address, _) => address,
                    view => crate::descriptor::host::buffer_range(&view)?.0,
                };
                Some(address + u64::from(byte))
            });
            if let Some(at) = floats_at
                && let Some(values) = pickwatch::peek::<[f32; 4]>(at)
            {
                pickwatch::floats(&program, table, values);
            }
        }
    }

    /// The heap of the element stride table of the bound view heap
    /// ([`larp_shader::emit::SLOT_STRIDES`]; diagnostics).
    #[cfg(feature = "diagnostics")]
    fn strides_heap(&self) -> Option<String> {
        let heap = self
            .heaps
            .iter()
            .filter(|&&h| h != 0)
            .map(|&h| crate::descriptor::heap(h as This))
            .find(|h| !h.samplers())?;
        Some(crate::host::heap_kind(heap.host()?.strides_buffer()?))
    }

    /// Everything a command binds, for the timing run's report on the
    /// slowest programs (diagnostics): the command (group counts of a
    /// dispatch; an indirect one's arguments are the card's, written
    /// before it runs, and are not read here), then per stage its root
    /// views and the views its tables name, each with the title range, the
    /// host copy's range and placement ([`crate::shadow::Shadow::placement`])
    /// and the heap its buffer was made in, whether the program may write
    /// it, textures with their size and heap; our directory of title memory
    /// by address with what it numbers, our fault notes and stride table;
    /// a draw's vertex and index buffers.
    #[cfg(feature = "diagnostics")]
    fn where_text(&self, kind: &str, compute: bool) -> String {
        use std::fmt::Write;
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            return format!("{kind}: no host pipeline");
        };
        let copy = |s: &crate::shadow::Shadow| {
            let (start, len) = s.span();
            format!(
                "copy {start:#x}+{len:#x} {} {}{}",
                s.placement(),
                crate::host::heap_kind(&s.buffer),
                if s.writes_pending() { " (shader writes pending)" } else { "" }
            )
        };
        let texture = |r: This| {
            crate::resource::host_made(r).map(|t| {
                // SAFETY: a live resource.
                let d = unsafe { t.GetDesc() };
                format!(
                    "texture dim {} {}x{}x{} mips {} f{} {}",
                    d.Dimension.0,
                    d.Width,
                    d.Height,
                    d.DepthOrArraySize,
                    d.MipLevels,
                    d.Format.0,
                    crate::host::heap_kind(t)
                )
            })
        };
        let mut text = format!("{kind} {}", p.name);
        for stage in &p.stages {
            let t = stage.translated();
            let _ = write!(text, " | {}: stores {} stores-by-address {}", stage.shader.hash, t.stores, t.stores_by_address);
            if t.host.root_srvs.contains(&larp_shader::emit::SLOT_MEMORY) {
                let _ = write!(text, "; reads title memory by address: {}", crate::memory::where_text());
            }
            if t.host.root_srvs.contains(&larp_shader::emit::SLOT_STRIDES) {
                let _ = write!(
                    text,
                    "; picks buffers from the view heap by index (any buffer view of the heap; not listed), stride table {}",
                    self.strides_heap().unwrap_or_else(|| "none".into())
                );
            }
            for (views, what) in [(&stage.root_cbvs, "cbv"), (&stage.root_srvs, "srv"), (&stage.root_uavs, "uav (written)")] {
                for &(slot, _) in views {
                    if slot >= larp_shader::emit::sites::SLOT_RTAS {
                        continue;
                    }
                    match self.roots_ref(compute).get(usize::from(slot)) {
                        Some(&Root::View(address, size)) => {
                            let host = crate::shadow::find(address, 1).map(|s| copy(&s)).unwrap_or_else(|| "no copy".into());
                            let _ = write!(text, "; root {slot} {what} {address:#x} size {size:#x}: {host}");
                        }
                        _ => {
                            let _ = write!(text, "; root {slot} {what} not set");
                        }
                    }
                }
            }
            for u in t.used.iter().filter(|u| u.root == RootType::Table && u.kind != ResourceType::Sampler) {
                let Some(Root::Table(table)) = self.roots_ref(compute).get(usize::from(u.slot)) else {
                    let _ = write!(text, "; table {}+{} {:?} not set", u.slot, u.table_offset_dwords, u.kind);
                    continue;
                };
                let view = crate::descriptor::view(table + u64::from(u.table_offset_dwords) * 4);
                let what = match &view {
                    None => "no view".to_owned(),
                    Some(View::Constant(address, size)) => format!("constants {address:#x} size {size:#x} (scratch: up)"),
                    Some(v) => match crate::descriptor::host::buffer_copy(v) {
                        Some((s, address, len)) => format!("buffer {address:#x} size {len:#x}: {}", copy(&s)),
                        None => match v {
                            View::Shader(r, _) | View::Unordered(r, ..) => {
                                texture(*r as This).unwrap_or_else(|| describe(Some(v)))
                            }
                            _ => describe(Some(v)),
                        },
                    },
                };
                let written = matches!(view, Some(View::Unordered(..)) | Some(View::Placed(true, ..)));
                let _ = write!(
                    text,
                    "; table {}+{} {:?}{}: {what}",
                    u.slot,
                    u.table_offset_dwords,
                    u.kind,
                    if written { " (written)" } else { "" }
                );
            }
        }
        if !compute {
            for (slot, v) in self.vertex.iter().enumerate() {
                if p.slots & 1 << slot != 0 && v.address != 0 {
                    let host = crate::shadow::find(v.address, u64::from(v.size.max(1)))
                        .map(|s| copy(&s))
                        .unwrap_or_else(|| "no copy".into());
                    let _ = write!(text, "; vertex {slot} {:#x} size {:#x}: {host}", v.address, v.size);
                }
            }
            if kind.starts_with("indexed") {
                let host = crate::shadow::find(self.index.address, u64::from(self.index.size.max(1)))
                    .map(|s| copy(&s))
                    .unwrap_or_else(|| "no copy".into());
                let _ = write!(text, "; index {:#x} size {:#x}: {host}", self.index.address, self.index.size);
            }
            for &t in &self.targets {
                if let Some(d) = texture(t as This) {
                    let _ = write!(text, "; target {d}");
                }
            }
            if let Some(d) = texture(self.depth as This) {
                let _ = write!(text, "; depth {d}");
            }
        }
        text
    }

    /// Where the buffer memory a command reads lives (diagnostics, for the
    /// timing run's sums by placement, `crate::copystat`): for its root
    /// views, vertex and index buffers and the buffer views of its tables,
    /// each host copy's [`crate::shadow::Shadow::placement`], and "up" for
    /// constant buffer views of tables (filled in scratch memory, or on the
    /// card behind flights). Views picked by index from the heap are not
    /// looked at.
    #[cfg(feature = "diagnostics")]
    fn placements(&self, kind: &str, compute: bool) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        let mut add = |what: &'static str| {
            if !out.contains(&what) {
                out.push(what);
            }
        };
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            return Vec::new();
        };
        for stage in &p.stages {
            // Our own buffers of a program that reads title memory by
            // address or picks buffers from the heap by index.
            let host = &stage.translated().host;
            if host.root_srvs.contains(&larp_shader::emit::SLOT_MEMORY) {
                match crate::memory::directory_in_pc() {
                    Some(true) => add("dir-pc"),
                    Some(false) => add("dir-card"),
                    None => {}
                }
            }
            if host.root_uavs.contains(&larp_shader::emit::SLOT_FAULTS) {
                add("faults-pc");
            }
            if host.root_srvs.contains(&larp_shader::emit::SLOT_STRIDES)
                && self.strides_heap().is_some_and(|h| h.contains("PC memory"))
            {
                add("strides-pc");
            }
            for &(slot, _) in stage.root_cbvs.iter().chain(&stage.root_srvs).chain(&stage.root_uavs) {
                if let Some(Root::View(address, _)) = self.roots_ref(compute).get(usize::from(slot))
                    && let Some(s) = crate::shadow::find(*address, 1)
                {
                    add(s.placement());
                }
            }
            for u in stage.translated().used.iter().filter(|u| u.root == RootType::Table && u.kind != ResourceType::Sampler) {
                let Some(Root::Table(table)) = self.roots_ref(compute).get(usize::from(u.slot)) else {
                    continue;
                };
                match crate::descriptor::view(table + u64::from(u.table_offset_dwords) * 4) {
                    Some(View::Constant(..)) => add("up"),
                    Some(view) => {
                        if let Some((s, _, _)) = crate::descriptor::host::buffer_copy(&view) {
                            add(s.placement());
                        }
                    }
                    None => {}
                }
            }
        }
        if !compute {
            for (slot, v) in self.vertex.iter().enumerate() {
                if p.slots & 1 << slot != 0
                    && v.address != 0
                    && let Some(s) = crate::shadow::find(v.address, u64::from(v.size.max(1)))
                {
                    add(s.placement());
                }
            }
            if kind.starts_with("indexed")
                && let Some(s) = crate::shadow::find(self.index.address, u64::from(self.index.size.max(1)))
            {
                add(s.placement());
            }
        }
        out
    }

    /// Runs a mesh dispatch of `x` groups on the host (the title's mesh
    /// programs are one-dimensional).
    pub(crate) fn dispatch_mesh(&mut self, list: &HostList, x: u32) {
        if self.masked_out() {
            return;
        }
        // More than 65,535 groups in a dimension is undefined on the host
        // (D3D12's limit); cut to that, said once.
        let x = if x > 65_535 {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!(groups = x, "a mesh dispatch over 65,535 groups is cut to 65,535"));
            65_535
        } else {
            x
        };
        #[cfg(feature = "diagnostics")]
        self.trace("mesh", x, 0);
        let selected = Self::current_draw(self.pipeline)
            .and_then(|p| self.prepare_for(list, false, true, p));
        let ran = selected.is_some_and(|p| {
            // `LARP_DRAW_FAST`: the cached List7 (which inherits List6) instead of a cast.
            let cast;
            let l6: Option<&ID3D12GraphicsCommandList6> = if crate::perf_flags::draw_fast() {
                crate::perf_flags::note_fast();
                Some(&list.list7)
            } else {
                cast = list.list.cast::<ID3D12GraphicsCommandList6>().ok();
                cast.as_ref()
            };
            match l6 {
                Some(l6) => {
                    #[cfg(feature = "diagnostics")]
                    list.note_op(|| self.op_text(format!("mesh {x}"), false));
                    #[cfg(not(feature = "diagnostics"))]
                    list.note_program(|| self.program_text("mesh"));
                    #[cfg(feature = "diagnostics")]
                    self.draw_bytes(list, None);
                    #[cfg(feature = "diagnostics")]
                    let cells = self.cells_before(list);
                    #[cfg(feature = "diagnostics")]
                    let recorded = self.record_before(list, false, || format!("mesh {x}"));
                    let ran = if let Some(replay) = &p.replay {
                        self.replay_direct(list, replay, x)
                    } else {
                        // SAFETY: an open list with everything set for a native mesh.
                        unsafe { l6.DispatchMesh(x, 1, 1) };
                        true
                    };
                    #[cfg(feature = "diagnostics")]
                    crate::passrec::after(list, recorded);
                    #[cfg(feature = "diagnostics")]
                    self.cells_after(list, cells);
                    #[cfg(feature = "diagnostics")]
                    self.note_views(list, false, None);
                    if ran { count_drawn(); }
                    ran
                }
                None => false,
            }
        });
        self.queried(list, ran);
        if !ran {
            note_dropped();
            #[cfg(feature = "diagnostics")]
            dropped(self.pipeline);
        }
    }

    fn roots_ref(&self, compute: bool) -> &Vec<Root> {
        if compute {
            &self.compute
        } else {
            &self.graphics
        }
    }

    /// The host slot of the title's slot that the table entry `u` names,
    /// made from the title's record, and the memory of its view made
    /// readable for the draw.
    fn table_entry(&self, list: &HostList, u: &UsedResource, compute: bool) {
        let Some(Root::Table(table)) = self.roots_ref(compute).get(usize::from(u.slot)) else {
            return;
        };
        let handle = table + u64::from(u.table_offset_dwords) * 4;
        let Some(heap) = self.heap_of(handle) else {
            return;
        };
        let (Some(host), Some(index)) = (heap.host(), heap.index(handle)) else {
            return;
        };
        #[cfg(feature = "diagnostics")]
        crate::nullviews::clear();
        if let Some(view) = host.mirror(index, handle, true) {
            // Why the slot reads nothing: as made now, or as made before.
            #[cfg(feature = "diagnostics")]
            {
                let now = crate::nullviews::last();
                let why = if now != 0 { now } else { host.null_why(index) };
                crate::nullviews::note(why, u.slot, u.table_offset_dwords, &view);
            }
            readable(list, u.kind, &view, None);
            #[cfg(feature = "diagnostics")]
            if crate::descriptor::host::is_texture_view(&view) {
                crate::texlevels::bind(std::ptr::from_ref(list) as usize, handle);
            }
        }
    }

    /// Whether the table entry `u` names lies at or past the host heap's
    /// count: the title's slot there has no host slot of its own.
    fn past_host(&self, u: &UsedResource, compute: bool) -> bool {
        let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(u.slot)) else {
            return false;
        };
        let end = table + u64::from(u.table_offset_dwords) * 4;
        let Some(heap) = self.heap_of(table) else {
            return false;
        };
        let (Some(host), Some(index)) = (heap.host(), heap.index(end)) else {
            return false;
        };
        index >= host.count()
    }

    /// For a stage that reads no table through lists: the host slots of
    /// the entries `used` names in sampler tables, made from the title's
    /// records. (The translator reads every view descriptor of a table
    /// through the stage's lists; such a stage reads samplers alone through
    /// its tables.)
    fn sampler_tables(&self, list: &HostList, used: &[UsedResource], compute: bool) {
        #[cfg(feature = "diagnostics")]
        let _whole = {
            use crate::descriptor::host::drawstat;
            drawstat::span(drawstat::TABLES, drawstat::TABLES_T)
        };
        // (The plan's entries read through tables.)
        for u in used {
            let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(u.slot)) else {
                continue;
            };
            if self.heap_of(table).is_some_and(|h| h.samplers()) && !self.past_host(u, compute) {
                self.table_entry(list, u, compute);
            }
        }
    }

    /// The view tables the stage of `t` reads, as lists of host view slots
    /// in the host list's scratch memory ([`Built`]). Returns the handle of
    /// the raw view of the scratch chunk that holds them (`t<SLOT_TABLES>`)
    /// and puts into `made`, by root parameter, each table's user-data
    /// dword: its list's byte offset in the chunk times 8. None if the stage
    /// cannot run (no view heap, a table nothing described, no scratch
    /// memory, no single slot); `made` is then as it was. `plan`: the
    /// stage's tables, as its host pipeline laid them out.
    fn table_lists(
        &mut self,
        list: &HostList,
        t: &crate::pipeline::Translated,
        plan: &crate::pipeline::host::Plan,
        compute: bool,
        made: &mut Vec<(u8, u32)>,
    ) -> Option<D3D12_GPU_DESCRIPTOR_HANDLE> {
        #[cfg(feature = "diagnostics")]
        use crate::descriptor::host::drawstat;
        #[cfg(feature = "diagnostics")]
        let _whole = (drawstat::span(drawstat::TABLES, drawstat::TABLES_T), drawstat::span(drawstat::LIST_BINDS, drawstat::LIST_T));
        let mut words = std::mem::take(&mut self.scratch.words);
        let mut starts = std::mem::take(&mut self.scratch.starts);
        let mut selected = std::mem::take(&mut self.scratch.selected);
        let mut twins = std::mem::take(&mut self.scratch.twins);
        let mut kinds = std::mem::take(&mut self.scratch.kinds);
        let mut viewed = std::mem::take(&mut self.scratch.viewed);
        words.clear();
        starts.clear();
        let lists = (&mut words, &mut starts, &mut selected, &mut twins, &mut kinds, &mut viewed);
        let handle = self.stage_lists(list, t, plan, compute, made, lists);
        self.scratch.words = words;
        self.scratch.starts = starts;
        self.scratch.selected = selected;
        self.scratch.twins = twins;
        self.scratch.kinds = kinds;
        self.scratch.viewed = viewed;
        #[cfg(feature = "diagnostics")]
        if handle.is_none() {
            drawstat::add(drawstat::LIST_DROPPED, 1);
        }
        handle
    }

    /// [`State::table_lists`], with the bind's vectors: the words of the
    /// stage's own lists, where it reads each table's list, the entries a
    /// table selects.
    ///
    /// A table's list is built at the first bind that reads it and found at
    /// later ones ([`State::stand`]). The stage reads it as it is, unless it
    /// is shown the unsigned twin of a view at an entry (`crate::halves`),
    /// reads an entry named by its bytes' place that its program does not
    /// take so ([`bytes_word`]), or names or selects an entry at or past the
    /// table's size: then it reads a list of its own, made at this bind, the
    /// table's with the twins and those entries' views in place and the null
    /// slot past the table's end.
    ///
    /// The stage reads its lists through one raw view of a scratch chunk: a
    /// list that lies in another chunk than the bind's is copied into it,
    /// its words only, and lies there from then on.
    fn stage_lists(
        &mut self,
        list: &HostList,
        t: &crate::pipeline::Translated,
        plan: &crate::pipeline::host::Plan,
        compute: bool,
        made: &mut Vec<(u8, u32)>,
        (words, starts, selected, twins, kinds, viewed): (
            &mut Vec<u32>,
            &mut Vec<Placed>,
            &mut Vec<u32>,
            &mut Vec<(u32, View, View)>,
            &mut Vec<Option<ResourceType>>,
            &mut Vec<(u32, ResourceType)>,
        ),
    ) -> Option<D3D12_GPU_DESCRIPTOR_HANDLE> {
        #[cfg(feature = "diagnostics")]
        use crate::descriptor::host::drawstat;
        let Some(heap) = (match self.heaps[0] {
            0 => None,
            h => Some(crate::descriptor::heap(h as This)),
        }) else {
            once!("draw: dropped, a stage reads its tables through lists without a bound view heap");
            return None;
        };
        let host = heap.host()?;
        let heap_key = std::ptr::from_ref(heap) as usize;
        let staged_here = crate::descriptor::stage::region_in(&host.heap);
        // Live from here, before any look at a staged view
        // (`crate::descriptor::stage::Live`): what the lists name and made
        // readable stands while the state stays live.
        let live = self.live.begin();
        self.seen.begin(list, live);
        looked::begin(list, live);
        // The counts the lists stand under, before any record's slot is
        // loaded: a count that moves after this is found moved at the next
        // bind.
        let now = {
            let moved = crate::descriptor::stage::moved();
            self.seen.refreshes_now(list);
            self.seen.textures_now(list);
            self.seen.objects_now();
            Counts {
                moved,
                buffers: self.seen.buffers_emptied,
                textures: self.seen.textures_emptied,
                objects: self.seen.objects_emptied,
            }
        };
        if !t.host.half_views.is_empty() {
            crate::halves::add(crate::halves::N::Binds, 1);
        }
        for table_plan in &plan.tables {
            let slot = table_plan.slot;
            let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(slot)) else {
                continue;
            };
            // A table of another heap (samplers): as without lists, its
            // entries' host slots made from the title's records. (The view
            // heap is the bound heap `heap_of` asks first, and the other
            // is a sampler heap: the table is of the view heap exactly
            // when it lies in it.)
            let Some(first) = heap.index(table) else {
                for u in &table_plan.used {
                    if !self.past_host(u, compute) {
                        self.table_entry(list, u, compute);
                    }
                }
                continue;
            };
            #[cfg(feature = "diagnostics")]
            drawstat::add(drawstat::LIST_TABLES, 1);
            let described = self.table_slots[usize::from(compute)]
                .get(usize::from(slot))
                .filter(|s| s.table == table)
                .map_or(Described::None, |s| s.described);
            let at = match described {
                Described::None => {
                    once!(
                        slot,
                        table = format_args!("{table:#x}"),
                        "descriptor table: a draw or dispatch reads one nothing described (not the table of its \
                         thread's last fill, not a persistent table), it is dropped"
                    );
                    crate::tablefill::add(crate::tablefill::N::Dropped, 1);
                    return None;
                }
                Described::Transient(_) => At::Slot(slot),
                Described::Persistent(i) => At::Persistent(i),
            };
            // The entries the stage reads beside those it names: those it
            // selects by a root constant, those it moves halves through (a
            // range of several views names only its first).
            let picks: &[u32] = if table_plan.indexed.is_empty() && table_plan.halves.last().is_none_or(|&k| k < LIST_MOST) {
                &table_plan.halves
            } else {
                selected.clear();
                selected.extend(table_plan.indexed.iter().map(|index| {
                    let constant = self.user_value(compute, index.constant_slot, RootType::Constants, index.constant_dword);
                    // The shader adds i32 byte offsets and shifts by 5.
                    index.byte_offset.wrapping_add(constant << index.shift) / 32
                }));
                selected.extend_from_slice(&table_plan.halves);
                selected.sort_unstable();
                selected.dedup();
                if selected.last().is_some_and(|&k| k >= LIST_MOST) {
                    once!(slot, "table entry: one selected past the most a list holds is not written");
                    selected.retain(|&k| k < LIST_MOST);
                }
                &selected[..]
            };
            let reach = (table_plan.named.len() as u32).max(picks.last().map_or(0, |&k| k + 1));
            let mut computed_bounds: Option<Vec<u32>> = None;
            // (`LARP_CPU_WAVE3`, vodka 6ccc959) A list that stands, under the
            // counts it was walked under, with no work owed, read whole by the
            // stage with no twin and no bytes' slot shown as a view: what
            // `stand` would leave as it is, placed where it lies with no
            // lend and put back of the list.
            if crate::perf_flags::cpu_wave3()
                && !cfg!(feature = "diagnostics")
                && table_plan.half_dwords.is_empty()
                && let Some(built) = self.built_opt(compute, at)
                && built.made
                && built.part == self.part
                && built.list == list.id()
                && built.live == self.live.serial()
                && built.heap == heap_key
                && built.writes
                    == match described {
                        Described::Persistent(i) => crate::tablefill::writes(i),
                        _ => 0,
                    }
                && built.counts == now
                && built.owed == 0
                && built.found.is_empty()
                && reach as usize <= built.words.len()
                && (built.bytes.is_empty() || !(table_plan.every_slot || table_plan.slot_bits.iter().any(|&w| w != 0)))
            {
                let bounds_match = if table_plan.constant_reads.is_empty() && built.bounds.is_empty() {
                    true
                } else {
                    let b = computed_bounds.insert(constant_bounds(&table_plan.constant_reads, |k| {
                        crate::descriptor::view(table + u64::from(k) * 32)
                    }));
                    built.bounds.as_slice() == b.as_slice()
                };
                if bounds_match {
                    crate::tablefill::add(crate::tablefill::N::Found, 1);
                    crate::tablefill::add(crate::tablefill::N::Skipped, 1);
                    starts.push(Placed {
                        slot,
                        source: Source::Table(at),
                        len: built.words.len(),
                        chunk: built.chunk,
                        offset: built.offset,
                    });
                    continue;
                }
            }
            // Constant views of this table whose reads leave their descriptor
            // size (`LARP_PROMOTED_CBV_BOUNDS`): their table-list word must
            // name a bounded raw view rather than the title heap's offset.
            let bounds = computed_bounds.unwrap_or_else(|| {
                constant_bounds(&table_plan.constant_reads, |k| crate::descriptor::view(table + u64::from(k) * 32))
            });
            let reads = Reads { named: &table_plan.named, bits: &table_plan.named_bits, picks };
            let lent = self.lent.take().unwrap_or_default();
            let mut built = std::mem::replace(self.built_mut(compute, at), lent);
            let stood =
                self.stand(list, host, heap, heap_key, staged_here, (table, first, described), now, reads, &bounds, &mut built);
            self.lent = Some(std::mem::replace(self.built_mut(compute, at), built));
            stood?;
            // The entries at which the shader is shown the unsigned twin of
            // a 16-bit float or signed view (`crate::halves`).
            let reuse_scratch = crate::perf_flags::draw_scratch();
            let mut local_twins = Vec::new();
            let twins_buf = if reuse_scratch { &mut *twins } else { &mut local_twins };
            twins_buf.clear();
            if !table_plan.half_dwords.is_empty() {
                half_twins_into(heap, &self.live, table, &table_plan.half_dwords, twins_buf);
            }
            let built = self.built_ref(compute, at);
            let len = built.words.len();
            // The entries named by their bytes' place that the stage reads
            // and whose word its program takes as a slot alone
            // (`slot_views`): each with the class the layout names it as.
            let mut local_viewed = Vec::new();
            let viewed_buf = if reuse_scratch { &mut *viewed } else { &mut local_viewed };
            viewed_buf.clear();
            viewed_buf.extend(
                built
                    .bytes
                    .iter()
                    .filter(|&&k| {
                        let slot = table_plan.slot_bits.get(k as usize / 64).is_some_and(|w| w & 1 << (k % 64) != 0);
                        (table_plan.every_slot || slot) && reads.has(u32::from(k))
                    })
                    .filter_map(|&k| {
                        Some((u32::from(k), entry_kind(*built.entries.get(usize::from(*built.at.get(k as usize)?).checked_sub(1)?)?)))
                    }),
            );
            if twins_buf.is_empty() && viewed_buf.is_empty() && reach as usize <= len {
                starts.push(Placed { slot, source: Source::Table(at), len, chunk: built.chunk, offset: built.offset });
            } else {
                if reach > built.count {
                    once!(
                        slot,
                        reach,
                        count = built.count,
                        "table entry: a stage names or selects one at or past the table's size, it reads the null \
                         slot"
                    );
                }
                let start = words.len();
                words.extend_from_slice(&built.words);
                words.resize(start + len.max(reach as usize), host.title_null());
                // Each twin made readable as the kind the layout names its
                // entry as. A place the layout does not name has no twin:
                // the title wrote no record there, and it reads the null
                // slot as in the table's list.
                let mut local_kinds = Vec::new();
                let kinds_buf = if reuse_scratch { &mut *kinds } else { &mut local_kinds };
                kinds_buf.clear();
                kinds_buf.extend(
                    twins_buf
                        .iter()
                        .map(|(k, ..)| built.entries.iter().find(|&&e| e & crate::tablefill::INDEX == *k).map(|&e| entry_kind(e))),
                );
                if !twins_buf.is_empty() {
                    crate::halves::add(crate::halves::N::Fresh, 1);
                }
                for ((k, view, twin), &kind) in twins_buf.iter().zip(kinds_buf.iter()) {
                    let Some(kind) = kind else {
                        continue;
                    };
                    let word = self.twin_entry(list, host, heap_key, view, twin, kind)?;
                    if let Some(w) = words.get_mut(start + *k as usize) {
                        *w = word;
                    }
                }
                if table_plan.every_slot {
                    crate::tablefill::add(crate::tablefill::N::ByteViewsEvery, viewed_buf.len() as u64);
                }
                for &(k, kind) in viewed_buf.iter() {
                    let word = self.view_entry(list, host, heap_key, table + u64::from(k) * 32, kind)?;
                    if let Some(w) = words.get_mut(start + k as usize) {
                        *w = word;
                    }
                }
                starts.push(Placed { slot, source: Source::Own(start), len: words.len() - start, chunk: 0, offset: 0 });
            }
            // Diagnostics: the constant views in the heap view this stage
            // reads past their size (`crate::constcheck::read_past`).
            #[cfg(feature = "diagnostics")]
            if let Some(placed) = starts.last() {
                for &(dword, end, computed) in &table_plan.constant_reads {
                    let k = (dword / 8) as usize;
                    let word = match placed.source {
                        Source::Table(at) => self.built_ref(compute, at).words.get(k).copied(),
                        Source::Own(start) => words[start..start + placed.len].get(k).copied(),
                    };
                    if word.is_some_and(|w| w & larp_shader::emit::CONSTANTS_IN_HEAP != 0)
                        && let Some(View::Constant(address, size)) = crate::descriptor::view(table + k as u64 * 32)
                    {
                        let place = (std::ptr::from_ref(t) as usize, slot, dword);
                        crate::constcheck::read_past(place, address, size, end, computed, || program_of(self.pipeline, t));
                    }
                }
            }
        }
        // A stage that reads no view table here still reads its view.
        let lone = starts.is_empty();
        if lone {
            words.push(host.title_null());
            starts.push(Placed { slot: 0, source: Source::Own(0), len: 1, chunk: 0, offset: 0 });
        }
        // The stage's own lists, together.
        if !words.is_empty() {
            let (chunk, offset) = self.put(list, heap_key, host, words)?;
            for p in starts.iter_mut() {
                if let Source::Own(start) = p.source {
                    (p.chunk, p.offset) = (chunk, offset + start as u64 * 4);
                }
            }
        }
        // One chunk: that of the stage's own lists, written just now, else
        // that of the first table's list. Lists elsewhere are copied into
        // room taken for them together; if that room is in another chunk
        // (the list's scratch memory has gone on to its next), that chunk
        // is the bind's and the rest follow: three rounds at most, the
        // lists in the first chunk, then those in the second.
        let mut target = starts.iter().find(|p| matches!(p.source, Source::Own(_))).unwrap_or(&starts[0]).chunk;
        for _ in 0..3 {
            let away: usize = starts.iter().filter(|p| p.chunk != target).map(|p| p.len).sum();
            if away == 0 {
                break;
            }
            let (chunk, offset, to) = self.place(list, heap_key, host, away)?;
            let mut at = 0;
            for p in starts.iter_mut().filter(|p| p.chunk != target) {
                {
                    let from: &[u32] = match p.source {
                        Source::Table(table) => &self.built_ref(compute, table).words,
                        Source::Own(start) => &words[start..start + p.len],
                    };
                    // SAFETY: room for `away` words at `to`, of the list's
                    // scratch memory, which nothing else writes; `at` and
                    // the list's length are within it.
                    unsafe { std::ptr::copy_nonoverlapping(from.as_ptr(), to.add(at), p.len) };
                }
                (p.chunk, p.offset) = (chunk, offset + at as u64 * 4);
                if let Source::Table(table) = p.source {
                    let built = self.built_mut(compute, table);
                    (built.chunk, built.offset) = (p.chunk, p.offset);
                    crate::tablefill::add(crate::tablefill::N::Copied, 1);
                }
                at += p.len;
            }
            target = chunk;
        }
        // Diagnostics: the lists' slots that show a destroyed object
        // (`crate::shows`).
        #[cfg(feature = "diagnostics")]
        if crate::shows::stale_any() {
            for p in starts.iter() {
                let list_words: &[u32] = match p.source {
                    Source::Table(table) => &self.built_ref(compute, table).words,
                    Source::Own(start) => &words[start..start + p.len],
                };
                crate::shows::listed(list_words, |slot| host.cpu(slot).ptr, || program_of(self.pipeline, t));
            }
        }
        let last = self.last_list_view;
        let view = match (last.0 == heap_key && last.1 == target && target != 0)
            .then_some(last.2)
            .or_else(|| self.list_views.get(&(heap_key, target)).copied())
        {
            Some(view) if starts.iter().all(|p| p.chunk == target) => {
                if crate::perf_flags::cpu_wave1() {
                    self.last_list_view = (heap_key, target, view);
                }
                view
            }
            _ => {
                once!("draw: dropped, a stage's table lists could not be put in one scratch chunk");
                return None;
            }
        };
        if !lone {
            made.extend(starts.iter().map(|p| (p.slot, (p.offset * 8) as u32)));
        }
        Some(host.gpu_handle(view))
    }

    /// Makes `built` the list of the view table at `table`, descriptor
    /// `first` of `heap`, as `described` lays it out, for a bind by a stage
    /// that reads the entries `reads`, under the counts `now` ([`Built`]).
    /// Where the list does not stand it is built: every entry's slot taken,
    /// the memory of those the stage reads made readable, but for the
    /// entries carried from the list of the fill before ([`Built`]), whose
    /// owed work is then done as a standing list's (and theirs alone: the
    /// build did the work of the entries it found). Where it
    /// stands, a staged slot that may have moved has every entry taken
    /// again, and a count moved leaves owed the work of the entries whose
    /// work lasted until it ([`Lasts`]); then, if any entry is owed, the
    /// work owed by the entries the stage reads is done, and nothing else
    /// is read. None (and the list not made) if the description gives no
    /// layout, an entry needs a single slot and none is free, or there is no
    /// scratch memory.
    #[allow(clippy::too_many_arguments)]
    fn stand(
        &mut self,
        list: &HostList,
        host: &crate::descriptor::host::HostHeap,
        heap: &crate::descriptor::Heap,
        heap_key: usize,
        staged_here: bool,
        (table, first, described): (u64, u32, Described),
        now: Counts,
        reads: Reads<'_>,
        bounds: &[u32],
        built: &mut Built,
    ) -> Option<()> {
        use crate::tablefill::{self, N};
        let writes = match described {
            Described::Persistent(i) => tablefill::writes(i),
            _ => 0,
        };
        // The entries with a record: those in the heap ([`entries_in`]).
        let in_heap = entries_in(heap, table);
        let title = |k: u32| (k < in_heap).then_some(first + k);
        let handle = |k: u32| table + u64::from(k) * 32;
        let stands = built.made
            && built.part == self.part
            && built.list == list.id()
            && built.live == self.live.serial()
            && built.heap == heap_key
            && built.writes == writes
            && built.bounds.as_slice() == bounds;
        if !stands {
            // Built from the list of the fill before at this root slot
            // ([`Built`]), where that list would stand now but for the new
            // fill: it stood when this fill was bound, in the same part of
            // the title's list, host list, live serial and view heap, with
            // no staged slot moved since its words were taken, and the
            // layout is the same one and, read now, names the same entries.
            let layout = match described {
                Described::Transient(layout) => layout,
                _ => 0,
            };
            let from_before = std::mem::take(&mut built.prior)
                && layout != 0
                && built.layout == layout
                && built.part == self.part
                && built.list == list.id()
                && built.live == self.live.serial()
                && built.heap == heap_key
                && built.counts.moved == now.moved;
            built.made = false;
            std::mem::swap(&mut built.entries, &mut built.before);
            std::mem::swap(&mut built.bytes, &mut built.before_bytes);
            built.entries.clear();
            built.bytes.clear();
            let count = tablefill::entries(described, &mut built.entries)?;
            if from_before
                && built.entries.len() == built.before.len()
                && (built.records.len() != built.entries.len()
                    || !sized_for(count, built.words.len(), built.at.len()))
            {
                // (Issue 3844: such a build wrote a record past the end.)
                once!(
                    entries = built.entries.len(),
                    records = built.records.len(),
                    words = built.words.len(),
                    at = built.at.len(),
                    count,
                    "descriptor tables: the list before is short of a record, a word or a place for some entry; built whole (said once)"
                );
            }
            let from_before = from_before
                && count == built.count
                && names_the_same(&built.entries, &built.before, built.records.len())
                && sized_for(count, built.words.len(), built.at.len());
            if !from_before {
                built.words.clear();
                built.words.resize(count.max(1) as usize, host.title_null());
                built.at.clear();
                built.at.resize(built.words.len(), 0);
                built.records.clear();
                built.records.resize(built.entries.len(), None);
            }
            // What lasted until a count that moved is owed again by a
            // carried entry, as by a standing list's below.
            let emptied = (built.counts.buffers, built.counts.textures) != (now.buffers, now.textures);
            let opened = built.counts.objects != now.objects;
            // Whether a word is another than the list before had there (the
            // draws recorded before read that list where it lies).
            let mut changed = !from_before;
            let (mut carried, mut next_bytes) = (0u64, 0);
            built.found.clear();
            if from_before {
                built.found.resize(built.words.len().div_ceil(64), 0);
            }
            for i in 0..built.entries.len() {
                let e = built.entries[i];
                let k = e & tablefill::INDEX;
                let slot = k as TableSlot;
                // SAFETY: an entry of the table in the view heap, 32 bytes.
                let record = title(k).map(|_| unsafe { (handle(k) as *const [u64; 4]).read_unaligned() });
                // The entry of the list before, if its word was found from
                // this very record; and whether its word names bytes by
                // their place (the slots of those are in the entries' order).
                let before = (from_before && record.is_some() && built.records[i] == record).then(|| built.before[i]);
                let was_bytes = from_before && built.before_bytes.get(next_bytes) == Some(&slot);
                next_bytes += usize::from(was_bytes);
                // Carried: a staged view's slot or the null slot, bytes'
                // place, the place of constants the card reads in place
                // (unless this entry's constant reads out of its size).
                let bounded = bounds.binary_search(&k).is_ok();
                let carries = |old: u32| match Own::of(old) {
                    Own::None => true,
                    Own::Place => {
                        was_bytes || (!bounded && built.words[k as usize] & larp_shader::emit::CONSTANTS_IN_HEAP != 0)
                    }
                    Own::View | Own::Refused => false,
                };
                let kept = match before {
                    Some(old) if carries(old) => {
                        #[cfg(feature = "diagnostics")]
                        self.carry_checked(
                            list, title(k), host, heap_key, staged_here, handle(k), old, built.words[k as usize],
                            was_bytes, bounded,
                        );
                        built.entries[i] = match Lasts::of(old) {
                            Lasts::Counts if emptied => old | OWED,
                            Lasts::Opening if opened => old | OWED,
                            _ => old,
                        };
                        if was_bytes {
                            built.bytes.push(slot);
                        }
                        carried += 1;
                        continue;
                    }
                    // A single slot of the list's own with a view of the
                    // record: taken again for the same record, as at a walk
                    // again. (A constant view's bytes are taken anew.)
                    Some(old) if Own::of(old) != Own::Place => Some((Own::of(old), built.words[k as usize])),
                    _ => None,
                };
                if from_before {
                    built.found[k as usize / 64] |= 1 << (k % 64);
                }
                let entry = match title(k).and_then(|_| bytes_word(list, host, handle(k))) {
                    Some(word) => {
                        built.bytes.push(slot);
                        Entry { word, owed: false, lasts: Lasts::List, own: Own::Place }
                    }
                    None => {
                        self.list_entry(
                            list, title(k), host, heap_key, staged_here, handle(k), entry_kind(e), reads.has(k), bounded,
                            kept,
                        )?
                    }
                };
                changed |= entry.word != built.words[k as usize];
                built.words[k as usize] = entry.word;
                built.at[k as usize] = i as u16 + 1;
                built.records[i] = record;
                built.entries[i] = walked(e, &entry);
            }
            built.owe();
            if changed {
                (built.chunk, built.offset) = self.put(list, heap_key, host, &built.words)?;
            }
            (built.part, built.list, built.live, built.heap, built.writes) =
                (self.part, list.id(), self.live.serial(), heap_key, writes);
            (built.counts, built.count, built.layout, built.made) = (now, count, layout, true);
            built.bounds.clear();
            built.bounds.extend_from_slice(bounds);
            built.idle = 0;
            tablefill::add(if matches!(described, Described::Persistent(_)) { N::BuiltPersistent } else { N::BuiltTransient }, 1);
            tablefill::add(N::Entries, built.entries.len() as u64);
            tablefill::add(N::Bytes, built.bytes.len() as u64);
            if !from_before {
                return Some(());
            }
            tablefill::add(N::Carries, 1);
            tablefill::add(N::Carried, carried);
            tablefill::add(N::CarriesInPlace, u64::from(!changed));
            // (The work owed by the carried entries this stage reads: below,
            // as a standing list's; not that of the entries found anew,
            // whose work this build did.)
        }
        if built.counts.moved != now.moved {
            // Taken again by the function that built it: a word that changed
            // (a staged view's slot moved) is written with the rest anew, as
            // the draws recorded before read the list where it lies.
            tablefill::add(N::Retaken, 1);
            let mut changed = false;
            for e in &mut built.entries {
                let k = *e & tablefill::INDEX;
                // (Bytes named by their place lie there for the run.)
                if built.bytes.contains(&(k as TableSlot)) {
                    continue;
                }
                let word = &mut built.words[k as usize];
                let kept = match Own::of(*e) {
                    Own::None => None,
                    own => Some((own, *word)),
                };
                let entry =
                    self.list_entry(
                        list, title(k), host, heap_key, staged_here, handle(k), entry_kind(*e), reads.has(k),
                        bounds.binary_search(&k).is_ok(), kept,
                    );
                let Some(entry) = entry else {
                    built.made = false;
                    return None;
                };
                changed |= entry.word != *word;
                *word = entry.word;
                *e = walked(*e, &entry);
            }
            built.owe();
            if changed {
                let Some(place) = self.put(list, heap_key, host, &built.words) else {
                    built.made = false;
                    return None;
                };
                (built.chunk, built.offset) = place;
            }
            built.counts = now;
            return Some(());
        }
        if built.counts != now {
            // What lasted until a count that moved is owed again: bits
            // emptied, a write lock on a buffer object opened.
            let emptied = (built.counts.buffers, built.counts.textures) != (now.buffers, now.textures);
            let opened = built.counts.objects != now.objects;
            if emptied {
                tablefill::add(N::Emptied, 1);
            }
            if opened {
                tablefill::add(N::Opened, 1);
            }
            for e in &mut built.entries {
                match Lasts::of(*e) {
                    Lasts::Counts if emptied => *e |= OWED,
                    Lasts::Opening if opened => *e |= OWED,
                    _ => {}
                }
            }
            built.owe();
            built.counts = now;
        }
        // Nothing owed by any entry: nothing to read.
        if built.owed == 0 {
            built.found.clear();
            if stands {
                tablefill::add(N::Found, 1);
                tablefill::add(N::Skipped, 1);
            }
            return Some(());
        }
        // The work owed by the entries this stage reads: those it names,
        // then those the bind selects beside them.
        let mut worked = 0;
        let mut work = |state: &mut Self, built: &mut Built, k: u32| {
            let i = usize::from(built.at[k as usize]) - 1;
            let e = built.entries[i];
            worked += 1;
            if let Some(lasts) = state.read_entry(list, title(k), built.words[k as usize], handle(k), entry_kind(e)) {
                built.entries[i] = e & !(OWED | 3 << LASTS_SHIFT) | (lasts as u32) << LASTS_SHIFT;
                built.owed -= 1;
                built.owing[k as usize / 64] &= !(1 << (k % 64));
            }
        };
        for at in 0..built.owing.len().min(reads.bits.len()) {
            let mut both = built.owing[at] & reads.bits[at] & !built.found.get(at).copied().unwrap_or(0);
            while both != 0 {
                work(self, built, at as u32 * 64 + both.trailing_zeros());
                both &= both - 1;
            }
        }
        for &k in reads.picks {
            if !reads.names(k) && built.owes(k) && !built.found.get(k as usize / 64).is_some_and(|w| w & 1 << (k % 64) != 0) {
                work(self, built, k);
            }
        }
        built.found.clear();
        if !stands {
            // (A list just built: not a bind of a standing list.)
        } else if worked == 0 {
            tablefill::add(N::Found, 1);
        } else {
            tablefill::add(N::Worked, 1);
            tablefill::add(N::WorkedEntries, worked);
        }
        Some(())
    }

    /// Diagnostics builds: the word a build finds
    /// for the record at `handle`, against `word`, which the list carries
    /// for it from the list before as entry `old`. Found as a build finds it
    /// for a stage that does not read the entry (a view not staged yet is
    /// made, nothing is made readable). The first differences are said.
    #[cfg(feature = "diagnostics")]
    #[allow(clippy::too_many_arguments)]
    fn carry_checked(
        &mut self,
        list: &HostList,
        title: Option<u32>,
        host: &crate::descriptor::host::HostHeap,
        heap_key: usize,
        staged_here: bool,
        handle: u64,
        old: u32,
        word: u32,
        was_bytes: bool,
        bounded: bool,
    ) {
        use crate::tablefill::{self, N};
        let found = if was_bytes {
            bytes_word(list, host, handle)
        } else {
            self.list_entry(list, title, host, heap_key, staged_here, handle, entry_kind(old), false, bounded, None)
                .filter(|e| e.own == Own::of(old))
                .map(|e| e.word)
        };
        tablefill::add(N::CarryCompared, 1);
        if found == Some(word) {
            return;
        }
        // A slot of a set of views of per-frame memory that ended (a new
        // frame began, or the set was full): a build makes the view again
        // in the thread's new set, and the list's word shows the same view
        // until the list ends (`stage::moved`), as a standing list's does.
        let record = crate::descriptor::staged_record(handle);
        if !was_bytes && Own::of(old) == Own::None && crate::descriptor::stage::of_ended_set(word) {
            tablefill::add(N::CarrySetEnded, 1);
            return;
        }
        tablefill::add(N::CarryDifferent, 1);
        static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::warn!(
                handle = format_args!("{handle:#x}"),
                word = format_args!("{word:#x}"),
                found = ?found.map(|w| format!("{w:#x}")),
                was_bytes,
                own = Own::of(old) as u32,
                record = ?record.map(|r| format!("i {:#x} generation {:#x} carried {:x?}", r.i, r.generation, r.carried)),
                quick = ?record.as_ref().and_then(crate::descriptor::stage::quick).map(|q| format!("{:#x} carried {}", q.index, q.carried)),
                "table lists: a list carries for a record another word than a build finds (the first 8 are said)"
            );
        }
    }

    /// The memory of a list's entry made readable for a stage that reads
    /// it, at a bind after the one that took its slot: `word` is the list's
    /// word for the record at `handle`, an entry its layout names as `kind`,
    /// and stands ([`Built`]). Whether nothing is owed at its next read, and
    /// for how long: the list's bits say its staged slot is ready
    /// ([`Seen`]), or `readable` gave a steady answer. The view is the one
    /// the record names, found with nothing taken or made: a staged view at
    /// the slot the record gives with one load (`stage::quick`), else the
    /// record's own view. `title`: as for [`State::list_entry`].
    fn read_entry(
        &mut self,
        list: &HostList,
        title: Option<u32>,
        word: u32,
        handle: u64,
        kind: ResourceType,
    ) -> Option<Lasts> {
        use crate::descriptor::stage;
        if title.is_none() {
            return Some(Lasts::List);
        }
        if let Some(r) = crate::descriptor::staged_record(handle)
            && let Some(q) = stage::quick(&r)
            && q.index == word
            && let Some(n) = stage::numbered(word)
        {
            if self.seen.named.test(n)
                && let Some(lasts) = self.seen.ready(list, n, kind, q.texture)
            {
                #[cfg(feature = "diagnostics")]
                self.repeat_checked(list, &r, !q.texture);
                count_view(Sight::Repeat);
                return Some(lasts);
            }
            if let Some(taken) = stage::find(&r, &self.live)
                && taken.index() == word
            {
                return match readable(list, kind, taken.view(), Some(&taken)) {
                    Some(steady) if self.seen.named.test(n) => {
                        self.seen.made_ready(list, n, steady);
                        Some(steady.lasts())
                    }
                    _ => None,
                };
            }
        }
        match crate::descriptor::view(handle) {
            Some(View::Constant(..)) | None => Some(Lasts::List),
            Some(view) => readable(list, kind, &view, None).map(Steady::lasts),
        }
    }

    /// The list at `at` (a root slot's of graphics or of compute, or a
    /// persistent table's), made empty where there is none yet.
    fn built_mut(&mut self, compute: bool, at: At) -> &mut Box<Built> {
        match at {
            At::Slot(slot) => &mut self.table_slots[usize::from(compute)][usize::from(slot)].built,
            At::Persistent(i) => {
                let pool = &mut self.built_pool;
                if crate::perf_flags::cpu_wave1() && (i as usize) < PERSISTENT_FAST {
                    let i = i as usize;
                    if self.persistent_fast.len() <= i {
                        self.persistent_fast.resize_with(i + 1, || None);
                    }
                    return self.persistent_fast[i].get_or_insert_with(|| pool.pop().unwrap_or_default());
                }
                self.persistent.entry(i).or_insert_with(|| pool.pop().unwrap_or_default())
            }
        }
    }

    /// The list at `at` if [`State::built_mut`] has made it, with none made.
    fn built_opt(&self, compute: bool, at: At) -> Option<&Built> {
        match at {
            At::Slot(slot) => self.table_slots[usize::from(compute)].get(usize::from(slot)).map(|s| &*s.built),
            At::Persistent(i) => match self.persistent_fast.get(i as usize) {
                Some(Some(b)) => Some(b),
                _ => self.persistent.get(&i).map(|b| &**b),
            },
        }
    }

    /// The list at `at`, which [`State::built_mut`] has made.
    fn built_ref(&self, compute: bool, at: At) -> &Built {
        match at {
            At::Slot(slot) => &self.table_slots[usize::from(compute)][usize::from(slot)].built,
            At::Persistent(i) => match self.persistent_fast.get(i as usize) {
                Some(Some(b)) => b,
                _ => &self.persistent[&i],
            },
        }
    }

    /// Room for `n` words of lists in `list`'s scratch memory: the chunk
    /// they lie in (its buffer, as a number), their byte offset there and
    /// their CPU address. The chunk's raw view, what a stage reads its
    /// lists through (`t<SLOT_TABLES>`), is made at a single slot of the
    /// list's own when a list first lies in the chunk. None without scratch
    /// memory, a free slot or a readable view of the chunk.
    fn place(
        &mut self,
        list: &HostList,
        heap_key: usize,
        host: &crate::descriptor::host::HostHeap,
        n: usize,
    ) -> Option<(usize, u64, *mut u32)> {
        // (The chunk's buffer is lent for this call, not counted: the list
        // holds the chunk until its reset, `HostList::scratch_words`.)
        let Some((buffer, offset, _, to)) = list.scratch_words(n) else {
            once!("draw: dropped, no scratch memory for a stage's table lists");
            return None;
        };
        let chunk = buffer.as_raw() as usize;
        if !self.list_views.contains_key(&(heap_key, chunk)) {
            let view = self.single(heap_key, host)?;
            // SAFETY: a live buffer.
            let width = unsafe { buffer.GetDesc() }.Width;
            if host.raw_at(view, &buffer, 0, width).is_none()
                && crate::perf_flags::srv_refusal_fix()
            {
                self.singles.1.push(view);
                return None;
            }
            self.list_views.insert((heap_key, chunk), view);
        }
        Some((chunk, offset, to.cast()))
    }

    /// `words` written into `list`'s scratch memory ([`State::place`]):
    /// their chunk and byte offset.
    fn put(
        &mut self,
        list: &HostList,
        heap_key: usize,
        host: &crate::descriptor::host::HostHeap,
        words: &[u32],
    ) -> Option<(usize, u64)> {
        let (chunk, offset, to) = self.place(list, heap_key, host, words.len())?;
        // SAFETY: room for these words of the list's scratch memory, which
        // nothing else writes.
        unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), to, words.len()) };
        Some((chunk, offset))
    }

    /// The word a table's list holds for the record at `handle`, an entry
    /// its layout names as `kind`: the host view slot of its staged view; a
    /// single slot of the list's own for a view not staged here; the null
    /// slot for no view. For a constant view, where its constants lie: their
    /// offset in the heap view, or a single slot of the list's own made a
    /// raw view of them ([`table_constants`]). `read`: the binding stage
    /// reads the entry, and the view's memory is made readable for `kind`.
    /// The entry says whether that work is owed at its next read by a
    /// stage: unless the list's bits say its staged slot is ready
    /// ([`Seen`]), or `readable` gave a steady answer for a view at a slot
    /// of the list's own; and how long the work done stands ([`Lasts`]). A
    /// constant view's place owes nothing while the list stands: its bytes
    /// were asked for when it was made. None if a single slot is needed and
    /// none is free. `title`: the index of the record's descriptor in its
    /// heap, none past the heap's end (the caller's [`entries_in`]).
    ///
    /// `kept`: at a walk again of a list, the entry's word as built when it
    /// is the list's own ([`Own`]): taken again where the record still asks
    /// for that kind of word, with its view's memory made readable again and
    /// nothing made.
    ///
    /// A staged slot the list named already whose view the list made
    /// readable with nothing left to do ([`Seen`]) is named with no more
    /// work: its record's slot is found with one load
    /// (`crate::descriptor::stage::quick`). Otherwise the view is taken
    /// (found, or made now; nothing is held for it, [`State::live`]) and
    /// made readable.
    #[allow(clippy::too_many_arguments)]
    fn list_entry(
        &mut self,
        list: &HostList,
        title: Option<u32>,
        host: &crate::descriptor::host::HostHeap,
        heap_key: usize,
        staged_here: bool,
        handle: u64,
        kind: ResourceType,
        read: bool,
        bounded: bool,
        kept: Option<(Own, u32)>,
    ) -> Option<Entry> {
        use crate::descriptor::stage::{self, Found, Got};
        #[cfg(feature = "diagnostics")]
        use crate::descriptor::host::drawstat;
        let count = |_what: usize| {
            #[cfg(feature = "diagnostics")]
            drawstat::add(_what, 1);
        };
        #[cfg(feature = "diagnostics")]
        let (staged_kind, constant_kind, single_kind, null_kind, elsewhere_kind) =
            (drawstat::LIST_STAGED, drawstat::LIST_CONSTANT, drawstat::LIST_SINGLE, drawstat::LIST_NULL, drawstat::LIST_ELSEWHERE);
        #[cfg(feature = "diagnostics")]
        let constant_made_kind = drawstat::CONSTANTS_MADE;
        #[cfg(not(feature = "diagnostics"))]
        let (staged_kind, constant_kind, single_kind, null_kind, elsewhere_kind, constant_made_kind) = (0, 0, 0, 0, 0, 0);
        // The word kept for the entry, if it was of this kind.
        let kept_as = |own: Own| kept.and_then(|(was, word)| (was == own).then_some(word));
        // Diagnostics: an entry the layout names as constants whose record
        // is another view's (the stage reads that view's slot as a raw view
        // of constants).
        let as_constants = || {
            #[cfg(feature = "diagnostics")]
            drawstat::add(drawstat::CONSTANTS_OTHER_RECORD, u64::from(kind == ResourceType::Cbv));
        };
        if title.is_none() {
            count(null_kind);
            return Some(Entry { word: host.title_null(), owed: false, lasts: Lasts::List, own: Own::None });
        }
        let record = crate::descriptor::staged_record(handle);
        // Named by the list already, with nothing left to make readable (or
        // nothing to make readable now: the stage does not read it).
        if staged_here
            && let Some(r) = &record
            && let Some(q) = stage::quick(r)
            && let Some(n) = stage::numbered(q.index)
            && self.seen.named.test(n)
        {
            let ready = self.seen.ready(list, n, kind, q.texture);
            if ready.is_some() || !read {
                #[cfg(feature = "diagnostics")]
                self.repeat_checked(list, r, read && !q.texture);
                count_view(if q.carried { Sight::Carried } else { Sight::Table });
                count_view(Sight::Repeat);
                count(staged_kind);
                as_constants();
                let lasts = ready.unwrap_or(Lasts::Counts);
                return Some(Entry { word: q.index, owed: ready.is_none(), lasts, own: Own::None });
            }
        }
        // What follows a view's slot: its memory made readable if the stage
        // reads the entry.
        let after = |view: &View, staged: Option<&stage::Taken>| {
            if read { readable(list, kind, view, staged) } else { None }
        };
        // A buffer view the stage reads left null: counted by why for the
        // stage's program (`crate::nullviews`).
        #[cfg(feature = "diagnostics")]
        crate::nullviews::clear();
        let null_read = |_view: &View| {
            #[cfg(feature = "diagnostics")]
            if read {
                crate::nullviews::note(crate::nullviews::buffer_why(crate::nullviews::last()), 0, 0, _view);
            }
        };
        let view = match record {
            Some(r) if staged_here => match stage::take(&r, &self.live) {
                Got::Staged(taken) => {
                    // What its making noted (a structured view read raw).
                    #[cfg(feature = "diagnostics")]
                    let why = taken.why();
                    #[cfg(not(feature = "diagnostics"))]
                    let why = 0;
                    #[cfg(feature = "diagnostics")]
                    if read {
                        crate::nullviews::note(crate::nullviews::buffer_why(why), 0, 0, taken.view());
                    }
                    let index = taken.index();
                    let n = stage::numbered(index);
                    count_view(match (taken.made, taken.found) {
                        (true, _) => Sight::Made,
                        (false, Found::Table) => Sight::Table,
                        (false, Found::Carried) => Sight::Carried,
                        (false, Found::Fallback) => Sight::Fallback,
                    });
                    match n {
                        Some(n) if self.seen.named.test(n) => count_view(Sight::Repeat),
                        _ => {
                            count_view(Sight::First);
                            if let Some(n) = n {
                                self.seen.named.set(n);
                            }
                        }
                    }
                    let texture = crate::descriptor::host::is_texture_view(taken.view());
                    // (A view whose making noted something is made
                    // readable at every use: the note is counted so.)
                    if !n.is_some_and(|n| self.seen.ready(list, n, kind, texture).is_some())
                        && let Some(steady) = after(taken.view(), Some(&taken))
                        && let Some(n) = n
                        && why == 0
                    {
                        self.seen.made_ready(list, n, steady);
                    }
                    // Owed at its next read unless the list's bits say the
                    // slot is ready for the kind.
                    let ready = n.and_then(|n| self.seen.ready(list, n, kind, texture));
                    count(staged_kind);
                    as_constants();
                    let lasts = ready.unwrap_or(Lasts::Counts);
                    return Some(Entry { word: index, owed: ready.is_none(), lasts, own: Own::None });
                }
                Got::Direct(view) | Got::Other(view) => Some(view),
                Got::Refused(view) => {
                    null_read(&view);
                    let index = match kept_as(Own::Refused) {
                        Some(index) => index,
                        None => {
                            let index = self.single(heap_key, host)?;
                            host.make_null_for(index, &view);
                            index
                        }
                    };
                    let steady = after(&view, None);
                    count(single_kind);
                    as_constants();
                    return Some(Entry { word: index, owed: steady.is_none(), lasts: lasts_of(steady), own: Own::Refused });
                }
                Got::Gone => None,
            },
            _ => {
                let view = crate::descriptor::view(handle);
                if record.is_some() && view.as_ref().is_some_and(|v| !matches!(v, View::Constant(..))) {
                    count(elsewhere_kind);
                }
                view
            }
        };
        let constants = |word: u32| Some(Entry { word, owed: false, lasts: Lasts::List, own: Own::Place });
        // A constant view's place, kept: its bytes were asked for when it was
        // made. A word read through the title heap view is not kept for an
        // entry whose reads leave its descriptor size (`bounded`): it must go
        // through a raw view of the exact bytes instead.
        if matches!(view, Some(View::Constant(..)))
            && let Some(word) = kept_as(Own::Place)
            && !(bounded && word & larp_shader::emit::CONSTANTS_IN_HEAP != 0)
        {
            count(constant_kind);
            return constants(word);
        }
        match view {
            // The null constant view (no address, or no bytes): the
            // console's view of no bytes reads zeros, so does the raw view
            // the shader reads it through. (A raw view of its scratch would
            // hold no fewer than four bytes, which no fill writes.)
            Some(View::Constant(address, size)) if address == 0 || size == 0 => {
                let index = self.null_constants(heap_key, host)?;
                count(constant_kind);
                #[cfg(feature = "diagnostics")]
                if !crate::perf_flags::srv_refusal_fix() {
                    // With the fix on, `null_constants` counts itself.
                    drawstat::add(drawstat::CONSTANTS_NULL, 1);
                }
                constants(index)
            }
            // A constant view: where its constants lie, for the shader's
            // raw loads (`larp_shader::emit::SLOT_TABLES`).
            Some(View::Constant(address, size)) => match table_constants(list, host, &mut self.memo, address, size, bounded) {
                Some(Constants::InHeap(units)) => {
                    count(constant_kind);
                    // Diagnostics: the bytes kept for the compare once the
                    // list has run (`crate::constcheck`); and an entry the
                    // layout names as another kind of view, which reads the
                    // null slot for this dword.
                    #[cfg(feature = "diagnostics")]
                    {
                        list.heap_constants(address, size, self.pipeline);
                        drawstat::add(drawstat::CONSTANTS_OTHER_KIND, u64::from(kind != ResourceType::Cbv));
                    }
                    constants(larp_shader::emit::CONSTANTS_IN_HEAP | units)
                }
                Some(Constants::At(buffer, offset)) => {
                    let index = if crate::perf_flags::srv_refusal_fix() {
                        self.constant_slot(heap_key, host, &buffer, offset, size)?
                    } else {
                        let index = self.single(heap_key, host)?;
                        // (With the room a constant buffer view of them had:
                        // each source holds them on 256 bytes, or with the
                        // bounds fix on only the view's actual bytes.)
                        host.raw_at(index, &buffer, offset, constant_raw_len(size));
                        index
                    };
                    count(constant_kind);
                    #[cfg(not(feature = "diagnostics"))]
                    let _ = constant_made_kind;
                    #[cfg(feature = "diagnostics")]
                    if !crate::perf_flags::srv_refusal_fix() {
                        // With the fix on, `constant_slot` counts itself.
                        count(constant_made_kind);
                    }
                    constants(index)
                }
                None => {
                    count(null_kind);
                    Some(Entry { word: host.title_null(), owed: false, lasts: Lasts::List, own: Own::None })
                }
            },
            Some(view) => {
                let index = match kept_as(Own::View) {
                    Some(index) => index,
                    None => {
                        let index = self.single(heap_key, host)?;
                        let (resource, lease) = crate::directslab::capture_view_lease(|| host.make_held(index, &view));
                        if let Some(resource) = resource {
                            self.held.push(HeldResource(resource, lease));
                        }
                        index
                    }
                };
                null_read(&view);
                let steady = after(&view, None);
                count(single_kind);
                as_constants();
                Some(Entry { word: index, owed: steady.is_none(), lasts: lasts_of(steady), own: Own::View })
            }
            None => {
                once!("table entry: one its layout names holds no view, it is given the null slot");
                count(null_kind);
                Some(Entry { word: host.title_null(), owed: false, lasts: Lasts::List, own: Own::None })
            }
        }
    }

    /// A list's entry for the view whose record is at `handle`, made in a
    /// single slot of the stage's own list, for a stage whose program takes
    /// as a slot alone an entry named by its bytes' place ([`bytes_word`],
    /// `slot_views`); the view's
    /// memory made readable as `kind`, the layout's class of the entry. The
    /// null slot where the record names no view; None if no single slot is
    /// free.
    fn view_entry(
        &mut self,
        list: &HostList,
        host: &crate::descriptor::host::HostHeap,
        heap_key: usize,
        handle: u64,
        kind: ResourceType,
    ) -> Option<u32> {
        let Some(view) = crate::descriptor::view(handle) else {
            return Some(host.title_null());
        };
        // `LARP_VODKA_BYTE_VIEWS`: the record's view made in a slot of this
        // list already is shown there again; the use itself is still made
        // readable (`readable`) each time.
        let key = crate::perf_flags::vodka_byte_views().then(|| {
            let kind_tag = match kind {
                ResourceType::Srv => 0u8,
                ResourceType::Uav => 1,
                ResourceType::Cbv => 2,
                _ => 3,
            };
            (heap_key, crate::descriptor::record_words(handle), kind_tag)
        });
        if let Some(&index) = key.as_ref().and_then(|k| self.byte_views.get(k)) {
            readable(list, kind, &view, None);
            return Some(index);
        }
        let index = self.single(heap_key, host)?;
        let (resource, lease) = crate::directslab::capture_view_lease(|| host.make_held(index, &view));
        if let Some(resource) = resource {
            self.held.push(HeldResource(resource, lease));
        }
        readable(list, kind, &view, None);
        crate::tablefill::add(crate::tablefill::N::ByteViews, 1);
        if let Some(key) = key {
            self.byte_views.insert(key, index);
        }
        Some(index)
    }

    /// A list's entry for `view`, at a place the shader moves halves
    /// through, shown as `twin`, its unsigned twin (`crate::halves`): a
    /// single slot of the stage's own list; the view's memory made readable
    /// as `kind`, the layout's class of the entry. None if no single slot is
    /// free.
    fn twin_entry(
        &mut self,
        list: &HostList,
        host: &crate::descriptor::host::HostHeap,
        heap_key: usize,
        view: &View,
        twin: &View,
        kind: ResourceType,
    ) -> Option<u32> {
        let index = self.single(heap_key, host)?;
        let (resource, lease) = crate::directslab::capture_view_lease(|| host.make_held(index, twin));
        if let Some(resource) = resource {
            self.held.push(HeldResource(resource, lease));
        }
        readable(list, kind, view, None);
        crate::halves::add(crate::halves::N::Twins, 1);
        Some(index)
    }

    /// Diagnostics builds, at an entry of
    /// record `r` named with no more work as a staged slot: (`refreshed`: a
    /// buffer view made readable) the list has its refresh, or holds its
    /// copy whose card buffer is the layer's; of a buffer object's copy, if
    /// no write lock on an object opened since the bind's count ([`Seen`])
    /// and one on this object is open, the list noted its use under the open
    /// lock (the lock was open at the ask the slot's bit stands on).
    #[cfg(feature = "diagnostics")]
    fn repeat_checked(&self, list: &HostList, r: &crate::descriptor::Record, refreshed: bool) {
        use crate::descriptor::host::drawstat;
        drawstat::add(drawstat::REPEAT_COMPARED, 1);
        let Some(taken) = crate::descriptor::stage::find(r, &self.live) else {
            return;
        };
        let Some(((shadow, address, len), _, _)) = taken.answer().filter(|_| refreshed) else {
            return;
        };
        if !shadow.refresh_asked(list, address, len) {
            repeat_differs("a staged buffer view's refresh or its copy's hold", address, list.refresh_key().1);
        }
        if let Some(object) = shadow.object()
            && object.in_class()
            && self.seen.opened == crate::bufobj::opened()
            && object.lock_open()
            && !list.noted_open_use(object)
        {
            repeat_differs("a buffer object's use under an open write lock", address, self.seen.opened);
        }
    }

    /// A refused view reads zeros for this entry. The rest of the table
    /// is still usable, unlike a refused view of the list itself.
    fn constant_slot(
        &mut self,
        heap_key: usize,
        host: &crate::descriptor::host::HostHeap,
        buffer: &ID3D12Resource,
        offset: u64,
        size: u32,
    ) -> Option<u32> {
        let index = self.single(heap_key, host)?;
        // Each source holds the constants on 256 bytes; with the bounds fix
        // on the raw view is the view's actual descriptor size instead so a
        // read past it returns zero, as the console's range check does.
        let len = constant_raw_len(size);
        if host.raw_at(index, buffer, offset, len).is_none()
            && crate::perf_flags::srv_refusal_fix()
        {
            // Return the unpublished slot first, even if it was the last one.
            self.singles.1.push(index);
            return self.null_constants(heap_key, host);
        }
        #[cfg(feature = "diagnostics")]
        crate::descriptor::host::drawstat::add(crate::descriptor::host::drawstat::CONSTANTS_MADE, 1);
        Some(index)
    }

    /// The slot of the list's own, in the view heap `heap_key`, that reads
    /// zeros as a raw view: what a table's null constant view is read
    /// through. Made at the list's first such entry, held with its other
    /// dynamic slots; kept in `list_views` under no chunk.
    fn null_constants(&mut self, heap_key: usize, host: &crate::descriptor::host::HostHeap) -> Option<u32> {
        #[cfg(feature = "diagnostics")]
        if crate::perf_flags::srv_refusal_fix() {
            crate::descriptor::host::drawstat::add(crate::descriptor::host::drawstat::CONSTANTS_NULL, 1);
        }
        if let Some(&index) = self.list_views.get(&(heap_key, 0)) {
            return Some(index);
        }
        let index = self.single(heap_key, host)?;
        host.null_raw_at(index);
        self.list_views.insert((heap_key, 0), index);
        Some(index)
    }

    /// A single dynamic slot of the view heap `heap_key`
    /// for this list, taken [`SINGLES_AT_ONCE`] at a time and held with the
    /// list's other dynamic slots until its submission has run.
    fn single(&mut self, heap_key: usize, host: &crate::descriptor::host::HostHeap) -> Option<u32> {
        if self.singles.0 != heap_key {
            self.singles = (heap_key, Vec::new());
        }
        if let Some(index) = self.singles.1.pop() {
            return Some(index);
        }
        let (first, n) = match host.dynamic(SINGLES_AT_ONCE) {
            Some(first) => (first, SINGLES_AT_ONCE),
            None => (host.dynamic(1)?, 1),
        };
        self.dynamic.push((heap_key, first, n));
        #[cfg(feature = "diagnostics")]
        crate::descriptor::host::drawstat::add(crate::descriptor::host::drawstat::LIST_SINGLES, u64::from(n));
        self.singles.1.extend((first + 1..first + n).rev());
        Some(first)
    }

    /// The first draws, at debug level: what they bind and read
    /// (diagnostics builds).
    #[cfg(feature = "diagnostics")]
    fn trace(&self, kind: &str, count: u32, first: u32) {
        static TRACED: AtomicU64 = AtomicU64::new(0);
        if !tracing::enabled!(tracing::Level::DEBUG) {
            return;
        }
        let listed = crate::capture::listed(crate::queue::presented() + 1);
        let logged = listed || TRACED.fetch_add(1, Ordering::Relaxed) < 64;
        let targets: Vec<String> = self
            .targets
            .iter()
            .filter_map(|&t| crate::resource::host_made(t as This))
            .map(|t| {
                // SAFETY: a live resource.
                let d = unsafe { t.GetDesc() };
                format!("{}x{} f{}", d.Width, d.Height, d.Format.0)
            })
            .collect();
        let v = self.vertex[0];
        let line = format!(
            "{kind} {count} from {first} topology {} pipeline {:#x} targets {targets:?} vb {:#x}+{} stride {} reads {:?}",
            self.topology,
            self.pipeline,
            v.address,
            v.size,
            v.stride,
            self.reads(false)
        );
        if logged {
            tracing::debug!("draw {line}");
        }
        let mut frame = FRAME.lock().unwrap_or_else(|e| e.into_inner());
        if frame.len() < 256 {
            frame.push(line);
        }
    }

    /// What a draw's shaders read, one line per used resource (diagnostics
    /// builds).
    #[cfg(feature = "diagnostics")]
    fn reads(&self, compute: bool) -> Vec<String> {
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            return vec!["no host pipeline".into()];
        };
        let mut out = Vec::new();
        for stage in &p.stages {
            let t = stage.translated();
            for u in &t.used {
                let what = match (u.root, self.roots_ref(compute).get(usize::from(u.slot))) {
                    (RootType::Table, Some(Root::Table(table))) => {
                        let handle = table + u64::from(u.table_offset_dwords) * 4;
                        describe(crate::descriptor::view(handle).as_ref())
                    }
                    (root, _) => format!("{root:?}"),
                };
                out.push(format!(
                    "{} {:?} s{}+{}: {what}",
                    stage.shader.hash, u.kind, u.slot, u.table_offset_dwords
                ));
            }
        }
        out
    }

    pub(crate) fn draw(
        &mut self,
        list: &HostList,
        vertices: u32,
        instances: u32,
        first: u32,
        first_instance: u32,
    ) {
        if self.masked_out() {
            return;
        }
        #[cfg(feature = "diagnostics")]
        self.trace("draw", vertices, first);
        let ready = self.prepare(list, false);
        // A pipeline with the rectangle geometry stage draws the title's
        // vertices as they are; any other gets its rectangles expanded.
        let rects = self.topology == RECTANGLES && !self.completes_rects();
        let ran = ready && (!rects || self.rectangles(list, vertices, first));
        if rects {
            // (the expansion set vertex buffers of its own on the host list)
            self.input_vertex = None;
            self.ia_mirror.forget();
        }
        if ran {
            // Rectangles were expanded into their own vertex buffers.
            let (count, from) = if rects {
                (vertices / 3 * 6, 0)
            } else {
                (vertices, first)
            };
            #[cfg(feature = "diagnostics")]
            list.note_op(|| self.op_text(format!("draw {count}x{instances}"), false));
            #[cfg(not(feature = "diagnostics"))]
            list.note_program(|| self.program_text("draw"));
            #[cfg(feature = "diagnostics")]
            self.draw_bytes(list, None);
            #[cfg(feature = "diagnostics")]
            let cells = self.cells_before(list);
            #[cfg(feature = "diagnostics")]
            let recorded =
                self.record_before(list, false, || format!("draw {count}x{instances} from {from} instance {first_instance}"));
            // SAFETY: an open list with everything set.
            unsafe {
                list.list
                    .DrawInstanced(count, instances, from, first_instance)
            };
            #[cfg(feature = "diagnostics")]
            crate::passrec::after(list, recorded);
            #[cfg(feature = "diagnostics")]
            self.cells_after(list, cells);
            #[cfg(feature = "diagnostics")]
            self.note_views(list, false, None);
            if crate::rrraw::armed()
                && vertices == 3
                && instances == 1
                && let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This)
            {
                self.raw_trace_drawn(list, p);
            }
            count_drawn();
            self.after_composite(list);
        }
        self.queried(list, ran);
        if !ran {
            note_dropped();
            #[cfg(feature = "diagnostics")]
            dropped(self.pipeline);
        }
    }

    /// A title draw on `list`, recorded on the host if `ran`: the title's
    /// occlusion queries open there note it (`crate::query::drawn`), with
    /// the host pipeline's depth, stencil and blend state and the targets
    /// it drew into (diagnostics).
    pub(crate) fn queried(&self, list: &HostList, ran: bool) {
        if !list.queries().open() {
            return;
        }
        crate::query::drawn(list, ran, || match crate::pipeline::host_pipeline(self.pipeline as This) {
            Some(p) if ran => format!(
                "{}; {} colour targets, depth target {}",
                if p.state.is_empty() { "no state" } else { &p.state },
                self.targets.len(),
                self.depth != 0
            ),
            _ => "not drawn".to_owned(),
        });
    }

    /// Whether the bound pipeline completes rectangles itself, in the
    /// geometry stage rectangle pipelines get (`HostPipeline::rects`).
    fn completes_rects(&self) -> bool {
        crate::pipeline::host_pipeline(self.pipeline as This).is_some_and(|p| p.rects)
    }

    /// Binds vertex buffers holding the rectangles of vertices `first..first
    /// + count` as triangles, made when the list is submitted.
    fn rectangles(&self, list: &HostList, count: u32, first: u32) -> bool {
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            return false;
        };
        let rects = u64::from(count / 3);
        for slot in 0..32 {
            let elements: Vec<(u32, u32)> = p
                .inputs
                .iter()
                .filter(|e| e.slot == slot && !e.per_instance)
                .map(|e| (e.offset, e.format))
                .collect();
            if elements.is_empty() {
                continue;
            }
            let v = self.vertex[slot as usize];
            let stride = u64::from(v.stride);
            let from = v.address + u64::from(first) * stride;
            // A product that overflows u64 is refused, not wrapped: a
            // wrapped size would hand the GPU a tiny buffer for a huge
            // draw.
            let (Some(vertex_len), Some(scratch_len)) =
                (rects_scratch_len(rects, 3, stride), rects_scratch_len(rects, 6, stride))
            else {
                once!(slot, "rectangles: scratch size overflows, not drawn");
                return false;
            };
            // The view's `SizeInBytes` is u32: a scratch that does not fit
            // in u32 would truncate there, so the view would not describe
            // the bytes the CPU filled. Refused before any allocation.
            if scratch_len > u64::from(u32::MAX) {
                once!(slot, "rectangles: scratch size exceeds u32, not drawn");
                return false;
            }
            if v.address == 0
                || stride == 0
                || !vertices_fit(first, count, stride, u64::from(v.size))
                || crate::shadow::find(from, vertex_len).is_none()
            {
                once!(slot, "rectangles: vertices outside their buffer, not drawn");
                return false;
            }
            // Vertices in memory the GPU owns: title memory there holds
            // nothing (said once, counted).
            if crate::regions::touches_owned(from as usize, vertex_len as usize) {
                crate::regions::refused(crate::regions::Refused::Rects, from as usize, vertex_len as usize);
                return false;
            }
            let Some((gpu, to)) = list.scratch(scratch_len) else {
                return false;
            };
            // A piece's address is not memory: its system copy is read
            // (`crate::pieces`).
            let address = from;
            let (from, piece) = crate::pieces::readable_live(from, vertex_len, crate::pieces::Reader::Rects);
            // No live piece behind a piece's address: nothing to read.
            if crate::pieces::holds(from, 1) {
                once!(slot, "rectangles: vertices at a piece's address with no piece, not drawn");
                return false;
            }
            // A piece's system copy lies in the streaming allocator's arena,
            // whose blocks' pages are decommitted at their release
            // (`crate::pager`), which nothing orders with the submission
            // that reads them.
            let system_copy = from != address;
            // `LARP_RECT_PIECE_LIVE`: the read also checks that the piece is
            // still the one looked up, and holds its release off through the copy.
            let live = piece.filter(|_| system_copy && crate::perf_flags::rect_piece_live());
            let (from, to, stride) = (from as usize, to as usize, stride as usize);
            let n = rects as usize;
            list.defer_host_read(from as *const u8, n * 3 * stride, move || {
                // The vertices are read in place, at submission: no change
                // of mapping under the read (see
                // `crate::watch::title_memory_reading`).
                let _mapped = crate::watch::title_memory_reading(from, n * 3 * stride);
                // SAFETY: the scratch memory is the list's.
                let dst = unsafe { std::slice::from_raw_parts_mut(to as *mut u8, n * 6 * stride) };
                if system_copy {
                    // A piece's system copy may be gone by now: copied with
                    // a read that fails instead of faulting. Gone, the
                    // vertices are zeros: every vertex the same, triangles
                    // of no area, nothing drawn (but by a vertex shader
                    // that places vertices by `SV_VertexID`).
                    let mut src = vec![0u8; n * 3 * stride];
                    let len = src.len();
                    let copied = match live {
                        Some(piece) => piece.read(from, len, || {
                            crate::safecopy::copy_known(from as *const u8, src.as_mut_ptr(), len)
                        }) == Some(true),
                        None => crate::safecopy::copy_known(from as *const u8, src.as_mut_ptr(), len),
                    };
                    if copied {
                        crate::primitive::expand_rects(&src, dst, stride, &elements);
                    } else {
                        dst.fill(0);
                        crate::pieces::rects_gone();
                    }
                    return;
                }
                // SAFETY: the vertices lie in a title buffer (checked when
                // recorded).
                let src = unsafe { std::slice::from_raw_parts(from as *const u8, n * 3 * stride) };
                crate::primitive::expand_rects(src, dst, stride, &elements);
            });
            let view = D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: gpu,
                SizeInBytes: scratch_len as u32,
                StrideInBytes: v.stride,
            };
            // SAFETY: an open list; the view names live scratch memory.
            unsafe { list.list.IASetVertexBuffers(slot, Some(&[view])) };
        }
        true
    }

    pub(crate) fn draw_indexed(
        &mut self,
        list: &HostList,
        indices: u32,
        instances: u32,
        first: u32,
        base: i32,
        first_instance: u32,
    ) {
        if self.masked_out() {
            return;
        }
        #[cfg(feature = "diagnostics")]
        self.trace("indexed", indices, first);
        // Indexed rectangles are drawn by the rectangle geometry stage
        // alone (nothing expands them on the CPU).
        let lost = self.topology == RECTANGLES && !self.completes_rects();
        if lost {
            once!("rectangles: indexed ones not drawn");
        }
        let ran = !lost && self.prepare(list, true);
        if ran {
            #[cfg(feature = "diagnostics")]
            list.note_op(|| self.op_text(format!("indexed {indices}x{instances}"), false));
            #[cfg(not(feature = "diagnostics"))]
            list.note_program(|| self.program_text("indexed"));
            #[cfg(feature = "diagnostics")]
            self.draw_bytes(list, None);
            #[cfg(feature = "diagnostics")]
            let cells = self.cells_before(list);
            #[cfg(feature = "diagnostics")]
            let recorded = self.record_before(list, false, || {
                format!("indexed {indices}x{instances} from {first} base {base} instance {first_instance}")
            });
            // SAFETY: an open list with everything set.
            unsafe {
                list.list
                    .DrawIndexedInstanced(indices, instances, first, base, first_instance)
            };
            #[cfg(feature = "diagnostics")]
            crate::passrec::after(list, recorded);
            #[cfg(feature = "diagnostics")]
            self.cells_after(list, cells);
            #[cfg(feature = "diagnostics")]
            self.note_views(list, false, None);
            count_drawn();
            self.after_composite(list);
        }
        self.queried(list, ran);
        if !ran {
            note_dropped();
            #[cfg(feature = "diagnostics")]
            dropped(self.pipeline);
        }
    }
}

impl State {
    /// Resolves `(source_resource_id, Option<[refl_w, refl_h]>)` from the bound
    /// shader-visible view heap and compute root tables for `rrhit::RESOLVE`,
    /// verifying 32-byte slot alignment and checked heap bounds before
    /// fault-safe, stripe-coherent reads (ported from LMB v0.8.1).
    fn rr_resolve_lookup(&self) -> Option<(usize, Option<[f32; 2]>)> {
        let heap = match self.heaps[0] {
            0 => return None,
            h => crate::descriptor::heap(h as This),
        };
        let (heap_start, heap_end) = heap.checked_view_bounds()?;
        let own_memory = heap.owns_memory();
        let (slot, dwords) = crate::rrhit::VIEW;
        let Root::Table(base) = self.roots_ref(true).get(slot)? else {
            return None;
        };
        let view_handle = crate::rrhit::checked_descriptor_handle(*base, dwords, heap_start, heap_end)?;
        let view = crate::descriptor::view_safe(view_handle, own_memory)?;
        let view = crate::descriptor::host::placed_texture(&view).unwrap_or(view);
        let crate::descriptor::View::Shader(source, _) = view else {
            return None;
        };
        let cbv_refl_size = (|| {
            let (cb_slot, cb_dwords) = crate::rrhit::REFL_CBV;
            let Root::Table(cb_base) = self.roots_ref(true).get(cb_slot)? else {
                return None;
            };
            let cb_handle = crate::rrhit::checked_descriptor_handle(*cb_base, cb_dwords, heap_start, heap_end)?;
            let crate::descriptor::View::Constant(addr, size) =
                crate::descriptor::view_safe(cb_handle, own_memory)?
            else {
                return None;
            };
            crate::rrhit::read_cbv_refl_size(addr, size)
        })();
        Some((source, cbv_refl_size))
    }

    /// Resolves the pre-spatial hit-distance resource for
    /// `LARP_RR_HIT_SOURCE=prespatial` (`rrhit::SPATIAL`, slot `(1, 56)`),
    /// ported from LMB v0.8.1.
    fn rr_prespatial_lookup(&self) -> Option<usize> {
        let heap = match self.heaps[0] {
            0 => return None,
            h => crate::descriptor::heap(h as This),
        };
        let (heap_start, heap_end) = heap.checked_view_bounds()?;
        let own_memory = heap.owns_memory();
        let (slot, dwords) = crate::rrhit::PRESPATIAL_VIEW;
        let Root::Table(base) = self.roots_ref(true).get(slot)? else {
            return None;
        };
        let view_handle = crate::rrhit::checked_descriptor_handle(*base, dwords, heap_start, heap_end)?;
        let view = crate::descriptor::view_safe(view_handle, own_memory)?;
        let view = crate::descriptor::host::placed_texture(&view).unwrap_or(view);
        match view {
            crate::descriptor::View::Shader(source, _) | crate::descriptor::View::Unordered(source, _, _) => {
                Some(source)
            }
            _ => None,
        }
    }

    /// Captures the GPU-synchronous resolve camera for ray reconstruction
    /// (ported from LMB v0.8.1; this fork has no frame-generation synced
    /// camera, so `list` and `unconditional` are unused).
    fn capture_resolve_camera(&self, list: &HostList, rr_frame: Option<u64>, unconditional: bool) {
        let _ = (list, unconditional);
        if !crate::dlss::rr_active() {
            return;
        }
        let Some(camera) = self.rr_camera_lookup() else { return };
        crate::rrhit::note_camera(camera.rr, rr_frame.unwrap_or_else(crate::frame::current));
    }

    /// Reads the GPU camera CBV from resolve slot (1, 152) (ported from LMB
    /// v0.8.1).
    fn rr_camera_lookup(&self) -> Option<crate::rrhit::ResolveCamera> {
        let heap = match self.heaps[0] {
            0 => return None,
            h => crate::descriptor::heap(h as This),
        };
        let (heap_start, heap_end) = heap.checked_view_bounds()?;
        let own_memory = heap.owns_memory();
        let (slot, dwords) = crate::rrhit::CAMERA_CBV;
        let Root::Table(base) = self.roots_ref(true).get(slot)? else {
            return None;
        };
        let cb_handle = crate::rrhit::checked_descriptor_handle(*base, dwords, heap_start, heap_end)?;
        let view = crate::descriptor::view_safe(cb_handle, own_memory)?;
        let (addr, size) = match view {
            crate::descriptor::View::Constant(addr, size) => (addr, size),
            crate::descriptor::View::Placed(_, resource, desc) if resource[0] == 1 => {
                let sz = u64::from(resource[4]) | (u64::from(resource[5]) << 32);
                let a = u64::from(desc[10]) | (u64::from(desc[11]) << 32);
                (a, sz.min(u64::from(u32::MAX)) as u32)
            }
            _ => return None,
        };
        crate::rrhit::read_cbv_camera(addr, size)
    }

    /// Indirect execution of a one-argument signature of `kind` (PC
    /// numbering: 0 draw, 1 indexed draw, 2 dispatch, 10 mesh dispatch) with
    /// records `stride` bytes apart at title address `arguments`, and the
    /// record count at `count` if the title gives one: the GPU reads them
    /// from the buffer's host copy, where earlier dispatches may have
    /// written them. False if it cannot run on the host.
    pub(crate) fn execute_indirect(
        &mut self,
        list: &HostList,
        (kind, stride, max): (u32, u32, u32),
        arguments: u64,
        count: Option<u64>,
    ) -> bool {
        // If this is a wanted Ray Reconstruction temporal resolve dispatch, capture the
        // frame once at entry and invalidate on ANY early return (skip, missing args,
        // clamp/bind failure, or invalid heap/descriptor) so a same-frame guide cannot
        // linger (ported from LMB v0.8.1).
        struct RrResolveGuard(Option<u64>);
        impl Drop for RrResolveGuard {
            fn drop(&mut self) {
                if let Some(frame) = self.0 {
                    crate::rrhit::invalidate_for_frame(frame);
                }
            }
        }
        let rr_hit_source = crate::rrhit::hit_source();
        let rr_hit_shader = match rr_hit_source {
            crate::rrhit::HitSource::PostSpatial => crate::rrhit::RESOLVE,
            crate::rrhit::HitSource::PreSpatial => crate::rrhit::SPATIAL,
        };
        let mut rr_guard = RrResolveGuard(
            (kind == 2
                && crate::dlss::rr_active()
                && crate::rrhit::wanted()
                && crate::pipeline::first_program_is(self.pipeline as This, rr_hit_shader))
            .then(crate::frame::current),
        );
        // Skip before the argument clamp can mutate the indirect buffer.
        if crate::pipeline::is_skipped(self.pipeline as This) {
            #[cfg(feature = "diagnostics")]
            crate::pipeline::note_drop(self.pipeline as This);
            return false;
        }
        if crate::pipeline::is_builder(self.pipeline as This) {
            return false;
        }
        const DRAW: u32 = 0;
        const INDEXED: u32 = 1;
        const DISPATCH: u32 = 2;
        const MESH: u32 = 10;
        // (done: nothing of it exists)
        if kind != DISPATCH && self.masked_out() {
            return true;
        }
        #[cfg(feature = "diagnostics")]
        let why = |what: &str| crate::pipeline::note_why(format!("indirect kind {kind}: {what}"));
        #[cfg(not(feature = "diagnostics"))]
        let why = |_: &str| {};
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            #[cfg(feature = "diagnostics")]
            crate::pipeline::note_drop(self.pipeline as This);
            if kind == DISPATCH
                && let Some(shaders) = crate::pipeline::refused(self.pipeline as This)
            {
                crate::indirect::guard(&shaders);
            }
            return false;
        };
        // Indirect rectangles (the title's tiled lighting, 256
        // indirect draws a frame, makes their corners from the vertex
        // number) are completed by the pipeline's geometry stage: the
        // arguments stay the title's, three vertices a rectangle. They
        // cannot be expanded on the CPU, which does not know their count.
        // shortcut: in a pipeline without that stage, a rectangle with no
        // per-vertex inputs is drawn as its first triangle (three vertices,
        // half of it), and one with vertex buffers is not drawn.
        let made_rects = !p.rects
            && kind == DRAW
            && self.topology == RECTANGLES
            && !p.inputs.iter().any(|e| !e.per_instance);
        if made_rects {
            once!("rectangles: indirect ones without vertex inputs drawn as their first triangle");
        }
        let matches_kind = match kind {
            DRAW | INDEXED => {
                (self.topology != RECTANGLES || made_rects || p.rects) && !p.compute && !p.mesh
            }
            MESH => !p.compute && p.mesh,
            DISPATCH => p.compute,
            _ => false,
        };
        if !matches_kind {
            why(&format!(
                "pipeline mismatch (compute {}, mesh {}, topology {})",
                p.compute, p.mesh, self.topology
            ));
            return false;
        }
        if kind == DISPATCH && p.hair_resolve {
            self.note_hair_tables();
        }
        let len = u64::from(stride) * u64::from(max.max(1));
        let Some(args) = self.memo.find(arguments, len, Asker::Indirect) else {
            why("arguments outside title buffers");
            return false;
        };
        let counter = match count {
            Some(at) => match self.memo.find(at, 4, Asker::Indirect) {
                Some(s) => Some((s, at)),
                None => {
                    why("count outside title buffers");
                    return false;
                }
            },
            None => None,
        };
        // A quad mask variant can link to a different pixel program, so
        // select the actual PSO before deciding which signatures to use.
        let selected = (kind == MESH).then(|| {
            self.restore_quad_scissors(list);
            self.quad_pipeline_hiding(p)
        });
        let replay = selected.and_then(|(p, _)| p.replay.as_deref());
        let (signature, replay) = if let Some(pipeline) = replay {
            use crate::pipeline::host::replay::{MAX_GROUPS, indirect::Plan};
            if max == 0 { return true; }
            let Some(plan) = pipeline.batches(MAX_GROUPS).and_then(|b| Plan::new(b, max, stride)) else {
                once!(max, stride, "compute mesh: invalid or excessive indirect work");
                return false;
            };
            (None, Some((pipeline, plan)))
        } else {
            let Some(signature) = host_signature(kind, stride) else {
                why("no host signature");
                return false;
            };
            (Some(signature), None)
        };
        let offset = args.offset(arguments);
        // A dispatch by a program that takes the number of its first group,
        // which may have more groups than the host runs in one dimension:
        // in parts if its program's record can pass that
        // (`crate::indirect::bounded` says no), else as the title made it.
        let based = if kind == DISPATCH && max == 1 && count.is_none() {
            group_base(p)
        } else {
            None
        };
        let exempt = based
            .and(p.stages.first())
            .and_then(|stage| crate::indirect::bounded(stage.shader.hash.as_str()));
        let parts = based
            .filter(|_| exempt.is_none())
            .zip(host_signature(DISPATCH, crate::indirect::PART_BYTES as u32));
        let (bounded, at) = {
            args.refresh(list, arguments, len, Ask::sized(Who::Indirect, len));
            if let Some((s, at)) = &counter {
                s.refresh(list, *at, 4, Ask::sized(Who::Indirect, 4));
            }
            // The title's own record is executed where it is, in its host
            // copy: an indirect execution as the title made it. By the
            // title's ordering a record holds what its writer put there when
            // it is executed (its barrier to execute-indirect after the
            // write, passed through, or its wait for the writer's value: a
            // barrier at the start of the host list after it, `crate::list`
            // `cut`), and the title bounds nothing itself;
            // a clamp pass per such
            // record changed the counts of none. The list's budget does not
            // apply to it. Records executed in parts are clamped: a clamp
            // binds a compute pipeline of its own and copies clamped active
            // records into a place of a scratch buffer.
            // (After a refused program's dispatch was dropped, every record is clamped:
            // `crate::indirect::guard`.)
            // The replay expands one record to several possible batches.
            // Bound the aggregate work once, before expanding it.
            let guarded = parts.is_none() && (replay.is_some() || crate::indirect::guarded());
            let unclamped = parts.is_none() && !guarded;
            let bounded = if parts.is_some() {
                crate::indirect::bound_split(list, (&args.buffer, offset))
            } else if guarded {
                let count = counter.as_ref().map(|(s, at)| (&s.buffer, s.offset(*at)));
                crate::indirect::bound(list, (&args.buffer, offset), count, (kind, stride, max))
            } else {
                Some((args.buffer.clone(), offset))
            };
            let Some((bounded, at)) = bounded else {
                why("not bounded (no clamp, or arguments not 4-byte aligned)");
                return false;
            };
            #[cfg(feature = "diagnostics")]
            note_based(exempt, parts.is_some().then_some(p));
            // Diagnostics: whether a record executed as made by its count's
            // bound asks more than the host runs.
            #[cfg(feature = "diagnostics")]
            let checked = exempt.is_some() && {
                let tag = p.stages.first().and_then(|s| u32::from_str_radix(s.shader.hash.get(..8)?, 16).ok());
                crate::indirect::record_check(list, (&bounded, at), tag.unwrap_or(u32::MAX))
            };
            #[cfg(not(feature = "diagnostics"))]
            let checked = false;
            // (A clamp or a check bound its own compute pipeline and root.)
            if !unclamped || checked {
                self.host_pipeline = 0;
                self.host_roots[1] = 0;
            }
            // Where the record is in what the execution reads: in the
            // scratch buffer, or in the host copy itself.
            (bounded, at)
        };
        let ran = match kind {
            DRAW | INDEXED => self.prepare(list, kind == INDEXED),
            MESH => selected.is_some_and(|(p, hide)| self.prepare_selected(list, false, p, hide)),
            DISPATCH => self.bind(list, p, true),
            _ => false,
        };
        if !ran {
            why("prepare failed");
            return false;
        }
        if kind == DISPATCH && crate::pipeline::first_program_is(self.pipeline as This, crate::rrhit::RESOLVE) {
            // A GPU-predicated resolve may produce nothing. Keep RR's existing
            // capture behavior.
            self.capture_resolve_camera(list, rr_guard.0, counter.is_none() && max == 1);
        }
        // Snapshot SpecularHitDistance for DLSS Ray Reconstruction.
        if let Some(frame) = rr_guard.0 {
            let lookup = match rr_hit_source {
                crate::rrhit::HitSource::PostSpatial => self.rr_resolve_lookup(),
                crate::rrhit::HitSource::PreSpatial => self.rr_prespatial_lookup().map(|s| (s, None)),
            };
            if let Some((source, cbv_refl_size)) = lookup {
                // Disarm guard: `rrhit::snapshot` owns invalidation on any failure path from here.
                rr_guard.0 = None;
                crate::rrhit::snapshot(list, source, cbv_refl_size, frame);
            } else {
                crate::rrhit::note_lookup_none(frame);
            }
        }
        drop(rr_guard);
        #[cfg(feature = "diagnostics")]
        list.note_op(|| {
            self.op_text(format!("indirect kind {kind} max {max} at {arguments:#x}"), kind == DISPATCH)
        });
        #[cfg(not(feature = "diagnostics"))]
        list.note_program(|| self.program_text("indirect"));
        #[cfg(feature = "diagnostics")]
        self.draw_bytes(
            list,
            Some(crate::capture::ByteView {
                label: "indirect arguments".to_owned(),
                address: arguments,
                len,
                note: format!("kind {kind}, {max} record(s) of {stride} bytes, as the execution reads them"),
                host: if parts.is_some() {
                    Err("clamped into the scratch buffer in parts: not read".to_owned())
                } else {
                    Ok((bounded.clone(), at, format!("copy {} {}", args.id(), args.placement()), len))
                },
            }),
        );
        #[cfg(feature = "diagnostics")]
        let cells = if kind == DISPATCH { None } else { self.cells_before(list) };
        #[cfg(feature = "diagnostics")]
        let recorded = self.record_before(list, kind == DISPATCH, || {
            format!("indirect kind {kind} max {max} stride {stride} at {arguments:#x}{}", if parts.is_some() { " in parts" } else { "" })
        });
        let raw_gate = if kind == DISPATCH && crate::rrraw::armed() {
            counter.as_ref().zip(p.raw_program()).and_then(|((counter, address), program)| {
                crate::rrraw::state::role_of(program)?;
                Some(if crate::rrraw::indirect::supported(program) {
                    crate::rrraw::indirect::prepare(list, &counter.buffer, counter.offset(*address))
                } else {
                    Err("the raw indirect program requires a known dispatch count")
                })
            })
        } else {
            None
        };
        let (count_resource, count_offset) = match raw_gate.as_ref() {
            Some(Ok(gate)) => (Some(gate.buffer()), 0),
            _ => (counter.as_ref().map(|(s, _)| &s.buffer), counter.as_ref().map_or(0, |(s, at)| s.offset(*at))),
        };
        let recorded_draw = if let Some((pipeline, plan)) = replay {
            let count = counter.as_ref().map(|(s, at)| (&s.buffer, s.offset(*at)));
            self.replay_indirect(list, pipeline, plan, (&bounded, at), count)
        } else if let Some(signature) = signature {
            // SAFETY: an open list with everything set; the scratch buffer and
            // host copies are kept alive by the list, and the signature is cached.
            unsafe {
                if let Some(((param, dword), signature)) = &parts {
                    crate::indirect::wide::execute(&list.list, signature, &bounded, at, *param, *dword);
                    self.sent.forget(true, *param);
                } else {
                    list.list.ExecuteIndirect(
                        &signature,
                        max,
                        &bounded,
                        at,
                        count_resource,
                        count_offset,
                    )
                }
            };
            true
        } else {
            false
        };
        #[cfg(feature = "diagnostics")]
        crate::passrec::after(list, recorded);
        #[cfg(feature = "diagnostics")]
        self.cells_after(list, cells);
        #[cfg(feature = "diagnostics")]
        self.note_views(list, kind == DISPATCH, Some(if parts.is_some() { None } else { Some((arguments, len)) }));
        if !recorded_draw {
            why("compute mesh recording failed");
            return false;
        }
        if kind == DISPATCH {
            count_dispatched();
            if crate::rrraw::armed() {
                match raw_gate {
                    Some(Ok(gate)) => gate.run(list, || self.raw_dispatched(list, p)),
                    Some(Err(why)) => {
                        if let (_, Some(frame)) = self.take_raw_binding() {
                            crate::rrraw::state::boot_refused(frame, why);
                        }
                    }
                    None if counter.is_none() => self.raw_dispatched(list, p),
                    None => {}
                }
            }
        } else {
            count_drawn();
        }
        true
    }
}

/// The thread groups that hold `threads` threads in each dimension of a
/// compute pipeline's program: each count divided by the console program's
/// group size, rounded up. The host starts every lane of the last group.
fn groups_of(p: &HostPipeline, threads: [u32; 3]) -> [u32; 3] {
    let Some(stage) = p.stages.first() else { return threads };
    let Some(group) = stage.translated().threads.filter(|g| !g.contains(&0)) else {
        once!(
            pipeline = %p.name,
            "dispatch: counted in threads, of a program without a thread-group size; the counts are dispatched as \
             groups"
        );
        return threads;
    };
    std::array::from_fn(|d| threads[d].div_ceil(group[d]))
}

/// Diagnostics: indirect dispatches of programs with a group base executed
/// as made, by [`crate::indirect::Bound`], and those split, by program.
#[cfg(feature = "diagnostics")]
static BASED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
#[cfg(feature = "diagnostics")]
static SPLIT_BY: std::sync::Mutex<Option<std::collections::HashMap<String, u64>>> = std::sync::Mutex::new(None);

/// Diagnostics: an indirect dispatch of a program with a group base,
/// executed as made by its count's bound (`exempt`), or split (`split`,
/// its pipeline).
#[cfg(feature = "diagnostics")]
fn note_based(exempt: Option<crate::indirect::Bound>, split: Option<&crate::pipeline::host::HostPipeline>) {
    if let Some(b) = exempt {
        BASED[b as usize].fetch_add(1, Ordering::Relaxed);
    }
    if let Some(p) = split {
        let hash = p.stages.first().map_or("?", |s| s.shader.hash.as_str());
        let mut by = SPLIT_BY.lock().unwrap_or_else(|e| e.into_inner());
        let by = by.get_or_insert_with(Default::default);
        match by.get_mut(hash) {
            Some(n) => *n += 1,
            None => {
                by.insert(hash.to_owned(), 1);
            }
        }
    }
}

/// The split lines (diagnostics): indirect dispatches of programs with a
/// group base, executed as made or in parts, and the check of those
/// executed as made, per frame.
#[cfg(feature = "diagnostics")]
fn split_report(frames: f64) {
    let [cpu, writer, screen, unread] = [0, 1, 2, 3].map(|i| BASED[i].swap(0, Ordering::Relaxed) as f64 / frames);
    let mut by: Vec<(String, u64)> =
        SPLIT_BY.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default().into_iter().collect();
    by.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let split = by.iter().map(|(_, n)| *n).sum::<u64>() as f64 / frames;
    let most: Vec<String> = by.iter().take(16).map(|(h, n)| format!("{h} {:.1}", *n as f64 / frames)).collect();
    tracing::debug!(
        "  indirect dispatches of programs that take their first group's number, per frame: {:.1} executed as the \
         title made them ({cpu:.1} bounded by the CPU's caps, {writer:.1} by their writer's groups, {screen:.1} by \
         the screen's tiles, {unread:.1} with no bound read and nothing read that passes the limit); {split:.1} \
         executed in two parts through our clamp pass ({} programs), by program, most first: {}",
        cpu + writer + screen + unread,
        by.len(),
        most.join(", "),
    );
    let asked = &crate::indirect::EXEMPT_ASKED;
    let [over, largest, tag] = [0, 1, 2].map(|i| asked[i].swap(0, Ordering::Relaxed));
    tracing::debug!(
        "  indirect records executed as made that asked more than 65,535 groups in a dimension (must be 0; a \
         program that does belongs in indirect.rs OVER): {:.1} per frame; the most groups in x one asked: \
         {largest}; a program one of them was of: {}",
        over as f64 / frames,
        if over == 0 { "none".to_owned() } else { format!("{tag:08x}") },
    );
}

/// Where a compute pipeline's program takes the number of its first thread
/// group (`larp_shader::emit::USER_GROUP_BASE`): the root parameter of
/// its user data and the dword in it.
fn group_base(p: &crate::pipeline::host::HostPipeline) -> Option<(u32, u32)> {
    let stage = p.stages.first().filter(|_| p.compute)?;
    let (param, _) = stage.user_data?;
    let base = RootType::Other(larp_shader::emit::USER_GROUP_BASE);
    let word = stage.translated().host.user_data.iter().find(|u| u.root == base)?;
    Some((param, word.index))
}

/// The host command signature for one argument of `kind` with records
/// `stride` bytes apart (no root arguments, so no root signature), made
/// once.
fn host_signature(kind: u32, stride: u32) -> Option<ID3D12CommandSignature> {
    type Made = Vec<((u32, u32), ID3D12CommandSignature)>;
    // Each thread keeps the ones it asked for: the lock is taken at a
    // thread's first ask of a kind only.
    thread_local! {
        static MINE: std::cell::RefCell<Made> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let mine = MINE.with_borrow(|m| m.iter().find(|(k, _)| *k == (kind, stride)).map(|(_, s)| s.clone()));
    if mine.is_some() {
        return mine;
    }
    let signature = host_signature_made(kind, stride)?;
    MINE.with_borrow_mut(|m| m.push(((kind, stride), signature.clone())));
    Some(signature)
}

/// [`host_signature`], from the signatures every thread shares.
fn host_signature_made(kind: u32, stride: u32) -> Option<ID3D12CommandSignature> {
    static MADE: std::sync::Mutex<Vec<((u32, u32), ID3D12CommandSignature)>> =
        std::sync::Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, s)) = made.iter().find(|(k, _)| *k == (kind, stride)) {
        return Some(s.clone());
    }
    let argument = D3D12_INDIRECT_ARGUMENT_DESC {
        Type: D3D12_INDIRECT_ARGUMENT_TYPE(kind as i32),
        ..Default::default()
    };
    let desc = D3D12_COMMAND_SIGNATURE_DESC {
        ByteStride: stride,
        NumArgumentDescs: 1,
        pArgumentDescs: &argument,
        NodeMask: 0,
    };
    let mut signature: Option<ID3D12CommandSignature> = None;
    // SAFETY: a description of one argument; no root arguments.
    let result = unsafe {
        crate::host::host()?.device.CreateCommandSignature(
            &desc,
            None::<&ID3D12RootSignature>,
            &mut signature,
        )
    };
    if let Err(e) = result {
        once!(error = %e, kind, stride, "host command signature: refused");
        return None;
    }
    let signature = signature?;
    #[cfg(feature = "diagnostics")]
    crate::passes::signature(&signature, kind);
    made.push(((kind, stride), signature.clone()));
    Some(signature)
}

/// For the table at `table`, the entries among the shader's half places
/// there (`halves`, their dwords, `HostShader::half_views`) whose view has
/// an unsigned twin (`crate::halves::twin`): (entry, view, twin). Each half
/// place's view is counted by its format (`crate::halves::looked`).
fn half_twins_into(
    heap: &crate::descriptor::Heap,
    live: &crate::descriptor::stage::Live,
    table: u64,
    halves: &[u32],
    twins: &mut Vec<(u32, View, View)>,
) {
    twins.clear();
    for &dword in halves {
        let k = dword / 8;
        let handle = table + u64::from(k) * 32;
        // (An entry past the heap's end has no record: the list names the null slot.)
        let view = if heap.index(handle).is_none() {
            None
        } else if let Some(r) = crate::descriptor::staged_record(handle)
            && let Some(taken) = crate::descriptor::stage::find(&r, live)
        {
            Some(taken.view().clone())
        } else {
            crate::descriptor::view(handle)
        };
        if let Some(twin) = crate::halves::looked(view.as_ref())
            && let Some(view) = view
            && !twins.iter().any(|w: &(u32, View, View)| w.0 == k)
        {
            twins.push((k, view, twin));
        }
    }
}

/// The kind a list's entry is made readable as: its class in the table's
/// layout ([`Built::entries`]).
fn entry_kind(entry: u32) -> ResourceType {
    match entry >> crate::tablefill::CLASS_SHIFT & 3 {
        crate::tablefill::SRV => ResourceType::Srv,
        crate::tablefill::UAV => ResourceType::Uav,
        _ => ResourceType::Cbv,
    }
}

/// The word of the table entry at `handle` if its record carries bytes of
/// the fed heap (`crate::descriptor::stage::carried_bytes`): their place in
/// the heap view (`larp_shader::emit::BYTES_IN_HEAP`), and the list's
/// read of them noted, as for a table's constants ([`table_constants`]):
/// they are complete before the list is closed, and its submission goes
/// behind their copies. No view is made and nothing is held; the word
/// stands while the list does. None for any other record, and for bytes the
/// heap view does not show on 16 bytes (or with no heap view): that entry
/// is a view like any other.
fn bytes_word(list: &HostList, host: &crate::descriptor::host::HostHeap, handle: u64) -> Option<u32> {
    let r = crate::descriptor::staged_record(handle)?;
    let (at, len) = crate::descriptor::stage::carried_bytes(&r)?;
    let units = host.heap_view(at, len)?;
    let copy = crate::heapfeed::copy_holding(at, u64::from(len))?;
    copy.refresh(list, at, u64::from(len), Ask::sized(Who::TableSrv, u64::from(len)));
    Some(larp_shader::emit::BYTES_IN_HEAP | units)
}

/// A list's entry (its index and class) with what a walk found: what its
/// word is ([`Own`]), whether its work is owed again ([`OWED`]) and how long
/// the work done stands ([`Lasts`]).
fn walked(entry: u32, found: &Entry) -> u32 {
    entry & !(3 << OWN_SHIFT | OWED | 3 << LASTS_SHIFT)
        | (found.own as u32) << OWN_SHIFT
        | if found.owed { OWED } else { 0 }
        | (found.lasts as u32) << LASTS_SHIFT
}

impl Built {
    /// Sets `owed` and `owing` by the entries that are [`OWED`].
    fn owe(&mut self) {
        self.owing.clear();
        self.owing.resize(self.words.len().div_ceil(64), 0);
        self.owed = 0;
        for &e in &self.entries {
            if e & OWED != 0 {
                let k = (e & crate::tablefill::INDEX) as usize;
                self.owing[k / 64] |= 1 << (k % 64);
                self.owed += 1;
            }
        }
    }

    /// Whether the entry at slot `k` of the table is owed.
    fn owes(&self, k: u32) -> bool {
        self.owing.get(k as usize / 64).is_some_and(|w| w & 1 << (k % 64) != 0)
    }
}

/// How long the work of `readable`'s answer stands; with none, it is owed
/// at every read.
fn lasts_of(steady: Option<Steady>) -> Lasts {
    steady.map_or(Lasts::Counts, Steady::lasts)
}

/// What a depth view does with its texture: `DEPTH_READ` if the view
/// writes no plane the format has (the title's read-only flags, with
/// which the host view is made), else `DEPTH_WRITE`
/// (`State::targets_used` notes each).
fn depth_state(texture: &ID3D12Resource, desc: Option<&D3D12_DEPTH_STENCIL_VIEW_DESC>) -> u32 {
    // D16_UNORM and D32_FLOAT: depth formats without a stencil plane.
    const ONE_PLANE: [i32; 2] = [55, 40];
    let Some(desc) = desc else {
        return DEPTH_WRITE;
    };
    let format = if desc.Format.0 == 0 {
        // SAFETY: a live texture; a view without a format has its own.
        unsafe { texture.GetDesc() }.Format.0
    } else {
        desc.Format.0
    };
    let mut needed = D3D12_DSV_FLAG_READ_ONLY_DEPTH.0;
    if !ONE_PLANE.contains(&format) {
        needed |= D3D12_DSV_FLAG_READ_ONLY_STENCIL.0;
    }
    if desc.Flags.0 & needed == needed {
        DEPTH_READ
    } else {
        DEPTH_WRITE
    }
}

/// `staged`: the staged view the list took for `view`. What its making
/// resolved is used in place of resolving the view again: a buffer view's
/// copy (`crate::descriptor::stage`'s `Answer`), and what a use of a texture
/// view finds it to be (`crate::descriptor::host::TextureUse`: the view a
/// placed one stands for, the host copy, a cast, an alias). What is left
/// here is the list's and the command's: the note of the use, an alias's
/// copy, the cast's read or write, the twin's hold. Returns what a later use
/// of the view in the same list needs ([`Steady`]); none: all of this again.
///
/// A buffer view's copy whose card buffer is the layer's
/// (`Shadow::only_held`: the fed heap, pieces, memory the GPU owns, a
/// buffer object's copy) needs of the list only that it hold the copy
/// (`Shadow::owned_use`), so the answer stands while the list does; of a
/// buffer object's copy, until a write lock on an object opens (the use
/// under an open lock is noted, `crate::bufobj::opened`). Any other copy
/// gets its refresh step, which stands until the list's refreshes are
/// emptied. Shaders' writes through a copy whose writes do not stay are
/// declared at every use.
fn readable(
    list: &HostList,
    kind: ResourceType,
    view: &View,
    staged: Option<&crate::descriptor::stage::Taken>,
) -> Option<Steady> {
    #[cfg(feature = "diagnostics")]
    use crate::descriptor::host::drawstat;
    // A view without a staged slot: the list's earlier answer for it stands (`LARP_LOOKED`).
    let unnumbered = staged.is_none();
    if unnumbered
        && let Some(steady) = looked::ready(list, view, kind)
    {
        return Some(steady);
    }
    let key_view = (unnumbered && crate::lookedmemo::enabled()).then(|| view.clone());
    #[cfg(feature = "diagnostics")]
    let _timed = drawstat::span(drawstat::READABLE, drawstat::READABLE_T);
    #[cfg(feature = "diagnostics")]
    crate::texevents::picked(view);
    #[cfg(feature = "diagnostics")]
    if let View::Shader(resource, _) = view
        && crate::descriptor::host::is_texture_view(view)
    {
        crate::texevents::drawn_object(*resource as crate::object::This);
    }
    // Diagnostics: what the ask found.
    #[cfg(feature = "diagnostics")]
    let mut found = drawstat::OTHER;
    const UNORDERED_ACCESS: u32 = 0x8;
    // A view of nothing: nothing to make readable, now or later.
    if crate::descriptor::stage::of_nothing(view) {
        #[cfg(feature = "diagnostics")]
        drawstat::add(found, 1);
        if let Some(key) = &key_view {
            looked::done(list, key, kind, Steady::Any);
        }
        return Some(Steady::Any);
    }
    let mut steady = None;
    // A texture view's resolution, kept by its staged view.
    let kept = staged.and_then(crate::descriptor::stage::Taken::texture);
    #[cfg(feature = "diagnostics")]
    if let Some(kept) = kept {
        use crate::descriptor::host::texture_check;
        drawstat::add(drawstat::TEXTURE_KEPT, 1);
        texture_check::compare(view, kept);
    }
    let fresh_placed;
    let placed = match kept {
        Some(kept) => kept.placed.as_ref(),
        None => {
            fresh_placed = crate::descriptor::host::placed_texture(view);
            fresh_placed.as_ref()
        }
    };
    let view = placed.unwrap_or(view);
    // Buffer views read title memory: their range is copied at submission;
    // what shaders write through unordered access goes back to it after.
    let fresh;
    let copy = match staged.and_then(crate::descriptor::stage::Taken::answer) {
        Some((resolved, _stamp, _range)) => {
            #[cfg(feature = "diagnostics")]
            {
                drawstat::add(drawstat::RESOLVED_STAGED, 1);
                let (shadow, address, len) = resolved;
                let now = crate::descriptor::host::buffer_copy(view);
                resolved_check::compare(
                    Asker::TableView.words(),
                    "the staged view",
                    address,
                    len,
                    _stamp,
                    Some(_range),
                    Some((shadow, address, len)),
                    now.as_ref().map(|(s, a, l)| (&**s, *a, *l)),
                );
            }
            resolved.0.used_again();
            Some(resolved)
        }
        // A view of a texture has no buffer copy.
        None if kept.is_some() => None,
        None => {
            #[cfg(feature = "diagnostics")]
            if crate::descriptor::host::buffer_range(view).is_some_and(|r| r.1 > 0) {
                drawstat::add(drawstat::FINDS + Asker::TableView as usize, 1);
            }
            fresh = crate::descriptor::host::buffer_copy(view);
            fresh.as_ref().map(|(copy, address, len)| (&**copy, *address, *len))
        }
    };
    if let Some((shadow, address, len)) = copy {
        let who = match kind {
            ResourceType::Srv => Who::TableSrv,
            ResourceType::Uav => Who::TableUav,
            ResourceType::Cbv => Who::TableCbv,
            _ => Who::TableOther,
        };
        // Shaders' writes through it stay in the buffer, with nothing to
        // declare: the fed heap. Through any other copy they are declared at
        // every use.
        let declared = kind == ResourceType::Uav && !shadow.writes_stay();
        if shadow.only_held() {
            let _first = shadow.owned_use(list, address, len, Ask::sized(who, len));
            steady = match (shadow.uploaded(), declared) {
                (_, true) => None,
                (true, false) => Some(Steady::Object),
                (false, false) => Some(Steady::Held { writes: shadow.writes_stay() }),
            };
            #[cfg(feature = "diagnostics")]
            {
                found = drawstat::BUFFER_OWNED;
                drawstat::add(if _first { drawstat::OWNED_FIRST } else { drawstat::OWNED_AGAIN }, 1);
                drawstat::add(drawstat::OWNED_OBJECT, u64::from(matches!(steady, Some(Steady::Object))));
            }
        } else {
            shadow.refresh(list, address, len, Ask::sized(who, len));
            if !declared {
                steady = Some(Steady::Read);
            }
            #[cfg(feature = "diagnostics")]
            {
                found = drawstat::BUFFER_REFRESH;
                drawstat::add(drawstat::REFRESHES, 1);
            }
        }
        #[cfg(feature = "diagnostics")]
        drawstat::add(drawstat::UNORDERED_DECLARED, u64::from(declared));
        if kind == ResourceType::Uav {
            // A shader that cannot store to buffers leaves the range as
            // the title has it: nothing to find afterwards.
            if STORES.get() {
                shadow.gpu_writes(list, address, len);
            } else {
                #[cfg(feature = "diagnostics")]
                {
                    crate::copystat::add(crate::copystat::C::GpuWritesLeftOut, 1);
                    crate::copystat::add(crate::copystat::C::GpuWritesLeftOutBytes, len);
                }
            }
        }
    }
    #[cfg(feature = "diagnostics")]
    if found == drawstat::OTHER && view.is_buffer() {
        found = drawstat::BUFFER_NONE;
    }
    // A texture view's host side, asked by the uses below that read it
    // (`crate::descriptor::host::TextureSide`) unless it was kept.
    let mut asked = None;
    match (view, kind) {
        (View::Shader(resource, _), ResourceType::Srv) => {
            #[cfg(feature = "diagnostics")]
            if found == drawstat::OTHER {
                found = drawstat::TEXTURE;
            }
            let this = *resource as This;
            // Its host side: whether it is a view the title placed in
            // another format that is a view of the texture the host writes
            // there (`crate::formatviews`), its host copy, and an alias.
            let side = match kept {
                Some(kept) => &kept.side,
                None => &*asked.insert(crate::descriptor::host::TextureSide::of(view, placed.is_some())),
            };
            #[cfg(feature = "diagnostics")]
            drawstat::add(drawstat::TEXTURE_RESOLVED, u64::from(side.copy.is_some()));
            // A view the title placed, in another format, in the memory of
            // a texture the host writes: that texture's texels, copied on
            // the host (title memory does not have them).
            let alias = side.alias.map(|source| source as This);
            let aliased = alias.is_some_and(|source| crate::texture::alias(list, this, source));
            // Diagnostics: a use of a texture the title fills.
            #[cfg(feature = "diagnostics")]
            if !aliased
                && let Some(copy) = &side.copy
                && copy.title_written()
            {
                crate::texture::used(this);
            }
            #[cfg(not(feature = "diagnostics"))]
            let _ = aliased;
            if let Some(copy) = &side.copy {
                // Read through a view in another format by a command that
                // also writes it (`CS_ScreenProbes_PrefilterRadianceMips`):
                // the command's use of it is the write, as the console
                // reads the memory as it is.
                let written_here = side.cast && CAST_USE.with_borrow_mut(|c| c.read(*resource));
                if !written_here {
                    const SHADER_READ: u32 = 0x40 | 0x80;
                    list.uses(this, copy, SHADER_READ);
                }
                // Read again in the list, the note stands until a texture
                // of the list is written: but a view placed by the title,
                // an alias's copy, and a depth texture (a draw between may
                // write it) are asked at every use.
                const DEPTH_STENCIL: u32 = 0x2;
                if placed.is_none() && alias.is_none() && copy.flags() & DEPTH_STENCIL == 0 {
                    steady = Some(Steady::Texture);
                }
            }
            #[cfg(feature = "diagnostics")]
            if let Some(copy) = &side.copy {
                // SAFETY: a live resource.
                let d = unsafe { copy.texture.GetDesc() };
                crate::skinstat::read(*resource as usize, &d);
                if d.Flags.0 & 7 == 0 {
                    tracing::trace!(
                        resource = format_args!("{resource:#x}"),
                        ?d,
                        "texture read: a shader reads a texture the title fills"
                    );
                }
            }
        }
        (View::Unordered(resource, _, _), ResourceType::Uav) => {
            #[cfg(feature = "diagnostics")]
            if found == drawstat::OTHER {
                found = drawstat::TEXTURE_UNORDERED;
            }
            #[cfg(feature = "diagnostics")]
            crate::capture::note_target(*resource as This);
            // Its host side: its host copy and a depth texture's twin.
            let side = match kept {
                Some(kept) => &kept.side,
                None => &*asked.insert(crate::descriptor::host::TextureSide::of(view, placed.is_some())),
            };
            #[cfg(feature = "diagnostics")]
            if let Some(copy) = &side.copy {
                drawstat::add(drawstat::TEXTURE_RESOLVED, 1);
                // SAFETY: a live resource.
                let d = unsafe { copy.texture.GetDesc() };
                crate::skinstat::written(*resource as usize, &d);
            }
            if let Some(copy) = &side.copy {
                list.uses(*resource as This, copy, UNORDERED_ACCESS);
                match &side.twin {
                    // Unordered access to a depth texture is its colour
                    // twin's, which holds what the texture does from the
                    // title's barrier into that layout on
                    // (`HostList::twin_in`).
                    Some(twin) => list.holds_twin(twin),
                    None => CAST_USE.with_borrow_mut(|c| c.wrote(*resource)),
                }
            }
        }
        _ => {}
    }
    #[cfg(feature = "diagnostics")]
    drawstat::add(found, 1);
    if let Some(key) = &key_view
        && let Some(steady) = steady
    {
        looked::done(list, key, kind, steady);
    }
    steady
}

/// A view in a few words (diagnostics builds).
#[cfg(feature = "diagnostics")]
fn describe(view: Option<&View>) -> String {
    let texture = |r: This| {
        crate::resource::host_made(r).map(|t| {
            // SAFETY: a live resource.
            let d = unsafe { t.GetDesc() };
            format!("{}x{} f{} flags {:#x} of {r:?}", d.Width, d.Height, d.Format.0, d.Flags.0)
        })
    };
    match view {
        None => "no view".into(),
        // A ray-tracing structure (dimension 11): its location.
        Some(View::Shader(0, Some(d))) if d[1] == 11 => {
            format!("structure at {:#x}", u64::from(d[4]) | u64::from(d[5]) << 32)
        }
        Some(v @ View::Shader(r, _)) => texture(*r as This)
            .unwrap_or_else(|| format!("buffer {:?}", crate::descriptor::host::buffer_range(v))),
        Some(v @ View::Unordered(r, ..)) => match texture(*r as This) {
            Some(t) => format!("uav texture {t}"),
            None => format!(
                "uav resource {r:#x} buffer {:?}",
                crate::descriptor::host::buffer_range(v)
            ),
        },
        Some(View::Placed(u, r, d)) => format!(
            "placed uav={u} dim {} {}x{} f{} layout {:#x} at {:#x}",
            r[0],
            u64::from(r[4]) | u64::from(r[5]) << 32,
            r[6],
            r[8],
            r[11],
            u64::from(d[10]) | u64::from(d[11]) << 32
        ),
        // The first four values, as a colour rectangle's constants are.
        Some(View::Constant(address, size))
            if *size >= 16 && crate::texture::committed(*address as *const u8, 16) =>
        {
            // Read through the kernel, not in place.
            let mut bytes = [0u8; 16];
            crate::host::read_into(*address as *const u8, &mut bytes);
            let v: [f32; 4] = std::array::from_fn(|i| f32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap_or_default()));
            format!("Constant({address:#x}, {size}) {v:?}")
        }
        Some(v) => format!("{v:?}").chars().take(60).collect(),
    }
}

/// The console's own primitive topologies.
const TRIANGLE_FAN: u32 = 6;
const RECTANGLES: u32 = 17;
const LINE_LOOP: u32 = 18;
const QUADS: u32 = 19;
const QUAD_STRIP: u32 = 20;

/// What one draw or dispatch does with textures it may also read through
/// a view in another format ([`CAST_USE`]).
struct CastUse {
    written: Vec<usize>,
    /// Diagnostics: those read through such a view, and whether one is
    /// both (counted, `crate::formatviews::both_ways`).
    #[cfg(feature = "diagnostics")]
    read: Vec<usize>,
    #[cfg(feature = "diagnostics")]
    both: bool,
}

impl CastUse {
    fn clear(&mut self) {
        self.written.clear();
        #[cfg(feature = "diagnostics")]
        {
            self.read.clear();
            self.both = false;
        }
    }

    /// The command reads `texture` through a view in another format:
    /// whether it moved it to unordered access already.
    fn read(&mut self, texture: usize) -> bool {
        let written = self.written.contains(&texture);
        #[cfg(feature = "diagnostics")]
        {
            self.read.push(texture);
            self.both |= written;
        }
        written
    }

    /// The command moves `texture` to unordered access.
    fn wrote(&mut self, texture: usize) {
        self.written.push(texture);
        #[cfg(feature = "diagnostics")]
        if !self.read.is_empty() && self.read.contains(&texture) {
            self.both = true;
        }
    }
}

/// Fixed-function state, straight onto the host list.
pub(crate) fn viewports(list: &HostList, viewports: &[D3D12_VIEWPORT]) {
    // SAFETY: an open list.
    unsafe { list.list.RSSetViewports(viewports) };
}

pub(crate) fn scissors(list: &HostList, rects: &[RECT]) {
    // SAFETY: an open list.
    unsafe { list.list.RSSetScissorRects(rects) };
}

pub(crate) fn blend_factor(list: &HostList, factor: Option<&[f32; 4]>) {
    // SAFETY: an open list.
    unsafe { list.list.OMSetBlendFactor(factor) };
}

pub(crate) fn stencil_ref(list: &HostList, reference: u32) {
    #[cfg(feature = "diagnostics")]
    crate::capture::op(std::ptr::from_ref(list) as usize, || format!("STENCIL REF {reference:#x}"));
    // SAFETY: an open list.
    unsafe { list.list.OMSetStencilRef(reference) };
}

pub(crate) fn depth_bounds(list: &HostList, min: f32, max: f32) {
    #[cfg(feature = "diagnostics")]
    crate::capture::op(std::ptr::from_ref(list) as usize, || {
        format!("DEPTH BOUNDS {min}..{max}")
    });
    if !crate::host::host().is_some_and(|h| h.depth_bounds()) {
        return;
    }
    if crate::perf_flags::draw_fast() {
        crate::perf_flags::note_fast();
        // SAFETY: an open `ID3D12GraphicsCommandList7` (inherits List1) on a device with depth bounds.
        unsafe { list.list7.OMSetDepthBounds(min, max) };
    } else if let Ok(l1) = list.list.cast::<ID3D12GraphicsCommandList1>() {
        // SAFETY: an open list on a device that supports depth bounds.
        unsafe { l1.OMSetDepthBounds(min, max) };
    }
}

/// `LARP_VODKA_SKIP_USED_BY` (VODKA 9ac7af7; default on, `0`/`off` restores
/// the `used_by` call for every standing vertex and index copy). Read once.
fn skip_plain_used_by() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("LARP_VODKA_SKIP_USED_BY")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    })
}


/// Submission-rebind naming tests (larpcity/larp pull request 6873,
/// ExzoTikStyle, GPL-3.0-or-later, adapted to this tree's concrete,
/// bucketed Picks: put/take instead of upstream's generic update, and no
/// defer_taken here).
#[cfg(test)]
mod desc_rebind_jump_tests {
    use super::*;

    #[test]
    fn window_changes_follow_the_backing_without_widening_the_view() {
        use crate::descriptor::stage::Changes;
        // A placed view straddles the boundary. An ordinary write at either
        // outer edge cannot move it. A take there can, even after deferral.
        let watch = (0x7f_ff00, 0x80_0100);
        let mut picks = Picks::<crate::shadow::Shadow>::default();
        for (slot, window) in [(7, true), (8, false)] {
            picks.put(slot, Picked { window, copy: None, watch, entry: None });
        }
        let mut slots = Vec::new();
        for range in [(0x40_0000, 0x40_0001), (0xbf_ffff, 0xc0_0000)] {
            picks.name_changed(&mut slots, Changes { ranges: vec![range], taken: vec![] });
            assert!(slots.is_empty());
            picks.name_changed(&mut slots, Changes { ranges: vec![range], taken: vec![range] });
            assert_eq!(slots, [7]);
            slots.clear();
        }
        picks.name_changed(&mut slots, Changes { ranges: vec![watch], taken: vec![] });
        slots.sort_unstable();
        assert_eq!(slots, [7, 8]);
        let _ = picks.take(7);
        slots.clear();
        let adjacent = (0x40_0000, 0x40_0001);
        picks.name_changed(&mut slots, Changes { ranges: vec![adjacent], taken: vec![adjacent] });
        assert!(slots.is_empty());
    }

    fn isolated(name: &str) -> bool {
        const CHILD: &str = "LARP_TEST_DESC_REBIND_CHILD";
        if std::env::var_os(CHILD).as_deref() == Some(std::ffi::OsStr::new(name)) {
            return true;
        }
        let out = std::process::Command::new(std::env::current_exe().expect("this test binary"))
            .args(["--exact", name, "--nocapture"])
            .env(CHILD, name)
            .output()
            .expect("the test binary started again");
        let report = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && report.contains("test result: ok. 1 passed;"),
            "{report}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        false
    }

    #[test]
    fn only_a_take_or_release_names_an_adjacent_missing_window() {
        let name = "draw::desc_rebind_jump_tests::only_a_take_or_release_names_an_adjacent_missing_window";
        if !isolated(name) {
            return;
        }
        let base = 0x5771_0000_0000u64;
        let watch = (base + 0x20000, base + 0x20800);
        let adjacent = base + 0x40000;
        let mut picks = Picks::<crate::shadow::Shadow>::default();
        picks.put(7, Picked { window: true, copy: None, watch, entry: None });
        picks.put(8, Picked { window: false, copy: None, watch, entry: None });
        let named = |seq| {
            let changes = crate::descriptor::stage::changes_in(seq, crate::descriptor::stage::seq()).unwrap();
            let mut slots = Vec::new();
            picks.name_changed(&mut slots, changes);
            slots
        };
        let seq = crate::descriptor::stage::seq();
        crate::descriptor::stage::changed(adjacent, adjacent + 1);
        crate::shadow::register(1, adjacent, 0x10000);
        assert!(named(seq).is_empty());
        crate::shadow::unregister(1, adjacent);
        let seq = crate::descriptor::stage::seq();
        crate::shadow::register_taken_for_test(2, adjacent, 0x10000);
        assert_eq!(named(seq), [7]);
        let seq = crate::descriptor::stage::seq();
        crate::wcheap::released(adjacent as usize, 0);
        assert_eq!(named(seq), [7]);
    }
}

/// Pure tests for the per-frame heap pass parallel pool and `Picks::update`
/// (ported from Tequila v0.5.1, `6edf4e9` / `29c6767`).
#[cfg(test)]
mod heap_pass_parallel_tests {
    use super::*;
    use std::sync::Arc;

    fn snap_sorted<T>(picks: &Picks<T>) -> Vec<(u64, u64)> {
        let mut v: Vec<(u64, u64)> = picks.spans.values().filter_map(|s| s.ends.range()).collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn parallel_heap_pass_toggle_and_trace_ms_parsing() {
        use super::{parse_heap_pass_trace_us, parse_parallel_heap_pass};
        assert!(parse_parallel_heap_pass(None));
        assert!(parse_parallel_heap_pass(Some("")));
        assert!(parse_parallel_heap_pass(Some("1")));
        assert!(parse_parallel_heap_pass(Some("on")));
        assert!(parse_parallel_heap_pass(Some("true")));
        assert!(parse_parallel_heap_pass(Some("invalid")));
        for off in ["0", "off", " OFF ", "false", "NO", " no "] {
            assert!(!parse_parallel_heap_pass(Some(off)), "{off}");
        }

        assert_eq!(parse_heap_pass_trace_us(None), 0);
        assert_eq!(parse_heap_pass_trace_us(Some("")), 0);
        assert_eq!(parse_heap_pass_trace_us(Some("0")), 0);
        assert_eq!(parse_heap_pass_trace_us(Some("-5")), 0);
        assert_eq!(parse_heap_pass_trace_us(Some("NaN")), 0);
        assert_eq!(parse_heap_pass_trace_us(Some("inf")), 0);
        assert_eq!(parse_heap_pass_trace_us(Some("bad")), 0);
        assert_eq!(parse_heap_pass_trace_us(Some("5")), 5_000);
        assert_eq!(parse_heap_pass_trace_us(Some(" 2.5 ")), 2_500);
    }

    #[test]
    fn heap_pass_pool_matches_serial_across_sizes_epochs_and_concurrency() {
        use super::{HEAP_PASS_CHUNK, HeapPassPool};
        let pool = HeapPassPool::new(4);
        let compute = |epoch: usize, i: usize| -> u64 {
            ((epoch as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
                ^ ((i as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9))
        };
        for &len in &[0usize, 1, 31, 32, 63, 64, 192, 5_000] {
            let mut out = vec![u64::MAX; len];
            for epoch in 0..5 {
                let worked = pool.map_chunks(
                    len,
                    HEAP_PASS_CHUNK,
                    &mut out,
                    || epoch,
                    |idx, ep| compute(*ep, idx),
                );
                let expected: Vec<u64> = (0..len).map(|i| compute(epoch, i)).collect();
                assert_eq!(out, expected, "len={len} epoch={epoch}");
                if len > HEAP_PASS_CHUNK {
                    assert!(worked, "expected worker participation for len={len}");
                } else {
                    assert!(!worked, "expected inline run for len={len}");
                }
            }
        }
        // Concurrent callers serialize cleanly on `dispatch` without losing or mixing results.
        std::thread::scope(|scope| {
            let pool_ref = &pool;
            let handles: Vec<_> = (0..6usize)
                .map(|caller| {
                    scope.spawn(move || {
                        for round in 0..8usize {
                            let len = 192 + caller * 73 + round * 17;
                            let mut out = vec![0u64; len];
                            let tag = caller * 100 + round;
                            let worked = pool_ref.map_chunks(
                                len,
                                HEAP_PASS_CHUNK,
                                &mut out,
                                || tag,
                                |idx, t| compute(*t, idx),
                            );
                            assert!(worked);
                            for (idx, &val) in out.iter().enumerate() {
                                assert_eq!(val, compute(tag, idx), "caller={caller} round={round} idx={idx}");
                            }
                        }
                    })
                })
                .collect();
            for h in handles {
                h.join().unwrap();
            }
        });
        pool.shutdown();
    }

    #[test]
    fn heap_pass_pool_recovers_cleanly_after_worker_panic() {
        use super::{HEAP_PASS_CHUNK, HeapPassPool};
        let pool = HeapPassPool::new(4);
        let mut out = vec![0usize; 512];
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.map_chunks(
                out.len(),
                HEAP_PASS_CHUNK,
                &mut out,
                || (),
                |idx, ()| {
                    if idx == 300 {
                        panic!("intentional chunk panic");
                    }
                    idx + 1
                },
            );
        }));
        assert!(panicked.is_err());
        let mut after = vec![0usize; 256];
        let worked = pool.map_chunks(after.len(), HEAP_PASS_CHUNK, &mut after, || (), |idx, ()| idx * 3);
        assert!(worked);
        assert_eq!(after, (0..256).map(|i| i * 3).collect::<Vec<_>>());
        pool.shutdown();
    }

    #[test]
    fn span_ends_shift_matches_brute_force_for_inline_and_legacy() {
        let mut seed = 0x5f17_u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as u32
        };
        let (mut inline, mut legacy) = (SpanEnds::new(true, 100, 500), SpanEnds::new(false, 100, 500));
        let mut live: Vec<(u64, u64)> = vec![(100, 500)];
        for _ in 0..2_000 {
            let at = (next() as usize) % live.len();
            let (old_from, old_to) = live[at];
            let new_from = u64::from(next() % 12) * 32;
            let new_to = new_from + u64::from((next() % 12) + 1) * 32;
            inline.shift(old_from, old_to, new_from, new_to);
            legacy.shift(old_from, old_to, new_from, new_to);
            live[at] = (new_from, new_to);
            let expected = (
                live.iter().map(|&(from, _)| from).min().unwrap(),
                live.iter().map(|&(_, to)| to).max().unwrap(),
            );
            assert_eq!(inline.range(), Some(expected));
            assert_eq!(legacy.range(), Some(expected));
            if live.len() < 8 && next() % 3 == 0 {
                let from = u64::from(next() % 12) * 32;
                let to = from + u64::from((next() % 12) + 1) * 32;
                inline.insert(from, to);
                legacy.insert(from, to);
                live.push((from, to));
            }
        }
        let total = live.len();
        for (i, (from, to)) in live.into_iter().enumerate() {
            let empty_inline = inline.remove(from, to);
            let empty_legacy = legacy.remove(from, to);
            assert_eq!(empty_inline, empty_legacy);
            assert_eq!(empty_inline, i + 1 == total);
        }
        assert_eq!(inline.range(), None);
        assert_eq!(legacy.range(), None);
    }

    #[test]
    fn picks_update_inplace_preserves_span_watch_and_entry_invariants() {
        let mut fast = Picks::<u32>::default();
        let mut slow = Picks::<u32>::default();
        let copies: Vec<Arc<u32>> = (0..4u32).map(Arc::new).collect();
        let clone_pick = |p: &Picked<u32>| Picked {
            copy: p.copy.clone(),
            watch: p.watch,
            window: p.window,
            entry: p.entry,
        };

        // Same copy with shifted range, changed watch, and changed entry must
        // match `replace_always` exactly on every step.
        let init = Picked { copy: Some((copies[0].clone(), 100, 500)), watch: (100, 500), window: false, entry: Some(1) };
        fast.update(0, Some(clone_pick(&init)));
        slow.replace_always(0, Some(init));
        assert_eq!(snap_sorted(&fast), snap_sorted(&slow));

        // Same copy & range, only entry and watch change.
        let step1 = Picked { copy: Some((copies[0].clone(), 100, 500)), watch: (64, 512), window: true, entry: Some(2) };
        fast.update(0, Some(clone_pick(&step1)));
        slow.replace_always(0, Some(step1));
        assert_eq!(snap_sorted(&fast), snap_sorted(&slow));
        assert_eq!(fast.by_entry, slow.by_entry);
        assert_eq!(fast.views, slow.views);
        assert!(!fast.by_watch.contains_key(&((100, 500), false)));
        assert!(fast.by_watch.contains_key(&((64, 512), true)));

        // Same copy, add second slot spanning [100, 500] so shifting slot 0
        // inward to [200, 400] keeps the outer span intact.
        let slot1 = Picked { copy: Some((copies[0].clone(), 100, 500)), watch: (100, 500), window: false, entry: Some(3) };
        fast.update(1, Some(clone_pick(&slot1)));
        slow.replace_always(1, Some(slot1));

        let step2 = Picked { copy: Some((copies[0].clone(), 200, 400)), watch: (64, 512), window: true, entry: None };
        fast.update(0, Some(clone_pick(&step2)));
        slow.replace_always(0, Some(step2));
        assert_eq!(snap_sorted(&fast), snap_sorted(&slow));
        assert_eq!(fast.by_entry, slow.by_entry);
        assert_eq!(fast.views, slow.views);

        // Same copy, shift slot 1 past outer bounds.
        let step3 = Picked { copy: Some((copies[0].clone(), 50, 600)), watch: (50, 600), window: false, entry: Some(3) };
        fast.update(1, Some(clone_pick(&step3)));
        slow.replace_always(1, Some(step3));
        assert_eq!(snap_sorted(&fast), snap_sorted(&slow));
        assert_eq!(fast.views, slow.views);

        // Same copy, contract unique outer bounds.
        let step4 = Picked { copy: Some((copies[0].clone(), 250, 350)), watch: (250, 350), window: false, entry: Some(4) };
        fast.update(1, Some(clone_pick(&step4)));
        slow.replace_always(1, Some(step4));
        assert_eq!(snap_sorted(&fast), snap_sorted(&slow));
        assert_eq!(snap_sorted(&fast), vec![(200, 400)]);
        assert_eq!(fast.by_entry, slow.by_entry);

        // Switch copy, drop to copy=None, toggle window, and delete -> exact parity.
        let mut state: u64 = 0xfeed_face_cafe_babe;
        let mut next = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            state >> 32
        };
        for _ in 0..2_000 {
            let slot = (next() % 32) as u32;
            let op = next() % 6;
            let pick = match op {
                0 => None,
                1 => Some(Picked {
                    copy: None,
                    watch: (0x100, 0x200),
                    window: next() % 2 == 0,
                    entry: (next() % 2 == 0).then_some(slot % 8),
                }),
                _ => {
                    let c = &copies[(next() % copies.len() as u64) as usize];
                    let from = (next() % 12) * 32;
                    let len = ((next() % 12) + 1) * 32;
                    let w_from = (next() % 12) * 32;
                    let w_len = ((next() % 12) + 1) * 32;
                    Some(Picked {
                        copy: Some((c.clone(), from, from + len)),
                        watch: (w_from, w_from + w_len),
                        window: next() % 2 == 0,
                        entry: (next() % 2 == 0).then_some(slot % 8),
                    })
                }
            };
            fast.update(slot, pick.as_ref().map(clone_pick));
            slow.replace_always(slot, pick);
            assert_eq!(snap_sorted(&fast), snap_sorted(&slow));
            assert_eq!(fast.views, slow.views);
            assert_eq!(fast.by_entry, slow.by_entry);
            assert_eq!(fast.by_watch.len(), slow.by_watch.len());
        }
    }
}

/// `LARP_QUAD_FAINT_HIDE` (on unless `0` or `off`, trimmed, any case):
/// a draw whose quad sample mask enables at most one pixel and whose mask
/// variant is not made yet draws no pixel: its vertex stage still runs and
/// stores when the first stage stores, with empty scissors, and it is left
/// out when the first stage stores nothing. From Tequila 0.4.2 (e39ba54 /
/// e3a51c1; fixes NPC fade flicker under DLSS), GPL-3.0-or-later.
fn quad_faint_hide() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_QUAD_FAINT_HIDE"))
}

/// Whether a draw whose quad mask enables `pixels` and whose first stage
/// `stores` is left out entirely: no pixel enabled, or (faint hiding on,
/// at most one pixel enabled and the mask variant not made) with nothing
/// stored.
fn faint_quad_skip(pixels: u32, stores: bool, variant_made: bool, hide: bool) -> bool {
    !stores && (pixels == 0 || (hide && pixels.count_ones() <= 1 && !variant_made))
}

/// Whether a draw is hidden with empty scissors: faint hiding on, at most
/// one pixel enabled, and its mask variant not made.
fn faint_quad_hidden(faint: bool, variant_made: bool) -> bool {
    faint && !variant_made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faint_quad_fades_hide_only_until_their_variant_is_made() {
        // Storeless draws: no pixel enabled is always left out; one pixel
        // is left out only while the variant is missing and hiding is on.
        assert!(faint_quad_skip(0, false, true, false));
        assert!(faint_quad_skip(0, false, false, false));
        assert!(faint_quad_skip(0, false, true, true));
        assert!(!faint_quad_skip(1, false, true, true));
        assert!(faint_quad_skip(1, false, false, true));
        assert!(!faint_quad_skip(1, false, false, false));
        assert!(!faint_quad_skip(3, false, false, true));
        // Storing draws are recorded: their vertex stage still runs.
        assert!(!faint_quad_skip(0, true, false, true));
        assert!(!faint_quad_skip(1, true, false, true));
        // Hiding with empty scissors: only faint, missing, hiding on.
        assert!(faint_quad_hidden(true, false));
        assert!(!faint_quad_hidden(true, true));
        assert!(!faint_quad_hidden(false, false));
    }

    #[test]
    fn root_reads_require_live_backing() {
        for kind in [Arg::Srv, Arg::Cbv] {
            assert_eq!(read_address(kind, Some(0x40000), || panic!(), true), Some(0x40000));
            assert_eq!(read_address(kind, None, || Some(0x80000), true), Some(0x80000));
            assert_eq!(read_address(kind, None, || None, true), None);
            assert_eq!(read_address(kind, None, || Some(0), true), None);
            assert_eq!(read_address(kind, Some(0), || panic!(), true), None);
            // Switch off: the address is taken unchecked, exactly as before.
            assert_eq!(read_address(kind, Some(0), || panic!(), false), Some(0));
            assert_eq!(read_address(kind, None, || None, false), None);
        }
        assert_eq!(read_address(Arg::Cbv, Some(0x40010), || panic!(), true), None);
        assert_eq!(read_address(Arg::Cbv, Some(0x40010), || panic!(), false), Some(0x40010));
        assert_eq!(read_address(Arg::Srv, Some(0x40010), || panic!(), true), Some(0x40010));
    }

    #[test]
    #[ignore = "requires native D3D12, LARP_BYTE_VIEWS=0 and its own process"]
    fn refused_constants_keep_the_draw_and_reuse_the_null_slot() {
        let Some(host) = crate::host::host() else {
            eprintln!("no host GPU; skipped");
            return;
        };
        let byte_views_off = std::env::var("LARP_BYTE_VIEWS")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off"));
        if crate::host::on_wine() || !byte_views_off {
            eprintln!("requires native D3D12 with LARP_BYTE_VIEWS=0; skipped");
            return;
        }
        let heap = crate::descriptor::host::HostHeap::new(false, 1, false).expect("a host view heap");
        let (buffer, _) = host.upload_buffer(crate::hostmem::Pool::Bind, 256).expect("an upload buffer");
        let mut state = State::default();
        let key = 1;
        let live = state.constant_slot(key, &heap, &buffer, 0, 256).expect("valid constants");
        let next = state.singles.1.last().copied().expect("another slot in the batch");
        // The element path refuses a view past 4 GiB before calling D3D12.
        let null = state
            .constant_slot(key, &heap, &buffer, 1 << 32, 256)
            .expect("a refused view must not drop the draw");
        assert_ne!(null, live);
        assert_eq!(null, next, "the first refusal must reuse its slot for null");
        assert_eq!(state.null_constants(key, &heap), Some(null));
        #[cfg(feature = "diagnostics")]
        {
            assert_eq!(heap.shows(live, &buffer), Some(true));
            assert_eq!(heap.shows(null, &buffer), None);
        }
        let free = state.singles.1.clone();
        let runs = state.dynamic.len();
        for _ in 0..=SINGLES_AT_ONCE {
            assert_eq!(state.constant_slot(key, &heap, &buffer, 1 << 32, 256), Some(null));
        }
        assert_eq!(state.singles.1, free);
        assert_eq!(state.dynamic.len(), runs);
        for (_, first, n) in state.dynamic.drain(..) {
            heap.release(first, n);
        }
    }

    #[test]
    fn joined_reuses_change_storage_and_keeps_gaps() {
        let changes = vec![
            (20, u64::MAX),
            (8, 10),
            (0, 4),
            (1, 2),
            (4, 8),
            (0, 4),
            (19, 21),
        ];
        let storage = changes.as_ptr();
        let joined = super::joined(changes);
        assert_eq!(joined, [(0, 10), (19, u64::MAX)]);
        assert_eq!(joined.as_ptr(), storage);
    }

    #[test]
    fn a_draw_with_no_slot_and_no_index_is_slotless() {
        assert!(slotless_draw(0, false));
        assert!(!slotless_draw(0, true));
        assert!(!slotless_draw(1, false));
        assert!(!slotless_draw(0b101, true));
    }

    /// Valid draws keep the exact products the unchecked code computed:
    /// `rects * 3 * stride` (vertices) and `rects * 6 * stride` (scratch).
    #[test]
    fn rects_scratch_len_keeps_valid_products() {
        for &(rects, stride) in &[
            (0u64, 16u64),
            (1, 16),
            (1, u64::MAX / 6),
            (1_431_655_765, 16),
            (u64::from(u32::MAX) / 3, 2),
            (1_000_000, 1024),
        ] {
            let vertex = rects.checked_mul(3).unwrap().checked_mul(stride).unwrap();
            let scratch = rects.checked_mul(6).unwrap().checked_mul(stride).unwrap();
            assert_eq!(rects_scratch_len(rects, 3, stride), Some(vertex));
            assert_eq!(rects_scratch_len(rects, 6, stride), Some(scratch));
        }
    }

    /// `rects = u32::MAX / 3`, `stride = u32::MAX`: `rects * 6 * stride`
    /// wrapped to a wrong small u64 before, a tiny scratch buffer for a huge
    /// draw; the helper must refuse instead.
    #[test]
    fn vertex_slot_sets_report_only_real_changes() {
        let a = VertexView { address: 0x1000, size: 64, stride: 16 };
        let b = VertexView { address: 0x2000, size: 64, stride: 16 };
        let mut slots = [VertexView::default(); 4];
        assert!(set_vertex_slots(&mut slots, 1, &[a, b]));
        assert!(!set_vertex_slots(&mut slots, 1, &[a, b]));
        assert!(set_vertex_slots(&mut slots, 1, &[a, a]));
        // Past the slots: ignored, not a change.
        assert!(!set_vertex_slots(&mut slots, 4, &[a]));
        // [a, a] from slot 1 filled slots 1 and 2; slot 3 was never set.
        assert_eq!(slots[2], a);
        assert_eq!(slots[3], VertexView::default());
        assert_ne!(IndexView { address: 1, size: 2, format: 3 }, IndexView::default());
    }

    #[test]
    fn rects_scratch_len_refuses_overflow() {
        let rects = u64::from(u32::MAX) / 3;
        let stride = u64::from(u32::MAX);
        assert_eq!(
            rects.checked_mul(6).and_then(|v| v.checked_mul(stride)),
            None,
            "the unchecked product must overflow"
        );
        assert_eq!(rects.wrapping_mul(6).wrapping_mul(stride), 18_446_744_056_529_682_434);
        assert_eq!(rects_scratch_len(rects, 6, stride), None);
        // The vertex product does not overflow at factor 3 and is kept exact.
        assert_eq!(rects_scratch_len(rects, 3, stride), Some(rects.wrapping_mul(3).wrapping_mul(stride)));
    }

    /// A scratch product that fits u64 but not u32 (`SizeInBytes` is u32)
    /// must be refused before `list.scratch`: `rects = 699_050`, `stride =
    /// 2_048`.
    #[test]
    fn rects_scratch_len_refuses_u32_narrowing() {
        let rects = 699_050u64;
        let stride = 2_048u64;
        let vertex = rects_scratch_len(rects, 3, stride).unwrap();
        let scratch = rects_scratch_len(rects, 6, stride).unwrap();
        assert!(vertex <= u64::from(u32::MAX));
        assert_eq!(vertex, 4_294_963_200);
        assert!(scratch > u64::from(u32::MAX));
        assert_eq!(scratch, 8_589_926_400);
        assert_ne!(u64::from(scratch as u32), scratch, "the truncation is lossy");
    }

    #[test]
    fn forgetting_a_heap_drops_only_that_heaps_picks() {
        let (gone, kept) = (usize::MAX - 1, usize::MAX - 2);
        {
            let mut guard = HEAP_PICKS.lock().unwrap_or_else(|e| e.into_inner());
            let picks = guard.get_or_insert_with(Default::default);
            picks.insert(gone, Picks::default());
            picks.insert(kept, Picks::default());
        }

        forget_heap_at(gone);

        let guard = HEAP_PICKS.lock().unwrap_or_else(|e| e.into_inner());
        let picks = guard.as_ref().expect("the cache is made");
        assert!(!picks.contains_key(&gone), "the destroyed heap's picks must go");
        assert!(picks.contains_key(&kept), "another heap's picks must stay");
        drop(guard);
        forget_heap_at(kept);
    }

    // From vodka pull request 2834, adapted to this tree's SpanEnds (the
    // published-snapshot part has no counterpart here: spans are read
    // fresh each pass).
    #[test]
    fn repeated_view_endpoints_stay_inline_and_promote_independently() {
        let mut ends = SpanEnds::new(true, 20, 80);
        ends.insert(20, 80);
        let SpanEnds::Inline { starts, ends: et } = &ends else { panic!("inline") };
        assert!(starts.rest.is_empty() && et.rest.is_empty());
        assert_eq!((starts.count, et.count), (2, 2));
        assert_eq!(ends.range(), Some((20, 80)));

        // Move both repeated bounds into the trees, then share the new
        // extremes with different slots.
        ends.insert(0, u64::MAX);
        ends.insert(0, 70);
        ends.insert(30, u64::MAX);
        assert_eq!(ends.range(), Some((0, u64::MAX)));
        assert!(!ends.remove(0, u64::MAX));
        assert_eq!(ends.range(), Some((0, u64::MAX)));
        assert!(!ends.remove(0, 70));
        assert_eq!(ends.range(), Some((20, u64::MAX)));
        assert!(!ends.remove(30, u64::MAX));
        assert_eq!(ends.range(), Some((20, 80)));
        assert!(!ends.remove(20, 80));
        assert_eq!(ends.range(), Some((20, 80)));
        assert!(ends.remove(20, 80));
        assert_eq!(ends.range(), None);
    }

    #[test]
    fn span_ends_inline_matches_legacy_over_churn() {
        let mut seed = 0x2834u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as u32
        };
        let (mut inline, mut legacy) = (SpanEnds::new(true, 20, 80), SpanEnds::new(false, 20, 80));
        let mut live: Vec<(u64, u64)> = vec![(20, 80)];
        for _ in 0..4000 {
            if !live.is_empty() && next() % 3 == 0 {
                let at = (next() as usize) % live.len();
                let (from, to) = live.swap_remove(at);
                assert_eq!(inline.remove(from, to), live.is_empty());
                assert_eq!(legacy.remove(from, to), live.is_empty());
            } else {
                let from = u64::from(next() % 8) * 10;
                let to = if next() % 17 == 0 { u64::MAX } else { from + u64::from(next() % 5 + 1) * 10 };
                live.push((from, to));
                if live.len() == 1 {
                    inline = SpanEnds::new(true, from, to);
                    legacy = SpanEnds::new(false, from, to);
                } else {
                    inline.insert(from, to);
                    legacy.insert(from, to);
                }
            }
            let model = live.iter().fold(None::<(u64, u64)>, |acc, &(from, to)| {
                Some(match acc { None => (from, to), Some((lo, hi)) => (lo.min(from), hi.max(to)) })
            });
            assert_eq!(inline.range(), model);
            assert_eq!(legacy.range(), model);
        }
        for (from, to) in live.drain(..) { inline.remove(from, to); legacy.remove(from, to); }
        assert_eq!((inline.range(), legacy.range()), (None, None));
    }

    #[test]
    fn unaligned_fed_cbvs_only_fill_transient_cpu_ranges() {
        use super::FedCbvCopy::*;
        let route = |owned, same_list, flight, transient| fed_cbv_copy(owned, same_list, flight, transient);
        for transient in [true, false] {
            assert_eq!(route(true, false, false, transient), GpuWritten);
            assert_eq!(route(false, true, false, transient), GpuWritten);
            assert_eq!(route(false, false, true, transient), GpuWritten);
        }
        assert_eq!(route(false, false, false, false), FrameSnapshot);
        assert_eq!(route(false, false, false, true), TransientFill);
    }

    #[test]
    fn promoted_cbv_scratch_zeroes_only_the_aligned_tail() {
        for (len, copied) in [(16usize, 16), (255, 255), (256, 256), (257, 257), (384, 32), (512, 512)] {
            let mut dirty = [0xa5; 513];
            let need = len.next_multiple_of(256);
            // SAFETY: each rounded allocation fits, with a guard byte after it.
            unsafe { zero_cbv_tail(dirty.as_mut_ptr(), copied, need) };
            assert!(dirty[..copied].iter().all(|&b| b == 0xa5));
            assert!(dirty[copied..need].iter().all(|&b| b == 0));
            assert!(dirty[need..].iter().all(|&b| b == 0xa5));
        }
    }

    #[test]
    fn promoted_cbv_upload_requires_the_whole_aligned_view() {
        assert!(!cbv_upload_fits(0x1000, 255, 256));
        assert!(!cbv_upload_fits(0x1000, 257, 257));
        assert!(!cbv_upload_fits(0x1000, 511, 257));
        assert!(cbv_upload_fits(0x1000, 512, 257));
        assert!(!cbv_upload_fits(0x1010, 512, 257));
    }
}

/// `LARP_IA_DEDUP`'s host input assembler mirror. Ported from
/// recompdev/tequila v0.3.0 (GPL-3.0; commit 64ef212).
#[cfg(test)]
mod ia_dedup_tests {
    use super::{IaMirror, State, ia_dedup, slots_below};
    use windows::Win32::Graphics::Direct3D12::{D3D12_INDEX_BUFFER_VIEW, D3D12_VERTEX_BUFFER_VIEW};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

    fn vb(at: u64, size: u32, stride: u32) -> D3D12_VERTEX_BUFFER_VIEW {
        D3D12_VERTEX_BUFFER_VIEW { BufferLocation: at, SizeInBytes: size, StrideInBytes: stride }
    }

    fn ib(at: u64, size: u32, format: i32) -> D3D12_INDEX_BUFFER_VIEW {
        D3D12_INDEX_BUFFER_VIEW { BufferLocation: at, SizeInBytes: size, Format: DXGI_FORMAT(format) }
    }

    #[test]
    fn slots_below_covers_exactly_the_count() {
        assert_eq!(slots_below(0), 0);
        assert_eq!(slots_below(1), 1);
        assert_eq!(slots_below(4), 0xf);
        assert_eq!(slots_below(31), u32::MAX >> 1);
        assert_eq!(slots_below(32), u32::MAX);
    }

    #[test]
    fn vertex_sets_are_skipped_only_when_every_slot_is_known_and_identical() {
        let mut m = IaMirror::default();
        let mut views = [vb(0x1000, 256, 16), vb(0x2000, 512, 32), vb(0x3000, 64, 8)];
        // Nothing known: set, and then known.
        assert!(m.vertex_needs_set(7, &views[..2]));
        assert!(!m.vertex_needs_set(7, &views[..2]), "the same views again on the same list");
        assert!(!m.vertex_needs_set(7, &views[..1]), "a known prefix");
        // Any field of any slot differing sets the views again.
        for changed in [vb(0x2010, 512, 32), vb(0x2000, 500, 32), vb(0x2000, 512, 16)] {
            views[1] = changed;
            assert!(m.vertex_needs_set(7, &views[..2]), "{changed:?}");
            assert!(!m.vertex_needs_set(7, &views[..2]));
        }
        // Views reaching a slot never set here are set.
        assert!(m.vertex_needs_set(7, &views));
        assert!(!m.vertex_needs_set(7, &views));
        // Zero views (holes) are views like any other.
        views[2] = D3D12_VERTEX_BUFFER_VIEW::default();
        assert!(m.vertex_needs_set(7, &views));
        assert!(!m.vertex_needs_set(7, &views));
    }

    #[test]
    fn index_sets_are_skipped_only_for_the_identical_view_on_the_same_list() {
        let mut m = IaMirror::default();
        assert!(m.index_needs_set(3, &ib(0x4000, 1024, 57)));
        assert!(!m.index_needs_set(3, &ib(0x4000, 1024, 57)));
        assert!(m.index_needs_set(3, &ib(0x4000, 1024, 42)), "another format");
        assert!(m.index_needs_set(3, &ib(0x4000, 2048, 42)), "another size");
        assert!(m.index_needs_set(3, &ib(0x8000, 2048, 42)), "another address");
        assert!(!m.index_needs_set(3, &ib(0x8000, 2048, 42)));
    }

    /// No stale input assembler state: another host list (a reset gives the
    /// list a fresh id), a forget (foreign recording, rectangle expansion)
    /// and a state clear or tables done each make the next draw set its
    /// inputs.
    #[test]
    fn input_assembler_mirror_is_forgotten_at_every_list_boundary() {
        let views = [vb(0x1000, 256, 16)];
        let fill = |m: &mut IaMirror, list: u64| {
            m.vertex_needs_set(list, &views);
            m.index_needs_set(list, &ib(0x4000, 1024, 57));
            assert!(!m.vertex_needs_set(list, &views));
            assert!(!m.index_needs_set(list, &ib(0x4000, 1024, 57)));
        };
        let mut m = IaMirror::default();
        fill(&mut m, 1);
        assert!(m.vertex_needs_set(2, &views));
        assert!(m.index_needs_set(2, &ib(0x4000, 1024, 57)));

        fill(&mut m, 1);
        m.forget();
        assert!(m.vertex_needs_set(1, &views));
        assert!(m.index_needs_set(1, &ib(0x4000, 1024, 57)));

        // Through the draw state: a state clear and tables done forget it.
        let mut s = State::default();
        fill(&mut s.ia_mirror, 9);
        s.clear();
        assert_eq!((s.ia_mirror.host_list, s.ia_mirror.known, s.ia_mirror.index), (0, 0, None));
        fill(&mut s.ia_mirror, 9);
        s.tables_done();
        assert_eq!((s.ia_mirror.host_list, s.ia_mirror.known, s.ia_mirror.index), (0, 0, None));
    }

    #[test]
    fn ia_dedup_follows_its_variable() {
        let off = std::env::var("LARP_IA_DEDUP")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        assert_eq!(ia_dedup(), !off);
    }
}
