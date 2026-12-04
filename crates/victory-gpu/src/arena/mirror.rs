//! The arena mirrored on the card (`VICTORY_ARENA_MIRROR=1`, off by
//! default; an experiment, with `VICTORY_ARENA_UPLOAD` implied): one buffer
//! of the card's as big as the arena, whose bytes the title's CPU memory
//! sends one way, told by the writers' notices alone. No copy has a CPU
//! side, nothing is compared, snapshotted or landed.
//!
//! Why, measured with the copy counter and the upload-on-write check
//! (RTX 3080, Series S profile, 2026-12-01): the title's CPU never reads the
//! arena, no shader writes there that the title reads back, and every writer
//! tells what it wrote (DirectStorage, file reads, remaps, Bink frames, our
//! own copies, and the title's stores through its other views, which the
//! guards on those views turn into due blocks: `crate::watch`'s
//! `arena_cover`). So the arena needs no host copy per buffer, each with a
//! CPU side and a compare: one place on the card for each byte, sent when a
//! notice says it changed, is all of it.
//!
//! How:
//! - The mirror is a reserved buffer per 1 GiB window of the arena ([`WINDOW`],
//!   each made when a range first asks for it; one buffer over all 16 GiB
//!   lost the device at ~1 GB of tiles with the debug layer finding
//!   nothing, see [`WINDOW`]); its 64 KiB tiles are given memory (default heaps, [`heap_bytes`]) the
//!   first time a buffer, view or texture over them is made ([`placed`],
//!   [`texture`]). Their mapping goes to the host's queue from the
//!   submitting thread, ahead of that submission's copies and lists
//!   ([`map_pending`]). The first run mapped them from the title's recording
//!   threads, beside the queue's other calls, and lost the device as an
//!   invalid call within a minute (2026-12-01, ~1 GB of tiles; which call
//!   was not known): that is ruled out here, and so is a prelude of the
//!   title's first list recorded for the copies alone.
//! - A buffer or view over arena addresses is a copy in place over the
//!   mirror (`crate::shadow`'s `Shadow::placed`), so the refresh, compare
//!   and landing paths pass it by as they pass every placed copy. Its whole
//!   range is marked to be sent once, when it is made.
//! - What is to be sent ([`DIRTY`]) is fed by every writer's notice
//!   (`crate::arena`'s `wrote`) and by the due blocks of the title's stores
//!   through its other views ([`due`]). At each submission, after its lists'
//!   steps and before its first list, the ranges in committed tiles are read
//!   from title memory into upload memory and copied into the mirror
//!   (`crate::host`'s `arena_uploads`, a list of its own that runs first).
//!   The title writes before it submits (the console's rule, measured: ~2%
//!   of the ranges a submission reads are written while it runs, rings and
//!   streaming), so once per submission is enough.
//! - A texture there is detiled on the card from the mirror, as one in the
//!   card's memory is (`crate::texture`'s `Staging::card`): it is detiled
//!   again when a notice came for its blocks since (`crate::cardpool`'s
//!   `card_generation`, which counts the arena's notices with the mirror
//!   on). The count goes up when a notice comes (after its bytes are marked
//!   to be sent), so a texture the submission's steps look at is detiled in
//!   that submission, behind the copies; and again for what a submission
//!   sends (`crate::host`'s `arena_uploads`), so one that looked between the
//!   taking and a later notice is detiled once more at the next.
//!
//! Refused (and made as before): a range across the arena's edge or a
//! window's, past
//! `VICTORY_ARENA_MIRROR_MB` (MiB of tiles, 6144 by default), or with no
//! mirror or heap to be had; a texture the card cannot detile.
//!
//! `VICTORY_ARENA_COVER_STATS=1` (with the above; off by default): what the
//! due blocks bring per frame, and how much of it lies in ranges the card
//! reads (the mirror's buffers, views and textures) - if next to nothing,
//! the guards on the arena's other views are not needed for the mirror. With
//! it every view of the whole arena is covered at each submission, not only
//! those over the mirror's tiles: a measurement, which guards more.
//!
//! The title's 1277 MiB pool (`VICTORY_POOL_MIRROR=<MiB>`, the size of the
//! allocation to take, off by default): a second region mirrored the same
//! way. Its title memory stays where it is (the title's CPU reads it a
//! lot); the card's buffers and views over it are placed over its mirror.
//! What to send comes from the write watch's journal (one look over the
//! mirrored tiles per submission, [`sweep`], not one per copy), and from
//! the writers' notices. What shaders write there stays in the mirror, as
//! `VICTORY_WC_NO_BACK` leaves it for write-combined copies (the pool is
//! write-combined): counted, with the bytes the title's CPU wrote beside
//! them that a send then carried over them ([`line`]).
//!
//! With the copy-back off (`VICTORY_POOL_BACK=0`), `VICTORY_POOL_COHERENT=1`
//! keeps the ranges the title's CPU writes beside shader writes coherent
//! both ways, as the copy-back would, and nothing else ([`coherent_on`]).
//!
//! For a long session, two things of the arena's mirror (not the pool's, not
//! with the pages at home on the card), each on unless its switch is 0:
//! - `VICTORY_ARENA_MIRROR_GIVE_BACK` ([`give_back_on`]): a tile no placement
//!   holds any more ([`Hold`]) for `VICTORY_ARENA_MIRROR_KEEP_S` seconds (20)
//!   gives its memory back for other tiles ([`release`]), oldest first, while
//!   the mirror holds more than `VICTORY_ARENA_MIRROR_FLOOR_MB` (1024) or
//!   refused a range as full. Without it every tile ever asked for keeps its
//!   memory, and the mirror is full some minutes into the world.
//! - `VICTORY_ARENA_MIRROR_FRESH` ([`fresh_on`]): a placement has only the
//!   tiles it newly gave memory sent; the others are kept up to date by the
//!   notices, which go by the tiles with memory and not by the placements.
//!   Without it every placement has its whole range sent again.
//! - `VICTORY_ARENA_MIRROR_HEAPS_BACK` ([`heaps_back_on`]; with the give-back):
//!   a heap none of whose tiles is in use any more goes back to the system
//!   ([`let_go_empty`]), the sooner the fuller the card is ([`empty_rule`]).
//!   Without it the heaps stay for the whole run.
//! - `VICTORY_ARENA_MIRROR_COMPACT=1` ([`compact_on`], off by default; with the
//!   two above): tiles move from the emptiest heaps to free places in fuller
//!   ones, so that more heaps become empty and go back ([`moves_due`] says how,
//!   `super::compact` chooses).
//!
//! With `VICTORY_BUDGET_GUARD=1` (`crate::cardbudget`), while the card is over
//! its budget line: tiles nobody holds go after [`OVER_KEEP_MS`] and below the
//! floor too, and empty heaps go almost at once. Far over it no heap is made
//! past the floor for a range that is new to the mirror ([`guard_refuses`]): it
//! is then made as one the mirror refuses, and asked for again later
//! (`crate::shadow`'s `let_go_kept_off`). Not with the PC's own memory low. A
//! range that had mirror memory before always gets it again.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::compact;
use super::slabs::{Slabs, past_floor};

/// A tile of a reserved buffer.
const TILE: usize = 64 << 10;
/// How long a tile nobody holds keeps its memory while the card is over its
/// budget line (`crate::cardbudget::over`).
const OVER_KEEP_MS: u64 = 5_000;
/// Bytes of empty heaps that go back at one look at the most ([`let_go_empty`]).
const EMPTY_MOST: u64 = 128 << 20;
/// The card's use, in hundredths of its budget, from which empty heaps go back
/// sooner and fewer of them stay ([`empty_rule`]).
const EMPTY_FULL: u64 = 90;
/// Whose a heap is ([`Slabs`]): [`Made::idx`] of the region.
const ARENA: u8 = 0;
/// The mirror is a reserved buffer of its own per window of this many bytes
/// of the arena: one buffer over the whole 16 GiB lost the device with
/// ~1 GB of tiles mapped while the title loaded (2026-12-01, twice, the
/// D3D12 debug layer finding nothing: below the runtime). A range must lie
/// inside one window.
const WINDOW: usize = 1 << 30;
const WINDOW_TILES: usize = WINDOW / TILE;
/// Regions one `UpdateTileMappings` call takes at most.
const REGIONS: usize = 64;
/// Ranges sent are read in pieces of at most this (the lists' upload
/// memory comes in chunks of 4 MiB).
pub(crate) const PIECE: usize = 4 << 20;

/// Whether the arena is mirrored (`VICTORY_ARENA_MIRROR=1`). Read once and
/// not through `VICTORY_AB`: the arena's buffers are made over the mirror for
/// the rest of the run.
pub(crate) fn asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_ARENA_MIRROR").is_some_and(|v| v == "1") || super::homes::asked())
}

/// Whether the mirror is in use: asked for, and the arena taken
/// (`crate::arena`, upload on write).
#[inline]
pub(crate) fn on() -> bool {
    asked() && super::range().is_some()
}

/// Whether the arena's tiles show the pages' homes on the card
/// (`VICTORY_PAGES_ON_CARD=1`, `super::homes`): mapped as the title maps
/// pages, nothing sent.
#[inline]
pub(crate) fn pages() -> bool {
    super::homes::asked() && on()
}

/// Whether textures in the arena are detiled from the mirror
/// (`VICTORY_ARENA_MIRROR_TEXTURES=1`, off by default). Off, their raw bytes
/// stay in the PC's memory (staging) and only buffers and views take tiles:
/// with them on (2026-12-01, RTX 3080, Series S) the arena was textures
/// only, and their raw bytes took 3.5 GB of the card beside the detiled
/// textures, past its budget (missing textures, 18.8 fps against 21.6).
/// Whether a texture at `at` is detiled from a mirror: in the pool's with
/// [`pool_textures`], in the arena's with [`textures`].
pub(crate) fn textures_at(at: u64) -> bool {
    in_pool(at as usize) && pool_textures() || textures()
}

/// `VICTORY_POOL_MIRROR_TEXTURES=1` (off by default): textures in the pool
/// detiled from its mirror. Off, they are read from title memory as before:
/// with them on they flickered (2026-12-01), render targets kept off or not.
fn pool_textures() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_POOL_MIRROR_TEXTURES").is_some_and(|v| v == "1"))
}

pub(crate) fn textures() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    on() && *ON.get_or_init(|| std::env::var_os("VICTORY_ARENA_MIRROR_TEXTURES").is_some_and(|v| v == "1"))
}

/// `VICTORY_ARENA_COVER_STATS=1`: the due blocks' line ([`due`]).
fn stats_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_ARENA_COVER_STATS").is_some_and(|v| v == "1"))
}

/// `VICTORY_ARENA_MIRROR_MAX_MB=<MiB>` (unset: no limit): an arena range
/// bigger is left to the shadow. With the whole arena mirrored (2026-12-01,
/// RTX 3080, Series S) a few huge buffers and views took 3.4 GB of tiles and
/// the card paged (8 fps); 80 MB of small ones took 5.8 ms of refreshes a
/// frame off the recording threads.
fn too_big(len: usize) -> bool {
    static MAX: OnceLock<Option<usize>> = OnceLock::new();
    MAX.get_or_init(|| std::env::var("VICTORY_ARENA_MIRROR_MAX_MB").ok().and_then(|v| v.trim().parse::<usize>().ok()).map(|mb| mb << 20))
        .is_some_and(|max| len > max)
}

/// The most tiles given memory (`VICTORY_ARENA_MIRROR_MB`, MiB; 6144).
fn most_tiles() -> u64 {
    static MOST: OnceLock<u64> = OnceLock::new();
    *MOST.get_or_init(|| {
        let mb = std::env::var("VICTORY_ARENA_MIRROR_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(6144);
        (mb << 20) / TILE as u64
    })
}

/// Whether the arena's tiles nobody holds give their memory back
/// (`VICTORY_ARENA_MIRROR_GIVE_BACK`, on unless 0; never with the pages at
/// home on the card, whose tiles show homes). Asked once, when the arena's
/// mirror is made ([`Made::gives_back`] from then on).
fn give_back_on() -> bool {
    !super::homes::asked() && std::env::var_os("VICTORY_ARENA_MIRROR_GIVE_BACK").is_none_or(|v| v != "0")
}

/// Whether a placement over the arena has only the tiles it newly gave
/// memory sent (`VICTORY_ARENA_MIRROR_FRESH`, on unless 0), not its whole
/// range: a tile with memory is kept up to date by the writers' notices
/// whether a placement is over it or not ([`mark`], and [`sweep`] for the
/// due blocks).
fn fresh_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !super::homes::asked() && std::env::var_os("VICTORY_ARENA_MIRROR_FRESH").is_none_or(|v| v != "0"))
}

/// `VICTORY_ARENA_MIRROR_KEEP_S` in milliseconds (20 s; 1 s at least): how
/// long a tile keeps its memory after its last placement went. Also how long
/// a window over the mirror nothing asks for is kept at the most
/// (`crate::shadow`'s `let_go_idle`).
pub(crate) fn keep_ms() -> u64 {
    static MS: OnceLock<u64> = OnceLock::new();
    *MS.get_or_init(|| {
        let s = std::env::var("VICTORY_ARENA_MIRROR_KEEP_S").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(20);
        s.clamp(1, 1_000_000) * 1000
    })
}

/// `VICTORY_ARENA_MIRROR_FLOOR_MB` (1024) in tiles: no more is given back
/// once the arena's mirror holds no more than this.
fn floor_tiles() -> usize {
    static FLOOR: OnceLock<usize> = OnceLock::new();
    *FLOOR.get_or_init(|| {
        let mb = std::env::var("VICTORY_ARENA_MIRROR_FLOOR_MB").ok().and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1024);
        mb.saturating_mul(1 << 20) / TILE
    })
}

/// Whether a heap with no tile in use goes back to the system
/// (`VICTORY_ARENA_MIRROR_HEAPS_BACK`, on unless 0; with the give-back, and
/// never the pool's, whose tiles are not released).
fn heaps_back_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| give_back_on() && std::env::var_os("VICTORY_ARENA_MIRROR_HEAPS_BACK").is_none_or(|v| v != "0"))
}

/// Whether tiles move to make heaps empty ([`moves_due`];
/// `VICTORY_ARENA_MIRROR_COMPACT=1`, off by default; not without
/// [`heaps_back_on`], as it would give nothing back). Read once.
pub(crate) fn compact_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_ARENA_MIRROR_COMPACT").is_some_and(|v| v == "1") && heaps_back_on())
}

/// The size of the heaps the tiles are taken from
/// (`VICTORY_ARENA_MIRROR_HEAP_MB`: 4, 8, 16, 32 or 64; 16 unless set). It was
/// 64 MiB: a heap goes back only when all of it is free, and what is asked for
/// together and let go together is a few MiB. Smaller ones cost more calls: each
/// is made under [`HEAPS`]' lock, which the submitting thread waits for, and the
/// world's first second asks for 1.4 GB (90 heaps of 16 MiB, 360 of 4).
fn heap_bytes() -> u64 {
    static BYTES: OnceLock<u64> = OnceLock::new();
    *BYTES.get_or_init(|| heap_size(std::env::var("VICTORY_ARENA_MIRROR_HEAP_MB").ok().as_deref()))
}

/// [`heap_bytes`]' reading of its switch.
fn heap_size(v: Option<&str>) -> u64 {
    let mb = v.and_then(|v| v.trim().parse::<u64>().ok()).filter(|mb| matches!(mb, 4 | 8 | 16 | 32 | 64)).unwrap_or(16);
    mb << 20
}

/// What becomes of the arena's empty heaps of `heap` bytes: after how many
/// milliseconds empty one goes back, how many stay for what comes next, and how
/// many go at one look at the most. By how full the card is (`percent`, its use
/// in hundredths of its budget): with room heaps stay, as the mirror grows and
/// shrinks by hundreds of MB all the time and a heap made anew costs a call. Over
/// the guard's line (`over`) none stays.
fn empty_rule(percent: u64, over: bool, heap: u64) -> (u64, usize, usize) {
    let heaps = |bytes: u64| (bytes / heap).max(1) as usize;
    let (wait, kept) = if over {
        (1_000, 0)
    } else if percent >= EMPTY_FULL {
        (5_000, heaps(64 << 20))
    } else {
        (30_000, heaps(256 << 20))
    };
    (wait, kept, heaps(EMPTY_MOST))
}

/// Tiles of a heap ([`heap_bytes`]).
fn heap_tiles() -> usize {
    heap_bytes() as usize / TILE
}

/// Tiles released at one look at the most (256 MiB of them).
const RELEASE_MOST: usize = 4096;

/// The mirror: the arena it is made for, its windows' reserved buffers
/// (each made when a range first asks for it), which tiles have been given
/// memory (a bit each, set when given out, [`commit`], cleared when released,
/// [`release`]) and which are mapped on the queue ([`map_pending`], which
/// never maps one twice).
struct Made {
    /// 0 the arena, 1 the pool ([`made_by`]).
    idx: u8,
    /// The write watch's asking the pool's last look went up to ([`sweep`]).
    asked: AtomicU64,
    /// The pool's pages: the asking that found each written, as last sent
    /// (none for the arena).
    sent: Box<[AtomicU64]>,
    at: usize,
    len: usize,
    windows: Box<[OnceLock<Option<Window>>]>,
    committed: Box<[AtomicU64]>,
    mapped: Box<[AtomicU64]>,
    /// With the give-back ([`Made::gives_back`]; else none), a tile each: how
    /// many placements hold it ([`Hold`]; raised under [`HEAPS`]' lock,
    /// lowered without), when the last of them let go of it (milliseconds,
    /// the low 32 bits of `crate::host::coarse_ms`), and the heap tile it
    /// was last given, plus one (0: it never had one; under [`HEAPS`]' lock).
    refs: Box<[AtomicU32]>,
    since: Box<[AtomicU32]>,
    place: Box<[AtomicU32]>,
}

/// A window's reserved buffer and its card address.
struct Window {
    buffer: ID3D12Resource,
    gpu: u64,
}

/// Windows made, for the frame line.
static WINDOWS: AtomicU64 = AtomicU64::new(0);

// SAFETY: D3D12 objects are free-threaded; the bits are atomics.
unsafe impl Send for Made {}
// SAFETY: as above.
unsafe impl Sync for Made {}

/// Made once, the first time a range asks for it with the arena taken
/// (`None`: it could not be; said once, and every range is refused).
static MADE: OnceLock<Option<Made>> = OnceLock::new();

/// The heaps the tiles have. A heap tile is named by one number
/// (`super::slabs`).
struct Heaps {
    /// The heaps and which of their tiles are free, the arena's ([`ARENA`]) and
    /// the pool's apart.
    slabs: Slabs<ID3D12Heap>,
    /// Heap tiles in use: of tiles with memory and of those `leaving`.
    tiles: u64,
    /// Mappings given out and not yet put on the queue, in order
    /// ([`map_pending`]): the first tile, how many, the heap and the tile in
    /// it; no heap: the tiles' mapping is to go ([`Gone`]).
    pending: Vec<(u8, u32, u32, Option<ID3D12Heap>, u32)>,
    /// The arena's tiles released ([`release`]) whose last readers on the
    /// card may still run: the heap tile each is mapped to, and the number of
    /// its release. One asked for again meanwhile is taken out (it is mapped
    /// as it was, [`commit`]); the others go when their [`Gone`] is dropped.
    leaving: BTreeMap<u32, (u32, u64)>,
    /// Tiles released since the start.
    released: u64,
    /// Heaps given back to the system since the start ([`let_go_empty`]).
    let_go: u64,
    /// Of them, those the compaction emptied ([`moves_due`]).
    compacted: u64,
    /// The arena's tiles given memory since the start ([`give`]).
    given: u64,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Heaps {}

/// [`DIRTY`]'s lock may be taken under this one, never the other way round.
static HEAPS: std::sync::LazyLock<Mutex<Heaps>> = std::sync::LazyLock::new(|| {
    Mutex::new(Heaps {
        slabs: Slabs::new(heap_tiles()),
        tiles: 0,
        pending: Vec::new(),
        leaving: BTreeMap::new(),
        released: 0,
        let_go: 0,
        compacted: 0,
        given: 0,
    })
});

/// A range was refused as full since the last look: tiles are given back
/// below the floor too ([`release`]).
static FULL: AtomicBool = AtomicBool::new(false);
/// Tiles given memory again after a release, since the start.
static AGAIN: AtomicU64 = AtomicU64::new(0);
/// Bytes to be sent for tiles newly given memory, since the last frame line
/// ([`fresh_on`]).
static FRESH_BYTES: AtomicU64 = AtomicU64::new(0);

/// The ranges to send, start to end, apart and not touching; every one in
/// committed tiles (a notice that saw a tile just before it was released may
/// leave a range in it: [`take_dirty`] leaves it out).
static DIRTY: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

/// The ranges the card reads through the mirror (its buffers, views and
/// textures), for [`due`]'s line only (`VICTORY_ARENA_COVER_STATS=1`).
static USED: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

/// Why a range was not made over the mirror.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refused {
    /// It reaches past the arena's edge.
    Edge,
    /// The mirror could not be made.
    NoMirror,
    /// `VICTORY_ARENA_MIRROR_MB` is reached.
    Full,
    /// No heap for its tiles.
    NoHeap,
    /// It reaches across a window's edge ([`WINDOW`]).
    AcrossWindows,
    /// A texture the card cannot detile.
    NoDetile,
    /// In the pool, over memory shaders write (`VICTORY_POOL_MIRROR_LIST`),
    /// or the census is taken (`VICTORY_POOL_CENSUS`).
    Written,
    /// No upload memory at a submission: its bytes are sent at the next.
    NoUpload,
    /// In the arena, bigger than `VICTORY_ARENA_MIRROR_MAX_MB` ([`too_big`]).
    TooBig,
    /// The card is far over its budget, the range is new to the mirror and
    /// would take a new heap (`VICTORY_BUDGET_GUARD=1`, [`guard_refuses`]).
    OverBudget,
}

const REFUSED: usize = Refused::OverBudget as usize + 1;
const REFUSED_NAMES: [&str; REFUSED] = ["across the arena's edge", "no mirror", "mirror full", "no heap", "across a 1 GiB window", "texture not detiled on the card", "pool memory shaders write (or the census)", "no upload memory (sent later)", "in the arena, bigger than VICTORY_ARENA_MIRROR_MAX_MB", "new, with the card far over its budget (VICTORY_BUDGET_GUARD)"];

/// Since the last frame line.
static REFUSALS: [AtomicU64; REFUSED] = [const { AtomicU64::new(0) }; REFUSED];
/// Buffers and views made over the mirror, textures, textures detiled from
/// it; ranges sent, their bytes and the microseconds the reading took;
/// submissions that sent any.
static COUNTS: [AtomicU64; 39] = [const { AtomicU64::new(0) }; 39];
const BUFFERS: usize = 0;
const TEXTURES: usize = 1;
const DETILED: usize = 2;
const SENT: usize = 3;
const SENT_BYTES: usize = 4;
const SENT_US: usize = 5;
const SUBMISSIONS: usize = 6;
/// Tile mappings put on the queue.
const MAPPINGS: usize = 7;
/// The pool's looks at the write watch, microseconds; bytes shaders were
/// declared to write in its mirror; bytes of pages the title's CPU wrote,
/// sent over what shaders were declared to write.
const SWEEP_US: usize = 8;
const SHADER_BYTES: usize = 9;
const CLOBBERED: usize = 10;
/// The pool's copy-back ([`land_backs`]): bytes read out of the mirror (each
/// twice), bytes put into title memory, microseconds landing, submissions
/// whose reads were dropped unlanded.
const BACK_READ: usize = 11;
const BACK_PUT: usize = 12;
const BACK_US: usize = 13;
const BACK_LOST: usize = 14;
/// Textures over the pool read from title memory (not the mirror) whose
/// bytes shaders were declared to write over the mirror: refreshes, bytes.
const TEX_GPU: usize = 15;
const TEX_GPU_BYTES: usize = 16;
/// Bytes the write watch found the title's CPU wrote in the pool (sent).
const SWEPT: usize = 17;
/// Microseconds on the submitting thread: sending to the mirrors
/// (`arena_uploads::send`), then (19 on) recording the pool's copy-back
/// (`pool_back`): all of it, planning, its buffers, recording ([`timed`]).
const SEND_US: usize = 18;

/// Time on the submitting thread since `from`: 0 sending, 1 the copy-back.
/// (2: planning it, 3: its buffers, 4: recording it.)
pub(crate) fn timed(what: usize, from: std::time::Instant) {
    COUNTS[SEND_US + what.min(4)].fetch_add(from.elapsed().as_micros() as u64, Relaxed);
}

/// The copy-back's parts (0), and bytes of new copy (1) and packed (2)
/// buffers made.
pub(crate) fn counted(what: usize, n: u64) {
    COUNTS[23 + what.min(2)].fetch_add(n, Relaxed);
}
/// [`due`]'s tallies: blocks, then of their 4 KiB pages those in ranges the
/// card reads, those in committed tiles outside them, and the rest.
static DUE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(crate) fn refused(why: Refused) {
    REFUSALS[why as usize].fetch_add(1, Relaxed);
}

/// The mirror, made now if it is not yet (with the arena taken).
fn made() -> Option<&'static Made> {
    let (at, end) = super::range()?;
    let made = MADE.get_or_init(|| make(at, end - at)).as_ref()?;
    // (The arena freed and another taken: not this mirror's.)
    (made.at == at && made.len == end - at).then_some(made)
}

fn make(at: usize, len: usize) -> Option<Made> {
    crate::host::host()?;
    let tiles = len.div_ceil(TILE);
    tracing::info!(
        at = format_args!("{at:#x}"),
        bytes = format_args!("{len:#x}"),
        window_mb = WINDOW >> 20,
        most_mb = (most_tiles() * TILE as u64) >> 20,
        give_back = give_back_on(),
        fresh = fresh_on(),
        keep_s = keep_ms() / 1000,
        floor_mb = (floor_tiles() * TILE) >> 20,
        heap_mb = heap_bytes() >> 20,
        heaps_back = heaps_back_on(),
        "arena mirror: a reserved buffer per window of the arena, made when first asked for; tiles get memory as buffers, views and textures are made over them (VICTORY_ARENA_MIRROR=1)"
    );
    let _ = tiles;
    Some(region(0, at, len))
}

/// A region's mirror, nothing of it made yet.
fn region(idx: u8, at: usize, len: usize) -> Made {
    let tiles = len.div_ceil(TILE);
    let words = || (0..tiles.div_ceil(64)).map(|_| AtomicU64::new(0)).collect();
    let counted = if idx == 0 && give_back_on() { tiles } else { 0 };
    let per_tile = || -> Box<[AtomicU32]> { (0..counted).map(|_| AtomicU32::new(0)).collect() };
    Made {
        idx,
        asked: AtomicU64::new(0),
        sent: if idx == 1 { (0..len.div_ceil(4096)).map(|_| AtomicU64::new(0)).collect() } else { Box::new([]) },
        at,
        len,
        windows: (0..len.div_ceil(WINDOW)).map(|_| OnceLock::new()).collect(),
        committed: words(),
        mapped: words(),
        refs: per_tile(),
        since: per_tile(),
        place: per_tile(),
    }
}

/// The pool's mirror (`VICTORY_POOL_MIRROR`), made when the title allocates
/// it ([`pool_allocated`]).
static POOL: OnceLock<Option<Made>> = OnceLock::new();

/// The size of the allocation `VICTORY_POOL_MIRROR` takes, in bytes.
fn pool_size() -> Option<usize> {
    static SIZE: OnceLock<Option<usize>> = OnceLock::new();
    *SIZE.get_or_init(|| {
        std::env::var("VICTORY_POOL_MIRROR").ok().as_deref().and_then(pool_bytes)
    })
}

/// [`pool_size`]'s reading of `VICTORY_POOL_MIRROR` (MiB), without the
/// environment: its bytes, `None` for 0 or not a number.
fn pool_bytes(v: &str) -> Option<usize> {
    v.trim().parse::<usize>().ok().filter(|&mb| mb > 0).map(|mb| mb << 20)
}

/// Whether title address `at` lies in the pool's mirror.
#[inline]
pub(crate) fn in_pool(at: usize) -> bool {
    POOL.get().and_then(Option::as_ref).is_some_and(|m| (m.at..m.at + m.len).contains(&at))
}

/// Whether title address `at` lies in a tile of the pool's mirror that has
/// card memory (for `super::remaps`' line).
pub(crate) fn pool_on_card(at: usize) -> bool {
    POOL.get().and_then(Option::as_ref).is_some_and(|m| (m.at..m.at + m.len).contains(&at) && m.is_committed((at - m.at) / TILE))
}

/// Whether `[at, end)` meets the pool's mirror.
#[inline]
pub(crate) fn meets_pool(at: usize, end: usize) -> bool {
    POOL.get().and_then(Option::as_ref).is_some_and(|m| at < m.at + m.len && end > m.at)
}

/// A texture over `[at, at + len)` of the pool is refreshed from title
/// memory, not the mirror: counted if shaders were declared to write there.
pub(crate) fn texture_read(at: usize, len: usize) {
    if !meets_pool(at, at + len) {
        return;
    }
    let gpu = GPU_WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    if meets(&gpu, at, at + len) {
        drop(gpu);
        COUNTS[TEX_GPU].fetch_add(1, Relaxed);
        COUNTS[TEX_GPU_BYTES].fetch_add(len as u64, Relaxed);
    }
}

/// Whether a refresh of `[at, at + len)` of a copy in place is left out
/// (`VICTORY_POOL_REFRESH_SKIP=1`, off by default): it lies in the pool's
/// mirror, whose bytes `send` keeps. Counted. Some textures went gray with
/// it on (2026-12-01): not yet to be relied on.
pub(crate) fn skips_refresh(at: usize, len: usize) -> bool {
    static SKIP: OnceLock<bool> = OnceLock::new();
    if !pool_on() || !*SKIP.get_or_init(|| std::env::var_os("VICTORY_POOL_REFRESH_SKIP").is_some_and(|v| v == "1")) {
        return false;
    }
    let Some(made) = POOL.get().and_then(Option::as_ref) else {
        return false;
    };
    if !lies_in(at, len, made.at, made.len) {
        return false;
    }
    COUNTS[26].fetch_add(1, Relaxed);
    COUNTS[27].fetch_add(len as u64, Relaxed);
    true
}

/// The write watch made `[from, to)` read-only (a guard): its bytes in the
/// pool (28) and elsewhere (29) counted.
pub(crate) fn guarded_blocks(from: usize, to: usize) {
    let (pool, len) = (pool_share(from, to, POOL.get().and_then(Option::as_ref).map(|m| (m.at, m.len))), to - from);
    COUNTS[28].fetch_add(pool as u64, Relaxed);
    COUNTS[29].fetch_add((len - pool) as u64, Relaxed);
}

/// Whether `[at, at + len)` lies whole in the `pool_len` bytes at `pool`
/// ([`skips_refresh`]).
fn lies_in(at: usize, len: usize, pool: usize, pool_len: usize) -> bool {
    !(at < pool || at + len > pool + pool_len)
}

/// The bytes of `[from, to)` in the pool's mirror (`pool`: its address and
/// bytes, if made), for [`guarded_blocks`]: the rest lie elsewhere.
fn pool_share(from: usize, to: usize, pool: Option<(usize, usize)>) -> usize {
    match pool {
        Some((at, len)) => to.min(at + len).saturating_sub(from.max(at)),
        None => 0,
    }
}

/// The refreshes elsewhere that copied, by 64 MiB of address: refreshes,
/// bytes, microseconds, an address seen there.
static ELSEWHERE: Mutex<BTreeMap<usize, (u64, u64, u64, usize)>> = Mutex::new(BTreeMap::new());

/// The largest of [`ELSEWHERE`] since the last line, each with the
/// allocation it lies in (`VirtualQuery`: base, bytes, type, protection).
fn elsewhere_line(frames: f64) -> String {
    let taken = std::mem::take(&mut *ELSEWHERE.lock().unwrap_or_else(|e| e.into_inner()));
    let mut all: Vec<(usize, (u64, u64, u64, usize))> = taken.into_iter().collect();
    let (buckets, n_all) = (all.len(), all.iter().map(|b| b.1.0).sum::<u64>());
    // (By time: the many small ones count.)
    all.sort_unstable_by_key(|c| std::cmp::Reverse(c.1.2));
    all.truncate(8);
    let mut out = format!(" {buckets} buckets, {:.0} refreshes;", n_all as f64 / frames);
    for (bucket, (n, bytes, us, seen)) in all {
        use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a query of our own process's address space into a local.
        let got = unsafe { VirtualQuery(seen as *const _, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) };
        let what = if got == 0 {
            String::from("?")
        } else {
            format!(
                "alloc {:#x} region {:#x}+{:#x} type {:#x} protect {:#x}",
                info.AllocationBase as usize,
                info.BaseAddress as usize,
                info.RegionSize,
                info.Type,
                info.AllocationProtect
            )
        };
        out.push_str(&format!(
            " [{:#x}: {:.0} refreshes, {:.2} MB, {:.2} ms; {what}]",
            bucket << 26,
            n as f64 / frames,
            bytes as f64 / frames / 1e6,
            us as f64 / frames / 1e3
        ));
    }
    out
}

/// A copy's refresh from title address `from` copied `bytes` in `us`:
/// counted by region (the pool, the arena, the rest): refreshes, bytes,
/// microseconds (30 on).
pub(crate) fn refreshed(from: usize, bytes: u64, us: u64) {
    let region = if in_pool(from) {
        0
    } else if crate::arena::range().is_some_and(|(a, b)| (a..b).contains(&from)) {
        1
    } else {
        2
    };
    if region == 2 && bytes != 0 {
        let mut b = ELSEWHERE.lock().unwrap_or_else(|e| e.into_inner());
        let e = b.entry(from >> 26).or_insert((0, 0, 0, from));
        e.0 += 1;
        e.1 += bytes;
        e.2 += us;
    }
    COUNTS[30 + region * 3].fetch_add(1, Relaxed);
    COUNTS[31 + region * 3].fetch_add(bytes, Relaxed);
    COUNTS[32 + region * 3].fetch_add(us, Relaxed);
}

/// Whether the pool is mirrored.
#[inline]
pub(crate) fn pool_on() -> bool {
    POOL.get().is_some_and(Option::is_some)
}

/// The title allocated `[at, at + len)`: the pool, if it is the one
/// `VICTORY_POOL_MIRROR` asks for (the first of its size).
pub(crate) fn pool_allocated(at: usize, len: usize) {
    if pool_size() != Some(len) || POOL.get().is_some() {
        return;
    }
    if POOL.set(Some(region(1, at, len))).is_ok() {
        tracing::info!(
            at = format_args!("{at:#x}"),
            bytes = format_args!("{len:#x}"),
            "pool mirror: the title's pool mirrored on the card, a reserved buffer per window, tiles as buffers and views are made over them; \
             sent as the write watch and the writers tell (VICTORY_POOL_MIRROR)"
        );
    }
}

/// `VICTORY_POOL_CENSUS=<file>` (with `VICTORY_POOL_MIRROR`): nothing of the
/// pool is mirrored; the ranges shaders are declared to write there, as
/// offsets from its start, are written to the file at each frame line, for
/// `VICTORY_POOL_MIRROR_LIST`.
fn census_path() -> Option<&'static std::path::Path> {
    static PATH: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| std::env::var_os("VICTORY_POOL_CENSUS").filter(|p| !p.is_empty()).map(Into::into)).as_deref()
}

/// The census's ranges, offsets from the pool's start.
static CENSUS: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

/// `VICTORY_POOL_MIRROR_LIST=<file>`: the ranges of the pool shaders write
/// (offsets, `0xoffset+0xbytes` a line, as the census writes them), which
/// stay off the mirror (copies as always, what shaders write landed): only
/// the rest is mirrored. Unset: all of it.
fn written_list() -> &'static BTreeMap<usize, usize> {
    static LIST: OnceLock<BTreeMap<usize, usize>> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut list = BTreeMap::new();
        let Some(path) = std::env::var_os("VICTORY_POOL_MIRROR_LIST").filter(|p| !p.is_empty()) else {
            return list;
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => {
                tracing::warn!("VICTORY_POOL_MIRROR_LIST: not read, the whole pool mirrored: {e}");
                return list;
            }
        };
        let hex = |s: &str| usize::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok();
        for line in text.lines() {
            if let Some((at, len)) = line.split('#').next().and_then(|l| l.trim().split_once('+'))
                && let (Some(at), Some(len)) = (hex(at), hex(len))
            {
                insert(&mut list, at, at + len);
            }
        }
        tracing::info!(
            ranges = list.len(),
            mb = list.iter().map(|(a, b)| b - a).sum::<usize>() >> 20,
            "VICTORY_POOL_MIRROR_LIST: pool memory shaders write, kept off the mirror"
        );
        list
    })
}

/// Shaders of a submission may write `[at, at + len)` (every copy's
/// declaration, `crate::shadow`): in the pool, noted for the census.
pub(crate) fn census_wrote(at: u64, len: u64) {
    if census_path().is_none() {
        return;
    }
    let Some(made) = POOL.get().and_then(Option::as_ref) else {
        return;
    };
    let (from, to) = ((at as usize).max(made.at), (at as usize).saturating_add(len as usize).min(made.at + made.len));
    if from < to {
        insert(&mut CENSUS.lock().unwrap_or_else(|e| e.into_inner()), from - made.at, to - made.at);
    }
}

/// The census to its file (at the frame line).
fn census_write() {
    let Some(path) = census_path() else {
        return;
    };
    let census = CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    let mut text = format!("# pool memory shaders were declared to write: {} ranges, {} MiB\n", census.len(), census.iter().map(|(a, b)| b - a).sum::<usize>() >> 20);
    for (a, b) in census.iter() {
        text.push_str(&format!("{a:#x}+{:#x}\n", b - a));
    }
    drop(census);
    if let Err(e) = std::fs::write(path, text) {
        tracing::warn!("VICTORY_POOL_CENSUS: not written: {e}");
    }
}

/// Whether the card reads title address `at` of the arena through the
/// mirror: it lies in a tile that has memory (with the pages at home on the
/// card, the home of the page the title shows there). For the homes' check.
pub(crate) fn card_sees(at: usize) -> bool {
    MADE.get()
        .and_then(Option::as_ref)
        .is_some_and(|made| (made.at..made.at + made.len).contains(&at) && made.is_committed((at - made.at) / TILE))
}

/// Whether the card reads any of title memory `[from, to)` in the arena
/// through the mirror's buffers, views or textures, as far as the ranges
/// noted with `VICTORY_ARENA_COVER_STATS=1` say; `None` without it.
pub(crate) fn card_reads(from: usize, to: usize) -> Option<bool> {
    stats_on().then(|| meets(&USED.lock().unwrap_or_else(|e| e.into_inner()), from, to))
}

/// A region's mirror by its index.
fn made_by(idx: u8) -> Option<&'static Made> {
    match idx {
        0 => MADE.get().and_then(Option::as_ref),
        _ => POOL.get().and_then(Option::as_ref),
    }
}

/// The mirror (made) holding title address `at`.
fn region_of(at: usize) -> Option<&'static Made> {
    [0, 1].into_iter().filter_map(made_by).find(|m| (m.at..m.at + m.len).contains(&at))
}

impl Made {
    /// Window `i`'s buffer, made now if it is not yet (`None`: it could not
    /// be; said once).
    fn window(&self, i: usize) -> Option<&Window> {
        self.windows
            .get(i)?
            .get_or_init(|| {
                let host = crate::host::host()?;
                let bytes = WINDOW.min(self.len - i * WINDOW) as u64;
                let mut buffer: Option<ID3D12Resource> = None;
                // SAFETY: a valid description; the out pointer is ours.
                let made = unsafe {
                    host.device.CreateReservedResource(&crate::cardpool::buffer_desc(bytes), D3D12_RESOURCE_STATE_COMMON, None, &mut buffer)
                };
                let buffer = match (made, buffer) {
                    (Ok(()), Some(buffer)) => buffer,
                    (made, _) => {
                        tracing::warn!(error = ?made.err(), window = i, bytes, "arena mirror: CreateReservedResource failed for a window; its ranges are made as before");
                        return None;
                    }
                };
                let at = self.at + i * WINDOW;
                crate::host::name(&buffer, || format!("the arena {at:#x}+{bytes:#x} mirrored"));
                // SAFETY: a live buffer.
                let gpu = unsafe { buffer.GetGPUVirtualAddress() };
                WINDOWS.fetch_add(1, Relaxed);
                Some(Window { buffer, gpu })
            })
            .as_ref()
    }

    /// The made window over title address `at` (in the arena), and the
    /// offset of `at` in it.
    fn window_of(&self, at: usize) -> Option<(&Window, u64)> {
        let window = self.windows.get((at - self.at) / WINDOW)?.get()?.as_ref()?;
        Some((window, ((at - self.at) % WINDOW) as u64))
    }

    fn is_committed(&self, tile: usize) -> bool {
        self.committed.get(tile / 64).is_some_and(|w| w.load(SeqCst) & (1 << (tile % 64)) != 0)
    }

    /// The tiles of `[from, to)` (tile numbers) with memory, as runs.
    fn committed_runs(&self, from: usize, to: usize) -> Vec<(usize, usize)> {
        runs(&self.committed, from, to)
    }

    /// Whether its tiles nobody holds give their memory back
    /// ([`give_back_on`] when it was made; the arena's only).
    fn gives_back(&self) -> bool {
        !self.refs.is_empty()
    }
}

/// The tiles `[from, to)` of the arena's mirror, held by a placement over
/// them (`crate::shadow`'s `Shadow::tiles`): while it lives they keep their
/// memory. Dropped on any thread: it lowers the counts and takes no lock.
pub(crate) struct Hold {
    made: &'static Made,
    from: usize,
    to: usize,
}

impl Hold {
    /// Under [`HEAPS`]' lock, before the tiles are looked at ([`commit`]):
    /// [`release`] looks at the counts under it, so a tile found with memory
    /// after this keeps it.
    fn over(made: &'static Made, from: usize, to: usize) -> Hold {
        hold_tiles(&made.refs, from, to);
        Hold { made, from, to }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let_go_tiles(&self.made.refs, &self.made.since, self.from, self.to, crate::host::coarse_ms() as u32);
    }
}

/// A placement more over the tiles `[from, to)`.
fn hold_tiles(refs: &[AtomicU32], from: usize, to: usize) {
    for held in &refs[from..to] {
        held.fetch_add(1, SeqCst);
    }
}

/// A placement less over the tiles `[from, to)`, at `now`. The moment is
/// noted before the count goes down: who finds a count at zero finds the
/// moment of the drop that brought it there, or a later one.
fn let_go_tiles(refs: &[AtomicU32], since: &[AtomicU32], from: usize, to: usize, now: u32) {
    for (held, at) in refs[from..to].iter().zip(&since[from..to]) {
        at.store(now, SeqCst);
        held.fetch_sub(1, SeqCst);
    }
}

/// Milliseconds from `since` to `now`, both counting round; 0 for a moment
/// another thread noted after `now` was read.
fn age(now: u32, since: u32) -> u32 {
    let age = now.wrapping_sub(since);
    if age > u32::MAX / 2 { 0 } else { age }
}

/// Of the tiles that may go (age, tile), which do: the `spare` oldest, oldest
/// first.
fn to_release(mut idle: Vec<(u32, usize)>, spare: usize) -> Vec<usize> {
    idle.sort_unstable_by_key(|&(age, tile)| (std::cmp::Reverse(age), tile));
    idle.truncate(spare);
    idle.into_iter().map(|(_, tile)| tile).collect()
}

/// How many tiles may go at a look: those past `floor` of the `held`, or with
/// a range refused as full (`full`) whatever is held; [`RELEASE_MOST`] at the
/// most.
fn spare_tiles(held: usize, floor: usize, full: bool) -> usize {
    if full { RELEASE_MOST } else { held.saturating_sub(floor).min(RELEASE_MOST) }
}

/// The heap tile of `tile`, whose release `number` is over, if it has not
/// been taken back since (nor released again: that one's end gives it back).
fn left(leaving: &mut BTreeMap<u32, (u32, u64)>, tile: u32, number: u64) -> Option<u32> {
    let &(slot, released) = leaving.get(&tile)?;
    if released != number {
        return None;
    }
    leaving.remove(&tile);
    Some(slot)
}

/// At a submission, on the submitting thread, at most once a second
/// ([`sweep`]): the arena's tiles nobody has held for [`keep_ms`] are
/// released, oldest first, down to [`floor_tiles`] or, when a range was
/// refused as full, all of them ([`RELEASE_MOST`] at a time). With the card
/// over its budget line (`crate::cardbudget::over`) those nobody has held for
/// [`OVER_KEEP_MS`], all of them.
///
/// A tile released is without memory for everyone from here on: the notices
/// leave it out, what was to be sent of it is dropped, and [`commit`] gives it
/// memory anew. On the card nothing changes yet: it stays mapped, and its
/// heap tile stays its own, until every submission begun or made by now has
/// finished ([`Gone`], retired behind them). Asked for again before that it
/// gets the same heap tile back, with nothing mapped. So no submission ever
/// sees a tile's memory change hands under it.
fn release(made: &Made) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::coarse_ms();
    if !made.gives_back() {
        return;
    }
    // (One look at a time: the claim of the second is atomic.)
    let last = LAST.load(Relaxed);
    if now < last + 1000 || LAST.compare_exchange(last, now, Relaxed, Relaxed).is_err() {
        return;
    }
    let over = crate::cardbudget::over();
    let keep = if over { keep_ms().min(OVER_KEEP_MS) } else { keep_ms() };
    let full = FULL.swap(false, Relaxed) || over;
    let (mut held, mut idle) = (0, Vec::new());
    for (a, b) in made.committed_runs(0, made.refs.len()) {
        held += b - a;
        for tile in a..b {
            if made.refs[tile].load(SeqCst) == 0 {
                let age = age(now as u32, made.since[tile].load(SeqCst));
                if u64::from(age) >= keep {
                    idle.push((age, tile));
                }
            }
        }
    }
    // (Nothing may go: no sort of the idle tiles.)
    let spare = spare_tiles(held, floor_tiles(), full);
    if spare == 0 || idle.is_empty() {
        return;
    }
    let tiles = to_release(idle, spare);
    let mut gone = Vec::with_capacity(tiles.len());
    {
        let mut heaps = HEAPS.lock().unwrap_or_else(|e| e.into_inner());
        // (Held to the end: what [`commit`] marks of a tile it gives memory
        // again comes after the tile was taken out here.)
        let mut dirty = DIRTY.lock().unwrap_or_else(|e| e.into_inner());
        for tile in tiles {
            // Held again since the look.
            if made.refs[tile].load(SeqCst) != 0 {
                continue;
            }
            // (And let go of again since: a fresh moment keeps it for `keep`.)
            if u64::from(age(now as u32, made.since[tile].load(SeqCst))) < keep {
                continue;
            }
            let Some(slot) = made.place[tile].load(Relaxed).checked_sub(1) else {
                continue;
            };
            // First: the notices leave it out from here on.
            made.committed[tile / 64].fetch_and(!(1u64 << (tile % 64)), SeqCst);
            let at = made.at + tile * TILE;
            remove(&mut dirty, at, at + TILE);
            heaps.released += 1;
            let number = heaps.released;
            heaps.leaving.insert(tile as u32, (slot, number));
            gone.push((tile as u32, number));
        }
    }
    // (Without the lock: it is dropped here and now if nothing runs.)
    crate::host::retire(Gone(gone));
}

/// The arena's tiles of a [`release`] (and its number for each), retired:
/// dropped once every submission that may have read them has finished, on
/// whatever thread. Those not asked for again since give their heap tiles
/// back, and their mapping goes at the next submission, ahead of any mapping
/// given out from now on ([`map_pending`]). Only a list is written here, the
/// queue is the submitting thread's.
struct Gone(Vec<(u32, u64)>);

impl Drop for Gone {
    fn drop(&mut self) {
        let now = crate::host::coarse_ms();
        let mut guard = HEAPS.lock().unwrap_or_else(|e| e.into_inner());
        let heaps = &mut *guard;
        for &(tile, number) in &self.0 {
            if let Some(slot) = left(&mut heaps.leaving, tile, number) {
                heaps.slabs.give_back(slot as usize, now);
                heaps.tiles -= 1;
                heaps.pending.push((0, tile, 1, None, 0));
            }
        }
    }
}

/// The set bits of `[from, to)` of `bits`, as runs.
fn runs(bits: &[AtomicU64], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut tile = from;
    while tile < to {
        let word = bits.get(tile / 64).map_or(0, |w| w.load(SeqCst));
        if word == 0 && tile.is_multiple_of(64) {
            tile += 64;
            continue;
        }
        // (A word all set, whole, at once.)
        if word == u64::MAX && tile.is_multiple_of(64) && tile + 64 <= to {
            match runs.last_mut() {
                Some(last) if last.1 == tile => last.1 = tile + 64,
                _ => runs.push((tile, tile + 64)),
            }
            tile += 64;
            continue;
        }
        if word & (1 << (tile % 64)) != 0 {
            match runs.last_mut() {
                Some(last) if last.1 == tile => last.1 = tile + 1,
                _ => runs.push((tile, tile + 1)),
            }
        }
        tile += 1;
    }
    runs
}

/// Gives the tiles over title memory `[at, at + len)` (in the arena) memory;
/// a heap of the mirror's, for the copy in place to hold. The tiles count as
/// committed from here on (what is written there is kept to be sent), and
/// their mapping is put on the queue by the submitting thread, in front of
/// the copies of the next submission ([`map_pending`]): never from the
/// title's threads, beside the queue's other calls.
///
/// With the give-back the tiles are held (the second answer) from before they
/// are looked at, and with [`fresh_on`] those newly given memory are marked to
/// be sent before the lock is let go, also when the range is refused half way:
/// another placement that then finds them with memory sends nothing of them.
fn commit(made: &'static Made, at: usize, len: usize) -> Result<(ID3D12Heap, Option<Hold>), Refused> {
    if made.idx == 0 && pages() {
        return Ok((commit_homes(made, at, len)?, None));
    }
    let (from, to) = ((at - made.at) / TILE, (at + len - made.at).div_ceil(TILE));
    let mut heaps = HEAPS.lock().unwrap_or_else(|e| e.into_inner());
    let hold = made.gives_back().then(|| Hold::over(made, from, to));
    // Those released whose readers may still run are the mirror's again as
    // they were, mapped and all ([`Heaps::leaving`]).
    let (back, missing): (Vec<usize>, Vec<usize>) =
        (from..to).filter(|&tile| !made.is_committed(tile)).partition(|&tile| made.idx == 0 && heaps.leaving.contains_key(&(tile as u32)));
    if heaps.tiles + missing.len() as u64 > most_tiles() {
        FULL.store(true, Relaxed);
        return Err(Refused::Full);
    }
    // (The pool never: what shaders write there is in its mirror alone. Nor
    // with the PC's memory low: a range refused takes more of that.)
    if made.idx == ARENA && crate::cardbudget::refuses() && !crate::residency::pressured() {
        let (held, free, _) = heaps.slabs.counts(ARENA);
        if guard_refuses(&made.place, from, to, (missing.len(), free, held * heaps.slabs.per(), floor_tiles())) {
            return Err(Refused::OverBudget);
        }
    }
    for &tile in &back {
        heaps.leaving.remove(&(tile as u32));
        made.committed[tile / 64].fetch_or(1 << (tile % 64), SeqCst);
    }
    AGAIN.fetch_add(back.len() as u64, Relaxed);
    let given = give(made, &mut heaps, &missing);
    if made.idx == 0 && fresh_on() {
        let mut fresh = BTreeMap::new();
        for &tile in back.iter().chain(&missing).filter(|&&tile| made.is_committed(tile)) {
            insert(&mut fresh, tile, tile + 1);
        }
        for (a, b) in fresh {
            mark(made, made.at + a * TILE, (b - a) * TILE);
            FRESH_BYTES.fetch_add(((b - a) * TILE) as u64, Relaxed);
        }
    }
    given?;
    Ok((heaps.slabs.first().cloned().ok_or(Refused::NoHeap)?, hold))
}

/// Whether the budget guard, far over its line, keeps the tiles `[from, to)`
/// out of the mirror: no tile of theirs ever had memory, and with `tiles` (those
/// missing, the free ones and all of the mirror's heaps, the floor) they would
/// take a new heap past the floor ([`past_floor`]).
///
/// Not a range with a tile that had memory before (`place`, set under
/// [`HEAPS`]' lock and never taken back; released, still `leaving` or another
/// placement's, it counts): a descriptor slot made on it may still show it
/// there. Refused, the range would be made somewhere else and kept up to date
/// there, and the slot, which is not made again, would read tiles without
/// memory (`crate::shadow`'s `let_go_idle` lets a window over the mirror go with
/// a slot on it, for it comes back at the same place). Without the give-back
/// `place` is empty and no tile is ever released, so a range with a slot on it
/// misses none.
fn guard_refuses(place: &[AtomicU32], from: usize, to: usize, tiles: (usize, usize, usize, usize)) -> bool {
    let (missing, free, held, floor) = tiles;
    past_floor(missing, free, held, floor) && !(from..to).any(|tile| place.get(tile).is_some_and(|p| p.load(Relaxed) != 0))
}

/// Memory for the tiles `missing` (in order, none with memory): free tiles of
/// the region's heaps first, the fullest heap's before others' ([`Slabs::take`]),
/// then a new heap's. On an error some of them have theirs.
fn give(made: &Made, heaps: &mut Heaps, missing: &[usize]) -> Result<(), Refused> {
    let host = crate::host::host().ok_or(Refused::NoHeap)?;
    let mut i = 0;
    while i < missing.len() {
        // A run of missing tiles next to each other, as far as the window
        // goes (a mapping is of one window's buffer).
        let first = missing[i];
        let room = WINDOW_TILES - first % WINDOW_TILES;
        let mut n = 1;
        while n < room && i + n < missing.len() && missing[i + n] == first + n {
            n += 1;
        }
        // And as far as the heap goes, or the free tiles next to each other.
        let (slot, n) = match heaps.slabs.take(made.idx, n) {
            Some(taken) => taken,
            None => {
                let desc = D3D12_HEAP_DESC {
                    SizeInBytes: heap_bytes(),
                    Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                    Alignment: 0,
                    Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
                };
                let mut heap: Option<ID3D12Heap> = None;
                // SAFETY: a valid description; the out pointer is ours.
                let made_heap = unsafe { host.device.CreateHeap(&desc, &mut heap) };
                let Some(heap) = heap.filter(|_| made_heap.is_ok()) else {
                    tracing::warn!(error = ?made_heap.err(), "arena mirror: CreateHeap failed; no heap for its tiles");
                    return Err(Refused::NoHeap);
                };
                // The mirror is the card's only copy of what it holds: as
                // any memory the card reads, not first to go nor last.
                crate::cardpool::set_priority(&host.device, &heap, D3D12_RESIDENCY_PRIORITY_NORMAL);
                // (With `VICTORY_RESIDENCY_PRIORITY=1` the arena's goes before
                // the render targets and textures: the title's CPU memory has
                // the same bytes. Not the pool's, which shaders write.)
                if made.idx == ARENA {
                    crate::host::lower_priority(&host.device, &heap);
                }
                heaps.slabs.add(made.idx, heap, crate::host::coarse_ms());
                heaps.slabs.take(made.idx, n).ok_or(Refused::NoHeap)?
            }
        };
        let (heap, offset) = heaps.slabs.heap_of(slot).map(|(heap, at)| (heap.clone(), at as u32)).ok_or(Refused::NoHeap)?;
        heaps.pending.push((made.idx, first as u32, n as u32, Some(heap), offset));
        for (k, tile) in (first..first + n).enumerate() {
            // (Had one before: released and given memory again.)
            if let Some(place) = made.place.get(tile)
                && place.swap((slot + k + 1) as u32, Relaxed) != 0
            {
                AGAIN.fetch_add(1, Relaxed);
            }
            made.committed[tile / 64].fetch_or(1 << (tile % 64), SeqCst);
        }
        heaps.tiles += n as u64;
        if made.idx == ARENA {
            heaps.given += n as u64;
        }
        i += n;
    }
    Ok(())
}

/// [`commit`] with the pages at home on the card ([`pages`]): the tiles of
/// `[at, at + len)` not yet the mirror's are, each mapped to the home of the
/// page the title shows there now (made now if it has none); a tile over no
/// page is left unmapped until the title shows one ([`shown`]). A heap of
/// homes is given for the copy in place to hold.
fn commit_homes(made: &Made, at: usize, len: usize) -> Result<ID3D12Heap, Refused> {
    let (from, to) = ((at - made.at) / TILE, (at + len - made.at).div_ceil(TILE));
    let missing: Vec<usize> = (from..to).filter(|&tile| !made.is_committed(tile)).collect();
    let mut kept: Option<ID3D12Heap> = None;
    let mut mappings = Vec::with_capacity(missing.len());
    for &tile in &missing {
        let address = made.at + tile * TILE;
        made.committed[tile / 64].fetch_or(1 << (tile % 64), SeqCst);
        let Some((section, offset)) = crate::inplace::page_at(address) else {
            continue;
        };
        let Some((heap, page)) = super::homes::home(section, offset, address, most_tiles()) else {
            return Err(Refused::Full);
        };
        mappings.push((made.idx, tile as u32, 1, Some(heap.clone()), page));
        kept = Some(heap);
    }
    let kept = match kept.or_else(super::homes::any_heap) {
        Some(heap) => heap,
        None => return Err(Refused::NoHeap),
    };
    let mut heaps = HEAPS.lock().unwrap_or_else(|e| e.into_inner());
    heaps.tiles += mappings.len() as u64;
    heaps.pending.extend(mappings);
    Ok(kept)
}

/// The title now shows `[at, at + len)` as `section` from `offset` on
/// (`crate::inplace`'s `title_memory_view`): with the pages at home on the
/// card ([`pages`]), the mirror's tiles there are mapped to those pages'
/// homes (made now if they have none), at the next submission.
pub(crate) fn shown(at: usize, len: usize, section: usize, offset: u64) {
    if !pages() || len == 0 {
        return;
    }
    let Some(made) = MADE.get().and_then(Option::as_ref) else {
        return;
    };
    let (lo, hi) = (at.max(made.at), (at + len).min(made.at + made.len));
    if lo >= hi {
        return;
    }
    let mut mappings = Vec::new();
    let mut address = lo & !(TILE - 1);
    while address < hi {
        let tile = (address - made.at) / TILE;
        if made.is_committed(tile) {
            let page = offset + (address - at) as u64;
            if let Some((heap, home)) = super::homes::home(section, page, address, most_tiles()) {
                mappings.push((made.idx, tile as u32, 1, Some(heap), home));
            }
        }
        address += TILE;
    }
    if mappings.is_empty() {
        return;
    }
    super::homes::counted(super::homes::COUNT_REMAPS, mappings.len() as u64);
    HEAPS.lock().unwrap_or_else(|e| e.into_inner()).pending.extend(mappings);
}

/// Puts the mappings [`commit`] gave out on `queue`: on the submitting
/// thread, before the submission's copies and lists go to the queue. Each is
/// checked against its window and its heap first, and a tile already mapped
/// is never mapped again (either is said and left out: its tiles stay without
/// memory, read as zeros). Runs next to each other in the window and in the
/// heap are joined, and one call takes at most [`REGIONS`] of one window
/// and one heap. The device is asked after them, so that a removal they
/// caused is named.
///
/// The mappings that go ([`Gone`]) go first: a heap tile given back may be in
/// the same submission's new mappings. They come from this thread when every
/// reader of theirs has finished, so it does not matter that a submission
/// handed to the sending thread may reach the queue after them.
///
/// Heaps whose tiles are all free go behind that ([`let_go_empty`]).
pub(crate) fn map_pending(device: &ID3D12Device, queue: &ID3D12CommandQueue) {
    let (pending, empty) = {
        let mut heaps = HEAPS.lock().unwrap_or_else(|e| e.into_inner());
        (std::mem::take(&mut heaps.pending), let_go_empty(&mut heaps))
    };
    put_pending(device, queue, pending);
    // (No tile is mapped to them any more on the queue as it stands; they are
    // dropped once every submission begun by now, this one too, has finished.)
    if !empty.is_empty() {
        crate::host::retire(empty);
    }
}

/// The arena's heaps that go back to the system now ([`heaps_back_on`]), taken
/// out of the list under its lock: those whose every tile has been free for
/// a while, but for some of them ([`empty_rule`]). Looked at twice a second, by
/// [`map_pending`] with the mappings it takes: a tile is free only once its
/// mapping's going is in `pending` ([`Gone`]), or was put on the queue before,
/// so once these are put there nothing of the queue's is mapped to the heaps,
/// and no reader is left (the tiles were free only behind their last one).
fn let_go_empty(heaps: &mut Heaps) -> Vec<ID3D12Heap> {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::coarse_ms();
    if !heaps_back_on() || now < LAST.load(Relaxed) + 500 {
        return Vec::new();
    }
    LAST.store(now, Relaxed);
    let (wait, kept, most) = empty_rule(crate::cardbudget::used_percent(), crate::cardbudget::over(), heap_bytes());
    let mut gone: Vec<ID3D12Heap> = Vec::new();
    for number in heaps.slabs.empties(ARENA, now, wait, kept, most) {
        heaps.compacted += u64::from(heaps.slabs.was_emptied(number));
        gone.extend(heaps.slabs.let_go(number));
    }
    heaps.let_go += gone.len() as u64;
    crate::cardbudget::gave(crate::cardbudget::Gave::MirrorHeaps, gone.len() as u64 * heap_bytes());
    gone
}

/// The mirrors' heaps on the card, for the memory line: the arena's heaps in
/// bytes, how many bytes of them are free tiles, heaps that are empty, heaps
/// given back since the start; the pool's heaps in bytes.
pub(crate) fn card_bytes() -> [u64; 5] {
    if !asked() && !pool_on() {
        return [0; 5];
    }
    let heaps = HEAPS.lock().unwrap_or_else(|e| e.into_inner());
    let (held, free, empty) = heaps.slabs.counts(ARENA);
    let (pool, ..) = heaps.slabs.counts(1);
    [held as u64 * heap_bytes(), (free * TILE) as u64, empty as u64, heaps.let_go, pool as u64 * heap_bytes()]
}

/// [`map_pending`]'s mappings, put on the queue.
#[allow(clippy::type_complexity)]
fn put_pending(device: &ID3D12Device, queue: &ID3D12CommandQueue, pending: Vec<(u8, u32, u32, Option<ID3D12Heap>, u32)>) {
    if pending.is_empty() {
        return;
    }
    for idx in [0, 1] {
        let of: Vec<(u32, u32, Option<ID3D12Heap>, u32)> =
            pending.iter().filter(|p| p.0 == idx).map(|p| (p.1, p.2, p.3.clone(), p.4)).collect();
        if let Some(made) = made_by(idx).filter(|_| !of.is_empty()) {
            let (gone, maps) = standing(&of);
            unmap(queue, made, &gone);
            map_region(device, queue, made, maps, false);
        }
    }
}

/// Of mappings in the order they were given out (the first tile, how many,
/// the heap and the tile in it; no heap: their mapping goes), what is to be
/// put on the queue: the tiles whose mapping goes, as ranges, and behind
/// them the mappings no later going took away. So a tile mapped again after
/// its going ends mapped, and one whose going came last ends without.
fn standing<H: Clone>(ops: &[(u32, u32, Option<H>, u32)]) -> (BTreeMap<usize, usize>, Vec<(u32, u32, H, u32)>) {
    let mut gone = BTreeMap::new();
    let mut maps = Vec::with_capacity(ops.len());
    // (Backwards: `gone` holds the goings that came later.)
    for (first, count, heap, offset) in ops.iter().rev() {
        let (a, b) = (*first as usize, (*first + *count) as usize);
        match heap {
            None => insert(&mut gone, a, b),
            Some(heap) => {
                for (from, to) in outside(&gone, a, b) {
                    maps.push((from as u32, (to - from) as u32, heap.clone(), *offset + (from - a) as u32));
                }
            }
        }
    }
    maps.reverse();
    (gone, maps)
}

/// Takes the mapping of the tiles `gone` (ranges) away on `queue`, on the
/// submitting thread ([`map_pending`]): what still reads one reads zeros, not
/// what its heap tile holds next. They may be mapped again from here on.
fn unmap(queue: &ID3D12CommandQueue, made: &Made, gone: &BTreeMap<usize, usize>) {
    // Cut at the windows' edges: a call is of one window's buffer.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (&from, &to) in gone {
        for tile in from..to {
            made.mapped[tile / 64].fetch_and(!(1u64 << (tile % 64)), SeqCst);
        }
        let mut a = from;
        while a < to {
            let end = to.min((a / WINDOW_TILES + 1) * WINDOW_TILES);
            runs.push((a, end));
            a = end;
        }
    }
    let mut i = 0;
    while i < runs.len() {
        let w = runs[i].0 / WINDOW_TILES;
        let mut end = i + 1;
        while end < runs.len() && end - i < REGIONS && runs[end].0 / WINDOW_TILES == w {
            end += 1;
        }
        let group = &runs[i..end];
        i = end;
        let Some(window) = made.window(w) else {
            continue;
        };
        let coordinates: Vec<D3D12_TILED_RESOURCE_COORDINATE> = group
            .iter()
            .map(|g| D3D12_TILED_RESOURCE_COORDINATE { X: (g.0 % WINDOW_TILES) as u32, Y: 0, Z: 0, Subresource: 0 })
            .collect();
        let counts: Vec<u32> = group.iter().map(|g| (g.1 - g.0) as u32).collect();
        let regions: Vec<D3D12_TILE_REGION_SIZE> =
            counts.iter().map(|&n| D3D12_TILE_REGION_SIZE { NumTiles: n, UseBox: false.into(), Width: n, Height: 1, Depth: 1 }).collect();
        let flags = vec![D3D12_TILE_RANGE_FLAG_NULL; group.len()];
        let offsets = vec![0u32; group.len()];
        let n = group.len() as u32;
        // (Behind compute work beside the direct queue, which may read there.)
        crate::host::second_queue::before_send(queue);
        // SAFETY: `n` regions and `n` ranges of the same sizes, inside the
        // window's buffer (cut above); ranges without a mapping name no heap;
        // the submitting thread, as in `map_region`.
        unsafe {
            queue.UpdateTileMappings(
                &window.buffer,
                n,
                Some(coordinates.as_ptr()),
                Some(regions.as_ptr()),
                None::<&ID3D12Heap>,
                n,
                Some(flags.as_ptr()),
                Some(offsets.as_ptr()),
                Some(counts.as_ptr()),
                D3D12_TILE_MAPPING_FLAG_NONE,
            )
        };
        crate::host::tiles_mapped_on(queue);
        COUNTS[MAPPINGS].fetch_add(1, Relaxed);
    }
}

/// [`map_pending`] for one region's mappings. `moved`: of tiles that are mapped
/// already, to other heap tiles from here on ([`Moves::go`]). The calls it took.
fn map_region(device: &ID3D12Device, queue: &ID3D12CommandQueue, made: &Made, mut pending: Vec<(u32, u32, ID3D12Heap, u32)>, moved: bool) -> u64 {
    let tiles = made.len.div_ceil(TILE);
    // Pages at home on the card: a tile is mapped again each time the title
    // shows another page there; of a tile's mappings since the last
    // submission, the last one is the one that stands (they are one tile
    // each).
    let again = made.idx == 0 && pages();
    if again {
        let mut seen = std::collections::HashSet::new();
        pending.reverse();
        pending.retain(|(first, _, _, _)| seen.insert(*first));
        pending.reverse();
    }
    // Checked, and the tiles' mapped bits set (each tile once). (The homes'
    // heaps are bigger than the mirror's own.)
    let heap_tiles = if again { super::homes::HEAP_PAGES as usize } else { heap_tiles() };
    pending.retain(|(first, count, _, offset)| {
        let (first, count) = (*first as usize, *count as usize);
        let fits = count != 0
            && first + count <= tiles
            && first / WINDOW_TILES == (first + count - 1) / WINDOW_TILES
            && *offset as usize + count <= heap_tiles;
        if !fits {
            tracing::error!(first, count, offset, tiles, "arena mirror: a tile mapping out of range left out");
            return false;
        }
        let twice = (first..first + count)
            .filter(|&tile| made.mapped[tile / 64].fetch_or(1 << (tile % 64), SeqCst) & (1 << (tile % 64)) != 0)
            .count();
        if twice != 0 && !again && !moved {
            tracing::error!(first, count, twice, "arena mirror: tiles given out to be mapped again left out");
            return false;
        }
        true
    });
    // By window, then heap, then place: runs next to each other joined.
    pending.sort_by_key(|(first, _, heap, offset)| (*first as usize / WINDOW_TILES, heap.as_raw() as usize, *offset));
    let mut joined: Vec<(u32, u32, ID3D12Heap, u32)> = Vec::with_capacity(pending.len());
    for (first, count, heap, offset) in pending {
        if let Some(last) = joined.last_mut()
            && last.2.as_raw() == heap.as_raw()
            && last.0 + last.1 == first
            && last.3 + last.1 == offset
            && first as usize / WINDOW_TILES == last.0 as usize / WINDOW_TILES
        {
            last.1 += count;
            continue;
        }
        joined.push((first, count, heap, offset));
    }
    let mut calls = 0u64;
    let mut i = 0;
    while i < joined.len() {
        let w = joined[i].0 as usize / WINDOW_TILES;
        let heap = joined[i].2.clone();
        let mut end = i + 1;
        while end < joined.len() && end - i < REGIONS && joined[end].0 as usize / WINDOW_TILES == w && joined[end].2.as_raw() == heap.as_raw() {
            end += 1;
        }
        let group = &joined[i..end];
        i = end;
        let Some(window) = made.window(w) else {
            tracing::error!(window = w, "arena mirror: tiles given out in a window without a buffer left out");
            continue;
        };
        let coordinates: Vec<D3D12_TILED_RESOURCE_COORDINATE> = group
            .iter()
            .map(|g| D3D12_TILED_RESOURCE_COORDINATE { X: g.0 % WINDOW_TILES as u32, Y: 0, Z: 0, Subresource: 0 })
            .collect();
        let regions: Vec<D3D12_TILE_REGION_SIZE> =
            group.iter().map(|g| D3D12_TILE_REGION_SIZE { NumTiles: g.1, UseBox: false.into(), Width: g.1, Height: 1, Depth: 1 }).collect();
        let flags = vec![D3D12_TILE_RANGE_FLAG_NONE; group.len()];
        let offsets: Vec<u32> = group.iter().map(|g| g.3).collect();
        let counts: Vec<u32> = group.iter().map(|g| g.1).collect();
        let n = group.len() as u32;
        crate::host::second_queue::before_send(queue);
        // SAFETY: `n` regions and `n` ranges of the same sizes, inside the
        // window's buffer and the heap (checked above); the submitting
        // thread, which alone sends to the queue here.
        unsafe {
            queue.UpdateTileMappings(
                &window.buffer,
                n,
                Some(coordinates.as_ptr()),
                Some(regions.as_ptr()),
                &heap,
                n,
                Some(flags.as_ptr()),
                Some(offsets.as_ptr()),
                Some(counts.as_ptr()),
                D3D12_TILE_MAPPING_FLAG_NONE,
            )
        };
        crate::host::tiles_mapped_on(queue);
        calls += 1;
    }
    COUNTS[MAPPINGS].fetch_add(calls, Relaxed);
    // SAFETY: a plain query of the device.
    if let Err(e) = unsafe { device.GetDeviceRemovedReason() } {
        let last = joined.last().map(|g| (g.0, g.1, g.3));
        tracing::error!(
            %e,
            calls,
            regions = joined.len(),
            last = ?last,
            "arena mirror: the device is removed right after UpdateTileMappings of its tiles"
        );
    }
    calls
}

/// The compaction's choosing ([`moves_due`]). Its lock is taken by the submitting
/// thread and the lines of the log, never under [`HEAPS`]', and nothing is
/// written under it.
static COMPACTION: Mutex<compact::Compactor> = Mutex::new(compact::Compactor::new());

/// What the compaction costs the submitting thread, in microseconds: moves since
/// the start (how many, all, mapping calls, the longest since the last line), and
/// looks that moved nothing (as many, without the calls).
static MOVE_COST: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static LOOK_COST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// A move took the submitting thread so long, with so many mapping calls.
pub(crate) fn move_took(spent: std::time::Duration, calls: u64) {
    let us = spent.as_micros() as u64;
    MOVE_COST[0].fetch_add(1, Relaxed);
    MOVE_COST[1].fetch_add(us, Relaxed);
    MOVE_COST[2].fetch_add(calls, Relaxed);
    MOVE_COST[3].fetch_max(us, Relaxed);
}

/// The tiles as the compaction sees them, under [`HEAPS`]' lock.
struct Look<'a> {
    made: &'a Made,
    /// Tiles this submission sends.
    sends: BTreeMap<usize, usize>,
    /// Tiles with a mapping given out and not put on the queue.
    pending: BTreeMap<usize, usize>,
}

impl Look<'_> {
    /// The heap tile `tile` has, if it has memory.
    fn slot(&self, tile: usize) -> Option<usize> {
        let place = self.made.place.get(tile).filter(|_| self.made.is_committed(tile))?;
        (place.load(Relaxed) as usize).checked_sub(1)
    }
}

impl compact::Tiles for Look<'_> {
    fn lying_in(&self, first: usize, n: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (a, b) in self.made.committed_runs(0, self.made.place.len()) {
            for tile in a..b {
                if let Some(slot) = (self.made.place[tile].load(Relaxed) as usize).checked_sub(1)
                    && (first..first + n).contains(&slot)
                    && self.lies_in(tile, slot)
                {
                    out.push((tile, slot));
                }
            }
        }
        out
    }

    fn lies_in(&self, tile: usize, slot: usize) -> bool {
        self.slot(tile) == Some(slot)
            && self.made.mapped[tile / 64].load(SeqCst) & (1 << (tile % 64)) != 0
            && !meets(&self.pending, tile, tile + 1)
            // (A tile cut by the arena's end is not a whole one.)
            && (tile + 1) * TILE <= self.made.len
    }

    fn busy(&self, tile: usize) -> bool {
        meets(&self.sends, tile, tile + 1)
    }

    fn held(&self) -> Vec<usize> {
        let cut = (self.made.len / TILE, self.made.len.div_ceil(TILE));
        let ranges = self.sends.iter().chain(&self.pending).map(|(&a, &b)| (a, b)).chain([cut]);
        ranges.flat_map(|(a, b)| a..b).filter_map(|tile| self.slot(tile)).collect()
    }

    fn window(&self, tile: usize) -> usize {
        tile / WINDOW_TILES
    }
}

/// What a move is of: a mirror, the heaps its tiles have, and the choosing. (A
/// test has its own.)
#[derive(Clone, Copy)]
struct Parts {
    made: &'static Made,
    heaps: &'static Mutex<Heaps>,
    plan: &'static Mutex<compact::Compactor>,
}

/// Tiles that move with a submission ([`moves_due`]).
pub(crate) struct Moves {
    of: Parts,
    moves: Vec<compact::Move>,
    /// Their new mappings.
    maps: Vec<(u32, u32, ID3D12Heap, u32)>,
    /// Their bytes: the window's buffer, the offset in it, the offset in the
    /// buffer between ([`MOVE_BYTES`]) and how many.
    pub(crate) pieces: Vec<(ID3D12Resource, u64, u64, u64)>,
    /// The time the submitting thread spent on them so far.
    pub(crate) spent: std::time::Duration,
    /// When they were chosen.
    ms: u64,
}

/// The size of the buffer the tiles go through.
pub(crate) const MOVE_BYTES: u64 = (compact::BATCH * TILE) as u64;

/// The compaction's part in a submission ([`compact_on`]), on the submitting
/// thread, behind [`map_pending`]: the tiles to move with it, if any. `taken`:
/// what it sends ([`take_dirty`]). `clear`: every submission before it is on the
/// direct queue, and no other queue reads the mirror. `buffer`: there is a buffer
/// for them to go through; asked before any tile is chosen, and only with
/// something to gain.
///
/// How a tile moves (`crate::host`'s `arena_uploads` does it). On the queue, in
/// this order:
/// 1. a list of ours copies the tile to a buffer of ours on the card;
/// 2. its mapping changes to the new heap tile ([`Moves::go`]);
/// 3. the list that begins every submission, where the sends are, copies it
///    back to the same card address.
///
/// What else of ours goes to the queue between 2 and 3 (a list that sends title
/// buffers to the card, a copy for the CPU to read) does not touch the mirror.
/// The tile's address, its placements, its descriptors and its committed bit
/// stay. Nothing crosses the bus, and title memory is not read: what shaders
/// wrote moves along too.
///
/// Why nobody reads wrong bytes or a tile without memory:
/// - Work already on the queue reads the old heap tile: the queue changes a
///   mapping where the call stands among its lists. The old heap tile is not
///   free until this submission and all before it have finished ([`Moved`], as
///   [`Gone`]), and stays as it was until then.
/// - Lists recorded before, and preludes recorded later by the sending thread,
///   name the address. They are sent behind step 3 and read the same bytes.
/// - A submission published and not sent yet (`VICTORY_SUBMIT_SPLIT=1`) would
///   come behind step 2 without step 3's bytes: with one there nothing moves
///   (`clear`). None comes in between: this is under the submission lock, all
///   others are sent under it or published in its order.
/// - A send of this submission does not meet a tile that moves with it
///   ([`Look::busy`]): both are copies in one list. All other sends are lists
///   before step 1 or behind step 3.
/// - With a second queue nothing moves (`clear`). Frame generation reads
///   pictures, not the mirror.
/// - If a list cannot be recorded, steps 1 to 3 are all left out
///   ([`Moves::undone`]).
///
/// The tile's state does not change meanwhile on another thread: it has memory
/// and is not `leaving`, so [`commit`] and [`Gone`] pass it by, and [`release`]
/// is this thread's. One with a mapping still `pending` does not move.
pub(crate) fn moves_due(
    device: &ID3D12Device,
    queue: &ID3D12CommandQueue,
    taken: &[(usize, usize, ID3D12Resource, u64)],
    clear: impl FnOnce() -> bool,
    buffer: impl FnOnce() -> bool,
) -> Option<Moves> {
    if !compact_on() {
        return None;
    }
    let made = MADE.get().and_then(Option::as_ref).filter(|m| on() && m.gives_back())?;
    let of = Parts { made, heaps: &HEAPS, plan: &COMPACTION };
    let (_, kept, _) = empty_rule(crate::cardbudget::used_percent(), crate::cardbudget::over(), heap_bytes());
    let (moves, pending) = of.moves(crate::host::coarse_ms(), crate::queue::frame_count(), kept, taken, clear, buffer)?;
    put_pending(device, queue, pending);
    if moves.pieces.is_empty() || moves.maps.len() != moves.moves.len() {
        tracing::error!("arena mirror: tiles to move in a window without a buffer, or to no heap, left out");
        moves.undone();
        return None;
    }
    Some(moves)
}

impl Parts {
    /// [`moves_due`] at `ms` in frame `frame`, with `kept` empty heaps that stay:
    /// the tiles that move, their new heap tiles taken, and the mappings that wait
    /// for the queue and go there first.
    #[allow(clippy::type_complexity)]
    fn moves(
        self,
        ms: u64,
        frame: u64,
        kept: usize,
        taken: &[(usize, usize, ID3D12Resource, u64)],
        clear: impl FnOnce() -> bool,
        buffer: impl FnOnce() -> bool,
    ) -> Option<(Moves, Vec<(u8, u32, u32, Option<ID3D12Heap>, u32)>)> {
        let made = self.made;
        let mut plan = self.plan.lock().unwrap_or_else(|e| e.into_inner());
        if !plan.due(ms, frame) {
            return None;
        }
        if !clear() {
            plan.idle(compact::Idle::NotSent);
            return None;
        }
        let began = std::time::Instant::now();
        let mut sends = BTreeMap::new();
        for &(at, len, ..) in taken {
            // (The pool's lie elsewhere.)
            let (from, to) = (at.max(made.at), (at + len).min(made.at + made.len));
            if from < to {
                insert(&mut sends, (from - made.at) / TILE, (to - made.at).div_ceil(TILE));
            }
        }
        let (moves, maps, pending) = {
            let mut guard = self.heaps.lock().unwrap_or_else(|e| e.into_inner());
            let heaps = &mut *guard;
            let mut pending = BTreeMap::new();
            for p in heaps.pending.iter().filter(|p| p.0 == ARENA) {
                insert(&mut pending, p.1 as usize, (p.1 + p.2) as usize);
            }
            let look = Look { made, sends, pending };
            let moves = plan.step(&compact::Now { ms, frame, given: heaps.given, kept }, ARENA, &mut heaps.slabs, &look, buffer);
            if moves.is_empty() {
                drop(guard);
                let us = began.elapsed().as_micros() as u64;
                LOOK_COST[0].fetch_add(1, Relaxed);
                LOOK_COST[1].fetch_add(us, Relaxed);
                LOOK_COST[2].fetch_max(us, Relaxed);
                return None;
            }
            heaps.tiles += moves.len() as u64;
            let maps: Vec<(u32, u32, ID3D12Heap, u32)> = moves
                .iter()
                .filter_map(|m| heaps.slabs.heap_of(m.to).map(|(heap, at)| (m.tile as u32, 1, heap.clone(), at as u32)))
                .collect();
            // A heap tile taken now may be free since `map_pending`, the going of
            // its last tile's mapping still here: it goes first, as always.
            (moves, maps, std::mem::take(&mut heaps.pending))
        };
        drop(plan);
        let pieces = pieces_of(made, &moves).unwrap_or_default();
        Some((Moves { of: self, moves, maps, pieces, spent: began.elapsed(), ms }, pending))
    }
}

/// [`Moves::pieces`] of `moves`, which come in the tiles' order: one after the
/// other in the buffer between, tiles next to each other in one piece. `None`: a
/// window without a buffer.
fn pieces_of(made: &Made, moves: &[compact::Move]) -> Option<Vec<(ID3D12Resource, u64, u64, u64)>> {
    let mut out: Vec<(ID3D12Resource, u64, u64, u64)> = Vec::new();
    for (i, m) in moves.iter().enumerate() {
        let (window, offset) = made.window_of(made.at + m.tile * TILE)?;
        match out.last_mut() {
            Some(last) if last.0.as_raw() == window.buffer.as_raw() && last.1 + last.3 == offset => last.3 += TILE as u64,
            _ => out.push((window.buffer.clone(), offset, (i * TILE) as u64, TILE as u64)),
        }
    }
    Some(out)
}

impl Moves {
    /// Their bytes are in the buffer between, as far as `queue` goes, and the
    /// list that copies them back is the first one to touch the mirror: their
    /// mappings change here. The heap tiles they were in, for the caller to
    /// retire, and the mapping calls.
    pub(crate) fn go(self, device: &ID3D12Device, queue: &ID3D12CommandQueue) -> (Moved, u64) {
        {
            let _heaps = self.of.heaps.lock().unwrap_or_else(|e| e.into_inner());
            for m in &self.moves {
                self.of.made.place[m.tile].store(m.to as u32 + 1, Relaxed);
            }
        }
        let slots = self.moves.iter().map(|m| m.from as u32).collect();
        let calls = map_region(device, queue, self.of.made, self.maps, true);
        (Moved { heaps: self.of.heaps, slots }, calls)
    }

    /// They do not move: their new heap tiles are free again (never mapped).
    pub(crate) fn undone(self) {
        let mut plan = self.of.plan.lock().unwrap_or_else(|e| e.into_inner());
        let mut heaps = self.of.heaps.lock().unwrap_or_else(|e| e.into_inner());
        heaps.tiles -= self.moves.len() as u64;
        plan.undo(&self.moves, &mut heaps.slabs, self.ms);
    }
}

/// The heap tiles that tiles moved out of, to be retired: dropped once every
/// submission that may have read them has finished, on whatever thread. They are
/// free then (nothing is mapped to them since the move).
pub(crate) struct Moved {
    heaps: &'static Mutex<Heaps>,
    slots: Vec<u32>,
}

impl Drop for Moved {
    fn drop(&mut self) {
        let now = crate::host::coarse_ms();
        let mut heaps = self.heaps.lock().unwrap_or_else(|e| e.into_inner());
        for &slot in &self.slots {
            heaps.slabs.give_back(slot as usize, now);
            heaps.tiles -= 1;
        }
    }
}

/// The compaction's part of the card memory line (empty without it).
pub(crate) fn compaction_on_card() -> String {
    if !compact_on() {
        return String::new();
    }
    let moved = COMPACTION.lock().unwrap_or_else(|e| e.into_inner()).moved;
    let back = HEAPS.lock().unwrap_or_else(|e| e.into_inner()).compacted;
    format!(
        ", {back} of those by compaction, which moved {moved} tiles, {} MB, on the card and sent 0 MB for it",
        (moved as usize * TILE) >> 20
    )
}

/// The compaction's line (none without it).
fn compaction_line() {
    if !compact_on() {
        return;
    }
    let back = HEAPS.lock().unwrap_or_else(|e| e.into_inner()).compacted;
    // (The submitting thread takes this lock at every submission: the line is
    // written without it.)
    let (moved, batches, emptied, given_up, undone, looks) = {
        let mut plan = COMPACTION.lock().unwrap_or_else(|e| e.into_inner());
        (plan.moved, plan.batches, plan.emptied, plan.given_up, plan.undone, std::mem::take(&mut plan.looks))
    };
    let looks: Vec<String> =
        compact::IDLE_NAMES.iter().zip(looks).filter(|&(_, n)| n != 0).map(|(name, n)| format!("{name} {n}")).collect();
    let [moves, move_us, calls] = std::array::from_fn(|i| MOVE_COST[i].load(Relaxed));
    let [idle, idle_us] = std::array::from_fn(|i| LOOK_COST[i].load(Relaxed));
    let each = |all: u64, n: u64| all as f64 / n.max(1) as f64;
    tracing::info!(
        "arena mirror's compaction (VICTORY_ARENA_MIRROR_COMPACT=1), since the start: {moved} tiles moved ({} MB, each copied twice on the card, \
         none sent over the bus) in {batches} times, {emptied} heaps emptied, {back} given back, {given_up} given up, {undone} times undone; on the \
         submitting thread a move took {:.0} us on average ({} at the longest since the last line) with {:.1} mapping calls, a look that moved \
         nothing {:.0} us ({} at the longest); looks since the last line that moved nothing: [{}]",
        (moved as usize * TILE) >> 20,
        each(move_us, moves),
        MOVE_COST[3].swap(0, Relaxed),
        each(calls, moves),
        each(idle_us, idle),
        LOOK_COST[2].swap(0, Relaxed),
        looks.join(", "),
    );
}

/// Whether `[at, at + len)` touches the arena with the mirror on (for the
/// count of notices textures go by, `crate::cardpool`'s `card_written`).
pub(crate) fn counts(at: u64, len: u64) -> bool {
    on() && super::part(at as usize, len as usize).is_some() || in_pool(at as usize)
}

/// Title memory `[start, start + len)` over the mirror, if it lies in the
/// arena and the mirror is on: its tiles are given memory and the range is
/// to be sent whole (with [`fresh_on`] the tiles newly given memory), and
/// with the give-back the tiles are held. Else it is made as before: not in
/// the arena (`None`), or refused (counted) and why.
#[allow(clippy::type_complexity)]
fn take(start: u64, len: u64) -> Result<(&'static Window, u64, ID3D12Heap, Option<Hold>), Option<Refused>> {
    fn turned_down<T>(why: Refused) -> Result<T, Option<Refused>> {
        refused(why);
        Err(Some(why))
    }
    if len == 0 {
        return Err(None);
    }
    let (start, len) = (start as usize, len as usize);
    let touches = |lo: usize, hi: usize| start < hi && start.saturating_add(len) > lo;
    let arena = if on() { super::range().filter(|&(lo, hi)| touches(lo, hi)) } else { None };
    let pool = POOL.get().and_then(Option::as_ref).filter(|m| touches(m.at, m.at + m.len));
    let (lo, hi) = match (arena, pool) {
        (Some(r), _) => r,
        (None, Some(m)) => (m.at, m.at + m.len),
        (None, None) => return Err(None),
    };
    if start < lo || start + len > hi {
        return turned_down(Refused::Edge);
    }
    if arena.is_some() && too_big(len) {
        return turned_down(Refused::TooBig);
    }
    // A Bink plane read from the PC's memory under it is read from its homes
    // now: copied from here on (`crate::bink_planes`).
    if arena.is_some() {
        crate::bink_planes::over_mirror(start, len, if TAKING_TEXTURE.get() { "texture" } else { "buffer or view" });
    }
    if (start - lo) / WINDOW != (start + len - 1 - lo) / WINDOW {
        return turned_down(Refused::AcrossWindows);
    }
    let Some(made) = (if arena.is_some() { made() } else { pool }) else {
        return turned_down(Refused::NoMirror);
    };
    // The pool: not over memory shaders write, nor while the census is taken.
    if made.idx == 1 && (census_path().is_some() || meets(written_list(), start - made.at, start + len - made.at)) {
        return turned_down(Refused::Written);
    }
    let Some(window) = made.window((start - lo) / WINDOW) else {
        return turned_down(Refused::NoMirror);
    };
    let (heap, hold) = match commit(made, start, len) {
        Ok(given) => given,
        Err(why) => return turned_down(why),
    };
    // After the tiles have memory: a notice from here on is kept. (In the
    // pool not over what shaders wrote: the mirror has it, newer. In the
    // arena with `fresh_on` the new tiles are marked already, by `commit`.)
    if made.idx == 1 {
        mark_cpu(made, start, len);
    } else if !fresh_on() {
        mark(made, start, len);
    }
    if stats_on() {
        insert(&mut USED.lock().unwrap_or_else(|e| e.into_inner()), start, start + len);
    }
    let offset = ((start - made.at) % WINDOW) as u64;
    Ok((window, offset, heap, hold))
}

/// A buffer or view over title memory `[start, start + len)` in the arena:
/// placed over the mirror (`crate::shadow`'s `Shadow::placed`). Else why not
/// ([`take`]).
pub(crate) fn placed(start: u64, len: u64) -> Result<crate::inplace::Placed, Option<Refused>> {
    let (window, bias, heap, tiles) = take(start, len)?;
    COUNTS[BUFFERS].fetch_add(1, Relaxed);
    note_kind(&BUFFER_TILES, start, len);
    Ok(crate::inplace::Placed { buffer: window.buffer.clone(), heap, gpu: window.gpu + bias, bias, keep: None, tiles })
}

/// A texture's memory `[start, start + len)` in the arena: the card's
/// address of it in the mirror, for its detiling there.
pub(crate) fn texture(start: u64, len: u64) -> Option<u64> {
    TAKING_TEXTURE.set(true);
    let taken = take(start, len);
    TAKING_TEXTURE.set(false);
    let (window, offset, _, hold) = taken.ok()?;
    // (The texture keeps the address, and nothing that could let go: its
    // tiles are never released.)
    std::mem::forget(hold);
    COUNTS[TEXTURES].fetch_add(1, Relaxed);
    note_kind(&TEXTURE_TILES, start, len);
    Some(window.gpu + offset)
}

thread_local! {
    /// Whether this thread's [`take`] is for a texture (for `crate::bink_planes`'s
    /// words).
    static TAKING_TEXTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A texture of the mirror's was detiled anew ([`texture`]).
pub(crate) fn detiled() {
    COUNTS[DETILED].fetch_add(1, Relaxed);
}

/// `VICTORY_TILE_KINDS=1` (off by default): [`kinds_line`], what the
/// pool's mirror tiles were taken for. It tells how much of the card's
/// memory the mirror spends on raw texture bytes (a texture there is held
/// twice on the card: its tiles and the detiled texture) and how much of that
/// shaders write, which only the card has (`POOL_BACK=0`): the rest could be
/// detiled from title memory instead, with no tiles.
fn kinds_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_TILE_KINDS").is_some_and(|v| v == "1"))
}

/// The pool's tiles ever taken for textures and for buffers or views (tile
/// numbers from the pool's start, as ranges), with [`kinds_on`].
static TEXTURE_TILES: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());
static BUFFER_TILES: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

/// The arena's tiles under buffers or views and under textures, as made
/// (mirrored or not), tile numbers from the arena's start, with [`kinds_on`].
static ARENA_TEXTURES: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());
static ARENA_BUFFERS: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

/// A buffer or view (`texture` false) or a texture over title memory
/// `[start, start + len)` was made: noted by tile if it lies in the arena.
pub(crate) fn made_over(texture: bool, start: u64, len: u64) {
    if !texture {
        crate::bink_planes::buffer_made(start, len);
    }
    if !kinds_on() || len == 0 {
        return;
    }
    let Some((lo, hi)) = super::range() else {
        return;
    };
    let (start, end) = (start as usize, (start + len) as usize);
    if start < lo || end > hi {
        return;
    }
    let set = if texture { &ARENA_TEXTURES } else { &ARENA_BUFFERS };
    insert(&mut set.lock().unwrap_or_else(|e| e.into_inner()), (start - lo) / TILE, (end - lo).div_ceil(TILE));
    if kinds_file().is_some() {
        MADE_OVER.lock().unwrap_or_else(|e| e.into_inner()).insert((start - lo, end - start, texture));
    }
}

/// `VICTORY_TILE_KINDS_FILE=<path>` (with [`kinds_on`]): every buffer, view
/// and texture made over the arena, as `T`/`B`, offset from the arena's
/// start and length (hex), one a line, written again every tenth line.
fn kinds_file() -> Option<&'static std::path::Path> {
    static PATH: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| std::env::var_os("VICTORY_TILE_KINDS_FILE").map(Into::into)).as_deref()
}

/// Root views bound over the arena, with [`kinds_file`]: (shader hash, root
/// slot, a shader resource view (else a constant buffer)) -> binds and the
/// distinct offsets from the arena's start they named.
#[allow(clippy::type_complexity)]
static ROOT_ASKS: Mutex<BTreeMap<(String, u8, &'static str), (u64, std::collections::BTreeSet<usize>)>> = Mutex::new(BTreeMap::new());

/// A draw or dispatch bound a root view at title `address` for shader `hash`,
/// root slot `slot`, of `kind` (cbv, srv or uav).
pub(crate) fn root_asked(address: u64, hash: &str, slot: u8, kind: &'static str) {
    crate::bink_planes::root_bound(address, hash, slot, kind);
    if !kinds_on() || kinds_file().is_none() {
        return;
    }
    let Some((lo, hi)) = super::range() else {
        return;
    };
    let address = address as usize;
    if !(lo..hi).contains(&address) {
        return;
    }
    let mut asks = ROOT_ASKS.lock().unwrap_or_else(|e| e.into_inner());
    let e = asks.entry((hash.to_owned(), slot, kind)).or_default();
    e.0 += 1;
    if e.1.len() < 4096 {
        e.1.insert(address - lo);
    }
}

/// What [`kinds_file`] writes: (offset, length, texture), each once.
static MADE_OVER: Mutex<std::collections::BTreeSet<(usize, usize, bool)>> = Mutex::new(std::collections::BTreeSet::new());

/// Writes [`kinds_file`] every tenth call.
fn kinds_write() {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let Some(path) = kinds_file() else {
        return;
    };
    if !CALLS.fetch_add(1, Relaxed).is_multiple_of(10) {
        return;
    }
    let made = MADE_OVER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut text = String::with_capacity(made.len() * 24);
    for (at, len, texture) in made {
        use std::fmt::Write;
        let _ = writeln!(text, "{} {at:x} {len:x}", if texture { 'T' } else { 'B' });
    }
    for ((hash, slot, kind), (binds, offsets)) in ROOT_ASKS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        use std::fmt::Write;
        let _ = write!(text, "R {hash} {slot} {kind} {binds}");
        for o in offsets {
            let _ = write!(text, " {o:x}");
        }
        let _ = writeln!(text);
    }
    if let Err(e) = std::fs::write(path, text) {
        tracing::warn!(error = %e, "the tile kinds' file could not be written");
    }
}

/// Tiles in [`ARENA_CHUNK`]-sized parts of the arena.
const ARENA_CHUNK_TILES: usize = (64 << 20) / TILE;

/// The arena's map: per 64 MiB part one letter (`.` nothing made, `B`
/// buffers or views only, `T` textures only, `M` both in the part but on
/// tiles apart, `X` both on some tile), and the tiles of each kind.
fn arena_map(textures: &BTreeMap<usize, usize>, buffers: &BTreeMap<usize, usize>, tiles: usize) -> (String, [usize; 3]) {
    let mut map = String::new();
    let mut counts = [0; 3];
    for part in 0..tiles.div_ceil(ARENA_CHUNK_TILES) {
        let (mut t, mut b, mut x) = (false, false, false);
        for tile in part * ARENA_CHUNK_TILES..((part + 1) * ARENA_CHUNK_TILES).min(tiles) {
            match (meets(textures, tile, tile + 1), meets(buffers, tile, tile + 1)) {
                (true, true) => {
                    x = true;
                    counts[2] += 1;
                }
                (true, false) => {
                    t = true;
                    counts[0] += 1;
                }
                (false, true) => {
                    b = true;
                    counts[1] += 1;
                }
                (false, false) => {}
            }
        }
        map.push(match (x, t, b) {
            (true, ..) => 'X',
            (false, true, true) => 'M',
            (false, true, false) => 'T',
            (false, false, true) => 'B',
            _ => '.',
        });
    }
    (map, counts)
}

/// `[start, start + len)` was taken over the pool's mirror for `kind`.
fn note_kind(kind: &Mutex<BTreeMap<usize, usize>>, start: u64, len: u64) {
    if !kinds_on() {
        return;
    }
    let Some(made) = POOL.get().and_then(Option::as_ref) else {
        return;
    };
    let (start, end) = (start as usize, (start + len) as usize);
    if start < made.at || end > made.at + made.len || start >= end {
        return;
    }
    let (from, to) = ((start - made.at) / TILE, (end - made.at).div_ceil(TILE));
    insert(&mut kind.lock().unwrap_or_else(|e| e.into_inner()), from, to);
}

/// MB of the pool's committed tiles by what they were taken for: textures
/// alone (and of those, tiles shaders were declared to write), buffers or
/// views alone, both, neither.
#[derive(Debug, Default, PartialEq)]
struct Kinds {
    committed: usize,
    textures: usize,
    textures_written: usize,
    buffers: usize,
    both: usize,
}

/// [`Kinds`] of the committed tile runs `runs`, given the kinds' tile ranges
/// and whether a tile was written by shaders.
fn kinds_of(runs: &[(usize, usize)], textures: &BTreeMap<usize, usize>, buffers: &BTreeMap<usize, usize>, written: impl Fn(usize) -> bool) -> Kinds {
    let mut k = Kinds::default();
    for &(from, to) in runs {
        for tile in from..to {
            k.committed += 1;
            match (meets(textures, tile, tile + 1), meets(buffers, tile, tile + 1)) {
                (true, true) => k.both += 1,
                (true, false) => {
                    k.textures += 1;
                    if written(tile) {
                        k.textures_written += 1;
                    }
                }
                (false, true) => k.buffers += 1,
                (false, false) => {}
            }
        }
    }
    k
}

/// The line of [`kinds_on`].
fn kinds_line() {
    if !kinds_on() {
        return;
    }
    kinds_write();
    if let Some((lo, hi)) = super::range() {
        let textures = ARENA_TEXTURES.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let buffers = ARENA_BUFFERS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (map, [t, b, x]) = arena_map(&textures, &buffers, (hi - lo).div_ceil(TILE));
        let mb = |tiles: usize| (tiles * TILE) as f64 / f64::from(1 << 20);
        tracing::info!(
            "arena tiles by kind (VICTORY_TILE_KINDS): textures only {:.0} MB, buffers or views only {:.0} MB, both on one tile {:.0} MB; per 64 MiB (. none, B buffers, T textures, M both apart, X both on a tile): {map}",
            mb(t),
            mb(b),
            mb(x),
        );
    }
    let Some(made) = POOL.get().and_then(Option::as_ref) else {
        return;
    };
    let runs = made.committed_runs(0, made.len.div_ceil(TILE));
    let textures = TEXTURE_TILES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let buffers = BUFFER_TILES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let gpu = GPU_WRITTEN.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let k = kinds_of(&runs, &textures, &buffers, |tile| meets(&gpu, made.at + tile * TILE, made.at + (tile + 1) * TILE));
    let mb = |tiles: usize| (tiles * TILE) as f64 / f64::from(1 << 20);
    tracing::info!(
        "pool mirror tiles by kind (VICTORY_TILE_KINDS): {:.0} MB committed: textures alone {:.0} MB ({:.0} MB of it shaders write, {:.0} MB only streamed or the CPU's), buffers or views alone {:.0} MB, both {:.0} MB, neither {:.0} MB",
        mb(k.committed),
        mb(k.textures),
        mb(k.textures_written),
        mb(k.textures - k.textures_written),
        mb(k.buffers),
        mb(k.both),
        mb(k.committed - k.textures - k.buffers - k.both),
    );
}

/// Whether `[start, start + len)` lies in the mirror (made, in the arena).
pub(crate) fn holds(start: u64, len: u64) -> bool {
    [0, 1].into_iter().filter_map(made_by).filter(|m| m.idx == 1 || on()).any(|m| start as usize >= m.at && (start + len) as usize <= m.at + m.len)
}

/// Adds `[from, to)` to the ranges of `set` (apart and not touching).
fn insert(set: &mut BTreeMap<usize, usize>, mut from: usize, mut to: usize) {
    if from >= to {
        return;
    }
    // The ranges that touch it are taken out and joined into it.
    let touching: Vec<(usize, usize)> = set.range(..=to).rev().take_while(|&(_, &end)| end >= from).map(|(&a, &b)| (a, b)).collect();
    for (a, b) in touching {
        set.remove(&a);
        from = from.min(a);
        to = to.max(b);
    }
    set.insert(from, to);
}

/// `[from, to)` of the pool, widened to [`BACK_BLOCK`], joined into `set`
/// (a list's ranges shaders write over the pool's mirror, merged as they are
/// declared, on the recording thread: the submission only joins the lists').
pub(crate) fn join(set: &mut BTreeMap<usize, usize>, from: usize, to: usize) {
    let Some(made) = POOL.get().and_then(Option::as_ref) else {
        return;
    };
    join_in(set, made.at, made.len, from, to);
}

/// `[from, to)` cut to the `len` bytes of the pool at `pool` and widened to
/// [`BACK_BLOCK`] from the pool's start (not past its end); `None` if
/// nothing of it lies in the pool.
fn widened(pool: usize, len: usize, from: usize, to: usize) -> Option<(usize, usize)> {
    let (from, to) = (from.max(pool), to.min(pool + len));
    if from >= to {
        return None;
    }
    let from = pool + (from - pool) / BACK_BLOCK * BACK_BLOCK;
    let to = (pool + (to - pool).div_ceil(BACK_BLOCK) * BACK_BLOCK).min(pool + len);
    Some((from, to))
}

/// [`join`] over the `len` bytes of the pool at `pool`.
fn join_in(set: &mut BTreeMap<usize, usize>, pool: usize, len: usize, from: usize, to: usize) {
    let Some((from, to)) = widened(pool, len, from, to) else {
        return;
    };
    // (Inside one already: the common case, one look.)
    if set.range(..=from).next_back().is_some_and(|(_, &end)| end >= to) {
        return;
    }
    insert(set, from, to);
}

/// Whether `[from, to)` meets a range of `set`.
fn meets(set: &BTreeMap<usize, usize>, from: usize, to: usize) -> bool {
    set.range(..to).next_back().is_some_and(|(_, &end)| end > from)
}

/// `[at, at + len)` is to be sent: what of it lies in committed tiles.
fn mark(made: &Made, at: usize, len: usize) {
    // The pages at home on the card: their writers write the homes.
    if made.idx == 0 && pages() {
        return;
    }
    let (from, to) = (at.max(made.at), (at + len).min(made.at + made.len));
    if from >= to {
        return;
    }
    let runs = made.committed_runs((from - made.at) / TILE, (to - made.at).div_ceil(TILE));
    if runs.is_empty() {
        return;
    }
    let mut dirty = {
        let _locking = crate::timeline::span("mirror: the to-send lock");
        DIRTY.lock().unwrap_or_else(|e| e.into_inner())
    };
    for (a, b) in runs {
        let (a, b) = ((made.at + a * TILE).max(from), (made.at + b * TILE).min(to));
        insert(&mut dirty, a, b);
    }
}

/// [`mark`] of each of `spans` (`(at, len)`), the to-send lock taken once.
fn mark_spans(made: &Made, spans: &[(usize, usize)]) {
    // The pages at home on the card: their writers write the homes.
    if made.idx == 0 && pages() {
        return;
    }
    let mut todo: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for &(at, len) in spans {
        let (from, to) = (at.max(made.at), (at + len).min(made.at + made.len));
        if from >= to {
            continue;
        }
        let (first, last) = ((from - made.at) / TILE, (to - made.at).div_ceil(TILE));
        // (Most lie in one tile: no list of runs for it.)
        if last == first + 1 {
            if made.is_committed(first) {
                todo.push((from, to));
            }
            continue;
        }
        for (a, b) in made.committed_runs(first, last) {
            todo.push(((made.at + a * TILE).max(from), (made.at + b * TILE).min(to)));
        }
    }
    if todo.is_empty() {
        return;
    }
    let mut dirty = {
        let _locking = crate::timeline::span("mirror: the to-send lock");
        DIRTY.lock().unwrap_or_else(|e| e.into_inner())
    };
    for (a, b) in todo {
        insert(&mut dirty, a, b);
    }
}

/// A writer wrote `[at, at + len)` (`crate::arena`'s `wrote`, every channel;
/// before the count textures go by is raised): what of it is mirrored is to
/// be sent. What lies in tiles with no memory yet is not kept: those tiles'
/// range is sent whole when they get it.
pub(crate) fn wrote(at: usize, len: usize) {
    if len == 0 {
        return;
    }
    for made in [0, 1].into_iter().filter_map(made_by) {
        mark(made, at, len);
    }
}

/// [`wrote`] for the title's CPU writes found by looking (a texture's
/// refresh): in the pool not over what flights in the air write there
/// ([`mark_cpu`]).
pub(crate) fn wrote_cpu(at: usize, len: usize) {
    if len == 0 {
        return;
    }
    for made in [0, 1].into_iter().filter_map(made_by) {
        if made.idx == 1 {
            mark_cpu(made, at, len);
        } else {
            mark(made, at, len);
        }
    }
}

/// `VICTORY_PAGES_DUE_COPY=0`: what the title writes through other views of
/// a page is not copied into the page's home ([`due`]). On by default.
fn due_copy_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PAGES_DUE_COPY").is_none_or(|v| v != "0"))
}

/// The arena's 64 KiB `blocks` were noted written by `crate::watch` (due:
/// a view of their page outside the arena may have been written, the
/// title's stores through its CPU or pool view): to be sent, and counted for
/// the textures over them.
pub(crate) fn due(blocks: &[(usize, u16)]) {
    if blocks.is_empty() || !on() {
        return;
    }
    const BLOCK: usize = crate::watch::PAGE;
    let made = MADE.get().and_then(Option::as_ref);
    // (`VICTORY_SWEEP_BESIDE=1`: one hold of the to-send lock for all the runs.)
    let batched = made.is_some_and(|made| sweep_beside_on() && {
        let spans: Vec<(usize, usize)> = blocks
            .iter()
            .flat_map(|&(block, parts)| {
                super::due_diff::runs(parts).into_iter().map(move |(first, n)| (block * BLOCK + first * 4096, n * 4096))
            })
            .collect();
        mark_spans(made, &spans);
        true
    });
    for &(block, parts) in blocks {
        for (first, n) in super::due_diff::runs(parts) {
            let (at, len) = (block * BLOCK + first * 4096, n * 4096);
            if let Some(made) = made.filter(|_| !batched) {
                mark(made, at, len);
            }
            // With the pages at home on the card, `mark` sends nothing: what the
            // title writes through another view of the page goes into its home
            // from title memory, before the count goes up (as in SandBar
            // 17f455d3; 72c0cb29 took it out so that the writing code is hooked
            // instead, which nothing does yet, and the home then keeps old
            // bytes). `VICTORY_PAGES_DUE_COPY=0` leaves it out.
            if pages() && due_copy_on() {
                super::homes::copy_in(at, len, std::panic::Location::caller());
            }
            crate::cardpool::card_written(at as u64, len as u64);
        }
    }
    if !stats_on() {
        return;
    }
    const PAGE: usize = 4096;
    let used = USED.lock().unwrap_or_else(|e| e.into_inner());
    let (mut read, mut committed, mut rest) = (0u64, 0u64, 0u64);
    for &(block, _) in blocks {
        for page in (block * BLOCK..(block + 1) * BLOCK).step_by(PAGE) {
            if meets(&used, page, page + PAGE) {
                read += 1;
            } else if made.is_some_and(|m| page >= m.at && m.is_committed((page - m.at) / TILE)) {
                committed += 1;
            } else {
                rest += 1;
            }
        }
    }
    drop(used);
    for (count, n) in DUE.iter().zip([blocks.len() as u64, read, committed, rest]) {
        count.fetch_add(n, Relaxed);
    }
}

/// At a submission, first: the title's other views of the mirrored blocks
/// are covered, and the due blocks among them noted (`crate::watch`'s
/// `arena_sweep`, which tells [`due`]). Nothing asks the write watch about
/// the mirror's ranges any more, so this is where their due blocks come
/// from. With `VICTORY_ARENA_COVER_STATS=1` the whole arena.
pub(crate) fn sweep() {
    sweep_pool(None);
    let Some(made) = MADE.get().and_then(Option::as_ref).filter(|_| on()) else {
        return;
    };
    // (Ahead of this submission's taking of what is to be sent.)
    release(made);
    if stats_on() {
        crate::watch::arena_sweep(made.at, made.at + made.len);
        return;
    }
    let runs: Vec<(usize, usize)> =
        made.committed_runs(0, made.len.div_ceil(TILE)).into_iter().map(|(a, b)| (made.at + a * TILE, made.at + b * TILE)).collect();
    crate::watch::arena_sweep_runs(&runs);
}

/// `VICTORY_SWEEP_BESIDE=1` (off by default): [`sweep`] in two parts.
/// The first ([`sweep_first`]) is begun by the submission on a kept thread
/// right after its refreshes, and runs beside its steps; the second
/// ([`sweep_second`]) is done at the old place, in front of the send's taking
/// of what is to be sent, and does what came meanwhile. Also: the to-send
/// lock is taken once for the runs of a due note ([`due`]).
///
/// Why: [`sweep`] was 8 to 11 ms of a submission's send on the submitting
/// thread with the arena mirrored, two thirds of it the cover of the title's
/// other views (`VirtualProtect`, the guards' lock) and the pool's journal
/// (RTX 5070 Ti, i7-14700KF, sampling profile of 2026-12-03). Nothing of the
/// steps reads what it makes.
///
/// What stays the same: every block due or whose views changed is looked at
/// by one of the parts, and the journal's pages noted after the first part
/// began by the second; what is sent is taken, and the tiles given back are
/// released ([`release`]), after both, on the submitting thread. What may
/// differ: the second part looks at the arena's runs again, so a block the
/// first left due is noted again after the steps; a hot block is noted only
/// by the second (once a frame, as before).
pub(crate) fn sweep_beside_on() -> bool {
    crate::asked_for!("VICTORY_SWEEP_BESIDE")
}

/// Whether the pool's part goes in the first part too (on with
/// [`sweep_beside_on`]; `VICTORY_SWEEP_BESIDE_POOL=0` leaves it to the second).
fn sweep_beside_pool() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SWEEP_BESIDE_POOL").is_none_or(|v| v != "0"))
}

/// Whether a submission's sweep may begin beside its steps: something to
/// sweep, the usual sweep (not the whole arena's count), and no wait for a
/// flight in it ([`join_wait_on`]: the thread that lands it might be the one
/// that took the job). Called with [`sweep_beside_on`] and the submission's
/// asking standing.
pub(crate) fn sweep_goes_beside() -> bool {
    (on() || pool_on()) && !stats_on() && !join_wait_on()
}

/// What the first part of a sweep did, for the second.
pub(crate) struct Swept {
    /// The pool's: the asking's number the second part looks after, and the
    /// asking the journal's ranges were read at (`None`: the pool was not
    /// swept or no range was asked ahead, the second part does it whole).
    pool: Option<(u64, u64)>,
}

/// The arena's committed runs, as title addresses.
fn arena_runs(made: &Made) -> Vec<(usize, usize)> {
    made.committed_runs(0, made.len.div_ceil(TILE)).into_iter().map(|(a, b)| (made.at + a * TILE, made.at + b * TILE)).collect()
}

/// The first part of [`sweep`], on a kept thread: the pool's journal, and the
/// arena's blocks covered and noted, a few under each hold of the guards'
/// lock. Not [`release`], which is the submitting thread's.
pub(crate) fn sweep_first() -> Swept {
    // (As much as the refreshes' threads take at once: the title's faults wait.)
    const AT_ONCE: usize = 32;
    let pool = if sweep_beside_pool() { sweep_pool(None) } else { None };
    if let Some(made) = MADE.get().and_then(Option::as_ref).filter(|_| on()) {
        let runs = arena_runs(made);
        crate::watch::arena_sweep_part(&runs, AT_ONCE, true);
    }
    Swept { pool }
}

/// [`sweep`] after [`sweep_first`]: what was noted since.
pub(crate) fn sweep_second(first: Swept) {
    sweep_pool(first.pool);
    let Some(made) = MADE.get().and_then(Option::as_ref).filter(|_| on()) else {
        return;
    };
    // (Ahead of this submission's taking of what is to be sent.)
    release(made);
    let runs = arena_runs(made);
    crate::watch::arena_sweep_part(&runs, usize::MAX, false);
}

/// The pool's part of [`sweep`]: what the write watch's journal has of the
/// pool's mirrored tiles since its last look is to be sent, a page at a
/// time. Asked with the tiles' runs (the kernel then, and the journal).
///
/// `since` (`VICTORY_SWEEP_BESIDE=1`, the second part of a split sweep): only
/// the pages the journal noted at an asking after it are looked at (the
/// value [`sweep_pool`] gave, the first part's). Gives the asking's number
/// taken before the look: everything noted after it is for a look after.
fn sweep_pool(since: Option<(u64, u64)>) -> Option<(u64, u64)> {
    let made = POOL.get().and_then(Option::as_ref)?;
    let started = std::time::Instant::now();
    // (Before the journal is read: a note made while it is read has a number
    // after this one, and a note with a number up to it is in what is read.)
    let stamp = crate::watch::asking_now();
    // What the submission's one asking found (its copies over the mirror are
    // asked with it): the write watch's pages (of 64 KiB, by number) written
    // since they were last sent. (Its sent mark is the one of the page's
    // first 4 KiB in the pool.)
    let mut blocks: Vec<(usize, usize)> = Vec::new();
    let found = {
        let _asking = crate::timeline::span("sweep: the write watch's journal");
        match since {
            None => crate::watch::ahead_written(made.at, made.at + made.len),
            Some((since, asked)) => crate::watch::ahead_written_after(made.at, made.at + made.len, since, asked),
        }
    };
    let read_at = found.as_ref().map(|&(now, _)| now);
    if let Some((now, written)) = found {
        made.asked.store(now, SeqCst);
        for (block, w) in written {
            let Some((from, to, page)) = pool_part_of_block(block, made.at, made.len) else {
                continue;
            };
            let Some(sent) = made.sent.get(page) else {
                continue;
            };
            if w > sent.load(Relaxed) {
                sent.store(w, Relaxed);
                blocks.push((from, to));
            }
        }
    }
    if !blocks.is_empty() {
        let _marking = crate::timeline::span("sweep: marking what to send");
        let gpu = IN_AIR.lock().unwrap_or_else(|e| e.into_inner());
        let clobbered: usize = blocks.iter().filter(|&&(a, b)| meets(&gpu, a, b)).map(|(a, b)| b - a).sum();
        drop(gpu);
        COUNTS[CLOBBERED].fetch_add(clobbered as u64, Relaxed);
        COUNTS[SWEPT].fetch_add(blocks.iter().map(|(a, b)| (b - a) as u64).sum(), Relaxed);
        if coherent_on() {
            // Joins, then the sends, under one hold of the set's lock.
            coherent_sweep(made, &blocks);
        } else {
            for (from, to) in blocks {
                mark_cpu(made, from, to - from);
            }
        }
    }
    COUNTS[SWEEP_US].fetch_add(started.elapsed().as_micros() as u64, Relaxed);
    // (No read, no stamp: the second part then reads all of it.)
    read_at.map(|asked| (stamp, asked))
}

/// The part of the write watch's `block` (64 KiB, by number: its
/// [`crate::watch::PAGE`]) in the `len` bytes of the pool at `pool`, as
/// (from, to), with the 4 KiB page of the pool its sent mark is kept by (the
/// part's first); `None` if none of the block lies there ([`sweep_pool`]).
fn pool_part_of_block(block: usize, pool: usize, len: usize) -> Option<(usize, usize, usize)> {
    const BLOCK: usize = crate::watch::PAGE;
    let (from, to) = ((block * BLOCK).max(pool), (block * BLOCK + BLOCK).min(pool + len));
    (from < to).then(|| (from, to, (from - pool) / 4096))
}

/// What shaders may write in the pool's mirror, as declared (for [`line`]).
static GPU_WRITTEN: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

/// Shaders of a submission may write `[at, at + len)` of title memory over a
/// copy in place (`crate::shadow`'s `gpu_writes`, `shader_writes`): in the
/// pool's mirror, counted, and kept to count what sends carry over it. (It
/// stays in the mirror, nothing lands.)
pub(crate) fn shader_wrote(at: u64, len: u64) {
    let Some(made) = POOL.get().and_then(Option::as_ref) else {
        return;
    };
    let (at, len) = (at as usize, len as usize);
    if at >= made.at + made.len || at + len <= made.at {
        return;
    }
    COUNTS[SHADER_BYTES].fetch_add(len as u64, Relaxed);
    insert(&mut GPU_WRITTEN.lock().unwrap_or_else(|e| e.into_inner()), at, at + len);
}

/// What shaders wrote in the pool's mirror goes back to title memory
/// (`VICTORY_POOL_MIRROR`): a small copy-back of its own, not the copies'.
///
/// At each submission that declares shader writes over the mirror
/// (`crate::host`'s `arena_uploads::pool_back`, on the submitting thread),
/// those ranges (widened to 256 bytes) are copied by the card, in its own
/// memory, out of the mirror before the submission's lists. After them a
/// pass of ours compares the mirror with that copy, 256 bytes a group, and
/// writes only the blocks that differ, with a bit per dword that differs,
/// packed into memory the CPU reads. Once the flight has run (the relay's
/// landing, [`land_backs`], before the title is told) the dwords those bits
/// name go into title memory: what the title's CPU wrote beside them stays.
/// Only what changed crosses the bus, nothing is compared on the CPU, and
/// the submitting thread only records two lists.
///
/// What shaders were ever declared to write ([`GPU_WRITTEN`]) is the card's:
/// the title's stores found by the write watch are sent up around it
/// ([`mark_cpu`]), so the landing's own stores (or the title's stale bytes)
/// never go over what a later flight wrote in the mirror.
struct Back {
    number: u64,
    /// The submission's buffers (given back when dropped, once landed).
    _keep: Box<dyn Send>,
    /// The packed blocks' mapping, and how many fit.
    data: usize,
    cap: u32,
    /// Title address, bytes, offset in the copy (by offset).
    items: Vec<(usize, usize, usize)>,
}

static BACKS: Mutex<Vec<Back>> = Mutex::new(Vec::new());

/// The ranges of the pool shaders of submissions not yet landed may write
/// (title address, end), merged: rebuilt from [`BACKS`] when one is sent or
/// landed. Sends of the title's CPU writes leave them out ([`mark_cpu`]):
/// the mirror holds newer bytes there than title memory until they land.
/// Once landed they are sent as any (before, every range ever declared was
/// left out for good, and the title's later writes there never reached the
/// mirror: some faces stayed gray, 2026-12-01).
static IN_AIR: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

/// [`IN_AIR`] made again from `backs`.
fn rebuild_in_air(backs: &[Back]) {
    let set = in_air_of(backs);
    *IN_AIR.lock().unwrap_or_else(|e| e.into_inner()) = set;
}

/// The ranges `backs` cover, merged ([`rebuild_in_air`]).
fn in_air_of(backs: &[Back]) -> BTreeMap<usize, usize> {
    let mut set = BTreeMap::new();
    for back in backs {
        for &(title, len, _) in &back.items {
            insert(&mut set, title, title + len);
        }
    }
    set
}

/// The submission being prepared declares its shaders write `ranges` (title
/// address, end) of the pool's mirror: the textures detiled from the mirror
/// over them see a new notice now (`crate::cardpool::card_written`), so a
/// later submission's refresh detiles them again, behind these writes on the
/// queue. (Before, only the landing told, and without the copy-back nothing
/// did: mirrored textures kept what they had, and flickered.)
pub(crate) fn shaders_will_write(ranges: &[(usize, usize)]) {
    if !pool_textures() {
        return;
    }
    let mut set = BTreeMap::new();
    for &(a, b) in ranges {
        insert(&mut set, a, b);
    }
    for (a, b) in set {
        crate::cardpool::card_written(a as u64, (b - a) as u64);
    }
}

/// Whether what shaders write in the pool's mirror is copied back to title
/// memory (`VICTORY_POOL_BACK=0`: not; on by default). Without it there is no
/// scratch on the card (the before-copies, up to 512 MiB kept), no compare
/// pass and no landing; title memory keeps its own bytes where shaders wrote
/// the mirror, and the title's CPU writes are not sent over those ranges.
pub(crate) fn back_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| back_on_by(std::env::var_os("VICTORY_POOL_BACK").as_deref()))
}

/// [`back_on`] for a value of `VICTORY_POOL_BACK`: on unless it is `0`.
fn back_on_by(v: Option<&std::ffi::OsStr>) -> bool {
    v.is_none_or(|v| v != "0")
}

/// The bytes the pass compares a group and lands a record: a block.
pub(crate) const BACK_BLOCK: usize = 256;

/// The ranges (title address, end) the submission being prepared declares
/// shaders write over the pool's mirror: noted by its steps, taken when its
/// reads are recorded (one submission is prepared at a time).
static POOL_WRITES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// A step of the submission being prepared declares shaders write `[at, at +
/// len)` over the pool's mirror.
pub(crate) fn pool_wrote(at: usize, len: usize) {
    TRACE[0].fetch_add(1, Relaxed);
    POOL_WRITES.lock().unwrap_or_else(|e| e.into_inner()).push((at, at + len));
}

/// Steps the submissions noted ([`pool_wrote`]), and declarations made over
/// the pool's mirror ([`pool_declared`]): for the frame line.
static TRACE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A copy over the pool's mirror declared a shader write as a step.
pub(crate) fn pool_declared(at: u64) {
    if in_pool(at as usize) {
        TRACE[1].fetch_add(1, Relaxed);
    }
}

/// [`pool_wrote`]'s ranges, taken.
pub(crate) fn take_pool_writes() -> Vec<(usize, usize)> {
    std::mem::take(&mut *POOL_WRITES.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The ranges `ranges` (title address, end) shaders of a submission may
/// write in the pool's mirror, widened to [`BACK_BLOCK`], merged and cut at
/// the windows' edges: title address, bytes, the window's buffer, the offset
/// in it, and its card address there.
pub(crate) fn back_plan(ranges: Vec<(usize, usize)>) -> Vec<(usize, usize, ID3D12Resource, u64, u64)> {
    let Some(made) = POOL.get().and_then(Option::as_ref) else {
        return Vec::new();
    };
    let pieces = back_pieces(made.at, made.len, ranges);
    let mut out = Vec::with_capacity(pieces.len());
    for (a, end) in pieces {
        // Only what lies in tiles with memory: the rest of a range no copy
        // over the mirror holds. Cut by the tiles (before, a piece went or
        // stayed whole by its first tile's: a piece starting in a tile with
        // none was never landed, one ending in such tiles read them).
        for (a, end) in committed_cut(made.at, a, end, &made.committed) {
            if let Some((window, offset)) = made.window_of(a) {
                out.push((a, end - a, window.buffer.clone(), offset, window.gpu + offset));
            }
        }
    }
    out
}

/// The parts of `[a, end)` (title addresses, inside one window of the pool
/// at `pool`) that lie in tiles with memory (`bits`, a bit a tile from the
/// pool's start), in order.
fn committed_cut(pool: usize, a: usize, end: usize, bits: &[AtomicU64]) -> Vec<(usize, usize)> {
    if a >= end {
        return Vec::new();
    }
    runs(bits, (a - pool) / TILE, (end - pool).div_ceil(TILE))
        .into_iter()
        .map(|(from, to)| ((pool + from * TILE).max(a), (pool + to * TILE).min(end)))
        .filter(|(from, to)| from < to)
        .collect()
}

/// [`back_plan`]'s ranges over the `len` bytes of the pool at `pool`:
/// `ranges` ([`widened`]) sorted and merged where they touch or overlap,
/// then cut at the [`WINDOW`] edges from the pool's start, as (title
/// address, end).
fn back_pieces(pool: usize, len: usize, mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_unstable();
    let mut joined: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (a, b) in ranges {
        let Some((a, b)) = widened(pool, len, a, b) else {
            continue;
        };
        match joined.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => joined.push((a, b)),
        }
    }
    let mut out = Vec::with_capacity(joined.len());
    for (mut a, b) in joined {
        while a < b {
            let end = b.min(pool + ((a - pool) / WINDOW + 1) * WINDOW);
            out.push((a, end));
            a = end;
        }
    }
    out
}

/// Submission `number`'s copy and compare were recorded: kept until its
/// flight lands. `items`: title address, bytes, offset in the copy.
pub(crate) fn back_sent(number: u64, keep: Box<dyn Send>, data: usize, cap: u32, items: Vec<(usize, usize, usize)>) {
    let bytes: usize = items.iter().map(|i| i.1).sum();
    COUNTS[BACK_READ].fetch_add(bytes as u64, Relaxed);
    let mut backs = BACKS.lock().unwrap_or_else(|e| e.into_inner());
    // (Without the relay nothing lands them: the oldest go.)
    if backs.len() >= 256 {
        backs.remove(0);
        COUNTS[BACK_LOST].fetch_add(1, Relaxed);
    }
    backs.push(Back { number, _keep: keep, data, cap, items });
    rebuild_in_air(&backs);
}

/// The flights up to submission `upto` have run (the relay's landing, before
/// the title is told): the dwords their shaders changed in the mirror go
/// into title memory, oldest first.
pub(crate) fn land_backs(upto: u64) {
    if !pool_on() {
        return;
    }
    // (The coherent set's pull first: what this flight's shaders changed
    // lands after it, over it, as the copy-back's landing always does.)
    let coherent = coherent_on().then(std::time::Instant::now);
    land_pull(upto);
    land_backs_now(upto);
    if let Some(started) = coherent {
        // (All of the copy-back is the set's with it on: on the way to the
        // title's fence.)
        COH[COH_LAND_US].fetch_add(started.elapsed().as_micros() as u64, Relaxed);
        coherent_landed(upto);
    }
    if verify_on() {
        verify_land(upto);
    }
}

fn land_backs_now(upto: u64) {
    let taken: Vec<Back> = {
        let mut backs = BACKS.lock().unwrap_or_else(|e| e.into_inner());
        if backs.is_empty() {
            return;
        }
        let (done, left): (Vec<Back>, Vec<Back>) = std::mem::take(&mut *backs).into_iter().partition(|b| b.number <= upto);
        *backs = left;
        done
    };
    if taken.is_empty() {
        return;
    }
    let started = std::time::Instant::now();
    let safe = crate::safecopy::on();
    let (mut put, mut over) = (0u64, 0u64);
    // The 4 KiB pages written, for those who read them (below).
    let mut pages: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
    const ENTRY: usize = 16 + BACK_BLOCK;
    for back in &taken {
        // SAFETY: the card is done writing the buffer (the flight ran); ours.
        let count = unsafe { (back.data as *const u32).read_volatile() };
        if count > back.cap {
            over += u64::from(count - back.cap);
        }
        for e in 0..count.min(back.cap) as usize {
            let entry = back.data + 16 + e * ENTRY;
            // SAFETY: as above; the entry lies in the buffer (`cap` of them).
            let (block, lo, hi) = unsafe {
                let p = entry as *const u32;
                (p.read_volatile() as usize, p.add(1).read_volatile(), p.add(2).read_volatile())
            };
            let off = block * BACK_BLOCK;
            let i = back.items.partition_point(|it| it.2 <= off);
            let Some(&(title, len, at)) = i.checked_sub(1).and_then(|i| back.items.get(i)) else {
                continue;
            };
            if off - at >= len {
                continue;
            }
            let base = title + (off - at);
            let mut bits = u64::from(lo) | u64::from(hi) << 32;
            while bits != 0 {
                let d = bits.trailing_zeros() as usize;
                let run = (!(bits >> d)).trailing_zeros() as usize;
                let run = run.min(64 - d);
                let (src, dst) = ((entry + 16 + d * 4) as *const u8, (base + d * 4) as *mut u8);
                pages.insert((base + d * 4) / 4096);
                if safe {
                    // SAFETY: the source lies in our buffer; title memory is
                    // written through the guarded copy.
                    if unsafe { crate::safecopy::copy(dst, src, run * 4) } {
                        put += run as u64 * 4;
                    }
                } else {
                    // SAFETY: as above; title memory committed (a copy over
                    // the mirror holds it).
                    unsafe { std::ptr::copy_nonoverlapping(src, dst, run * 4) };
                    put += run as u64 * 4;
                }
                bits &= if d + run >= 64 { 0 } else { !0u64 << (d + run) };
            }
        }
    }
    if over > 0 {
        COUNTS[BACK_LOST].fetch_add(over, Relaxed);
    }
    // What shaders wrote is in title memory now: told as the copies'
    // landing tells it (`crate::watch::landed_direct`), so that textures
    // picked by index over it are made due and textures in the card's
    // memory or the mirror over it are detiled again. Not the mirror's own
    // send: it holds these bytes already, and later flights may have written
    // over them there.
    tell_landed(pages);
    rebuild_in_air(&BACKS.lock().unwrap_or_else(|e| e.into_inner()));
    COUNTS[BACK_PUT].fetch_add(put, Relaxed);
    COUNTS[BACK_US].fetch_add(started.elapsed().as_micros() as u64, Relaxed);
    drop(taken);
}

/// The 4 KiB `pages` (by number) of title memory a landing wrote, told as
/// the copies' landing tells it ([`land_backs_now`], [`land_pull`]).
fn tell_landed(pages: std::collections::BTreeSet<usize>) {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for page in pages {
        match spans.last_mut() {
            Some(last) if last.0 + last.1 == page * 4096 => last.1 += 4096,
            _ => spans.push((page * 4096, 4096)),
        }
    }
    if !spans.is_empty() {
        crate::descriptor::host::remapped_ranges(spans.iter().copied());
        for &(at, len) in &spans {
            crate::cardpool::card_written(at as u64, len as u64);
            crate::watch::touched(at, len);
        }
    }
}

/// `VICTORY_POOL_COHERENT=1` (off by default; only with the copy-back off,
/// `VICTORY_POOL_BACK=0`, which it is in `victory play`): the coherent set,
/// the pool's ranges where title memory and the mirror are kept the same
/// both ways, as with the copy-back on, while the rest of the pool stays
/// the card's.
///
/// Why (2026-12-02, issue #11, #8, #9; RTX 3080 and Series S here too):
/// with the copy-back off faces stay frozen in their rest pose, with it on
/// they move, at ~25% of the frame rate (32.3 against 24.5 fps on the
/// reporter's laptop) and ~435 MB of the card's memory for its scratch.
/// Shaders are declared to write ~2.7 GB a frame over the pool in coarse
/// ranges, so [`GPU_WRITTEN`] soon covers much of it, and without the
/// copy-back the title's CPU writes there are never sent ([`mark_cpu`]): the
/// face network's per-frame inputs among them, as it seems. And what
/// shaders write is never landed, should the title's CPU read it.
///
/// How:
/// - A range joins when the per-submission sweep ([`sweep_pool`]) finds the
///   title's CPU wrote a block of the write watch's (64 KiB) that meets
///   [`GPU_WRITTEN`] ([`coherent_sweep`]). From then on, what shaders are
///   declared to write there is copied back and landed, dword by dword, as
///   with the copy-back on (`arena_uploads::pool_back`, [`back_plan`] given
///   only the set's part of the submission's ranges), before the title's
///   fence; everything outside the set is left as it was.
/// - It is *synced* at once: under the same hold of the set's lock as the
///   join, the title's CPU writes there are sent around what flights in the
///   air write ([`IN_AIR`]), not around all shaders ever wrote
///   ([`cpu_sends`]), the bytes that made it join in that same submission.
///   What shaders wrote there before (never landed: title memory is older)
///   is sent over in the mirror once, and so is what flights in the air when
///   it joined write there (planned without its copy-back: counted).
/// - `VICTORY_POOL_COHERENT_PULL=1` ([`pull_mode`]): a range that joins is
///   *joining* first (CPU writes still sent around [`GPU_WRITTEN`]), pulled
///   once out of the mirror after a submission's lists, and at that flight's
///   landing merged into title memory ([`land_pull`]): a dword shaders were
///   declared to write takes the mirror's value unless the title's CPU
///   changed it since the pull was recorded. Then it is synced, and sent
///   once whole. Shaders' earlier bytes are kept; what the CPU wrote there
///   until the pull was recorded is lost once (inputs written every frame
///   come again).
/// - `VICTORY_POOL_COHERENT_JOIN_WAIT=1` ([`join_wait_on`]): a join waits
///   for the flights in the air over its range to land.
/// - A range never leaves the set.
/// - The set is bounded (`VICTORY_POOL_COHERENT_MAX_MB`, 256 by default):
///   past it no range joins, said once; near the whole pool it would cost as
///   much as the copy-back.
/// - `VICTORY_POOL_BACK=1`: all of the pool is coherent already, and this is
///   off.
///
/// What the CPU reads but never writes is not found (no read is watched):
/// that would take the copy-back, or page guards.
pub(crate) fn coherent_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    pool_on() && !back_on() && *ON.get_or_init(|| std::env::var_os("VICTORY_POOL_COHERENT").is_some_and(|v| v == "1"))
}

/// The most bytes the coherent set holds (`VICTORY_POOL_COHERENT_MAX_MB`,
/// MiB; 256).
fn coherent_most() -> usize {
    static MOST: OnceLock<usize> = OnceLock::new();
    *MOST.get_or_init(|| coherent_most_by(std::env::var("VICTORY_POOL_COHERENT_MAX_MB").ok().as_deref()))
}

/// [`coherent_most`] for a value of `VICTORY_POOL_COHERENT_MAX_MB`.
fn coherent_most_by(v: Option<&str>) -> usize {
    v.and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(256) << 20
}

/// How the coherent set keeps its ranges ([`coherent_mode`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// As `VICTORY_POOL_BACK=1` there: the title's CPU writes sent whole (a
    /// 64 KiB block of the write watch's) around what flights in the air
    /// write ([`IN_AIR`]), declared shader writes copied back and landed.
    Back,
    /// `VICTORY_POOL_COHERENT_BACK=0`: the sends as with [`Mode::Back`]
    /// (around what flights in the air were declared to write,
    /// [`DECLARED_AIR`]), nothing copied back. Title memory stays older than
    /// the mirror where shaders wrote, so a block's send carries those old
    /// bytes over what shaders wrote there before.
    SendOnly,
    /// `VICTORY_POOL_COHERENT_DIFF=1`: nothing copied back, and in the set
    /// only the dwords the title's CPU changed are sent, found by comparing
    /// the block with a copy of it kept in the PC's memory (a shadow) at
    /// each sweep that finds it written ([`diff_runs`]). What shaders wrote
    /// in the mirror stays wherever the CPU did not write.
    Diff,
}

/// The coherent set's [`Mode`] (read once).
fn coherent_mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        mode_by(std::env::var("VICTORY_POOL_COHERENT_DIFF").ok().as_deref(), std::env::var("VICTORY_POOL_COHERENT_BACK").ok().as_deref())
    })
}

/// [`coherent_mode`] for the values of `VICTORY_POOL_COHERENT_DIFF` and
/// `VICTORY_POOL_COHERENT_BACK`: the compare wins.
fn mode_by(diff: Option<&str>, back: Option<&str>) -> Mode {
    if diff == Some("1") {
        Mode::Diff
    } else if back == Some("0") {
        Mode::SendOnly
    } else {
        Mode::Back
    }
}

/// Whether the coherent set copies back what shaders write in it (its
/// [`Mode::Back`]: `crate::host`'s `arena_uploads::pool_back`).
pub(crate) fn coherent_copies_back() -> bool {
    coherent_on() && coherent_mode() == Mode::Back
}

/// `VICTORY_POOL_COHERENT_NARROW=1` (off by default): a block joins only once
/// the title's CPU is seen changing a dword shaders were declared to write
/// (the real conflict), not at its first write beside such bytes. Its first
/// write keeps a copy of it (a candidate, in the PC's memory, as many bytes
/// as the set's cap); a later one compares ([`diff_runs`]).
fn narrow_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_POOL_COHERENT_NARROW").is_some_and(|v| v == "1"))
}

/// `VICTORY_POOL_COHERENT_QUIET_S` (seconds; 0, never, by default): a block
/// of the set the title's CPU has not written for that long leaves it, with
/// its copy ([`Coherent::expire`]). As milliseconds.
fn quiet_ms() -> u64 {
    static MS: OnceLock<u64> = OnceLock::new();
    *MS.get_or_init(|| quiet_ms_by(std::env::var("VICTORY_POOL_COHERENT_QUIET_S").ok().as_deref()))
}

/// [`quiet_ms`] for a value of `VICTORY_POOL_COHERENT_QUIET_S`.
fn quiet_ms_by(v: Option<&str>) -> u64 {
    v.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0).saturating_mul(1000)
}

/// Milliseconds since the first ask (the set's clock).
fn coherent_ms() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// The coherent set ([`coherent_on`]): its ranges (title address, end),
/// each in one of three maps, apart and not touching within each.
struct Coherent {
    /// Kept the same both ways: CPU writes sent around [`IN_AIR`].
    synced: BTreeMap<usize, usize>,
    /// Joined, waiting for their pull: CPU writes still sent around
    /// [`GPU_WRITTEN`].
    joining: BTreeMap<usize, usize>,
    /// Taken from `joining` for the pull in the air ([`PULL`]).
    pulling: Vec<(usize, usize)>,
    /// The bytes of all three.
    bytes: usize,
    /// The cap was reached and said.
    full_said: bool,
    /// [`Mode::Diff`]: title memory over each synced block as last compared,
    /// by the block's address (a dword each).
    shadows: BTreeMap<usize, Box<[u32]>>,
    /// [`narrow_on`]: blocks not in the set, as the title's CPU last left
    /// them, by address; and their bytes.
    candidates: BTreeMap<usize, Box<[u32]>>,
    candidate_bytes: usize,
    /// Copies of blocks of no more use, to read the next ones into.
    spare: Vec<Box<[u32]>>,
    /// [`quiet_ms`]: the set's blocks (address: end, when the title's CPU
    /// last wrote them), and when they were last looked over.
    last: BTreeMap<usize, (usize, u64)>,
    expired_at: u64,
}

static COHERENT: Mutex<Coherent> = Mutex::new(Coherent::new());

/// What the joins of one sweep did ([`Coherent::join`]).
#[derive(Debug, Default, PartialEq)]
struct Joined {
    blocks: u64,
    bytes: u64,
    /// Bytes that would have joined, past the cap.
    refused: u64,
    /// The ranges that joined (title address, end).
    ranges: Vec<(usize, usize)>,
}

impl Coherent {
    const fn new() -> Coherent {
        Coherent {
            synced: BTreeMap::new(),
            joining: BTreeMap::new(),
            pulling: Vec::new(),
            bytes: 0,
            full_said: false,
            shadows: BTreeMap::new(),
            candidates: BTreeMap::new(),
            candidate_bytes: 0,
            spare: Vec::new(),
            last: BTreeMap::new(),
            expired_at: 0,
        }
    }

    /// Whether all of `[a, b)` is synced.
    fn synced_whole(&self, a: usize, b: usize) -> bool {
        inside(&self.synced, a, b).iter().map(|(x, y)| y - x).sum::<usize>() == b - a
    }

    /// The blocks of the set written last before `now - quiet` (ms) leave it,
    /// with their copies; only synced ones (a joining or pulling block waits
    /// for its pull). The bytes that left.
    fn expire(&mut self, now: u64, quiet: u64) -> usize {
        let old: Vec<(usize, usize)> = self.last.iter().filter(|(_, (_, at))| now.saturating_sub(*at) >= quiet).map(|(&a, &(b, _))| (a, b)).collect();
        let mut gone = 0;
        for (a, b) in old {
            self.last.remove(&a);
            if !self.synced_whole(a, b) {
                continue;
            }
            remove(&mut self.synced, a, b);
            self.shadows.remove(&a);
            self.bytes -= b - a;
            gone += b - a;
        }
        gone
    }

    /// The parts of `[a, b)` in none of the set's ranges, in order.
    fn not_held(&self, a: usize, b: usize) -> Vec<(usize, usize)> {
        let mut parts = outside(&self.synced, a, b);
        parts = parts.into_iter().flat_map(|(x, y)| outside(&self.joining, x, y)).collect();
        for &(p, q) in &self.pulling {
            parts = parts
                .into_iter()
                .flat_map(|(x, y)| {
                    if q <= x || p >= y {
                        vec![(x, y)]
                    } else {
                        [(x, p.max(x)), (q.min(y), y)].into_iter().filter(|(s, e)| s < e).collect()
                    }
                })
                .collect();
        }
        parts
    }

    /// The title's CPU wrote `blocks` (title address, end): those that meet
    /// `gpu` (what shaders were ever declared to write) join, as far as
    /// `most` bytes of set go: `synced` at once, else joining (for a pull).
    fn join(&mut self, gpu: &BTreeMap<usize, usize>, blocks: &[(usize, usize)], most: usize, synced: bool) -> Joined {
        let mut joined = Joined::default();
        for &(a, b) in blocks {
            if !meets(gpu, a, b) {
                continue;
            }
            let new = self.not_held(a, b);
            let n: usize = new.iter().map(|(x, y)| y - x).sum();
            if n == 0 {
                continue;
            }
            if self.bytes + n > most {
                joined.refused += n as u64;
                continue;
            }
            for (x, y) in new {
                insert(if synced { &mut self.synced } else { &mut self.joining }, x, y);
                joined.ranges.push((x, y));
            }
            self.bytes += n;
            joined.blocks += 1;
            joined.bytes += n as u64;
        }
        joined
    }

    /// The parts of `ranges` (title address, end) inside the set, any state.
    fn clip(&self, ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for &(a, b) in ranges {
            out.extend(inside(&self.synced, a, b));
            out.extend(inside(&self.joining, a, b));
            out.extend(self.pulling.iter().map(|&(p, q)| (p.max(a), q.min(b))).filter(|(x, y)| x < y));
        }
        out
    }

    /// Up to `most` bytes of `joining`, in address order, moved to
    /// `pulling` (a range split where the bytes end); the moved ranges.
    fn take_joining(&mut self, most: usize) -> Vec<(usize, usize)> {
        let mut left = most;
        while left > 0 {
            let Some((&a, &b)) = self.joining.iter().next() else {
                break;
            };
            self.joining.remove(&a);
            let end = b.min(a + left);
            if end < b {
                self.joining.insert(end, b);
            }
            self.pulling.push((a, end));
            left -= end - a;
        }
        self.pulling.clone()
    }

    /// The pull landed: what it took is synced.
    fn pulled(&mut self) {
        for (a, b) in std::mem::take(&mut self.pulling) {
            insert(&mut self.synced, a, b);
        }
    }

    /// The pull did not go out: what it took is joining again.
    fn unpulled(&mut self) {
        for (a, b) in std::mem::take(&mut self.pulling) {
            insert(&mut self.joining, a, b);
        }
    }
}

/// The parts of `[at, end)` the ranges of `set` cover, in order.
fn inside(set: &BTreeMap<usize, usize>, at: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> =
        set.range(..end).rev().take_while(|&(_, &e)| e > at).map(|(&a, &b)| (a.max(at), b.min(end))).collect();
    out.reverse();
    out
}

/// Takes `[a, b)` out of the ranges of `set` (a range over its edges cut).
fn remove(set: &mut BTreeMap<usize, usize>, a: usize, b: usize) {
    if a >= b {
        return;
    }
    let over: Vec<(usize, usize)> = set.range(..b).rev().take_while(|&(_, &e)| e > a).map(|(&x, &y)| (x, y)).collect();
    for (x, y) in over {
        set.remove(&x);
        if x < a {
            set.insert(x, a);
        }
        if y > b {
            set.insert(b, y);
        }
    }
}

/// The dwords that differ between `old` and `new` (the shorter's length),
/// as runs of dword indices (from, to). Compared 64 dwords at a time first:
/// most of a block written is the same as before.
fn diff_runs(old: &[u32], new: &[u32]) -> Vec<(usize, usize)> {
    const CHUNK: usize = 64;
    let n = old.len().min(new.len());
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    while at < n {
        let end = (at + CHUNK).min(n);
        if old[at..end] != new[at..end] {
            for i in at..end {
                if old[i] != new[i] {
                    match out.last_mut() {
                        Some(last) if last.1 == i => last.1 = i + 1,
                        _ => out.push((i, i + 1)),
                    }
                }
            }
        }
        at = end;
    }
    out
}

/// The most bytes between two runs of changed dwords that a send carries
/// too, so that one copy takes both ([`coalesce`]).
const DIFF_GAP: usize = 256;

/// Byte ranges `runs` (sorted, apart) joined where the gap between two is at
/// most `gap` bytes and no shader was declared to write in it (`gpu`): there
/// title memory is the mirror's, and sending it again changes nothing.
fn coalesce(runs: &[(usize, usize)], gap: usize, gpu: &BTreeMap<usize, usize>) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(runs.len());
    for &(a, b) in runs {
        match out.last_mut() {
            Some(last) if a - last.1 <= gap && !meets(gpu, last.1, a) => last.1 = b,
            _ => out.push((a, b)),
        }
    }
    out
}

/// `VICTORY_POOL_WORDS=1` (off by default): the changed dwords the coherent
/// set's compare finds ([`Mode::Diff`]) go into the mirror as pairs of offset
/// and value, stored by one dispatch per window of the submission, instead of
/// a copy command and 256 bytes of upload memory for each run. A frame of a
/// busy place had 14,500 such runs of 15 bytes (0.2 MB in all), and sending
/// to the mirrors took 8.3 ms of the submitting thread (RTX 5070 Ti,
/// i7-14700KF, 2026-12-02).
fn words_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_POOL_WORDS").is_some_and(|v| v == "1"))
}

/// A run of changed dwords of at most this many goes as words.
const WORDS_RUN: usize = 64;

/// The words to store at the next submission (title address, value), as the
/// compare read them: taken with the ranges to send, in the same submission
/// as the sweep that found them.
static WORDS: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());

/// The dwords of `runs` (of `cur`, the block at `a`) as words, but the long
/// runs, which are given back as byte ranges ([`words_on`]).
fn split_words(a: usize, cur: &[u32], runs: &[(usize, usize)], words: &mut Vec<(usize, u32)>) -> Vec<(usize, usize)> {
    let mut long = Vec::new();
    for &(x, y) in runs {
        if y - x > WORDS_RUN {
            long.push((a + x * 4, a + y * 4));
        } else {
            words.extend((x..y).map(|i| (a + i * 4, cur[i])));
        }
    }
    long
}

/// Words of one window of the mirror: its buffer, its address, pairs of byte
/// offset and value, and the title address of the first word in each 64 KiB
/// block of theirs.
pub(crate) struct Words {
    pub(crate) window: ID3D12Resource,
    pub(crate) gpu: u64,
    pub(crate) pairs: Vec<[u32; 2]>,
    pub(crate) blocks: Vec<usize>,
}

/// `words` in order of address, the last of those for the same one (the
/// dispatch has no order of its own). A sweep's words are so already.
fn last_of_each(mut words: Vec<(usize, u32)>) -> Vec<(usize, u32)> {
    if words.windows(2).any(|w| w[0].0 >= w[1].0) {
        words.reverse();
        words.sort_by_key(|w| w.0);
        words.dedup_by_key(|w| w.0);
    }
    words
}

/// The words to store, taken: those in tiles with memory (the others' tiles
/// are sent whole when they get it, as [`mark`] has it), by window.
pub(crate) fn take_words() -> Vec<Words> {
    let taken = last_of_each(std::mem::take(&mut *WORDS.lock().unwrap_or_else(|e| e.into_inner())));
    let Some(made) = POOL.get().and_then(Option::as_ref).filter(|_| !taken.is_empty()) else {
        return Vec::new();
    };
    let mut out: Vec<(usize, Words)> = Vec::new();
    let (mut tile, mut there, mut at_window, mut block) = (usize::MAX, false, 0, usize::MAX);
    for (at, value) in taken {
        let Some(from) = at.checked_sub(made.at).filter(|from| from + 4 <= made.len) else {
            continue;
        };
        if from / TILE != tile {
            tile = from / TILE;
            there = made.is_committed(tile);
            let number = from / WINDOW;
            at_window = match out.iter().position(|(n, _)| *n == number) {
                Some(i) => i,
                None => match made.window_of(at).filter(|_| there) {
                    Some((window, _)) => {
                        out.push((number, Words { window: window.buffer.clone(), gpu: window.gpu, pairs: Vec::new(), blocks: Vec::new() }));
                        out.len() - 1
                    }
                    None => {
                        there = false;
                        0
                    }
                },
            };
        }
        if !there {
            continue;
        }
        let words = &mut out[at_window].1;
        if at / (64 << 10) != block {
            block = at / (64 << 10);
            words.blocks.push(at);
        }
        words.pairs.push([(from % WINDOW) as u32, value]);
    }
    out.into_iter().map(|(_, words)| words).filter(|words| !words.pairs.is_empty()).collect()
}

/// Words a submission could not store: to be sent as ranges at the next.
pub(crate) fn words_again(words: &[Words]) {
    let Some(made) = POOL.get().and_then(Option::as_ref) else {
        return;
    };
    refused(Refused::NoUpload);
    for w in words {
        let Some(number) = (0..made.windows.len()).find(|&i| made.windows[i].get().and_then(Option::as_ref).is_some_and(|x| x.gpu == w.gpu)) else {
            continue;
        };
        for &[offset, _] in &w.pairs {
            mark(made, made.at + number * WINDOW + offset as usize, 4);
        }
    }
}

/// Title memory `[a, b)` of the pool read now, a dword each (as the sends
/// read it: pages the arena does not show read as zeros).
fn read_title(a: usize, b: usize) -> Box<[u32]> {
    let mut words = vec![0u32; (b - a) / 4].into_boxed_slice();
    read_title_into(a, &mut words);
    words
}

/// [`read_title`] from `a` on, into `words`.
fn read_title_into(a: usize, words: &mut [u32]) {
    crate::host::copy_mapped(words.as_mut_ptr().cast(), a as *const u8, std::mem::size_of_val(words), false);
}

/// The most blocks' copies kept for the next compares ([`Coherent::spare`]).
const SPARE_MOST: usize = 64;

/// The title's CPU wrote `[at, end)` of the pool: the parts to send, and of
/// their bytes those [`GPU_WRITTEN`] would have left out (the bytes the set
/// brings). In synced ranges around what flights in the air write
/// (`in_air`); elsewhere around all shaders were ever declared to write
/// (`gpu`), as without the set.
fn cpu_sends(gpu: &BTreeMap<usize, usize>, in_air: &BTreeMap<usize, usize>, synced: &BTreeMap<usize, usize>, at: usize, end: usize) -> (Vec<(usize, usize)>, usize) {
    let mut out = Vec::new();
    for (a, b) in outside(synced, at, end) {
        out.extend(outside(gpu, a, b));
    }
    let mut brought = 0;
    for (a, b) in inside(synced, at, end) {
        for (x, y) in outside(in_air, a, b) {
            brought += (y - x) - outside(gpu, x, y).iter().map(|(s, e)| e - s).sum::<usize>();
            out.push((x, y));
        }
    }
    out.sort_unstable();
    (out, brought)
}

/// [`mark_cpu`] with the coherent set (`co`, its lock held): the title's
/// CPU wrote `[at, at + len)` of the pool.
///
/// With [`Mode::Diff`] the set's blocks are sent by the sweep's compare
/// ([`coherent_sweep`]): here they are left to it (sent around [`GPU_WRITTEN`]
/// as outside the set; the write watch finds the block written too).
fn mark_cpu_in(co: &Coherent, made: &Made, at: usize, len: usize) {
    let mode = coherent_mode();
    let none = BTreeMap::new();
    let synced = if mode == Mode::Diff { &none } else { &co.synced };
    let air = if mode == Mode::Back { &IN_AIR } else { &DECLARED_AIR }.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = GPU_WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    let (send, brought) = cpu_sends(&gpu, &air, synced, at, at + len);
    // A synced range is never sent where a flight in the air writes it.
    debug_assert!(send.iter().all(|&(a, b)| !meets(&air, a, b) || !meets(synced, a, b)));
    drop((gpu, air));
    COH[COH_BROUGHT].fetch_add(brought as u64, Relaxed);
    let in_set: usize = send.iter().flat_map(|&(a, b)| inside(synced, a, b)).map(|(a, b)| b - a).sum();
    COH[COH_SENT].fetch_add(in_set as u64, Relaxed);
    for (from, to) in send {
        mark(made, from, to - from);
    }
}

/// The coherent set's tallies since the last line: blocks joined, their
/// bytes, bytes refused past the cap, bytes of CPU writes sent that would
/// have been left out (H2), bytes of declared shader writes copied back in
/// the set, bytes pulled, bytes the pulls put into title memory, pulls.
static COH: [AtomicU64; 19] = [const { AtomicU64::new(0) }; 19];
const COH_JOINS: usize = 0;
const COH_JOINED: usize = 1;
const COH_REFUSED: usize = 2;
const COH_BROUGHT: usize = 3;
const COH_BACK: usize = 4;
const COH_PULLED: usize = 5;
const COH_MERGED: usize = 6;
const COH_PULLS: usize = 7;

/// Joins with flights in the air that were declared to write over the range
/// (planned without its copy-back: their writes there do not land); the
/// microseconds [`join_wait`] waited, and its waits that gave up; the
/// microseconds landing took (pull and copy-back, before the title's fence).
const COH_AIR_JOINS: usize = 8;
const COH_WAIT_US: usize = 9;
const COH_WAIT_GAVE_UP: usize = 10;
const COH_LAND_US: usize = 11;

/// Bytes of the title's CPU writes in the set marked to be sent (whole
/// blocks around flights in the air, or [`Mode::Diff`]'s changed dwords and
/// the gaps carried with them); the microseconds the compares took, the
/// bytes they read out of title memory, the ranges they sent; bytes of
/// blocks that left the set quiet ([`quiet_ms`]); blocks that joined on a
/// conflict seen ([`narrow_on`]).
const COH_SENT: usize = 12;
const COH_DIFF_US: usize = 13;
const COH_DIFF_READ: usize = 14;
const COH_DIFF_RUNS: usize = 15;
const COH_EXPIRED: usize = 16;
const COH_CONFLICTS: usize = 17;
/// Changed dwords sent as words ([`words_on`]).
const COH_WORDS: usize = 18;

/// `VICTORY_POOL_COHERENT_PULL=1` (off by default): a range that joins is
/// pulled out of the mirror and merged into title memory before it is synced
/// ([`land_pull`]). Off, it is synced at once, in the sweep that joined it:
/// the bytes the title's CPU just wrote there are sent in that submission
/// and none is ever left out, but what shaders wrote there before (never
/// landed: title memory is older) is sent over in the mirror once. On,
/// shaders' earlier bytes are kept, and the CPU's writes there in the
/// submissions until the pull lands are left out once.
fn pull_mode() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_POOL_COHERENT_PULL").is_some_and(|v| v == "1"))
}

/// `VICTORY_POOL_COHERENT_JOIN_WAIT=1` (off by default): a sweep whose
/// blocks would join over ranges flights in the air were declared to write
/// waits (at most 250 ms) until those flights have landed, before it joins
/// and sends. It does not land their writes there (they were planned
/// without the copy-back): it only orders the join after them.
fn join_wait_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_POOL_COHERENT_JOIN_WAIT").is_some_and(|v| v == "1"))
}

/// Whether a submission's send may be made beside its steps
/// (`crate::host`'s `mirror_beside`): over the pool alone (the arena's
/// notices come from refreshes too), and with nothing in it that waits for a
/// flight to land ([`join_wait_on`]: the thread that lands it might be the
/// one that took the job).
pub(crate) fn send_goes_beside() -> bool {
    pool_on() && !on() && !join_wait_on()
}

/// The pool ranges each submission not yet landed declares shaders write
/// (all of them, not only the set's), by number: recorded by
/// `arena_uploads::pool_back`, dropped at landing ([`land_backs`]).
static DECLARED: Mutex<Vec<(u64, BTreeMap<usize, usize>)>> = Mutex::new(Vec::new());

/// [`DECLARED`]'s ranges merged: what flights in the air were declared to
/// write, the set's sends left out around them without the copy-back
/// ([`Mode::SendOnly`], [`Mode::Diff`]'s joins), as [`IN_AIR`] with it.
static DECLARED_AIR: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

/// [`DECLARED_AIR`] made again from `declared`.
fn rebuild_declared_air(declared: &[(u64, BTreeMap<usize, usize>)]) {
    let mut set = BTreeMap::new();
    for (_, ranges) in declared {
        for (&a, &b) in ranges {
            insert(&mut set, a, b);
        }
    }
    *DECLARED_AIR.lock().unwrap_or_else(|e| e.into_inner()) = set;
}

/// The highest submission landed, and its condition ([`join_wait`]).
static LANDED: Mutex<u64> = Mutex::new(0);
static LANDED_CV: std::sync::Condvar = std::sync::Condvar::new();

/// Submission `number` declares shaders write `ranges` (title address, end)
/// over the pool ([`DECLARED`]).
pub(crate) fn coherent_declared(number: u64, ranges: &[(usize, usize)]) {
    if !coherent_on() || ranges.is_empty() {
        return;
    }
    let mut set = BTreeMap::new();
    for &(a, b) in ranges {
        insert(&mut set, a, b);
    }
    let mut d = DECLARED.lock().unwrap_or_else(|e| e.into_inner());
    // (Without the relay nothing lands them: the oldest go.)
    if d.len() >= 64 {
        d.remove(0);
    }
    d.push((number, set));
    if coherent_mode() != Mode::Back {
        rebuild_declared_air(&d);
    }
}

/// The newest submission in the air declared to write over `[a, b)`, if any.
fn in_air_over(declared: &[(u64, BTreeMap<usize, usize>)], a: usize, b: usize) -> Option<u64> {
    declared.iter().filter(|(_, set)| meets(set, a, b)).map(|(n, _)| *n).max()
}

/// The flights up to `upto` landed: [`DECLARED`] forgets them, and a
/// [`join_wait`] waiting for them goes on.
fn coherent_landed(upto: u64) {
    {
        let mut d = DECLARED.lock().unwrap_or_else(|e| e.into_inner());
        d.retain(|(n, _)| *n > upto);
        if coherent_mode() != Mode::Back {
            rebuild_declared_air(&d);
        }
    }
    let mut landed = LANDED.lock().unwrap_or_else(|e| e.into_inner());
    *landed = (*landed).max(upto);
    LANDED_CV.notify_all();
}

/// Waits (no lock of ours held, at most 250 ms) until submission `number`
/// has landed.
fn join_wait(number: u64) {
    let started = std::time::Instant::now();
    let landed = LANDED.lock().unwrap_or_else(|e| e.into_inner());
    let (_landed, timeout) = LANDED_CV
        .wait_timeout_while(landed, std::time::Duration::from_millis(250), |l| *l < number)
        .unwrap_or_else(|e| e.into_inner());
    if timeout.timed_out() {
        COH[COH_WAIT_GAVE_UP].fetch_add(1, Relaxed);
    }
    COH[COH_WAIT_US].fetch_add(started.elapsed().as_micros() as u64, Relaxed);
}

/// [`sweep_pool`] found the title's CPU wrote `blocks`: those over what
/// shaders were declared to write join the set, and then every block's
/// bytes are marked to be sent, all under one hold of the set's lock (so no
/// send sees the set between a join and its filter). Joined synced at once
/// (in that same submission, around [`IN_AIR`]), or joining with
/// [`pull_mode`].
fn coherent_sweep(made: &Made, blocks: &[(usize, usize)]) {
    if join_wait_on() {
        // What would join, and the newest flight in the air over it.
        let newest = {
            let co = COHERENT.lock().unwrap_or_else(|e| e.into_inner());
            let gpu = GPU_WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
            let joining: Vec<(usize, usize)> = blocks.iter().copied().filter(|&(a, b)| meets(&gpu, a, b) && !co.not_held(a, b).is_empty()).collect();
            drop((gpu, co));
            let declared = DECLARED.lock().unwrap_or_else(|e| e.into_inner());
            joining.iter().filter_map(|&(a, b)| in_air_over(&declared, a, b)).max()
        };
        if let Some(number) = newest {
            join_wait(number);
        }
    }
    let mode = coherent_mode();
    let (narrow, quiet, now) = (narrow_on(), quiet_ms(), coherent_ms());
    let mut co = COHERENT.lock().unwrap_or_else(|e| e.into_inner());
    let started = std::time::Instant::now();
    let mut read = 0usize;
    // Blocks sent here (by their compare), not by `mark_cpu_in`, with the
    // byte runs to send; and joins sent whole ([`Mode::Diff`]).
    let mut diffed: Vec<(usize, Vec<(usize, usize)>)> = Vec::new();
    let mut whole: Vec<(usize, usize)> = Vec::new();
    // [`words_on`]: the changed dwords to store.
    let mut words: Vec<(usize, u32)> = Vec::new();
    // [`narrow_on`]: the blocks seen in conflict, their copy now and runs.
    let mut fresh: BTreeMap<usize, (Box<[u32]>, Vec<(usize, usize)>)> = BTreeMap::new();
    let mut joinable: Vec<(usize, usize)> = Vec::with_capacity(blocks.len());
    for &(a, b) in blocks {
        if co.synced_whole(a, b) {
            if quiet > 0 {
                co.last.insert(a, (b, now));
            }
            if mode == Mode::Diff {
                let mut cur = co.spare.pop().filter(|s| s.len() * 4 == b - a).unwrap_or_else(|| vec![0; (b - a) / 4].into_boxed_slice());
                read_title_into(a, &mut cur);
                read += cur.len() * 4;
                match co.shadows.get_mut(&a) {
                    Some(old) => {
                        let runs = diff_runs(old, &cur);
                        let runs = if words_on() {
                            split_words(a, &cur, &runs, &mut words)
                        } else {
                            runs.into_iter().map(|(x, y)| (a + x * 4, a + y * 4)).collect()
                        };
                        std::mem::swap(old, &mut cur);
                        diffed.push((a, runs));
                        if co.spare.len() < SPARE_MOST {
                            co.spare.push(cur);
                        }
                    }
                    // (None: not met; kept from now on, sent as outside the set.)
                    None => {
                        co.shadows.insert(a, cur);
                    }
                }
            }
            continue;
        }
        if !narrow {
            joinable.push((a, b));
            continue;
        }
        // Narrow: only a block over shader writes no state of the set holds,
        // and only once its CPU writes are seen to change such a dword.
        if co.not_held(a, b).is_empty() || !meets(&GPU_WRITTEN.lock().unwrap_or_else(|e| e.into_inner()), a, b) {
            continue;
        }
        let mut cur = co.spare.pop().filter(|s| s.len() * 4 == b - a).unwrap_or_else(|| vec![0; (b - a) / 4].into_boxed_slice());
        read_title_into(a, &mut cur);
        read += cur.len() * 4;
        match co.candidates.remove(&a) {
            Some(old) => {
                co.candidate_bytes -= old.len() * 4;
                let runs: Vec<(usize, usize)> = diff_runs(&old, &cur).into_iter().map(|(x, y)| (a + x * 4, a + y * 4)).collect();
                if co.spare.len() < SPARE_MOST {
                    co.spare.push(old);
                }
                let conflict = {
                    let gpu = GPU_WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
                    runs.iter().any(|&(x, y)| meets(&gpu, x, y))
                };
                if conflict {
                    COH[COH_CONFLICTS].fetch_add(1, Relaxed);
                    joinable.push((a, b));
                    fresh.insert(a, (cur, runs));
                } else {
                    co.candidate_bytes += cur.len() * 4;
                    co.candidates.insert(a, cur);
                }
            }
            None => {
                if co.candidate_bytes + cur.len() * 4 <= coherent_most() {
                    co.candidate_bytes += cur.len() * 4;
                    co.candidates.insert(a, cur);
                }
            }
        }
    }
    let gpu = GPU_WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    // (Pulls only with the copy-back: they land through it.)
    let joined = co.join(&gpu, &joinable, coherent_most(), mode != Mode::Back || !pull_mode());
    drop(gpu);
    if !joined.ranges.is_empty() {
        let declared = DECLARED.lock().unwrap_or_else(|e| e.into_inner());
        let air = joined.ranges.iter().filter(|&&(a, b)| in_air_over(&declared, a, b).is_some()).count();
        COH[COH_AIR_JOINS].fetch_add(air as u64, Relaxed);
    }
    for &(x, y) in &joined.ranges {
        if quiet > 0 {
            co.last.insert(x, (y, now));
        }
        if mode != Mode::Diff {
            continue;
        }
        match fresh.remove(&x) {
            // Seen in conflict: the dwords changed since its candidate's copy.
            Some((cur, runs)) => {
                co.shadows.insert(x, cur);
                diffed.push((x, runs));
            }
            // A plain join: sent whole once (around flights in the air), as
            // the set's joins always were, and compared from now on.
            None => {
                let cur = read_title(x, y);
                read += cur.len() * 4;
                co.shadows.insert(x, cur);
                whole.push((x, y));
            }
        }
    }
    // Seen in conflict but refused past the cap: candidates again.
    for (x, (cur, _)) in fresh {
        if co.candidate_bytes + cur.len() * 4 <= coherent_most() {
            co.candidate_bytes += cur.len() * 4;
            co.candidates.insert(x, cur);
        }
    }
    let sent_here: std::collections::BTreeSet<usize> = diffed.iter().map(|d| d.0).chain(whole.iter().map(|w| w.0)).collect();
    if !diffed.is_empty() || !whole.is_empty() {
        let (mut sent, mut brought, mut count) = (0usize, 0usize, 0usize);
        let mut send: Vec<(usize, usize)> = Vec::new();
        {
            let gpu = GPU_WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
            for (_, runs) in &diffed {
                brought += runs.iter().flat_map(|&(a, b)| inside(&gpu, a, b)).map(|(a, b)| b - a).sum::<usize>();
                send.extend(coalesce(runs, DIFF_GAP, &gpu));
            }
            let air = DECLARED_AIR.lock().unwrap_or_else(|e| e.into_inner());
            for &(x, y) in &whole {
                for (a, b) in outside(&air, x, y) {
                    brought += inside(&gpu, a, b).iter().map(|(s, e)| e - s).sum::<usize>();
                    send.push((a, b));
                }
            }
        }
        for (a, b) in send {
            sent += b - a;
            count += 1;
            mark(made, a, b - a);
        }
        COH[COH_SENT].fetch_add(sent as u64, Relaxed);
        COH[COH_BROUGHT].fetch_add(brought as u64, Relaxed);
        COH[COH_DIFF_RUNS].fetch_add(count as u64, Relaxed);
    }
    if !words.is_empty() {
        COH[COH_SENT].fetch_add(words.len() as u64 * 4, Relaxed);
        COH[COH_WORDS].fetch_add(words.len() as u64, Relaxed);
        let mut to_store = WORDS.lock().unwrap_or_else(|e| e.into_inner());
        if to_store.is_empty() {
            *to_store = words;
        } else {
            to_store.extend(words);
        }
    }
    for &(from, to) in blocks {
        if !sent_here.contains(&from) {
            mark_cpu_in(&co, made, from, to - from);
        }
    }
    if quiet > 0 && now.saturating_sub(co.expired_at) >= 1000 {
        co.expired_at = now;
        let gone = co.expire(now, quiet);
        COH[COH_EXPIRED].fetch_add(gone as u64, Relaxed);
    }
    if read > 0 {
        COH[COH_DIFF_READ].fetch_add(read as u64, Relaxed);
        COH[COH_DIFF_US].fetch_add(started.elapsed().as_micros() as u64, Relaxed);
    }
    COH[COH_JOINS].fetch_add(joined.blocks, Relaxed);
    COH[COH_JOINED].fetch_add(joined.bytes, Relaxed);
    COH[COH_REFUSED].fetch_add(joined.refused, Relaxed);
    if joined.refused > 0 && !co.full_said {
        co.full_said = true;
        tracing::warn!(
            mb = co.bytes >> 20,
            most_mb = coherent_most() >> 20,
            "pool coherent set: full (VICTORY_POOL_COHERENT_MAX_MB); no more ranges join, the title's CPU writes over shader writes elsewhere are left out as before. \
             Near the whole pool it costs what VICTORY_POOL_BACK=1 does"
        );
    }
}

/// The part of the submission's declared shader writes `ranges` (title
/// address, end) that lies in the coherent set: copied back and landed.
pub(crate) fn coherent_clip(ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    let clipped = COHERENT.lock().unwrap_or_else(|e| e.into_inner()).clip(&ranges);
    COH[COH_BACK].fetch_add(clipped.iter().map(|(a, b)| (b - a) as u64).sum(), Relaxed);
    clipped
}

/// The bytes a pull takes at most (its buffer's size).
pub(crate) const PULL_BYTES: usize = 16 << 20;

/// A pull ([`pull_due`]): the mirror's bytes of joining ranges to copy out
/// after a submission's lists (title address, bytes, window, offset in it),
/// and title memory over them as it was when it was recorded.
pub(crate) struct PullPlan {
    pub(crate) parts: Vec<(usize, usize, ID3D12Resource, u64)>,
    before: Vec<u8>,
}

/// The pull in the air: its submission, the mapping it is copied into, its
/// parts (title address, bytes, offset there) and title memory before.
struct Pull {
    number: u64,
    data: usize,
    items: Vec<(usize, usize, usize)>,
    before: Vec<u8>,
}

static PULL: Mutex<Option<Pull>> = Mutex::new(None);

/// Whether joining ranges are to be pulled at this submission (none in the
/// air): then up to [`PULL_BYTES`] of them, in tiles with memory and cut at
/// the windows, with title memory over them read now. Ranges with no memory
/// under them have nothing in the mirror: synced at once.
pub(crate) fn pull_due() -> Option<PullPlan> {
    if !coherent_on() {
        return None;
    }
    let made = POOL.get().and_then(Option::as_ref)?;
    if PULL.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
        return None;
    }
    let mut co = COHERENT.lock().unwrap_or_else(|e| e.into_inner());
    if co.joining.is_empty() || !co.pulling.is_empty() {
        return None;
    }
    let taken = co.take_joining(PULL_BYTES);
    let mut parts = Vec::new();
    for (a, b) in taken {
        let (mut at, b) = (a.max(made.at), b.min(made.at + made.len));
        while at < b {
            let stop = b.min(made.at + ((at - made.at) / WINDOW + 1) * WINDOW);
            for (x, y) in committed_cut(made.at, at, stop, &made.committed) {
                if let Some((window, offset)) = made.window_of(x) {
                    parts.push((x, y - x, window.buffer.clone(), offset));
                }
            }
            at = stop;
        }
    }
    if parts.is_empty() {
        co.pulled();
        return None;
    }
    drop(co);
    let total: usize = parts.iter().map(|p| p.1).sum();
    let mut before = vec![0u8; total];
    let safe = crate::safecopy::on();
    let mut off = 0;
    for &(title, len, _, _) in &parts {
        let dst = before[off..off + len].as_mut_ptr();
        if safe {
            // SAFETY: title memory through the guarded copy into our buffer.
            // (Not read: zeros, and the merge leaves those dwords alone
            // unless they read as zero later too.)
            let _ = unsafe { crate::safecopy::copy(dst, title as *const u8, len) };
        } else {
            // SAFETY: title memory committed under the mirror's tiles (a
            // copy over the mirror holds it); our buffer, `len` bytes.
            unsafe { std::ptr::copy_nonoverlapping(title as *const u8, dst, len) };
        }
        off += len;
    }
    Some(PullPlan { parts, before })
}

/// The pull was recorded for submission `number`, copied into `data`.
pub(crate) fn pull_sent(number: u64, data: usize, plan: PullPlan) {
    let mut at = 0usize;
    let items = plan
        .parts
        .iter()
        .map(|&(title, len, _, _)| {
            at += len;
            (title, len, at - len)
        })
        .collect();
    COH[COH_PULLED].fetch_add(at as u64, Relaxed);
    COH[COH_PULLS].fetch_add(1, Relaxed);
    *PULL.lock().unwrap_or_else(|e| e.into_inner()) = Some(Pull { number, data, items, before: plan.before });
}

/// No pull went out after all: its ranges wait for the next.
pub(crate) fn pull_dropped() {
    COHERENT.lock().unwrap_or_else(|e| e.into_inner()).unpulled();
}

/// The dwords to put into title memory: where title memory (`now`) is
/// what it was when the pull was recorded (`before`) and the mirror's
/// (`mirror`) differs, as runs of dword indices (from, to).
fn merge_runs(before: &[u32], now: &[u32], mirror: &[u32]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, ((b, n), m)) in before.iter().zip(now).zip(mirror).enumerate() {
        if b == n && m != n {
            match out.last_mut() {
                Some(last) if last.1 == i => last.1 = i + 1,
                _ => out.push((i, i + 1)),
            }
        }
    }
    out
}

/// The flights up to `upto` have run: the pull among them, if any, merged
/// into title memory where shaders were declared to write ([`merge_runs`]);
/// its ranges are synced, and sent once whole.
fn land_pull(upto: u64) {
    let pull = {
        let mut p = PULL.lock().unwrap_or_else(|e| e.into_inner());
        if p.as_ref().is_none_or(|p| p.number > upto) {
            return;
        }
        p.take()
    };
    let Some(pull) = pull else {
        return;
    };
    let safe = crate::safecopy::on();
    // Of each part, what shaders were declared to write: only there can the
    // mirror be newer than title memory.
    let parts: Vec<(usize, usize, usize)> = {
        let gpu = GPU_WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
        pull.items
            .iter()
            .flat_map(|&(title, len, off)| {
                // (Whole dwords: the pool's ranges are on 4 KiB.)
                inside(&gpu, title, title + len).into_iter().map(move |(a, b)| (a & !3, (b + 3) & !3, off + (a & !3) - title))
            })
            .collect()
    };
    let mut put = 0u64;
    let mut pages: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
    let mut now: Vec<u32> = Vec::new();
    for (a, b, off) in parts {
        let words = (b - a) / 4;
        now.clear();
        now.resize(words, 0);
        let read = if safe {
            // SAFETY: title memory through the guarded copy into our buffer.
            unsafe { crate::safecopy::copy(now.as_mut_ptr().cast(), a as *const u8, words * 4) }
        } else {
            // SAFETY: title memory committed under the mirror's tiles; ours.
            unsafe { std::ptr::copy_nonoverlapping(a as *const u8, now.as_mut_ptr().cast(), words * 4) };
            true
        };
        if !read {
            continue;
        }
        // SAFETY: the pull's buffer, landed (the flight ran) and ours; the
        // part lies in it (its items' offsets and bytes).
        let mirror = unsafe { std::slice::from_raw_parts((pull.data + off) as *const u32, words) };
        let before: Vec<u32> = pull.before[off..off + words * 4].chunks_exact(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect();
        for (from, to) in merge_runs(&before, &now, mirror) {
            let (src, dst, n) = ((pull.data + off + from * 4) as *const u8, (a + from * 4) as *mut u8, (to - from) * 4);
            let done = if safe {
                // SAFETY: from our buffer into title memory through the
                // guarded copy.
                unsafe { crate::safecopy::copy(dst, src, n) }
            } else {
                // SAFETY: as above; title memory committed.
                unsafe { std::ptr::copy_nonoverlapping(src, dst, n) };
                true
            };
            if done {
                put += n as u64;
                pages.extend((a + from * 4) / 4096..=(a + to * 4 - 1) / 4096);
            }
        }
    }
    COH[COH_MERGED].fetch_add(put, Relaxed);
    tell_landed(pages);
    let ranges = {
        let mut co = COHERENT.lock().unwrap_or_else(|e| e.into_inner());
        let ranges = co.pulling.clone();
        co.pulled();
        ranges
    };
    // Synced now: sent whole once (around what is in the air), so that the
    // title's writes left out while it was joining reach the mirror.
    if let Some(made) = POOL.get().and_then(Option::as_ref) {
        for (a, b) in ranges {
            mark_cpu(made, a, b - a);
        }
    }
}

/// The coherent set's line ([`line`]).
fn coherent_line(frames: f64) {
    if !coherent_on() {
        return;
    }
    let per = |n: u64| n as f64 / frames;
    let [joins, joined, refused, brought, back, pulled, merged, pulls, air_joins, wait_us, gave_up, land_us, sent, diff_us, diff_read, diff_runs, expired, conflicts, words] =
        std::array::from_fn(|i| COH[i].swap(0, Relaxed));
    let co = COHERENT.lock().unwrap_or_else(|e| e.into_inner());
    let mb = |set: &BTreeMap<usize, usize>| set.iter().map(|(a, b)| b - a).sum::<usize>() as f64 / f64::from(1 << 20);
    let (synced, joining, pulling) = (mb(&co.synced), mb(&co.joining), co.pulling.iter().map(|(a, b)| b - a).sum::<usize>() as f64 / f64::from(1 << 20));
    let ranges = co.synced.len() + co.joining.len() + co.pulling.len();
    let shadow_mb = co.shadows.values().map(|s| s.len() * 4).sum::<usize>() as f64 / f64::from(1 << 20);
    let candidate_mb = co.candidate_bytes as f64 / f64::from(1 << 20);
    drop(co);
    let mode = match coherent_mode() {
        Mode::Back => "copy-back (VICTORY_POOL_COHERENT_BACK=1)",
        Mode::SendOnly => "send only (VICTORY_POOL_COHERENT_BACK=0)",
        Mode::Diff => "changed dwords (VICTORY_POOL_COHERENT_DIFF=1)",
    };
    tracing::info!(
        "pool coherent set (VICTORY_POOL_COHERENT): mode {mode}, narrow {}, quiet {} s; {:.1} MB in {ranges} ranges ({synced:.1} synced, {joining:.1} joining, {pulling:.1} pulling; at most {} MB);          {shadow_mb:.1} MB of copies of its blocks and {candidate_mb:.1} MB of candidates' in the PC's memory;          a frame: {:.2} blocks joined ({:.3} MB, {:.2} on a conflict seen), {:.3} MB refused past the cap, {:.3} MB left quiet;          {:.3} MB of the title's CPU writes in it sent ({:.3} MB of them over declared shader writes, left out before; {:.1} ranges sent by compare, {:.1} words stored (VICTORY_POOL_WORDS)), {:.2} ms comparing ({:.2} MB read);          {:.2} MB of declared shader writes copied back in it, {:.2} ms landing (pull and copy-back, before the title's fence); {:.2} pulls ({:.3} MB), {:.4} MB put into title memory by them;          since the last line: {air_joins} joins over ranges flights in the air were declared to write (their writes there do not land), {:.1} ms waited for them, {gave_up} waits gave up (VICTORY_POOL_COHERENT_JOIN_WAIT)",
        narrow_on(),
        quiet_ms() / 1000,
        synced + joining + pulling,
        coherent_most() >> 20,
        per(joins),
        per(joined) / 1e6,
        per(conflicts),
        per(refused) / 1e6,
        per(expired) / 1e6,
        per(sent) / 1e6,
        per(brought) / 1e6,
        per(diff_runs),
        per(words),
        per(diff_us) / 1e3,
        per(diff_read) / 1e6,
        per(back) / 1e6,
        per(land_us) / 1e3,
        per(pulls),
        per(pulled) / 1e6,
        per(merged) / 1e6,
        wait_us as f64 / 1e3,
    );
}

/// `VICTORY_POOL_VERIFY=1` (off by default): every 2 s a slice of the pool's
/// mirror (128 MiB of its tiles with memory, the next slice each time) is
/// copied by the card after a submission's lists into memory the CPU reads,
/// and once that flight has landed compared with title memory, a 4 KiB page
/// at a time: the pages that differ, whether shaders were declared to write
/// them, and which side moved since the last look at the page (the title's
/// bytes, the mirror's, or both), logged.
pub(crate) fn verify_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    pool_on() && *ON.get_or_init(|| std::env::var_os("VICTORY_POOL_VERIFY").is_some_and(|v| v == "1"))
}

/// The bytes a look copies.
pub(crate) const VERIFY_BYTES: usize = 128 << 20;

struct Verify {
    number: u64,
    data: usize,
    /// Title address, bytes, offset in the buffer.
    runs: Vec<(usize, usize, usize)>,
}

// SAFETY: `data` is the mapping of a buffer kept alive by the caller.
unsafe impl Send for Verify {}

static VERIFY: Mutex<(Option<Verify>, usize, Option<std::time::Instant>)> = Mutex::new((None, 0, None));

/// The pages' hashes at the last look: title, mirror.
static VERIFY_SEEN: Mutex<BTreeMap<usize, (u64, u64)>> = Mutex::new(BTreeMap::new());

/// Whether a look is due now (none in the air, 2 s since the last): then
/// the slice to copy, cut at windows' edges: title address, bytes, window,
/// offset in it.
pub(crate) fn verify_due() -> Option<Vec<(usize, usize, ID3D12Resource, u64)>> {
    if !verify_on() {
        return None;
    }
    let made = POOL.get().and_then(Option::as_ref)?;
    let mut v = VERIFY.lock().unwrap_or_else(|e| e.into_inner());
    if v.0.is_some() || v.2.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(2)) {
        return None;
    }
    let tiles = made.len.div_ceil(TILE);
    let all = made.committed_runs(0, tiles);
    if all.is_empty() {
        return None;
    }
    // From the cursor (a tile number) on, wrapping once.
    let cursor = v.1 % tiles;
    let mut order: Vec<(usize, usize)> = all.iter().filter(|r| r.1 > cursor).map(|&(a, b)| (a.max(cursor), b)).collect();
    order.extend(all.iter().filter(|r| r.0 < cursor).map(|&(a, b)| (a, b.min(cursor))));
    let mut left = VERIFY_BYTES / TILE;
    let mut out = Vec::new();
    let mut next = cursor;
    for (a, b) in order {
        if left == 0 {
            break;
        }
        let b = b.min(a + left);
        left -= b - a;
        next = b;
        let (mut at, end) = (made.at + a * TILE, (made.at + b * TILE).min(made.at + made.len));
        while at < end {
            let stop = end.min(made.at + ((at - made.at) / WINDOW + 1) * WINDOW);
            if let Some((window, offset)) = made.window_of(at) {
                out.push((at, stop - at, window.buffer.clone(), offset));
            }
            at = stop;
        }
    }
    v.1 = next;
    v.2 = Some(std::time::Instant::now());
    Some(out)
}

/// The look's copies were recorded for submission `number` into `data`.
pub(crate) fn verify_sent(number: u64, data: usize, runs: Vec<(usize, usize, usize)>) {
    VERIFY.lock().unwrap_or_else(|e| e.into_inner()).0 = Some(Verify { number, data, runs });
}

/// No look went out after all.
pub(crate) fn verify_dropped() {
    VERIFY.lock().unwrap_or_else(|e| e.into_inner()).2 = None;
}

fn hash_page(p: *const u8) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for i in 0..512 {
        // SAFETY: the caller's page, 4 KiB.
        let w = unsafe { (p as *const u64).add(i).read_unaligned() };
        h = (h ^ w).wrapping_mul(0x0100_0000_01b3).rotate_left(17);
    }
    h
}

/// Submission `upto` has landed: the look of it, if any, compared.
fn verify_land(upto: u64) {
    let taken = {
        let mut v = VERIFY.lock().unwrap_or_else(|e| e.into_inner());
        if v.0.as_ref().is_none_or(|l| l.number > upto) {
            return;
        }
        v.0.take()
    };
    let Some(look) = taken else {
        return;
    };
    const PAGE: usize = 4096;
    let started = std::time::Instant::now();
    let safe = crate::safecopy::on();
    let mut title_page = vec![0u8; PAGE];
    let (mut pages, mut differ, mut dwords, mut declared) = (0usize, 0usize, 0usize, 0usize);
    // Of the pages that differ now and were looked at before: the title's
    // moved only, the mirror's only, both, neither.
    let mut moved = [0usize; 4];
    let mut worst: Vec<(usize, usize)> = Vec::new();
    let gpu = GPU_WRITTEN.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut seen = VERIFY_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let base = POOL.get().and_then(Option::as_ref).map_or(0, |m| m.at);
    for &(title, len, off) in &look.runs {
        for p in 0..len / PAGE {
            let at = title + p * PAGE;
            let mirror = (look.data + off + p * PAGE) as *const u8;
            let ok = if safe {
                // SAFETY: title memory through the guarded copy.
                unsafe { crate::safecopy::copy(title_page.as_mut_ptr(), at as *const u8, PAGE) }
            } else {
                // SAFETY: title memory committed under the mirror's tiles.
                unsafe { std::ptr::copy_nonoverlapping(at as *const u8, title_page.as_mut_ptr(), PAGE) };
                true
            };
            if !ok {
                continue;
            }
            pages += 1;
            let mut d = 0;
            for i in 0..PAGE / 4 {
                // SAFETY: both pages, 4 KiB.
                let (a, b) = unsafe { ((title_page.as_ptr() as *const u32).add(i).read_unaligned(), (mirror as *const u32).add(i).read_volatile()) };
                d += usize::from(a != b);
            }
            let hashes = (hash_page(title_page.as_ptr()), hash_page(mirror));
            let before = seen.insert(at, hashes);
            if d == 0 {
                continue;
            }
            differ += 1;
            dwords += d;
            if meets(&gpu, at, at + PAGE) {
                declared += 1;
            }
            if let Some((t, m)) = before {
                moved[match (t != hashes.0, m != hashes.1) {
                    (true, false) => 0,
                    (false, true) => 1,
                    (true, true) => 2,
                    (false, false) => 3,
                }] += 1;
            }
            match worst.last_mut() {
                Some(last) if last.0 + last.1 == at - base => last.1 += PAGE,
                _ => worst.push((at - base, PAGE)),
            }
        }
    }
    drop(seen);
    worst.sort_unstable_by_key(|w| std::cmp::Reverse(w.1));
    worst.truncate(12);
    let worst: Vec<String> = worst
        .iter()
        .map(|(o, l)| format!("{o:#x}+{l:#x}{}", if meets(&gpu, base + o, base + o + l) { " gpu" } else { "" }))
        .collect();
    tracing::info!(
        "pool verify (VICTORY_POOL_VERIFY): {} pages looked at after submission {}, {} differ from title memory ({} dwords), {} of them where shaders \
         were declared to write; of those looked at before: title moved {}, mirror moved {}, both {}, neither {}; {:.1} ms; largest (pool offset+bytes): {}",
        pages,
        look.number,
        differ,
        dwords,
        declared,
        moved[0],
        moved[1],
        moved[2],
        moved[3],
        started.elapsed().as_secs_f64() * 1e3,
        worst.join(" ")
    );
}

/// `[at, at + len)` of the pool is to be sent, but for what shaders were ever
/// declared to write there (the card's: see [`land_backs`]).
fn mark_cpu(made: &Made, at: usize, len: usize) {
    if coherent_on() {
        let co = COHERENT.lock().unwrap_or_else(|e| e.into_inner());
        mark_cpu_in(&co, made, at, len);
        return;
    }
    // (Without the copy-back nothing lands: title memory is older than the
    // mirror wherever shaders were ever declared to write, for good.)
    let gpu = if back_on() { IN_AIR.lock() } else { GPU_WRITTEN.lock() }.unwrap_or_else(|e| e.into_inner());
    let send = outside(&gpu, at, at + len);
    drop(gpu);
    for (from, to) in send {
        mark(made, from, to - from);
    }
}

/// The parts of `[at, end)` no range of `set` covers, in order, as (from,
/// to) ([`mark_cpu`]).
fn outside(set: &BTreeMap<usize, usize>, at: usize, end: usize) -> Vec<(usize, usize)> {
    let mut from = at;
    let over: Vec<(usize, usize)> = set.range(..end).rev().take_while(|&(_, &e)| e > at).map(|(&a, &b)| (a, b)).collect();
    let mut out = Vec::new();
    for (a, b) in over.into_iter().rev() {
        if a > from {
            out.push((from, a));
        }
        from = from.max(b);
    }
    if from < end {
        out.push((from, end));
    }
    out
}

/// The ranges to send, taken (cut at the windows' edges): title address,
/// bytes, the window's buffer and the offset in it.
pub(crate) fn take_dirty() -> Vec<(usize, usize, ID3D12Resource, u64)> {
    if !on() && !pool_on() {
        return Vec::new();
    }
    let taken = std::mem::take(&mut *DIRTY.lock().unwrap_or_else(|e| e.into_inner()));
    let mut out = Vec::with_capacity(taken.len());
    for (mut a, b) in taken {
        let Some(made) = region_of(a) else {
            continue;
        };
        let b = b.min(made.at + made.len);
        while a < b {
            let end = b.min(made.at + ((a - made.at) / WINDOW + 1) * WINDOW);
            match made.window_of(a) {
                // (Not of a tile released since it was marked, whose next
                // reader has it sent whole: `DIRTY`'s notes. None is released
                // between here and the copies: `release` is this thread's.)
                Some((window, offset)) if made.gives_back() => {
                    for (from, to) in committed_cut(made.at, a, end, &made.committed) {
                        out.push((from, to - from, window.buffer.clone(), offset + (from - a) as u64));
                    }
                }
                Some((window, offset)) => out.push((a, end - a, window.buffer.clone(), offset)),
                // (Marked only in committed tiles, whose window is made first.)
                None => tracing::error!(at = format_args!("{a:#x}"), "arena mirror: a range to send in a window without a buffer dropped"),
            }
            a = end;
        }
    }
    out
}

/// Ranges `(at, len)` a submission could not send ([`Refused::NoUpload`]):
/// to be sent at the next.
pub(crate) fn again(ranges: &[(usize, usize)]) {
    refused(Refused::NoUpload);
    let mut dirty = DIRTY.lock().unwrap_or_else(|e| e.into_inner());
    for &(at, len) in ranges {
        insert(&mut dirty, at, at + len);
    }
}

/// A submission sent `ranges` ranges, `bytes` bytes, read in `us`.
pub(crate) fn sent(ranges: u64, bytes: u64, us: u64) {
    COUNTS[SENT].fetch_add(ranges, Relaxed);
    COUNTS[SENT_BYTES].fetch_add(bytes, Relaxed);
    COUNTS[SENT_US].fetch_add(us, Relaxed);
    COUNTS[SUBMISSIONS].fetch_add(1, Relaxed);
}

/// The frame line.
pub(crate) fn line(frames: f64) {
    crate::cardpool::census();
    if !asked() && !pool_on() {
        return;
    }
    let per = |n: u64| n as f64 / frames;
    let [buffers, textures, detiled, sent, bytes, us, submissions, mappings, sweep_us, shader, clobbered, back_read, back_put, back_us, back_lost, tex_gpu, tex_gpu_bytes, swept, send_us, pool_back_us, plan_us, take_us, record_us, parts, made_copy, made_out, skipped, skipped_bytes, guard_pool, guard_else, r0, b0, u0, r1, b1, u1, r2, b2, u2] =
        std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed));
    census_write();
    coherent_line(frames);
    kinds_line();
    if pool_on() {
        tracing::info!("refreshes elsewhere that copied, per frame, by 64 MiB of address:{}", elsewhere_line(frames));
        tracing::info!(
            "pool mirror (VICTORY_POOL_MIRROR): a frame, refreshes of copies that copied (count, MB, ms of all threads): in the pool {:.0} {:.2} {:.2},              the arena {:.0} {:.2} {:.2}, elsewhere {:.0} {:.2} {:.2}; guards put on {:.1} MB in the pool and {:.1} MB elsewhere; {:.0} refreshes ({:.1} MB) of copies over it left out; on the submitting thread {:.2} ms sending, {:.2} ms recording the copy-back ({:.2} planning, {:.2} its buffers, {:.2} recording; {:.0} parts, {:.1} MB copy and {:.1} MB packed buffers made); {:.2} ms looking at the write watch, {:.2} MB found written by the title's CPU; shaders declared to write {:.2} MB in it; \
             {:.2} MB of pages the title's CPU wrote sent over such bytes; landed back: {:.2} MB read out of it twice, {:.3} MB put into title memory, \
             {:.2} ms on the landing thread, {:.1} submissions or blocks dropped unlanded; steps declared {:.1}, noted {:.1};              textures read from title memory over bytes shaders write in the mirror: {:.1} refreshes, {:.2} MB",
            per(r0),
            per(b0) / 1e6,
            per(u0) / 1e3,
            per(r1),
            per(b1) / 1e6,
            per(u1) / 1e3,
            per(r2),
            per(b2) / 1e6,
            per(u2) / 1e3,
            per(guard_pool) / 1e6,
            per(guard_else) / 1e6,
            per(skipped),
            per(skipped_bytes) / 1e6,
            per(send_us) / 1e3,
            per(pool_back_us) / 1e3,
            per(plan_us) / 1e3,
            per(take_us) / 1e3,
            per(record_us) / 1e3,
            per(parts),
            per(made_copy) / 1e6,
            per(made_out) / 1e6,
            per(sweep_us) / 1e3,
            per(swept) / 1e6,
            per(shader) / 1e6,
            per(clobbered) / 1e6,
            per(back_read) / 1e6,
            per(back_put) / 1e6,
            per(back_us) / 1e3,
            per(back_lost),
            per(TRACE[1].swap(0, Relaxed)),
            per(TRACE[0].swap(0, Relaxed)),
            per(tex_gpu),
            per(tex_gpu_bytes) / 1e6,
        );
    }
    let refusals: Vec<String> =
        REFUSED_NAMES.iter().zip(&REFUSALS).filter_map(|(name, n)| Some(n.swap(0, Relaxed)).filter(|&n| n != 0).map(|n| format!("{name} {:.1}", per(n)))).collect();
    let windows = WINDOWS.load(Relaxed);
    let committed_mb = (HEAPS.lock().unwrap_or_else(|e| e.into_inner()).tiles * TILE as u64) as f64 / f64::from(1 << 20);
    tracing::info!(
        "mirror (arena VICTORY_ARENA_MIRROR, pool VICTORY_POOL_MIRROR): {committed_mb:.0} MB of tiles in {windows} reserved windows; a frame: {:.1} ranges sent ({:.2} MB, {:.2} ms reading, \
         {:.1} submissions), {:.1} buffers/views and {:.1} textures made over it, {:.1} textures detiled from it, {:.1} tile mappings; refused a frame: [{}]",
        per(sent),
        per(bytes) / 1e6,
        per(us) / 1e3,
        per(submissions),
        per(buffers),
        per(textures),
        per(detiled),
        per(mappings),
        refusals.join(", "),
    );
    if pages() {
        tracing::info!("mirror{}", super::homes::line(frames));
    } else if let Some(made) = MADE.get().and_then(Option::as_ref) {
        let (mut held, mut bare) = (0, 0);
        for (a, b) in made.committed_runs(0, made.len.div_ceil(TILE)) {
            held += b - a;
            bare += (a..b).filter(|&tile| made.refs.get(tile).is_some_and(|refs| refs.load(Relaxed) == 0)).count();
        }
        let (released, leaving, free, heaps, empty, let_go) = {
            let heaps = HEAPS.lock().unwrap_or_else(|e| e.into_inner());
            let (n, free, empty) = heaps.slabs.counts(ARENA);
            (heaps.released, heaps.leaving.len(), free, n, empty, heaps.let_go)
        };
        tracing::info!(
            "arena mirror's tiles (VICTORY_ARENA_MIRROR_GIVE_BACK {}, VICTORY_ARENA_MIRROR_FRESH {}): {held} with memory, {bare} of them under no placement, \
             {leaving} released and waiting for the card, {free} heap tiles free in {heaps} heaps of {} MiB ({empty} of them empty; {let_go} given back \
             since the start, VICTORY_ARENA_MIRROR_HEAPS_BACK {}); since the start {released} released, {} given memory again; \
             a frame {:.2} MB to be sent for tiles newly given memory",
            u8::from(made.gives_back()),
            u8::from(fresh_on()),
            heap_bytes() >> 20,
            u8::from(heaps_back_on()),
            AGAIN.load(Relaxed),
            per(FRESH_BYTES.swap(0, Relaxed)) / 1e6,
        );
        compaction_line();
    }
    if super::due_diff::on() {
        tracing::info!("mirror{}{}", super::due_diff::line(frames), super::heat::line(frames));
    }
    if stats_on() {
        let [blocks, read, committed, rest] = std::array::from_fn(|i| DUE[i].swap(0, Relaxed));
        tracing::info!(
            "arena cover (VICTORY_ARENA_COVER_STATS=1): a frame, {:.1} due blocks ({:.2} MB) from the title's writes through its other views; \
             of their 4 KiB pages {:.1} in ranges the card reads over the mirror, {:.1} in its tiles outside those, {:.1} elsewhere",
            per(blocks),
            per(blocks) * crate::watch::PAGE as f64 / 1e6,
            per(read),
            per(committed),
            per(rest),
        );
    }
}

/// A mirror of its own on a test's device, for the tests of the moves
/// (`crate::host`'s `arena_uploads`): its windows, heaps and planner.
#[cfg(test)]
pub(crate) struct Rig {
    of: Parts,
    pub(crate) windows: Vec<ID3D12Resource>,
    pub(crate) heaps: Vec<ID3D12Heap>,
}

#[cfg(test)]
impl Rig {
    pub(crate) const HEAP_TILES: usize = 256;
    pub(crate) const WINDOW_TILES: usize = WINDOW_TILES;
    const AT: usize = 0x10_0000_0000;

    /// `heaps` heaps and `windows` windows; heap tile `slot` is mapped, on `queue`,
    /// to tile `lies(slot)`, or free.
    pub(crate) fn new(
        device: &ID3D12Device,
        queue: &ID3D12CommandQueue,
        windows: usize,
        heaps: usize,
        lies: impl Fn(usize) -> Option<usize>,
    ) -> Rig {
        let made: &'static Made = Box::leak(Box::new(region(0, Rig::AT, windows * WINDOW)));
        let heaps: Vec<ID3D12Heap> = (0..heaps)
            .map(|_| {
                let desc = D3D12_HEAP_DESC {
                    SizeInBytes: (Rig::HEAP_TILES * TILE) as u64,
                    Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                    Alignment: 0,
                    Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
                };
                let mut heap: Option<ID3D12Heap> = None;
                // SAFETY: a valid description; the out pointer is ours.
                unsafe { device.CreateHeap(&desc, &mut heap) }.unwrap();
                heap.unwrap()
            })
            .collect();
        let windows: Vec<ID3D12Resource> = made
            .windows
            .iter()
            .map(|window| {
                let mut buffer: Option<ID3D12Resource> = None;
                let desc = crate::cardpool::buffer_desc(WINDOW as u64);
                // SAFETY: as above.
                unsafe { device.CreateReservedResource(&desc, D3D12_RESOURCE_STATE_COMMON, None, &mut buffer) }.unwrap();
                let buffer = buffer.unwrap();
                // SAFETY: a live buffer.
                let gpu = unsafe { buffer.GetGPUVirtualAddress() };
                assert!(window.set(Some(Window { buffer: buffer.clone(), gpu })).is_ok());
                buffer
            })
            .collect();
        let mut slabs = Slabs::new(Rig::HEAP_TILES);
        for heap in &heaps {
            slabs.add(ARENA, heap.clone(), 0);
        }
        let (mut tiles, mut maps) = (0, Vec::new());
        while slabs.take(ARENA, Rig::HEAP_TILES).is_some() {}
        for slot in 0..heaps.len() * Rig::HEAP_TILES {
            let Some(tile) = lies(slot) else {
                slabs.give_back(slot, 0);
                continue;
            };
            made.committed[tile / 64].fetch_or(1 << (tile % 64), SeqCst);
            made.place[tile].store(slot as u32 + 1, Relaxed);
            let heap = heaps[slot / Rig::HEAP_TILES].clone();
            maps.push((tile as u32, 1, heap, (slot % Rig::HEAP_TILES) as u32));
            tiles += 1;
        }
        map_region(device, queue, made, maps, false);
        let heaps_of = Heaps { slabs, tiles, pending: Vec::new(), leaving: BTreeMap::new(), released: 0, let_go: 0, compacted: 0, given: 0 };
        let of = Parts { made, heaps: Box::leak(Box::new(Mutex::new(heaps_of))), plan: Box::leak(Box::new(Mutex::new(compact::Compactor::new()))) };
        Rig { of, windows, heaps }
    }

    /// The move of `tiles` (in order): each, and the heap tile it goes to.
    pub(crate) fn moves(&self, tiles: &[(usize, usize)]) -> Moves {
        let moves: Vec<compact::Move> =
            tiles.iter().map(|&(tile, to)| compact::Move { tile, from: self.place(tile), to }).collect();
        {
            let mut heaps = self.of.heaps.lock().unwrap();
            heaps.tiles += tiles.len() as u64;
            // (Those asked for are taken one by one, so the others are too.)
            while heaps.slabs.take_in(tiles[0].1 / Rig::HEAP_TILES, 1, 0).is_some() {}
        }
        let map = |&(tile, to): &(usize, usize)| (tile as u32, 1, self.heaps[to / Rig::HEAP_TILES].clone(), (to % Rig::HEAP_TILES) as u32);
        let maps = tiles.iter().map(map).collect();
        let pieces = pieces_of(self.of.made, &moves).unwrap();
        Moves { of: self.of, moves, maps, pieces, spent: Default::default(), ms: 0 }
    }

    /// [`moves_due`] here, at `ms` in frame `frame`, with the tiles `sends` sent.
    /// What waits for the queue is left out of the answer, and must be nothing.
    pub(crate) fn due(
        &self,
        (ms, frame): (u64, u64),
        sends: &[usize],
        clear: impl FnOnce() -> bool,
        buffer: impl FnOnce() -> bool,
    ) -> Option<Moves> {
        let taken: Vec<(usize, usize, ID3D12Resource, u64)> =
            sends.iter().map(|&tile| (Rig::AT + tile * TILE, TILE, self.windows[0].clone(), 0)).collect();
        let (moves, pending) = self.of.moves(ms, frame, 0, &taken, clear, buffer)?;
        assert!(pending.is_empty() && moves.maps.len() == moves.moves.len());
        Some(moves)
    }

    /// Where the mirror has `tile` now: the heap tile.
    pub(crate) fn place(&self, tile: usize) -> usize {
        self.of.made.place[tile].load(Relaxed) as usize - 1
    }

    /// Its heaps, their free tiles, the empty heaps, and the tiles it counts.
    pub(crate) fn counts(&self) -> (usize, usize, usize, u64) {
        let heaps = self.of.heaps.lock().unwrap();
        let (held, free, empty) = heaps.slabs.counts(ARENA);
        (held, free, empty, heaps.tiles)
    }

    /// The heaps being emptied.
    pub(crate) fn closed(&self) -> Vec<usize> {
        let heaps = self.of.heaps.lock().unwrap();
        (0..self.heaps.len()).filter(|&n| heaps.slabs.is_closed(n)).collect()
    }

    /// Times a look found a submission not sent, no buffer, and a move undone;
    /// heaps emptied.
    pub(crate) fn said(&self) -> (u64, u64, u64, u64) {
        let plan = self.of.plan.lock().unwrap();
        (plan.looks[compact::Idle::NotSent as usize], plan.looks[compact::Idle::NoBuffer as usize], plan.undone, plan.emptied)
    }
}

#[cfg(test)]
impl Moves {
    /// The tiles, and the heap tile each goes to.
    pub(crate) fn tiles(&self) -> Vec<(usize, usize)> {
        self.moves.iter().map(|m| (m.tile, m.to)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tile is the compaction's to move when it is mapped where the mirror says,
    /// nothing about it waits, and the submission does not send it.
    #[test]
    fn the_compaction_sees_tiles_that_stand_still() {
        use compact::Tiles;
        let made: &'static Made = Box::leak(Box::new(region(0, 0x10_0000_0000, 200 * TILE + 4096)));
        let bit = |bits: &[AtomicU64], tile: usize| bits[tile / 64].fetch_or(1 << (tile % 64), SeqCst);
        for (tile, slot) in [(3, 256), (4, 257), (70, 300), (71, 511), (72, 512), (73, 310), (74, 311), (200, 320)] {
            made.place[tile].store(slot + 1, Relaxed);
            // (73 was released: it has a place and no memory. 74 is not mapped yet.)
            if tile != 73 {
                bit(&made.committed, tile);
            }
            if tile != 74 {
                bit(&made.mapped, tile);
            }
        }
        let look = Look {
            made,
            sends: [(3, 4), (71, 73), (90, 99)].into_iter().collect(),
            pending: [(60, 71)].into_iter().collect(),
        };
        // (70's mapping waits; 72 lies in another heap; 200 is cut by the end.)
        assert_eq!(look.lying_in(256, 256), [(3, 256), (4, 257), (71, 511)]);
        assert!(look.lies_in(72, 512) && !look.lies_in(72, 513) && !look.lies_in(5, 1) && !look.lies_in(9_999, 1));
        assert!(look.busy(3) && !look.busy(4) && !look.busy(70) && look.busy(72));
        // (Those sent, the one that waits, and the one that is cut.)
        let mut held = compact::Tiles::held(&look);
        held.sort_unstable();
        assert_eq!(held, [256, 300, 320, 511, 512]);
        assert_eq!((look.window(WINDOW_TILES - 1), look.window(WINDOW_TILES)), (0, 1));
    }

    /// Committed tiles are told apart by what they were taken for, and
    /// texture tiles by whether shaders write them.
    /// The arena's map: a letter per 64 MiB part by what lies over its tiles.
    #[test]
    fn the_arenas_map_tells_its_parts_apart() {
        let set = |r: &[(usize, usize)]| r.iter().copied().collect::<BTreeMap<_, _>>();
        let n = ARENA_CHUNK_TILES;
        // Part 0 buffers, part 1 textures, part 2 both apart, part 3 both on a tile, part 4 nothing.
        let textures = set(&[(n, n + 2), (2 * n, 2 * n + 1), (3 * n, 3 * n + 1)]);
        let buffers = set(&[(0, 3), (2 * n + 5, 2 * n + 6), (3 * n, 3 * n + 1)]);
        let (map, counts) = arena_map(&textures, &buffers, 5 * n);
        assert_eq!(map, "BTMX.");
        assert_eq!(counts, [3, 4, 1]);
    }

    #[test]
    fn the_pools_tiles_are_counted_by_kind() {
        let set = |r: &[(usize, usize)]| r.iter().copied().collect::<BTreeMap<_, _>>();
        // Tiles 0..10 committed, 20..22 too.
        let runs = [(0, 10), (20, 22)];
        // Textures over 0..6 (5 written by shaders), buffers over 4..8 and 20..21.
        let k = kinds_of(&runs, &set(&[(0, 6)]), &set(&[(4, 8), (20, 21)]), |tile| tile == 1 || tile == 4);
        assert_eq!(k, Kinds { committed: 12, textures: 4, textures_written: 1, buffers: 3, both: 2 });
        assert_eq!(kinds_of(&[], &set(&[(0, 6)]), &set(&[]), |_| true), Kinds::default());
    }


    #[test]
    fn ranges_join_when_they_touch_or_overlap() {
        let mut set = BTreeMap::new();
        insert(&mut set, 100, 200);
        insert(&mut set, 300, 400);
        assert_eq!(set.len(), 2);
        insert(&mut set, 200, 250);
        assert_eq!(set.iter().map(|(&a, &b)| (a, b)).collect::<Vec<_>>(), [(100, 250), (300, 400)]);
        insert(&mut set, 50, 350);
        assert_eq!(set.iter().map(|(&a, &b)| (a, b)).collect::<Vec<_>>(), [(50, 400)]);
        insert(&mut set, 10, 10);
        assert_eq!(set.len(), 1);
        assert!(meets(&set, 399, 500));
        assert!(!meets(&set, 400, 500));
        assert!(!meets(&set, 0, 50));
    }

    #[test]
    fn committed_tiles_come_as_runs() {
        let made_bits: Box<[AtomicU64]> = (0..3).map(|_| AtomicU64::new(0)).collect();
        for tile in [1usize, 2, 3, 63, 64, 65, 130] {
            made_bits[tile / 64].fetch_or(1 << (tile % 64), SeqCst);
        }
        assert_eq!(runs(&made_bits, 0, 192), [(1, 4), (63, 66), (130, 131)]);
        assert_eq!(runs(&made_bits, 2, 64), [(2, 4), (63, 64)]);
        made_bits[1].store(u64::MAX, SeqCst);
        assert_eq!(runs(&made_bits, 0, 192), [(1, 4), (63, 128), (130, 131)]);
        assert_eq!(runs(&made_bits, 64, 100), [(64, 100)]);
    }

    fn list(set: &BTreeMap<usize, usize>) -> Vec<(usize, usize)> {
        set.iter().map(|(&a, &b)| (a, b)).collect()
    }

    /// The placements over a tile are counted, and the moment the last one
    /// let go is the one its age counts from.
    #[test]
    fn placements_over_tiles_are_counted() {
        let words = || -> Vec<AtomicU32> { (0..8).map(|_| AtomicU32::new(0)).collect() };
        let (refs, since) = (words(), words());
        let read = |w: &[AtomicU32]| w.iter().map(|w| w.load(SeqCst)).collect::<Vec<_>>();
        hold_tiles(&refs, 1, 5);
        hold_tiles(&refs, 3, 8);
        assert_eq!(read(&refs), [0, 1, 1, 2, 2, 1, 1, 1]);
        let_go_tiles(&refs, &since, 1, 5, 100);
        assert_eq!(read(&refs), [0, 0, 0, 1, 1, 1, 1, 1], "two are held by the other still");
        assert_eq!(read(&since), [0, 100, 100, 100, 100, 0, 0, 0]);
        let_go_tiles(&refs, &since, 3, 8, 250);
        assert_eq!(read(&refs), [0; 8]);
        assert_eq!(read(&since), [0, 100, 100, 250, 250, 250, 250, 250], "the last one's moment");
    }

    #[test]
    fn ages_count_round_and_never_from_the_future() {
        assert_eq!(age(1000, 400), 600);
        assert_eq!(age(400, 400), 0);
        assert_eq!(age(5, u32::MAX - 4), 10, "over the turn");
        assert_eq!(age(400, 416), 0, "noted after the look began");
    }

    #[test]
    fn the_oldest_tiles_go_down_to_the_floor() {
        let idle = || vec![(30, 7), (90, 2), (60, 4), (90, 1)];
        assert_eq!(to_release(idle(), 3), [1, 2, 4]);
        assert_eq!(to_release(idle(), 100), [1, 2, 4, 7]);
        assert!(to_release(idle(), 0).is_empty());
        assert_eq!(spare_tiles(1000, 1024, false), 0, "no more than the floor: none");
        assert_eq!(spare_tiles(1030, 1024, false), 6);
        assert_eq!(spare_tiles(1000, 1024, true), RELEASE_MOST, "refused as full: below the floor too");
        assert_eq!(spare_tiles(1 << 20, 1024, false), RELEASE_MOST);
    }

    /// A tile's last mapping stands, whichever way round; the rest of a run
    /// one of whose tiles went keeps its place in the heap.
    #[test]
    fn of_a_tiles_mappings_the_last_one_stands() {
        // Nothing goes: all as given out (the homes' several of one tile too).
        let (gone, maps) = standing(&[(10, 4, Some("a"), 0), (3, 1, Some("b"), 9), (3, 1, Some("c"), 5)]);
        assert!(gone.is_empty());
        assert_eq!(maps, [(10, 4, "a", 0), (3, 1, "b", 9), (3, 1, "c", 5)]);
        // Gone, then given memory again: it loses the old and gets the new.
        let (gone, maps) = standing(&[(5, 1, None, 0), (5, 1, Some("new"), 7)]);
        assert_eq!(list(&gone), [(5, 6)]);
        assert_eq!(maps, [(5, 1, "new", 7)]);
        // Given memory, then gone: it ends without.
        let (gone, maps) = standing(&[(4, 3, Some("old"), 20), (5, 1, None, 0)]);
        assert_eq!(list(&gone), [(5, 6)]);
        let mut maps = maps;
        maps.sort_unstable();
        assert_eq!(maps, [(4, 1, "old", 20), (6, 1, "old", 22)]);
        // All three: the old mapping is left out, the new one stands.
        let (gone, maps) = standing(&[(5, 1, Some("old"), 1), (5, 1, None, 0), (5, 1, Some("new"), 2), (6, 1, None, 0)]);
        assert_eq!(list(&gone), [(5, 7)]);
        assert_eq!(maps, [(5, 1, "new", 2)]);
    }

    #[test]
    fn the_heaps_size_is_one_the_list_knows() {
        assert_eq!(heap_size(None), 16 << 20);
        assert_eq!(heap_size(Some(" 64 ")), 64 << 20);
        for v in ["0", "1", "128", "-4", "x", ""] {
            assert_eq!(heap_size(Some(v)), 16 << 20, "{v:?}");
        }
        for v in ["4", "8", "16", "32", "64"] {
            let tiles = heap_size(Some(v)) as usize / TILE;
            assert!(tiles.is_multiple_of(64) && tiles <= crate::arena::slabs::MOST, "{v}");
        }
    }

    #[test]
    fn empty_heaps_go_back_by_how_full_the_card_is() {
        let mib = |n: u64| n << 20;
        // Room (or no budget known): 256 MB stay, and 30 s.
        assert_eq!(empty_rule(0, false, mib(16)), (30_000, 16, 8));
        assert_eq!(empty_rule(89, false, mib(16)), (30_000, 16, 8));
        // Nearly full: 64 MB, and 5 s.
        assert_eq!(empty_rule(90, false, mib(16)), (5_000, 4, 8));
        assert_eq!(empty_rule(131, false, mib(16)), (5_000, 4, 8));
        // Over the guard's line: none, after a second.
        assert_eq!(empty_rule(97, true, mib(16)), (1_000, 0, 8));
        // The same bytes whatever the heap's size, and one heap at the least.
        assert_eq!(empty_rule(50, false, mib(4)), (30_000, 64, 32));
        assert_eq!(empty_rule(95, false, mib(64)), (5_000, 1, 2));
        assert_eq!(empty_rule(95, false, mib(256)), (5_000, 1, 1));
        assert_eq!(empty_rule(95, true, mib(256)), (1_000, 0, 1));
    }

    /// A range with a tile that had memory once may be on a slot: it is never
    /// refused.
    #[test]
    fn the_guard_refuses_only_ranges_new_to_the_mirror() {
        let place: Vec<AtomicU32> = (0..32).map(|_| AtomicU32::new(0)).collect();
        // 8 tiles missing, 2 free, 20,000 in heaps, the floor far below.
        let full = (8, 2, 20_000, 16_384);
        assert!(guard_refuses(&place, 8, 16, full), "never placed");
        assert!(!guard_refuses(&place, 8, 16, (8, 8, 20_000, 16_384)), "the free tiles do");
        assert!(!guard_refuses(&place, 8, 16, (8, 2, 10_000, 16_384)), "under the floor");
        // One tile was placed before (the last, the first), by whomever.
        for tile in [15, 8] {
            place[tile].store(77, Relaxed);
            assert!(!guard_refuses(&place, 8, 16, full), "tile {tile}");
            place[tile].store(0, Relaxed);
        }
        // Its neighbours' tiles are not its.
        place[7].store(5, Relaxed);
        place[16].store(5, Relaxed);
        assert!(guard_refuses(&place, 8, 16, full));
        // All of them in `leaving`: released, and `place` still says where.
        place[8..16].iter().for_each(|p| p.store(9, Relaxed));
        assert!(!guard_refuses(&place, 8, 16, (0, 0, 20_000, 16_384)));
        assert!(!guard_refuses(&place, 8, 16, full));
        // Without the give-back there is no `place`, and a range placed before misses no tile.
        assert!(!guard_refuses(&[], 8, 16, (0, 0, 20_000, 16_384)));
        assert!(guard_refuses(&[], 8, 16, full));
    }

    /// A tile taken back while its readers ran, and released again, is given
    /// back by the end of the second release, not by the first one's.
    #[test]
    fn a_tile_taken_back_is_not_given_back_by_the_release_before() {
        let mut leaving = BTreeMap::new();
        leaving.insert(7u32, (40u32, 1u64));
        assert_eq!(left(&mut leaving, 8, 1), None);
        leaving.remove(&7); // taken back
        assert_eq!(left(&mut leaving, 7, 1), None);
        leaving.insert(7, (40, 2)); // released again
        assert_eq!(left(&mut leaving, 7, 1), None, "its readers may still run");
        assert_eq!(left(&mut leaving, 7, 2), Some(40));
        assert!(leaving.is_empty());
    }

    #[test]
    fn a_range_over_several_swallows_them_all() {
        let mut set = BTreeMap::new();
        for (a, b) in [(10, 20), (30, 40), (50, 60), (100, 110)] {
            insert(&mut set, a, b);
        }
        insert(&mut set, 15, 55);
        assert_eq!(set.iter().map(|(&a, &b)| (a, b)).collect::<Vec<_>>(), [(10, 60), (100, 110)]);
        // inside one already: nothing changes
        insert(&mut set, 20, 30);
        assert_eq!(set.iter().map(|(&a, &b)| (a, b)).collect::<Vec<_>>(), [(10, 60), (100, 110)]);
        assert!(!meets(&BTreeMap::new(), 0, usize::MAX));
        assert!(meets(&set, 59, 60) && !meets(&set, 60, 100) && meets(&set, 0, 11));
    }

    /// The pool's mirror at `POOL` (not on 1 GiB, so the windows are counted
    /// from the pool's start), the Series X profile's size.
    const POOL: usize = 0x1_2340_0000;
    const LEN: usize = 2199 << 20;

    #[test]
    fn the_pool_mirrors_size_is_read_in_mib() {
        assert_eq!(pool_bytes("1277"), Some(1277 << 20));
        assert_eq!(pool_bytes(" 2199 "), Some(2199 << 20));
        for v in ["0", "", "-1", "1.5", "on"] {
            assert_eq!(pool_bytes(v), None, "{v:?}");
        }
    }

    #[test]
    fn the_copy_back_is_on_unless_switched_off_with_0() {
        use std::ffi::OsStr;
        assert!(back_on_by(None));
        assert!(!back_on_by(Some(OsStr::new("0"))));
        for v in ["1", "", "00", " 0", "off"] {
            assert!(back_on_by(Some(OsStr::new(v))), "{v:?}");
        }
    }

    #[test]
    fn a_refresh_is_left_out_only_whole_in_the_pool() {
        assert!(lies_in(POOL, LEN, POOL, LEN));
        assert!(lies_in(POOL + 4096, 4096, POOL, LEN));
        assert!(lies_in(POOL + LEN - 1, 1, POOL, LEN));
        assert!(!lies_in(POOL + LEN - 1, 2, POOL, LEN), "past the end");
        assert!(!lies_in(POOL - 1, 2, POOL, LEN), "before the start");
        assert!(!lies_in(POOL + LEN, 1, POOL, LEN));
    }

    #[test]
    fn guarded_bytes_are_split_between_the_pool_and_elsewhere() {
        let pool = Some((POOL, LEN));
        assert_eq!(pool_share(POOL, POOL + 0x1_0000, None), 0, "no pool: all elsewhere");
        assert_eq!(pool_share(POOL, POOL + 0x1_0000, pool), 0x1_0000);
        assert_eq!(pool_share(POOL - 0x1_0000, POOL + 0x1_0000, pool), 0x1_0000, "over its start");
        assert_eq!(pool_share(POOL + LEN - 0x1_0000, POOL + LEN + 0x2_0000, pool), 0x1_0000, "over its end");
        assert_eq!(pool_share(POOL - 0x1_0000, POOL + LEN + 0x1_0000, pool), LEN, "over all of it");
        assert_eq!(pool_share(POOL - 0x2_0000, POOL - 0x1_0000, pool), 0, "before");
        assert_eq!(pool_share(POOL + LEN, POOL + LEN + 0x1_0000, pool), 0, "behind");
    }

    #[test]
    fn shader_writes_are_widened_to_blocks_of_the_pool_and_cut_to_it() {
        let b = BACK_BLOCK;
        assert_eq!(widened(POOL, LEN, POOL + 1, POOL + 2), Some((POOL, POOL + b)));
        assert_eq!(widened(POOL, LEN, POOL + b, POOL + 2 * b), Some((POOL + b, POOL + 2 * b)));
        assert_eq!(widened(POOL, LEN, POOL + b - 1, POOL + b + 1), Some((POOL, POOL + 2 * b)));
        assert_eq!(widened(POOL, LEN, POOL - 100, POOL + 10), Some((POOL, POOL + b)), "cut at the start");
        assert_eq!(widened(POOL, LEN, POOL + LEN - 10, POOL + LEN + 1000), Some((POOL + LEN - b, POOL + LEN)), "cut at the end");
        // a pool whose size is not on blocks: never past its end
        assert_eq!(widened(POOL, 1000, POOL + 900, POOL + 950), Some((POOL + 768, POOL + 1000)));
        assert_eq!(widened(POOL, LEN, POOL - 10, POOL), None);
        assert_eq!(widened(POOL, LEN, POOL + LEN, POOL + LEN + 5), None);
        assert_eq!(widened(POOL, LEN, POOL + 5, POOL + 5), None, "empty");
    }

    #[test]
    fn shader_writes_are_joined_into_a_lists_ranges() {
        let b = BACK_BLOCK;
        let list = |set: &BTreeMap<usize, usize>| set.iter().map(|(&a, &b)| (a, b)).collect::<Vec<_>>();
        let mut set = BTreeMap::new();
        join_in(&mut set, POOL, LEN, POOL + 10, POOL + 4 * b);
        assert_eq!(list(&set), [(POOL, POOL + 4 * b)]);
        // inside one already
        join_in(&mut set, POOL, LEN, POOL + b + 3, POOL + 2 * b);
        assert_eq!(list(&set), [(POOL, POOL + 4 * b)]);
        // touching once widened: joined
        join_in(&mut set, POOL, LEN, POOL + 4 * b + 10, POOL + 4 * b + 20);
        assert_eq!(list(&set), [(POOL, POOL + 5 * b)]);
        // apart
        join_in(&mut set, POOL, LEN, POOL + 100 * b, POOL + 100 * b + 1);
        assert_eq!(list(&set), [(POOL, POOL + 5 * b), (POOL + 100 * b, POOL + 101 * b)]);
        // outside the pool: nothing
        join_in(&mut set, POOL, LEN, POOL - 4 * b, POOL);
        join_in(&mut set, POOL, LEN, POOL + LEN, POOL + LEN + b);
        assert_eq!(set.len(), 2);
    }

    #[test]
    fn the_copy_backs_ranges_are_merged_and_cut_at_the_windows() {
        let b = BACK_BLOCK;
        // unsorted; overlapping, touching once widened, apart, and outside
        let pieces = back_pieces(
            POOL,
            LEN,
            vec![(POOL + 300, POOL + 400), (POOL + 10, POOL + 20), (POOL + 10 * b, POOL + 11 * b), (POOL - 100, POOL - 10), (POOL + 15, POOL + 30)],
        );
        assert_eq!(pieces, [(POOL, POOL + 2 * b), (POOL + 10 * b, POOL + 11 * b)]);
        // across a window's edge (counted from the pool's start): two pieces
        let edge = POOL + WINDOW;
        assert_eq!(back_pieces(POOL, LEN, vec![(edge - b, edge + b)]), [(edge - b, edge), (edge, edge + b)]);
        // all of it: a piece a window, the last to the pool's end
        assert_eq!(
            back_pieces(POOL, LEN, vec![(0, usize::MAX)]),
            [(POOL, POOL + WINDOW), (POOL + WINDOW, POOL + 2 * WINDOW), (POOL + 2 * WINDOW, POOL + LEN)]
        );
        assert!(back_pieces(POOL, LEN, Vec::new()).is_empty());
    }

    #[test]
    fn what_flights_in_the_air_write_is_their_ranges_merged() {
        let back = |items: Vec<(usize, usize, usize)>| Back { number: 1, _keep: Box::new(()), data: 0, cap: 0, items };
        assert!(in_air_of(&[]).is_empty());
        let backs = [back(vec![(100, 50, 0), (300, 100, 50)]), back(vec![(140, 40, 0)]), back(Vec::new())];
        assert_eq!(in_air_of(&backs).into_iter().collect::<Vec<_>>(), [(100, 180), (300, 400)]);
    }

    #[test]
    fn the_titles_writes_are_sent_around_what_shaders_write() {
        let mut set = BTreeMap::new();
        insert(&mut set, 100, 200);
        insert(&mut set, 300, 400);
        assert_eq!(outside(&set, 0, 500), [(0, 100), (200, 300), (400, 500)]);
        assert_eq!(outside(&set, 150, 350), [(200, 300)]);
        assert_eq!(outside(&set, 100, 200), []);
        assert_eq!(outside(&set, 120, 180), [], "inside one");
        assert_eq!(outside(&set, 50, 100), [(50, 100)], "ending where one begins");
        assert_eq!(outside(&set, 400, 450), [(400, 450)], "beginning where one ends");
        assert_eq!(outside(&BTreeMap::new(), 5, 10), [(5, 10)]);
    }

    /// The copy-back's pieces are cut by the tiles with memory, not kept or
    /// dropped by their first tile's.
    #[test]
    fn the_copy_backs_pieces_are_cut_by_committed_tiles() {
        let t = TILE;
        let bits: Box<[AtomicU64]> = (0..2).map(|_| AtomicU64::new(0)).collect();
        // tiles 0, 1, 3 and 5 have memory; 2 and 4 none
        for tile in [0usize, 1, 3, 5] {
            bits[tile / 64].fetch_or(1 << (tile % 64), SeqCst);
        }
        assert_eq!(committed_cut(POOL, POOL, POOL + 6 * t, &bits), [(POOL, POOL + 2 * t), (POOL + 3 * t, POOL + 4 * t), (POOL + 5 * t, POOL + 6 * t)]);
        // starting in a tile with none: what follows in tiles with memory stays
        // (it was dropped whole before)
        assert_eq!(committed_cut(POOL, POOL + 2 * t + 256, POOL + 4 * t, &bits), [(POOL + 3 * t, POOL + 4 * t)]);
        // starting in one with memory: the tiles with none after it go (they
        // were read before)
        assert_eq!(committed_cut(POOL, POOL + t + 512, POOL + 2 * t + 768, &bits), [(POOL + t + 512, POOL + 2 * t)]);
        // inside one tile, both ends kept
        assert_eq!(committed_cut(POOL, POOL + 3 * t + 256, POOL + 3 * t + 1024, &bits), [(POOL + 3 * t + 256, POOL + 3 * t + 1024)]);
        assert!(committed_cut(POOL, POOL + 4 * t, POOL + 5 * t, &bits).is_empty());
        assert!(committed_cut(POOL, POOL + t, POOL + t, &bits).is_empty());
    }

    fn coherent() -> Coherent {
        Coherent::new()
    }

    fn set_of(r: &[(usize, usize)]) -> BTreeMap<usize, usize> {
        let mut set = BTreeMap::new();
        for &(a, b) in r {
            insert(&mut set, a, b);
        }
        set
    }

    fn list_of(set: &BTreeMap<usize, usize>) -> Vec<(usize, usize)> {
        set.iter().map(|(&a, &b)| (a, b)).collect()
    }

    /// A block the title's CPU wrote joins only over what shaders were
    /// declared to write, once, and only up to the cap.
    #[test]
    fn a_written_block_joins_the_set_only_over_shader_writes() {
        const B: usize = 64 << 10;
        let gpu = set_of(&[(POOL + 100, POOL + 2 * B), (POOL + 10 * B, POOL + 11 * B)]);
        let mut co = coherent();
        let blocks = [(POOL, POOL + B), (POOL + B, POOL + 2 * B), (POOL + 5 * B, POOL + 6 * B)];
        let j = co.join(&gpu, &blocks, 256 << 20, true);
        assert_eq!((j.blocks, j.bytes, j.refused), (2, 2 * B as u64, 0));
        assert_eq!(list_of(&co.synced), [(POOL, POOL + 2 * B)], "the block apart from shader writes stays out");
        assert!(co.joining.is_empty());
        assert_eq!(co.bytes, 2 * B);
        // again: nothing new
        assert_eq!(co.join(&gpu, &blocks, 256 << 20, true), Joined::default());
        // past the cap: refused, counted, the set unchanged
        let j = co.join(&gpu, &[(POOL + 10 * B, POOL + 11 * B)], 2 * B + B / 2, true);
        assert_eq!((j.blocks, j.refused), (0, B as u64));
        assert_eq!(co.bytes, 2 * B);
        // for a pull: joining, not synced
        let j = co.join(&gpu, &[(POOL + 10 * B, POOL + 11 * B)], 256 << 20, false);
        assert_eq!(j.ranges, [(POOL + 10 * B, POOL + 11 * B)]);
        assert_eq!(list_of(&co.joining), [(POOL + 10 * B, POOL + 11 * B)]);
        assert_eq!(list_of(&co.synced), [(POOL, POOL + 2 * B)]);
        // a joining (or pulling) range is held: it does not join twice
        assert!(co.not_held(POOL + 10 * B, POOL + 11 * B).is_empty());
        assert_eq!(co.not_held(POOL, POOL + 12 * B), [(POOL + 2 * B, POOL + 10 * B), (POOL + 11 * B, POOL + 12 * B)]);
    }

    /// The copy-back is planned only over the set's part of a submission's
    /// declared writes, whatever the state of the set's ranges.
    #[test]
    fn the_copy_back_is_clipped_to_the_set() {
        let mut co = coherent();
        insert(&mut co.synced, 1000, 2000);
        insert(&mut co.joining, 3000, 4000);
        co.pulling.push((5000, 6000));
        let clipped = co.clip(&[(0, 1500), (1800, 3500), (5500, 9000), (7000, 8000)]);
        assert_eq!(clipped, [(1000, 1500), (1800, 2000), (3000, 3500), (5500, 6000)]);
        assert!(coherent().clip(&[(0, 9000)]).is_empty(), "an empty set copies nothing back");
    }

    /// A pull takes joining ranges up to its bytes; landed they are synced,
    /// dropped they are joining again.
    #[test]
    fn a_pull_takes_joining_ranges_and_syncs_them() {
        let mut co = coherent();
        insert(&mut co.joining, 0, 100);
        insert(&mut co.joining, 200, 400);
        assert_eq!(co.take_joining(150), [(0, 100), (200, 250)]);
        assert_eq!(list_of(&co.joining), [(250, 400)]);
        co.unpulled();
        assert!(co.pulling.is_empty());
        assert_eq!(list_of(&co.joining), [(0, 100), (200, 400)]);
        assert_eq!(co.take_joining(1000), [(0, 100), (200, 400)]);
        co.pulled();
        assert!(co.joining.is_empty() && co.pulling.is_empty());
        assert_eq!(list_of(&co.synced), [(0, 100), (200, 400)]);
    }

    /// The title's CPU writes: around what shaders ever wrote outside the
    /// set, around what flights in the air write inside it; the bytes the
    /// set brings counted.
    #[test]
    fn the_titles_writes_are_filtered_by_flights_in_the_air_only_in_the_set() {
        let gpu = set_of(&[(100, 900)]);
        let in_air = set_of(&[(150, 200), (650, 700)]);
        let synced = set_of(&[(0, 400)]);
        let (send, brought) = cpu_sends(&gpu, &in_air, &synced, 0, 1000);
        // in the set: all but 150..200; outside: all but 400..900
        assert_eq!(send, [(0, 150), (200, 400), (900, 1000)]);
        assert_eq!(brought, (150 - 100) + (400 - 200), "the set's bytes over shader writes");
        // no set: as without it (around all shader writes)
        let (send, brought) = cpu_sends(&gpu, &in_air, &BTreeMap::new(), 0, 1000);
        assert_eq!(send, outside(&gpu, 0, 1000));
        assert_eq!(brought, 0);
        // all synced, nothing in the air: all of it
        assert_eq!(cpu_sends(&gpu, &BTreeMap::new(), &set_of(&[(0, 1000)]), 0, 1000).0, [(0, 1000)]);
    }

    /// Frame-ahead: a synced range is never sent where a flight in the air
    /// writes it, however the ranges fall.
    #[test]
    fn a_synced_range_is_never_sent_under_a_flight_in_the_air() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..500 {
            let mut make = |k: usize| {
                let mut set = BTreeMap::new();
                for _ in 0..k {
                    let a = next(4000);
                    insert(&mut set, a, a + 1 + next(300));
                }
                set
            };
            let (gpu, in_air, synced) = (make(6), make(4), make(5));
            let (at, end) = (next(2000), 2000 + next(2500));
            let (send, _) = cpu_sends(&gpu, &in_air, &synced, at, end);
            for &(a, b) in &send {
                assert!(a < b && a >= at && b <= end);
                assert!(!(meets(&synced, a, b) && meets(&in_air, a, b)), "{a}..{b} synced under a flight in the air");
                assert!(meets(&synced, a, b) || !meets(&gpu, a, b), "{a}..{b} outside the set over shader writes");
            }
        }
    }

    /// The pull's merge: the mirror's dwords where title memory has not
    /// moved since the pull was recorded; the title's later writes stay.
    #[test]
    fn the_pull_merges_the_mirror_where_title_memory_did_not_move() {
        let before = [1, 2, 3, 4, 5, 6];
        let now = [1, 9, 3, 4, 5, 6];
        let mirror = [7, 8, 3, 0, 0, 6];
        // 0: mirror's; 1: the title moved, kept; 2: same; 3, 4: mirror's; 5: same
        assert_eq!(merge_runs(&before, &now, &mirror), [(0, 1), (3, 5)]);
        assert!(merge_runs(&before, &before, &before).is_empty());
    }

    #[test]
    fn joins_see_the_flights_in_the_air_over_them() {
        let declared = vec![(7, set_of(&[(0, 100)])), (8, set_of(&[(50, 60), (500, 600)])), (9, set_of(&[(1000, 1100)]))];
        assert_eq!(in_air_over(&declared, 55, 58), Some(8));
        assert_eq!(in_air_over(&declared, 0, 10), Some(7));
        assert_eq!(in_air_over(&declared, 200, 300), None);
        assert_eq!(in_air_over(&[], 0, usize::MAX), None);
    }

    #[test]
    fn the_coherent_sets_mode_is_read_from_its_switches() {
        assert_eq!(mode_by(None, None), Mode::Back);
        assert_eq!(mode_by(None, Some("1")), Mode::Back);
        assert_eq!(mode_by(None, Some("0")), Mode::SendOnly);
        assert_eq!(mode_by(Some("1"), None), Mode::Diff);
        assert_eq!(mode_by(Some("1"), Some("1")), Mode::Diff, "the compare never copies back");
        assert_eq!(mode_by(Some("0"), Some("0")), Mode::SendOnly);
        assert_eq!(quiet_ms_by(None), 0);
        assert_eq!(quiet_ms_by(Some(" 30 ")), 30_000);
        assert_eq!(quiet_ms_by(Some("soon")), 0);
    }

    #[test]
    fn a_range_is_taken_out_of_a_set_cutting_its_neighbours() {
        let mut set = set_of(&[(0, 100), (200, 300), (400, 500)]);
        remove(&mut set, 50, 250);
        assert_eq!(list_of(&set), [(0, 50), (250, 300), (400, 500)]);
        remove(&mut set, 420, 480);
        assert_eq!(list_of(&set), [(0, 50), (250, 300), (400, 420), (480, 500)]);
        remove(&mut set, 0, 1000);
        assert!(set.is_empty());
        let mut set = set_of(&[(10, 20)]);
        remove(&mut set, 20, 30);
        remove(&mut set, 0, 10);
        assert_eq!(list_of(&set), [(10, 20)], "touching is not meeting");
    }

    /// The compare finds every dword changed, in runs, across its chunks.
    #[test]
    fn the_compare_finds_the_changed_dwords_in_runs() {
        let old: Vec<u32> = (0..300).collect();
        let mut new = old.clone();
        assert!(diff_runs(&old, &new).is_empty());
        for i in [0usize, 1, 2, 63, 64, 65, 200, 299] {
            new[i] ^= 0xffff_ffff;
        }
        assert_eq!(diff_runs(&old, &new), [(0, 3), (63, 66), (200, 201), (299, 300)]);
        // Against a brute force over random changes.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..200 {
            let mut new = old.clone();
            for _ in 0..(seed % 20) {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                new[(seed % 300) as usize] = 7777;
            }
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let runs = diff_runs(&old, &new);
            let mut changed = vec![false; 300];
            for (a, b) in &runs {
                assert!(a < b);
                changed[*a..*b].iter_mut().for_each(|c| *c = true);
            }
            for i in 0..300 {
                assert_eq!(changed[i], old[i] != new[i], "dword {i}");
            }
            assert!(runs.windows(2).all(|w| w[0].1 < w[1].0), "apart and not touching");
        }
    }

    /// Runs join over small gaps only where no shader writes: a send never
    /// carries title memory's old bytes over what shaders wrote.
    #[test]
    fn changed_runs_join_only_over_gaps_shaders_do_not_write() {
        let gpu = set_of(&[(1000, 1100)]);
        let runs = [(0, 4), (100, 104), (500, 508), (990, 996), (1104, 1108), (2000, 2004)];
        assert_eq!(coalesce(&runs, 256, &gpu), [(0, 104), (500, 508), (990, 996), (1104, 1108), (2000, 2004)]);
        assert_eq!(coalesce(&runs, 0, &gpu), runs);
        assert_eq!(coalesce(&runs, 4096, &BTreeMap::new()), [(0, 2004)]);
        assert!(coalesce(&[], 256, &gpu).is_empty());
    }

    /// Short runs of changed dwords become words with the values the compare read, in
    /// order; a run past the limit stays a byte range, and nothing is lost or doubled.
    #[test]
    fn short_runs_become_words_and_long_ones_stay_ranges() {
        let cur: Vec<u32> = (0..256).map(|i| 1000 + i).collect();
        let a = 0x7000_0000;
        let runs = [(0, 1), (4, 6), (10, 10 + WORDS_RUN), (100, 101 + WORDS_RUN), (255, 256)];
        let mut words = vec![(1, 2)];
        let long = split_words(a, &cur, &runs, &mut words);
        assert_eq!(long, [(a + 400, a + 400 + (WORDS_RUN + 1) * 4)]);
        assert_eq!(words[..5], [(1, 2), (a, 1000), (a + 16, 1004), (a + 20, 1005), (a + 40, 1010)]);
        assert_eq!(words.last(), Some(&(a + 1020, 1255)));
        assert_eq!(words.len(), 1 + 1 + 2 + WORDS_RUN + 1);
    }

    /// A word is stored once, with the value that came last, whatever order they came in.
    #[test]
    fn the_last_value_of_a_word_is_stored() {
        assert_eq!(last_of_each(vec![(8, 1), (4, 2), (8, 3), (12, 4), (4, 5)]), [(4, 5), (8, 3), (12, 4)]);
        assert_eq!(last_of_each(vec![(4, 1), (8, 2)]), [(4, 1), (8, 2)]);
        assert_eq!(last_of_each(vec![(4, 1), (4, 2)]), [(4, 2)]);
        assert!(last_of_each(Vec::new()).is_empty());
    }

    /// Quiet blocks leave the set with their copies; written ones and those
    /// not synced (waiting for a pull) stay.
    #[test]
    fn quiet_blocks_leave_the_set() {
        const B: usize = 64 << 10;
        let mut co = coherent();
        for k in 0..3 {
            insert(&mut co.synced, k * B, (k + 1) * B);
            co.shadows.insert(k * B, vec![0u32; B / 4].into_boxed_slice());
        }
        insert(&mut co.joining, 10 * B, 11 * B);
        co.bytes = 4 * B;
        co.last.insert(0, (B, 1000));
        co.last.insert(B, (2 * B, 9000));
        co.last.insert(2 * B, (3 * B, 2000));
        co.last.insert(10 * B, (11 * B, 0));
        assert_eq!(co.expire(10_000, 5000), 2 * B);
        assert_eq!(list_of(&co.synced), [(B, 2 * B)]);
        assert_eq!(co.shadows.keys().copied().collect::<Vec<_>>(), [B]);
        assert_eq!(list_of(&co.joining), [(10 * B, 11 * B)], "a joining block waits for its pull");
        assert_eq!(co.bytes, 2 * B);
        assert_eq!(co.last.keys().copied().collect::<Vec<_>>(), [B]);
        // Gone, it can join again.
        assert_eq!(co.not_held(0, B), [(0, B)]);
    }

    #[test]
    fn the_coherent_sets_cap_is_read_in_mib() {
        assert_eq!(coherent_most_by(None), 256 << 20);
        assert_eq!(coherent_most_by(Some(" 64 ")), 64 << 20);
        assert_eq!(coherent_most_by(Some("lots")), 256 << 20);
    }

    /// The write watch's pages are 64 KiB blocks by number; the pool's sent
    /// marks are kept a 4 KiB page each. A block's mark is its first page in
    /// the pool's (block 1 of the pool is page 16, not 1: they were mixed up
    /// once).
    #[test]
    fn a_written_block_is_its_part_of_the_pool_and_its_first_4_kib_page() {
        const BLOCK: usize = crate::watch::PAGE;
        assert_eq!(BLOCK, 64 << 10);
        let first = POOL / BLOCK;
        assert_eq!(pool_part_of_block(first, POOL, LEN), Some((POOL, POOL + BLOCK, 0)));
        assert_eq!(pool_part_of_block(first + 1, POOL, LEN), Some((POOL + BLOCK, POOL + 2 * BLOCK, 16)));
        let last = (POOL + LEN) / BLOCK - 1;
        assert_eq!(pool_part_of_block(last, POOL, LEN), Some((POOL + LEN - BLOCK, POOL + LEN, (LEN - BLOCK) / 4096)));
        // every page index is inside the pool's marks (one per 4 KiB)
        assert!((LEN - BLOCK) / 4096 < LEN.div_ceil(4096));
        assert_eq!(pool_part_of_block(first - 1, POOL, LEN), None);
        assert_eq!(pool_part_of_block(last + 1, POOL, LEN), None);
        // a pool not on 64 KiB: its first and last blocks are parts
        let (at, len) = (0x4000_3000, 0x2_0000);
        assert_eq!(pool_part_of_block(0x4000, at, len), Some((at, 0x4001_0000, 0)));
        assert_eq!(pool_part_of_block(0x4001, at, len), Some((0x4001_0000, 0x4002_0000, 13)));
        assert_eq!(pool_part_of_block(0x4002, at, len), Some((0x4002_0000, 0x4002_3000, 29)));
        assert_eq!(pool_part_of_block(0x4003, at, len), None);
    }
}
