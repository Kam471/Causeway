//! Host ray-tracing structures, the only ones the title's structures are made as.
//!
//! The title builds its structures through `XboxBvhBuilder.dll` ([`crate::bvh`] hooks the
//! calls). The DLL's prebuild, build, rehydrate and copy are not called: the prebuild is
//! answered with the host device's, and each other call is recorded on the host list of the
//! title's list as host D3D12 work in its place:
//!
//! - **prebuild** ([`prebuild`]): the host's sizes of the same inputs, translated as the build
//!   translates them ([`header`], [`describe`]: levels, counts, formats, flags, which buffers
//!   are present; no buffer is read, as D3D12's prebuild reads none). Every size the title has
//!   for a structure and its scratch comes from this call, so its arena, budget and caps count
//!   the host's bytes. Inputs the layer does not build by their description (procedural, a
//!   format or layout it does not take) are answered 0, the title's own word for no
//!   structure: it allocates and builds nothing for them;
//! - **build**: a bottom level from the call's geometry descriptions (vertex and index
//!   buffers from their host copies, each geometry's 3x4 transform as the title's bytes at the
//!   call ([`Job::transforms`]); the console's packed index format 53, as 16-bit indices, and
//!   its quantised vertex format 16 decoded by passes of ours first), a top level from its
//!   instance descriptions with every prebuilt bottom level's title address replaced by its
//!   host structure's (a pass of ours; an instance naming no host structure gets mask 0 and no
//!   structure, and is counted). An update needs the structure it updates; without one it is
//!   a full build, counted. Its scratch is the range of the title's scratch buffer the call
//!   names ([`title_scratch`]);
//! - **rehydrate**: a full build from the call's geometry descriptions (the build does not
//!   read the dehydrated bytes; diagnostics builds count their leaves' opaque bits), with
//!   scratch of the layer's own (the title gives a rehydrate none);
//! - **copy**: a clone of the source's host structure, or a compaction of it (below).
//!
//! **The title's structure memory is the layer's buffers.** Every block of it the title asks
//! for (`xmem_alloc_wc_256_or_break`: its arena's block, each top level's, the cube's and the
//! quad's) is a host buffer in the structures' state (reserved, below), and the title is
//! given its card address ([`block`]); the title's own allocator hands out ranges of the
//! arena's block as offsets from that address. So a structure the title allocates is named
//! by its card address: a build's or a copy's destination is used as it is, inside the block
//! it lies in, and an update is in place. A build or copy is refused, and counted, when the host's size is
//! larger than the range the title gave it (the arena's size entry for a range it handed out,
//! the block's size for a block) or when the address is in no such range ([`range_at`]). The
//! title's free (`xmem_free_bvh`, [`freed`]) of an arena range ends the layer's record of the
//! structure there and lets the arena have it back; of a block, releases the buffer once the
//! submissions in flight have run, and every record in it ends. The title's order (the fills
//! it waits before a free, its barriers) keeps a range from being written while a list that
//! reads what was there may run, as on the console.
//!
//! **Prebuilt structures** (a rehydrate's: the console builder's output inside a drawable's
//! streamed resource) are the one kind named by a title address, an address of streamed
//! memory. Each lies in a range on 256 bytes of a buffer of the layer's that several share
//! ([`Slab`], [`Lease`]); a rehydrate at a mapped address builds into the same range when it
//! is large enough, else into a new one. One ends when the streamed memory its address lies
//! in is taken back ([`released`]), as on the console, where it is bytes of that memory; its
//! range is free again once no top level built while it was alive can name it ([`Lease`]).
//! No buffer of the layer's that holds structures has a card range that meets streamed
//! memory's address range ([`structure_buffer`]), so a name is one kind or the other.
//!
//! The layer's record of a structure ([`Structure`], [`MAP`], by its name) says what it built
//! there: its level and flags (an update and a compaction need them), where the card writes
//! its compacted size, its copy of positions, and the buffer it lies in (held by the lists that
//! use it). Lifetime: a buffer is released only when the title frees it (a block) or its last
//! range goes (a slab), and no top level built from it and no list that used it (until that
//! list is reset) holds it. A top level holds the buffers its bottom levels lie in ([`Holds`]):
//! the arena's block and the slabs.
//!
//! Translated programs that query a structure view (`larp_shader::emit::sites`) are bound
//! the host top level of the view's address ([`structure`]), or an empty top level of ours
//! when none was built there.
//!
//! The title's compacted-size asks are answered from the host structure's own post-build
//! information (emitted into a layer buffer at the build, copied into the title's destination
//! on the same list, which the layer puts back into title memory after the submission), and a
//! compaction copy compacts the host structure to the size in that layer buffer. Without host
//! ray tracing ([`ready`]: no hooks, or a device below tier 1.1) the calls make nothing, the
//! prebuild is the console library's own and the title's memory functions run as they were
//! ([`crate::bvh`]).
//!
//! Each host bottom level also has a copy of its triangles' positions in one pool buffer
//! ([`Range`]), written by a pass of ours ([`TRIANGLES`]) from the inputs its build reads, and
//! each host top level an array of one dword an instance: the pool offset of the copy of the
//! bottom level the instance names, or [`NONE`]. A replacement shader that declares them
//! (`shader_replace`, `positions` in its `.views`) reads both through root UAVs
//! ([`SLOT_POOL`], [`SLOT_INSTANCES`]).
//!
//! **Memory where it is used.** The blocks of the title's structure memory and the positions'
//! pool are named by addresses that must not change, and are used in a small part of their
//! size: each is a reserved buffer whose memory is mapped chunk by chunk where it is used
//! (`crate::sparse`), made whole where that cannot be. What names bytes of one holds the span
//! of those bytes for as long as it does, so a chunk is not unmapped under it: a structure's
//! record ([`Structure`]), the top levels built over it ([`Holds`]), every list that builds into
//! it, copies from or into it, or binds a top level (the list's holds, until its reset), and a
//! view-heap slot that shows a top level ([`Shown`]); a range of the pool, which its holders
//! hold ([`Range`]). A list recorded before a fill's builds and run behind them traces
//! structures it holds no span of ([`structure`] binds the record of the build before): such a
//! list is of the frame of that fill, and the title gives a structure's memory back two fills
//! after its last request at the earliest,
//! so by then it has been submitted, and an unmapping goes behind everything
//! submitted. A chunk mapped again holds anything: every taker writes its bytes before anything
//! reads them (a build, a structure copy, the passes that write a copy of positions or an
//! instance array).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

mod opt;
mod scratch;

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, PCSTR, s};

use crate::askwhy::{Ask, Who};
use crate::host::{HostList, host, transition};
use crate::sparse::{Class, Span, Sparse};

/// The pool's size, `LARP_RT_POSITIONS_MB` (MiB, 1 to 4095: a pool offset is a dword),
/// default [`POOL_MB`]. The triangles alive are not known before a run counts them; the report
/// says the pool's most used.
fn pool_bytes() -> u64 {
    let mb = std::env::var("LARP_RT_POSITIONS_MB")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&mb| (1..4096).contains(&mb))
        .unwrap_or(POOL_MB);
    mb << 20
}

/// [`pool_bytes`] by default. Not measured: the triangles alive (a copy is 36 bytes a
/// triangle). Host structures were 144.1 MB in one run and 229.4 MB in another.
const POOL_MB: u64 = 512;

/// The pool's chunk where it is a reserved buffer ([`Sparse`]): its ranges are taken first fit
/// ([`Runs`]), so what is in use lies low, and a chunk of several tiles is mapped in one go.
const POOL_CHUNK: u64 = 1 << 20;

/// A chunk of a block of the title's structure memory where it is a reserved buffer: one tile
/// (where the title's allocators put a structure in a block was not read).
const BLOCK_CHUNK: u64 = 64 << 10;

/// The root UAV `u<SLOT_POOL> space1` of a replacement that declares positions: the pool
/// ([`Range`]), read only.
pub(crate) const SLOT_POOL: u8 = 254;
/// The root UAV `u<SLOT_INSTANCES + k> space1`: the instance array of the top level bound at
/// `t<SLOT_RTAS + k>` (in the pool, read only), beside the structure view `k`.
pub(crate) const SLOT_INSTANCES: u8 = larp_shader::emit::sites::SLOT_RTAS;

const AMD_VENDOR_ID: u32 = 0x1002;
const COMPACT_STATIC_EVERY: u64 = 8;
const COMPACT_STATIC_MAX_COUNT: usize = 32;
const COMPACT_STATIC_MAX_BYTES: u64 = 16 << 20;

fn parse_switch_word(raw: Option<&str>) -> Option<bool> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("1" | "on" | "true" | "yes") => Some(true),
        Some("0" | "off" | "false" | "no") => Some(false),
        _ => None,
    }
}

/// A switch's value read from the environment, `default` when unset or not a switch word.
fn switch_or(raw: Option<&str>, default: bool) -> bool {
    parse_switch_word(raw).unwrap_or(default)
}

fn own_compaction_for(raw: Option<&str>, vendor: Option<u32>, blackwell: bool) -> bool {
    switch_or(raw, vendor != Some(AMD_VENDOR_ID) && !blackwell)
}

/// Whether to compact rehydrated static bottom levels after their build
/// (`LARP_RT_OWN_COMPACTION`, default OFF on AMD and RTX 50 Blackwell GPUs).
pub(crate) fn own_compaction() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    if let Some(&on) = ON.get() {
        return on;
    }
    let raw = std::env::var("LARP_RT_OWN_COMPACTION").ok();
    let vendor = crate::vendor::vendor();
    let vendor = if vendor != 0 {
        Some(vendor)
    } else {
        host().map(|h| if h.is_amd() { AMD_VENDOR_ID } else { crate::vendor::NVIDIA })
    };
    if vendor.is_none() {
        // Before device init, respect explicit env overrides without caching an unknown default.
        return switch_or(raw.as_deref(), false);
    }
    let blackwell = crate::vendor::blackwell().unwrap_or(false);
    *ON.get_or_init(|| {
        let on = own_compaction_for(raw.as_deref(), vendor, blackwell);
        tracing::info!(
            on,
            amd = vendor == Some(AMD_VENDOR_ID),
            blackwell,
            "host ray tracing: static BLAS compaction (LARP_RT_OWN_COMPACTION)"
        );
        on
    })
}

/// The structure view whose instance array root UAV `slot` is.
pub(crate) fn instances_view(slot: u8) -> Option<usize> {
    let k = slot.checked_sub(SLOT_INSTANCES)?;
    (k < larp_shader::emit::sites::RTAS_VIEWS).then_some(usize::from(k))
}

/// Whether root UAV `slot` is one of the positions' ([`SLOT_POOL`], [`SLOT_INSTANCES`]).
pub(crate) fn is_positions_slot(slot: u8) -> bool {
    slot == SLOT_POOL || instances_view(slot).is_some()
}

/// An instance array's dword for an instance whose bottom level has no copy.
const NONE: u32 = u32::MAX;

/// What the host side needs, made once: the device's ray-tracing interface, our passes,
/// the empty top level and the counters' buffer.
struct Ready {
    device: ID3D12Device5,
    decoded: Mutex<Vec<Arc<DecodePage<ID3D12Resource>>>>,
    decode: Pass,
    positions: Pass,
    /// The empty top level (built and run before anything could bind it),
    /// and its cached GPU virtual address.
    empty: ID3D12Resource,
    empty_gpu: u64,
    /// The sites' counters (`larp_shader::emit::sites::RT_COUNTS` dwords), then the
    /// instance misses: written by shaders, read here, plus its cached GPU address.
    counts: ID3D12Resource,
    counts_gpu: u64,
    #[cfg(feature = "diagnostics")]
    counts_data: usize,
    copies: Copies,
}

/// The positions' pool and passes.
struct Copies {
    /// The pool, held for the process's life (the passes and binds use `gpu`): a reserved
    /// buffer mapped where its ranges lie ([`Range`]), or one made whole.
    _pool: ID3D12Resource,
    gpu: u64,
    /// Our pass that writes a bottom level's copy ([`TRIANGLES`]).
    triangles: Pass,
    /// [`TRIANGLES`] was made with [`paired_triangles`]: a compatible pair of geometries goes in one dispatch
    /// (`LARP_RT_BATCH_COPIES`).
    batch_copies: bool,
    /// Our pass that copies a range of the pool to another ([`COPY`]).
    copy: Pass,
    /// [`INSTANCES`], which also writes the instance array.
    instances: Pass,
}

// SAFETY: D3D12 objects are free-threaded; `counts_data` is a persistent mapping only read.
unsafe impl Send for Ready {}
// SAFETY: as above.
unsafe impl Sync for Ready {}

static READY: OnceLock<Option<Ready>> = OnceLock::new();

/// [`Ready`], made at the first ask (from a builder hook, the prebuild's or the structure
/// memory's detour: no lock of the layer is held there, and making it runs a list of ours);
/// `None` without the builder's hooks or below ray-tracing tier 1.1.
fn ready() -> Option<&'static Ready> {
    if !crate::bvh::hooked() {
        return None;
    }
    READY
        .get_or_init(|| {
            let r = make_ready();
            if r.is_none() {
                tracing::warn!(
                    "host ray tracing: off, the title's build, rehydrate and copy calls make no structures, and the \
                     dispatches of the programs translated with host queries are dropped"
                );
            }
            r
        })
        .as_ref()
}

/// [`Ready`] if it is made, without making it.
fn made() -> Option<&'static Ready> {
    READY.get().and_then(Option::as_ref)
}

/// Whether host ray tracing is set up (`crate::barriers`' scoped copy
/// waits take its stages then).
pub(crate) fn active() -> bool {
    made().is_some()
}

/// `LARP_SOFT_RT` (from gleb4456/LARP-no-rtx-fix, GPL-3.0-or-later): set to anything other
/// than `0` (trimmed) turns it on; unset, empty or `0` is off, as upstream's gate and the
/// research pack's port read it.
fn soft_rt_flag(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        let v = v.trim();
        !v.is_empty() && v != "0"
    })
}

/// `LARP_ALLOW_NO_RT` (from gleb4456/LARP-no-rtx-fix, GPL-3.0-or-later, as the research
/// pack's own port of its no-DXR start gate wrote it): `1` (or on/true/yes; `0`, off, no,
/// false or empty is off) lets a device below ray-tracing tier 1.1 run anyway.
fn allow_no_rt_flag(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "0" | "off" | "no" | "false")
    })
}

/// Whether a device below tier 1.1 fails fast (exit 78): only when neither
/// `LARP_SOFT_RT` nor `LARP_ALLOW_NO_RT` is set. Pure so the four combinations are tested.
fn no_rt_refusal(below_1_1: bool, soft_rt: bool, allow_no_rt: bool) -> bool {
    below_1_1 && !soft_rt && !allow_no_rt
}

fn soft_rt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = soft_rt_flag(std::env::var("LARP_SOFT_RT").ok().as_deref());
        tracing::info!(on, "LARP_SOFT_RT: the hardware RayQuery substitution is skipped; walks run on the software node-test emulation");
        on
    })
}

fn allow_no_rt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = allow_no_rt_flag(std::env::var("LARP_ALLOW_NO_RT").ok().as_deref());
        if on {
            tracing::info!("LARP_ALLOW_NO_RT: a device below ray-tracing tier 1.1 runs anyway (programs that trace rays are not run)");
        }
        on
    })
}

fn make_ready() -> Option<Ready> {
    let _zone = larp_tracy::zone!("ray tracing: set-up");
    let host = host()?;
    let tier = crate::hostcaps::of(&host.device).rt_tier;
    TIER.store(tier as u64, Ordering::Relaxed);
    tracing::info!(tier = format_args!("{}.{}", tier / 10, tier % 10), "host ray tracing: the device's ray-tracing tier");
    if tier < D3D12_RAYTRACING_TIER_1_1.0 {
        // `LARP_ALLOW_NO_RT` gate (from gleb4456/LARP-no-rtx-fix, GPL-3.0-or-later; the
        // research pack's port): fail fast with exit 78 instead of degrading silently to a
        // flat world, unless LARP_SOFT_RT or LARP_ALLOW_NO_RT is set.
        if no_rt_refusal(true, soft_rt(), allow_no_rt()) {
            tracing::error!(
                tier = format_args!("{}.{}", tier / 10, tier % 10),
                "host ray tracing: this device is below ray-tracing tier 1.1; exiting 78 (LARP_SOFT_RT=1 runs the walks in software; LARP_ALLOW_NO_RT=1 runs anyway with the ray-tracing programs not run)"
            );
            eprintln!(
                "larp: this GPU is below ray-tracing tier 1.1 (inline ray queries), which the host ray tracing needs.\n\
                 Set LARP_SOFT_RT=1 to run the walks on the software emulation (ray-correct, slow), or LARP_ALLOW_NO_RT=1 \n\
                 to run anyway (lighting will be flat). Exiting 78."
            );
            std::process::exit(78);
        }
        tracing::warn!("host ray tracing: needs tier 1.1 (inline ray queries, the tier-1.1 vertex formats)");
        return None;
    }
    let device = host.device.cast::<ID3D12Device5>().ok()?;
    let decode = pass(&host.device, "packed indices", DECODE, &DECODE_ROOT)?;
    let positions = pass(&host.device, "quantised positions", POSITIONS, &POSITIONS_ROOT)?;
    let size = pool_bytes();
    let Some(copies) = make_copies(&host.device, size) else {
        tracing::warn!(
            mb = size >> 20,
            "host ray tracing: the positions' pool or passes could not be made (its size: LARP_RT_POSITIONS_MB)"
        );
        return None;
    };
    tracing::info!(mb = size >> 20, "host ray tracing: on, the triangles' positions are copied into a pool");
    let dwords = COUNTS_DWORDS;
    // Only diagnostics builds read the counts on the CPU (every 5 s); others
    // bind the buffer as a root UAV and nothing else, so it can sit in the
    // card's own memory, where the shaders' atomic adds do not cross the
    // bus (`LARP_RT_COUNTS_VRAM`, on; `0` or `off` keeps it in system memory).
    #[cfg(not(feature = "diagnostics"))]
    let (counts, data) = match counts_heap_for(false, crate::portswitch::env_on("LARP_RT_COUNTS_VRAM")) {
        CountsHeap::DeviceLocal => (host.uav_buffer(crate::hostmem::Pool::RayTracing, COUNTS_BYTES)?, std::ptr::null_mut()),
        CountsHeap::CpuShared => host.shared_buffer(crate::hostmem::Pool::RayTracing, COUNTS_BYTES)?,
    };
    #[cfg(feature = "diagnostics")]
    let (counts, data) = host.shared_buffer(crate::hostmem::Pool::RayTracing, COUNTS_BYTES)?;
    crate::host::name(&counts, || "host ray tracing counts".into());
    if !data.is_null() {
        // SAFETY: the mapping of a buffer of that many bytes.
        unsafe { std::ptr::write_bytes(data, 0, dwords as usize * 4) };
    }
    let empty = make_empty(host, &device)?;
    // SAFETY: live buffers owned by `Ready` for the process lifetime.
    let empty_gpu = unsafe { empty.GetGPUVirtualAddress() };
    let counts_gpu = unsafe { counts.GetGPUVirtualAddress() };
    Some(Ready {
        device,
        decoded: Mutex::new(Vec::new()),
        decode,
        positions,
        empty,
        empty_gpu,
        counts,
        counts_gpu,
        #[cfg(feature = "diagnostics")]
        counts_data: data as usize,
        copies,
    })
}

/// The pool (in unordered access for good: it is written on some lists and read on others,
/// on both queues, and no list knows at its recording what state another left it in; a buffer
/// is promoted to it from the common state at its first use in a list) and its passes. The
/// pool is a reserved buffer ([`Sparse`], chunks of [`POOL_CHUNK`]): a run uses what its
/// triangles need of it, and its offsets stay where they are. Where one cannot be made it is
/// made whole.
fn make_copies(device: &ID3D12Device, size: u64) -> Option<Copies> {
    // `LARP_RT_BATCH_COPIES` (default on, `0`/`off` restores): a pass that writes two geometries of a bottom level per
    // dispatch where they share their vertices; where it cannot be made, the plain pass.
    let batched = crate::portswitch::env_on("LARP_RT_BATCH_COPIES")
        .then(|| pass(device, "paired triangle positions", &paired_triangles(), &TRIANGLES_ROOT))
        .flatten();
    let batch_copies = batched.is_some();
    let triangles = match batched {
        Some(pass) => pass,
        None => pass(device, "triangle positions", TRIANGLES, &TRIANGLES_ROOT)?,
    };
    let copy = pass(device, "copies of positions", COPY, &COPY_ROOT)?;
    let instances_source = if instance_sanitize() { INSTANCES_SANITIZED } else { INSTANCES };
    let instances = pass(device, "instances with their copies", instances_source, &INSTANCES_ROOT)?;
    const WHAT: &str = "ray tracing positions' pool";
    let sparse = Sparse::new(size, POOL_CHUNK, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, Class::Positions);
    let pool = match &sparse {
        Some(s) => {
            crate::host::note_buffer(WHAT, s.resource(), size);
            s.resource().clone()
        }
        None => {
            crate::sparse::whole(Class::Positions);
            buffer(size, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, WHAT)?
        }
    };
    crate::host::name(&pool, || "host ray tracing: the positions' pool".into());
    // SAFETY: a live buffer.
    let gpu = unsafe { pool.GetGPUVirtualAddress() };
    *ranges() = Some(Pool::new(size, sparse));
    Some(Copies { _pool: pool, gpu, triangles, batch_copies, copy, instances })
}

/// The first dwords of the counts buffer: the sites' counters, the instance misses, then the
/// samples of the committed hits (`larp_shader::emit::sites::SAMPLES_AT`).
const COUNT_DWORDS: u32 = larp_shader::emit::sites::SAMPLES_AT + larp_shader::emit::sites::SAMPLES;

/// The counts buffer has [`POSITION_COUNTS`] dwords from here: what a
/// replacement that reads positions counts (`shaders/replace/README.md`, "Ray tracing"): per
/// block b (0 to 3) at 3b lanes at the block's position test, lanes with positions, normals of
/// length 0; at 12 lanes at the facing test, lanes passing it. The replacement writes them at
/// byte 4 x this (34000), which its sources state (`RT_COUNTS_AT`); the dwords between
/// [`COUNT_DWORDS`] and it are unused.
pub(crate) const POSITION_COUNTS_AT: u32 = 34000 / 4;
const POSITION_COUNTS: u32 = 16;
const _: () = assert!(COUNT_DWORDS <= POSITION_COUNTS_AT);

/// Dwords of the counts buffer.
const COUNTS_DWORDS: u32 = POSITION_COUNTS_AT + POSITION_COUNTS;

/// Byte size of the counts buffer.
const COUNTS_BYTES: u64 = (COUNTS_DWORDS as u64) * 4;

/// Where the counts buffer lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CountsHeap {
    DeviceLocal,
    CpuShared,
}

/// Device-local only where nothing reads the counts on the CPU (not in
/// diagnostics builds) and the switch is on.
const fn counts_heap_for(diagnostics: bool, vram: bool) -> CountsHeap {
    if diagnostics || !vram { CountsHeap::CpuShared } else { CountsHeap::DeviceLocal }
}

// ---- the pool ----

/// A range of the pool: a bottom level's copy of its triangles' positions, or a top level's
/// instance array. Its bytes go back to the pool when the last holder lets it go: the host
/// structure it belongs to, the top levels built while it was alive, and each list that wrote
/// or bound it (until that list is reset), as for a structure's buffer. Those are every list
/// that names its bytes (a pass that writes it, a copy from or into it, a bind of the top level
/// whose array it is or whose instances' copies it holds), so the range holds the span of its
/// bytes in a reserved pool ([`Span`]): they are mapped while it lives. A pass writes a copy or
/// an array before anything reads it, so a chunk mapped anew holds nothing that is read.
///
/// A copy: dword 0 the geometries G, dwords 1 to G the first triangle of each geometry, dword
/// G + 1 the triangles; from byte 4 (G + 2) 36 bytes a triangle, its three vertices' float3 in
/// the order of its indices, after the geometry's Transform3x4 (the bottom level's space). An
/// array: one dword an instance, in the top level's instance order: the pool offset of the
/// copy of the bottom level the instance names, or [`NONE`].
pub(crate) struct Range {
    at: u64,
    len: u64,
    /// A copy's triangles; 0 for an array.
    triangles: u64,
    array: bool,
    /// Its bytes' memory in a reserved pool ([`allocate`]); `None` in a whole one.
    span: Option<Span>,
}

impl Drop for Range {
    fn drop(&mut self) {
        if let Some(p) = ranges().as_mut() {
            p.give(self);
        }
    }
}

/// Free runs of a range of bytes, taken first fit: offset to length, none touching another. The
/// positions' pool ([`Pool`]) and each buffer of the prebuilt structures ([`Slab`]) are one.
struct Runs {
    free: BTreeMap<u64, u64>,
    /// Every run starting before `resume` has at most `prefix_max` bytes.
    /// Use `u64::MAX` when the bound covers the whole map.
    resume: u64,
    prefix_max: u64,
    /// `LARP_RT_SKIP_SMALL_RUNS` (below): search from `resume` when the request
    /// exceeds `prefix_max`; off keeps the old scan from the lowest address.
    skip: bool,
}

/// `LARP_RT_SKIP_SMALL_RUNS` (default on, `0` or `off` restores the old
/// scan): `Runs::find` remembers how far the search got and an upper bound on
/// the size of any gap before that offset, so a fragmented buffer does not send
/// successive requests past the same too-small gaps while the pool or slab lock
/// is held. From VODKA pull request 2954 (fantastic-candy, GPL-3.0-or-later),
/// commit afaf7be78. First-fit placement, slab order and resource lifetimes are
/// unchanged; `0`/`off` restores the old behaviour exactly.
fn rt_skip_small_runs() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_RT_SKIP_SMALL_RUNS"))
}

impl Runs {
    /// `len` bytes, all free.
    fn new(len: u64) -> Runs {
        Runs {
            free: BTreeMap::from([(0, len)]),
            resume: 0,
            prefix_max: 0,
            skip: rt_skip_small_runs(),
        }
    }

    /// Skip the prefix only if even its upper bound is too small. A smaller
    /// request can still take an earlier run without invalidating the bound:
    /// taking bytes only shortens a run and moves its start to the right.
    fn find(&mut self, len: u64) -> Option<(u64, u64)> {
        let start = if len > self.prefix_max { self.resume } else { 0 };
        if start == u64::MAX {
            return None;
        }
        let mut largest = if start == 0 { 0 } else { self.prefix_max };
        for (&at, &free) in self.free.range(start..) {
            if free < len {
                largest = largest.max(free);
                continue;
            }
            if at >= self.resume {
                self.resume = at;
                self.prefix_max = largest;
            }
            return Some((at, free));
        }
        self.resume = u64::MAX;
        self.prefix_max = largest;
        None
    }

    /// Take `len` bytes from the first run that fits.
    fn take(&mut self, len: u64) -> Option<u64> {
        if !self.skip {
            let (&at, &free) = self.free.iter().find(|e| *e.1 >= len)?;
            self.free.remove(&at);
            if free > len {
                self.free.insert(at + len, free - len);
            }
            return Some(at);
        }
        // No search needed on an unfragmented buffer.
        let (at, free) = if self.free.len() <= 1 {
            let entry = self.free.first_entry()?;
            if *entry.get() < len {
                return None;
            }
            entry.remove_entry()
        } else {
            let (at, free) = self.find(len)?;
            self.free.remove(&at);
            (at, free)
        };
        if free > len {
            self.free.insert(at + len, free - len);
        }
        Some(at)
    }

    /// `len` bytes at `at` free again, joined with the free runs beside them.
    fn give(&mut self, at: u64, len: u64) {
        let (mut from, mut n) = (at, len);
        if let Some((&before, &l)) = self.free.range(..at).next_back()
            && before + l == at
        {
            self.free.remove(&before);
            from = before;
            n += l;
        }
        if let Some(l) = self.free.remove(&(at + len)) {
            n += l;
        }
        // A returned range can join both neighbours. Check the combined
        // run before letting a later search skip it.
        if self.skip && from < self.resume && n > self.prefix_max {
            self.resume = from;
        }
        self.free.insert(from, n);
    }
}

#[cfg(test)]
mod runs_tests {
    use super::Runs;

    /// The upstream scenario and sequence, with the skip forced on so the
    /// test does not follow the process environment.
    #[test]
    fn first_fit_after_a_miss_and_a_two_sided_merge() {
        let mut runs = Runs::new(256);
        runs.skip = true;
        assert_eq!(runs.take(272), None);
        for i in 0..8 {
            assert_eq!(runs.take(32), Some(i * 32));
        }
        assert_eq!(runs.take(16), None);
        for at in [32, 96, 160] {
            runs.give(at, 32);
        }
        assert_eq!(runs.take(48), None);
        assert_eq!(runs.take(64), None);
        assert_eq!(runs.take(32), Some(32));
        runs.give(32, 32);
        runs.give(64, 32);
        assert_eq!(runs.take(80), Some(32));
        assert_eq!(runs.take(16), Some(112));
        assert_eq!(runs.take(32), Some(160));
    }

    #[test]
    fn first_fit_matches_a_linear_search_during_reuse() {
        let mut runs = Runs::new(4096);
        runs.skip = true;
        let mut live = [None; 64];
        let mut seed = 1u32;
        for _ in 0..4096 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let slot = &mut live[(seed >> 26) as usize];
            if let Some((at, len)) = slot.take() {
                runs.give(at, len);
            }
            let len = u64::from(1 + (seed >> 16) % 12) * 16;
            let first = runs
                .free
                .iter()
                .find(|&(_, &n)| n >= len)
                .map(|(&at, _)| at);
            let taken = runs.take(len);
            assert_eq!(taken, first);
            *slot = taken.map(|at| (at, len));
        }
        for (at, len) in live.into_iter().flatten() {
            runs.give(at, len);
        }
        assert_eq!(runs.take(4096), Some(0));
    }

    /// With the switch off the same placements come out of the plain linear
    /// scan, and the skip state is never touched.
    #[test]
    fn switch_off_restores_the_linear_scan() {
        let mut runs = Runs::new(256);
        runs.skip = false;
        assert_eq!(runs.take(272), None);
        for i in 0..8 {
            assert_eq!(runs.take(32), Some(i * 32));
        }
        assert_eq!(runs.take(16), None);
        for at in [32, 96, 160] {
            runs.give(at, 32);
        }
        assert_eq!(runs.take(48), None);
        assert_eq!(runs.take(32), Some(32));
        runs.give(32, 32);
        runs.give(64, 32);
        assert_eq!(runs.take(96), Some(32));
        assert_eq!(runs.resume, 0);
        assert_eq!(runs.prefix_max, 0);
    }

    #[test]
    fn skip_small_runs_switch_is_on_unless_zero_or_off() {
        assert!(crate::portswitch::on(None));
        assert!(crate::portswitch::on(Some("1")));
        assert!(!crate::portswitch::on(Some("0")));
        assert!(!crate::portswitch::on(Some("off")));
    }
}

/// The pool's ranges: free ones by offset, and what is in use (for the report).
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
struct Pool {
    size: u64,
    /// The pool's buffer where it is reserved.
    sparse: Option<Arc<Sparse>>,
    free: Runs,
    used: u64,
    most: u64,
    copies: u64,
    copy_bytes: u64,
    triangles: u64,
    arrays: u64,
    array_bytes: u64,
}

impl Pool {
    fn new(size: u64, sparse: Option<Arc<Sparse>>) -> Pool {
        Pool {
            size,
            sparse,
            free: Runs::new(size),
            used: 0,
            most: 0,
            copies: 0,
            copy_bytes: 0,
            triangles: 0,
            arrays: 0,
            array_bytes: 0,
        }
    }

    /// The first free range of `len` bytes (a multiple of 16).
    fn take(&mut self, len: u64, triangles: u64, array: bool) -> Option<Range> {
        let at = self.free.take(len)?;
        self.used += len;
        self.most = self.most.max(self.used);
        if array {
            self.arrays += 1;
            self.array_bytes += len;
        } else {
            self.copies += 1;
            self.copy_bytes += len;
            self.triangles += triangles;
        }
        Some(Range { at, len, triangles, array, span: None })
    }

    /// `r`'s bytes free again, joined with the free ranges beside them.
    fn give(&mut self, r: &Range) {
        self.free.give(r.at, r.len);
        self.used -= r.len;
        if r.array {
            self.arrays -= 1;
            self.array_bytes -= r.len;
        } else {
            self.copies -= 1;
            self.copy_bytes -= r.len;
            self.triangles -= r.triangles;
        }
    }
}

static POOL: Mutex<Option<Pool>> = Mutex::new(None);

/// The pool's ranges (taken inside [`map`]'s lock where both are held, never the reverse; the
/// reserved pool's lock, `crate::sparse`, is taken after this one, never before).
fn ranges() -> std::sync::MutexGuard<'static, Option<Pool>> {
    POOL.lock().unwrap_or_else(|e| e.into_inner())
}

/// A range of `len` bytes (on 16), or `None` when the pool has no room. In a reserved pool the
/// range takes the span of its bytes now (memory for its chunks that have none): where no heap
/// memory can be had it is refused as with no room.
fn allocate(len: u64, triangles: u64, array: bool) -> Option<Arc<Range>> {
    let len = len.max(16).next_multiple_of(16);
    let (taken, sparse) = {
        let mut p = ranges();
        let p = p.as_mut()?;
        (p.take(len, triangles, array), p.sparse.clone())
    };
    // (a range refused here drops, outside the pool's lock, and gives its bytes back)
    let r = taken.and_then(|mut r| {
        if let Some(s) = &sparse {
            r.span = Some(s.span(r.at, r.len)?);
        }
        Some(Arc::new(r))
    });
    if r.is_none() {
        POS[if array { X_ARRAYS_REFUSED } else { X_REFUSED }].fetch_add(1, Ordering::Relaxed);
    }
    r
}

/// The triangles of a geometry as the host builds it (D3D12's primitive indices run below it).
fn triangles_of(d: &D3D12_RAYTRACING_GEOMETRY_DESC) -> u32 {
    // SAFETY: triangle descriptions (`geometry` makes only those).
    let t = unsafe { d.Anonymous.Triangles };
    if t.VertexCount == 0 || t.VertexBuffer.StartAddress == 0 {
        0
    } else if t.IndexFormat == DXGI_FORMAT_UNKNOWN {
        t.VertexCount / 3
    } else {
        t.IndexCount / 3
    }
}

/// The bytes of a copy of `geometries`, with their triangles.
fn copy_len(geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC]) -> (u64, u64) {
    let triangles: u64 = geometries.iter().map(|g| u64::from(triangles_of(g))).sum();
    let triangles = opt::copied_triangles(triangles);
    (4 * (geometries.len() as u64 + 2) + 36 * triangles, triangles)
}

/// Positions' counts ([`POS`]): copies written (and of them in their own range again), their
/// triangles, copies refused (no room), copies of a copy, instance arrays written, arrays
/// refused (no room: the top level gets no host structure), and (diagnostics builds, counted
/// on the CPU from the instance descriptions the call read) instances whose bottom level has a
/// copy and instances whose bottom level has a host structure without one.
const X_WRITTEN: usize = 0;
const X_IN_PLACE: usize = 1;
const X_TRIANGLES: usize = 2;
const X_REFUSED: usize = 3;
const X_COPIED: usize = 4;
const X_ARRAYS: usize = 5;
const X_ARRAYS_REFUSED: usize = 6;
#[cfg(feature = "diagnostics")]
const X_WITH: usize = 7;
#[cfg(feature = "diagnostics")]
const X_WITHOUT: usize = 8;
/// Instance arrays made anew at another place for a top level that had one ([`instance_array`]).
const X_ARRAYS_MOVED: usize = 9;
static POS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

/// The empty top level, built on a list of ours and run now.
fn make_empty(host: &'static crate::host::Host, device: &ID3D12Device5) -> Option<ID3D12Resource> {
    let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        ..Default::default()
    };
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    // SAFETY: plain inputs, no descriptions.
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
    let structure = buffer(
        info.ResultDataMaxSizeInBytes,
        D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
        "ray tracing structure",
    )?;
    let scratch =
        buffer(info.ScratchDataSizeInBytes.max(256), D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing scratch")?;
    crate::host::name(&structure, || "host ray tracing: the empty top level".into());
    let list = host.new_list().ok()?;
    let l4 = list.list.cast::<ID3D12GraphicsCommandList4>().ok()?;
    // SAFETY: an open list of ours and live buffers.
    unsafe {
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: structure.GetGPUVirtualAddress(),
            Inputs: inputs,
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
        };
        l4.BuildRaytracingAccelerationStructure(&desc, None);
    }
    list.keep(&scratch);
    list.close();
    host.execute(&[&list]);
    Some(structure)
}

/// Reusable transient UAV buffer pooled across RT recording calls (`LARP_RT_TRANSIENT_POOL`,
/// ported from LMB v0.8.1). Returned to its spare pool on drop (after the GPU list holding it resets).
fn rt_transient_pool() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("LARP_RT_TRANSIENT_POOL")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    })
}

struct PooledUav {
    resource: Option<ID3D12Resource>,
    gpu: u64,
    cap: u64,
    srv_decay: bool,
    poolable: bool,
}
// SAFETY: D3D12 resources are free-threaded; returned to pool only after GPU completion.
unsafe impl Send for PooledUav {}
// SAFETY: as above.
unsafe impl Sync for PooledUav {}

impl PooledUav {
    #[inline]
    fn resource(&self) -> &ID3D12Resource {
        self.resource.as_ref().expect("PooledUav live until drop")
    }
}

struct SpareUav {
    resource: ID3D12Resource,
    gpu: u64,
    cap: u64,
}
// SAFETY: D3D12 resources are free-threaded; spare buffers are idle.
unsafe impl Send for SpareUav {}

const TRANSIENT_SPARES_MAX: usize = 32;
const TRANSIENT_SPARES_MAX_BYTES: u64 = 64 << 20;
static TRANSIENT_SRV_SPARES: Mutex<(Vec<SpareUav>, u64)> = Mutex::new((Vec::new(), 0));
static TRANSIENT_UAV_SPARES: Mutex<(Vec<SpareUav>, u64)> = Mutex::new((Vec::new(), 0));

fn transient_spare_fits(len: usize, total: u64, cap: u64) -> bool {
    len < TRANSIENT_SPARES_MAX && total.saturating_add(cap) <= TRANSIENT_SPARES_MAX_BYTES
}

fn transient_pick_index<I>(caps: I, need: u64) -> Option<usize>
where
    I: IntoIterator<Item = u64>,
{
    let max_cap = need.saturating_mul(4).max(256 << 10);
    caps.into_iter()
        .enumerate()
        .filter(|&(_, cap)| cap >= need && cap <= max_cap)
        .min_by_key(|&(_, cap)| cap)
        .map(|(i, _)| i)
}

impl Drop for PooledUav {
    fn drop(&mut self) {
        let Some(resource) = self.resource.take() else { return };
        if !self.poolable {
            drop(resource);
            return;
        }
        let pool = if self.srv_decay { &TRANSIENT_SRV_SPARES } else { &TRANSIENT_UAV_SPARES };
        let excess = {
            let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
            if transient_spare_fits(g.0.len(), g.1, self.cap) {
                g.1 += self.cap;
                g.0.push(SpareUav { resource, gpu: self.gpu, cap: self.cap });
                None
            } else {
                Some(resource)
            }
        };
        drop(excess);
    }
}

/// Acquires a transient GPU buffer for RT instances (`srv_decay = true`, transitions
/// `UAV -> NON_PIXEL_SHADER_RESOURCE` and decays to `COMMON` after execute) or build scratch.
fn take_transient_uav(size: u64, srv_decay: bool, what: &'static str) -> Option<PooledUav> {
    let need = size.max(256).next_multiple_of(256);
    if !rt_transient_pool() {
        let res = buffer(need, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, what)?;
        // SAFETY: live buffer.
        let gpu = unsafe { res.GetGPUVirtualAddress() };
        return Some(PooledUav { resource: Some(res), gpu, cap: need, srv_decay, poolable: false });
    }
    let pool = if srv_decay { &TRANSIENT_SRV_SPARES } else { &TRANSIENT_UAV_SPARES };
    let reused = {
        let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
        let idx = transient_pick_index(g.0.iter().map(|s| s.cap), need);
        idx.map(|i| {
            let s = g.0.swap_remove(i);
            g.1 = g.1.saturating_sub(s.cap);
            s
        })
    };
    if let Some(s) = reused {
        return Some(PooledUav { resource: Some(s.resource), gpu: s.gpu, cap: s.cap, srv_decay, poolable: true });
    }
    let res = buffer(need, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, what)?;
    // SAFETY: live buffer.
    let gpu = unsafe { res.GetGPUVirtualAddress() };
    Some(PooledUav { resource: Some(res), gpu, cap: need, srv_decay, poolable: true })
}

/// A device-local buffer that shaders may write, starting in `state`; `what` it is for, as
/// `crate::host::note_buffer` logs it. Counted as ray tracing's (`crate::hostmem`): every
/// caller is.
#[track_caller]
fn buffer(size: u64, state: D3D12_RESOURCE_STATES, what: &'static str) -> Option<ID3D12Resource> {
    let host = host()?;
    // A piece of a heap of ours (`crate::heaps`): a build writes its
    // structure and uses its scratch as it likes, and the decoded inputs and
    // instance arrays are written before the build reads them.
    if let Some(made) = crate::heaps::buffer(
        &host.device,
        crate::heaps::Kind::Card,
        crate::hostmem::Pool::RayTracing,
        size.max(256).next_multiple_of(256),
        state,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    ) {
        crate::host::note_buffer(what, &made, size);
        return Some(made);
    }
    crate::made::at(what, size);
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(256).next_multiple_of(256),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a buffer.
    let r = unsafe {
        host.device
            .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made)
    };
    match r {
        Ok(()) => made.inspect(|b| {
            crate::hostmem::committed(crate::hostmem::Pool::RayTracing, &heap, b);
            crate::host::note_buffer(what, b, size);
        }),
        Err(e) => {
            C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
            tracing::warn!(error = %e, size, "host ray tracing: no buffer");
            None
        }
    }
}

// ---- counts ----

static TIER: AtomicU64 = AtomicU64::new(0);

const C_BUILDS: usize = 0;
const C_UPDATES: usize = 1;
const C_REHYDRATES: usize = 2;
const C_COPIES: usize = 3;
const C_UPDATE_WITHOUT: usize = 4;
const C_TOPS: usize = 5;
const C_FREED: usize = 6;
const C_FREED_OTHER: usize = 7;
const C_COPY_WITHOUT: usize = 8;
const C_NO_MEMORY: usize = 9;
const C_NO_LIST: usize = 10;
const C_IN_PLACE: usize = 11;
const C_DECODED: usize = 12;
/// Geometries of vertex format 16 decoded, and their vertices.
const C_POSITIONS: usize = 13;
const C_POSITION_VERTICES: usize = 14;
/// The title's build, rehydrate and copy calls.
const C_CALL_BUILDS: usize = 15;
const C_CALL_REHYDRATES: usize = 16;
const C_CALL_COPIES: usize = 17;
/// Copies in the compacting mode made as host compactions, and their bytes before
/// and after; such copies made as clones because the source was built without
/// ALLOW_COMPACTION, or because its compacted size was not read back yet; copies of a mode
/// other than clone and compact (made as clones).
const C_COMPACTED: usize = 18;
const C_COMPACTED_FROM: usize = 19;
const C_COMPACTED_TO: usize = 20;
const C_COMPACT_UNFLAGGED: usize = 21;
const C_COMPACT_UNREAD: usize = 22;
const C_COPY_OTHER_MODE: usize = 23;
/// The title's post-build asks for a compacted size, the ones given (copied into
/// its destination), the ones of a structure built without ALLOW_COMPACTION, the ones whose
/// destination has no copy the title reads back (none, the GPU's own memory, a buffer
/// object's upload); asks of another info type.
const C_POST_ASKED: usize = 24;
const C_POST_GIVEN: usize = 25;
const C_POST_UNFLAGGED: usize = 26;
const C_POST_NO_COPY: usize = 27;
const C_POST_OTHER_TYPE: usize = 28;
/// Compacted-size asks of a structure built with ALLOW_COMPACTION whose call's
/// post-build buffer could not be made.
const C_POST_NO_BUFFER: usize = 29;
/// Geometry transforms put in lists' upload memory at the title's call ([`place_transforms`]).
const C_TRANSFORMS: usize = 30;
/// The title's prebuilds answered with the host's sizes, of a bottom level and of a top level;
/// answered by the console library (no host ray tracing); given a stream description.
const C_PREBUILD_BOTTOM: usize = 31;
const C_PREBUILD_TOP: usize = 32;
const C_PREBUILD_CONSOLE: usize = 33;
const C_PREBUILD_STREAM: usize = 34;
/// Structures ended with the streamed memory their title address lies in ([`released`]), and
/// of them those that lay in no [`Slab`] (made by no rehydrate: none is expected there);
/// rehydrates at an address where a structure stands ([`rehydrated`]); instances of a top-level
/// build naming a structure ended with its memory (diagnostics builds, [`count_instances`]);
/// [`Slab`]s made and released.
const C_ENDED_WITH_MEMORY: usize = 35;
const C_ENDED_UNLEASED: usize = 36;
const C_REHYDRATE_OVER: usize = 37;
#[cfg(feature = "diagnostics")]
const C_NAMED_ENDED: usize = 38;
const C_SLABS_MADE: usize = 39;
const C_SLABS_RELEASED: usize = 40;
/// The title's structure memory ([`block`], [`freed`]): blocks made as host buffers,
/// released at the title's free, made by the title's own function (no buffer could be made);
/// builds and copies refused because the host's size is larger than the range the title gave
/// them, and because their address is in no range the title handed out of a block of ours;
/// frees of an address that is neither a range the arena handed out nor a block; buffers kept
/// aside for meeting streamed memory's range.
const C_BLOCKS_MADE: usize = 41;
const C_BLOCKS_RELEASED: usize = 42;
const C_BLOCKS_TITLE: usize = 43;
const C_LARGER: usize = 44;
const C_UNPLACED: usize = 45;
const C_FREED_NEITHER: usize = 46;
const C_ASIDE: usize = 47;
/// Builds given the layer's scratch because the title's range is smaller
/// than the host's need ([`scratch_for`]); with `LARP_RT_SHORT_SCRATCH=0`
/// they are refused (counted). The description names none, the address is in
/// no memory the card owns, the host address is not on 256 bytes.
const C_SCRATCH_NONE: usize = 48;
const C_SCRATCH_NOT_OWNED: usize = 49;
const C_SCRATCH_SHORT: usize = 50;
const C_SCRATCH_UNALIGNED: usize = 51;
/// Updates of a structure whose update before left another compacted size than its full
/// build's ([`Structure::resized`]).
const C_UPDATE_RESIZED: usize = 52;
/// Builds (and updates, and top levels) whose flags [`fast_trace_flags`] changed.
const C_FAST_TRACE: usize = 53;
/// Refusals of a build by [`Refusal`], from here; then prebuilds answered 0, by [`Refusal`],
/// from [`C_PREBUILD_ZERO`].
const C_REFUSED: usize = 54;
/// Structure buffers made before streamed memory's range was reserved that meet it
/// ([`window_opened`]; a total, not a count since the last report).
static MET_AT_OPEN: AtomicU64 = AtomicU64::new(0);
const C_PREBUILD_ZERO: usize = C_REFUSED + Refusal::ALL.len();
static C: [AtomicU64; C_PREBUILD_ZERO + Refusal::ALL.len()] = [const { AtomicU64::new(0) }; C_PREBUILD_ZERO + Refusal::ALL.len()];

// ---- LARP_RT_REFIT_LEASE (from OP-lite, GPL-3.0-or-later; rt.rs refit_lease/refit_route) ----

/// `LARP_RT_REFIT_LEASE` (on unless `0`, `off` or `no`): a title update (refit) the layer
/// cannot make in place -- no structure takes it, or its layout differs -- is built in full in a
/// range of the layer's own at the title's destination ([`Lease`]), and later updates of it are
/// made there in place. A refused update keeps the standing structure instead of ending it, a
/// build whose title scratch is short gets the layer's, and leased structures are counted by
/// bounded counters ([`REFIT`]) said in the report. Ported from OP-lite (GPL-3.0-or-later; its
/// `crates/larp-gpu/src/rt.rs` `refit_lease`, `REFIT`, `refit_route`, `title_scratch`).
fn refit_lease() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        // Opt-in for now: adversarial review found a same-call BL->TL address hazard in the lease path;
        // keep the old refuse-and-end path as the default until a fixed lease is measured.
        let on = std::env::var("LARP_RT_REFIT_LEASE").is_ok_and(|v| {
            matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
        });
        tracing::info!(
            on,
            "LARP_RT_REFIT_LEASE: a refit the layer cannot make in place is built in full in a range of the layer's \
             own (mapped at the title's address); refused refits keep their structure; a short title scratch gets the \
             layer's (opt-in, default off; set LARP_RT_REFIT_LEASE=1)"
        );
        crate::host::on_report(refit_line);
        on
    })
}

/// `LARP_RT_SHORT_SCRATCH` (default on; `0`/`off` restores the old refusal):
/// a build the title gave too little scratch for takes the layer's scratch
/// buffer instead of being ended and dropped (and a failed layer-scratch
/// allocation only drops the builds that need the layer's). From Legend
/// `0fe08e19` (GPL-3.0-or-later), independent of `LARP_RT_REFIT_LEASE`.
fn short_scratch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_RT_SHORT_SCRATCH"))
}

/// Where a build that needs `need` bytes of scratch gets them: at the title's
/// (its host address) if `title` (address, bytes) is enough, else in the next
/// range of the layer's buffer (an offset in it), `len` bytes so far. A title
/// range too small is counted (`C_SCRATCH_SHORT`) and takes the layer's when
/// the caller allows it; none of the title's (a rehydrate) takes the layer's
/// without counting a shortfall.
fn scratch_for(title: Option<(u64, u64)>, need: u64, len: &mut u64) -> Result<u64, u64> {
    match title {
        Some((at, range)) if need <= range => return Ok(at),
        Some(_) => {
            C[C_SCRATCH_SHORT].fetch_add(1, Ordering::Relaxed);
        }
        None => {}
    }
    let offset = *len;
    *len += need.max(1).next_multiple_of(256);
    Err(offset)
}

/// Of a call's builds (job, scratch), the jobs whose scratch is in the layer's buffer.
fn on_layer_scratch(builds: impl Iterator<Item = (usize, Result<u64, u64>)>) -> Vec<usize> {
    builds.filter(|(_, at)| at.is_err()).map(|(k, _)| k).collect()
}

/// Counts since the start of what `LARP_RT_REFIT_LEASE` did, said by `refit_line` ([`report`]).
static REFIT: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];
/// Updates built in full into a new range of the layer's own (no structure there, or one built
/// with another layout that does not fit the title's range).
const R_LEASES: usize = 0;
/// Updates made in place in such a range.
const R_LEASE_UPDATES: usize = 1;
/// Updates of a lease whose layout differs: built in full again (in place where the range holds
/// the full build, else in a new lease).
const R_LEASE_REBUILDS: usize = 2;
/// Refused updates whose standing structure was kept (inputs, range).
const R_KEPT: usize = 3;
/// Builds given the layer's scratch for want of a usable title scratch.
const R_LAYER_SCRATCH: usize = 4;
/// UAV barriers put between a call's bottom-level builds and a top-level build after them (the
/// calls that put one through `LARP_RT_BUILD_BARRIERS`, already on by default in Causeway).
const R_TOP_BARRIERS: usize = 5;
/// Updates refused with nothing standing to keep (no host structure at the destination).
const R_REFUSED_LEFT: usize = 6;
/// Updates refused for their range with the switch on that ended a structure (must stay 0).
const R_ENDED: usize = 7;
/// Leases asked for and not had (no buffer): the update is then refused as before.
const R_NO_LEASE: usize = 8;
/// The counters as `refit_line` last said them.
static REFIT_SAID: Mutex<[u64; 9]> = Mutex::new([0; 9]);

/// One line when a count changed (called with the diagnostics report): the nine counters since
/// the start and the leased structures alive now.
fn refit_line() {
    if !refit_lease() {
        return;
    }
    let now: [u64; 9] = std::array::from_fn(|i| REFIT[i].load(Ordering::Relaxed));
    {
        let mut said = REFIT_SAID.lock().unwrap_or_else(|e| e.into_inner());
        if *said == now {
            return;
        }
        *said = now;
    }
    let (alive, bytes) = map_read().as_ref().map_or((0, 0), |m| {
        m.values().filter(|s| s.refit_lease).fold((0u64, 0u64), |(n, b), s| (n + 1, b + s.size))
    });
    tracing::info!(
        "LARP_RT_REFIT_LEASE engaged, since the start: leases_made={} lease_updates={} lease_rebuilds={} \
         refused_updates_kept={} layer_scratch={} bottom_top_barriers={} updates_refused_left={} updates_ended={} \
         no_lease={}; structures in leases now {alive} ({:.1} MB)",
        now[R_LEASES],
        now[R_LEASE_UPDATES],
        now[R_LEASE_REBUILDS],
        now[R_KEPT],
        now[R_LAYER_SCRATCH],
        now[R_TOP_BARRIERS],
        now[R_REFUSED_LEFT],
        now[R_ENDED],
        now[R_NO_LEASE],
        bytes as f64 / (1 << 20) as f64,
    );
}

/// Where an update goes with `LARP_RT_REFIT_LEASE` on ([`refit_decision`], mirroring OP-lite's
/// `Refit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refit {
    /// Into a range of the layer's own at the title's destination: built in full there, or
    /// updated in place where the structure there already lies in one and takes the update.
    Lease,
    /// Nowhere this time: refused for its range, the standing structure kept.
    Keep,
    /// At the title's destination, as without the switch.
    Title,
}

/// The pure routing decision for `LARP_RT_REFIT_LEASE` (OP-lite's `refit_route`).
/// `takes_update`: a standing structure at the destination takes the update (level, level
/// flags, geometry layout); `prebuilt`: the structure there already lies in a range of the
/// layer's own ([`Lease`]); `leased`: the structure there is itself a refit lease and whether
/// it takes the update; `range`: the range the title gave the destination (`None`: in no
/// block of ours; `Some(0)`: an address the title's arena did not hand out); `need`: the
/// bytes the update writes (the standing compatible structure's size, else the full build's).
fn refit_decision(
    on: bool,
    update: bool,
    takes_update: bool,
    prebuilt: bool,
    leased: Option<bool>,
    range: Option<u64>,
    need: u64,
) -> Refit {
    if !on || !update {
        return Refit::Title;
    }
    if leased.is_some() {
        // Already in a range of the layer's own: updated there in place, or built in full
        // there again (another layout; `record_jobs` takes a new range where that one is too
        // small).
        return Refit::Lease;
    }
    let range = match range {
        Some(range) if range > 0 => range,
        // A prebuilt structure (a rehydrate in a slab): its first update is built in full
        // there, as OP-lite does for one in a range of the layer's own.
        _ if prebuilt => return Refit::Lease,
        // In no range the title handed out: refused as without the switch.
        _ => return Refit::Title,
    };
    if need <= range {
        return Refit::Title;
    }
    if takes_update {
        // An update in place larger than the title's range (not expected): the structure
        // there stays as it is.
        return Refit::Keep;
    }
    // No structure takes the update, and its full build does not fit the range the title gave
    // the compacted structure it refits.
    Refit::Lease
}

/// Counts a lease made for an update ([`R_LEASES`]) and says the first 8 (`range`: the title's,
/// 0 for none).
fn lease_said(dest: u64, job: &Job, range: u64) {
    let n = REFIT[R_LEASES].fetch_add(1, Ordering::Relaxed);
    if n < 8 {
        tracing::warn!(
            at = format_args!("{dest:#x}"),
            host = job.info.ResultDataMaxSizeInBytes,
            range,
            "host ray tracing (LARP_RT_REFIT_LEASE): an update with no structure to update whose full build is larger \
             than the range the title gave it (or a prebuilt one's first update); built in a range of the layer's \
             own instead of refused (the first 8 are said)"
        );
    }
}

/// Per program of the site table (`larp_shader::emit::sites::program`): its structure
/// views bound to a host top level, to the empty one, its dispatches dropped before the host
/// side was ready, and its dispatches bound with its walks.
const P_BOUND_HOST: usize = 0;
const P_BOUND_EMPTY: usize = 1;
const P_DROPPED: usize = 2;
const P_WALKS_BOUND: usize = 3;
static P: [[AtomicU64; 4]; larp_shader::emit::sites::PROGRAMS] =
    [const { [const { AtomicU64::new(0) }; 4] }; larp_shader::emit::sites::PROGRAMS];

/// The same counts (the first three) for each program outside the table whose structure
/// views its replacement declares (`shader_replace`, `<hash>.<stage>.views`), by hash, since
/// the last report.
#[cfg(feature = "diagnostics")]
static DECLARED: Mutex<Vec<(String, [u64; 3])>> = Mutex::new(Vec::new());

/// Counts `what` for the program with this hash (as logs name it): in [`P`] if it is in the
/// table, else (diagnostics builds) in [`DECLARED`]: a structure slot outside the table is
/// one a replacement declares.
fn count(hash: &str, what: usize) {
    if let Some(k) = u64::from_str_radix(hash, 16).ok().and_then(larp_shader::emit::sites::program) {
        P[k][what].fetch_add(1, Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        return;
    }
    #[cfg(feature = "diagnostics")]
    if what < 3 {
        let mut d = DECLARED.lock().unwrap_or_else(|e| e.into_inner());
        match d.iter_mut().find(|e| e.0 == hash) {
            Some(e) => e.1[what] += 1,
            None => {
                let mut n = [0; 3];
                n[what] = 1;
                d.push((hash.to_owned(), n));
            }
        }
    }
}
/// Bytes of the layer's own scratch (a rehydrate call's builds) of one call, the most.
static SCRATCH_MOST: AtomicU64 = AtomicU64::new(0);

/// Why a structure gets no host structure. Those [`header`] and [`describe`] find (a format, a
/// stride, procedural, the layout, a description that cannot be read) are of the description
/// alone, and the prebuild answers 0 for them; the others only a build's buffers show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    VertexFormat,
    IndexFormat,
    /// A stride that is not a multiple of the vertex format's component (the description), or
    /// a buffer's host address that is not on its element's size (the build).
    Alignment,
    /// A vertex, index or instance buffer with no host copy.
    NoCopy,
    Procedural,
    /// Descriptions through an array of pointers.
    Layout,
    /// A description that cannot be read.
    Unreadable,
    /// Vertex format 16 whose header (the 32 bytes before the vertex buffer) is not readable
    /// title memory.
    Header,
}

impl Refusal {
    const ALL: [Refusal; 8] = [
        Refusal::VertexFormat,
        Refusal::IndexFormat,
        Refusal::Alignment,
        Refusal::NoCopy,
        Refusal::Procedural,
        Refusal::Layout,
        Refusal::Unreadable,
        Refusal::Header,
    ];

    #[cfg(feature = "diagnostics")]
    fn name(self) -> &'static str {
        match self {
            Refusal::VertexFormat => "vertex format",
            Refusal::IndexFormat => "index format",
            Refusal::Alignment => "alignment",
            Refusal::NoCopy => "no host copy",
            Refusal::Procedural => "procedural",
            Refusal::Layout => "array of pointers",
            Refusal::Unreadable => "unreadable",
            Refusal::Header => "format 16 header",
        }
    }

    fn index(self) -> usize {
        Refusal::ALL.iter().position(|r| *r == self).unwrap_or(0)
    }

    /// A build refused.
    fn count(self) {
        C[C_REFUSED + self.index()].fetch_add(1, Ordering::Relaxed);
    }

    /// A prebuild answered 0.
    fn zero(self) {
        C[C_PREBUILD_ZERO + self.index()].fetch_add(1, Ordering::Relaxed);
    }
}

// ---- the map ----

/// The layer's record of a host structure, by its name in [`MAP`].
struct Structure {
    /// The buffer it lies in: the [`Block`] of the title's structure memory its name lies in, or
    /// its [`Slab`]'s ([`lease`](Structure::lease)).
    resource: ID3D12Resource,
    /// Its card address: its name for one the title allocates, its range's for a prebuilt one.
    gpu: u64,
    /// The host's size of it.
    size: u64,
    /// Its range of a [`Slab`]: a prebuilt structure's (made by a rehydrate) or a refit lease's
    /// (`LARP_RT_REFIT_LEASE`). `None`: one the title allocates in its own memory.
    lease: Option<Arc<Lease>>,
    /// `LARP_RT_REFIT_LEASE`: an update built in a range of the layer's own at the title's
    /// destination ([`Job::leased`]), so later updates of it are leased there in place.
    refit_lease: bool,
    /// One the title allocates in a reserved [`Block`]: the span of its bytes ([`placed`]), held
    /// by the record, the top levels built over it ([`Holds`]) and every list and heap slot that
    /// names it. `None` in a slab or a block made whole.
    span: Option<Arc<Span>>,
    top: bool,
    /// Built with `ALLOW_UPDATE`.
    updatable: bool,
    /// Host build flags (without `PERFORM_UPDATE`) used when this structure was built,
    /// checked before permitting an in-place `PERFORM_UPDATE`.
    build_flags: u32,
    /// Stable signature of the geometry/instance layout used when this structure was built,
    /// checked before permitting an in-place `PERFORM_UPDATE`.
    geom_sig: u64,
    /// A top level: the bottom levels alive when it was built (what its instances may name).
    holds: Option<Arc<Holds>>,
    /// A bottom level's copy of its positions, a top level's instance
    /// array (none for a bottom level whose copy was refused, or with no triangles).
    range: Option<Arc<Range>>,
    /// A top level: the copies of the bottom levels alive when it was built.
    ranges: Option<Arc<Vec<Arc<Range>>>>,
    /// Built with `ALLOW_COMPACTION` (a clone keeps the flag; a compacted structure is not
    /// compacted again).
    compactable: bool,
    /// Where the card writes the compacted size of the full build it stands on (a [`PostBuild`]
    /// and its qword), kept through its updates: the size the title is given (only a full build
    /// asks) and sizes a compaction copy's destination from.
    compacted: Option<(Arc<PostBuild>, u32)>,
    /// An updated structure: where the card writes its newest update's compacted size.
    updated: Option<(Arc<PostBuild>, u32)>,
    /// Monotonic identifier assigned when this record was placed into `MAP`.
    record_id: u64,
    /// True when this static slab BLAS was queued for `LARP_RT_OWN_COMPACTION`.
    own_compact_tracked: bool,
    /// True once the host command list recording this structure's build has emitted it.
    submitted: AtomicBool,
}

static RECORD_ID: AtomicU64 = AtomicU64::new(1);

fn next_record_id() -> u64 {
    RECORD_ID.fetch_add(1, Ordering::Relaxed)
}

impl Structure {
    /// The qword of `slot` as the card wrote it; 0 until then (volatile: written behind the
    /// CPU's back).
    fn qword(slot: &(Arc<PostBuild>, u32)) -> u64 {
        // SAFETY: the mapping of a buffer of at least `slot + 1` qwords, alive while `post` is;
        // the card writes it whole.
        unsafe { std::ptr::read_volatile(slot.0.data.cast::<u64>().add(slot.1 as usize)) }
    }

    /// The size a compaction copy recorded now compacts it to, if the card has written it: not
    /// 0 and no more than the structure. The copy reads the structure as its newest update left
    /// it: that update's compacted size once the card has run the update, else its full
    /// build's. The title compacts two fills after the build and updates the structure every
    /// fill in between, so the copy is recorded before the card has run the last update; the
    /// build's size is written whenever the title has read it (its readback is that qword, put
    /// into title memory after the list that wrote it has run, [`size_copied`]). D3D12 keeps an
    /// update's bytes ("the memory requirement for the output acceleration structure is the
    /// same as in the input") and does not say an update keeps the compacted size; the title
    /// takes it to, sizing the copy's destination from the build's. An update's size, written,
    /// that is larger than that range refuses the copy, counted ([`placed`]); one the card
    /// writes after the copy's recording is not seen here, and the card's copy takes that size:
    /// whether updates change it at all is counted ([`Structure::resized`]).
    fn compacted_size(&self) -> Option<u64> {
        let n = [&self.updated, &self.compacted].into_iter().flatten().map(Self::qword).find(|&n| n != 0)?;
        (n <= self.size).then_some(n)
    }

    /// Its newest update's compacted size, written, is not its full build's.
    fn resized(&self) -> bool {
        let written = |slot: &Option<(Arc<PostBuild>, u32)>| slot.as_ref().map(Self::qword).filter(|&n| n != 0);
        matches!((written(&self.updated), written(&self.compacted)), (Some(update), Some(build)) if update != build)
    }
}

/// A layer buffer the host builds of one call write their compacted sizes into
/// (D3D12 post-build information), a qword a structure built with `ALLOW_COMPACTION`: mapped,
/// zero until the card has written it. Held by the structures whose sizes it has (read at a
/// compaction copy) and by the list that writes it.
struct PostBuild {
    resource: ID3D12Resource,
    data: *mut u8,
    producer: OnceLock<crate::host::QueueFence>,
    compact_seen_at: AtomicU64,
}

// SAFETY: D3D12 objects are free-threaded; `data` is a persistent mapping only read.
unsafe impl Send for PostBuild {}
// SAFETY: as above.
unsafe impl Sync for PostBuild {}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Structure {}

/// The host structures by name, in address order: a card address in a [`Block`] for one the
/// title allocates, a title address of streamed memory for a prebuilt one (the two never meet:
/// [`structure_buffer`]). A range of streamed memory taken back finds the prebuilt structures
/// named in it ([`released`]); a block released, the structures in it ([`freed`]).
static MAP: std::sync::RwLock<Option<BTreeMap<u64, Structure>>> = std::sync::RwLock::new(None);

/// The last answer of each post-build slot of the title's staging buffer (its
/// address): the layer buffer holding the compacted size and where in its mapping.
/// Pruned when staging buffers or structures are freed/released/invalidated, and capped
/// at [`SLOTS_MAX`] so `Arc<PostBuild>` is never leaked indefinitely.
const SLOTS_MAX: usize = 4096;
static SLOTS: Mutex<BTreeMap<u64, (Arc<PostBuild>, usize)>> = Mutex::new(BTreeMap::new());

fn insert_slot_bounded<T>(slots: &mut BTreeMap<u64, (Arc<T>, usize)>, dest: u64, entry: (Arc<T>, usize), cap: usize) {
    if slots.len() >= cap && !slots.contains_key(&dest) {
        // First reclaim entries whose owning structure and recording list have already dropped.
        slots.retain(|_, (post, _)| Arc::strong_count(post) > 1);
    }
    if slots.len() >= cap && !slots.contains_key(&dest) {
        // Still full of live slots: drop the oldest address entry to stay strictly bounded.
        if let Some(first) = slots.keys().next().copied() {
            slots.remove(&first);
        }
    }
    slots.insert(dest, entry);
}

fn insert_post_slot(slots: &mut BTreeMap<u64, (Arc<PostBuild>, usize)>, dest: u64, entry: (Arc<PostBuild>, usize)) {
    insert_slot_bounded(slots, dest, entry, SLOTS_MAX);
}

fn prune_slots_in<V>(slots: &mut BTreeMap<u64, V>, from: u64, to: u64) -> usize {
    let keys: Vec<u64> = slots.range(from..to).map(|(&k, _)| k).collect();
    for k in &keys {
        slots.remove(k);
    }
    keys.len()
}

fn prune_stale_slots() -> usize {
    let mut slots = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    let before = slots.len();
    slots.retain(|_, (post, _)| Arc::strong_count(post) > 1);
    before.saturating_sub(slots.len())
}

/// Removes staging post-build compaction slots belonging to a refused/freed build so
/// `size_copied` never publishes a stale compacted size or leaks `Arc<PostBuild>`.
fn invalidate_post_slots(posts: &[u64]) {
    if posts.is_empty() {
        return;
    }
    let mut slots = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    for &dest in posts {
        slots.remove(&dest);
    }
}

/// The title copies `len` bytes from `from` to `to` on `l` (its `CopyBufferRegion`). True if
/// `from` is a post-build slot the host answered ([`give_sizes`]): the title's copy of a
/// compacted size into the entry's readback buffer, which its CPU reads through `Map`
/// (`tex_readback_first_qword_q`). The host's size is stored at `to` when this list has run, in
/// place of the copy (the slot's bytes in title memory are not the answer when the copy is
/// recorded).
pub(crate) fn size_copied(l: &HostList, to: usize, from: usize, len: u64) -> bool {
    if len != 8 {
        return false;
    }
    let Some((post, at)) = SLOTS.lock().unwrap_or_else(|e| e.into_inner()).get(&(from as u64)).cloned() else {
        return false;
    };
    l.defer_write(to as *mut u8, crate::queue::Written::Mapped(at), 8);
    l.hold(Box::new(post));
    C[C_POST_GIVEN].fetch_add(1, Ordering::Relaxed);
    true
}

fn map() -> std::sync::RwLockWriteGuard<'static, Option<BTreeMap<u64, Structure>>> {
    MAP.write().unwrap_or_else(|e| e.into_inner())
}

#[inline]
fn map_read() -> std::sync::RwLockReadGuard<'static, Option<BTreeMap<u64, Structure>>> {
    MAP.read().unwrap_or_else(|e| e.into_inner())
}

/// Changes of what a top level's instance pass reads of the bottom levels in [`MAP`] (their
/// name, card address, buffer and copy), counted under the map's lock: [`live`] makes its
/// table again only after one.
static BOTTOMS: AtomicU64 = AtomicU64::new(1);

/// What the instance pass reads of a bottom level, with the chunks of its span (what a top
/// level built over it holds of its memory); `None` for a top level.
#[allow(clippy::type_complexity)]
fn bottom(s: &Structure) -> Option<(u64, usize, usize, Option<(u64, u32, u32)>)> {
    use windows::core::Interface;
    (!s.top).then(|| {
        (
            s.gpu,
            s.resource.as_raw() as usize,
            s.range.as_ref().map_or(0, |r| Arc::as_ptr(r) as usize),
            s.span.as_ref().map(|p| p.chunks()),
        )
    })
}

/// Maps `s` at `at`.
fn put(m: &mut BTreeMap<u64, Structure>, at: u64, s: Structure) {
    let new = bottom(&s);
    #[cfg(feature = "diagnostics")]
    with(&ENDED, |e| e.remove(&at));
    let old = m.insert(at, s);
    if new != old.as_ref().and_then(bottom) {
        BOTTOMS.fetch_add(1, Ordering::Relaxed);
    }
}

/// Takes the structure mapped at `at` out.
fn gone(m: &mut BTreeMap<u64, Structure>, at: u64) -> Option<Structure> {
    let old = m.remove(&at);
    if old.as_ref().is_some_and(|s| !s.top) {
        BOTTOMS.fetch_add(1, Ordering::Relaxed);
    }
    old
}

/// `LARP_BLAS_BUFFERS_ONCE` (on): a buffer shared by several BLASes is held
/// once while the live arrays are built, not cloned for each and deduplicated
/// after. `0` or `off` builds them the old way.
fn blas_buffers_once() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch_on("LARP_BLAS_BUFFERS_ONCE"))
}

/// Appends bottom-level entries and their optional holds. The table and offsets have one
/// item per bottom level; the hold lists and ranges contain only present values.
fn live_parts<'a, I, B, L, S, R>(
    items: I,
    count: usize,
    buffer_key: impl Fn(&B) -> usize,
    hold_once: bool,
) -> (Vec<u64>, Vec<u32>, Vec<B>, Vec<L>, Vec<S>, Vec<R>)
where
    I: IntoIterator<
        Item = (
            bool,
            u64,
            u64,
            u32,
            &'a B,
            Option<&'a L>,
            Option<&'a S>,
            Option<&'a R>,
        ),
    >,
    B: Clone + 'a,
    L: Clone + 'a,
    S: Clone + 'a,
    R: Clone + 'a,
{
    let mut table = Vec::with_capacity(count * 2);
    let mut offsets = Vec::with_capacity(count);
    let mut buffers = Vec::new();
    let mut held_buffers = crate::host::FastSet::with_capacity_and_hasher(count, Default::default());
    let mut leases = Vec::with_capacity(count);
    let mut spans = Vec::with_capacity(count);
    let mut ranges = Vec::with_capacity(count);
    for (top, address, gpu, offset, buffer, lease, span, range) in items {
        if top {
            continue;
        }
        table.extend_from_slice(&[address, gpu]);
        offsets.push(offset);
        // Hold a buffer shared by several BLASes (a slab, or the arena's block) once,
        // without AddRef/Release for each BLAS in it.
        if !hold_once || held_buffers.insert(buffer_key(buffer)) {
            buffers.push(buffer.clone());
        }
        if let Some(lease) = lease {
            leases.push(lease.clone());
        }
        if let Some(span) = span {
            spans.push(span.clone());
        }
        if let Some(range) = range {
            ranges.push(range.clone());
        }
    }
    (table, offsets, buffers, leases, spans, ranges)
}

/// The bottom levels alive, as a top level's instance pass reads them: the table of (name,
/// card address) in the order of the names (the two equal for a structure the title
/// allocates; the pass puts a prebuilt one's card address in place of its title address),
/// beside each entry the pool offset of its copy, what a top level built from the table holds
/// ([`Holds`]), and the copies' ranges.
struct Live {
    table: Vec<u64>,
    offsets: Vec<u32>,
    holds: Arc<Holds>,
    ranges: Arc<Vec<Arc<Range>>>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Live {}
// SAFETY: as above.
unsafe impl Sync for Live {}

/// [`Live`]s made, for the report.
static TABLES: AtomicU64 = AtomicU64::new(0);

/// The last [`Live`] made and the count of [`BOTTOMS`] it was made at. An
/// entry of an older count leaves the cache on replacement (in [`live`]) or
/// in [`trim_live_tables`].
static LIVE: Mutex<Option<(u64, Arc<Live>)>> = Mutex::new(None);

/// `LARP_RT_TABLE_RELEASE` (on unless `0` or `off`; from VODKA pull request
/// 2892): a stale [`Live`] table is released between top-level builds (see
/// [`trim_live_tables`]). `0` or `off` restores the old behaviour exactly:
/// a table is let go only when a newer one replaces it in [`live`].
fn rt_table_release() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_RT_TABLE_RELEASE"))
}

/// A change of bottom levels can be followed by a long gap with no top-level
/// builds. No list can reuse the old table then, but the cache still holds
/// its position ranges, slab leases and sparse spans. Retire it only if
/// already obsolete at the previous sweep, letting normal rebuilds evict it.
/// A busy cache is skipped, never blocked on.
fn take_stale_table<T>(
    cache: &Mutex<Option<(u64, T)>>,
    current: u64,
    previous: &AtomicU64,
) -> Option<(u64, T)> {
    let cutoff = previous.swap(current, Ordering::Relaxed).min(current);
    let mut kept = cache.try_lock().ok()?;
    match kept.as_ref() {
        Some((at, _)) if *at < cutoff => kept.take(),
        _ => None,
    }
}

/// Once per host sweep. Retire outside the cache lock. Recordings and
/// standing top levels keep their own references to the resources they use.
pub(crate) fn trim_live_tables() {
    if rt_table_release() {
        static PREVIOUS: AtomicU64 = AtomicU64::new(0);
        if let Some((_, stale)) =
            take_stale_table(&LIVE, BOTTOMS.load(Ordering::Relaxed), &PREVIOUS)
        {
            crate::host::retire(stale);
        }
    }
    if crate::cardmem::pressed() {
        let _ = trim_spare_slabs();
    }
}

/// The bottom levels alive now ([`Live`]): the one made last while no bottom level changed
/// since, else made here (the map is locked for the reading of its entries only).
fn live() -> Arc<Live> {
    if let Some(live) = opt::live_lean() {
        return live;
    }
    let mut kept = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let hold_once = blas_buffers_once();
    let (at, table, offsets, mut buffers, leases, spans, ranges) = {
        let m = map_read();
        let at = BOTTOMS.load(Ordering::Relaxed);
        if let Some((made_at, live)) = kept.as_ref()
            && *made_at == at
        {
            return live.clone();
        }
        // Build the persistent arrays directly, in the order of title addresses.
        let count = m.as_ref().map_or(0, |m| m.values().filter(|s| !s.top).count());
        let items = m
            .as_ref()
            .into_iter()
            .flat_map(|m| m.iter())
            .map(|(&address, s)| {
                (
                    s.top,
                    address,
                    s.gpu,
                    s.range.as_ref().map_or(NONE, |r| r.at as u32),
                    &s.resource,
                    s.lease.as_ref(),
                    s.span.as_ref(),
                    s.range.as_ref(),
                )
            });
        let (table, offsets, buffers, leases, spans, ranges) =
            live_parts(items, count, |r| r.as_raw() as usize, hold_once);
        (at, table, offsets, buffers, leases, spans, ranges)
    };
    if !hold_once {
        // As before: every BLAS's buffer held, then each buffer once, by address.
        buffers.sort_unstable_by_key(|r| r.as_raw() as usize);
        buffers.dedup_by_key(|r| r.as_raw() as usize);
    }
    let live = Arc::new(Live {
        table,
        offsets,
        ranges: Arc::new(ranges),
        holds: Arc::new(Holds { buffers, leases, spans }),
    });
    TABLES.fetch_add(1, Ordering::Relaxed);
    *kept = Some((at, live.clone()));
    live
}

/// What a top level holds of the bottom levels alive when it was built ([`Live`]): the buffers
/// they lie in, each once (the arena's [`Block`], the [`Slab`]s), the prebuilt ones'
/// ranges ([`Lease`]) and the spans of the others' bytes in a reserved block ([`Span`]), so
/// that no buffer a top level's instances may name is released, no slab range is another
/// structure's, and no chunk of a bottom level's memory is unmapped, while the top level stands
/// or a list that built or used it is not reset (a top-level build may read its bottom levels).
/// (A range of the arena is the title's to hand out again, by its own order.)
struct Holds {
    #[allow(dead_code)]
    buffers: Vec<ID3D12Resource>,
    #[allow(dead_code)]
    leases: Vec<Arc<Lease>>,
    #[allow(dead_code)]
    spans: Vec<Arc<Span>>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Holds {}
// SAFETY: as above.
unsafe impl Sync for Holds {}

/// What a top level holds, held by a list as one thing.
struct Held(#[allow(dead_code)] Arc<Holds>);
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Held {}

/// `list` keeps what a top level holds until it is reset: the set once, whatever its
/// length.
fn keep_holds(list: &HostList, holds: &Arc<Holds>) {
    if list.first(Arc::as_ptr(holds) as usize) {
        list.hold(Box::new(Held(holds.clone())));
    }
}

/// `list` keeps the span of a structure's bytes (if it has one) until it is reset: once.
fn keep_span(list: &HostList, span: &Option<Arc<Span>>) {
    if let Some(span) = span
        && list.first(Arc::as_ptr(span) as usize)
    {
        list.hold(Box::new(span.clone()));
    }
}

/// The record at `at` ends, as the title gives the memory there back (counted: a structure
/// was there, or none was).
fn end_at(at: u64) {
    let gone = map().as_mut().and_then(|m| gone(m, at));
    C[if gone.is_some() { C_FREED } else { C_FREED_OTHER }].fetch_add(1, Ordering::Relaxed);
    ended(at, gone);
}

/// The structure at `at`, taken out of the map, ends: the heap slots that show it stop, and the
/// diagnostics' records of it. Dropped here, with no lock of this module held: its buffer, and
/// its range of a [`Slab`], live on while a top level or a list holds them.
fn ended(at: u64, gone: Option<Structure>) {
    // The heap slots that show it keep it until the title writes them again.
    if let Some(old) = heap_slots().as_mut().and_then(|s| s.built.remove(&at)) {
        crate::host::retire(old);
    }
    #[cfg(feature = "diagnostics")]
    {
        with(&MADE, |m| m.remove(&at));
        with(&TOPS, |m| m.remove(&at));
    }
    drop(gone);
}

/// The streaming allocator takes back `[at, at + len)` of its arena (`crate::pager`, a block or
/// a small page's slots, beside `crate::pieces::released`): the structures named in it end, as
/// [`freed`] ends one. On the console a prebuilt structure is bytes of its resource's memory
/// and goes with it; the title frees none. A structure the title
/// allocates is named by a card address, which never lies in streamed memory's range
/// ([`structure_buffer`]), so only prebuilt ones are found here (any other is counted).
///
/// Called under the title's pager lock and the allocator's, from a title thread: this module's
/// locks are taken one at a time here ([`MAP`], then [`HEAP_SLOTS`], the diagnostics' maps, and
/// [`SLABS`] and the positions' pool as the structures drop), and no lock of this module is held
/// where the pager's are taken.
pub(crate) fn released(at: usize, len: usize) {
    if made().is_none() || len == 0 {
        return;
    }
    let (from, to) = (at as u64, at as u64 + len as u64);
    let ended_here: Vec<(u64, Structure)> = {
        let mut m = map();
        let Some(m) = m.as_mut() else { return };
        let names: Vec<u64> = m.range(from..to).map(|(&a, _)| a).collect();
        names.into_iter().filter_map(|a| gone(m, a).map(|s| (a, s))).collect()
    };
    {
        let mut slots = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
        prune_slots_in(&mut slots, from, to);
    }
    for (name, s) in ended_here {
        C[C_ENDED_WITH_MEMORY].fetch_add(1, Ordering::Relaxed);
        if s.lease.is_none() {
            C[C_ENDED_UNLEASED].fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(feature = "diagnostics")]
        with(&ENDED, |e| e.insert(name, ()));
        ended(name, Some(s));
    }
}

/// The host GPU address of the top level a structure view names, for a translated query
/// (`draw.rs`): the host structure mapped at `title`, else our empty one; kept alive with
/// what it holds until `list` is reset. `None` before [`Ready`] is made: the dispatch is
/// dropped. Counted for the program `hash` (as logs name it), whose structure view `view`
/// (its slot: `sites::view_slot` for a program of the table, the `k` a replacement's
/// declaration gives otherwise) this is.
///
/// Beside it, from the same look-up, the address of that top level's instance array
/// ([`SLOT_INSTANCES`]): for the empty top level, or one with no instances, the pool's start
/// (a top level with no instances has no hit, so it is not read).
pub(crate) fn structure(list: &HostList, title: Option<u64>, hash: &str, view: u32) -> Option<(u64, u64)> {
    #[cfg(feature = "diagnostics")]
    if let (Some(t), Some(k)) = (title, u64::from_str_radix(hash, 16).ok().and_then(larp_shader::emit::sites::program)) {
        with(&BOUND_TOPS, |m| m.insert((k, view), t));
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = view;
    let ready = made();
    let Some(ready) = ready else {
        count(hash, P_DROPPED);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                "host ray tracing: a program translated with ray queries is dispatched before the host side is ready \
                 (no builder call yet, the builder not hooked, or the tier refused): its dispatches are dropped until it is"
            );
        });
        return None;
    };
    let pool = ready.copies.gpu;
    if let Some(title) = title
        && let Some(s) = map_read().as_ref().and_then(|m| m.get(&title)).filter(|s| s.top)
    {
        list.keep(&s.resource);
        keep_span(list, &s.span);
        if let Some(holds) = &s.holds {
            keep_holds(list, holds);
        }
        if let Some(r) = &s.ranges {
            list.hold(Box::new(r.clone()));
        }
        let array = match &s.range {
            Some(r) => {
                list.hold(Box::new(r.clone()));
                pool + r.at
            }
            None => pool,
        };
        count(hash, P_BOUND_HOST);
        return Some((s.gpu, array));
    }
    list.keep(&ready.empty);
    count(hash, P_BOUND_EMPTY);
    Some((ready.empty_gpu, pool))
}

// ---- the prebuilt structures' buffers ----

/// The size of a [`Slab`]. Structures are ranges of it on 256 bytes, so a structure costs its
/// own bytes and not the 64 KiB a buffer of its own is placed on; one slab is one piece of a heap of
/// `crate::heaps` (made and released without the kernel's allocation). Not measured: the sizes
/// of the prebuilt structures alive (the report gives their bytes against the slabs').
const SLAB: u64 = 4 << 20;

/// A structure over this many bytes has a slab of its own, of its size: one over half a slab
/// would leave the rest of it to smaller ones only (as `crate::pieces` gives a piece over half
/// a large buffer a buffer of its own).
const SLAB_OWN: u64 = SLAB / 2;

/// A buffer of the layer's in the structures' state that prebuilt structures lie in, several to
/// it, each in a range on 256 bytes (D3D12's alignment of a structure's address) ([`Lease`]).
struct Slab {
    resource: ID3D12Resource,
    gpu: u64,
    len: u64,
    free: Runs,
    /// Bytes leased.
    used: u64,
}

/// The slabs by the order they were made in, which is the order a range is looked for in: the
/// oldest fill first, and the newest are the first to empty and go.
struct Slabs {
    by_id: BTreeMap<u64, Slab>,
    next: u64,
    /// Leases alive and their bytes, for the report.
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    leases: u64,
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    leased: u64,
    /// Empty full-sized [`SLAB`] buffers kept warm up to [`spare_slabs`].
    spares: Vec<Slab>,
    /// Streamed memory window `[base, base + len)`, if opened; spares overlapping it are discarded.
    window: Option<(u64, u64)>,
}

impl Slabs {
    fn keep_spare(&mut self, slab: Slab) -> Option<Slab> {
        let in_window = self.window.is_some_and(|(base, len)| meets(slab.gpu, slab.len, base, len));
        if slab.len == SLAB && !in_window && self.spares.len() < spare_slabs() {
            self.spares.push(slab);
            None
        } else {
            Some(slab)
        }
    }

    fn drain_spares(&mut self) -> Vec<Slab> {
        std::mem::take(&mut self.spares)
    }
}

fn meets(gpu: u64, width: u64, base: u64, len: u64) -> bool {
    gpu < base + len && base < gpu + width
}

const SPARE_SLABS_DEFAULT: usize = 4;

fn parse_spare_slabs(raw: Option<&str>) -> usize {
    raw.and_then(|v| v.trim().parse::<usize>().ok()).map_or(SPARE_SLABS_DEFAULT, |n| n.min(32))
}

fn spare_slabs() -> usize {
    static MOST: OnceLock<usize> = OnceLock::new();
    *MOST.get_or_init(|| parse_spare_slabs(std::env::var("LARP_RT_SPARE_SLABS").ok().as_deref()))
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Slabs {}

static SLABS: Mutex<Slabs> = Mutex::new(Slabs {
    by_id: BTreeMap::new(),
    next: 0,
    leases: 0,
    leased: 0,
    spares: Vec::new(),
    window: None,
});

fn slabs() -> std::sync::MutexGuard<'static, Slabs> {
    SLABS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Drains idle RT spare slabs, transient UAV spare buffers, idle decoded-input pages,
/// and stale `SLOTS` entries. Returns the total GPU buffer bytes released (for callers in
/// `cardmem/trim.rs` and `cardmem/commit.rs`).
pub(crate) fn trim_spare_slabs() -> usize {
    let mut freed_bytes = 0usize;
    let released = slabs().drain_spares();
    if !released.is_empty() {
        C[C_SLABS_RELEASED].fetch_add(released.len() as u64, Ordering::Relaxed);
        for b in released {
            freed_bytes = freed_bytes.saturating_add(b.len as usize);
            crate::host::retire_release(b.len as usize, b.resource);
        }
    }
    for pool in [&TRANSIENT_SRV_SPARES, &TRANSIENT_UAV_SPARES] {
        let drained = {
            let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
            g.1 = 0;
            std::mem::take(&mut g.0)
        };
        for s in drained {
            freed_bytes = freed_bytes.saturating_add(s.cap as usize);
            crate::host::retire_release(s.cap as usize, s.resource);
        }
    }
    if let Some(ready) = made() {
        let drained = trim_decoded_pages(&ready.decoded, 0);
        for page in drained {
            freed_bytes = freed_bytes.saturating_add(page.bytes as usize);
            if let Ok(inner) = Arc::try_unwrap(page) {
                crate::host::retire_release(inner.bytes as usize, inner.resource);
            }
        }
    }
    let _ = prune_stale_slots();
    freed_bytes
}

/// A structure's range of a [`Slab`]: its bytes are free again when its last holder drops it.
/// The holders are the structure and every top level built while the structure was alive
/// ([`Holds`]), with the lists that built or bound such a top level until their reset. So a
/// range is another structure's only once no top level that could name the first stands or is
/// in a list not yet run: when the title takes a resource's memory back relative to the last
/// top level that named its structure was not read in the title, so the layer does not rest on
/// it (the positions' copies are held the same way, [`Range`]).
///
/// A slab whose last range is given back is kept warm up to [`spare_slabs`] (unless it meets
/// streamed memory's window); otherwise it leaves [`SLABS`] and its buffer is let go once the
/// submissions in flight have run (`crate::host::retire`).
struct Lease {
    slab: u64,
    at: u64,
    len: u64,
    resource: ID3D12Resource,
    /// The range's card address.
    gpu: u64,
    /// Non-zero while an owned static compaction copy has reserved this lease as its source.
    compacting: AtomicU32,
    /// Non-zero while a title copy has pinned this lease as its source.
    readers: AtomicU32,
}

impl Lease {
    fn can_land(&self) -> bool {
        self.readers.load(Ordering::Acquire) == 0
    }

    fn can_compact(&self) -> bool {
        self.can_land() && self.compacting.load(Ordering::Acquire) == 0
    }
}

struct ReaderPin(Arc<Lease>);

impl ReaderPin {
    fn new(lease: Arc<Lease>) -> Self {
        lease.readers.fetch_add(1, Ordering::AcqRel);
        Self(lease)
    }
}

impl Drop for ReaderPin {
    fn drop(&mut self) {
        self.0.readers.fetch_sub(1, Ordering::AcqRel);
    }
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Lease {}

impl Lease {
    /// A range for a structure of `size` bytes: in the first slab with room, else in a warm
    /// spare slab, else in a new one; over [`SLAB_OWN`] bytes, a slab of its own. `None` when
    /// no buffer could be made (counted).
    fn take(size: u64) -> Option<Lease> {
        let len = size.max(1).next_multiple_of(256);
        let mut s = slabs();
        let found = if len > SLAB_OWN {
            None
        } else {
            s.by_id.iter_mut().find_map(|(&id, b)| b.free.take(len).map(|at| (id, at)))
        };
        let (id, at) = match found {
            Some(f) => f,
            None => {
                let whole = if len > SLAB_OWN { len } else { SLAB };
                let spare = if len <= SLAB_OWN { s.spares.pop() } else { None };
                let (resource, gpu, mut free) = match spare {
                    Some(b) => (b.resource, b.gpu, Runs::new(b.len)),
                    None => {
                        let (resource, _) = structure_buffer(whole, "ray tracing prebuilt structures", false)?;
                        crate::host::name(&resource, || "host ray tracing: prebuilt structures".into());
                        // SAFETY: a live buffer.
                        let gpu = unsafe { resource.GetGPUVirtualAddress() };
                        C[C_SLABS_MADE].fetch_add(1, Ordering::Relaxed);
                        (resource, gpu, Runs::new(whole))
                    }
                };
                let at = free.take(len)?;
                let id = s.next;
                s.next += 1;
                s.by_id.insert(id, Slab { resource, gpu, len: whole, free, used: 0 });
                (id, at)
            }
        };
        let b = s.by_id.get_mut(&id)?;
        b.used += len;
        let (resource, gpu) = (b.resource.clone(), b.gpu + at);
        s.leases += 1;
        s.leased += len;
        Some(Lease {
            slab: id,
            at,
            len,
            resource,
            gpu,
            compacting: AtomicU32::new(0),
            readers: AtomicU32::new(0),
        })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let emptied = {
            let mut s = slabs();
            s.leases -= 1;
            s.leased -= self.len;
            match s.by_id.get_mut(&self.slab) {
                Some(b) => {
                    b.free.give(self.at, self.len);
                    b.used -= self.len;
                    if b.used == 0 {
                        s.by_id.remove(&self.slab).and_then(|removed| s.keep_spare(removed))
                    } else {
                        None
                    }
                }
                None => None,
            }
        };
        if let Some(b) = emptied {
            C[C_SLABS_RELEASED].fetch_add(1, Ordering::Relaxed);
            crate::host::retire_release(b.len as usize, b.resource);
        }
    }
}

/// The slabs now: (leases, their bytes, slabs, their bytes, slabs of one structure each).
#[cfg(feature = "diagnostics")]
fn slab_counts() -> (u64, u64, usize, u64, usize) {
    let s = slabs();
    let own = s.by_id.values().filter(|b| b.len != SLAB).count();
    (s.leases, s.leased, s.by_id.len(), s.by_id.values().map(|b| b.len).sum(), own)
}

// ---- the title's structure memory ----
//
// Lock order: the title's arena lock (taken inside its size and owns entries, `crate::bvh`)
// is never taken while a lock of this module is held; [`BLOCKS`] is taken alone, or before
// [`MAP`]'s ([`range_at`] lets it go first; [`freed`] takes them one after the other); the
// slabs' lock ([`SLABS`]) is held while a structure buffer is made, which takes no other lock
// of this module. A structure dropped under [`MAP`]'s lock gives its range back ([`SLABS`], the
// positions' pool): those are taken after [`MAP`]'s there and never before it. The reserved
// buffers' lock (`crate::sparse`) comes after every lock of this module: a span is taken or
// dropped under any of them or none (a record, a range, what a top level holds or a heap slot
// shows dropped under its lock; [`placed`] takes one with [`BLOCKS`] let go), and that module
// takes none of this one's.

/// A block of structure memory the title asked for (`xmem_alloc_wc_256_or_break`): a host
/// buffer in the structures' state, named by its card address ([`BLOCKS`]). It is a reserved
/// buffer ([`Sparse`], chunks of [`BLOCK_CHUNK`]) mapped where structures lie ([`placed`]):
/// the title sizes the arena's block for all it may hold and a top level's for its capacity,
/// not its instance count, and a structure in it is named by its address there. Where a
/// reserved buffer cannot be made the block is made whole.
struct Block {
    resource: ID3D12Resource,
    /// The reserved buffer it is; `None` for a block made whole.
    sparse: Option<Arc<Sparse>>,
    /// The size the title asked for.
    len: u64,
    /// The buffer's bytes (the size on D3D12's or a heap piece's step, or on a reserved
    /// buffer's chunk).
    width: u64,
    /// The title's arena lies over it (seen when a build or copy was given a range of it).
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    arena: bool,
}

/// The blocks alive by card address, and the addresses of blocks the title's own function made
/// where no buffer could be made (title memory: no structure is built there, and their free is
/// the title's).
struct Blocks {
    by_gpu: BTreeMap<u64, Block>,
    title: BTreeSet<u64>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Blocks {}

static BLOCKS: Mutex<Blocks> = Mutex::new(Blocks { by_gpu: BTreeMap::new(), title: BTreeSet::new() });

fn blocks() -> std::sync::MutexGuard<'static, Blocks> {
    BLOCKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Buffers made one after another that met streamed memory's range, at most, before the
/// making is given up (a block or slab then has no buffer).
const ASIDE_MOST: usize = 16;

/// A device-local buffer of `size` bytes in the structures' state (`what` it is for, as
/// [`buffer`] logs it) whose card range does not meet the address range of streamed memory
/// (`crate::pager::meets_window`): one that does is kept aside until another is made, then
/// released (never named by anything, it goes at once), so that the next is not the same
/// range again. A structure in such a buffer is named by its card address, a prebuilt one by
/// its address in streamed memory: so no name is both, and the title's window test on a top
/// level's view address (`xmem_bvh_tlas_srv_init_q`, which rebases an address inside window
/// A) is never true. With `reserved`, a reserved buffer ([`Sparse`], chunks of
/// [`BLOCK_CHUNK`]; its card range is its whole size, and one set aside costs no memory) where
/// one can be made, else a whole one. `None` when no buffer could be made, or every one tried
/// met the range.
fn structure_buffer(size: u64, what: &'static str, reserved: bool) -> Option<(ID3D12Resource, Option<Arc<Sparse>>)> {
    const STATE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE;
    let mut aside = Vec::new();
    loop {
        let sparse = if reserved { Sparse::new(size, BLOCK_CHUNK, STATE, Class::Structures) } else { None };
        let made = match sparse {
            Some(s) => {
                crate::host::note_buffer(what, s.resource(), size);
                (s.resource().clone(), Some(s))
            }
            None => {
                if reserved {
                    crate::sparse::whole(Class::Structures);
                }
                (buffer(size, STATE, what)?, None)
            }
        };
        // SAFETY: a live buffer.
        let (gpu, width) = unsafe { (made.0.GetGPUVirtualAddress(), made.0.GetDesc().Width) };
        if !crate::pager::meets_window(gpu, width) {
            return Some(made);
        }
        C[C_ASIDE].fetch_add(1, Ordering::Relaxed);
        if aside.len() >= ASIDE_MOST {
            tracing::warn!(
                tries = ASIDE_MOST + 1,
                size,
                "host ray tracing: every structure buffer made met streamed memory's address range; none is made"
            );
            return None;
        }
        aside.push(made);
    }
}

/// In place of `xmem_alloc_wc_256_or_break(size)`: a host buffer of `size` bytes in the
/// structures' state ([`structure_buffer`]), and its card address, the name the title uses for
/// the block from now on. The title's own function (`title`) makes it without host ray tracing
/// ([`ready`]), and where no buffer could be made: rather than a null the title breaks on,
/// title memory, in which every build is then refused as in no block of ours (counted, said
/// once), and whose free is the title's.
pub(crate) fn block(size: u64, title: impl FnOnce(u64) -> u64) -> u64 {
    if ready().is_none() {
        return title(size);
    }
    let Some((resource, sparse)) = structure_buffer(size, "ray tracing structure memory", true) else {
        C[C_BLOCKS_TITLE].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                size,
                "host ray tracing: no buffer for a block of the title's structure memory; the title's function makes it \
                 in title memory, and no structure is built in it"
            );
        });
        let at = title(size);
        if at != 0 {
            blocks().title.insert(at);
        }
        return at;
    };
    crate::host::name(&resource, || format!("host ray tracing: structure memory, {size} bytes"));
    // SAFETY: a live buffer.
    let (gpu, width) = unsafe { (resource.GetGPUVirtualAddress(), resource.GetDesc().Width) };
    blocks().by_gpu.insert(gpu, Block { resource, sparse, len: size, width, arena: false });
    C[C_BLOCKS_MADE].fetch_add(1, Ordering::Relaxed);
    tracing::trace!(at = format_args!("{gpu:#x}"), size, "host ray tracing: a block of the title's structure memory made");
    gpu
}

/// In place of `xmem_free_bvh(at)`: what the title gives back. True: the title's own function
/// runs after (it gives the address to the arena or the write-combined heap).
///
/// - A range the title's arena handed out (its owns entry, then its size entry not 0): the
///   record there ends, and the arena has the range back by the title's own free.
/// - A block of ours: the records in it end and its buffer is released once the submissions in
///   flight have run (`crate::host::retire`; a list or top level holding it keeps it until
///   then). The arena's block has the address of the first range the arena can hand out: the
///   arena's size entry tells them apart, 0 for its base when nothing is handed out there,
///   which is so whenever the title frees the block (at a re-creation after everything was
///   evicted, while the old arena is current; at the device's end, with the arena gone).
/// - A block the title's function made (no buffer): the title's.
/// - Anything else (no caller was found to pass one: a prebuilt entry's +0x20 is freed only
///   when the write-combined heap owns it, `xmem_bvh_deferred_free_list_flush_q`): counted,
///   its record (if any) ends, and the title's function does what it does with it.
///
/// Without host ray tracing nothing here was made, and the title's function runs.
pub(crate) fn freed(at: u64) -> bool {
    if at == 0 || made().is_none() {
        return true;
    }
    // The title's arena first: its entries take a lock of the title's.
    if crate::bvh::in_arena(at) && crate::bvh::handed_out(at) != 0 {
        end_at(at);
        arrays_end(at, 1);
        invalidate_post_slots(&[at]);
        return true;
    }
    let (block, title) = {
        let mut b = blocks();
        match b.by_gpu.remove(&at) {
            Some(block) => (Some(block), false),
            None => (None, b.title.remove(&at)),
        }
    };
    if let Some(block) = block {
        let ended_here: Vec<(u64, Structure)> = {
            let mut m = map();
            m.as_mut().map_or_else(Vec::new, |m| {
                let names: Vec<u64> = m.range(at..at + block.len).map(|(&a, _)| a).collect();
                names.into_iter().filter_map(|a| gone(m, a).map(|s| (a, s))).collect()
            })
        };
        {
            let mut slots = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            prune_slots_in(&mut slots, at, at + block.len);
        }
        for (name, s) in ended_here {
            ended(name, Some(s));
        }
        arrays_end(at, block.len);
        C[C_BLOCKS_RELEASED].fetch_add(1, Ordering::Relaxed);
        // (a reserved block's memory goes once no span of it is left either)
        crate::host::retire((block.resource, block.sparse));
        return false;
    }
    if !title {
        C[C_FREED_NEITHER].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                "host ray tracing: the title frees structure memory at an address that is neither a range its arena \
                 handed out nor a block; the title's function frees it (the first 8 are said)"
            );
        }
        end_at(at);
        arrays_end(at, 1);
        invalidate_post_slots(&[at]);
    }
    true
}

/// The block a structure the title allocated at `dest` lies in, and the size of the range the
/// title gave it: the arena's size entry for an address in the arena's block (0 for one it did
/// not hand out), the block's size for a block's own address, else 0; with the block's
/// reserved buffer and `dest`'s offset in it. `None`: in no block of ours. Calls the arena's
/// entries, which take a lock of the title's: with no lock of the layer held.
#[derive(Clone)]
struct BlockRange {
    resource: ID3D12Resource,
    range: u64,
    sparse: Option<(Arc<Sparse>, u64)>,
}

impl BlockRange {
    /// Acquire backing at the original sparse block and offset without calling the title arena.
    fn sparse_span(&self, bytes: u64) -> Option<Arc<Span>> {
        let (sparse, offset) = self.sparse.as_ref()?;
        sparse.span(*offset, bytes).map(Arc::new)
    }
}

fn range_at(dest: u64) -> Option<BlockRange> {
    let in_arena = crate::bvh::in_arena(dest);
    let handed = if in_arena { crate::bvh::handed_out(dest) } else { 0 };
    let mut b = blocks();
    let (&base, block) = b.by_gpu.range_mut(..=dest).next_back()?;
    if dest >= base + block.len {
        return None;
    }
    let range = if in_arena {
        block.arena = true;
        handed
    } else if dest == base {
        block.len
    } else {
        0
    };
    Some(BlockRange { resource: block.resource.clone(), range, sparse: block.sparse.clone().map(|s| (s, dest - base)) })
}

/// `LARP_RT_RANGE_BOUND` (on): every build is bounded by the range the title gave its
/// destination, not only builds in a reserved block (a span). `0` or `off` bounds by the span alone.
fn rt_range_bound() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch_on("LARP_RT_RANGE_BOUND"))
}

/// `LARP_RT_UPDATE_REVALIDATE` (default on, `0` or `off` restores): from larpcity pull
/// request 6887 (ExzoTikStyle, GPL-3.0-or-later), adapted. An update source is revalidated
/// when its build is recorded (not only when the call reserved its span), and a build that
/// falls back to a full build reacquires one bounded larger span; refusals decided
/// before recording are marked and cleared in batch order (see `refuse_build`), and
/// bottom/top runs are recorded in turn so instance tables snapshot published builds.
/// Causeway has no cached-decode path, so upstream's index-cache identity tie has no
/// counterpart here. The room check under the map in `record_jobs` remains the guard
/// that no build writes past its span or range.
fn rt_update_revalidate() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch_on("LARP_RT_UPDATE_REVALIDATE"))
}

/// The bytes a build writes at its destination: an update, the standing structure's size
/// (`standing`; a full build's when none is mapped there); a full build, `full`.
#[inline]
fn build_writes(updating: bool, standing: Option<u64>, full: u64) -> u64 {
    if updating {
        standing.unwrap_or(full)
    } else {
        full
    }
}

/// The most bytes a build may write at its destination: the span taken for it in a reserved
/// block (`span`) and the range the title gave the destination (`range`, a build into a block),
/// whichever is smaller. Neither (a rehydrate's): not limited here, its lease's size is.
#[inline]
fn build_room(span: Option<u64>, range: Option<u64>) -> u64 {
    span.unwrap_or(u64::MAX).min(range.unwrap_or(u64::MAX))
}

/// Where a build or copy of the title's at `dest` goes: its block's buffer, when the host's
/// size `need` fits the range the title gave it ([`range_at`]), with the span of its `need`
/// bytes in a reserved block: taken here, so that they are mapped before the list that writes
/// them runs (a chunk is mapped before the first build into it: mapping a tile into an
/// acceleration structure invalidates its contents). Else refused, counted, and the record at
/// `dest` ends (the title's structure there is not built); refused too where no heap memory can
/// be had for the span (counted by `crate::sparse`). `what`: the kind of call, for the line.
fn placed(
    dest: u64,
    need: u64,
    what: &'static str,
) -> Option<(BlockRange, Option<Arc<Span>>)> {
    let refuse = |why: Option<usize>| {
        if let Some(why) = why {
            C[why].fetch_add(1, Ordering::Relaxed);
        }
        if !rt_update_revalidate() {
            map().as_mut().and_then(|m| gone(m, dest));
        }
        None
    };
    match range_at(dest) {
        None | Some(BlockRange { range: 0, .. }) => refuse(Some(C_UNPLACED)),
        Some(block) if need > block.range => {
            let range = block.range;
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    at = format_args!("{dest:#x}"),
                    host = need,
                    range,
                    what,
                    "host ray tracing: a structure's host size is larger than the range the title gave it; refused \
                     (the first 8 are said)"
                );
            }
            refuse(Some(C_LARGER))
        }
        Some(block) if block.sparse.is_none() => Some((block, None)),
        Some(block) => match block.sparse_span(need) {
            Some(span) => Some((block, Some(span))),
            None => refuse(None),
        },
    }
}

/// Streamed memory's range `[base, base + len)` was reserved (`crate::pager::open`): a
/// structure buffer made before it, whose card range meets it, is counted and said (none is
/// expected: the title makes its structure memory after its pager's).
pub(crate) fn window_opened(base: u64, len: u64) {
    let blocks = blocks().by_gpu.iter().filter(|(g, b)| meets(**g, b.width, base, len)).count();
    let slabs = {
        let mut s = slabs();
        s.window = Some((base, len));
        s.spares.retain(|b| !meets(b.gpu, b.len, base, len));
        s.by_id.values().filter(|b| meets(b.gpu, b.len, base, len)).count()
    };
    let n = (blocks + slabs) as u64;
    if n > 0 {
        MET_AT_OPEN.fetch_add(n, Ordering::Relaxed);
        tracing::warn!(
            n,
            "host ray tracing: structure buffers made before streamed memory's range was reserved meet it"
        );
    }
}

/// The blocks alive: (the arena's: blocks, bytes; the others': blocks, bytes).
#[cfg(feature = "diagnostics")]
fn block_counts() -> (u64, u64, u64, u64) {
    let b = blocks();
    let (arena, other): (Vec<&Block>, Vec<&Block>) = b.by_gpu.values().partition(|b| b.arena);
    let bytes = |v: &[&Block]| v.iter().map(|b| b.width).sum::<u64>();
    (arena.len() as u64, bytes(&arena), other.len() as u64, bytes(&other))
}

// ---- heap slots ----
//
// Title view-heap slots that hold a structure view show, at the same host index, the host top
// level at that view's address: for programs that pick their structure from the heap by an
// index they read from memory. A top level's name is its card address and never changes, so
// a slot shows our empty top level until the first build there has run ([`Remake`], once per
// top level), and that address from then on; a build afterwards is in place and changes only
// what the slot keeps ([`shown_built`]). (Before the first build the address holds no
// structure D3D12 may trace; the title's window test leaves the view's address as it is.)

/// A top level, as a heap slot shows it and keeps it: its buffer, the span of its bytes in a
/// reserved block, and the bottom levels it holds.
#[derive(Clone)]
struct Shown {
    resource: ID3D12Resource,
    gpu: u64,
    span: Option<Arc<Span>>,
    holds: Option<Arc<Holds>>,
}

/// The slots, by the title slot's handle: the title address of the top level its view names,
/// and what it shows (`None`: a null view, made before [`Ready`]).
#[derive(Default)]
struct Slots {
    by_handle: HashMap<u64, (u64, Option<Shown>)>,
    /// By title address, the newest top level whose build has finished: what a slot shows.
    built: HashMap<u64, Shown>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Slots {}

static HEAP_SLOTS: Mutex<Option<Slots>> = Mutex::new(None);

fn heap_slots() -> std::sync::MutexGuard<'static, Option<Slots>> {
    HEAP_SLOTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Counts: remakes retired (at a build's submission), remakes run (when it finished), slots made
/// while the host side was not ready, dispatches of programs that read heap structures, those
/// dispatched while no slot showed a structure.
const H_RETIRED: usize = 0;
const H_RUN: usize = 1;
const H_UNREADY: usize = 2;
const H_DISPATCHES: usize = 3;
const H_NONE_SHOWN: usize = 4;
static H: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// Makes the host slot at `at` for the title slot `handle`, which holds a structure view of the
/// top level at `title`: a structure view of the newest top level built there, else of our empty
/// one. What the slot keeps; `None` before [`Ready`] is made (the slot is made null, and made
/// again at the first bind of a program that reads it).
pub(crate) fn show(handle: u64, title: u64, at: D3D12_CPU_DESCRIPTOR_HANDLE) -> Option<ID3D12Resource> {
    let mut s = heap_slots();
    let s = s.get_or_insert_with(Slots::default);
    let shown = s.built.get(&title).cloned().or_else(|| {
        made().map(|r| Shown {
            resource: r.empty.clone(),
            gpu: r.empty_gpu,
            span: None,
            holds: None,
        })
    });
    let Some(shown) = shown else {
        H[H_UNREADY].fetch_add(1, Ordering::Relaxed);
        s.by_handle.insert(handle, (title, None));
        return None;
    };
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_UNKNOWN,
        ViewDimension: D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV { Location: shown.gpu },
        },
    };
    let host = host()?;
    // SAFETY: a slot of our heap; a structure view names no resource.
    unsafe { host.device.CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), at) };
    crate::shows::wrote(at, None, "as a structure's view");
    let resource = shown.resource.clone();
    // What it showed before goes once the submissions running now have finished.
    if let Some((_, Some(old))) = s.by_handle.insert(handle, (title, Some(shown))) {
        crate::host::retire(old);
    }
    Some(resource)
}

/// The top level at `dest` was built on `l` into `gpu` (its name), its bytes' span `span`: if
/// the slots of `dest` do not show it yet (its first build), they show it once `l`'s
/// submission has finished ([`Remake`]), the empty top level until then; else they keep what
/// it holds now.
fn shown_built(
    l: &HostList,
    dest: u64,
    resource: &ID3D12Resource,
    gpu: u64,
    span: &Option<Arc<Span>>,
    holds: &Option<Arc<Holds>>,
) {
    // `LARP_RT_SHOWN_SAFE`: always deferred through the list's submission ([`Remake`]), so what a
    // slot holds is never replaced and retired while this list is still to run.
    if !shown_safe() {
        let mut s = heap_slots();
        if let Some(s) = s.as_mut()
            && s.built.get(&dest).is_some_and(|b| b.gpu == gpu)
        {
            // Built in place: the slots show this buffer already, and keep what it holds now
            // (the bottom levels of before go once the submissions running now have finished;
            // a list that binds the slots keeps them too, `heap_structures`).
            let shown = s.built.get_mut(&dest).into_iter().chain(
                s.by_handle.values_mut().filter(|(t, _)| *t == dest).filter_map(|(_, now)| now.as_mut()),
            );
            for now in shown.filter(|n| n.gpu == gpu) {
                if let Some(old) = std::mem::replace(&mut now.holds, holds.clone()) {
                    crate::host::retire(old);
                }
                if let Some(old) = std::mem::replace(&mut now.span, span.clone()) {
                    crate::host::retire(old);
                }
            }
            return;
        }
    }
    let shown = Shown { resource: resource.clone(), gpu, span: span.clone(), holds: holds.clone() };
    l.defer_host(move || {
        H[H_RETIRED].fetch_add(1, Ordering::Relaxed);
        crate::host::retire(Remake { dest, shown: Some(shown.clone()) });
    });
}

/// `LARP_RT_SHOWN_SAFE` (default on, `0` or `off` restores): from `Androtim/MiniXS` 8b03945
/// ("Hunt 1" fixes, author Androtim, GPL-3.0-or-later). A top level built in place had its slots'
/// holds and span replaced and retired at record time, before its list ran; and a [`Remake`] that
/// ran after the top level had ended put it back among the slots shown. Now an in-place build goes
/// through the list's submission like a first one, a [`Remake`] of a top level no longer in
/// [`MAP`] (or built at another address) only retires what it holds, and one of the same address
/// refreshes the holds and span of the slots in place.
fn shown_safe() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_RT_SHOWN_SAFE", crate::switch_on("LARP_RT_SHOWN_SAFE"), "host ray tracing: top levels shown only through their list's submission"))
}

/// Dropped when the submission that builds a top level has finished: the slots of `dest` show it.
struct Remake {
    dest: u64,
    shown: Option<Shown>,
}

impl Drop for Remake {
    fn drop(&mut self) {
        let Some(shown) = self.shown.take() else { return };
        H[H_RUN].fetch_add(1, Ordering::Relaxed);
        let safe = shown_safe();
        if safe {
            // Never bring back a top level that ended, or was replaced, since its build.
            let live = map_read().as_ref().and_then(|m| m.get(&self.dest)).is_some_and(|st| st.top && st.gpu == shown.gpu);
            if !live {
                crate::host::retire(shown);
                return;
            }
        }
        let handles: Vec<u64> = {
            let mut s = heap_slots();
            let s = s.get_or_insert_with(Slots::default);
            let gpu = shown.gpu;
            let (holds_new, span_new) = (shown.holds.clone(), shown.span.clone());
            if let Some(old) = s.built.insert(self.dest, shown) {
                crate::host::retire(old);
            }
            if safe {
                // The slots that show this buffer already keep what it holds now; the others
                // are made again below.
                let mut to_remake = Vec::new();
                for (&h, (title, now)) in &mut s.by_handle {
                    if *title != self.dest {
                        continue;
                    }
                    match now.as_mut() {
                        Some(n) if n.gpu == gpu => {
                            if let Some(old) = std::mem::replace(&mut n.holds, holds_new.clone()) {
                                crate::host::retire(old);
                            }
                            if let Some(old) = std::mem::replace(&mut n.span, span_new.clone()) {
                                crate::host::retire(old);
                            }
                        }
                        _ => to_remake.push(h),
                    }
                }
                to_remake
            } else {
                s.by_handle
                    .iter()
                    .filter(|(_, (title, now))| *title == self.dest && now.as_ref().is_none_or(|n| n.gpu != gpu))
                    .map(|(&h, _)| h)
                    .collect()
            }
        };
        // Only a slot that still holds a view of this top level: one the title wrote with
        // another view since leaves the registry.
        let (now, stale): (Vec<u64>, Vec<u64>) =
            handles.into_iter().partition(|&h| crate::descriptor::structure_view_at(h) == Some(self.dest));
        if !stale.is_empty() {
            let mut s = heap_slots();
            if let Some(s) = s.as_mut() {
                for h in &stale {
                    if let Some((_, Some(old))) = s.by_handle.remove(h) {
                        crate::host::retire(old);
                    }
                }
            }
        }
        for handle in now {
            crate::descriptor::remake(handle, crate::descriptor::host::By::Write);
        }
    }
}

/// At a bind of a program that picks structures from the view heap (`shader_replace`, a
/// `.views` file's `heap` line) on `list`: the slots made before the host side was ready are
/// made, and the list keeps what every slot shows and the structure at its title address now
/// (an in-place rebuild changes what a top level holds). False before [`Ready`] is made: the
/// dispatch is dropped (counted for `hash`).
pub(crate) fn heap_structures(list: &HostList, hash: &str) -> bool {
    if made().is_none() {
        count(hash, P_DROPPED);
        return false;
    }
    H[H_DISPATCHES].fetch_add(1, Ordering::Relaxed);
    // A slot the title wrote with another view since is let go of here.
    let entries: Vec<(u64, u64)> = heap_slots()
        .as_ref()
        .map(|s| s.by_handle.iter().map(|(&h, &(t, _))| (h, t)).collect())
        .unwrap_or_default();
    let stale: Vec<u64> = entries
        .iter()
        .filter(|&&(h, t)| crate::descriptor::structure_view_at(h) != Some(t))
        .map(|&(h, _)| h)
        .collect();
    let unmade: Vec<u64> = {
        let mut s = heap_slots();
        let s = s.get_or_insert_with(Slots::default);
        for h in &stale {
            if let Some((_, Some(old))) = s.by_handle.remove(h) {
                crate::host::retire(old);
            }
        }
        s.by_handle.iter().filter(|(_, (_, now))| now.is_none()).map(|(&h, _)| h).collect()
    };
    for handle in unmade {
        crate::descriptor::remake(handle, crate::descriptor::host::By::Write);
    }
    let mut titles: Vec<u64> = Vec::new();
    let mut shown = 0usize;
    if let Some(s) = heap_slots().as_ref() {
        for (title, now) in s.by_handle.values() {
            if let Some(now) = now {
                shown += 1;
                list.keep(&now.resource);
                keep_span(list, &now.span);
                if let Some(holds) = &now.holds {
                    keep_holds(list, holds);
                }
            }
            if !titles.contains(title) {
                titles.push(*title);
            }
        }
    }
    if let Some(m) = map_read().as_ref() {
        for title in &titles {
            if let Some(s) = m.get(title).filter(|s| s.top) {
                list.keep(&s.resource);
                keep_span(list, &s.span);
                if let Some(holds) = &s.holds {
                    keep_holds(list, holds);
                }
            }
        }
    }
    if shown == 0 {
        H[H_NONE_SHOWN].fetch_add(1, Ordering::Relaxed);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                hash,
                "host ray tracing: a program that picks structures from the view heap is dispatched while no heap slot \
                 shows a structure: a slot its records name holds no structure view of the layer's"
            );
        });
    }
    true
}

/// The slots showing a host top level and the empty one, and the [`H`] counts.
#[cfg(feature = "diagnostics")]
fn heap_counts() -> [u64; 7] {
    let (mut host, mut empty) = (0u64, 0u64);
    let empty_gpu = made().map(|r| r.empty_gpu);
    if let Some(s) = heap_slots().as_ref() {
        for (_, now) in s.by_handle.values() {
            match now {
                Some(n) if Some(n.gpu) == empty_gpu => empty += 1,
                Some(_) => host += 1,
                None => {}
            }
        }
    }
    let h = |i: usize| H[i].load(Ordering::Relaxed);
    [host, empty, h(H_RETIRED), h(H_RUN), h(H_UNREADY), h(H_DISPATCHES), h(H_NONE_SHOWN)]
}

/// The pool's address ([`SLOT_POOL`]); `None` before [`Ready`] is made.
pub(crate) fn pool() -> Option<u64> {
    opt::pool_asked();
    Some(made()?.copies.gpu)
}

/// The host address of the sites' counters (`larp_shader::emit::sites::SLOT_RT_COUNTS`).
pub(crate) fn counters() -> Option<u64> {
    made().map(|r| r.counts_gpu)
}

/// A listed program bound with its walks (its translation without queries).
pub(crate) fn walks_bound(hash: &str) {
    count(hash, P_WALKS_BOUND);
    if opt::said_here(opt::SAID_BOUND, hash) {
        return;
    }
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|h| h == hash) {
        said.push(hash.to_owned());
        tracing::warn!(hash, "host ray tracing: a program with query sites runs with its walks (its translation says why)");
    }
}

/// A program that reads title memory by address and traces no host structure is bound for a
/// dispatch: one of the title's programs with a node test that is neither in the site table
/// nor replaced, whose walks read title memory where nothing
/// builds a structure. The first of each program is said once; diagnostics builds count the
/// dispatches by program for the report.
pub(crate) fn walks_unbuilt(hash: &str) {
    if !cfg!(feature = "diagnostics") && opt::said_here(opt::SAID_UNBUILT, hash) {
        return;
    }
    {
        static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.iter().any(|h| h == hash) {
            said.push(hash.to_owned());
            tracing::warn!(
                hash,
                "host ray tracing: a program runs with its walks of the console's structures, which nothing builds"
            );
        }
    }
    #[cfg(feature = "diagnostics")]
    {
        let mut u = UNBUILT.lock().unwrap_or_else(|e| e.into_inner());
        match u.iter_mut().find(|e| e.0 == hash) {
            Some(e) => e.1 += 1,
            None => u.push((hash.to_owned(), 1)),
        }
    }
}

/// [`walks_unbuilt`]'s dispatches since the last report: program, count.
#[cfg(feature = "diagnostics")]
static UNBUILT: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());

// ---- the hooks ----

/// Reads a `T` of title memory.
fn read<T: Copy + Default>(at: u64) -> Option<T> {
    if at == 0 {
        return None;
    }
    if let Some(v) = opt::windowed(at) {
        return Some(v);
    }
    let mut v = T::default();
    // The vectored-handler copy in place first, with no kernel transition per read
    // (`LARP_RT_READ_INPLACE`); a fault falls through to the read below.
    if rt_read_inplace() && crate::safecopy::copy_known(at as *const u8, (&raw mut v).cast::<u8>(), size_of::<T>()) {
        return Some(v);
    }
    // SAFETY: `v` is plain data of that many bytes.
    let bytes = unsafe { std::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), size_of::<T>()) };
    crate::host::read_into(at as *const u8, bytes).then_some(v)
}

/// `LARP_RT_READ_INPLACE` (default on, `0`/`off` restores): the ray tracing builds' small reads of title
/// memory are copied in place under the vectored handler first, as the arena reads already are
/// (`LARP_VODKA_ARENA_CACHE`), instead of one `ReadProcessMemory` each. Source VIctory-MA 23b77851
/// (MahanYTT), GPL-3.0 (VODKA's `rt.rs` has the same change).
fn rt_read_inplace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_RT_READ_INPLACE"))
}

/// One structure of a call, as the host builds it.
#[derive(Default)]
struct Job {
    dest: u64,
    top: bool,
    flags: u32,
    count: u32,
    /// Bottom level: the geometry descriptions (host addresses).
    geometries: Vec<D3D12_RAYTRACING_GEOMETRY_DESC>,
    /// Bottom level: packed index buffers to decode (geometry, source, triangles, corner swap).
    decodes: Vec<(usize, (u64, u64), u32, bool, u32)>,
    /// Bottom level: quantised positions (vertex format 16) to decode (geometry, source of the
    /// header and vertices, vertices, stride).
    positions: Vec<(usize, (u64, u64), u32, u32)>,
    /// Bottom level: each geometry's 3x4 transform (geometry, title address, its 48 bytes as
    /// read at the call), put in the list's upload memory where the build reads it
    /// ([`place_transforms`]). The title writes a transform only where it makes the record
    /// that holds it (`rt_MakeBvhRecord_Prebuild`, `rt_make_blob_bvh_record`,
    /// `rt_bvh_record_copy`), before it hands the record to the call, in memory of the
    /// coherent heap no object holds; nothing on the GPU but the builder reads it.
    transforms: Vec<(usize, u64, [u32; 12])>,
    /// Top level: the title's instance array (host address, its bias from 16 bytes).
    instances: Option<(u64, u32)>,
    /// Top level: its instance array's range ([`instance_array`]).
    array: Option<Arc<Range>>,
    /// The host's sizes of the structure, built in full ([`size_job`]).
    info: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO,
    /// A build's: the [`Block`] its destination lies in ([`placed`]). `None` for a rehydrate's
    /// (a prebuilt structure, in a [`Slab`]).
    block: Option<BlockRange>,
    /// The signature of this job inputs (see geom_signature; set by size_job), checked
    /// against a standing source before an in-place update is reserved or recorded.
    geom_sig: u64,
    /// The bytes reserved for this job at its destination (see placed), including when a
    /// later job of the same call updates it.
    placed_bytes: u64,
    /// An ordered refusal: no inputs were prepared for this entry; its destination is
    /// cleared when recording reaches it ([`recording_jobs`]), not when it was refused.
    refused: bool,
    /// The refusal's destination was already cleared (the switch-off marking paths).
    refusal_cleared: bool,
    /// A build's in a reserved block: the span of its destination's bytes, and the bytes it was
    /// taken for ([`placed`]).
    span: Option<(Arc<Span>, u64)>,
    /// A build's: the range the title gave its destination, read at the call with the span
    /// ([`placed`]). 0 for a rehydrate's (it has no block).
    range: u64,
    /// A build's: its range of the title's scratch buffer, the host address and the bytes
    /// ([`title_scratch`]). `None` for a rehydrate's: the title gives a rehydrate no scratch,
    /// and the layer's own is used.
    scratch: Option<(u64, u64)>,
    /// Where the title asks for the structure's compacted size (its post-build
    /// descriptions' destinations).
    posts: Vec<u64>,
    /// `LARP_RT_REFIT_LEASE`: an update built in full in a range of the layer's own at the
    /// title's destination (`Job::leased`).
    leased: bool,
    /// `LARP_RT_OWN_COMPACTION`: this rehydrated static bottom level requested `ALLOW_COMPACTION`
    /// on the layer's behalf so the layer can compact it in the background after its build lands.
    own_compaction: bool,
    /// Top level: the title's instance descriptions as read at the call, for the report.
    #[cfg(feature = "diagnostics")]
    described: Vec<[u32; 16]>,
    /// Bottom level: where each geometry's triangles are in title memory, for the report.
    #[cfg(feature = "diagnostics")]
    sources: Vec<Source>,
}

impl Job {
    /// The reservation for this job: the source it may update, where an earlier job of
    /// the same call at this destination supersedes the map snapshot (its reserved bytes
    /// and layout), else the mapped source. A leased earlier job supersedes with no
    /// title-addressed source, so this reserves a full build (a refusal marker prior
    /// likewise: its layout takes no update); the refit-lease routing in
    /// `built` decides leased jobs before this is reached.
    fn reservation(&self, earlier: &[Job], mapped: impl FnOnce() -> Option<BuildSource>) -> BuildPlan {
        let current = if self.flags & 0x20 == 0 {
            None
        } else if let Some(prior) = earlier.iter().rev().find(|j| j.dest == self.dest) {
            (!prior.leased).then_some(BuildSource {
                layout: (prior.top, prior.flags & 0x1 != 0, prior.flags & !0x20, prior.geom_sig),
                bytes: prior.placed_bytes,
                gpu: self.dest,
            })
        } else {
            mapped()
        };
        plan_build(current, self.top, self.flags, self.geom_sig, self.dest, self.info.ResultDataMaxSizeInBytes)
    }
}

impl Job {
    /// An ordered refusal only. No inputs or resources are prepared for this entry.
    fn refusal(dest: u64) -> Self {
        Self { dest, refused: true, ..Default::default() }
    }

    /// The bytes this job decodes packed indices into: even an all-empty indexed build
    /// needs a live, aligned index buffer (see `index_binding`).
    fn index_len(&self) -> u64 {
        if self.decodes.is_empty() {
            return 0;
        }
        self.decodes.iter().map(|d| decoded_indices(d.2)).sum::<u64>().max(256)
    }
}

fn clear_destination(dest: u64) {
    map().as_mut().and_then(|m| gone(m, dest));
}

/// Refuse a build at `dest` in batch order: a later refusal must not evict an earlier
/// job's update source, nor a bottom level an earlier top level's instance table may
/// still name, so it is marked and cleared when recording reaches it; with no earlier
/// job depending on it, the destination ends at once. From larpcity pull request 6887
/// (fix round a1acea10), adapted: with `LARP_RT_UPDATE_REVALIDATE` off the callers keep
/// the old immediate-clear paths and never mark.
fn refuse_build(jobs: &mut Vec<Job>, dest: u64, clear: impl FnOnce(u64)) {
    if jobs.iter().any(|j| j.dest == dest || j.instances.is_some()) {
        jobs.push(Job::refusal(dest));
    } else {
        clear(dest);
    }
}

/// Keep the original indices for tables, copies and post-build slots: yields each
/// non-refused job with its batch index, clearing a refusal's destination as it is
/// reached. From larpcity pull request 6887 (fix round), adapted with the
/// switch-off `refusal_cleared` mark.
fn recording_jobs(jobs: &mut [Job], mut clear: impl FnMut(u64)) -> impl Iterator<Item = (usize, &mut Job)> {
    jobs.iter_mut().enumerate().filter_map(move |(k, job)| {
        if job.refused {
            if !job.refusal_cleared {
                clear(job.dest);
                job.refusal_cleared = true;
            }
            None
        } else {
            Some((k, job))
        }
    })
}

/// The clear of every not-yet-cleared refusal in `jobs`: no list to record the
/// preceding builds on, so the refused destinations still end.
fn clear_refusals(jobs: &[Job]) {
    for job in jobs.iter().filter(|j| j.refused && !j.refusal_cleared) {
        clear_destination(job.dest);
    }
}

/// Each run snapshots its instance tables before recording its builds. Finish
/// preceding bottom-level builds and refusals first so those snapshots see the
/// published addresses, offsets and holds. Refusal markers have `top == false`.
fn build_runs(jobs: &mut [Job]) -> impl Iterator<Item = &mut [Job]> {
    jobs.chunk_by_mut(|a, b| a.top == b.top)
}

/// Refuse `job` now: clear its destination at once and mark it (switch-off marking
/// paths in `place_transforms` and the decoded-buffer failure, where the old paths
/// retained-and-cleared).
fn refuse_now(job: &mut Job) {
    let dest = job.dest;
    clear_destination(dest);
    *job = Job::refusal(dest);
    job.refusal_cleared = true;
}

/// Where a decoded geometry's index buffer binds: an empty geometry (no triangles to
/// dispatch) binds at the buffer base, in range, rather than at the offset where its
/// zero bytes would have sat, which for a trailing empty geometry is one past the end.
fn index_binding(base: u64, at: u64, triangles: u32) -> u64 {
    if triangles == 0 { base } else { base + at }
}

/// In place of the DLL's `BuildRaytracingAccelerationStructureBatched2X(list, count, descs)`:
/// the title's asks for compacted sizes (the descriptions' post-build information) are
/// answered from the host structures.
///
/// Each structure is built at its destination, in the block of the title's structure memory
/// it lies in, when its host size fits the range the title gave it ([`placed`], decided here,
/// where no lock of the layer is held: the arena's entries take a lock of the title's), with
/// the scratch the title gave it ([`title_scratch`]).
pub(crate) fn built(list: usize, count: u32, descs: *const u8) {
    let Some(ready) = ready() else { return };
    C[C_CALL_BUILDS].fetch_add(1, Ordering::Relaxed);
    let count = u64::from(count.min(4096));
    // Every description's scratch address (+0x28): each build's range ends where the next of
    // the call begins.
    let scratches: Vec<u64> = (0..count).map(|i| read::<u64>(descs as u64 + i * 80 + 0x28).unwrap_or(0)).collect();
    let mut jobs = Vec::new();
    for i in 0..count {
        let d = descs as u64 + i * 80;
        let Some(dest) = read::<u64>(d).filter(|&a| a != 0) else { continue };
        let posts = post_asks(d);
        if let Some(mut job) = job(dest, d + 8) {
            if job.refused {
                continue;
            }
            job.posts = posts;
            size_job(ready, &mut job);
            // An update writes where its source stands and needs the source's bytes (D3D12: "the
            // memory requirement for the output acceleration structure is the same as in the
            // input"), not a full build's: the title updates a compacted structure in the range
            // it allocated at the compacted size. An update with no structure to update is made
            // a full build ([`record_jobs`]) and needs a full build's.
            let update = job.flags & 0x20 != 0;
            let routed = update && refit_lease();
            let full = job.info.ResultDataMaxSizeInBytes;
            let (need, what);
            if routed {
                // What stands at the destination now: level, whether it takes updates, its
                // size, the flags and geometry signature it was built with, whether it lies in
                // a range of the layer's own (a rehydrate's slab or a refit lease) and whether
                // it is a refit lease (`LARP_RT_REFIT_LEASE`).
                let mapped = map_read().as_ref().and_then(|m| m.get(&dest)).map(|s| {
                    (s.top, s.updatable, s.size, s.build_flags, s.geom_sig, s.lease.is_some(), s.refit_lease)
                });
                let geom_sig = geom_signature(job.top, job.count, &job.geometries);
                let takes_update = mapped.is_some_and(|(top, updatable, _, build_flags, sig, _, _)| {
                    update_compatible((top, updatable, build_flags, sig), job.top, job.flags & !0x20, geom_sig)
                });
                let standing = takes_update.then(|| mapped.map(|s| s.2)).flatten();
                let prebuilt = mapped.is_some_and(|s| s.5 && !s.6);
                let leased = mapped.filter(|s| s.6).map(|_| takes_update);
                // (the arena's entry is read with no lock of this module held, as `placed` does)
                let title_range = range_at(dest).map(|b| b.range);
                (need, what) = match standing {
                    Some(size) => (size, "an update"),
                    None => (full, "an update with no structure, a full build"),
                };
                match refit_decision(true, true, takes_update, prebuilt, leased, title_range, need) {
                    Refit::Lease => {
                        match leased {
                            Some(true) => {
                                REFIT[R_LEASE_UPDATES].fetch_add(1, Ordering::Relaxed);
                            }
                            Some(false) => {
                                REFIT[R_LEASE_REBUILDS].fetch_add(1, Ordering::Relaxed);
                            }
                            None => lease_said(dest, &job, title_range.unwrap_or(0)),
                        }
                        // Built in full into a range of the layer's own, with the layer's
                        // scratch (`record_jobs`: `job.block` None takes or reuses a [`Lease`]).
                        job.leased = true;
                        job.block = None;
                        job.span = None;
                        job.range = 0;
                        job.scratch = None;
                        job.placed_bytes = full;
                        jobs.push(job);
                        continue;
                    }
                    Refit::Keep => {
                        REFIT[R_KEPT].fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    Refit::Title => {}
                }
            } else if rt_update_revalidate() {
                // Revalidated reservation: an earlier job of this call at the same
                // destination supersedes the map snapshot, and only a source that takes
                // this update (level, updatable, build flags and geometry signature, at
                // this address) reserves its standing bytes; anything else reserves a
                // full build (record_jobs makes the same decision again under the map).
                let plan = job.reservation(&jobs, || {
                    map_read().as_ref().and_then(|m| m.get(&dest)).map(BuildSource::from)
                });
                (need, what) = (plan.bytes, match (plan.updating(), update) {
                    (true, _) => "an update",
                    (_, true) => "an incompatible update, a full build",
                    _ => "a build",
                });
            } else {
                // The old rule (`LARP_RT_REFIT_LEASE` off, or not an update): a structure that
                // takes updates at the destination needs its standing bytes; anything else a
                // full build's.
                let standing = (update)
                    .then(|| map_read().as_ref().and_then(|m| m.get(&dest)).filter(|s| s.top == job.top && s.updatable).map(|s| s.size))
                    .flatten();
                (need, what) = match standing {
                    Some(size) => (size, "an update"),
                    None if update => (full, "an update with no structure, a full build"),
                    None => (full, "a build"),
                };
            }
            let kept = (!routed && !update)
                .then(|| opt::kept_place(dest, need))
                .flatten();
            let Some((block, span)) = kept.or_else(|| placed(dest, need, what)) else {
                if routed {
                    REFIT[R_ENDED].fetch_add(1, Ordering::Relaxed);
                }
                if !job.posts.is_empty() {
                    invalidate_post_slots(&job.posts);
                }
                if rt_update_revalidate() {
                    refuse_build(&mut jobs, dest, clear_destination);
                }
                continue;
            };
            let keep = routed;
            let scratch = match title_scratch(dest, scratches[i as usize], &scratches, keep) {
                Some(scratch) => Some(scratch),
                // (the layer's scratch, `record_jobs`)
                None if keep => {
                    REFIT[R_LAYER_SCRATCH].fetch_add(1, Ordering::Relaxed);
                    None
                }
                None => {
                    if rt_update_revalidate() {
                        refuse_build(&mut jobs, dest, clear_destination);
                    }
                    continue;
                }
            };
            job.range = block.range;
            job.block = Some(block);
            job.span = span.map(|s| (s, need));
            job.placed_bytes = need;
            job.scratch = scratch;
            jobs.push(job);
        } else if rt_update_revalidate() {
            refuse_build(&mut jobs, dest, clear_destination);
        }
    }
    record(list, jobs, false);
}

/// The scratch the title gave the build of the structure at `dest`: its address `at` in the
/// title's scratch buffer (`rt_BuildBvhBatch_dup` hands each build of a batch the next range
/// of it, on 256 bytes, of the size its prebuild returned, the host's), as the host address
/// of the buffer's copy, and the bytes to the next build's range in the same call (`all`, the
/// call's scratch addresses) or to the buffer's end. The title's buffer is memory the card
/// owns (`gbuf_new_rw_transient`: the alias pool or the write-combined heap), whose copy is a
/// buffer in the card's memory with unordered access that nothing copies in or out
/// (`crate::shadow`, `owned_copy`), kept by the list it is used on; between batches that
/// reuse the buffer the title puts an unordered access barrier, as on the console. Refused,
/// counted (the record at `dest` ends), when the description names no scratch, the address
/// is in no memory the card owns, or its host address is not on 256 bytes.
/// `keep` (`LARP_RT_REFIT_LEASE`): the record at `dest` is not ended (the caller gives the build
/// the layer's scratch).
fn title_scratch(dest: u64, at: u64, all: &[u64], keep: bool) -> Option<(u64, u64)> {
    let refuse = |why: usize| {
        C[why].fetch_add(1, Ordering::Relaxed);
        if !keep && !rt_update_revalidate() {
            map().as_mut().and_then(|m| gone(m, dest));
        }
        None
    };
    if at == 0 {
        return refuse(C_SCRATCH_NONE);
    }
    let Some(copy) = crate::shadow::find(at, 1).filter(|c| c.owned()) else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                "host ray tracing: a build's scratch is not in memory the card owns; refused"
            );
        });
        return refuse(C_SCRATCH_NOT_OWNED);
    };
    let left = copy.left(at);
    let range = all.iter().filter(|&&s| s > at).min().map_or(left, |&next| (next - at).min(left));
    let gpu = copy.gpu(at);
    // D3D12 wants a build's scratch on 256 bytes; the title's are (its cursor steps by 256 from
    // its buffer's start), so the host's are when the copy begins where the title's buffer does.
    if !gpu.is_multiple_of(256) {
        return refuse(C_SCRATCH_UNALIGNED);
    }
    COPIES.with(|c| c.borrow_mut().push((copy, at, range)));
    Some((gpu, range))
}

/// The compacted-size asks of the 80-byte build description at `d`: its post-build
/// descriptions (count at +0x30, pointer at +0x38; each D3D12's 16 bytes, the destination
/// then the info type). Asks of another type are counted and not answered (the first of each
/// type said once).
fn post_asks(d: u64) -> Vec<u64> {
    let (Some(n), Some(at)) = (read::<u32>(d + 0x30), read::<u64>(d + 0x38)) else { return Vec::new() };
    let mut asks = Vec::new();
    for p in 0..u64::from(n.min(16)) {
        let (Some(dest), Some(kind)) = (read::<u64>(at + p * 16), read::<u32>(at + p * 16 + 8)) else { continue };
        if dest == 0 {
            continue;
        }
        if kind == D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE.0 as u32 {
            C[C_POST_ASKED].fetch_add(1, Ordering::Relaxed);
            asks.push(dest);
            continue;
        }
        C[C_POST_OTHER_TYPE].fetch_add(1, Ordering::Relaxed);
        static SAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&kind) {
            said.push(kind);
            tracing::warn!(
                kind,
                dest = format_args!("{dest:#x}"),
                "host ray tracing: the title asks for post-build information of a type other \
                 than the compacted size; not answered"
            );
        }
    }
    asks
}

type PendingCompact<L> = (u64, Weak<L>, u64);
type ReadyCompact<L> = (u64, Arc<L>, u64, u64);
type CompactCopy<L> = (u64, Arc<L>, u64, Arc<L>);

static PENDING_COMPACT: Mutex<VecDeque<PendingCompact<Lease>>> = Mutex::new(VecDeque::new());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompactEligibility {
    Ready(u64, u64),
    Waiting,
    Discard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompactCommitOutcome {
    Swapped,
    RequeueProvisional,
    SkippedStale,
}

fn requeue_pending_front<L>(queue: &Mutex<VecDeque<PendingCompact<L>>>, mut entries: VecDeque<PendingCompact<L>>) {
    if entries.is_empty() {
        return;
    }
    let mut pending = queue.lock().unwrap_or_else(|e| e.into_inner());
    entries.append(&mut pending);
    *pending = entries;
}

fn requeue_pending_back<L>(
    queue: &Mutex<VecDeque<PendingCompact<L>>>,
    entries: impl IntoIterator<Item = PendingCompact<L>>,
) {
    let mut pending = queue.lock().unwrap_or_else(|e| e.into_inner());
    pending.extend(entries);
}

fn partition_pending_compactions<L>(
    pending: &mut VecDeque<PendingCompact<L>>,
    source_size: impl Fn(&L) -> u64,
    mut classify: impl FnMut(u64, &Arc<L>, u64) -> CompactEligibility,
) -> (Vec<ReadyCompact<L>>, VecDeque<PendingCompact<L>>) {
    let mut out = Vec::new();
    let mut bytes = 0u64;
    let mut kept = VecDeque::with_capacity(pending.len());
    let mut seen: std::collections::HashSet<_> = std::collections::HashSet::with_capacity(pending.len());
    while let Some((at, weak, generation)) = pending.pop_front() {
        let Some(old_lease) = weak.upgrade() else {
            continue;
        };
        if !seen.insert((at, Arc::as_ptr(&old_lease) as usize, generation)) {
            continue;
        }
        match classify(at, &old_lease, generation) {
            CompactEligibility::Ready(expected_record_id, compact_len) => {
                let size = source_size(&old_lease);
                if size > COMPACT_STATIC_MAX_BYTES {
                    continue;
                }
                if out.len() < COMPACT_STATIC_MAX_COUNT && size <= COMPACT_STATIC_MAX_BYTES - bytes {
                    bytes += size;
                    out.push((at, old_lease, expected_record_id, compact_len));
                } else {
                    kept.push_back((at, weak, generation));
                }
            }
            CompactEligibility::Waiting => kept.push_back((at, weak, generation)),
            CompactEligibility::Discard => {}
        }
    }
    (out, kept)
}

fn take_ready_compactions<L>(
    queue: &Mutex<VecDeque<PendingCompact<L>>>,
    mut inspect: impl FnMut(
        &mut VecDeque<PendingCompact<L>>,
    ) -> Option<(Vec<ReadyCompact<L>>, VecDeque<PendingCompact<L>>)>,
) -> Vec<ReadyCompact<L>> {
    let mut pending = std::mem::take(&mut *queue.lock().unwrap_or_else(|e| e.into_inner()));
    if pending.is_empty() {
        return Vec::new();
    }
    match inspect(&mut pending) {
        Some((ready, kept)) => {
            requeue_pending_front(queue, kept);
            ready
        }
        None => {
            requeue_pending_front(queue, pending);
            Vec::new()
        }
    }
}

fn allocate_compact_copies<L>(
    ready: Vec<ReadyCompact<L>>,
    queue: &Mutex<VecDeque<PendingCompact<L>>>,
    mut alloc: impl FnMut(u64) -> Option<L>,
) -> Vec<CompactCopy<L>> {
    let mut copies = Vec::with_capacity(ready.len());
    let mut requeue = VecDeque::new();
    let mut iter = ready.into_iter();
    while let Some((at, old_lease, expected_record_id, compact_len)) = iter.next() {
        let Some(new_lease) = alloc(compact_len) else {
            requeue.push_back((at, Arc::downgrade(&old_lease), expected_record_id));
            for (rem_at, rem_old, rem_generation, _) in iter {
                requeue.push_back((rem_at, Arc::downgrade(&rem_old), rem_generation));
            }
            break;
        };
        copies.push((at, old_lease, expected_record_id, Arc::new(new_lease)));
    }
    if !requeue.is_empty() {
        requeue_pending_back(queue, requeue);
    }
    copies
}

struct CompactPending<L: Send + Sync + 'static> {
    entries: Vec<CompactCopy<L>>,
    requeue_on_cancel: fn(Vec<PendingCompact<L>>),
    on_unmark_compacting: fn(&L),
}

impl<L: Send + Sync + 'static> CompactPending<L> {
    fn new(
        entries: Vec<CompactCopy<L>>,
        requeue_on_cancel: fn(Vec<PendingCompact<L>>),
        on_unmark_compacting: fn(&L),
    ) -> Self {
        Self { entries, requeue_on_cancel, on_unmark_compacting }
    }

    fn take_for_submit(mut self) -> Vec<CompactCopy<L>> {
        std::mem::take(&mut self.entries)
    }
}

impl<L: Send + Sync + 'static> Drop for CompactPending<L> {
    fn drop(&mut self) {
        let mut requeue = Vec::with_capacity(self.entries.len());
        for (at, old_lease, expected_record_id, new_lease) in self.entries.drain(..) {
            (self.on_unmark_compacting)(&old_lease);
            requeue.push((at, Arc::downgrade(&old_lease), expected_record_id));
            drop(new_lease);
            drop(old_lease);
        }
        if !requeue.is_empty() {
            (self.requeue_on_cancel)(requeue);
        }
    }
}

fn requeue_own_compactions(entries: Vec<PendingCompact<Lease>>) {
    if !entries.is_empty() {
        requeue_pending_back(&PENDING_COMPACT, entries);
    }
}

fn unmark_lease_compacting(lease: &Lease) {
    lease.compacting.fetch_sub(1, Ordering::AcqRel);
}

fn apply_compact_entries<L>(
    entries: Vec<CompactCopy<L>>,
    mut try_swap: impl FnMut(u64, &Arc<L>, u64, Arc<L>) -> (CompactCommitOutcome, Option<Arc<L>>),
    mut on_any_swapped: impl FnMut(usize),
    mut requeue_provisional: impl FnMut(Vec<PendingCompact<L>>),
    mut release_leases: impl FnMut(Vec<Arc<L>>),
) -> usize {
    let mut replaced: Vec<Arc<L>> = Vec::with_capacity(entries.len() * 2);
    let mut provisional: Vec<PendingCompact<L>> = Vec::new();
    let mut swapped = 0usize;
    for (at, old_lease, expected_record_id, new_lease) in entries {
        let (outcome, unused_or_prev) = try_swap(at, &old_lease, expected_record_id, new_lease);
        if let Some(lease) = unused_or_prev {
            replaced.push(lease);
        }
        match outcome {
            CompactCommitOutcome::Swapped => swapped += 1,
            CompactCommitOutcome::RequeueProvisional => {
                provisional.push((at, Arc::downgrade(&old_lease), expected_record_id));
            }
            CompactCommitOutcome::SkippedStale => {}
        }
        replaced.push(old_lease);
    }
    if swapped > 0 {
        on_any_swapped(swapped);
    }
    if !provisional.is_empty() {
        requeue_provisional(provisional);
    }
    release_leases(replaced);
    swapped
}

struct SubmittedCompaction {
    sources: Vec<Arc<Lease>>,
    _kept: Vec<Arc<Lease>>,
}

impl Drop for SubmittedCompaction {
    fn drop(&mut self) {
        for source in &self.sources {
            unmark_lease_compacting(source);
        }
    }
}

fn static_compactable(top: bool, updatable: bool, compactable: bool) -> bool {
    !top && !updatable && compactable
}

fn owns_compact_source(s: &Structure, lease: &Arc<Lease>, generation: u64) -> bool {
    static_compactable(s.top, s.updatable, s.compactable)
        && s.record_id == generation
        && s.lease.as_ref().is_some_and(|current| Arc::ptr_eq(current, lease))
}

fn can_reuse_owned_compact_source(s: &Structure) -> bool {
    !s.own_compact_tracked
        || s.top
        || s.updatable
        || !s.compactable
        || !own_compaction()
        || s.compacted.as_ref().is_none_or(|(post, _)| {
            post.producer.get().copied().is_some_and(crate::host::QueueFence::is_complete)
        })
}

fn classify_owned_compaction(
    generation: u64,
    current_generation: u64,
    producer: Option<crate::host::QueueFence>,
    completed: impl FnOnce(crate::host::QueueFence) -> bool,
    source_size: u64,
    read_size: impl FnOnce() -> u64,
) -> CompactEligibility {
    if generation != current_generation {
        return CompactEligibility::Discard;
    }
    if !producer.is_some_and(completed) {
        return CompactEligibility::Waiting;
    }
    let raw = read_size();
    let Some(size) = raw.checked_next_multiple_of(256) else { return CompactEligibility::Discard };
    let saving = source_size.saturating_sub(size);
    if size != 0 && saving >= 1024 && saving >= source_size.div_ceil(10) {
        CompactEligibility::Ready(generation, size)
    } else {
        CompactEligibility::Discard
    }
}

fn commit_static_compactions(entries: Vec<CompactCopy<Lease>>) {
    let sources = entries.iter().map(|(_, source, _, _)| source.clone()).collect();
    let mut deferred_requeue: Vec<PendingCompact<Lease>> = Vec::new();
    let mut kept: Vec<_> = entries.iter().map(|(_, _, _, dest)| dest.clone()).collect();
    {
        let mut m = map();
        let _ = apply_compact_entries(
            entries,
            |at, old_lease, expected_record_id, new_lease| {
                let Some(m) = m.as_mut() else {
                    return (CompactCommitOutcome::SkippedStale, Some(new_lease));
                };
                let Some(s) = m.get_mut(&at) else {
                    return (CompactCommitOutcome::SkippedStale, Some(new_lease));
                };
                if owns_compact_source(s, old_lease, expected_record_id)
                    && s.submitted.load(Ordering::Acquire)
                {
                    if !old_lease.can_land() {
                        // A title copy pinned this source since we claimed it; preserve the snapshot.
                        return (CompactCommitOutcome::RequeueProvisional, Some(new_lease));
                    }
                    C[C_COMPACTED].fetch_add(1, Ordering::Relaxed);
                    C[C_COMPACTED_FROM].fetch_add(s.size, Ordering::Relaxed);
                    C[C_COMPACTED_TO].fetch_add(new_lease.len, Ordering::Relaxed);
                    s.resource = new_lease.resource.clone();
                    s.gpu = new_lease.gpu;
                    s.size = new_lease.len;
                    let prev = s.lease.replace(new_lease);
                    s.compactable = false;
                    s.compacted = None;
                    s.updated = None;
                    (CompactCommitOutcome::Swapped, prev)
                } else if !s.top && !s.submitted.load(Ordering::Acquire) {
                    (CompactCommitOutcome::RequeueProvisional, Some(new_lease))
                } else {
                    (CompactCommitOutcome::SkippedStale, Some(new_lease))
                }
            },
            |_| {
                BOTTOMS.fetch_add(1, Ordering::Release);
            },
            |provisional| {
                deferred_requeue = provisional;
            },
            |leases| kept.extend(leases),
        );
    }
    if !deferred_requeue.is_empty() {
        requeue_pending_back(&PENDING_COMPACT, deferred_requeue);
    }
    crate::host::retire(SubmittedCompaction { sources, _kept: kept });
}

/// Planned static BLAS compaction copies ready to record on an open DIRECT list.
/// Ported from LMB v0.8.1 (`LARP_RT_OWN_COMPACTION`).
pub(crate) struct StaticCompactions {
    pending: CompactPending<Lease>,
}

#[inline(never)]
pub(crate) fn plan_static_compactions() -> Option<StaticCompactions> {
    if !own_compaction() || !crate::host::started().is_multiple_of(COMPACT_STATIC_EVERY) {
        return None;
    }
    plan_ready_static_compactions(crate::host::finished())
}

fn plan_ready_static_compactions(finished: u64) -> Option<StaticCompactions> {
    let ready = take_ready_compactions(&PENDING_COMPACT, |pending| {
        let map = map_read();
        let m = map.as_ref()?;
        Some(partition_pending_compactions(pending, |lease| lease.len, |at, old_lease, generation| {
            let Some(s) = m.get(&at) else {
                return CompactEligibility::Discard;
            };
            if !s.submitted.load(Ordering::Acquire) && s.record_id != generation {
                return CompactEligibility::Waiting;
            }
            if !owns_compact_source(s, old_lease, generation) {
                return CompactEligibility::Discard;
            }
            if !s.submitted.load(Ordering::Acquire) || !old_lease.can_compact() {
                return CompactEligibility::Waiting;
            }
            let Some(slot) = &s.compacted else {
                return CompactEligibility::Discard;
            };
            let seen = slot.0.compact_seen_at.load(Ordering::Acquire);
            if seen == 0 || finished < seen {
                return CompactEligibility::Waiting;
            }
            classify_owned_compaction(
                generation,
                s.record_id,
                slot.0.producer.get().copied(),
                crate::host::QueueFence::is_complete,
                s.size.min(old_lease.len),
                || Structure::qword(slot),
            )
        }))
    });
    let mut copies = allocate_compact_copies(ready, &PENDING_COMPACT, Lease::take);
    let rejected = {
        let m = map();
        let (reserved, rejected): (Vec<_>, Vec<_>) = copies.into_iter().partition(|(at, old, generation, _)| {
            m.as_ref().and_then(|m| m.get(at)).is_some_and(|s| {
                owns_compact_source(s, old, *generation)
                    && s.submitted.load(Ordering::Acquire)
                    && old.can_land()
                    && old.compacting.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire).is_ok()
            })
        });
        copies = reserved;
        rejected
    };
    requeue_own_compactions(
        rejected.into_iter().map(|(at, old, generation, _)| (at, Arc::downgrade(&old), generation)).collect(),
    );
    (!copies.is_empty()).then(|| StaticCompactions {
        pending: CompactPending::new(copies, requeue_own_compactions, unmark_lease_compacting),
    })
}

impl StaticCompactions {
    pub(crate) fn record(&self, list: &ID3D12GraphicsCommandList) -> windows::core::Result<()> {
        let l4 = list.cast::<ID3D12GraphicsCommandList4>()?;
        let copies = &self.pending.entries;
        let mut seen = crate::host::FastSet::default();
        let pre: Vec<_> = copies
            .iter()
            .flat_map(|(_, old, _, new)| [&old.resource, &new.resource])
            .filter(|res| seen.insert(res.as_raw() as usize))
            .map(uav_barrier_for)
            .collect();
        // SAFETY: caller supplies an open DIRECT list; plan holds every source and destination.
        unsafe {
            l4.ResourceBarrier(&pre);
            for (_, old, _, new) in copies {
                l4.CopyRaytracingAccelerationStructure(
                    new.gpu,
                    old.gpu,
                    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT,
                );
            }
        }
        seen.clear();
        let post: Vec<_> = copies
            .iter()
            .map(|(_, _, _, new)| &new.resource)
            .filter(|res| seen.insert(res.as_raw() as usize))
            .map(uav_barrier_for)
            .collect();
        // SAFETY: destination resources are held by the plan.
        unsafe { l4.ResourceBarrier(&post) };
        Ok(())
    }

    pub(crate) fn commit_and_retire(self) {
        commit_static_compactions(self.pending.take_for_submit());
    }
}

/// In place of the DLL's `RehydrateRaytracingAccelerationStructureBatched2X(list, count, descs,
/// cpu)`: full builds from the descriptions' inputs. Diagnostics builds also count the opaque
/// bits of the dehydrated leaves against the geometries' flags ([`leaf_flags`]).
pub(crate) fn rehydrated(list: usize, count: u32, descs: *const u8, cpu: *const u64) {
    let Some(ready) = ready() else { return };
    C[C_CALL_REHYDRATES].fetch_add(1, Ordering::Relaxed);
    #[cfg(not(feature = "diagnostics"))]
    let _ = cpu;
    let mut jobs = Vec::new();
    // (the description's index, its address, its destination)
    let dests: Vec<(u64, u64, u64)> = (0..u64::from(count.min(4096)))
        .filter_map(|i| {
            let d = descs as u64 + i * 48;
            read::<u64>(d).filter(|&a| a != 0).map(|dest| (i, d, dest))
        })
        .collect();
    // A rehydrate where a structure stands: the title rehydrates a blob again while its
    // resource is loaded (or names one where its memory was not seen taken back).
    let over = map_read().as_ref().map_or(0, |m| dests.iter().filter(|e| m.contains_key(&e.2)).count());
    C[C_REHYDRATE_OVER].fetch_add(over as u64, Ordering::Relaxed);
    let auto_compact = own_compaction();
    for (i, d, dest) in dests {
        #[cfg(not(feature = "diagnostics"))]
        let _ = i;
        if let Some(mut job) = job(dest, d + 8) {
            if job.refused {
                continue;
            }
            job.flags &= !0x20;
            if auto_compact && !job.top && job.flags & 0x1 == 0 {
                job.own_compaction = job.flags & ALLOW_COMPACTION == 0;
                job.flags |= ALLOW_COMPACTION;
            }
            size_job(ready, &mut job);
            #[cfg(feature = "diagnostics")]
            leaf_flags(&job, d, cpu as u64, i);
            jobs.push(job);
        } else if rt_update_revalidate() {
            refuse_build(&mut jobs, dest, clear_destination);
        }
    }
    record(list, jobs, true);
}

/// In place of the DLL's `CopyRaytracingAccelerationStructure(list, dest, source, mode)`: a
/// copy in the compacting mode (D3D12's, 1) of a source built with `ALLOW_COMPACTION` whose
/// compacted size the card has written compacts the host structure to that size; any other
/// copy is a clone, counted by why. The copy is made at its destination, in its block, when
/// its size fits the range the title gave it ([`placed`]).
pub(crate) fn copied(list: usize, dest: u64, source: u64, mode: u32) {
    let Some(ready) = ready() else { return };
    const COMPACT: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT.0 as u32;
    C[C_CALL_COPIES].fetch_add(1, Ordering::Relaxed);
    if mode != COMPACT && mode != D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE.0 as u32 {
        C[C_COPY_OTHER_MODE].fetch_add(1, Ordering::Relaxed);
        static SAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&mode) {
            said.push(mode);
            tracing::warn!(
                mode,
                "host ray tracing: a structure copy of a mode other than clone and compact; made as a clone"
            );
        }
    }
    // The compacted size when this copy compacts, read once (the card writes it), and the
    // bytes the copy needs: the map is not held over the title's arena entries ([`placed`]).
    let sized = map_read().as_ref().and_then(|m| m.get(&source)).map(|from| {
        let compact = (mode == COMPACT)
            .then(|| {
                if !from.compactable {
                    C[C_COMPACT_UNFLAGGED].fetch_add(1, Ordering::Relaxed);
                    return None;
                }
                let n = from.compacted_size();
                if n.is_none() {
                    C[C_COMPACT_UNREAD].fetch_add(1, Ordering::Relaxed);
                }
                n
            })
            .flatten();
        (compact, compact.unwrap_or(from.size))
    });
    let Some((compact, size)) = sized else {
        C[C_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
        map().as_mut().and_then(|m| gone(m, dest));
        return;
    };
    // At the destination, in its block, when it fits the range the title gave it.
    let Some((placement, span)) = placed(dest, size, if compact.is_some() { "a compaction copy" } else { "a copy" }) else {
        clear_destination(dest);
        return;
    };
    let block = placement.resource;
    let done = crate::list::with_recording(list as crate::object::This, |l, state| {
        let mut m = map();
        let m = m.get_or_insert_with(BTreeMap::new);
        let Some(from) = m.get(&source) else {
            C[C_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
            gone(m, dest);
            return;
        };
        let (from_gpu, top, holds) = (from.gpu, from.top, from.holds.clone());
        let (build_flags, geom_sig) = (from.build_flags, from.geom_sig);
        // A compacted structure takes updates as its source did (D3D12 keeps in it what an
        // update needs while ALLOW_UPDATE is set, and an update's output needs its input's
        // bytes: the title updates it in place, in the range of the compacted size) and is not
        // compacted again; a clone keeps the source's flags and compacted size.
        let (updatable, compactable, compacted, updated) = match compact {
            Some(_) => (from.updatable, false, None, None),
            None => (from.updatable, from.compactable, from.compacted.clone(), from.updated.clone()),
        };
        if let Some(n) = compact {
            C[C_COMPACTED].fetch_add(1, Ordering::Relaxed);
            C[C_COMPACTED_FROM].fetch_add(from.size, Ordering::Relaxed);
            C[C_COMPACTED_TO].fetch_add(n, Ordering::Relaxed);
        }
        // Pin the source lease before reading `from.resource`/GPU address or
        // recording the copy so `compacting` cannot race against an unpinned reader.
        let from_pin = from.lease.clone().map(ReaderPin::new);
        let from_resource = from.resource.clone();
        let from_span = from.span.clone();
        let (from_range, ranges) = (from.range.clone(), from.ranges.clone());
        let Ok(l4) = l.list.cast::<ID3D12GraphicsCommandList4>() else {
            gone(m, dest);
            return;
        };
        let (resource, gpu) = (block, dest);
        // The copy's positions: the destination's own range again where it holds them, else a
        // new one.
        let fits = |s: &Structure| s.range.as_ref().zip(from_range.as_ref()).is_some_and(|(d, f)| d.len >= f.len);
        let range = from_range.as_ref().and_then(|f| {
            let own = m.get(&dest).filter(|s| s.top == top && fits(s)).and_then(|s| s.range.clone());
            own.or_else(|| allocate(f.len, f.triangles, f.array))
        });
        if top && from_range.is_some() && range.is_none() {
            // No room for the instance array: no host structure.
            gone(m, dest);
            return;
        }
        let how = if compact.is_some() {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT
        } else {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE
        };
        let copy_positions = from_range.is_some() && range.is_some();
        let (pre_targets, pre_len) =
            pre_copy_uav_targets(&from_resource, &resource, copy_positions.then_some(&ready.copies._pool));
        let pre_barriers = pre_targets.map(uav_barrier_for);
        // SAFETY: an open list; both structures (and the process-lifetime positions pool)
        // live while the list holds them.
        unsafe {
            l4.ResourceBarrier(&pre_barriers[..pre_len]);
            l4.CopyRaytracingAccelerationStructure(gpu, from_gpu, how);
        }
        if let (Some(f), Some(r)) = (&from_range, &range) {
            let copies = &ready.copies;
            copies.copy.bind(l);
            let quads = (f.len / 16) as u32;
            let groups = quads.div_ceil(64).clamp(1, MOST_GROUPS);
            // SAFETY: an open list; the pool lives as long as the process, both ranges while
            // the list holds them.
            unsafe {
                let constants = [f.at as u32, r.at as u32, quads, groups * 64];
                l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                l.list.SetComputeRootUnorderedAccessView(1, copies.gpu);
                l.list.Dispatch(groups, 1, 1);
            }
            l.hold(Box::new([f.clone(), r.clone()]));
            state.host_compute_lost();
            POS[X_COPIED].fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: an open list; targeted UAV barriers on the written AS (and positions pool if copied).
        unsafe {
            if copy_positions {
                l4.ResourceBarrier(&[uav_barrier_for(&resource), uav_barrier_for(&ready.copies._pool)]);
            } else {
                l4.ResourceBarrier(&[uav_barrier_for(&resource)]);
            }
        }
        if let Some(pin) = from_pin {
            l.hold(Box::new(pin));
        }
        l.keep(&from_resource);
        l.keep(&resource);
        keep_span(l, &from_span);
        keep_span(l, &span);
        put(
            m,
            dest,
            Structure {
                resource,
                gpu,
                size,
                lease: None,
                refit_lease: false,
                span,
                top,
                updatable,
                build_flags,
                geom_sig,
                holds,
                range,
                ranges,
                compactable,
                compacted,
                updated,
                record_id: next_record_id(),
                own_compact_tracked: false,
                submitted: AtomicBool::new(true),
            },
        );
        C[C_COPIES].fetch_add(1, Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        if top {
            with(&TOPS, |m| {
                if let Some(d) = m.get(&source).cloned() {
                    m.insert(dest, d);
                }
            });
        } else {
            with(&MADE, |m| {
                let geometries = m.get(&source).map(|f| f.geometries.clone()).unwrap_or_default();
                m.insert(dest, Made { how: format!("copied from {source:#x}"), geometries });
            });
        }
    });
    if done.is_none() {
        C[C_NO_LIST].fetch_add(1, Ordering::Relaxed);
    }
}

/// The host form of the D3D12 inputs at `inputs` (type, flags, count, layout, pointer) for a
/// structure at `dest`; `None` (the structure loses any host structure it had) when refused.
fn job(dest: u64, inputs: u64) -> Option<Job> {
    let Header { top, flags, count, descs: at } = match header(inputs) {
        Ok(h) => h,
        Err(r) => {
            r.count();
            if !rt_update_revalidate() {
                map().as_mut().and_then(|m| gone(m, dest));
            }
            return None;
        }
    };
    // `LARP_RT_REFIT_LEASE`: an update refused for its inputs leaves the structure standing
    // there as it was (one frame's refit missed), not ended.
    let keep = refit_lease() && !top && flags & 0x20 != 0;
    let refuse = |r: Refusal| -> Option<Job> {
        r.count();
        if !keep {
            if !rt_update_revalidate() {
                map().as_mut().and_then(|m| gone(m, dest));
            }
            return None;
        }
        let standing = map_read().as_ref().is_some_and(|m| m.contains_key(&dest));
        REFIT[if standing { R_KEPT } else { R_REFUSED_LEFT }].fetch_add(1, Ordering::Relaxed);
        // A kept refusal is handed back as a marker the caller drops (it clears
        // nothing); an unkept one is None, for the caller to refuse in batch order.
        Some(Job::refusal(dest))
    };
    let mut job = Job {
        dest,
        top,
        flags,
        count,
        geometries: Vec::new(),
        decodes: Vec::new(),
        positions: Vec::new(),
        transforms: Vec::new(),
        instances: None,
        array: None,
        info: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default(),
        block: None,
        geom_sig: 0,
        placed_bytes: 0,
        span: None,
        range: 0,
        scratch: None,
        posts: Vec::new(),
        leased: false,
        own_compaction: false,
        refused: false,
        refusal_cleared: false,
        #[cfg(feature = "diagnostics")]
        described: Vec::new(),
        #[cfg(feature = "diagnostics")]
        sources: Vec::new(),
    };
    if count == 0 {
        return Some(job);
    }
    if top {
        // 64-byte instance descriptions in title memory.
        let len = u64::from(count) * 64;
        let Some(copy) = crate::shadow::find(at, len).filter(|c| c.left(at) >= len) else {
            return refuse(Refusal::NoCopy);
        };
        let gpu = copy.gpu(at);
        if gpu % 4 != 0 {
            return refuse(Refusal::Alignment);
        }
        job.instances = Some((gpu, (gpu & 15) as u32));
        #[cfg(feature = "diagnostics")]
        {
            let mut d = vec![[0u32; 16]; count.min(1 << 16) as usize];
            // SAFETY: plain data of that many bytes.
            let bytes = unsafe { std::slice::from_raw_parts_mut(d.as_mut_ptr().cast::<u8>(), d.len() * 64) };
            // Title memory holds the descriptions as the CPU wrote them, which is
            // what the build reads, also when the ring member is a buffer the GPU
            // owns (its shader writes come after the build): not a stale read.
            if crate::host::read_title(at as *const u8, bytes) {
                job.described = d;
            }
        }
        COPIES.with(|c| c.borrow_mut().push((copy, at, len)));
        return Some(job);
    }
    let mut copies = Vec::new();
    for i in 0..u64::from(count.min(MOST_GEOMETRIES)) {
        match geometry(at + i * 56, &mut copies) {
            Ok((g, decode, positions, transform, seen)) => {
                if let Some((source, triangles, swap, ib_bytes)) = decode {
                    job.decodes.push((job.geometries.len(), source, triangles, swap, ib_bytes));
                }
                if let Some((source, stride)) = positions {
                    // SAFETY: triangle descriptions (`geometry` makes only those).
                    let vertices = unsafe { g.Anonymous.Triangles.VertexCount };
                    job.positions.push((job.geometries.len(), source, vertices, stride));
                }
                if let Some((at, bytes)) = transform {
                    job.transforms.push((job.geometries.len(), at, bytes));
                }
                job.geometries.push(g);
                #[cfg(feature = "diagnostics")]
                job.sources.push(seen);
                #[cfg(not(feature = "diagnostics"))]
                let () = seen;
            }
            Err(r) => return refuse(r),
        }
    }
    COPIES.with(|c| c.borrow_mut().extend(copies));
    Some(job)
}

/// The host's sizes of `job` built in full (an update's scratch beside them), into
/// [`Job::info`]: the prebuild of the inputs the build will take, with the addresses the
/// build sets later (transforms, decoded indices and positions, the instances) present.
fn size_job(ready: &Ready, job: &mut Job) {
    let stand_in = ready.empty_gpu;
    let mut geometries = job.geometries.clone();
    for g in job.transforms.iter().map(|t| t.0) {
        geometries[g].Anonymous.Triangles.Transform3x4 = stand_in;
    }
    for g in job.decodes.iter().map(|d| d.0) {
        geometries[g].Anonymous.Triangles.IndexBuffer = stand_in;
    }
    for g in job.positions.iter().map(|p| p.0) {
        geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = stand_in;
    }
    let instances = if job.top && job.count > 0 { stand_in } else { 0 };
    job.geom_sig = geom_signature(job.top, job.count, &job.geometries);
    let inputs = host_inputs(job.top, job.flags & !0x20, job.count, &geometries, instances);
    if !opt::prebuild_known(&inputs, &geometries, &mut job.info) {
        // SAFETY: inputs whose descriptions live through the call; D3D12 reads no address.
        unsafe { ready.device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut job.info) };
        opt::prebuild_asked(&job.info);
    }
    if !job.top {
        crate::posfetch::note_prebuild(&ready.device, &inputs, &job.info);
    }
}

thread_local! {
    /// Host copies the jobs being made read, with the title range: brought up to date on the
    /// list the jobs are recorded on.
    static COPIES: std::cell::RefCell<Vec<(Arc<crate::shadow::Shadow>, u64, u64)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The component bytes of a vertex format the host builds from (tier 1.1), `None` for
/// others.
fn component(format: u32) -> Option<u64> {
    match format {
        6 | 16 | 24 => Some(4),
        10 | 34 | 13 | 37 | 11 | 35 => Some(2),
        28 | 31 | 49 | 51 => Some(1),
        _ => None,
    }
}

/// The bytes of one vertex of a format [`component`] takes.
fn vertex_bytes(format: u32) -> u64 {
    match format {
        6 => 12,
        16 | 10 | 13 | 11 => 8,
        34 | 37 | 35 | 24 | 28 | 31 => 4,
        _ => 2,
    }
}

/// What [`geometry`] says of the title's side of a geometry: its [`Source`] in diagnostics
/// builds, nothing in others.
#[cfg(feature = "diagnostics")]
type Seen = Source;
#[cfg(not(feature = "diagnostics"))]
type Seen = ();

/// Geometries of one bottom level the host builds and sizes at most (the rest of a longer
/// list are not built).
const MOST_GEOMETRIES: u32 = 1 << 16;

/// The 24-byte D3D12 inputs at `at` (type, flags, count, layout, pointer) as the host takes
/// them: the level, the D3D12 build flags (the title's bits above them dropped), the count, the
/// title address of the instance or geometry descriptions. A layout other than an array is
/// refused (with descriptions to read).
struct Header {
    top: bool,
    flags: u32,
    count: u32,
    descs: u64,
}

fn header(at: u64) -> Result<Header, Refusal> {
    let _window = opt::window(at, 24);
    let (Some(kind), Some(flags), Some(count), Some(layout), Some(descs)) =
        (read::<u32>(at), read::<u32>(at + 4), read::<u32>(at + 8), read::<u32>(at + 12), read::<u64>(at + 16))
    else {
        return Err(Refusal::Unreadable);
    };
    if count > 0 && layout != 0 {
        return Err(Refusal::Layout);
    }
    Ok(Header { top: kind == 0, flags: flags & 0x3F, count, descs })
}

/// A geometry description as the host builds it, from its 56 bytes alone ([`describe`]), and
/// the title's side of it that the build reads buffers by.
struct Described {
    desc: D3D12_RAYTRACING_GEOMETRY_DESC,
    /// The title's index and vertex formats, the description's transform field (an address, or
    /// at a prebuild a marker: 0 none, else one), index and vertex counts, index and vertex
    /// buffers (title addresses), stride (the low 15 bits), corner swap (stride bit 15).
    index_format: u32,
    vertex_format: u32,
    transform: u64,
    indices: u32,
    vertices: u32,
    ib: u64,
    vb: u64,
    stride: u64,
    swap: bool,
}

/// The geometry description (56 bytes: type, flags, transform, index format, vertex format,
/// index count, vertex count, index buffer, vertex buffer, stride) at `g` in host form, reading
/// no buffer: what the build takes ([`geometry`] sets its addresses) and the prebuild sizes
/// ([`prebuild`]), so that the title is told the sizes of what the host builds. The host's
/// formats: format 16 (quantised positions) decoded to R32G32B32_FLOAT with a stride of 12,
/// the packed index format 53 decoded to R16_UINT, three indices a triangle (what the title
/// tells its prebuilds: 57 and that count). D3D12's prebuild may look at whether an address is
/// null and at nothing behind it: each address the build will have (a transform where the
/// field is not 0, an index buffer where there is an index format, a vertex buffer where there
/// are vertices) is `stand_in` here, the others 0.
fn describe(g: u64, stand_in: u64) -> Result<Described, Refusal> {
    let _window = opt::window(g, 56);
    let r = |at: u64| read::<u32>(at).ok_or(Refusal::Unreadable);
    let r64 = |at: u64| read::<u64>(at).ok_or(Refusal::Unreadable);
    if r(g)? != 0 {
        return Err(Refusal::Procedural);
    }
    let flags = r(g + 4)?;
    let transform = r64(g + 8)?;
    let (index_format, vertex_format) = (r(g + 16)?, r(g + 20)?);
    let (indices, vertices) = (r(g + 24)?, r(g + 28)?);
    let (ib, vb) = (r64(g + 32)?, r64(g + 40)?);
    let stride_word = r64(g + 48)?;
    // The console's stride is the low 15 bits; bit 15 swaps corners 0 and 2 of a packed
    // index buffer's triangles.
    let stride = stride_word & 0x7FFF;
    let swap = stride_word & 0x8000 != 0;
    let comp = component(vertex_format).ok_or(Refusal::VertexFormat)?;
    if vertices > 0 && stride % comp != 0 {
        return Err(Refusal::Alignment);
    }
    // What the build reads: the decoded positions of format 16, else the title's vertices.
    let (vertex_host, stride_host) =
        if vertex_format == 16 { (DXGI_FORMAT_R32G32B32_FLOAT, 12) } else { (DXGI_FORMAT(vertex_format as i32), stride) };
    let (index_host, count_host) = match index_format {
        0 => (DXGI_FORMAT_UNKNOWN, indices),
        57 | 42 => (DXGI_FORMAT(index_format as i32), indices),
        53 => (DXGI_FORMAT_R16_UINT, indices / 3 * 3),
        _ => return Err(Refusal::IndexFormat),
    };
    let present = |yes: bool| if yes { stand_in } else { 0 };
    let desc = D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        Flags: D3D12_RAYTRACING_GEOMETRY_FLAGS(flags as i32 & 3),
        Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
            Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                Transform3x4: present(transform != 0),
                IndexFormat: index_host,
                VertexFormat: vertex_host,
                IndexCount: count_host,
                VertexCount: vertices,
                IndexBuffer: present(index_format != 0),
                VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                    StartAddress: present(vertices > 0),
                    StrideInBytes: stride_host,
                },
            },
        },
    };
    Ok(Described { desc, index_format, vertex_format, transform, indices, vertices, ib, vb, stride, swap })
}

/// D3D12 inputs of a structure: `count` instances at `instances` for a top level, `geometries`
/// for a bottom level. The prebuild and the build make theirs here.
fn host_inputs(
    top: bool,
    flags: u32,
    count: u32,
    geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC],
    instances: u64,
) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: if top {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL
        } else {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL
        },
        // (bottom levels: ALLOW_DATA_ACCESS under position fetch; LARP_RT_FAST_TRACE; at the
        // prebuild and the build alike, so the sizes the title is told fit the build)
        Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS(
            (fast_trace_flags(fast_trace(), top, flags) | if top { 0 } else { crate::posfetch::blas_flag() })
                as i32,
        ),
        NumDescs: if top { count } else { geometries.len() as u32 },
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: if top {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: instances }
        } else {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: geometries.as_ptr() }
        },
    }
}

/// `LARP_RT_FAST_TRACE` (dev, off by default): 0 the title's flags; 1 `PREFER_FAST_TRACE` on
/// top levels and on bottom levels built without `ALLOW_UPDATE` (never refitted); 2 on every
/// build. Said once.
fn fast_trace() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode: u8 =
            std::env::var("LARP_RT_FAST_TRACE").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0).min(2);
        let what = [
            "off (the title's build flags)",
            "PREFER_FAST_TRACE on top levels and never-refitted bottom levels",
            "PREFER_FAST_TRACE on every build",
        ];
        tracing::info!(mode, "host ray tracing: LARP_RT_FAST_TRACE {}", what[mode as usize]);
        mode
    })
}

/// `flags` (the title's) under [`fast_trace`] `mode`: `PREFER_FAST_TRACE` in place of
/// `PREFER_FAST_BUILD` (the two exclude each other); `ALLOW_UPDATE`, `ALLOW_COMPACTION`,
/// `MINIMIZE_MEMORY` and `PERFORM_UPDATE` as asked. Takes only the level and `ALLOW_UPDATE`,
/// which a structure's whole build and its updates share, so an update keeps its build's flags.
fn fast_trace_flags(mode: u8, top: bool, flags: u32) -> u32 {
    let on = match mode {
        1 => top || flags & 0x1 == 0,
        2 => true,
        _ => false,
    };
    if on { flags & !0x8 | 0x4 } else { flags }
}

/// In place of the DLL's `GetRaytracingAccelerationStructurePrebuildInfo(inputs, stream,
/// info)`: the sizes (result, scratch, update scratch) the title is told for a structure of the
/// 24-byte D3D12 inputs at `inputs` (descriptions as the build's, [`header`] and [`describe`]),
/// the host device's prebuild of them; 0 for inputs the layer does not build by their
/// description (counted by why), which the title takes as no structure. `None` without host
/// ray tracing ([`ready`]): the console library answers ([`crate::bvh`]). The stream
/// description (the console's, of a dehydrated structure) is null at every call the title
/// makes; one that is not is said once, counted and not read.
pub(crate) fn prebuild(inputs: u64, stream: u64) -> Option<[u64; 3]> {
    let Some(ready) = ready() else {
        C[C_PREBUILD_CONSOLE].fetch_add(1, Ordering::Relaxed);
        return None;
    };
    if stream != 0 {
        C[C_PREBUILD_STREAM].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                stream = format_args!("{stream:#x}"),
                "host ray tracing: a prebuild with a stream description; answered with the host's sizes of its \
                 inputs, the description not read"
            );
        });
    }
    let stand_in = ready.empty_gpu;
    let sized = header(inputs).and_then(|h| {
        let mut geometries = Vec::new();
        if !h.top {
            for i in 0..u64::from(h.count.min(MOST_GEOMETRIES)) {
                geometries.push(describe(h.descs + i * 56, stand_in)?.desc);
            }
        }
        let instances = if h.top && h.count > 0 { stand_in } else { 0 };
        let flags = if rt_update_revalidate() { h.flags & !0x20 } else { h.flags };
        let inputs = host_inputs(h.top, flags, h.count, &geometries, instances);
        let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        if !opt::prebuild_known(&inputs, &geometries, &mut info) {
            // SAFETY: inputs whose descriptions live through the call; D3D12 reads no address.
            unsafe { ready.device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
            opt::prebuild_asked(&info);
        }
        Ok((h.top, h.top.then_some(h.count), info))
    });
    match sized {
        Ok((top, top_count, info)) => {
            C[if top { C_PREBUILD_TOP } else { C_PREBUILD_BOTTOM }].fetch_add(1, Ordering::Relaxed);
            if let Some(count) = top_count.filter(|_| info.ResultDataMaxSizeInBytes > 0) {
                let mut asked = top_asks();
                let most = asked.entry(info.ResultDataMaxSizeInBytes).or_insert(0);
                *most = (*most).max(count);
            }
            // A scratch of 0 is the title's word for no structure as much as a result of 0;
            // D3D12 may need none for a structure it builds: the title is told 256 bytes (the
            // scratch's alignment) for it.
            let result = info.ResultDataMaxSizeInBytes;
            let scratch = if result > 0 { info.ScratchDataSizeInBytes.max(256) } else { info.ScratchDataSizeInBytes };
            Some([result, scratch, info.UpdateScratchDataSizeInBytes])
        }
        Err(r) => {
            r.zero();
            Some([0; 3])
        }
    }
}

/// A geometry description (56 bytes) at `g` in host form ([`describe`], with the build's
/// addresses), the packed index buffer to decode for it: (host address and bias, triangles,
/// corner swap), the quantised positions to decode for it: (host address and bias of the
/// header, stride), its transform (title address, the 48 bytes there now; the description's
/// `Transform3x4` is set by [`place_transforms`]), and its title side.
#[allow(clippy::type_complexity)]
fn geometry(
    g: u64,
    copies: &mut Vec<(Arc<crate::shadow::Shadow>, u64, u64)>,
) -> Result<
    (
        D3D12_RAYTRACING_GEOMETRY_DESC,
        Option<((u64, u64), u32, bool, u32)>,
        Option<((u64, u64), u32)>,
        Option<(u64, [u32; 12])>,
        Seen,
    ),
    Refusal,
> {
    let Described { mut desc, index_format, vertex_format, transform, indices, vertices, ib, vb, stride, swap } =
        describe(g, 0)?;
    let comp = component(vertex_format).ok_or(Refusal::VertexFormat)?;
    let mut copy_of = |at: u64, len: u64| -> Result<u64, Refusal> {
        let c = crate::shadow::find(at, len).ok_or(Refusal::NoCopy)?;
        if c.left(at) < len {
            return Err(Refusal::NoCopy);
        }
        let gpu = c.gpu(at);
        copies.push((c, at, len));
        Ok(gpu)
    };
    // The title's bytes now: it wrote them before the call and does not again while the
    // record is in use ([`Job::transforms`]).
    let transform_bytes = if transform != 0 {
        Some((transform, read::<[u32; 12]>(transform).ok_or(Refusal::Unreadable)?))
    } else {
        None
    };
    // Vertex format 16, the console's quantised position ([`POSITIONS`]): its header, before
    // the vertex buffer, is read with the vertices from the same host copy.
    let quantised = vertex_format == 16;
    let mut positions = None;
    let vertex_gpu = if vertices > 0 {
        let len = u64::from(vertices - 1) * stride + vertex_bytes(vertex_format);
        let gpu = if quantised {
            let header = vb.checked_sub(HEADER).ok_or(Refusal::Header)?;
            // Readable title memory: a page that is not reads as zeros in a
            // copy. A piece's address is not memory: its system copy is
            // read (`crate::pieces`), and a header outside the vertex
            // buffer's piece is counted.
            crate::pieces::header(header, vb);
            read::<[u32; 8]>(crate::pieces::readable(header, HEADER, crate::pieces::Reader::Header)).ok_or(Refusal::Header)?;
            copy_of(header, HEADER + len)? + HEADER
        } else {
            copy_of(vb, len)?
        };
        if gpu % comp != 0 {
            return Err(Refusal::Alignment);
        }
        if quantised {
            let header = gpu - HEADER;
            // (the decoded buffer's address is set when it is made)
            positions = Some(((header & !15, header & 15), stride as u32));
            0
        } else {
            gpu
        }
    } else {
        0
    };
    let (index_gpu, decode) = match index_format {
        0 => (0, None),
        57 | 42 => {
            let size = if index_format == 57 { 2 } else { 4 };
            let gpu = copy_of(ib, u64::from(indices) * size)?;
            if gpu % size != 0 {
                return Err(Refusal::Alignment);
            }
            (gpu, None)
        }
        // 53 ([`describe`] takes no other)
        _ => {
            let len = crate::bvh::packed_indices(ib);
            if len == 0 {
                return Err(Refusal::Unreadable);
            }
            // The copy's length in bytes, for the decode pass's bounds (a length that cannot be
            // one dword-aligned read past its end is refused with the switch on).
            let ib_bytes = if decode_bounds() {
                u32::try_from(len).ok().filter(|&n| n <= u32::MAX - 16).ok_or(Refusal::Unreadable)?
            } else {
                u32::MAX
            };
            let gpu = copy_of(ib, len)?;
            if gpu % 4 != 0 {
                return Err(Refusal::Alignment);
            }
            // (the decoded buffer's address is set when it is made)
            (0, Some(((gpu & !15, gpu & 15), indices / 3, swap, ib_bytes)))
        }
    };
    // SAFETY: triangle descriptions (`describe` makes only those).
    unsafe {
        let t = &mut desc.Anonymous.Triangles;
        t.Transform3x4 = 0;
        t.IndexBuffer = index_gpu;
        t.VertexBuffer.StartAddress = vertex_gpu;
    }
    #[cfg(feature = "diagnostics")]
    let seen = Source {
        vertices_at: vb,
        indices_at: ib,
        transform_at: transform,
        stride,
        vertex_format,
        index_format,
        swap,
        vertices,
        indices,
    };
    #[cfg(not(feature = "diagnostics"))]
    let seen = ();
    Ok((desc, decode, positions, transform_bytes, seen))
}

/// Puts the jobs' transforms ([`Job::transforms`]) in `l`'s upload memory, 48 bytes each (on
/// 16 bytes, as D3D12 asks), and points their geometries' `Transform3x4` there. Without
/// upload memory the jobs that have transforms are taken out (counted: no buffer) and their
/// structures lose any host structure. In diagnostics builds the title's bytes are read again when the list is submitted, where the mirror read
/// them before, and compared ([`transforms_checked`]).
fn place_transforms(l: &HostList, jobs: &mut [Job]) {
    let n: usize = jobs.iter().map(|j| j.transforms.len()).sum();
    if n == 0 {
        return;
    }
    let Some((gpu, data)) = l.scratch(48 * n as u64) else {
        C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
        for job in jobs.iter_mut() {
            if !job.transforms.is_empty() {
                if rt_update_revalidate() {
                    let dest = job.dest;
                    *job = Job::refusal(dest);
                } else {
                    refuse_now(job);
                }
            }
        }
        return;
    };
    let mut at = 0u64;
    for job in jobs.iter_mut() {
        for &(g, _, bytes) in &job.transforms {
            // SAFETY: `data` maps `48 * n` bytes of upload memory the list holds until it is
            // reset; `at` stays below that.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<u8>(), data.add(at as usize), 48) };
            job.geometries[g].Anonymous.Triangles.Transform3x4 = gpu + at;
            at += 48;
        }
    }
    C[C_TRANSFORMS].fetch_add(n as u64, Ordering::Relaxed);
    #[cfg(feature = "diagnostics")]
    {
        let kept: Vec<(u64, [u32; 12])> =
            jobs.iter().flat_map(|j| j.transforms.iter().map(|&(_, at, bytes)| (at, bytes))).collect();
        l.defer_host(move || transforms_checked(&kept));
    }
}

/// The transforms' check (diagnostics builds), at the
/// submission of the list a call's builds were recorded on: the title's 48 bytes at each
/// transform's address against those read at the call ([`TRANSFORM_CHECK`]).
#[cfg(feature = "diagnostics")]
fn transforms_checked(kept: &[(u64, [u32; 12])]) {
    for &(at, bytes) in kept {
        let mut now = [0u32; 12];
        // SAFETY: plain data of 48 bytes.
        let to = unsafe { std::slice::from_raw_parts_mut(now.as_mut_ptr().cast::<u8>(), 48) };
        let i = if !crate::host::read_title(at as *const u8, to) {
            T_UNREADABLE
        } else if now != bytes {
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    at = format_args!("{at:#x}"),
                    "host ray tracing: a geometry transform changed in title memory between the title's build call and \
                     the submission of its list, the build used the bytes at the call (the first 8 are said)"
                );
            }
            T_CHANGED
        } else {
            T_SAME
        };
        TRANSFORM_CHECK[i].fetch_add(1, Ordering::Relaxed);
    }
}

/// The transforms' check since the last report: the same at the submission, changed, not
/// readable.
#[cfg(feature = "diagnostics")]
static TRANSFORM_CHECK: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
#[cfg(feature = "diagnostics")]
const T_SAME: usize = 0;
#[cfg(feature = "diagnostics")]
const T_CHANGED: usize = 1;
#[cfg(feature = "diagnostics")]
const T_UNREADABLE: usize = 2;

/// Records `jobs` on the host list of the title's list `list`: the decodes and instance
/// passes, then the builds and the compacted sizes.
fn record(list: usize, mut jobs: Vec<Job>, rehydrate: bool) {
    let copies = COPIES.with(|c| std::mem::take(&mut *c.borrow_mut()));
    if jobs.is_empty() {
        return;
    }
    let Some(ready) = made() else { return };
    let done = crate::list::with_recording(list as crate::object::This, |l, state| {
        for (copy, at, len) in &copies {
            copy.refresh(l, *at, *len, Ask::sized(Who::RtRange, *len));
        }
        let passes = if rt_update_revalidate() {
            let mut passes = false;
            for run in build_runs(&mut jobs) {
                passes |= record_jobs(ready, l, run, rehydrate);
            }
            passes
        } else {
            record_jobs(ready, l, &mut jobs, rehydrate)
        };
        if passes {
            // Our passes set the compute root signature and pipeline.
            state.host_compute_lost();
        }
        if own_compaction()
            && let Some(plan) = plan_static_compactions()
            && plan.record(&l.list).is_ok()
        {
            plan.commit_and_retire();
        }
    });
    if done.is_none() {
        C[C_NO_LIST].fetch_add(1, Ordering::Relaxed);
        if rt_update_revalidate() {
            clear_refusals(&jobs);
        }
    }
}

/// `LARP_RT_BATCH=0` (on unless turned off; OceanDrive O-06): the
/// instances' table and offsets are uploaded once for a batch of top-level
/// jobs, not once per job, and the unordered-access barrier before a
/// dispatch stands only where an array is written again in the batch. Off:
/// per-job upload and per-dispatch barrier, as before.
fn rt_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_RT_BATCH").map_or(true, |v| v.trim() != "0"))
}

/// `LARP_RT_DECODE_POOL` (default on; `0`, `off`, `false` or `no` restores the old
/// fresh decoded-input buffer per call): reuse transient decoded index/position
/// pages across calls. From larpcity #340 (ExzoTikStyle, GPL-3.0-or-later), adapted
/// to this tree's card-memory pressure signal (`crate::cardmem::pressed`).
fn decode_pool_flag(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn decode_pool() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = decode_pool_flag(std::env::var("LARP_RT_DECODE_POOL").ok().as_deref());
        tracing::info!(
            on,
            "ray tracing: decoded input page pool (LARP_RT_DECODE_POOL; 0/off/false/no restores a fresh buffer per call)"
        );
        on
    })
}

// One page per run: the UAV -> SRV transition covers the entire resource.
// Buffers decay to COMMON after execution and promote on the next UAV write.
// Bound retained memory to 64 MiB. Larger or excess runs remain list-owned.
const DECODE_PAGE_LIMIT: u64 = 8 << 20;
const DECODE_SLOTS: usize = 8;

struct DecodePage<R> {
    bytes: u64,
    resource: R,
}

/// Page cap under this tree's card-memory pressure signal. Upstream's commit
/// pressure halves the pool when tight and keeps none when critical; here
/// `cardmem::pressed()` (near budget or spilling on a discrete adapter) selects
/// half, and the last look's figures select none when over the local budget
/// (a zero budget is no figure).
fn decode_slots_for(pressed: bool, (used, budget): (u64, u64)) -> usize {
    if !pressed {
        DECODE_SLOTS
    } else if budget != 0 && used >= budget {
        0
    } else {
        DECODE_SLOTS / 2
    }
}

fn decode_slots() -> usize {
    if crate::cardmem::relieve() {
        0
    } else {
        decode_slots_for(crate::cardmem::pressed(), crate::cardmem::pressure_figures())
    }
}

fn trim_decoded_pages<R>(pool: &Mutex<Vec<Arc<DecodePage<R>>>>, max_keep: usize) -> Vec<Arc<DecodePage<R>>> {
    let mut pages = pool.lock().unwrap_or_else(|e| e.into_inner());
    let excess = pages.len().saturating_sub(max_keep);
    pages.extract_if(.., |p| Arc::strong_count(p) == 1).take(excess).collect()
}

fn decode_page<R>(
    pool: &Mutex<Vec<Arc<DecodePage<R>>>>,
    bytes: u64,
    limit: usize,
    mut make: impl FnMut(u64) -> Option<R>,
) -> Option<Arc<DecodePage<R>>> {
    let bytes = bytes.checked_next_multiple_of(256)?;
    let mut pages = pool.lock().unwrap_or_else(|e| e.into_inner());
    // Reset drops the list's lease under its deferred mutex. Keep a pool
    // reference to every busy page so reset cannot run its COM destructor.
    let excess = pages.len().saturating_sub(limit);
    let trimmed: Vec<_> = pages.extract_if(.., |p| Arc::strong_count(p) == 1)
        .take(excess)
        .collect();
    // The pool is the only source of new leases. A recorded list holds its
    // Arc until reset after completion or discard, including on early exits.
    let hit = pages.iter().take(limit)
        .filter(|p| p.bytes >= bytes && Arc::strong_count(p) == 1)
        .min_by_key(|p| p.bytes)
        .cloned();
    drop(pages);
    drop(trimmed);
    if hit.is_some() {
        return hit;
    }
    // The card budget can run out even when system commit is normal.
    let resource = make(bytes).or_else(|| {
        let mut pages = pool.lock().unwrap_or_else(|e| e.into_inner());
        let evicted: Vec<_> = pages.extract_if(.., |p| Arc::strong_count(p) == 1).collect();
        drop(pages);
        if evicted.is_empty() {
            return None;
        }
        drop(evicted);
        make(bytes)
    })?;
    let page = Arc::new(DecodePage { bytes, resource });
    if limit != 0 && bytes <= DECODE_PAGE_LIMIT {
        let mut pages = pool.lock().unwrap_or_else(|e| e.into_inner());
        if pages.len() < limit {
            pages.push(page.clone());
        } else if let Some(slot) = pages.iter_mut().find(|p| p.bytes < bytes && Arc::strong_count(p) == 1) {
            let old = std::mem::replace(slot, page.clone());
            drop(pages);
            drop(old);
        }
    }
    Some(page)
}

fn finish_decodes(
    l: &HostList,
    decoded: Option<&ID3D12Resource>,
    written: &[ID3D12Resource],
    instances: Option<(&ID3D12Resource, &ID3D12Resource)>,
) {
    if decoded.is_none() && written.is_empty() {
        return;
    }
    // Disjoint index and position slices share one transition. Only instance
    // dispatches write the pool and counts. The build pre-barrier still orders
    // earlier shader writes before position copies and builds.
    let mut barriers = Vec::with_capacity(written.len() + usize::from(decoded.is_some()) + 2);
    if let Some((pool, counts)) = instances {
        barriers.push(uav_barrier_for(pool));
        barriers.push(uav_barrier_for(counts));
    }
    barriers.extend(decoded.into_iter().chain(written).map(|w| {
        transition(w, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE)
    }));
    // SAFETY: an open list, live buffers in unordered access.
    unsafe { l.list.ResourceBarrier(&barriers) };
    for w in written {
        l.keep(w);
    }
}

/// The barriered modes for recorded ray-tracing calls. This tree records the
/// legacy path; `Deferred` keeps the shared instance-wait rule ready for the
/// deferred RT barrier port, which is not in this tree yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RtBarrierMode {
    Legacy,
    #[cfg_attr(not(test), allow(dead_code))]
    Deferred,
}

impl RtBarrierMode {
    #[inline]
    fn for_list(_list: &HostList) -> Self {
        Self::Legacy
    }

    fn needs_instance_wait(self, has_tables: bool) -> bool {
        match self {
            Self::Legacy | Self::Deferred => has_tables,
        }
    }
}

/// [`record`] on the host list `l`; whether a pass of ours ran.
fn record_jobs(ready: &Ready, l: &HostList, jobs: &mut [Job], rehydrate: bool) -> bool {
    let _zone = larp_tracy::zone!("ray tracing: host structure builds recorded");
    let Ok(l4) = l.list.cast::<ID3D12GraphicsCommandList4>() else {
        if rt_update_revalidate() {
            clear_refusals(jobs);
        }
        return false;
    };
    place_transforms(l, jobs);
    if jobs.is_empty() {
        return false;
    }
    // Decoded indices ([`decoded_indices`]) and positions (12 bytes a vertex): one buffer for
    // the call.
    let decoded: u64 = jobs
        .iter()
        .map(|j| {
            let indices = if rt_update_revalidate() {
                j.index_len()
            } else {
                j.decodes.iter().map(|d| decoded_indices(d.2)).sum::<u64>()
            };
            indices + j.positions.iter().map(|p| (u64::from(p.2) * 12).next_multiple_of(256)).sum::<u64>()
        })
        .sum();
    let pool_decodes = decode_pool();
    let out = if decoded > 0 {
        if pool_decodes {
            decode_page(&ready.decoded, decoded, decode_slots(), |size| {
                buffer(size, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing decoded inputs")
            })
        } else {
            buffer(decoded, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing decoded inputs")
                .map(|resource| Arc::new(DecodePage { bytes: decoded, resource }))
        }
    } else {
        None
    };
    let mut kept = scratch::take();
    let mut passes = false;
    let mut written = std::mem::take(&mut kept.written);
    let mut pooled_out: Vec<PooledUav> = Vec::new();
    if decoded > 0
        && let Some(out) = out.as_ref()
    {
        // SAFETY: a live buffer.
        let base = unsafe { out.resource.GetGPUVirtualAddress() };
        let mut at = 0u64;
        if jobs.iter().any(|j| !j.decodes.is_empty()) {
            ready.decode.bind(l);
        }
        for job in jobs.iter_mut() {
            for &(g, (source, bias), triangles, swap, ib_bytes) in &job.decodes {
                if rt_update_revalidate() && triangles == 0 {
                    // An empty geometry dispatches nothing and binds in range, at the base,
                    // not one past the end where its zero bytes would have sat.
                    job.geometries[g].Anonymous.Triangles.IndexBuffer = index_binding(base, at, triangles);
                    continue;
                }
                // SAFETY: an open list, live buffers (the copy is held by the list).
                unsafe {
                    let limit = if sane_inputs() { job.geometries[g].Anonymous.Triangles.VertexCount } else { 0 };
                    // The buffer's byte length bounds the shader's reads; u32::MAX is "unchecked" (switch off).
                    let bytes = if decode_bounds() { ib_bytes } else { u32::MAX };
                    let constants = [triangles, u32::from(swap), bias as u32, limit, bytes];
                    l.list.SetComputeRoot32BitConstants(0, 5, constants.as_ptr().cast(), 0);
                    l.list.SetComputeRootShaderResourceView(1, source);
                    l.list.SetComputeRootUnorderedAccessView(2, base + at);
                    l.list.Dispatch(triangles.div_ceil(2).div_ceil(64).max(1), 1, 1);
                    job.geometries[g].Anonymous.Triangles.IndexBuffer = base + at;
                }
                at += decoded_indices(triangles);
                C[C_DECODED].fetch_add(1, Ordering::Relaxed);
            }
        }
        if jobs.iter().any(|j| !j.positions.is_empty()) {
            ready.positions.bind(l);
        }
        for job in jobs.iter_mut() {
            for &(g, (source, bias), vertices, stride) in &job.positions {
                // SAFETY: an open list, live buffers (the copy is held by the list).
                unsafe {
                    let constants = [vertices, stride, bias as u32, u32::from(sane_inputs())];
                    l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                    l.list.SetComputeRootShaderResourceView(1, source);
                    l.list.SetComputeRootUnorderedAccessView(2, base + at);
                    l.list.Dispatch(vertices.div_ceil(64).max(1), 1, 1);
                    job.geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = base + at;
                }
                at += (u64::from(vertices) * 12).next_multiple_of(256);
                C[C_POSITIONS].fetch_add(1, Ordering::Relaxed);
                C[C_POSITION_VERTICES].fetch_add(u64::from(vertices), Ordering::Relaxed);
            }
        }
        passes = true;
        if !pool_decodes {
            written.push(out.resource.clone());
        }
    } else if decoded > 0 {
        // No buffer: the structures with packed indices or quantised positions get none.
        for job in jobs.iter_mut() {
            if !job.decodes.is_empty() || !job.positions.is_empty() {
                if rt_update_revalidate() {
                    let dest = job.dest;
                    *job = Job::refusal(dest);
                } else {
                    refuse_now(job);
                }
            }
        }
    }
    // Top levels: the instances with host addresses, and each instance's copy in the top
    // level's instance array.
    let mut tables = std::mem::take(&mut kept.tables);
    // The instances' table and offsets are the same for every job of the
    // batch: uploaded once, ahead of the first copy it feeds.
    #[cfg(feature = "diagnostics")]
    let mut live_diag: Option<(Vec<u64>, Vec<u32>)> = None;
    let mut live_upload: Option<(u32, u64, u64, Arc<Holds>, Arc<Vec<Arc<Range>>>)> = None;
    let mut instance_dests: Vec<u64> = Vec::new();
    let batch = rt_batch();
    for (k, job) in jobs.iter_mut().enumerate() {
        // (an empty top level has its array too: a list recorded while it was empty binds it, and
        // may run after a build with instances)
        if job.top {
            job.array = instance_array(job);
        }
        let Some((source, bias)) = job.instances else { continue };
        let Some(array) = job.array.clone() else {
            // No room for its instance array: the top level gets no host structure.
            continue;
        };
        let Some(pooled) = take_transient_uav(u64::from(job.count) * 64, true, "ray tracing instances")
        else {
            continue;
        };
        let out = pooled.resource().clone();
        if live_upload.is_none() || !batch {
            let live = live();
            let (table, offsets, holds) = (&live.table, &live.offsets, live.holds.clone());
            let ranges = live.ranges.clone();
            let bytes = (table.len() as u64 * 8).max(16);
            let Some((table_gpu, data)) = l.scratch(bytes) else { continue };
            // SAFETY: `bytes` of upload memory the list holds; the table fits.
            unsafe { std::ptr::copy_nonoverlapping(table.as_ptr().cast::<u8>(), data, table.len() * 8) };
            let bytes = (offsets.len() as u64 * 4).max(16);
            let Some((offsets_gpu, data)) = l.scratch(bytes) else { continue };
            // SAFETY: `bytes` of upload memory the list holds; the offsets fit.
            unsafe { std::ptr::copy_nonoverlapping(offsets.as_ptr().cast::<u8>(), data, offsets.len() * 4) };
            ready.copies.instances.bind(l);
            if batch {
                // The first array may be written again in place: wait once,
                // here, for any earlier dispatch on this list that read one.
                // SAFETY: an open list.
                unsafe { l.list.ResourceBarrier(&[uav_barrier_for(&ready.copies._pool)]) };
            }
            #[cfg(feature = "diagnostics")]
            {
                live_diag = Some((table.clone(), offsets.clone()));
            }
            live_upload = Some(((table.len() / 2) as u32, table_gpu, offsets_gpu, holds, ranges));
        }
        let Some(&(table_pairs, table_gpu, offsets_gpu, ref holds, ref ranges)) = live_upload.as_ref() else {
            continue;
        };
        #[cfg(feature = "diagnostics")]
        if let Some((table, offsets)) = &live_diag {
            count_instances(&job.described, table, offsets);
        }
        // (Batch on: two top-level jobs that write the same structure's
        // array are ordered, the second after the first. Off: every
        // dispatch is, as before.)
        let wait = if batch {
            let again = instance_dests.contains(&job.dest);
            instance_dests.push(job.dest);
            again
        } else {
            true
        };
        l.hold(Box::new(array.clone()));
        let array_gpu = ready.copies.gpu + array.at;
        // SAFETY: an open list, live buffers.
        unsafe {
            let constants = [job.count, table_pairs, bias, 0];
            l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            l.list.SetComputeRootShaderResourceView(1, source - u64::from(bias));
            l.list.SetComputeRootShaderResourceView(2, table_gpu);
            l.list.SetComputeRootShaderResourceView(3, offsets_gpu);
            l.list.SetComputeRootUnorderedAccessView(4, out.GetGPUVirtualAddress());
            l.list.SetComputeRootUnorderedAccessView(
                5,
                ready.counts_gpu + u64::from(larp_shader::emit::sites::RT_COUNTS) * 4,
            );
            l.list.SetComputeRootUnorderedAccessView(6, array_gpu);
            // The array may be written again in place: what orders this
            // dispatch after an earlier one on this list that read it.
            if wait {
                l.list.ResourceBarrier(&[uav_barrier_for(&ready.copies._pool)]);
            }
            l.list.Dispatch(job.count.div_ceil(64), 1, 1);
        }
        l.keep(&ready.counts);
        POS[X_ARRAYS].fetch_add(1, Ordering::Relaxed);
        passes = true;
        tables.push((k, out.clone(), holds.clone(), ranges.clone()));
        written.push(out);
        pooled_out.push(pooled);
    }
    let mut barriers = std::mem::take(&mut kept.barriers);
    if pool_decodes {
        let mode = RtBarrierMode::for_list(l);
        finish_decodes(
            l,
            out.as_ref().map(|p| &p.resource),
            &written,
            mode.needs_instance_wait(!tables.is_empty()).then_some((&ready.copies._pool, &ready.counts)),
        );
        if let Some(page) = out {
            match Arc::try_unwrap(page) {
                // Uncached overflow follows the normal transient resource path.
                Ok(page) => l.keep(&page.resource),
                Err(lease) => l.hold(Box::new(lease)),
            }
        }
    } else if !written.is_empty() {
        barriers.clear();
        barriers.reserve(written.len() + 2);
        barriers.push(uav_barrier_for(&ready.counts));
        barriers.push(uav_barrier_for(&ready.copies._pool));
        barriers.extend(written.iter().map(|w| {
            transition(w, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE)
        }));
        // SAFETY: an open list, live buffers in unordered access.
        unsafe { l.list.ResourceBarrier(&barriers) };
        for w in &written {
            l.keep(w);
        }
    }
    for pooled in pooled_out {
        l.hold(Box::new(pooled));
    }
    // The builds.
    let mut descs = std::mem::take(&mut kept.descs);
    // Each build's scratch: the title's (a host address) or a range of the layer's buffer (an
    // offset in it, for a rehydrate). Each built structure's scratch position (Ok(title_gpu) or
    // Err(layer_offset)), scratch byte size, and destination byte size, paired with `descs`.
    let mut scratch_at = std::mem::take(&mut kept.scratch_at);
    let mut scratch_len = 0u64;
    // The bottom levels' copies to write (job, range).
    let mut writes = std::mem::take(&mut kept.writes);
    // A qword of the call's post-build buffer for each structure built with ALLOW_COMPACTION
    // (one taken by a structure skipped below stays unused).
    let post = {
        let compactable = jobs.iter().filter(|j| j.flags & ALLOW_COMPACTION != 0).count() as u64;
        (compactable > 0).then(|| post_build(compactable)).flatten()
    };
    let mut slots = 0u32;
    // The top levels built (dest, buffer, address, span, holds): the heap slots that show them
    // ([`shown_built`]), once the builds are recorded.
    let mut tops = std::mem::take(&mut kept.tops);
    let mut active_scratch = std::mem::take(&mut kept.active_scratch);
    let mut active_dest = std::mem::take(&mut kept.active_dest);
    let mut mark_submitted: Vec<(u64, u64)> = Vec::new();
    let mut queued_compacts: Vec<PendingCompact<Lease>> = Vec::new();
    {
        for (k, job) in recording_jobs(jobs, clear_destination) {
            let instances = tables.iter().find(|t| t.0 == k);
            if job.top && job.count > 0 && job.array.is_none() {
                // No room for its instance array (counted).
                map().as_mut().and_then(|m| gone(m, job.dest));
                continue;
            }
            if job.top && job.count > 0 && instances.is_none() {
                Refusal::NoCopy.count();
                map().as_mut().and_then(|m| gone(m, job.dest));
                continue;
            }
            // The structure mapped there now (its level, whether it takes updates, its size,
            // buffer and address, its range of a slab, and the flags + geometry signature it was
            // built with): the map is not locked over the host's calls below.
            let mapped = map_read().as_ref().and_then(|m| m.get(&job.dest)).map(|s| {
                (
                    s.top,
                    s.updatable,
                    s.size,
                    s.resource.clone(),
                    s.gpu,
                    s.lease.clone(),
                    s.build_flags,
                    s.geom_sig,
                    can_reuse_owned_compact_source(s),
                )
            });
            let mut flags = job.flags;
            let geom_sig = geom_signature(job.top, job.count, &job.geometries);
            let update = flags & 0x20 != 0;
            // (`LARP_RT_REFIT_LEASE`: an update in a range of the layer's own only where that
            // range holds the full build, the one taken below)
            let takes_update = mapped.as_ref().is_some_and(|s| {
                update_compatible((s.0, s.1, s.6, s.7), job.top, flags, geom_sig)
                    && (!job.leased || s.2 >= job.info.ResultDataMaxSizeInBytes)
            });
            if update && !takes_update {
                C[C_UPDATE_WITHOUT].fetch_add(1, Ordering::Relaxed);
                flags &= !0x20;
            }
            // SAFETY: a live buffer.
            let instance_descs = instances.map_or(0, |t| unsafe { t.1.GetGPUVirtualAddress() });
            let inputs = host_inputs(job.top, flags, job.count, &job.geometries, instance_descs);
            if fast_trace_flags(fast_trace(), job.top, flags) != flags {
                C[C_FAST_TRACE].fetch_add(1, Ordering::Relaxed);
            }
            let info = job.info;
            let updating = flags & 0x20 != 0;
            let compactable = flags & ALLOW_COMPACTION != 0;
            // (buffer, address, the structure's range of a slab) it is built into. One the
            // title allocated: at its destination, in its block ([`placed`]), the console's
            // structure the same bytes; an update is in place there. A rehydrate's (a prebuilt
            // structure, [`Lease`]): into the mapped one's range where that is one and large
            // enough (the console's rehydrate is in place too, at the same address), else into
            // a new range, and the mapped one's goes back when the new one replaces it.
            let current_source = mapped.as_ref().map(|s| BuildSource {
                layout: (s.0, s.1, s.6, s.7),
                bytes: s.2,
                gpu: s.4,
            });
            let placed = match &job.block {
                Some(block) => Some((block.resource.clone(), job.dest, None)),
                None => match mapped.filter(|s| s.0 == job.top && s.2 >= info.ResultDataMaxSizeInBytes && s.5.is_some() && s.8) {
                    Some(s) => {
                        C[C_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                        Some((s.3, s.4, s.5))
                    }
                    None => Lease::take(info.ResultDataMaxSizeInBytes)
                        .map(|l| (l.resource.clone(), l.gpu, Some(Arc::new(l)))),
                },
            };
            // LARP_RT_UPDATE_REVALIDATE: the source may have changed since the call reserved
            // this span (an earlier build of the call, or a concurrent one, cleared or
            // replaced it), making this a full build larger than the span. Reacquire one
            // bounded larger span with no lock of the layer held; the room check under the
            // map below still refuses anything that does not fit.
            if rt_update_revalidate()
                && let Some(block) = &job.block
            {
                let plan = plan_build(current_source, job.top, job.flags, geom_sig, job.dest, info.ResultDataMaxSizeInBytes);
                if let Some(grow) = span_grow(plan.bytes, job.span.as_ref().map(|s| s.1), Some(block.range))
                    && let Some(span) = block.sparse_span(grow)
                {
                    job.span = Some((span, grow));
                }
            }
            let mut m = map();
            let m = m.get_or_insert_with(BTreeMap::new);
            let Some((resource, gpu, lease)) = placed else {
                if job.leased {
                    REFIT[R_NO_LEASE].fetch_add(1, Ordering::Relaxed);
                }
                gone(m, job.dest);
                continue;
            };
            // In a reserved block the build writes only bytes its span was taken for at the call
            // ([`built`]); with `LARP_RT_RANGE_BOUND` on, also no more than the range the title
            // gave its destination ([`build_room`]), with or without a span. An update the
            // structure there no longer takes is a full build here, larger than the standing
            // structure (the range of a compacted one), and is refused as a structure larger
            // than its range.
            {
                let bound = rt_range_bound();
                let writes = build_writes(updating, m.get(&job.dest).map(|s| s.size), info.ResultDataMaxSizeInBytes);
                let room = build_room(job.span.as_ref().map(|s| s.1), (bound && job.block.is_some()).then_some(job.range));
                if writes > room {
                    C[C_LARGER].fetch_add(1, Ordering::Relaxed);
                    static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                    if SAID.fetch_add(1, Ordering::Relaxed) < 16 {
                        tracing::warn!(
                            at = format_args!("{:#x}", job.dest),
                            writes,
                            room,
                            "host ray tracing: a build would write past the range the title gave it; refused \
                             (the first 16 are said)"
                        );
                    }
                    // `LARP_RT_REFIT_LEASE`: an update refused for its range keeps the standing
                    // structure instead of ending it.
                    if updating && refit_lease() && m.contains_key(&job.dest) {
                        REFIT[R_KEPT].fetch_add(1, Ordering::Relaxed);
                    } else {
                        gone(m, job.dest);
                    }
                    continue;
                }
            }
            let need = if updating { info.UpdateScratchDataSizeInBytes } else { info.ScratchDataSizeInBytes };
            let short = job.scratch.is_some_and(|(_, range)| need > range);
            let fallback = short && (refit_lease() || short_scratch());
            let scratch_pos = if short && !fallback {
                // Without `LARP_RT_SHORT_SCRATCH` (and without the opt-in lease):
                // the old refusal, the structure ended.
                C[C_SCRATCH_SHORT].fetch_add(1, Ordering::Relaxed);
                gone(m, job.dest);
                continue;
            } else {
                if short && refit_lease() {
                    REFIT[R_LAYER_SCRATCH].fetch_add(1, Ordering::Relaxed);
                }
                scratch_for(job.scratch, need, &mut scratch_len)
            };
            // (a range of a slab keeps its size; an update keeps the structure's)
            let size = match &lease {
                Some(l) => l.len,
                None if updating => m.get(&job.dest).map_or(info.ResultDataMaxSizeInBytes, |s| s.size),
                None => info.ResultDataMaxSizeInBytes,
            };
            scratch_at.push((scratch_pos, need.max(1), size.max(1)));
            l.keep(&resource);
            let span = job.span.as_ref().map(|s| s.0.clone());
            keep_span(l, &span);
            // (a prebuilt structure's range: not handed out again before this list has run,
            // should its memory be taken back first)
            if let Some(lease) = &lease {
                l.hold(Box::new(lease.clone()));
            }
            let holds = instances.map(|t| t.2.clone());
            if let Some(h) = &holds {
                keep_holds(l, h);
            }
            let ranges = instances.map(|t| t.3.clone());
            if let Some(r) = &ranges {
                l.hold(Box::new(r.clone()));
            }
            // A bottom level's copy: in its own range again where its structure is built in
            // place (an update always is) and the range is large enough, else in a new one. A
            // top level built before keeps the range it was built with, so a structure built
            // in place whose copy moved is read through its old copy until the next top-level
            // build: positions of before, bounded by that copy's own counts.
            let range = if job.top {
                job.array.clone()
            } else {
                let (len, triangles) = copy_len(&job.geometries);
                let own = m
                    .get(&job.dest)
                    .filter(|s| s.gpu == gpu)
                    .and_then(|s| s.range.clone())
                    .filter(|r| r.len >= len);
                let range = if triangles == 0 {
                    None
                } else if crate::posfetch::skip_copies() {
                    // (the replacements read the triangle from the structure itself)
                    crate::posfetch::skipped(len, triangles);
                    None
                } else if let Some(own) = own {
                    POS[X_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                    Some(own)
                } else {
                    allocate(len, triangles, false)
                };
                if let Some(r) = &range {
                    writes.push((k, r.clone()));
                }
                range
            };
            // Its compacted size's qword.
            let slot = post.as_ref().filter(|_| compactable).map(|p| {
                slots += 1;
                (p.clone(), slots - 1)
            });
            let at = slot.as_ref().map(|s| s.1);
            if job.top {
                tops.push((job.dest, resource.clone(), gpu, span.clone(), holds.clone()));
            }
            // (an update keeps the full build's qword of the structure it updates, and its own
            // is its newest update's, [`Structure::compacted_size`])
            if updating && m.get(&job.dest).is_some_and(Structure::resized) {
                C[C_UPDATE_RESIZED].fetch_add(1, Ordering::Relaxed);
            }
            let (compacted, updated) =
                if updating { (m.get(&job.dest).and_then(|s| s.compacted.clone()), slot) } else { (slot, None) };
            let record_id = next_record_id();
            let own_compact_tracked = !job.top
                && job.own_compaction
                && !updating
                && lease.is_some()
                && compacted.is_some();
            if own_compact_tracked && let Some(l) = lease.as_ref() {
                queued_compacts.push((job.dest, Arc::downgrade(l), record_id));
            }
            mark_submitted.push((job.dest, record_id));
            put(
                m,
                job.dest,
                Structure {
                    resource,
                    gpu,
                    size,
                    lease,
                    refit_lease: job.leased,
                    span,
                    top: job.top,
                    // A structure built from sanitized positions is never updated in place: the
                    // card decides its inactive triangles (NaN positions), and an in-place update
                    // must keep the active set of the build it starts from. From Mandy 909503bd
                    // (GPL-3.0-or-later), adapted to `sane_inputs`/`job.positions`.
                    updatable: built_updatable(flags, sane_inputs() && !job.positions.is_empty()),
                    build_flags: flags & !0x20,
                    geom_sig,
                    holds,
                    range,
                    ranges,
                    compactable,
                    compacted,
                    updated,
                    record_id,
                    own_compact_tracked,
                    submitted: AtomicBool::new(false),
                },
            );
            descs.push((
                D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: gpu,
                    Inputs: inputs,
                    SourceAccelerationStructureData: if updating { gpu } else { 0 },
                    ScratchAccelerationStructureData: 0,
                },
                k,
                at,
            ));
            let counter = match (rehydrate, job.top, updating) {
                (true, ..) => C_REHYDRATES,
                (_, true, _) => C_TOPS,
                (_, _, true) => C_UPDATES,
                _ => C_BUILDS,
            };
            C[counter].fetch_add(1, Ordering::Relaxed);
            #[cfg(feature = "diagnostics")]
            if job.top {
                let described = Arc::new(std::mem::take(&mut job.described));
                with(&TOPS, |m| {
                    let builds = m.entry(job.dest).or_default();
                    builds.push_front(described);
                    builds.truncate(KEPT_BUILDS);
                });
            } else {
                let how = match (rehydrate, updating, job.flags & 0x20 != 0) {
                    (true, ..) => "rehydrated",
                    (_, true, _) => "updated",
                    (_, false, true) => "built (an update without a structure)",
                    _ => "built",
                };
                let geometries = job
                    .geometries
                    .iter()
                    .enumerate()
                    .map(|(g, d)| {
                        // SAFETY: triangle descriptions (`geometry` makes only those).
                        let t = unsafe { d.Anonymous.Triangles };
                        Geometry {
                            vertex_format: t.VertexFormat.0 as u32,
                            stride: t.VertexBuffer.StrideInBytes,
                            vertices: t.VertexCount,
                            index_format: t.IndexFormat.0 as u32,
                            indices: t.IndexCount,
                            transform: t.Transform3x4 != 0,
                            packed: job.decodes.iter().any(|x| x.0 == g),
                            quantised: job.positions.iter().any(|x| x.0 == g),
                            opaque: d.Flags.0 & 1 != 0,
                            source: job.sources[g],
                        }
                    })
                    .collect();
                with(&MADE, |m| m.insert(job.dest, Made { how: how.to_owned(), geometries }));
            }
        }
    }
    if descs.is_empty() {
        kept.give(written, tables, barriers, descs, scratch_at, writes, tops, active_scratch, active_dest);
        return passes;
    }
    // The layer's scratch, for a rehydrate call's builds and those the title gave too little.
    SCRATCH_MOST.fetch_max(scratch_len, Ordering::Relaxed);
    let scratch = if scratch_len == 0 {
        None
    } else {
        let made = buffer(scratch_len, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing scratch");
        if made.is_none() {
            // The structures that need the layer's scratch stay mapped but unbuilt this time:
            // they are taken out. Those on the title's scratch are built.
            let lost = on_layer_scratch(descs.iter().map(|(_, k, _)| *k).zip(scratch_at.iter().map(|s| s.0)));
            let mut m = map();
            for &k in &lost {
                m.as_mut().and_then(|m| gone(m, jobs[k].dest));
            }
            drop(m);
            descs.retain(|(_, k, _)| !lost.contains(k));
            scratch_at.retain(|(at, ..)| at.is_ok());
            writes.retain(|(k, _)| !lost.contains(k));
            tops.retain(|(dest, ..)| lost.iter().all(|&k| jobs[k].dest != *dest));
            if descs.is_empty() {
                kept.give(written, tables, barriers, descs, scratch_at, writes, tops, active_scratch, active_dest);
                return passes;
            }
        }
        made
    };
    // SAFETY: a live buffer.
    let base = scratch.as_ref().map_or(0, |s| unsafe { s.GetGPUVirtualAddress() });
    // One barrier for the builds and the copies of the positions: both read what shaders
    // wrote earlier on this list (skinned vertices), and a copy written again in place may
    // have been read by a dispatch before it.
    let mut before = vec![uav_barrier()];
    if let Some(p) = &post {
        before.push(transition(&p.resource, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
    }
    // SAFETY: an open list; the post-build buffer is new, in the common state.
    unsafe { l4.ResourceBarrier(&before) };
    l.used_pipeline("[layer: host ray-tracing builds]");
    // The copies of the positions, from what the builds read.
    if !writes.is_empty() {
        write_copies(&ready.copies, l, &jobs, &writes);
        passes = true;
    }
    crate::cardzones::own(l, "layer: ray-tracing structure builds");
    // SAFETY: an open list; the structures, scratch and inputs live while the list holds
    // them; the geometry descriptions live through the calls.
    unsafe {
        // (the post-build buffer's GPU address: a live buffer)
        let post_gpu = post.as_ref().map_or(0, |p| p.resource.GetGPUVirtualAddress());
        // Track scratch and destination intervals written since the last UAV barrier in this
        // batch. When the title supplies overlapping scratch ranges (or two builds in one batch
        // target overlapping destinations), insert a UAV barrier so back-to-back AS builds do not
        // race on shared scratch or BVH memory. Disjoint builds emit zero extra barriers.
        active_scratch.clear();
        active_dest.clear();
        // Levels built since the last barrier (`LARP_RT_BUILD_BARRIERS`, ported from jaxe's hazard barriers).
        let mut levels = Levels::default();
        let level_barriers = level_barriers();
        for ((desc, _, slot), &(at, need, dest_size)) in descs.iter_mut().zip(&scratch_at) {
            if level_barriers {
                let top = desc.Inputs.Type == D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL;
                if levels.needs_barrier(top) {
                    l4.ResourceBarrier(&[uav_barrier()]);
                    if top && refit_lease() {
                        REFIT[R_TOP_BARRIERS].fetch_add(1, Ordering::Relaxed);
                    }
                    active_scratch.clear();
                    active_dest.clear();
                    levels = Levels::default();
                }
                levels.note(top);
            }
            let s_addr = match at {
                Ok(title) => title,
                Err(offset) => base + offset,
            };
            let s_range = (s_addr, s_addr.saturating_add(need));
            let d_addr = desc.DestAccelerationStructureData;
            let d_range = (d_addr, d_addr.saturating_add(dest_size));
            if batch_needs_barrier(&mut active_scratch, &mut active_dest, s_range, d_range) {
                l4.ResourceBarrier(&[uav_barrier()]);
            }
            desc.ScratchAccelerationStructureData = s_addr;
            let info = slot.map(|s| D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                DestBuffer: post_gpu + 8 * u64::from(s),
                InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
            });
            l4.BuildRaytracingAccelerationStructure(desc, info.as_ref().map(std::slice::from_ref));
        }
        l4.ResourceBarrier(&[uav_barrier()]);
    }
    for (dest, resource, gpu, span, holds) in &tops {
        shown_built(l, *dest, resource, *gpu, span, holds);
    }
    give_sizes(l, post.as_ref(), &jobs, &descs);
    if !mark_submitted.is_empty() {
        let m = map_read();
        if let Some(m) = m.as_ref() {
            for (dest, record_id) in mark_submitted {
                if let Some(s) = m.get(&dest)
                    && s.record_id == record_id
                {
                    s.submitted.store(true, Ordering::Release);
                }
            }
        }
    }
    if let Some(post) = post.clone() {
        l.after_signal(move |fence| {
            let _ = post.producer.set(fence);
            post.compact_seen_at.store(crate::host::started().max(1), Ordering::Release);
        });
    }
    if !queued_compacts.is_empty() {
        requeue_own_compactions(queued_compacts);
    }
    if let Some(scratch) = &scratch {
        l.keep(scratch);
    }
    kept.give(written, tables, barriers, descs, scratch_at, writes, tops, active_scratch, active_dest);
    passes
}

/// D3D12's (and the title's build descriptions') `ALLOW_COMPACTION` build flag.
const ALLOW_COMPACTION: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_COMPACTION.0 as u32;

/// A [`PostBuild`] of `qwords` qwords, zeroed; `None` (counted: no buffer) when it cannot be
/// made, and then the call's structures have no compacted size.
fn post_build(qwords: u64) -> Option<Arc<PostBuild>> {
    let (resource, data) = host()?.shared_scratch(crate::hostmem::Pool::RayTracing, qwords * 8).or_else(|| {
        C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
        None
    })?;
    crate::host::name(&resource, || "host ray tracing: compacted sizes".into());
    // SAFETY: the mapping of a buffer of that many bytes.
    unsafe { std::ptr::write_bytes(data, 0, qwords as usize * 8) };
    Some(Arc::new(PostBuild {
        resource,
        data,
        producer: OnceLock::new(),
        compact_seen_at: AtomicU64::new(0),
    }))
}

/// After the builds of [`record_jobs`] on `l` (their post-build information
/// written into `post`, in unordered access), each title ask for a compacted size of a
/// structure built here is answered: the qword copied from `post` into the host copy of the
/// title's destination, declared written, so that the layer puts it back into title memory
/// after the submission, where the title reads it (`gbuf_readback_size_qword_then_alloc_q`,
/// two BVH frames later). As a title copy into that memory is (`list.rs` `copy_owned`): a
/// buffer object there leaves its class first; a destination whose copy is the GPU's own
/// memory, or that has no copy, is not answered (counted).
fn give_sizes(
    l: &HostList,
    post: Option<&Arc<PostBuild>>,
    jobs: &[Job],
    descs: &[(D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC, usize, Option<u32>)],
) {
    if let Some(post) = post {
        // SAFETY: an open list; the buffer was written by this list's builds.
        unsafe {
            l.list.ResourceBarrier(&[
                transition(&post.resource, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE),
                uav_barrier(),
            ]);
        }
        l.keep(&post.resource);
    }
    for (_, k, slot) in descs {
        let job = &jobs[*k];
        if job.posts.is_empty() {
            continue;
        }
        let (Some(post), Some(slot)) = (post, slot) else {
            // Built without ALLOW_COMPACTION, or the call's post-build buffer could not be
            // made.
            let why = if job.flags & ALLOW_COMPACTION == 0 { C_POST_UNFLAGGED } else { C_POST_NO_BUFFER };
            C[why].fetch_add(job.posts.len() as u64, Ordering::Relaxed);
            continue;
        };
        for &dest in &job.posts {
            // At a piece's address (`crate::pieces`): not memory; refused.
            if crate::pieces::holds(dest, 8) {
                crate::pieces::refused(crate::pieces::Refused::PostBuild, dest, 8);
                continue;
            }
            crate::bufobj::destination(dest as usize, 8);
            // The destination is a slot of the title's staging buffer, memory the GPU owns
            // (the write-combined heap): the size is stored there when the list has run, and
            // the slot remembers its answer for the title's own copy of it into the entry's
            // readback buffer ([`size_copied`]), which is what its CPU reads.
            if crate::regions::owned(dest as usize, 8) {
                let from = post.data as usize + 8 * *slot as usize;
                l.defer_write(dest as *mut u8, crate::queue::Written::Mapped(from), 8);
                insert_post_slot(&mut SLOTS.lock().unwrap_or_else(|e| e.into_inner()), dest, (post.clone(), from));
                continue;
            }
            let Some(copy) = crate::shadow::find(dest, 8).filter(|c| c.left(dest) >= 8 && !c.owned() && !c.uploaded())
            else {
                C[C_POST_NO_COPY].fetch_add(1, Ordering::Relaxed);
                continue;
            };
            copy.refresh(l, dest, 8, Ask::sized(Who::RtRange, 8));
            copy.gpu_writes(l, dest, 8);
            // SAFETY: an open list; both buffers live while the list holds them (the copy is
            // kept by its refresh).
            unsafe { l.list.CopyBufferRegion(&copy.buffer, copy.offset(dest), &post.resource, 8 * u64::from(*slot), 8) };
            C[C_POST_GIVEN].fetch_add(1, Ordering::Relaxed);
        }
    }
    // SAFETY: an open list.
    unsafe { l.list.ResourceBarrier(&[uav_barrier()]) };
}

/// Thread groups a pass of ours dispatches at most in x; its threads step by the threads
/// dispatched (D3D12's limit is 65535).
const MOST_GROUPS: u32 = 65535;

/// The instance counts the title asked top-level sizes for ([`prebuild`]): the host's size to
/// the largest count answered with it. The title sizes a top level's memory once, by a
/// prebuild of its capacity (`xmem_bvh_tlas_prebuild`), and builds any count up to that there.
static TOP_ASKS: Mutex<BTreeMap<u64, u32>> = Mutex::new(BTreeMap::new());

fn top_asks() -> std::sync::MutexGuard<'static, BTreeMap<u64, u32>> {
    TOP_ASKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The top levels' instance arrays by the structure's name, from its first build until the
/// title gives the memory at that name back ([`arrays_end`]). Taken with no other lock of this
/// module held but the pool's inside it.
static ARRAYS: Mutex<BTreeMap<u64, Arc<Range>>> = Mutex::new(BTreeMap::new());

fn arrays() -> std::sync::MutexGuard<'static, BTreeMap<u64, Arc<Range>>> {
    ARRAYS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title gives `len` bytes of structure memory at `at` back: the instance arrays of the
/// top levels named there go (a list or record that holds one keeps it until it is reset or
/// replaced).
fn arrays_end(at: u64, len: u64) {
    let ended: Vec<Arc<Range>> = {
        let mut a = arrays();
        let names: Vec<u64> = a.range(at..at + len.max(1)).map(|(&n, _)| n).collect();
        names.into_iter().filter_map(|n| a.remove(&n)).collect()
    };
    drop(ended);
}

/// The range of top-level `job`'s instance array: one for the structure's name, at one place
/// from its first build on. The structure is built in place at its name, so a list recorded
/// before a build and run after it traces the new structure: the array it bound when it was
/// recorded ([`structure`]) must be the one that build writes, in the same list order. So the
/// array is made for every count the title can build there: the largest count it asked a
/// top-level size for that fits the range it gave the structure ([`TOP_ASKS`]: its capacity),
/// and no less than this build's. A build of more instances than the array holds gets a new
/// one at another place (counted: must be 0; a list recorded before then reads the old one,
/// which is short of the new structure's instances). `None` when the pool has no room
/// (counted): the top level gets no host structure.
fn instance_array(job: &Job) -> Option<Arc<Range>> {
    let len = u64::from(job.count) * 4;
    if let Some(r) = arrays().get(&job.dest).filter(|r| r.len >= len) {
        return Some(r.clone());
    }
    // (the title's arena entries take a lock of its own: with none of ours held)
    let given = range_at(job.dest).map_or(0, |b| b.range);
    let most = top_asks().range(..=given).map(|(_, &count)| count).max().unwrap_or(0);
    let made = allocate(u64::from(most.max(job.count)) * 4, 0, true);
    match &made {
        Some(r) => {
            if arrays().insert(job.dest, r.clone()).is_some() {
                POS[X_ARRAYS_MOVED].fetch_add(1, Ordering::Relaxed);
            }
        }
        None => {
            if !rt_update_revalidate() {
                map().as_mut().and_then(|m| gone(m, job.dest));
            }
        }
    }
    made
}

/// Each row gets one group and its own index view. The second uses the otherwise idle
/// transform SRV, so only the vertices have to be shared.
fn paired_indices(
    t: &D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC,
    triangles: u32,
    next: Option<&D3D12_RAYTRACING_GEOMETRY_DESC>,
) -> Option<(u32, u64)> {
    let next = next?;
    let count = triangles_of(next);
    // SAFETY: `geometry` only produces triangle descriptions.
    let other = unsafe { next.Anonymous.Triangles };
    ((1..=64).contains(&triangles)
        && (1..=64).contains(&count)
        && t.Transform3x4 == 0
        && other.Transform3x4 == 0
        && t.IndexBuffer != 0
        && other.IndexBuffer != 0
        && t.IndexFormat == other.IndexFormat
        && t.VertexFormat == other.VertexFormat
        && t.VertexBuffer == other.VertexBuffer
        && t.VertexCount == other.VertexCount)
        .then_some((count, other.IndexBuffer))
}

struct TriangleDispatch {
    constants: [u32; 16],
    views: [u64; 3],
    groups: u32,
    rows: u32,
    written: u32,
}

fn triangle_dispatch(
    t: &D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC,
    pool: u64,
    geometry: u32,
    geometries: u32,
    first: u32,
    triangles: u32,
    pair: Option<(u32, u64)>,
) -> TriangleDispatch {
    let align = |a: u64| (a & !15, (a & 15) as u32);
    let index_size = match t.IndexFormat {
        DXGI_FORMAT_R16_UINT => 2,
        DXGI_FORMAT_R32_UINT => 4,
        _ => 0,
    };
    // (a view nothing reads, where a geometry has no such buffer: the vertices', or the
    // pool's)
    let any = if t.VertexBuffer.StartAddress != 0 { t.VertexBuffer.StartAddress } else { pool };
    let (vb, vbias) = align(any);
    let (ib, ibias) = align(if index_size != 0 && t.IndexBuffer != 0 { t.IndexBuffer } else { any });
    let rows = 1 + u32::from(pair.is_some());
    let (second, auxiliary) = pair.unwrap_or((0, t.Transform3x4));
    let (tf, tbias) = align(if auxiliary != 0 { auxiliary } else { any });
    let groups = triangles.div_ceil(64).clamp(1, MOST_GROUPS);
    let constants = [
        triangles,
        first,
        geometry,
        geometries,
        t.VertexFormat.0 as u32,
        t.VertexBuffer.StrideInBytes as u32,
        t.VertexCount,
        vbias,
        index_size,
        ibias,
        u32::from(t.Transform3x4 != 0),
        tbias,
        groups * 64,
        second,
        0,
        0,
    ];
    TriangleDispatch { constants, views: [vb, ib, tf], groups, rows, written: triangles + second }
}

/// Records [`TRIANGLES`] from the geometry descriptions as the build takes them, one
/// geometry per dispatch or a compatible pair within the same bottom level.
fn write_copies(copies: &Copies, l: &HostList, jobs: &[Job], writes: &[(usize, Arc<Range>)]) {
    l.used_pipeline("[layer: position copies]");
    crate::cardzones::own(l, "layer: position copies for the builds");
    copies.triangles.bind(l);
    for (k, range) in writes {
        let job = &jobs[*k];
        let geometries = job.geometries.len() as u32;
        let mut first = 0u32;
        let mut g = 0;
        while let Some(d) = job.geometries.get(g) {
            let triangles = triangles_of(d);
            // SAFETY: triangle descriptions (`geometry` makes only those).
            let t = unsafe { d.Anonymous.Triangles };
            let pair = if copies.batch_copies {
                paired_indices(&t, triangles, job.geometries.get(g + 1))
            } else {
                None
            };
            let TriangleDispatch { constants, views: [vb, ib, tf], groups, rows, written } =
                triangle_dispatch(&t, copies.gpu, g as u32, geometries, first, triangles, pair);
            let output = copies.gpu + range.at;
            // SAFETY: an open list; the inputs live while the list holds them (their copies, the
            // call's decode buffer), the pool as long as the process.
            unsafe {
                l.list.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
                l.list.SetComputeRootShaderResourceView(1, vb);
                l.list.SetComputeRootShaderResourceView(2, ib);
                l.list.SetComputeRootShaderResourceView(3, tf);
                l.list.SetComputeRootUnorderedAccessView(4, output);
                l.list.Dispatch(groups, rows, 1);
            }
            first += written;
            g += rows as usize;
        }
        l.hold(Box::new(range.clone()));
        POS[X_WRITTEN].fetch_add(1, Ordering::Relaxed);
        POS[X_TRIANGLES].fetch_add(u64::from(first), Ordering::Relaxed);
    }
}

/// Counts (diagnostics) the instances of a top-level build (`described`, as the call read them)
/// whose bottom level has a copy, and those whose bottom level has a host structure without
/// one, by the instance pass's table of (title, host) pairs and the copies' offsets beside it;
/// and those that name no host structure at an address whose structure ended with its memory
/// ([`ENDED`]).
#[cfg(feature = "diagnostics")]
fn count_instances(described: &[[u32; 16]], table: &[u64], offsets: &[u32]) {
    let (mut with, mut without) = (0u64, 0u64);
    let mut unnamed: Vec<u64> = Vec::new();
    for d in described {
        let bottom = u64::from(d[14]) | u64::from(d[15]) << 32;
        if bottom == 0 {
            continue;
        }
        // (the table's title addresses are sorted, as the pass searches them)
        let (mut lo, mut hi) = (0, offsets.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if table[2 * mid] < bottom {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo < offsets.len() && table[2 * lo] == bottom {
            if offsets[lo] != NONE {
                with += 1;
            } else {
                without += 1;
            }
        } else {
            unnamed.push(bottom);
        }
    }
    POS[X_WITH].fetch_add(with, Ordering::Relaxed);
    POS[X_WITHOUT].fetch_add(without, Ordering::Relaxed);
    if !unnamed.is_empty() {
        let n = self::with(&ENDED, |e| unnamed.iter().filter(|a| e.contains_key(a)).count());
        C[C_NAMED_ENDED].fetch_add(n as u64, Ordering::Relaxed);
    }
}

#[inline]
fn ranges_overlap((a0, a1): (u64, u64), (b0, b1): (u64, u64)) -> bool {
    a0 < b1 && b0 < a1
}

/// The levels of the builds of a call since the last barrier between them. D3D12 may run builds
/// with no barrier between them at once: a top level reads the bottom levels it names, and a bottom
/// level after a top level may be one of them, written while it is read. The structures a top
/// level names are not matched: any change of level since the last barrier counts (one barrier in
/// a call that builds its bottom levels first). Ported from jaxe's `hazard` (Top and Bottom kinds);
/// the destination and scratch kinds are [`batch_needs_barrier`].
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Levels {
    bottom: bool,
    top: bool,
}

impl Levels {
    /// Whether a build of level `top` needs a barrier after the builds noted so far.
    fn needs_barrier(self, top: bool) -> bool {
        if top { self.bottom } else { self.top }
    }

    fn note(&mut self, top: bool) {
        if top {
            self.top = true;
        } else {
            self.bottom = true;
        }
    }
}

/// `LARP_RT_BUILD_BARRIERS=0` (or `off`) leaves out the barriers between the builds of a call that
/// change level; on by default.
fn level_barriers() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_RT_BUILD_BARRIERS", crate::switch_on("LARP_RT_BUILD_BARRIERS"), "ray tracing: barriers between builds that change level"))
}

/// Returns `true` when the next acceleration-structure build in a batch overlaps any scratch or
/// destination interval written since the previous UAV barrier, resetting the active sets to this
/// build so callers emit a `uav_barrier()` before recording it.
fn batch_needs_barrier(
    active_scratch: &mut Vec<(u64, u64)>,
    active_dest: &mut Vec<(u64, u64)>,
    scratch: (u64, u64),
    dest: (u64, u64),
) -> bool {
    let overlaps = active_scratch.iter().any(|&r| ranges_overlap(scratch, r))
        || active_dest.iter().any(|&r| ranges_overlap(dest, r));
    if overlaps {
        active_scratch.clear();
        active_dest.clear();
    }
    active_scratch.push(scratch);
    active_dest.push(dest);
    overlaps
}

/// Checks whether an existing structure `(top, updatable, build_flags, geom_sig)` can legally be
/// updated in place with `PERFORM_UPDATE` (`flags` and `geom_sig`).
///
/// D3D12 and Vulkan (`VK_BUILD_ACCELERATION_STRUCTURE_MODE_UPDATE_KHR`, including
/// `VUID-vkCmdBuildAccelerationStructuresKHR-primitiveCount-03769`) require the non-update build
/// flags, level, geometry count/types/flags/formats/counts, transform presence, and primitive or
/// instance counts to match the original build.
#[inline]
fn update_compatible(existing: (bool, bool, u32, u64), top: bool, flags: u32, geom_sig: u64) -> bool {
    existing.0 == top && existing.1 && existing.2 == (flags & !0x20) && existing.3 == geom_sig
}

/// A standing source, as a build revalidates it: its layout (level, updatable, build
/// flags, geometry signature), its bytes and its card address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BuildSource {
    layout: (bool, bool, u32, u64),
    bytes: u64,
    gpu: u64,
}

impl From<&Structure> for BuildSource {
    fn from(s: &Structure) -> Self {
        Self { layout: (s.top, s.updatable, s.build_flags, s.geom_sig), bytes: s.size, gpu: s.gpu }
    }
}

impl BuildSource {
    fn can_update(self, top: bool, flags: u32, sig: u64, gpu: u64) -> bool {
        flags & 0x20 != 0 && self.gpu == gpu && update_compatible(self.layout, top, flags, sig)
    }
}

#[allow(dead_code)] // source is read by the pure-plan tests; production reads bytes/updating
struct BuildPlan {
    flags: u32,
    source: u64,
    bytes: u64,
}

impl BuildPlan {
    fn updating(&self) -> bool {
        self.flags & 0x20 != 0
    }
}

/// The command mode and destination extent for the source currently at `gpu`: an update of
/// a source that takes it writes the source bytes there; anything else is a full build
/// (the update flag cleared) of the full size. From larpcity pull request 6887, adapted.
fn plan_build(current: Option<BuildSource>, top: bool, flags: u32, sig: u64, gpu: u64, full: u64) -> BuildPlan {
    match current {
        Some(s) if s.can_update(top, flags, sig, gpu) => BuildPlan { flags, source: gpu, bytes: s.bytes },
        _ => BuildPlan { flags: flags & !0x20, source: 0, bytes: full },
    }
}

/// The bytes a reserved span must grow to for `plan_bytes`, bounded by the range the title
/// gave the destination: `Some` only when the plan exceeds the span and fits the range.
fn span_grow(plan_bytes: u64, span: Option<u64>, range: Option<u64>) -> Option<u64> {
    let span = span?;
    (plan_bytes > span && range.is_some_and(|r| plan_bytes <= r)).then_some(plan_bytes)
}

/// Stable signature of an RT structure's geometry/instance layout for validating in-place
/// `PERFORM_UPDATE` compatibility.
fn geom_signature(top: bool, count: u32, geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    top.hash(&mut h);
    count.hash(&mut h);
    if !top {
        geometries.len().hash(&mut h);
        for d in geometries {
            d.Type.0.hash(&mut h);
            d.Flags.0.hash(&mut h);
            if d.Type == D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES {
                // SAFETY: `d.Type` is `D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES`.
                let t = unsafe { d.Anonymous.Triangles };
                t.VertexFormat.0.hash(&mut h);
                t.VertexCount.hash(&mut h);
                t.IndexFormat.0.hash(&mut h);
                t.IndexCount.hash(&mut h);
                // The addresses may move in an update; the strides are part of the layout.
                t.VertexBuffer.StrideInBytes.hash(&mut h);
                (t.Transform3x4 != 0).hash(&mut h);
            } else if d.Type == D3D12_RAYTRACING_GEOMETRY_TYPE_PROCEDURAL_PRIMITIVE_AABBS {
                // SAFETY: `d.Type` is `D3D12_RAYTRACING_GEOMETRY_TYPE_PROCEDURAL_PRIMITIVE_AABBS`.
                let a = unsafe { d.Anonymous.AABBs };
                a.AABBCount.hash(&mut h);
                a.AABBs.StrideInBytes.hash(&mut h);
            }
        }
    }
    h.finish()
}

fn uav_barrier() -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: std::mem::ManuallyDrop::new(None) }),
        },
    }
}

fn uav_barrier_for(resource: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                // SAFETY: borrowed pointer; barrier does not release it (same as host::transition).
                pResource: unsafe { std::mem::transmute_copy(resource) },
            }),
        },
    }
}

/// Deduplicated resources that need a UAV barrier ahead of
/// `CopyRaytracingAccelerationStructure` and its accompanying positions-pool
/// copy dispatch in [`copied`]: always `from`, `dest` when distinct from `from`
/// (ordering against prior reads/writes to a reused destination buffer on the
/// same list), and `pool` when the positions copy dispatch runs (RAW/WAR on
/// `ready.copies._pool`).
fn pre_copy_uav_targets<T: Copy + Eq>(from: T, dest: T, pool: Option<T>) -> ([T; 3], usize) {
    let mut out = [from; 3];
    let mut len = 1;
    if dest != from {
        out[len] = dest;
        len += 1;
    }
    if let Some(p) = pool
        && !out[..len].contains(&p)
    {
        out[len] = p;
        len += 1;
    }
    (out, len)
}

// ---- our passes ----

/// A compute pass of ours.
struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

impl Pass {
    fn bind(&self, l: &HostList) {
        // SAFETY: an open list; the objects live as long as the process.
        unsafe {
            l.list.SetComputeRootSignature(&self.root);
            l.list.SetPipelineState(&self.pso);
        }
    }
}

/// Root parameters: `constants` constants at b0, then root SRVs and UAVs from register 0 each.
struct RootShape {
    constants: u32,
    srvs: u32,
    uavs: u32,
}

const DECODE_ROOT: RootShape = RootShape { constants: 5, srvs: 1, uavs: 1 };
const POSITIONS_ROOT: RootShape = RootShape { constants: 4, srvs: 1, uavs: 1 };
/// [`INSTANCES`]: the copies' offsets beside the table (t2), the instance array (u2).
const INSTANCES_ROOT: RootShape = RootShape { constants: 4, srvs: 3, uavs: 3 };
const TRIANGLES_ROOT: RootShape = RootShape { constants: 16, srvs: 3, uavs: 1 };
const COPY_ROOT: RootShape = RootShape { constants: 4, srvs: 0, uavs: 1 };

/// One of our passes, `source` compiled for a root signature of `shape`.
fn pass(device: &ID3D12Device, what: &str, source: &str, shape: &RootShape) -> Option<Pass> {
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; out pointers ours.
    let compiled = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if compiled.is_err() {
        let text = errors.map(|e| {
            // SAFETY: the blob's own bytes.
            let b = unsafe { std::slice::from_raw_parts(e.GetBufferPointer().cast::<u8>(), e.GetBufferSize()) };
            String::from_utf8_lossy(b).into_owned()
        });
        tracing::warn!(what, errors = text.unwrap_or_default(), "host ray tracing: a pass of ours does not compile");
        return None;
    }
    let code = code?;
    let mut params = vec![crate::host::root_param_constants(0, shape.constants)];
    params.extend((0..shape.srvs).map(|r| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, r)));
    params.extend((0..shape.uavs).map(|r| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, r)));
    let root = crate::host::root_signature_from_params(device, &params).ok()?;
    // SAFETY: the blob's own bytes; the root signature outlives the call.
    let pso = unsafe {
        let bytes = std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() },
            ..Default::default()
        })
    };
    match pso {
        Ok(pso) => Some(Pass { root, pso }),
        Err(e) => {
            tracing::warn!(what, error = %e, "host ray tracing: a pass of ours has no pipeline");
            None
        }
    }
}

/// The bytes [`DECODE`] writes for `triangles` triangles, on 256 bytes: 12 a pair.
fn decoded_indices(triangles: u32) -> u64 {
    (u64::from(triangles.div_ceil(2)) * 12).next_multiple_of(256)
}

/// The console's packed index buffer (DXGI format 53) as 16-bit
/// indices (R16_UINT, what the title's prebuilds are told; an index is one of the buffer's
/// 16-bit values), in triangle order, one pair of triangles a thread: the pair's six indices are
/// three whole dwords at 12 bytes a pair, so no two threads write one dword (a store to a
/// `RWByteAddressBuffer` is of dwords). The last pair of an odd count has a second triangle of
/// 0 0 0, past the build's index count. At `bias` bytes into t0: a 12-byte header (dword 0 bits
/// 16:0 the block records, dword 1 the triangle dwords), the 16-byte block records, a dword per
/// triangle (corners in bits 6:0, 13:7, 20:14, block in 31:21), then the 16-bit indices; a
/// block's base in indices is its record's dword 0 bit 14 << 16 | dword 1 bits 15:0. A triangle
/// past the triangle dwords is 0 0 0. `swap`: corners 0 and 2 change places (the geometry's
/// stride bit 15).
const DECODE: &str = r"
cbuffer C : register(b0) { uint triangles; uint swap; uint bias; uint limit; uint ib_bytes; };
ByteAddressBuffer ib : register(t0);
RWByteAddressBuffer outb : register(u0);
uint u16at(uint o) {
    uint a = bias + o;
    uint w = ib.Load(a & ~3u);
    return (w >> ((a & 2u) * 8u)) & 0xFFFFu;
}
uint3 corners(uint t, uint first, uint words, uint blocks, uint at) {
    if (t >= triangles || t >= words) return uint3(0u, 0u, 0u);
    uint tri = ib.Load(bias + first + 4u * t);
    bool bounded = ib_bytes != 0xFFFFFFFFu;
    uint id = tri >> 21;
    if (bounded && id >= blocks) return uint3(0u, 0u, 0u);
    uint2 rec = ib.Load2(bias + 12u + 16u * id);
    uint base = (((rec.x >> 14) & 1u) << 16) | (rec.y & 0xFFFFu);
    uint c0 = tri & 0x7Fu;
    uint c1 = (tri >> 7) & 0x7Fu;
    uint c2 = (tri >> 14) & 0x7Fu;
    if (swap != 0u) { uint c = c0; c0 = c2; c2 = c; }
    if (bounded) {
        uint max_off = 2u * (base + max(c0, max(c1, c2)));
        uint stream_bytes = ib_bytes - at;
        if (stream_bytes < 4u || (max_off & ~3u) > stream_bytes - 4u) return uint3(0u, 0u, 0u);
    }
    return uint3(u16at(at + 2u * (base + c0)), u16at(at + 2u * (base + c1)), u16at(at + 2u * (base + c2)));
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint p = id.x;
    if (2u * p >= triangles) return;
    uint blocks = ib.Load(bias) & 0x1FFFFu;
    uint words = ib.Load(bias + 4u);
    uint first = 12u + 16u * blocks;
    uint at = first + 4u * words;
    if (ib_bytes != 0xFFFFFFFFu && (first > ib_bytes || words > ((ib_bytes - first) >> 2))) {
        outb.Store3(12u * p, uint3(0u, 0u, 0u));
        return;
    }
    uint3 a = corners(2u * p, first, words, blocks, at);
    uint3 b = corners(2u * p + 1u, first, words, blocks, at);
    if (limit != 0u) {
        if (a.x >= limit || a.y >= limit || a.z >= limit) a = uint3(0u, 0u, 0u);
        if (b.x >= limit || b.y >= limit || b.z >= limit) b = uint3(0u, 0u, 0u);
    }
    outb.Store3(12u * p, uint3(a.x | (a.y << 16), a.z | (b.x << 16), b.y | (b.z << 16)));
}
";

/// `LARP_RT_DECODE_BOUNDS` (on unless `0` or `off`): [`DECODE`] also keeps its reads inside the
/// packed index buffer's copy (block id, triangle dwords, 16-bit stream). Off passes
/// `u32::MAX` as the length, which turns those checks off.
fn decode_bounds() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_RT_DECODE_BOUNDS"))
}

fn sane_inputs() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_RT_SANE_INPUTS").is_none_or(|v| v != "0"))
}

/// Whether a bottom level built with `flags` may later be updated in place:
/// asked for (`ALLOW_UPDATE`, bit 0) and not built from sanitized positions,
/// whose active triangles the card decides.
fn built_updatable(flags: u32, checked_positions: bool) -> bool {
    flags & 0x1 != 0 && !checked_positions
}

/// [`DECODE`]'s rule on the CPU (the pass's tests): a triangle with a corner at or past
/// `vertices` is 0 0 0. Pure.
#[cfg_attr(not(test), allow(dead_code))]
fn sane_triangle(t: [u32; 3], vertices: u32) -> [u32; 3] {
    if t.iter().any(|&i| i >= vertices) { [0; 3] } else { t }
}

/// [`POSITIONS`]' rule on the CPU (the pass's tests), on the bits: a position with a component
/// not finite or of size past 1e10 (`0x501502F9`) is a quiet NaN in all three. Pure.
#[cfg_attr(not(test), allow(dead_code))]
fn sane_position(p: [u32; 3]) -> [u32; 3] {
    if p.iter().any(|&b| b & 0x7FFF_FFFF > 0x5015_02F9) { [0x7FC0_0000; 3] } else { p }
}

/// Bytes of vertex format 16's header before the vertex buffer ([`POSITIONS`]).
const HEADER: u64 = 32;

/// [`POSITIONS`] on the CPU, for the report: one vertex (dwords `d0`, `d1`) with its geometry's
/// header (8 dwords).
#[cfg(feature = "diagnostics")]
fn quantised(header: &[u32; 8], d0: u32, d1: u32) -> [f64; 3] {
    let q = [d0 >> 8, ((d1 & 0xFFFF) << 8) | (d0 & 0xFF), d1 >> 16];
    let p: [f32; 3] = std::array::from_fn(|i| q[i] as f32 * f32::from_bits(header[4 + i]) + f32::from_bits(header[i]));
    let p = p.map(f64::from);
    match header[3] {
        0 => [p[2], p[1], p[0]],
        1 => [p[1], p[2], p[0]],
        _ => p,
    }
}

/// The console's vertex format 16, a quantised position of 8 bytes, as the console's builder
/// decodes it (`LeafRehydration` block 404), written as R32G32B32_FLOAT
/// for every vertex of a geometry, one vertex a thread. [`HEADER`] bytes before the vertex
/// buffer (at `bias` bytes into t0): the offset (3 floats) and a mode dword, then the scale (3
/// floats) at -16. A vertex is two dwords d0, d1 at the stride's step: a = d0 bits 31:8, b = d1
/// bits 15:0 << 8 | d0 bits 7:0, c = d1 bits 31:16, as unsigned integers;
/// p = (a, b, c) * scale + offset per component. The mode orders p's components as x, y, z:
/// 0 (p2, p1, p0), 1 (p1, p2, p0), any other (p0, p1, p2).
const POSITIONS: &str = r"
cbuffer C : register(b0) { uint vertices; uint stride; uint bias; uint sane; };
ByteAddressBuffer vb : register(t0);
RWByteAddressBuffer outb : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint v = id.x;
    if (v >= vertices) return;
    uint4 head = vb.Load4(bias);
    float3 offset = asfloat(head.xyz);
    float3 scale = asfloat(vb.Load3(bias + 16u));
    uint2 d = vb.Load2(bias + 32u + stride * v);
    float3 q = float3(float(d.x >> 8), float(((d.y & 0xFFFFu) << 8) | (d.x & 0xFFu)), float(d.y >> 16));
    float3 p = q * scale + offset;
    float3 o = head.w == 0u ? p.zyx : (head.w == 1u ? p.yzx : p);
    uint3 bits = asuint(o);
    if (sane != 0u) {
        uint3 m = bits & 0x7FFFFFFFu;
        if (m.x > 0x501502F9u || m.y > 0x501502F9u || m.z > 0x501502F9u) bits = uint3(0x7FC00000u, 0x7FC00000u, 0x7FC00000u);
    }
    outb.Store3(12u * v, bits);
}
";

/// The title's instance descriptions (64 bytes, the bottom level's title address at +56) with
/// that address replaced by its host structure's, found in the table of (title, host) pairs
/// sorted by title address, and with the flags byte (+55) cut to the four D3D12 instance flags
/// (the title's `rt_instance_flags_to_d3d12` can set 0xC0 there, which is no D3D12 flag). An instance whose structure is not there gets mask 0 and no
/// structure (it stays in its place, so instance indices do not move), and is counted.
///
/// Beside the table, a dword an entry (t2), the pool
/// offset of the entry's copy or [`NONE`]; instance i's goes to dword i of the instance array
/// (u2), [`NONE`] for an instance that names no bottom level or one with no host structure.
const INSTANCES: &str = r"
cbuffer C : register(b0) { uint count; uint entries; uint bias; uint unused; };
ByteAddressBuffer src : register(t0);
ByteAddressBuffer table : register(t1);
RWByteAddressBuffer outb : register(u0);
RWByteAddressBuffer misses : register(u1);
ByteAddressBuffer copies : register(t2);
RWByteAddressBuffer arrayb : register(u2);
bool before(uint2 a, uint2 b) { return a.y < b.y || (a.y == b.y && a.x < b.x); }
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint i = id.x;
    if (i >= count) return;
    uint at = bias + 64u * i;
    uint4 d0 = src.Load4(at);
    uint4 d1 = src.Load4(at + 16u);
    uint4 d2 = src.Load4(at + 32u);
    uint4 d3 = src.Load4(at + 48u);
    // Of the flags byte only the four D3D12 instance flags: the title's can hold 0xC0.
    d3.y &= 0x0FFFFFFFu;
    uint2 blas = d3.zw;
    uint copy = 4294967295u;
    if (blas.x != 0u || blas.y != 0u) {
        uint lo = 0u;
        uint hi = entries;
        while (lo < hi) {
            uint mid = (lo + hi) / 2u;
            if (before(table.Load2(16u * mid), blas)) lo = mid + 1u; else hi = mid;
        }
        bool found = false;
        if (lo < entries) {
            uint2 k = table.Load2(16u * lo);
            found = k.x == blas.x && k.y == blas.y;
        }
        if (found) {
            d3.zw = table.Load2(16u * lo + 8u);
            copy = copies.Load(4u * lo);
        } else {
            d3.x &= 0x00FFFFFFu;
            d3.zw = uint2(0u, 0u);
            uint was;
            misses.InterlockedAdd(0, 1u, was);
        }
    }
    outb.Store4(64u * i, d0);
    outb.Store4(64u * i + 16u, d1);
    outb.Store4(64u * i + 32u, d2);
    outb.Store4(64u * i + 48u, d3);
    arrayb.Store(4u * i, copy);
}
";

/// `LARP_RT_INSTANCE_SANITIZE` (default on; `0`/`off`/`false`/`no` restores
/// the old shader text): [`INSTANCES_SANITIZED`] replaces an instance's
/// non-finite or zero-row 3x4 transform with identity and clears its BLAS
/// reference instead of passing it to a top-level build. From VIvidia 3.0.0
/// (`63a9d38`, GPL-3.0-or-later).
fn instance_sanitize_from(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn instance_sanitize() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = instance_sanitize_from(std::env::var("LARP_RT_INSTANCE_SANITIZE").ok().as_deref());
        tracing::info!(
            on,
            "ray tracing: identity for invalid instance transforms (LARP_RT_INSTANCE_SANITIZE; 0/off/false/no restores the old pass)"
        );
        on
    })
}

const INSTANCES_SANITIZED: &str = r"
cbuffer C : register(b0) { uint count; uint entries; uint bias; uint unused; };
ByteAddressBuffer src : register(t0);
ByteAddressBuffer table : register(t1);
RWByteAddressBuffer outb : register(u0);
RWByteAddressBuffer misses : register(u1);
ByteAddressBuffer copies : register(t2);
RWByteAddressBuffer arrayb : register(u2);
bool before(uint2 a, uint2 b) { return a.y < b.y || (a.y == b.y && a.x < b.x); }
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint i = id.x;
    if (i >= count) return;
    uint at = bias + 64u * i;
    uint4 d0 = src.Load4(at);
    uint4 d1 = src.Load4(at + 16u);
    uint4 d2 = src.Load4(at + 32u);
    uint4 d3 = src.Load4(at + 48u);
    // Of the flags byte only the four D3D12 instance flags: the title's can hold 0xC0.
    d3.y &= 0x0FFFFFFFu;
    uint2 blas = d3.zw;
    uint copy = 4294967295u;
    float4 f0 = asfloat(d0);
    float4 f1 = asfloat(d1);
    float4 f2 = asfloat(d2);
    bool valid_xform = all(isfinite(f0)) && all(isfinite(f1)) && all(isfinite(f2))
        && any(f0.xyz != 0.0f) && any(f1.xyz != 0.0f) && any(f2.xyz != 0.0f);
    if (!valid_xform) {
        d0 = uint4(0x3f800000u, 0u, 0u, 0u);
        d1 = uint4(0u, 0x3f800000u, 0u, 0u);
        d2 = uint4(0u, 0u, 0x3f800000u, 0u);
        d3.x &= 0x00FFFFFFu;
        d3.zw = uint2(0u, 0u);
    } else if (blas.x != 0u || blas.y != 0u) {
        uint lo = 0u;
        uint hi = entries;
        while (lo < hi) {
            uint mid = (lo + hi) / 2u;
            if (before(table.Load2(16u * mid), blas)) lo = mid + 1u; else hi = mid;
        }
        bool found = false;
        if (lo < entries) {
            uint2 k = table.Load2(16u * lo);
            found = k.x == blas.x && k.y == blas.y;
        }
        if (found) {
            d3.zw = table.Load2(16u * lo + 8u);
            copy = copies.Load(4u * lo);
        } else {
            d3.x &= 0x00FFFFFFu;
            d3.zw = uint2(0u, 0u);
            uint was;
            misses.InterlockedAdd(0, 1u, was);
        }
    }
    outb.Store4(64u * i, d0);
    outb.Store4(64u * i + 16u, d1);
    outb.Store4(64u * i + 32u, d2);
    outb.Store4(64u * i + 48u, d3);
    arrayb.Store(4u * i, copy);
}
";

fn paired_triangles() -> String {
    format!("#define BATCH_COPIES 1\n{TRIANGLES}")
}

/// A bottom level's copy of its triangles' positions ([`Range`]), one geometry per row,
/// from the inputs its build reads: vertices at `vbias` bytes into t0 (stride, count, the DXGI
/// format the build takes: the decoded format 16 is R32G32B32_FLOAT), indices at `ibias` into
/// t1 (2 or 4 bytes; 0: none, the vertices in threes), the Transform3x4 at `tbias` into t2
/// (when `transform`), into u0 from the range's start. A vertex is decoded as D3D12 reads it:
/// UNORM n / (2^b - 1), SNORM max(n / (2^(b-1) - 1), -1), a two-component format's z 0, a
/// fourth component not read. An index past the vertices reads the last vertex (a root view
/// has no bounds). Thread 0 writes the geometry's dword of the header (and the first
/// geometry's the count, the last's the total); the threads step by `threads`.
const TRIANGLES: &str = r"
cbuffer C : register(b0) {
    uint base_triangles; uint base_first; uint base_geometry; uint geometries;
    uint format; uint stride; uint vertices; uint vbias;
    uint index_size; uint ibias; uint transform; uint tbias;
    uint threads; uint next_triangles; uint unused1; uint unused2;
};
ByteAddressBuffer vb : register(t0);
ByteAddressBuffer ib : register(t1);
ByteAddressBuffer tf : register(t2);
RWByteAddressBuffer outb : register(u0);
uint byte_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 3u) * 8u)) & 0xFFu; }
uint half_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu; }
float unorm16(uint h) { return float(h) / 65535.0; }
float snorm16(uint h) { return max(float(asint(h << 16u) >> 16) / 32767.0, -1.0); }
float unorm8(uint b) { return float(b) / 255.0; }
float snorm8(uint b) { return max(float(asint(b << 24u) >> 24) / 127.0, -1.0); }
float3 vertex(uint v) {
    uint a = vbias + stride * min(v, vertices - 1u);
    if (format == 6u) return asfloat(vb.Load3(a));
    if (format == 10u) return f16tof32(uint3(half_at(a), half_at(a + 2u), half_at(a + 4u)));
    if (format == 34u) return float3(f16tof32(uint2(half_at(a), half_at(a + 2u))), 0.0);
    if (format == 13u) return float3(snorm16(half_at(a)), snorm16(half_at(a + 2u)), snorm16(half_at(a + 4u)));
    if (format == 37u) return float3(snorm16(half_at(a)), snorm16(half_at(a + 2u)), 0.0);
    if (format == 11u) return float3(unorm16(half_at(a)), unorm16(half_at(a + 2u)), unorm16(half_at(a + 4u)));
    if (format == 35u) return float3(unorm16(half_at(a)), unorm16(half_at(a + 2u)), 0.0);
    if (format == 24u) {
        uint w = vb.Load(a);
        return float3(float(w & 0x3FFu), float((w >> 10) & 0x3FFu), float((w >> 20) & 0x3FFu)) / 1023.0;
    }
    if (format == 28u) return float3(unorm8(byte_at(a)), unorm8(byte_at(a + 1u)), unorm8(byte_at(a + 2u)));
    if (format == 31u) return float3(snorm8(byte_at(a)), snorm8(byte_at(a + 1u)), snorm8(byte_at(a + 2u)));
    if (format == 49u) return float3(unorm8(byte_at(a)), unorm8(byte_at(a + 1u)), 0.0);
    if (format == 51u) return float3(snorm8(byte_at(a)), snorm8(byte_at(a + 1u)), 0.0);
    return float3(0.0, 0.0, 0.0);
}
uint index_of(uint k, bool second) {
#ifdef BATCH_COPIES
    [branch] if (second) {
        uint a = tbias + index_size * k;
        uint value = tf.Load(a & ~3u);
        return index_size == 2u ? (value >> ((a & 2u) * 8u)) & 0xFFFFu : value;
    }
#endif
    if (index_size == 0u) return k;
    if (index_size == 2u) {
        uint a = ibias + 2u * k;
        return (ib.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu;
    }
    return ib.Load(ibias + 4u * k);
}
float3 placed(float3 p, float4 r0, float4 r1, float4 r2) {
    if (transform == 0u) return p;
    return float3(dot(r0.xyz, p) + r0.w, dot(r1.xyz, p) + r1.w, dot(r2.xyz, p) + r2.w);
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
#ifdef BATCH_COPIES
    bool second = id.y != 0u;
#else
    const bool second = false;
#endif
    uint triangles = second ? next_triangles : base_triangles;
    uint first = base_first + (second ? base_triangles : 0u);
    uint geometry = base_geometry + (second ? 1u : 0u);
    if (id.x == 0u) {
        if (geometry == 0u) outb.Store(0u, geometries);
        outb.Store(4u + 4u * geometry, first);
        if (geometry + 1u == geometries) outb.Store(8u + 4u * geometry, first + triangles);
    }
    float4 r0 = float4(0.0, 0.0, 0.0, 0.0);
    float4 r1 = float4(0.0, 0.0, 0.0, 0.0);
    float4 r2 = float4(0.0, 0.0, 0.0, 0.0);
    if (transform != 0u && id.x < triangles) {
        r0 = asfloat(tf.Load4(tbias));
        r1 = asfloat(tf.Load4(tbias + 16u));
        r2 = asfloat(tf.Load4(tbias + 32u));
    }
    uint area = 4u * (geometries + 2u);
    for (uint t = id.x; t < triangles; t += threads) {
        float3 p0 = placed(vertex(index_of(3u * t, second)), r0, r1, r2);
        float3 p1 = placed(vertex(index_of(3u * t + 1u, second)), r0, r1, r2);
        float3 p2 = placed(vertex(index_of(3u * t + 2u, second)), r0, r1, r2);
        uint at = area + 36u * (first + t);
        outb.Store3(at, asuint(p0));
        outb.Store3(at + 12u, asuint(p1));
        outb.Store3(at + 24u, asuint(p2));
    }
}
";

/// A range of the pool copied to another: `quads` 16-byte units from byte `source` to byte
/// `dest` of u0, the threads stepping by `threads`.
const COPY: &str = r"
cbuffer C : register(b0) { uint source; uint dest; uint quads; uint threads; };
RWByteAddressBuffer pool : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    for (uint q = id.x; q < quads; q += threads) {
        pool.Store4(dest + 16u * q, pool.Load4(source + 16u * q));
    }
}
";

// ---- what the report says of the structures the committed hits' samples name ----

/// A bottom level's geometry as the host built it.
#[cfg(feature = "diagnostics")]
#[derive(Clone)]
struct Geometry {
    vertex_format: u32,
    stride: u64,
    vertices: u32,
    /// The host's (a packed buffer: R16 after the decode).
    index_format: u32,
    indices: u32,
    transform: bool,
    /// From the title's packed format 53, decoded.
    packed: bool,
    /// From the title's quantised vertex format 16, decoded.
    quantised: bool,
    opaque: bool,
    source: Source,
}

/// Where a geometry's triangles are in title memory, as its build named them: what the report
/// needs to read one triangle again.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
struct Source {
    vertices_at: u64,
    indices_at: u64,
    /// 0: none.
    transform_at: u64,
    /// The low 15 bits, as the build masks it (bit 15 is `swap`).
    stride: u64,
    vertex_format: u32,
    /// The title's: 0 none, 57 R16, 42 R32, 53 packed.
    index_format: u32,
    /// Packed indices: corners 0 and 2 change places.
    swap: bool,
    vertices: u32,
    indices: u32,
}

/// How a bottom level's host structure was last made, and its geometries.
#[cfg(feature = "diagnostics")]
struct Made {
    how: String,
    geometries: Vec<Geometry>,
}

#[cfg(feature = "diagnostics")]
static MADE: Mutex<Option<HashMap<u64, Made>>> = Mutex::new(None);
/// Title addresses whose structure ended with its memory ([`released`]) and where none was
/// made since ([`put`]): an instance that names one ([`count_instances`]) is the title naming a
/// prebuilt structure after its resource's memory was taken back.
#[cfg(feature = "diagnostics")]
static ENDED: Mutex<Option<HashMap<u64, ()>>> = Mutex::new(None);
/// Top levels by title address: the instance descriptions as each of their last
/// [`KEPT_BUILDS`] builds read them, the last first. A top level is built every frame from
/// another instance list, so a sample's instance is looked for by its ID among these. The
/// samples are the first lanes after the report before cleared them, so their build is a
/// whole report interval back: about 65 frames in one run (a report every 5 s at 13 frames a
/// second), one build of a top level a frame.
#[cfg(feature = "diagnostics")]
static TOPS: Mutex<Option<HashMap<u64, std::collections::VecDeque<Arc<Vec<[u32; 16]>>>>>> = Mutex::new(None);
#[cfg(feature = "diagnostics")]
const KEPT_BUILDS: usize = 192;
/// The top level last bound to each (program, structure view).
#[cfg(feature = "diagnostics")]
static BOUND_TOPS: Mutex<Option<HashMap<(usize, u32), u64>>> = Mutex::new(None);

/// Opaque bits of rehydrated leaves, by [`leaf_flags`]:
/// structures read, their leaves, leaves whose opaque bit is set, leaves opaque whose geometry
/// is not, leaves not opaque whose geometry is, leaves naming a geometry past the call's,
/// structures not readable, structures whose leaf arrays lie in a buffer the card owns.
#[cfg(feature = "diagnostics")]
const L_STRUCTURES: usize = 0;
#[cfg(feature = "diagnostics")]
const L_LEAVES: usize = 1;
#[cfg(feature = "diagnostics")]
const L_OPAQUE: usize = 2;
#[cfg(feature = "diagnostics")]
const L_LEAF_ONLY: usize = 3;
#[cfg(feature = "diagnostics")]
const L_GEOMETRY_ONLY: usize = 4;
#[cfg(feature = "diagnostics")]
const L_NO_GEOMETRY: usize = 5;
#[cfg(feature = "diagnostics")]
const L_UNREADABLE: usize = 6;
#[cfg(feature = "diagnostics")]
const L_TAKEN: usize = 7;
/// [`L_STRUCTURES`].. since the last report (the report takes them) and since the start.
#[cfg(feature = "diagnostics")]
static LEAVES: [[AtomicU64; 8]; 2] = [const { [const { AtomicU64::new(0) }; 8] }; 2];
/// One line for each of the first [`MISMATCHED_KEPT`] structures with a leaf whose opaque bit
/// differs from its geometry's flag, and how many of them the report has said.
#[cfg(feature = "diagnostics")]
static MISMATCHED: Mutex<(Vec<String>, usize)> = Mutex::new((Vec::new(), 0));
#[cfg(feature = "diagnostics")]
const MISMATCHED_KEPT: usize = 8;
/// A leaf count above this is taken as a header misread.
#[cfg(feature = "diagnostics")]
const MOST_LEAVES: u32 = 1 << 22;

/// Counts the opaque bits of the leaves of the dehydrated source of the rehydrate description
/// at `desc` (the `i`th of its call; `cpu` the call's array of header CPU addresses, or 0)
/// against `job`'s geometries' flags as the host build takes them (`D3D12_RAYTRACING_GEOMETRY_
/// FLAG_OPAQUE`, [`geometry`]). The console's `LeafRehydration` stores each leaf's flags byte
/// as its node's flags, and its bit 0 is the node's opaque bit.
/// Where the DLL's Rehydrate takes them: the header at
/// `cpu[i]`, else at the source (desc +0x20); its +0xC the leaf count, its +0x34 the offset of
/// the leaf arrays from the source. Leaves in groups of 2048: group g's arrays at source +
/// [+0x34] + g * 0x20000, for n leaves: the geometry index (24 bits) of leaf l at 3l, its
/// flags byte at 3n + l. Read with [`peek`]'s reader: the report's reads, not the layer's.
#[cfg(feature = "diagnostics")]
fn leaf_flags(job: &Job, desc: u64, cpu: u64, i: u64) {
    let add = |k: usize, v: u64| {
        for c in &LEAVES {
            c[k].fetch_add(v, Ordering::Relaxed);
        }
    };
    let taken = |at: u64, len: usize| crate::regions::touches_taken(at as usize, len);
    let geometry_opaque: Vec<bool> = job.geometries.iter().map(|g| g.Flags.0 & 1 != 0).collect();
    let source = peek::<u64>(desc + 0x20).unwrap_or(0);
    let header = if cpu != 0 { peek::<u64>(cpu + 8 * i).unwrap_or(0) } else { source };
    if header != 0 && taken(header, 0x38) {
        add(L_TAKEN, 1);
        return;
    }
    let Some(h) = peek::<[u32; 14]>(header) else {
        add(L_UNREADABLE, 1);
        return;
    };
    let (leaves, base) = (h[3], h[13]);
    if source == 0 || leaves > MOST_LEAVES {
        add(L_UNREADABLE, 1);
        return;
    }
    let mut bytes = Vec::new();
    let (mut opaque, mut leaf_only, mut geometry_only, mut none) = (0u64, 0u64, 0u64, 0u64);
    for g in 0..leaves.div_ceil(2048) {
        let n = (leaves - g * 2048).min(2048) as usize;
        let at = source + u64::from(base) + u64::from(g) * 0x20000;
        if taken(at, 4 * n) {
            add(L_TAKEN, 1);
            return;
        }
        bytes.resize(4 * n, 0);
        if !crate::host::read_title(at as *const u8, &mut bytes) {
            add(L_UNREADABLE, 1);
            return;
        }
        for l in 0..n {
            let geometry = u32::from_le_bytes([bytes[3 * l], bytes[3 * l + 1], bytes[3 * l + 2], 0]);
            let leaf = bytes[3 * n + l] & 1 != 0;
            opaque += u64::from(leaf);
            match geometry_opaque.get(geometry as usize) {
                None => none += 1,
                Some(&g) if g != leaf => {
                    if leaf {
                        leaf_only += 1;
                    } else {
                        geometry_only += 1;
                    }
                }
                Some(_) => {}
            }
        }
    }
    add(L_STRUCTURES, 1);
    add(L_LEAVES, u64::from(leaves));
    add(L_OPAQUE, opaque);
    add(L_LEAF_ONLY, leaf_only);
    add(L_GEOMETRY_ONLY, geometry_only);
    add(L_NO_GEOMETRY, none);
    if leaf_only + geometry_only > 0 {
        let mut m = MISMATCHED.lock().unwrap_or_else(|e| e.into_inner());
        if m.0.len() < MISMATCHED_KEPT {
            m.0.push(format!(
                "    structure {:#x}: {} geometries ({} opaque), {leaves} leaves ({opaque} opaque), {} differ from their \
                 geometry's flag: {leaf_only} leaf opaque and geometry not, {geometry_only} geometry opaque and leaf \
                 not; {none} name no geometry",
                job.dest,
                geometry_opaque.len(),
                geometry_opaque.iter().filter(|&&o| o).count(),
                leaf_only + geometry_only,
            ));
        }
    }
}

/// `f` on one of the maps above (taken after [`map`]'s lock where both are held).
#[cfg(feature = "diagnostics")]
fn with<K, V, R>(m: &Mutex<Option<HashMap<K, V>>>, f: impl FnOnce(&mut HashMap<K, V>) -> R) -> R {
    f(m.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// The samples of the committed hits of site `n` (ordinal, a site with a candidate body; `k`
/// its view's place in program `program`, `label` its name in the report) as report lines,
/// from the counts buffer's mapping `counts` (whose sample count it clears). Under each hit:
/// the instance it names, found by its ID among the kept top-level builds ([`find`]), and its
/// triangle checked against title memory ([`check`]); then what the layer knows of each
/// instance found.
#[cfg(feature = "diagnostics")]
fn samples(counts: *mut u32, program: usize, hash: u64, n: usize, k: usize, label: &str) -> Vec<String> {
    use larp_shader::emit::sites::{SAMPLE_DWORDS, SAMPLE_SITES, SAMPLES_AT, SAMPLES_KEPT, SITE_SAMPLES};
    if n as u32 >= SAMPLE_SITES {
        return Vec::new();
    }
    let area = (SAMPLES_AT + n as u32 * SITE_SAMPLES) as usize;
    // SAFETY: the mapping holds COUNT_DWORDS dwords, the site's area among them.
    let dword = |i: usize| unsafe { counts.add(i).read_volatile() };
    let f = |w: u32| f32::from_bits(w);
    let bound = with(&BOUND_TOPS, |m| m.get(&(program, k as u32)).copied());
    let mut lines = Vec::new();
    // The instances found, with the geometry the sample names.
    let mut named: Vec<(Found, u32)> = Vec::new();
    let first = area + 1;
    let seen = dword(area);
    let records = seen.min(SAMPLES_KEPT) as usize;
    if seen > 0 {
        lines.push(format!("    {hash:016x} {label}, committed hit: {seen} lanes, the first {records}:"));
    }
    for r in 0..records {
        let w: Vec<u32> = (0..SAMPLE_DWORDS as usize).map(|i| dword(first + r * SAMPLE_DWORDS as usize + i)).collect();
        lines.push(format!(
            "      origin ({}, {}, {}) direction ({}, {}, {}) t min {} t max {}; query: t {} instance index {} ID {} \
             geometry {} primitive {} {} face",
            f(w[0]),
            f(w[1]),
            f(w[2]),
            f(w[3]),
            f(w[4]),
            f(w[5]),
            f(w[6]),
            f(w[7]),
            f(w[8]),
            w[9],
            w[10],
            w[11],
            w[12],
            if w[13] != 0 { "front" } else { "back" }
        ));
        let (index, id, geometry) = (w[9], w[10], w[11]);
        let Some(found) = find(bound, index, id) else {
            lines.push(format!("        instance index {index} ID {id}: no kept build of a top level has that ID at that index"));
            continue;
        };
        lines.push(format!("        instance index {index} ID {id}: {}; {}", found.at(), check(&found, &w)));
        if !named.iter().any(|(n, g)| n.top == found.top && n.back == found.back && n.index == index && *g == geometry) {
            named.push((found, geometry));
        }
    }
    // (a count of 0 again: the next lanes are kept)
    // SAFETY: as above.
    unsafe { counts.add(area).write_volatile(0) };
    if named.is_empty() {
        return lines;
    }
    lines.push(match bound {
        Some(top) => format!("      top level last bound to this view: {top:#x}"),
        None => "      (no top level bound to this site's view is known)".to_owned(),
    });
    for (found, geometry) in named {
        let d = found.d;
        let bottom = u64::from(d[14]) | u64::from(d[15]) << 32;
        let rows: Vec<String> = (0..3)
            .map(|r| format!("({}, {}, {}, {})", f(d[4 * r]), f(d[4 * r + 1]), f(d[4 * r + 2]), f(d[4 * r + 3])))
            .collect();
        lines.push(format!(
            "      instance {} ({}): transform {}; ID {} mask {:#x} contribution {} flags {:#x}; bottom level {bottom:#x}",
            found.index,
            found.at(),
            rows.join(" "),
            d[12] & 0xFF_FFFF,
            d[12] >> 24,
            d[13] & 0xFF_FFFF,
            d[13] >> 24,
        ));
        let Some(m) = with(&MADE, |m| m.get(&bottom).map(|m| (m.how.clone(), m.geometries.clone()))) else {
            lines.push("        bottom level: no host structure is known at that address".to_owned());
            continue;
        };
        let m = Made { how: m.0, geometries: m.1 };
        let g = match m.geometries.get(geometry as usize) {
            Some(g) => format!(
                "geometry {geometry}: vertex format {}{} stride {} vertices {}, index format {}{} indices {}, {}, {}; in \
                 title memory: vertices at {:#x}, indices at {:#x} (format {}{}), transform {}",
                g.vertex_format,
                if g.quantised { " (decoded from the quantised format 16)" } else { "" },
                g.stride,
                g.vertices,
                g.index_format,
                if g.packed { " (decoded from the packed format)" } else { "" },
                g.indices,
                if g.transform { "a Transform3x4" } else { "no transform" },
                if g.opaque { "opaque" } else { "not opaque" },
                g.source.vertices_at,
                g.source.indices_at,
                g.source.index_format,
                if g.source.swap { ", corners 0 and 2 swapped" } else { "" },
                if g.source.transform_at != 0 { format!("at {:#x}", g.source.transform_at) } else { "none".to_owned() },
            ),
            None => format!("geometry {geometry}: not among them"),
        };
        lines.push(format!("        bottom level: {}, {} geometries; {g}", m.how, m.geometries.len()));
    }
    lines
}

/// A sample's instance as a kept top-level build describes it.
#[cfg(feature = "diagnostics")]
struct Found {
    top: u64,
    /// Builds before the top level's last (0: the last).
    back: usize,
    /// Of the top level's kept builds, those with the sample's ID at that index.
    with_id: usize,
    /// Those all describe the instance alike, so which of them the sample saw does not matter.
    alike: bool,
    kept: usize,
    index: u32,
    /// The top level is the one last bound to the sample's view.
    bound: bool,
    /// The instance's description as that build read it.
    d: [u32; 16],
}

#[cfg(feature = "diagnostics")]
impl Found {
    /// Which build it is, for the report.
    fn at(&self) -> String {
        format!(
            "{} of top level {:#x}{} ({} of its {} kept builds have that ID there{})",
            if self.back == 0 { "the last build".to_owned() } else { format!("{} builds before the last", self.back) },
            self.top,
            if self.bound { "" } else { ", not the one last bound to this view" },
            self.with_id,
            self.kept,
            if self.with_id < 2 {
                ""
            } else if self.alike {
                ", all with the same description"
            } else {
                ", not all with the same description"
            },
        )
    }
}

/// The latest kept build with instance ID `id` at instance index `index`: among the builds of
/// the top level last bound to the view (`bound`) first, then among the other top levels'.
#[cfg(feature = "diagnostics")]
fn find(bound: Option<u64>, index: u32, id: u32) -> Option<Found> {
    with(&TOPS, |m| {
        let mut others: Vec<u64> = m.keys().copied().filter(|&t| Some(t) != bound).collect();
        others.sort_unstable();
        bound.into_iter().chain(others).find_map(|top| {
            let builds = m.get(&top)?;
            let at = |b: &Arc<Vec<[u32; 16]>>| b.get(index as usize).filter(|d| d[12] & 0xFF_FFFF == id).copied();
            let (back, d) = builds.iter().enumerate().find_map(|(i, b)| at(b).map(|d| (i, d)))?;
            Some(Found {
                top,
                back,
                with_id: builds.iter().filter(|b| at(*b).is_some()).count(),
                alike: builds.iter().filter_map(at).all(|other| other == d),
                kept: builds.len(),
                index,
                bound: Some(top) == bound,
                d,
            })
        })
    })
}

/// A query hit's triangle (sample record `w`) read from title memory, placed by its geometry's
/// Transform3x4 and by the found instance's transform, and the sample's ray intersected with
/// it on the CPU in double precision, beside the query's t and face. Title memory now is not
/// necessarily what the build read (a structure may have been rebuilt since, or its buffers
/// reused); the bottom level's geometries are those of its last build.
#[cfg(feature = "diagnostics")]
fn check(found: &Found, w: &[u32]) -> String {
    let f = |i: usize| f64::from(f32::from_bits(w[i]));
    let (geometry, primitive) = (w[11], w[12]);
    let bottom = u64::from(found.d[14]) | u64::from(found.d[15]) << 32;
    let source = with(&MADE, |m| m.get(&bottom).map(|m| m.geometries.get(geometry as usize).map(|g| g.source)));
    let source = match source {
        None => return format!("triangle: no host structure is known at the bottom level's address {bottom:#x}"),
        Some(None) => return format!("triangle: geometry {geometry} is not among the bottom level's"),
        Some(Some(s)) => s,
    };
    let (indices, v) = match triangle(&source, primitive) {
        Ok(t) => t,
        Err(e) => return format!("triangle (geometry {geometry} primitive {primitive}): {e}"),
    };
    let instance: [f64; 12] = std::array::from_fn(|i| f64::from(f32::from_bits(found.d[i])));
    let world = v.map(|p| apply(&instance, p));
    let (o, d, t_min, t_max) = ([f(0), f(1), f(2)], [f(3), f(4), f(5)], f(6), f(7));
    let cpu = match intersect(o, d, world) {
        None => "no intersection".to_owned(),
        Some((t, b1, b2, clockwise)) => {
            // D3D12 decides the face in object space: an instance transform that mirrors does
            // not turn it round; the instance flag TRIANGLE_FRONT_COUNTERCLOCKWISE (0x2) does.
            let front = clockwise ^ (det3(&instance) < 0.0) ^ (found.d[13] >> 24 & 2 != 0);
            format!(
                "t {t:.6}{} (barycentrics {b1:.4}, {b2:.4}) {} face",
                if t < t_min || t > t_max { ", outside t min..t max" } else { "" },
                if front { "front" } else { "back" }
            )
        }
    };
    let p = |p: [f64; 3]| format!("({:.4}, {:.4}, {:.4})", p[0], p[1], p[2]);
    format!(
        "triangle (geometry {geometry} primitive {primitive}, indices {} {} {}; world-space vertices from title memory \
         as it holds them now) {} {} {}; CPU: {cpu}; query: t {} {} face",
        indices[0],
        indices[1],
        indices[2],
        p(world[0]),
        p(world[1]),
        p(world[2]),
        f32::from_bits(w[8]),
        if w[13] != 0 { "front" } else { "back" },
    )
}

/// Reads a `T` of title memory for the report, with no count of a read inside a buffer the
/// card owns: the count is of the layer's reads, and this one is the report's.
#[cfg(feature = "diagnostics")]
fn peek<T: Copy + Default>(at: u64) -> Option<T> {
    if at == 0 {
        return None;
    }
    let mut v = T::default();
    // SAFETY: `v` is plain data of that many bytes.
    let bytes = unsafe { std::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), size_of::<T>()) };
    crate::host::read_title(at as *const u8, bytes).then_some(v)
}

/// Triangle `p` of a geometry from title memory: its three indices and its vertices in the
/// bottom level's space (the geometry's Transform3x4 applied), or what failed.
#[cfg(feature = "diagnostics")]
fn triangle(s: &Source, p: u32) -> Result<([u32; 3], [[f64; 3]; 3]), String> {
    let triangles = if s.index_format == 0 { s.vertices / 3 } else { s.indices / 3 };
    if p >= triangles {
        return Err(format!("primitive {p} is past the geometry's {triangles} triangles"));
    }
    let unreadable = |at: u64| format!("indices at {at:#x} not readable");
    let i: [u32; 3] = match s.index_format {
        0 => [3 * p, 3 * p + 1, 3 * p + 2],
        57 => {
            let at = s.indices_at + 6 * u64::from(p);
            peek::<[u16; 3]>(at).ok_or_else(|| unreadable(at))?.map(u32::from)
        }
        42 => {
            let at = s.indices_at + 12 * u64::from(p);
            peek::<[u32; 3]>(at).ok_or_else(|| unreadable(at))?
        }
        53 => packed(s, p)?,
        other => return Err(format!("index format {other} not decoded")),
    };
    if component(s.vertex_format).is_none() {
        return Err(format!("vertex format {} not decoded", s.vertex_format));
    }
    // Format 16: its header, before the vertices ([`POSITIONS`]).
    let header = if s.vertex_format == 16 {
        let at = s.vertices_at.saturating_sub(HEADER);
        Some(peek::<[u32; 8]>(at).ok_or_else(|| format!("the format 16 header at {at:#x} not readable"))?)
    } else {
        None
    };
    let mut v = [[0.0; 3]; 3];
    for (c, &x) in i.iter().enumerate() {
        if x >= s.vertices {
            return Err(format!("indices {i:?}: {x} is past the geometry's {} vertices", s.vertices));
        }
        let at = s.vertices_at + s.stride * u64::from(x);
        let mut b = [0u8; 12];
        if at == 0 || !crate::host::read_title(at as *const u8, &mut b[..vertex_bytes(s.vertex_format) as usize]) {
            return Err(format!("indices {i:?}: vertex {x} at {at:#x} not readable"));
        }
        v[c] = match &header {
            Some(h) => {
                let d = |k: usize| u32::from_le_bytes([b[4 * k], b[4 * k + 1], b[4 * k + 2], b[4 * k + 3]]);
                quantised(h, d(0), d(1))
            }
            None => position(s.vertex_format, &b)
                .ok_or_else(|| format!("vertex format {} not decoded", s.vertex_format))?,
        };
    }
    if s.transform_at != 0 {
        let t = peek::<[f32; 12]>(s.transform_at)
            .ok_or_else(|| format!("the Transform3x4 at {:#x} not readable", s.transform_at))?;
        let m = t.map(f64::from);
        v = v.map(|x| apply(&m, x));
    }
    Ok((i, v))
}

/// Triangle `p` of a packed index buffer (format 53) from title memory, decoded as [`DECODE`]
/// decodes it, with the corner swap.
#[cfg(feature = "diagnostics")]
fn packed(s: &Source, p: u32) -> Result<[u32; 3], String> {
    let ib = s.indices_at;
    let unreadable = |at: u64| format!("packed indices: {at:#x} not readable");
    let [head, words] = peek::<[u32; 2]>(ib).ok_or_else(|| unreadable(ib))?;
    if p >= words {
        return Err(format!(
            "primitive {p} is past the packed buffer's {words} triangle dwords (decoded as 0 0 0, an inactive triangle)"
        ));
    }
    let first = ib + 12 + 16 * u64::from(head & 0x1_FFFF);
    let tri_at = first + 4 * u64::from(p);
    let tri = peek::<u32>(tri_at).ok_or_else(|| unreadable(tri_at))?;
    let record_at = ib + 12 + 16 * u64::from(tri >> 21);
    let record = peek::<[u32; 2]>(record_at).ok_or_else(|| unreadable(record_at))?;
    let base = u64::from((((record[0] >> 14) & 1) << 16) | (record[1] & 0xFFFF));
    let at = first + 4 * u64::from(words);
    let mut c = [tri & 0x7F, (tri >> 7) & 0x7F, (tri >> 14) & 0x7F];
    if s.swap {
        c.swap(0, 2);
    }
    let mut i = [0u32; 3];
    for (k, corner) in c.into_iter().enumerate() {
        let a = at + 2 * (base + u64::from(corner));
        i[k] = u32::from(peek::<u16>(a).ok_or_else(|| unreadable(a))?);
    }
    Ok(i)
}

/// A vertex position of a format [`component`] takes but 16 ([`quantised`]), from its bytes: x,
/// y, z, with D3D12's third component 0 for a two-component format (a fourth is not read).
#[cfg(feature = "diagnostics")]
fn position(format: u32, b: &[u8; 12]) -> Option<[f64; 3]> {
    let u16at = |i: usize| u16::from_le_bytes([b[2 * i], b[2 * i + 1]]);
    let float = |i: usize| f64::from(f32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]));
    let float16 = |i: usize| half(u16at(i));
    let unorm16 = |i: usize| f64::from(u16at(i)) / 65535.0;
    let snorm16 = |i: usize| (f64::from(u16at(i) as i16) / 32767.0).max(-1.0);
    let unorm8 = |i: usize| f64::from(b[i]) / 255.0;
    let snorm8 = |i: usize| (f64::from(b[i] as i8) / 127.0).max(-1.0);
    let (n, c): (usize, &dyn Fn(usize) -> f64) = match format {
        6 => (3, &float),
        10 => (3, &float16),
        34 => (2, &float16),
        13 => (3, &snorm16),
        37 => (2, &snorm16),
        11 => (3, &unorm16),
        35 => (2, &unorm16),
        28 => (3, &unorm8),
        49 => (2, &unorm8),
        31 => (3, &snorm8),
        51 => (2, &snorm8),
        24 => {
            let w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            return Some([0, 10, 20].map(|s| f64::from((w >> s) & 0x3FF) / 1023.0));
        }
        _ => return None,
    };
    Some(std::array::from_fn(|i| if i < n { c(i) } else { 0.0 }))
}

/// An IEEE half.
#[cfg(feature = "diagnostics")]
fn half(h: u16) -> f64 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((h >> 10) & 0x1F);
    let mantissa = f64::from(h & 0x3FF);
    sign * match exponent {
        0 => mantissa * 2f64.powi(-24),
        31 if mantissa == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        e => (1.0 + mantissa / 1024.0) * 2f64.powi(e - 15),
    }
}

/// A 3x4 row-major affine transform applied to `p`.
#[cfg(feature = "diagnostics")]
fn apply(m: &[f64; 12], p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[4 * r] * p[0] + m[4 * r + 1] * p[1] + m[4 * r + 2] * p[2] + m[4 * r + 3])
}

/// The determinant of a 3x4 transform's 3x3 part.
#[cfg(feature = "diagnostics")]
fn det3(m: &[f64; 12]) -> f64 {
    dot([m[0], m[1], m[2]], cross([m[4], m[5], m[6]], [m[8], m[9], m[10]]))
}

#[cfg(feature = "diagnostics")]
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[cfg(feature = "diagnostics")]
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(feature = "diagnostics")]
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The ray `o + t d` against triangle `v` (Moller-Trumbore): t, the barycentrics of vertices
/// 1 and 2, and whether the corners run clockwise seen along the ray (D3D12's front face, in
/// its left-handed space, before the instance's flags); `None` where the ray's line passes
/// outside the triangle or along its plane.
#[cfg(feature = "diagnostics")]
fn intersect(o: [f64; 3], d: [f64; 3], v: [[f64; 3]; 3]) -> Option<(f64, f64, f64, bool)> {
    let (e1, e2) = (sub(v[1], v[0]), sub(v[2], v[0]));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det == 0.0 {
        return None;
    }
    let s = sub(o, v[0]);
    let b1 = dot(s, p) / det;
    let q = cross(s, e1);
    let b2 = dot(d, q) / det;
    if !(0.0..=1.0).contains(&b1) || b2 < 0.0 || b1 + b2 > 1.0 {
        return None;
    }
    // det = -d . (e1 x e2): positive when the corners run clockwise seen along d.
    Some((dot(e2, q) / det, b1, b2, det > 0.0))
}

// ---- the report ----

/// The positions' line of the report: the pool, the copies and arrays in
/// it, what was written, and what a replacement that reads positions counted
/// ([`POSITION_COUNTS_AT`], `delta` the counts buffer's dwords since the last report).
#[cfg(feature = "diagnostics")]
fn positions_report(frames: f64, delta: &[u32]) {
    let x: Vec<u64> = POS.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let per = |i: usize| x[i] as f64 / frames;
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    let Some((size, used, most, copies, copy_bytes, triangles, arrays, array_bytes)) = ranges()
        .as_ref()
        .map(|p| (p.size, p.used, p.most, p.copies, p.copy_bytes, p.triangles, p.arrays, p.array_bytes))
    else {
        return;
    };
    let d = |i: u32| delta.get((POSITION_COUNTS_AT + i) as usize).copied().unwrap_or(0);
    let blocks: Vec<String> = ["site 1", "sites 2 and 5", "site 3", "sites 4 and 6"]
        .iter()
        .enumerate()
        .map(|(b, name)| {
            let b = 3 * b as u32;
            format!(
                "{name}: lanes {:.0}, with positions {:.0}, normals of length 0 {:.0}",
                f64::from(d(b)) / frames,
                f64::from(d(b + 1)) / frames,
                f64::from(d(b + 2)) / frames
            )
        })
        .collect();
    tracing::debug!(
        "  host ray tracing, vertex positions: pool {:.0} MB, {:.1} MB in use, at most {:.1} \
         MB; copies alive {copies} ({:.1} MB, {triangles} triangles), instance arrays alive {arrays} ({:.2} MB); per \
         frame: copies written {:.2} (in their own range again {:.2}) with {:.0} triangles, copies of a copy {:.2}, \
         copies refused (no room) {:.2}, instance arrays written {:.2}, arrays refused (no room: no host top level) \
         {:.2}, arrays made anew at another place for a top level that had one {:.2} (must be 0); instances whose bottom level has a copy {:.1}, whose bottom level has a host structure without one \
         {:.1}; read by replacements, lanes per frame: {}; at the facing test {:.0}, passing it {:.0}",
        mb(size),
        mb(used),
        mb(most),
        mb(copy_bytes),
        mb(array_bytes),
        per(X_WRITTEN),
        per(X_IN_PLACE),
        per(X_TRIANGLES),
        per(X_COPIED),
        per(X_REFUSED),
        per(X_ARRAYS),
        per(X_ARRAYS_REFUSED),
        per(X_ARRAYS_MOVED),
        per(X_WITH),
        per(X_WITHOUT),
        blocks.join("; "),
        f64::from(d(12)) / frames,
        f64::from(d(13)) / frames,
    );
}

/// Counter values at the last report: the sites' cells, instance misses.
#[cfg(feature = "diagnostics")]
static LAST: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// The title's failed allocations of structure memory at the last report.
#[cfg(feature = "diagnostics")]
static FAILURES_SEEN: AtomicU64 = AtomicU64::new(0);

/// The report's lines (diagnostics): what the hooks built, refused and bound, and the counts
/// of the sites with a candidate body.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    let c: Vec<u64> = C.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let pc: Vec<Vec<u64>> = P.iter().map(|p| p.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect()).collect();
    let declared = std::mem::take(&mut *DECLARED.lock().unwrap_or_else(|e| e.into_inner()));
    let per = |i: usize| c[i] as f64 / frames;
    let tier = TIER.load(Ordering::Relaxed);
    let Some(ready) = made() else {
        tracing::debug!(
            "  host ray tracing: not running (builder hooked {}, tier {}.{}); prebuilds answered by the console \
             library per frame {:.2}",
            crate::bvh::hooked(),
            tier / 10,
            tier % 10,
            per(C_PREBUILD_CONSOLE),
        );
        return;
    };
    let (alive, bytes, tops) = map_read().as_ref().map_or((0, 0, 0), |m| {
        (m.len(), m.values().map(|s| s.size).sum::<u64>(), m.values().filter(|s| s.top).count())
    });
    let refused: Vec<String> = Refusal::ALL
        .iter()
        .enumerate()
        .filter(|(i, _)| c[C_REFUSED + i] > 0)
        .map(|(i, r)| format!("{} {:.2}", r.name(), per(C_REFUSED + i)))
        .collect();
    // SAFETY: the counts buffer's mapping, COUNTS_DWORDS dwords; shaders add to it while it
    // is read (a count may be one behind).
    let now: Vec<u32> = unsafe {
        std::slice::from_raw_parts(ready.counts_data as *const u32, COUNTS_DWORDS as usize).to_vec()
    };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.len() != now.len() {
        *last = vec![0; now.len()];
    }
    let delta: Vec<u32> = now.iter().zip(last.iter()).map(|(n, l)| n.wrapping_sub(*l)).collect();
    *last = now;
    let misses = delta[larp_shader::emit::sites::RT_COUNTS as usize];
    let leaves: Vec<u64> = LEAVES[0].iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let all: Vec<u64> = LEAVES[1].iter().map(|v| v.load(Ordering::Relaxed)).collect();
    let lp = |k: usize| format!("{:.1} ({})", leaves[k] as f64 / frames, all[k]);
    tracing::debug!(
        "  host ray tracing (tier {}.{}), per frame: made PREFER_FAST_TRACE by LARP_RT_FAST_TRACE {:.2}, builds {:.2}, updates {:.2}, top-level builds \
         {:.2} (the table of the bottom levels made again {:.2} times), rehydrates {:.2}, copies {:.2}, rehydrates in the range of the structure they replace {:.2}, packed index buffers decoded {:.2}, quantised \
         (format 16) geometries decoded {:.2} with {:.0} vertices; updates without a structure (full builds) {:.2}, \
         copies without a source {:.2}; refused: {}; instances naming no host structure {:.1}; structures alive \
         {alive} ({tops} top levels), {:.1} MB; the layer's scratch (rehydrates) at most {:.1} MB a call; frees {:.2} of a structure, {:.2} \
         of other memory; no buffer {:.2}, not one of our lists {:.2}; rehydrated leaves' opaque bit against \
         their geometry's flag, per frame (since the start): structures read {}, leaves {}, opaque {}, differing \
         {} of which leaf opaque and geometry not {} and geometry opaque and leaf not {}, naming no geometry {}; \
         structures not read: unreadable {}, in a buffer the card owns {}",
        tier / 10,
        tier % 10,
        per(C_FAST_TRACE),
        per(C_BUILDS),
        per(C_UPDATES),
        per(C_TOPS),
        TABLES.swap(0, Ordering::Relaxed) as f64 / frames,
        per(C_REHYDRATES),
        per(C_COPIES),
        per(C_IN_PLACE),
        per(C_DECODED),
        per(C_POSITIONS),
        per(C_POSITION_VERTICES),
        per(C_UPDATE_WITHOUT),
        per(C_COPY_WITHOUT),
        if refused.is_empty() { "none".to_owned() } else { refused.join(", ") },
        f64::from(misses) / frames,
        bytes as f64 / (1 << 20) as f64,
        SCRATCH_MOST.load(Ordering::Relaxed) as f64 / (1 << 20) as f64,
        per(C_FREED),
        per(C_FREED_OTHER),
        per(C_NO_MEMORY),
        per(C_NO_LIST),
        lp(L_STRUCTURES),
        lp(L_LEAVES),
        lp(L_OPAQUE),
        format!(
            "{:.1} ({})",
            (leaves[L_LEAF_ONLY] + leaves[L_GEOMETRY_ONLY]) as f64 / frames,
            all[L_LEAF_ONLY] + all[L_GEOMETRY_ONLY]
        ),
        lp(L_LEAF_ONLY),
        lp(L_GEOMETRY_ONLY),
        lp(L_NO_GEOMETRY),
        lp(L_UNREADABLE),
        lp(L_TAKEN),
    );
    {
        let (leases, leased, slabs, slab_bytes, own) = slab_counts();
        let [memo_hit, memo_miss, memo_evict] = opt::memo_counts();
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, prebuilt structures (rehydrated, ended with their memory): ranges held {leases} ({:.1} MB) \
             in {slabs} buffers of the layer's ({:.1} MB; of them {own} of one structure); per frame: buffers made \
             {:.2}, released {:.2}; structures ended with their memory {:.2} (of them in no such buffer {:.2}); \
             rehydrates at an address where a structure stands {:.2}; instances of top-level builds naming a \
             structure ended with its memory {:.2} (must be 0); prebuild memo: {memo_hit} hit, {memo_miss} miss, {memo_evict} evicted",
            mb(leased),
            mb(slab_bytes),
            per(C_SLABS_MADE),
            per(C_SLABS_RELEASED),
            per(C_ENDED_WITH_MEMORY),
            per(C_ENDED_UNLEASED),
            per(C_REHYDRATE_OVER),
            per(C_NAMED_ENDED),
        );
    }
    {
        let t: [u64; 3] = std::array::from_fn(|i| TRANSFORM_CHECK[i].swap(0, Ordering::Relaxed));
        let check = format!(
            "checked at the list's submission: the same as at the call {:.1}, changed since the call {:.1} (must be \
             0), not readable {:.1}",
            t[T_SAME] as f64 / frames,
            t[T_CHANGED] as f64 / frames,
            t[T_UNREADABLE] as f64 / frames
        );
        tracing::debug!(
            "  host ray tracing, geometry transforms per frame: {:.1} put in the lists' upload memory as the title's \
             bytes at its build and rehydrate calls ({:.1} KB); {check}",
            per(C_TRANSFORMS),
            per(C_TRANSFORMS) * 48.0 / 1024.0,
        );
    }
    let [host_slots, empty_slots, retired, run, unready, dispatches, none_shown] = heap_counts();
    tracing::debug!(
        "  host ray tracing: structures in view-heap slots (since the start): slots showing a host top level \
         {host_slots}, the empty one {empty_slots}; made while the host side was not ready {unready}; remakes after \
         a build retired {retired}, run {run}; dispatches of programs that pick structures from the heap \
         {dispatches}, with no slot showing one {none_shown}"
    );
    {
        let mut unbuilt = std::mem::take(&mut *UNBUILT.lock().unwrap_or_else(|e| e.into_inner()));
        unbuilt.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let walks = {
            let text: Vec<String> = unbuilt.iter().map(|u| format!("{} {:.2}", u.0, u.1 as f64 / frames)).collect();
            if text.is_empty() { "none".to_owned() } else { text.join(", ") }
        };
        let mb = |i: usize| c[i] as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, the title's calls per frame: builds {:.2}, rehydrates {:.2}, copies {:.2}; \
             compaction copies {:.2} \
             ({:.2} MB compacted to {:.2} MB over these frames), compaction copies made as clones: source without \
             ALLOW_COMPACTION {:.2}, its compacted size not read back yet {:.2}; updates of a structure whose update \
             before left another compacted size than its build's {:.2} (taken to be 0); copies of another mode {:.2}; the \
             title's asks for a compacted size {:.2}, given (copied into its readback) {:.2}, not given: structure \
             without ALLOW_COMPACTION {:.2}, no post-build buffer {:.2}, destination with no copy the title reads \
             {:.2}, the rest (no host structure built) {:.2}; asks of another type {:.2}; dispatches of programs \
             that walk the console's structures, which nothing builds: {}",
            per(C_CALL_BUILDS),
            per(C_CALL_REHYDRATES),
            per(C_CALL_COPIES),
            per(C_COMPACTED),
            mb(C_COMPACTED_FROM),
            mb(C_COMPACTED_TO),
            per(C_COMPACT_UNFLAGGED),
            per(C_COMPACT_UNREAD),
            per(C_UPDATE_RESIZED),
            per(C_COPY_OTHER_MODE),
            per(C_POST_ASKED),
            per(C_POST_GIVEN),
            per(C_POST_UNFLAGGED),
            per(C_POST_NO_BUFFER),
            per(C_POST_NO_COPY),
            c[C_POST_ASKED]
                .saturating_sub(c[C_POST_GIVEN] + c[C_POST_UNFLAGGED] + c[C_POST_NO_BUFFER] + c[C_POST_NO_COPY])
                as f64
                / frames,
            per(C_POST_OTHER_TYPE),
            walks,
        );
    }
    {
        let zero: Vec<String> = Refusal::ALL
            .iter()
            .enumerate()
            .filter(|(i, _)| c[C_PREBUILD_ZERO + i] > 0)
            .map(|(i, r)| format!("{} {:.2}", r.name(), per(C_PREBUILD_ZERO + i)))
            .collect();
        tracing::debug!(
            "  host ray tracing, the title's prebuilds per frame: answered with the host's sizes, bottom levels \
             {:.2}, top levels {:.2}; answered 0 (the title allocates and builds nothing): {}; by the console \
             library {:.2}; with a stream description {:.2}",
            per(C_PREBUILD_BOTTOM),
            per(C_PREBUILD_TOP),
            if zero.is_empty() { "none".to_owned() } else { zero.join(", ") },
            per(C_PREBUILD_CONSOLE),
            per(C_PREBUILD_STREAM),
        );
    }
    {
        let (arena, arena_bytes, other, other_bytes) = block_counts();
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        let failed = crate::bvh::alloc_failures();
        let failed_delta = failed.map(|n| n.saturating_sub(FAILURES_SEEN.swap(n, Ordering::Relaxed)));
        tracing::debug!(
            "  host ray tracing, the title's structure memory (host buffers named by their card address): blocks \
             alive, the arena's {arena} ({:.1} MB), the others' (top levels, cube, quad) {other} ({:.1} MB); per \
             frame: blocks made {:.2}, released {:.2}, made by the title's function for want of a buffer {:.2}; \
             builds and copies refused: the host's size larger than the range the title gave {:.2} (must be 0), at an \
             address in no range the title handed out {:.2}; frees of an address neither a range of the arena nor \
             a block {:.2}; structure buffers kept aside for meeting streamed memory's range {:.2}, met it when it \
             was reserved {} (must be 0); the title's failed allocations {}; builds refused for their scratch in \
             the title's buffer: none named {:.2}, not memory the card owns {:.2}, a host address not on 256 bytes \
             {:.2} (all must be 0); built with the layer's scratch, the title's smaller than the host's need {:.2}",
            mb(arena_bytes),
            mb(other_bytes),
            per(C_BLOCKS_MADE),
            per(C_BLOCKS_RELEASED),
            per(C_BLOCKS_TITLE),
            per(C_LARGER),
            per(C_UNPLACED),
            per(C_FREED_NEITHER),
            per(C_ASIDE),
            MET_AT_OPEN.load(Ordering::Relaxed),
            match (failed, failed_delta) {
                (Some(n), Some(d)) => format!("{:.2} per frame ({n} since the start)", d as f64 / frames),
                _ => "not known for this build".to_owned(),
            },
            per(C_SCRATCH_NONE),
            per(C_SCRATCH_NOT_OWNED),
            per(C_SCRATCH_UNALIGNED),
            per(C_SCRATCH_SHORT),
        );
    }
    for (class, what) in [(Class::Positions, "the positions' pool"), (Class::Structures, "blocks of the title's structure memory")] {
        let n = crate::sparse::counts(class);
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, {what} as reserved buffers mapped where they are used (tiled resources tier {}): \
             reserved buffers alive {} ({:.1} MB reserved, {:.1} MB with memory, {} chunks mapped); per frame: \
             chunks mapped {:.2}, unmapped {:.2}; since the start: spans refused for want of heap memory {} (must \
             be 0), buffers made whole in place of reserved ones {}",
            n.tier,
            n.buffers,
            mb(n.reserved),
            mb(n.held),
            n.mapped,
            n.maps as f64 / frames,
            n.unmaps as f64 / frames,
            n.refused,
            n.whole,
        );
    }
    positions_report(frames, &delta);
    {
        let mut m = MISMATCHED.lock().unwrap_or_else(|e| e.into_inner());
        let said = m.1;
        if m.0.len() > said {
            tracing::debug!(
                "  host ray tracing, rehydrated structures whose leaves' opaque bit differs from their geometry's \
                 flag (the first {MISMATCHED_KEPT}):\n{}",
                m.0[said..].join("\n")
            );
            m.1 = m.0.len();
        }
    }
    // Per program: its bindings, then each site's agreement.
    let mut programs = Vec::new();
    let mut examples: Vec<String> = Vec::new();
    for (k, n) in pc.iter().enumerate() {
        let Some(hash) = larp_shader::emit::sites::program_hash(k) else { break };
        let mut sites = Vec::new();
        for s in 0..larp_shader::emit::sites::sites_listed() {
            let Some((h, site, of, entry)) = larp_shader::emit::sites::counter_site(s) else { break };
            if h != hash {
                continue;
            }
            // Numbered from 1, as the design numbers them, with the entry offset.
            let label = format!("site {} of {of} (E {entry:#x})", site + 1);
            let cell = |i: usize| delta.get(4 * s + i).copied().unwrap_or(0);
            // (a site without a candidate body counts nothing)
            if !larp_shader::emit::sites::has_body(s) {
                continue;
            }
            // The structure slot the site's view is bound at (`structure` keys by it).
            let view = larp_shader::emit::sites::view_slot(s as u32).unwrap_or(0) as usize;
            // (lanes traced, candidates, commits, committed hits)
            let lanes = cell(0);
            if lanes == 0 {
                continue;
            }
            let per = |i: usize| f64::from(cell(i)) / f64::from(lanes);
            sites.push(format!(
                "{label} (candidate body): {lanes} lanes traced, {} candidates ({:.2} per lane), {} commits ({:.2} per lane), committed hits {:.2}%",
                cell(1),
                per(1),
                cell(2),
                per(2),
                100.0 * per(3)
            ));
            examples.extend(samples(ready.counts_data as *mut u32, k, hash, s, view, &label));
        }
        if n.iter().all(|&v| v == 0) && sites.is_empty() {
            continue;
        }
        let per = |i: usize| n[i] as f64 / frames;
        programs.push(format!(
            "{hash:016x}: structure views bound to a host top level {:.2}, to the empty one {:.2}, dispatches \
             dropped before the host side was ready {:.2}, bound with its walks {:.2}; sites with a candidate \
             body (lanes over these frames): {}",
            per(P_BOUND_HOST),
            per(P_BOUND_EMPTY),
            per(P_DROPPED),
            per(P_WALKS_BOUND),
            if sites.is_empty() { "none".to_owned() } else { sites.join("; ") }
        ));
    }
    for (hash, n) in &declared {
        let per = |i: usize| n[i] as f64 / frames;
        programs.push(format!(
            "{hash}: (a replacement with declared structure views) structure views bound to a host top level \
             {:.2}, to the empty one {:.2}, dispatches dropped before the host side was ready {:.2}",
            per(P_BOUND_HOST),
            per(P_BOUND_EMPTY),
            per(P_DROPPED),
        ));
    }
    tracing::debug!(
        "  host ray tracing, query programs per frame: {}",
        if programs.is_empty() { "none".to_owned() } else { programs.join(" | ") }
    );
    if !examples.is_empty() {
        tracing::debug!("  host ray tracing, committed hits' samples (lanes since the last report):\n{}", examples.join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::fast_trace_flags;

    // ALLOW_UPDATE 0x1, ALLOW_COMPACTION 0x2, PREFER_FAST_TRACE 0x4, PREFER_FAST_BUILD 0x8,
    // MINIMIZE_MEMORY 0x10, PERFORM_UPDATE 0x20
    #[test]
    fn fast_trace_rewrite() {
        for top in [false, true] {
            assert_eq!(fast_trace_flags(0, top, 0x9), 0x9);
        }
        // mode 1: top levels and never-refitted bottom levels
        assert_eq!(fast_trace_flags(1, false, 0x8 | 0x2 | 0x10), 0x4 | 0x2 | 0x10);
        assert_eq!(fast_trace_flags(1, false, 0x8 | 0x1), 0x8 | 0x1);
        assert_eq!(fast_trace_flags(1, false, 0x8 | 0x1 | 0x20), 0x8 | 0x1 | 0x20);
        assert_eq!(fast_trace_flags(1, true, 0x8 | 0x1), 0x4 | 0x1);
        assert_eq!(fast_trace_flags(1, true, 0x8 | 0x1 | 0x20), 0x4 | 0x1 | 0x20);
        // mode 2: every build, updates keep their build's flags
        assert_eq!(fast_trace_flags(2, false, 0x8 | 0x1 | 0x20), 0x4 | 0x1 | 0x20);
        assert_eq!(fast_trace_flags(2, false, 0x0), 0x4);
        // asked already: unchanged (not counted)
        assert_eq!(fast_trace_flags(1, false, 0x4), 0x4);
    }
}

#[cfg(test)]
mod sane_input_tests {
    use super::{sane_position, sane_triangle};

    /// The two decode passes with the rules still compile (`cs_5_1`, as [`super::pass`]).
    #[test]
    fn the_sane_decode_passes_compile() {
        use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
        use windows::Win32::Graphics::Direct3D::ID3DBlob;
        use windows::core::{PCSTR, s};
        for (what, source) in [("packed indices", super::DECODE), ("quantised positions", super::POSITIONS)] {
            let (mut code, mut errors): (Option<ID3DBlob>, Option<ID3DBlob>) = (None, None);
            // SAFETY: the source lives through the call; out pointers ours.
            let compiled = unsafe {
                D3DCompile(
                    source.as_ptr().cast(),
                    source.len(),
                    PCSTR::null(),
                    None,
                    None,
                    s!("main"),
                    s!("cs_5_1"),
                    0,
                    0,
                    &mut code,
                    Some(&mut errors),
                )
            };
            let text = errors.map(|e| {
                // SAFETY: the blob's own bytes.
                let b = unsafe { std::slice::from_raw_parts(e.GetBufferPointer().cast::<u8>(), e.GetBufferSize()) };
                String::from_utf8_lossy(b).into_owned()
            });
            assert!(compiled.is_ok() && code.is_some(), "{what}: {}", text.unwrap_or_default());
        }
    }

    #[test]
    fn a_triangle_past_the_vertex_count_is_degenerate() {
        assert_eq!(sane_triangle([0, 1, 2], 3), [0, 1, 2]);
        assert_eq!(sane_triangle([0, 1, 3], 3), [0; 3]);
        assert_eq!(sane_triangle([u32::from(u16::MAX), 0, 0], 100), [0; 3]);
        assert_eq!(sane_triangle([0, 0, 0], 0), [0; 3]);
    }

    #[test]
    fn positions_not_finite_or_past_1e10_are_nan() {
        let b = |x: f32| x.to_bits();
        let nan = [0x7FC0_0000; 3];
        let fine = [b(1.0), b(-2.5e9), b(1e10)];
        assert_eq!(sane_position(fine), fine);
        assert_eq!(sane_position([b(-0.0), b(0.0), b(-1e10)]), [b(-0.0), b(0.0), b(-1e10)]);
        assert_eq!(sane_position([b(1.0), b(1.1e10), b(0.0)]), nan);
        assert_eq!(sane_position([b(-1.1e10), b(0.0), b(0.0)]), nan);
        assert_eq!(sane_position([b(f32::INFINITY), 0, 0]), nan);
        assert_eq!(sane_position([0, 0, b(f32::NEG_INFINITY)]), nan);
        assert_eq!(sane_position([0, b(f32::NAN), 0]), nan);
        assert_eq!(f32::from_bits(0x5015_02F9), 1e10);
    }

    #[test]
    fn checked_positions_are_never_updated_in_place() {
        assert!(super::built_updatable(0x1, false));
        assert!(!super::built_updatable(0x1, true));
        assert!(!super::built_updatable(0x4, false));
        assert!(!super::built_updatable(0, false));
    }

    #[test]
    fn instance_sanitize_is_on_by_default_and_both_passes_compile() {
        use windows::core::s;
        for on in [None, Some(""), Some("1"), Some("on"), Some("yes"), Some("junk")] {
            assert!(super::instance_sanitize_from(on), "{on:?}");
        }
        for off in ["0", "off", " OFF ", "false", "no", "No"] {
            assert!(!super::instance_sanitize_from(Some(off)), "{off:?}");
        }
        assert!(!super::INSTANCES.contains("valid_xform"));
        assert!(super::INSTANCES_SANITIZED.contains("valid_xform"));
        assert!(super::INSTANCES_SANITIZED.contains("0x3f800000u"));
        for source in [super::INSTANCES, super::INSTANCES_SANITIZED] {
            crate::host::compile(source, s!("main"), s!("cs_5_1")).expect("instances pass compiles");
        }
    }
}

#[cfg(test)]
mod live_parts_tests {
    use super::live_parts;

    #[test]
    fn live_parts_keeps_entry_arrays_aligned_and_filters_optional_holds() {
        let buffers = [1u8, 2, 3, 4];
        let leases = [10u8];
        let spans = [20u8];
        let ranges = [30u8, 40];
        let items = [
            (
                true,
                0x01,
                0x101,
                99,
                &buffers[0],
                Some(&leases[0]),
                Some(&spans[0]),
                Some(&ranges[0]),
            ),
            (false, 0x10, 0x110, 1, &buffers[1], None, None, None),
            (
                false,
                0x20,
                0x220,
                2,
                &buffers[2],
                Some(&leases[0]),
                None,
                Some(&ranges[0]),
            ),
            (
                false,
                0x30,
                0x330,
                3,
                &buffers[3],
                None,
                Some(&spans[0]),
                Some(&ranges[1]),
            ),
        ];
        let (table, offsets, buffers, leases, spans, ranges) = live_parts(items, 3, |r| usize::from(*r), true);
        assert_eq!(table, [0x10, 0x110, 0x20, 0x220, 0x30, 0x330]);
        assert_eq!(offsets, [1, 2, 3]);
        assert_eq!(buffers, [2, 3, 4]);
        assert_eq!(leases, [10]);
        assert_eq!(spans, [20]);
        assert_eq!(ranges, [30, 40]);
    }

    #[test]
    fn live_parts_holds_shared_slab_once_without_dropping_ranges() {
        let slab = 7u8;
        let ranges = [10u8, 20];
        let items = [
            (false, 0x10, 0x110, 1, &slab, None::<&u8>, None::<&u8>, Some(&ranges[0])),
            (false, 0x20, 0x220, 2, &slab, None, None, Some(&ranges[1])),
        ];
        let (table, offsets, buffers, _, _, ranges) = live_parts(items, 2, |r| usize::from(*r), true);
        assert_eq!(table, [0x10, 0x110, 0x20, 0x220]);
        assert_eq!(offsets, [1, 2]);
        assert_eq!(buffers, [7]);
        assert_eq!(ranges, [10, 20]);
    }

    #[test]
    fn triangles_shader_hoists_transform_loads_and_compiles() {
        use super::{D3DCompile, ID3DBlob, PCSTR, TRIANGLES, s};

        let loop_pos = TRIANGLES.find("for (uint t = id.x;").expect("triangle loop present");
        let (before_loop, in_loop) = TRIANGLES.split_at(loop_pos);
        assert!(before_loop.contains("if (transform != 0u && id.x < triangles)"));
        assert_eq!(before_loop.matches("tf.Load4(").count(), 3);
        assert_eq!(in_loop.matches("tf.Load4(").count(), 0);

        // Compile the built-in cs_5_1 shader (and its `LARP_RT_BATCH_COPIES` variant) via D3DCompile
        // to verify syntax and register bindings without needing a GPU device.
        for shader in [TRIANGLES.to_owned(), super::paired_triangles()] {
            let mut code: Option<ID3DBlob> = None;
            let mut errors: Option<ID3DBlob> = None;
            // SAFETY: the source string and entry/target literals live for the call.
            let res = unsafe {
                D3DCompile(
                    shader.as_ptr().cast(),
                    shader.len(),
                    PCSTR::null(),
                    None,
                    None,
                    s!("main"),
                    s!("cs_5_1"),
                    0,
                    0,
                    &mut code,
                    Some(&mut errors),
                )
            };
            assert!(res.is_ok(), "TRIANGLES shader failed to compile: {res:?}");
            let blob = code.expect("compiled DXBC blob");
            // SAFETY: valid COM blob returned by D3DCompile.
            assert!(unsafe { blob.GetBufferSize() } > 0);
        }
    }
}

#[cfg(test)]
mod decode_pool_tests {
    #[test]
    fn decode_pages_are_aligned_and_exclusive_until_list_release() {
        let pool = super::Mutex::new(Vec::new());
        let first = super::decode_page(&pool, 257, super::DECODE_SLOTS, |_| Some(1)).unwrap();
        assert_eq!(first.bytes, 512);
        // What `HostList::hold(Box::new(lease))` keeps until reset: the pool's Arc.
        let held = first.clone();
        drop(first);
        let second = super::decode_page(&pool, 256, super::DECODE_SLOTS, |_| Some(2)).unwrap();
        assert_eq!(second.resource, 2);
        drop(held);
        let reused = super::decode_page(&pool, 512, super::DECODE_SLOTS, |_| None).unwrap();
        assert_eq!(reused.resource, 1);
        assert!(super::decode_page(&pool, u64::MAX, super::DECODE_SLOTS, |_| Some(3)).is_none());
    }

    #[test]
    fn decode_page_releases_idle_pages_before_retrying_allocation() {
        use std::sync::Arc;
        let pool = super::Mutex::new(Vec::new());
        let busy = super::decode_page(&pool, 256, super::DECODE_SLOTS, |_| Some(1)).unwrap();
        let idle = [2, 3].map(|id| super::decode_page(&pool, 256, super::DECODE_SLOTS, |_| Some(id)).unwrap());
        let released = idle.each_ref().map(Arc::downgrade);
        drop(idle);
        let mut calls = 0;
        let page = super::decode_page(&pool, 512, super::DECODE_SLOTS, |bytes| {
            calls += 1;
            assert_eq!(bytes, 512);
            if calls == 1 {
                assert!(released.iter().all(|p| p.upgrade().is_some()));
                return None;
            }
            assert!(released.iter().all(|p| p.upgrade().is_none()));
            let pages = pool.try_lock().unwrap();
            assert_eq!(pages.len(), 1);
            assert!(Arc::ptr_eq(&pages[0], &busy));
            Some(4)
        });
        assert_eq!(calls, 2);
        assert_eq!(page.unwrap().resource, 4);
    }

    #[test]
    fn decode_page_does_not_retry_with_only_busy_pages() {
        let pool = super::Mutex::new(Vec::new());
        let busy = super::decode_page(&pool, 256, super::DECODE_SLOTS, |_| Some(1)).unwrap();
        let mut calls = 0;
        let page = super::decode_page(&pool, 256, super::DECODE_SLOTS, |_| {
            calls += 1;
            None
        });
        assert!(page.is_none());
        assert_eq!(calls, 1);
        let pages = pool.lock().unwrap();
        assert_eq!(pages.len(), 1);
        assert!(std::sync::Arc::ptr_eq(&pages[0], &busy));
    }

    #[test]
    fn decode_instance_wait_requires_tables_in_both_modes() {
        use super::RtBarrierMode::{Deferred, Legacy};
        for mode in [Legacy, Deferred] {
            assert!(!mode.needs_instance_wait(false), "{mode:?} without tables");
            assert!(mode.needs_instance_wait(true), "{mode:?} with tables");
        }
    }

    #[test]
    fn decode_pages_grow_within_budget_and_trim_without_invalidating_leases() {
        let pool = super::Mutex::new(Vec::new());
        let mut leases: Vec<_> = (0..super::DECODE_SLOTS)
            .map(|i| super::decode_page(&pool, 256, super::DECODE_SLOTS, |_| Some(i)).unwrap())
            .collect();
        leases.pop();
        let grown = super::decode_page(&pool, 1024, super::DECODE_SLOTS, |_| Some(99)).unwrap();
        assert_eq!(grown.bytes, 1024);
        drop(grown);
        let grown = super::decode_page(&pool, 768, super::DECODE_SLOTS, |_| None).unwrap();
        assert_eq!(pool.lock().unwrap().len(), super::DECODE_SLOTS);
        drop(leases);
        let tight = super::DECODE_SLOTS / 2;
        assert!(super::decode_page(&pool, 256, tight, |_| None).is_some());
        assert_eq!(pool.lock().unwrap().len(), tight);
        let one_off = super::decode_page(&pool, 256, 0, |_| Some(100)).unwrap();
        assert_eq!((grown.resource, one_off.resource), (99, 100));
        assert_eq!(pool.lock().unwrap().len(), 1);
        drop(grown);
        assert!(super::decode_page(&pool, 256, 0, |_| None).is_none());
        assert!(pool.lock().unwrap().is_empty());
        drop(super::decode_page(&pool, super::DECODE_PAGE_LIMIT + 1, super::DECODE_SLOTS, |_| Some(101)));
        assert!(pool.lock().unwrap().is_empty());
    }

    #[test]
    fn decode_page_cap_halves_under_card_pressure_and_drops_over_budget() {
        use super::{DECODE_SLOTS, decode_slots_for};
        assert_eq!(decode_slots_for(false, (0, 0)), DECODE_SLOTS);
        assert_eq!(decode_slots_for(false, (9 << 30, 10 << 30)), DECODE_SLOTS);
        assert_eq!(decode_slots_for(true, (9 << 30, 10 << 30)), DECODE_SLOTS / 2);
        assert_eq!(decode_slots_for(true, (10 << 30, 10 << 30)), 0);
        assert_eq!(decode_slots_for(true, (0, 0)), DECODE_SLOTS / 2, "zero budget is no figure");
    }

    #[test]
    fn decode_pool_switch_is_on_unless_zero_off_false_no() {
        for v in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes"), Some(" 1 ")] {
            assert!(super::decode_pool_flag(v), "{v:?}");
        }
        for v in ["0", "off", "OFF", " Off ", "false", "False", "no", " NO ", " 0", "no "] {
            assert!(!super::decode_pool_flag(Some(v)), "{v:?}");
        }
    }
}

#[cfg(test)]
mod stale_table_tests {
    use std::sync::atomic::AtomicU64;
    use std::sync::{Arc, Mutex};

    #[test]
    fn stale_table_retires_without_releasing_a_held_owner() {
        let cache: Mutex<Option<(u64, Arc<u64>)>> = Mutex::new(None);
        let previous = AtomicU64::new(0);
        let sweep = |current| super::take_stale_table(&cache, current, &previous);
        let table = Arc::new(50u64);
        let weak = Arc::downgrade(&table);
        *cache.lock().unwrap() = Some((5, table));
        let recording = cache.lock().unwrap().as_ref().unwrap().1.clone();
        assert!(sweep(5).is_none());
        assert!(sweep(5).is_none());
        assert!(sweep(6).is_none());
        // A busy cache is skipped, never blocked on.
        let held = cache.lock().unwrap();
        assert!(sweep(6).is_none());
        drop(held);

        let old = sweep(7).expect("stale table taken");
        assert_eq!(old.0, 5);
        assert!(cache.lock().unwrap().is_none());
        assert!(sweep(8).is_none());
        assert!(sweep(8).is_none());
        assert_eq!(*old.1, 50);
        drop(old);
        assert!(weak.upgrade().is_some(), "the recording still holds it");
        assert_eq!(*recording, 50);
        drop(recording);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn rebuild_between_sweeps_keeps_the_new_table() {
        let cache: Mutex<Option<(u64, Arc<u64>)>> = Mutex::new(None);
        let previous = AtomicU64::new(0);
        let sweep = |current| super::take_stale_table(&cache, current, &previous);
        *cache.lock().unwrap() = Some((5, Arc::new(50)));
        assert!(sweep(6).is_none());
        // A rebuild replaces the entry between sweeps, as live() does.
        let old = cache.lock().unwrap().replace((6, Arc::new(60)));
        assert_eq!(old.map(|(_, t)| *t), Some(50));
        assert!(sweep(7).is_none());
        assert_eq!(cache.lock().unwrap().as_ref().map(|(_, t)| **t), Some(60));
        assert_eq!(sweep(7).map(|(_, t)| *t), Some(60));
        // A table made at the then-current count is kept for a full generation.
        *cache.lock().unwrap() = Some((7, Arc::new(70)));
        assert!(sweep(7).is_none());
        assert!(sweep(8).is_none());
        assert_eq!(sweep(8).map(|(_, t)| *t), Some(70));
        assert!(cache.lock().unwrap().is_none());
    }

    #[test]
    fn table_release_switch_is_on_unless_zero_or_off() {
        assert!(crate::portswitch::on(None));
        assert!(crate::portswitch::on(Some("1")));
        assert!(!crate::portswitch::on(Some("0")));
        assert!(!crate::portswitch::on(Some("off")));
    }
}

#[cfg(test)]
mod pre_copy_uav_tests {
    #[test]
    fn pre_copy_uav_targets_includes_dest_and_positions_pool_without_duplicates() {
        use super::pre_copy_uav_targets;

        // Distinct AS buffers + positions copy: barriers all three in one batch.
        let (targets, len) = pre_copy_uav_targets(1u32, 2, Some(3));
        assert_eq!(&targets[..len], &[1, 2, 3]);

        // Distinct AS buffers without positions copy: barriers source and destination.
        let (targets, len) = pre_copy_uav_targets(1u32, 2, None);
        assert_eq!(&targets[..len], &[1, 2]);

        // Suballocated source and destination in the same buffer + positions copy: deduplicates AS buffer.
        let (targets, len) = pre_copy_uav_targets(1u32, 1, Some(3));
        assert_eq!(&targets[..len], &[1, 3]);

        // Same AS buffer and no positions copy: single barrier.
        let (targets, len) = pre_copy_uav_targets(1u32, 1, None);
        assert_eq!(&targets[..len], &[1]);
    }
}

#[cfg(test)]
mod build_batch_tests {
    #[test]
    fn levels_need_a_barrier_only_on_a_change_of_level() {
        use super::Levels;
        let mut l = Levels::default();
        assert!(!l.needs_barrier(false));
        assert!(!l.needs_barrier(true));
        l.note(false);
        assert!(!l.needs_barrier(false));
        assert!(l.needs_barrier(true));
        l = Levels::default();
        l.note(true);
        assert!(!l.needs_barrier(true));
        assert!(l.needs_barrier(false));
    }

    #[test]
    fn batch_needs_barrier_only_on_scratch_or_dest_overlap() {
        use super::batch_needs_barrier;

        let mut scratch = Vec::new();
        let mut dest = Vec::new();

        // Disjoint scratch and destination ranges emit zero barriers.
        assert!(!batch_needs_barrier(&mut scratch, &mut dest, (0x1000, 0x2000), (0x10000, 0x11000)));
        assert!(!batch_needs_barrier(&mut scratch, &mut dest, (0x2000, 0x3000), (0x11000, 0x12000)));
        assert_eq!(scratch.len(), 2);
        assert_eq!(dest.len(), 2);

        // Overlapping title-supplied scratch range triggers a barrier and resets active sets.
        assert!(batch_needs_barrier(&mut scratch, &mut dest, (0x1800, 0x2800), (0x12000, 0x13000)));
        assert_eq!(scratch, vec![(0x1800, 0x2800)]);
        assert_eq!(dest, vec![(0x12000, 0x13000)]);

        // Previous ranges before the barrier no longer collide.
        assert!(!batch_needs_barrier(&mut scratch, &mut dest, (0x1000, 0x1800), (0x10000, 0x11000)));

        // Overlapping destination range (e.g. build + update on same AS) triggers a barrier.
        assert!(batch_needs_barrier(&mut scratch, &mut dest, (0x4000, 0x5000), (0x12800, 0x13800)));
        assert_eq!(scratch, vec![(0x4000, 0x5000)]);
        assert_eq!(dest, vec![(0x12800, 0x13800)]);
    }

    #[test]
    fn update_compatible_rejects_flag_and_geometry_mismatches() {
        use super::{
            D3D12_RAYTRACING_GEOMETRY_DESC, D3D12_RAYTRACING_GEOMETRY_DESC_0, D3D12_RAYTRACING_GEOMETRY_FLAG_NONE,
            D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE, D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC,
            D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES, DXGI_FORMAT_R16_UINT, DXGI_FORMAT_R32_UINT,
            DXGI_FORMAT_R32G32B32_FLOAT, geom_signature, update_compatible,
        };

        let make_tri = |vcount, icount, ifmt, transform, flags| D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: flags,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    Transform3x4: transform,
                    IndexFormat: ifmt,
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    IndexCount: icount,
                    VertexCount: vcount,
                    IndexBuffer: 0,
                    VertexBuffer: Default::default(),
                },
            },
        };

        let base_geom = [make_tri(100, 300, DXGI_FORMAT_R16_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let sig_base = geom_signature(false, 1, &base_geom);
        let existing = (false, true, 0x05, sig_base); // ALLOW_UPDATE | PREFER_FAST_TRACE

        // Exact match with PERFORM_UPDATE (0x20) set is allowed.
        assert!(update_compatible(existing, false, 0x25, sig_base));
        // Moving vertex/index addresses (not hashed) with identical topology stays compatible.
        assert!(update_compatible(existing, false, 0x25, geom_signature(false, 1, &base_geom)));
        // Mismatched non-update build flags (e.g. PREFER_FAST_BUILD vs PREFER_FAST_TRACE) rejected.
        assert!(!update_compatible(existing, false, 0x29, sig_base));
        // Mismatched level or non-updatable structure rejected.
        assert!(!update_compatible(existing, true, 0x25, sig_base));
        assert!(!update_compatible((false, false, 0x05, sig_base), false, 0x25, sig_base));
        // Any topology/format/flag/transform-presence change invalidates the signature.
        let diff_vcount = [make_tri(101, 300, DXGI_FORMAT_R16_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let diff_icount = [make_tri(100, 303, DXGI_FORMAT_R16_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let diff_ifmt = [make_tri(100, 300, DXGI_FORMAT_R32_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let diff_xform = [make_tri(100, 300, DXGI_FORMAT_R16_UINT, 0x1000, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let diff_gflag = [make_tri(100, 300, DXGI_FORMAT_R16_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_NONE)];
        for alt in [&diff_vcount, &diff_icount, &diff_ifmt, &diff_xform, &diff_gflag] {
            let sig = geom_signature(false, 1, alt);
            assert!(!update_compatible(existing, false, 0x25, sig));
        }
        // TLAS instance count mismatch also rejected (VUID-vkCmdBuildAccelerationStructuresKHR-primitiveCount-03769).
        let tlas_sig_10 = geom_signature(true, 10, &[]);
        let tlas_sig_11 = geom_signature(true, 11, &[]);
        assert!(update_compatible((true, true, 0x01, tlas_sig_10), true, 0x21, tlas_sig_10));
        assert!(!update_compatible((true, true, 0x01, tlas_sig_10), true, 0x21, tlas_sig_11));
    }
}

#[cfg(test)]
mod counts_heap_tests {
    use super::{COUNT_DWORDS, COUNTS_BYTES, COUNTS_DWORDS, CountsHeap, counts_heap_for};

    #[test]
    fn counts_live_in_vram_only_without_diagnostics_and_with_the_switch() {
        assert_eq!(counts_heap_for(false, true), CountsHeap::DeviceLocal);
        assert_eq!(counts_heap_for(false, false), CountsHeap::CpuShared);
        assert_eq!(counts_heap_for(true, true), CountsHeap::CpuShared);
        assert_eq!(counts_heap_for(true, false), CountsHeap::CpuShared);
        assert_eq!(COUNTS_BYTES, u64::from(COUNTS_DWORDS) * 4);
        assert!(COUNTS_BYTES >= u64::from(COUNT_DWORDS) * 4);
    }
}

#[cfg(test)]
mod refit_lease_tests {
    use super::{Refit, refit_decision};

    #[test]
    fn switch_off_or_a_full_build_is_the_title_path() {
        // `LARP_RT_REFIT_LEASE=0` restores the old path for every shape.
        for (takes, prebuilt, leased, range, need) in [
            (true, false, None, Some(4096), 4096),
            (false, false, None, Some(4096), 8192),
            (true, false, None, Some(4096), 8192),
            (true, false, Some(true), Some(4096), 8192),
            (false, true, None, None, 8192),
        ] {
            assert_eq!(refit_decision(false, true, takes, prebuilt, leased, range, need), Refit::Title);
        }
        // A full build is never routed by the refit lease.
        assert_eq!(refit_decision(true, false, false, false, None, Some(4096), 8192), Refit::Title);
        assert_eq!(refit_decision(true, false, false, true, None, None, 8192), Refit::Title);
    }

    #[test]
    fn a_refit_that_fits_the_title_range_or_takes_an_update_stays_at_the_title() {
        // Compatible update in place in a compacted range: standing size fits.
        assert_eq!(refit_decision(true, true, true, false, None, Some(4096), 4096), Refit::Title);
        // Incompatible update whose full build still fits the title range: full build there.
        assert_eq!(refit_decision(true, true, false, false, None, Some(8192), 8192), Refit::Title);
        // Exact fit; one byte over is not.
        assert_eq!(refit_decision(true, true, false, false, None, Some(8192), 8192), Refit::Title);
        assert_eq!(refit_decision(true, true, false, false, None, Some(8192), 8193), Refit::Lease);
    }

    #[test]
    fn unfittable_refits_are_leased_and_kept_standing_when_they_take_an_update() {
        // Vehicle case: compacted range 42_112, full rebuild 64_896, no structure takes it.
        assert_eq!(refit_decision(true, true, false, false, None, Some(42_112), 64_896), Refit::Lease);
        // No structure in any range the title handed out is refused as before, never leased.
        assert_eq!(refit_decision(true, true, false, false, None, None, 64_896), Refit::Title);
        assert_eq!(refit_decision(true, true, false, false, None, Some(0), 64_896), Refit::Title);
        // A compatible standing structure larger than the title range stays as it is.
        assert_eq!(refit_decision(true, true, true, false, None, Some(4096), 8192), Refit::Keep);
    }

    #[test]
    fn leased_and_prebuilt_structures_are_built_in_the_layers_own_range() {
        // Already a refit lease: updated or rebuilt there, whatever the title's range says.
        for takes in [true, false] {
            assert_eq!(refit_decision(true, true, takes, false, Some(takes), Some(4096), 8192), Refit::Lease);
            assert_eq!(refit_decision(true, true, takes, true, Some(takes), None, 8192), Refit::Lease);
            assert_eq!(refit_decision(true, true, takes, false, Some(takes), Some(64 << 20), 64 << 20), Refit::Lease);
        }
        // A rehydrated (prebuilt) structure in no title range: its first update is built in
        // full in a range of the layer's own.
        assert_eq!(refit_decision(true, true, true, true, None, None, 8192), Refit::Lease);
        assert_eq!(refit_decision(true, true, false, true, None, Some(0), 8192), Refit::Lease);
    }
}

#[cfg(test)]
mod no_rt_gate_tests {
    use super::{allow_no_rt_flag, no_rt_refusal, soft_rt_flag};

    #[test]
    fn tier_1_1_and_above_never_refuses() {
        for soft in [false, true] {
            for allow in [false, true] {
                assert!(!no_rt_refusal(false, soft, allow));
            }
        }
    }

    #[test]
    fn below_tier_1_1_refuses_unless_soft_rt_or_allow_no_rt() {
        assert!(no_rt_refusal(true, false, false));
        assert!(!no_rt_refusal(true, true, false));
        assert!(!no_rt_refusal(true, false, true));
        assert!(!no_rt_refusal(true, true, true));
    }

    #[test]
    fn switch_grammars() {
        // LARP_SOFT_RT: anything other than "0" (trimmed); unset/empty is off.
        assert!(!soft_rt_flag(None));
        assert!(!soft_rt_flag(Some("")));
        assert!(!soft_rt_flag(Some(" 0 ")));
        assert!(soft_rt_flag(Some("1")));
        assert!(soft_rt_flag(Some("on")));
        // LARP_ALLOW_NO_RT: 1/on/true/yes on; 0/off/no/false/empty/unset off.
        assert!(!allow_no_rt_flag(None));
        for v in ["", "0", "off", "OFF", "no", "false", " 0 "] {
            assert!(!allow_no_rt_flag(Some(v)), "{v:?}");
        }
        for v in ["1", "on", "true", "yes", " 1 "] {
            assert!(allow_no_rt_flag(Some(v)), "{v:?}");
        }
    }
}

#[cfg(test)]
mod range_bound_tests {
    use super::{build_room, build_writes};

    #[test]
    fn a_build_never_writes_past_the_range_the_title_gave_it() {
        // an update in place writes the standing size and fits an exact range
        assert!(build_writes(true, Some(4096), 8192) <= build_room(None, Some(4096)));
        // an update made a full build is larger than the range: refused
        assert!(build_writes(false, Some(4096), 8192) > build_room(None, Some(4096)));
        // a smaller span wins over the range
        assert_eq!(build_room(Some(2048), Some(4096)), 2048);
        // neither: not limited here
        assert_eq!(build_room(None, None), u64::MAX);
        // a compacted structure's range refuses its larger rebuild, with or without a span
        assert!(build_writes(false, Some(42_112), 64_896) > build_room(None, Some(42_112)));
        assert!(build_writes(false, Some(42_112), 64_896) > build_room(Some(65_536), Some(42_112)));
        // nothing standing: a full build's size
        assert_eq!(build_writes(true, None, 64_896), 64_896);
        // a range the arena no longer has admits no build
        assert!(build_writes(false, None, 1) > build_room(None, Some(0)));
    }
}

#[cfg(test)]
mod update_revalidate_tests {
    use super::{
        BuildSource, Job, build_runs, geom_signature, index_binding, plan_build, recording_jobs, refuse_build,
        span_grow,
    };

    fn source(bytes: u64) -> BuildSource {
        BuildSource { layout: (false, true, 0x1, 17), bytes, gpu: 0x10000 }
    }

    fn job(flags: u32) -> Job {
        let mut job = Job { dest: 0x10000, flags, geom_sig: 17, placed_bytes: 4096, ..Default::default() };
        job.info.ResultDataMaxSizeInBytes = 8192;
        job
    }

    #[test]
    fn plan_revalidates_the_update_source() {
        // a compatible source at this address: update in place at its bytes
        let plan = plan_build(Some(source(4096)), false, 0x21, 17, 0x10000, 8192);
        assert!(plan.updating() && plan.source == 0x10000 && plan.bytes == 4096 && plan.flags == 0x21);
        // no source: a full build, the update flag cleared
        let plan = plan_build(None, false, 0x21, 17, 0x10000, 8192);
        assert!(!plan.updating() && plan.source == 0 && plan.bytes == 8192 && plan.flags == 0x1);
        // a source at another address (a slab lease maps the same title address elsewhere)
        let plan = plan_build(Some(BuildSource { gpu: 0x90000, ..source(4096) }), false, 0x21, 17, 0x10000, 8192);
        assert!(!plan.updating() && plan.bytes == 8192);
        // geometry or build-flag mismatch: a full build
        assert!(!plan_build(Some(source(4096)), false, 0x21, 18, 0x10000, 8192).updating());
        assert!(!plan_build(Some(source(4096)), false, 0x23, 17, 0x10000, 8192).updating());
        // not an update at all: a full build whatever stands there
        assert!(!plan_build(Some(source(4096)), false, 0x1, 17, 0x10000, 8192).updating());
    }

    #[test]
    fn reservation_prefers_an_earlier_job_of_the_call() {
        let later = job(0x21);
        // an earlier job reserved the compacted 4096: the map snapshot (here 9999) is stale
        let plan = later.reservation(&[job(0x21)], || Some(source(9999)));
        assert!(plan.updating() && plan.bytes == 4096);
        // an earlier leased job supersedes with no title-addressed source: a full build
        let mut leased = job(0x21);
        leased.leased = true;
        let plan = later.reservation(&[leased], || Some(source(4096)));
        assert!(!plan.updating() && plan.bytes == 8192);
        // no earlier job: the mapped source decides
        let plan = later.reservation(&[], || Some(source(4096)));
        assert!(plan.updating() && plan.bytes == 4096);
        let plan = later.reservation(&[], || None);
        assert!(!plan.updating() && plan.bytes == 8192);
    }

    #[test]
    fn span_grow_is_bounded_by_the_title_range() {
        assert_eq!(span_grow(8192, Some(4096), Some(8192)), Some(8192));
        assert_eq!(span_grow(8192, Some(4096), Some(4096)), None);
        assert_eq!(span_grow(4096, Some(4096), Some(8192)), None);
        assert_eq!(span_grow(8192, None, Some(8192)), None);
        assert_eq!(span_grow(8192, Some(4096), None), None);
    }

    fn geom_job(triangles: u32, full: u64, posts: bool) -> Job {
        let mut job = Job { dest: 0x10000, flags: 0x23, count: 1, ..Default::default() };
        let mut g = super::D3D12_RAYTRACING_GEOMETRY_DESC::default();
        g.Anonymous.Triangles.IndexFormat = super::DXGI_FORMAT_R16_UINT;
        g.Anonymous.Triangles.IndexCount = triangles * 3;
        g.Anonymous.Triangles.VertexCount = 4;
        job.geometries.push(g);
        job.geom_sig = geom_signature(false, 1, &job.geometries);
        job.info.ResultDataMaxSizeInBytes = full;
        if posts {
            job.posts.push(0x30000);
        }
        job
    }

    // The built()+record() order of a batch, over a stand-in map: reservations that do
    // not fit are refused through refuse_build; recording walks recording_jobs, grows
    // spans within the range, and publishes. Returns the recorded (batch index, source
    // address, post slot) triples and the standing bytes at the destination, if any.
    fn update_batch(range: u64, order: &[u32]) -> (Vec<(usize, u64, Option<u32>)>, Option<u64>) {
        use std::{cell::RefCell, collections::BTreeMap};
        let a = geom_job(1, 8192, range == 4096);
        let compacted = BuildSource { layout: (false, true, 0x3, a.geom_sig), bytes: 4096, gpu: a.dest };
        let entries = RefCell::new(BTreeMap::from([(a.dest, compacted)]));
        let clear = |dest| {
            entries.borrow_mut().remove(&dest);
        };
        let current = || entries.borrow().get(&a.dest).copied();
        let mut jobs = Vec::new();
        for &t in order {
            let mut job = geom_job(t, if t == 2 && range == 8192 { 12288 } else { 8192 }, range == 4096 && t == 1);
            let need = job.reservation(&jobs, current).bytes;
            if need > range {
                refuse_build(&mut jobs, job.dest, clear);
            } else {
                job.placed_bytes = need;
                jobs.push(job);
            }
        }
        let mut recorded = Vec::new();
        let mut slots = 0u32;
        for (k, job) in recording_jobs(&mut jobs, clear) {
            let mut span = Some(job.placed_bytes);
            let plan = plan_build(current(), job.top, job.flags, job.geom_sig, job.dest, job.info.ResultDataMaxSizeInBytes);
            if let Some(grow) = span_grow(plan.bytes, span, Some(range)) {
                span = Some(grow);
            }
            if plan.bytes > span.unwrap_or(u64::MAX).min(range) {
                clear(job.dest);
                continue;
            }
            let slot = (!job.posts.is_empty() && plan.flags & 0x2 != 0).then(|| {
                let s = slots;
                slots += 1;
                s
            });
            recorded.push((k, plan.source, slot));
            entries.borrow_mut().insert(
                job.dest,
                BuildSource { layout: (false, true, 0x3, job.geom_sig), bytes: plan.bytes, gpu: job.dest },
            );
        }
        (recorded, current().map(|s| s.bytes))
    }

    #[test]
    fn batch_refusal_preserves_update_then_clears_destination() {
        // A updates the compacted source; B (changed geometry, oversized) is refused
        // after A in batch order and clears the destination A just published.
        assert_eq!(update_batch(8192, &[1, 2]), (vec![(0, 0x10000, None)], None));
    }

    #[test]
    fn batch_refusal_allows_a_later_build_to_publish() {
        assert_eq!(update_batch(8192, &[1, 2, 1]), (vec![(0, 0x10000, None), (2, 0, None)], Some(8192)));
    }

    #[test]
    fn batch_refusal_preserves_compacted_update_post_slot() {
        assert_eq!(update_batch(4096, &[1, 2]), (vec![(0, 0x10000, Some(0))], None));
    }

    #[test]
    fn batch_refusal_alone_clears_destination() {
        assert_eq!(update_batch(8192, &[2]), (vec![], None));
        assert_eq!(update_batch(8192, &[1]), (vec![(0, 0x10000, None)], Some(4096)));
    }

    #[test]
    fn reservation_after_a_refusal_marker_is_a_full_build() {
        let plan = job(0x21).reservation(&[Job::refusal(0x10000)], || Some(source(4096)));
        assert!(!plan.updating() && plan.bytes == 8192);
    }

    #[test]
    fn mixed_batch_refusal_clears_between_build_runs() {
        use std::{cell::RefCell, collections::BTreeMap};
        // BL, a refusal of an unrelated standing BL, then a TL naming instances: the
        // TL run starts (its table snapshot) only after the BL run recorded and the
        // refusal cleared, so neither the refused BL nor a stale entry is published to it.
        let entries = RefCell::new(BTreeMap::from([(0x20000u64, 111u64), (0x90000, 222)]));
        let clear = |dest| {
            entries.borrow_mut().remove(&dest);
        };
        let bl = geom_job(1, 8192, false);
        let tl = Job { dest: 0x30000, top: true, count: 2, instances: Some((0x40000, 0)), ..Default::default() };
        let mut jobs = vec![bl, Job::refusal(0x20000), tl];
        let mut runs = Vec::new();
        let mut snapshots = Vec::new();
        for run in build_runs(&mut jobs) {
            runs.push(run.len());
            snapshots.push(entries.borrow().keys().copied().collect::<Vec<_>>());
            for (_, job) in recording_jobs(run, clear) {
                if !job.top {
                    entries.borrow_mut().insert(job.dest, 4096);
                }
            }
        }
        assert_eq!(runs, vec![2, 1]);
        assert_eq!(snapshots, vec![vec![0x20000, 0x90000], vec![0x10000, 0x90000]]);
    }

    #[test]
    fn empty_index_binding_stays_in_range() {
        // a trailing empty geometry at the end of the buffer binds at the base instead
        assert_eq!(index_binding(0x1000, 65_286, 0), 0x1000);
        assert_eq!(index_binding(0x1000, 0, 0), 0x1000);
        assert_eq!(index_binding(0x1000, 0x200, 3), 0x1200);
        // index_len: no decodes reserves nothing; all-empty decodes still reserve a
        // live 256-byte buffer; the reviewer's mixed case reserves the real bytes.
        let mut j = Job { dest: 0x10000, ..Default::default() };
        assert_eq!(j.index_len(), 0);
        j.decodes.push((0, (0, 0), 0, false, 0));
        assert_eq!(j.index_len(), 256);
        let mut mixed = Job { dest: 0x10000, ..Default::default() };
        mixed.decodes.push((0, (0, 0), 10_881, false, 0));
        mixed.decodes.push((1, (0, 0), 0, false, 0));
        assert_eq!(mixed.index_len(), 65_536); // decoded_indices rounds to 256
    }
}


#[cfg(test)]
mod paired_copies_tests {
    use super::*;

    fn triangles(index_buffer: u64) -> D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
        D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
            VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: 0x1000, StrideInBytes: 12 },
            VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
            VertexCount: 6,
            IndexFormat: DXGI_FORMAT_R16_UINT,
            IndexBuffer: index_buffer,
            IndexCount: 3,
            ..Default::default()
        }
    }

    #[test]
    fn paired_indices_requires_shared_vertices_and_one_group_per_geometry() {
        let t = triangles(0x2000);
        let next = D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { IndexBuffer: 0x3002, IndexCount: 192, ..t };
        let pair = |count, other| {
            let d = D3D12_RAYTRACING_GEOMETRY_DESC {
                Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
                Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 { Triangles: other },
                ..Default::default()
            };
            paired_indices(&t, count, Some(&d))
        };
        assert_eq!(pair(1, next), Some((64, 0x3002)));
        assert_eq!(paired_indices(&t, 1, None), None);
        assert_eq!(pair(0, next), None);
        assert_eq!(pair(65, next), None);
        for change in [
            D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { IndexCount: 0, ..next },
            D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { IndexCount: 195, ..next },
            D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { Transform3x4: 0x4000, ..next },
            D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { VertexCount: 3, ..next },
            D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { IndexFormat: DXGI_FORMAT_R32_UINT, ..next },
        ] {
            assert_eq!(pair(1, change), None);
        }
    }

    #[test]
    fn a_pair_is_two_rows_and_a_single_is_one() {
        let t = triangles(0x2000);
        let single = triangle_dispatch(&t, 0, 3, 5, 10, 7, None);
        assert_eq!((single.rows, single.written, single.groups), (1, 7, 1));
        assert_eq!(single.constants[13], 0);
        let pair = triangle_dispatch(&t, 0, 3, 5, 10, 7, Some((2, 0x3002)));
        assert_eq!((pair.rows, pair.written, pair.groups), (2, 9, 1));
        assert_eq!(pair.constants[13], 2);
        // The second index buffer is the transform view, 16-byte aligned with its bias in the constants.
        assert_eq!(pair.views[2], 0x3000);
        assert_eq!(pair.constants[11], 2);
    }

    #[test]
    fn both_variants_name_the_batch_define_once() {
        assert!(!TRIANGLES.contains("#define BATCH_COPIES"));
        assert_eq!(paired_triangles().matches("#define BATCH_COPIES 1").count(), 1);
    }
}

#[cfg(test)]
mod scratch_fallback_tests {
    use super::{C, C_SCRATCH_SHORT, on_layer_scratch, scratch_for};
    use std::sync::atomic::Ordering;

    /// A build the title gave too little scratch takes the layer's and is
    /// counted; a title range that is enough or a rehydrate stay as before.
    /// Adapted from Legend `0fe08e19` (GPL-3.0-or-later).
    #[test]
    fn a_build_with_too_little_scratch_of_the_title_takes_the_layers() {
        let short = || C[C_SCRATCH_SHORT].load(Ordering::Relaxed);
        let before = short();
        let mut len = 0;
        // Enough, and exactly enough: the title's, and nothing of the layer's.
        assert_eq!(scratch_for(Some((0x1000, 512)), 300, &mut len), Ok(0x1000));
        assert_eq!(scratch_for(Some((0x1000, 512)), 512, &mut len), Ok(0x1000));
        assert_eq!((len, short() - before), (0, 0));
        // One byte short: a range of the layer's of the whole need, on 256 bytes.
        assert_eq!(scratch_for(Some((0x1000, 512)), 513, &mut len), Err(0));
        assert_eq!((len, short() - before), (768, 1));
        // None of the title's (a rehydrate): the next range, not counted as short.
        assert_eq!(scratch_for(None, 1, &mut len), Err(768));
        assert_eq!(scratch_for(None, 0, &mut len), Err(1024), "a need of 0 gets a range of its own too");
        assert_eq!((len, short() - before), (1280, 1));
        // Without the layer's buffer only the builds in it are taken out.
        let builds = [(0, Ok(0x1000)), (2, Err(0)), (3, Ok(0x2000)), (5, Err(768))];
        assert_eq!(on_layer_scratch(builds.into_iter()), [2, 5]);
        assert!(on_layer_scratch([(0, Ok(0x1000))].into_iter()).is_empty());
        // LARP_RT_SHORT_SCRATCH is on by default, 0/off restores the old refusal.
        assert!(crate::portswitch::on(None));
        assert!(!crate::portswitch::on(Some("0")));
        assert!(!crate::portswitch::on(Some("off")));
    }
}

#[cfg(test)]
mod lmb_opt_and_leak_tests {
    use super::*;
    use std::collections::{BTreeMap, VecDeque};
    use std::sync::{Arc, Mutex};

    #[test]
    fn own_compaction_vendor_gating_and_env_overrides() {
        assert!(!own_compaction_for(None, Some(AMD_VENDOR_ID), false));
        assert!(!own_compaction_for(None, Some(crate::vendor::NVIDIA), true));
        assert!(own_compaction_for(None, Some(crate::vendor::NVIDIA), false));
        assert!(own_compaction_for(None, Some(crate::vendor::INTEL), false));
        assert!(own_compaction_for(None, None, false));
        assert!(own_compaction_for(Some("1"), Some(AMD_VENDOR_ID), false));
        assert!(own_compaction_for(Some("1"), Some(crate::vendor::NVIDIA), true));
        assert!(own_compaction_for(Some("on"), Some(AMD_VENDOR_ID), false));
        assert!(!own_compaction_for(Some("0"), Some(crate::vendor::NVIDIA), false));
        assert!(!own_compaction_for(Some("off"), Some(crate::vendor::NVIDIA), false));
    }

    #[test]
    fn compaction_blocks_when_readers_pin_source() {
        fn can_land(readers: u32) -> bool {
            readers == 0
        }
        fn can_compact(readers: u32, compacting: u32) -> bool {
            can_land(readers) && compacting == 0
        }
        assert!(can_land(0));
        assert!(!can_land(1));
        assert!(can_compact(0, 0));
        assert!(!can_compact(1, 0));
        assert!(!can_compact(0, 1));
        assert!(!can_compact(1, 1));
    }

    #[test]
    fn spare_slabs_env_parser_defaults_and_caps() {
        assert_eq!(parse_spare_slabs(None), SPARE_SLABS_DEFAULT);
        assert_eq!(parse_spare_slabs(Some("bad")), SPARE_SLABS_DEFAULT);
        assert_eq!(parse_spare_slabs(Some("0")), 0);
        assert_eq!(parse_spare_slabs(Some(" 8 ")), 8);
        assert_eq!(parse_spare_slabs(Some("999")), 32);
    }

    #[test]
    fn transient_pool_sizing_and_limits() {
        assert!(transient_spare_fits(0, 0, 1 << 20));
        assert!(!transient_spare_fits(TRANSIENT_SPARES_MAX, 0, 256));
        assert!(!transient_spare_fits(0, TRANSIENT_SPARES_MAX_BYTES, 256));
        assert_eq!(transient_pick_index([1024, 512, 4096], 512), Some(1));
        assert_eq!(transient_pick_index([128, 256, 2048], 512), Some(2));
        // 4x need ceiling (minimum 256 KiB): 10 MiB buffer is too large for a 1 MiB request.
        assert_eq!(transient_pick_index([10 << 20], 1 << 20), None);
        assert_eq!(transient_pick_index([256 << 10], 256), Some(0));
    }

    #[test]
    fn classify_owned_compaction_gates_generation_fence_and_saving() {
        let ready_fence = crate::host::QueueFence { queue: 0, value: 1 };
        assert_eq!(
            classify_owned_compaction(1, 2, Some(ready_fence), |_| true, 8192, || 2048),
            CompactEligibility::Discard
        );
        assert_eq!(
            classify_owned_compaction(1, 1, None, |_| true, 8192, || 2048),
            CompactEligibility::Waiting
        );
        assert_eq!(
            classify_owned_compaction(1, 1, Some(ready_fence), |_| false, 8192, || 2048),
            CompactEligibility::Waiting
        );
        assert_eq!(
            classify_owned_compaction(1, 1, Some(ready_fence), |_| true, 8192, || 0),
            CompactEligibility::Discard
        );
        // Saves < 10% (7680 of 8192 = 6.25%): discard.
        assert_eq!(
            classify_owned_compaction(1, 1, Some(ready_fence), |_| true, 8192, || 7680),
            CompactEligibility::Discard
        );
        // Saves >= 1024 and >= 10%: ready, rounded up to 256 bytes.
        assert_eq!(
            classify_owned_compaction(1, 1, Some(ready_fence), |_| true, 8192, || 2000),
            CompactEligibility::Ready(1, 2048)
        );
    }

    #[test]
    fn partition_and_apply_compact_entries_handle_dedup_requeue_and_stale() {
        let l1 = Arc::new(4096u64);
        let l2 = Arc::new(2048u64);
        let mut pending = VecDeque::from([
            (0x1000, Arc::downgrade(&l1), 1),
            (0x1000, Arc::downgrade(&l1), 1), // duplicate
            (0x2000, Arc::downgrade(&l2), 2), // waiting
        ]);
        let (ready, kept) = partition_pending_compactions(
            &mut pending,
            |sz| *sz,
            |at, _, g| if at == 0x1000 { CompactEligibility::Ready(g, 1024) } else { CompactEligibility::Waiting },
        );
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].0, 0x1000);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].0, 0x2000);

        let mut swapped = 0usize;
        let mut requeued = Vec::new();
        let entries = vec![
            (0x1000, l1.clone(), 1, Arc::new(1024u64)),
            (0x2000, l2.clone(), 2, Arc::new(512u64)),
            (0x3000, l2.clone(), 3, Arc::new(256u64)),
        ];
        let count = apply_compact_entries(
            entries,
            |at, _, _, new| match at {
                0x1000 => (CompactCommitOutcome::Swapped, Some(new)),
                0x2000 => (CompactCommitOutcome::RequeueProvisional, Some(new)),
                _ => (CompactCommitOutcome::SkippedStale, Some(new)),
            },
            |n| swapped += n,
            |r| requeued = r,
            |_| {},
        );
        assert_eq!(count, 1);
        assert_eq!(swapped, 1);
        assert_eq!(requeued.len(), 1);
        assert_eq!(requeued[0].0, 0x2000);
    }

    #[test]
    fn compact_pending_drop_unmarks_and_requeues() {
        let lease = Arc::new(AtomicU32::new(1));
        static REQUEUED: Mutex<usize> = Mutex::new(0);
        fn req(v: Vec<PendingCompact<AtomicU32>>) {
            *REQUEUED.lock().unwrap() += v.len();
        }
        fn unmark(l: &AtomicU32) {
            l.fetch_sub(1, Ordering::AcqRel);
        }
        *REQUEUED.lock().unwrap() = 0;
        let pending = CompactPending::new(vec![(0x4000, lease.clone(), 7, Arc::new(AtomicU32::new(0)))], req, unmark);
        drop(pending);
        assert_eq!(lease.load(Ordering::Acquire), 0);
        assert_eq!(*REQUEUED.lock().unwrap(), 1);
    }

    #[test]
    fn decoded_page_trim_only_drops_idle_pages() {
        let busy = Arc::new(DecodePage { bytes: 256, resource: 1u32 });
        let idle1 = Arc::new(DecodePage { bytes: 256, resource: 2u32 });
        let idle2 = Arc::new(DecodePage { bytes: 256, resource: 3u32 });
        let pool = Mutex::new(vec![busy.clone(), idle1, idle2]);
        let drained = trim_decoded_pages(&pool, 0);
        assert_eq!(drained.len(), 2);
        assert_eq!(pool.lock().unwrap().len(), 1);
        assert_eq!(pool.lock().unwrap()[0].resource, 1);
        drop(busy);
    }

    #[test]
    fn slots_pruning_and_bounded_insert_work() {
        let mut map: BTreeMap<u64, u32> = BTreeMap::from([(0x1000, 1), (0x1008, 2), (0x2000, 3)]);
        assert_eq!(prune_slots_in(&mut map, 0x1000, 0x1100), 2);
        assert_eq!(map.into_keys().collect::<Vec<_>>(), vec![0x2000]);

        let live = Arc::new(42u32);
        let dead = Arc::new(7u32);
        let mut slots: BTreeMap<u64, (Arc<u32>, usize)> = BTreeMap::new();
        insert_slot_bounded(&mut slots, 0x100, (live.clone(), 1), 2);
        insert_slot_bounded(&mut slots, 0x200, (dead, 2), 2);
        // Inserting a third entry reclaims the dead (strong_count == 1) slot first.
        insert_slot_bounded(&mut slots, 0x300, (live.clone(), 3), 2);
        assert_eq!(slots.len(), 2);
        assert!(slots.contains_key(&0x100));
        assert!(!slots.contains_key(&0x200));
        assert!(slots.contains_key(&0x300));
        // When all slots are live, evicts oldest key to remain strictly bounded.
        insert_slot_bounded(&mut slots, 0x400, (live.clone(), 4), 2);
        assert_eq!(slots.len(), 2);
        assert!(!slots.contains_key(&0x100));
        assert!(slots.contains_key(&0x300));
        assert!(slots.contains_key(&0x400));
    }
}
