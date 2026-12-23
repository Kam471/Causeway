//! Which of the host's processors the title runs on.
//!
//! The console is uniform: eight cores of one kind with two hardware
//! threads each, seven of them the title's, which are the fourteen
//! processors its masks count. The title places its threads by those
//! numbers with `SetThreadGroupAffinity`, its only placement call (the five
//! recording threads share 8 to 12). On the console that only keeps groups
//! of threads apart; it says nothing about which of a host's cores are the
//! better ones, and a host has kinds: cores with a larger shared cache, or
//! cores of a faster class.
//!
//! `LARP_CORES` says what is done:
//! - `split` (default on AMD, also `auto`): on multi-CCD AMD hosts the title
//!   keeps its preferred L3 domain and the layer's frame and background
//!   workers run on the other CCD when at least eight fastest-class
//!   processors remain; otherwise the same as `fast`. `LARP_CORES=fast`
//!   restores the old placement.
//! - `fast`: the threads that run the title are bound to the
//!   host's better cores ([`better`]), with the layer's threads that do a
//!   frame's work beside them, and the title's masks are not passed on: the
//!   host's scheduler spreads those threads over those cores. Every other
//!   thread runs on all the processors the process was started with, so
//!   that compiles and writes do not take processors from the title's
//!   threads while the others idle: the layer's pipeline workers, its
//!   writers and watchers, the emulated console units (storage, XMA), and
//!   the host libraries' threads (the host D3D12's, the card driver's, the
//!   host's thread pool). The process itself is not bound: a thread's mask
//!   must lie inside its process's. A new thread starts with its process's
//!   mask, not its creator's (on Windows; Wine's server does the same), so
//!   each thread is bound by itself, before it runs anything of its own:
//!   - the title's main thread first thing (`spawn_main`'s start, [`title_thread`]);
//!   - every thread a title image creates: the title's `CreateThread` is
//!     this module's, which creates it suspended and binds it ([`CreateThread`]);
//!   - the layer's threads that run title code (the task queues' workers,
//!     delayed deliveries and completions, input callbacks, suspend
//!     routines) as each starts ([`title_thread`]);
//!   - the layer's frame threads as each starts (`larp_gpu::on_frame_thread`).
//!
//!   A mask a title image gives a thread with `SetThreadAffinityMask` (the
//!   video library's, for its own threads: one console processor) is not
//!   passed on either ([`SetThreadAffinityMask`]): it would take the thread
//!   off those cores, or put it on one processor of them.
//!
//!   A thread the card driver starts from the host's own side under Proton
//!   is not a Windows thread: it takes its creator's mask (Linux), which is
//!   all of the process's processors unless a bound thread created it. A host
//!   whose cores are all alike to the process binds nothing.
//! - `title`: the process is not bound, and a mask of console processors is
//!   translated: each console processor is one host core, taken in the
//!   host's order, and the thread may run on every hardware thread of the
//!   cores its mask names. (The call as it was put the five recording
//!   threads on two cores and a half on Windows, which numbers a core's two
//!   hardware threads next to each other: the other hardware thread of a
//!   recording thread's core busy for 76 to 84% of its running time, kernel
//!   traces.) A host that cannot give each console processor
//!   a core of its own gets no placement.
//! - `free`: nothing is bound and no mask is passed on.
#![allow(non_snake_case)]
// Title code calls this through its import table, passing pointers the real
// API would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, OnceLock};

use crate::modules::files::host;
use crate::{HleModule, hle_export};

// `LARP_RECORD_SIDE`: the recording side's priority (the extras package).
#[path = "recordside.rs"]
mod recordside;

/// `GROUP_AFFINITY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GroupAffinity {
    mask: usize,
    group: u16,
    reserved: [u16; 3],
}

/// Processors the console gives a title, numbered from 0.
const CONSOLE_PROCESSORS: usize = 14;

/// Why the host has no core for each console processor.
#[derive(Clone, Copy)]
enum NoCores {
    /// The host would not describe its cores.
    NotTold,
    /// Its processors are in more than one group: a thread's mask names
    /// processors of one group only.
    Groups,
    /// It has this many cores of its fastest kind, fewer than the console
    /// has processors.
    Few(usize),
}

/// The host's cores of its fastest kind in the host's order, as the mask of
/// each core's processors: the first [`CONSOLE_PROCESSORS`] of them, one
/// for each console processor.
fn cores() -> &'static Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    static CORES: OnceLock<Result<[u64; CONSOLE_PROCESSORS], NoCores>> = OnceLock::new();
    CORES.get_or_init(|| {
        let cores = host_cores();
        match &cores {
            Ok(cores) => tracing::info!(
                "thread placement: a console processor is a host core; console processors 0 to {} are the host's \
                 processors {}",
                CONSOLE_PROCESSORS - 1,
                cores.iter().map(|&core| listed(core)).collect::<Vec<_>>().join(", ")
            ),
            Err(why) => tracing::info!(
                "thread placement: the host has no core for each of the console's {CONSOLE_PROCESSORS} processors \
                 ({}); the title's placement of its threads is not passed on",
                match why {
                    NoCores::NotTold => "it would not describe its cores".to_owned(),
                    NoCores::Groups => "its processors are in more than one group".to_owned(),
                    NoCores::Few(cores) => format!("it has {cores} cores of its fastest kind"),
                }
            ),
        }
        cores
    })
}

/// `RelationProcessorCore`.
const CORE: u32 = 0;
/// `RelationCache`.
const CACHE: u32 = 2;

/// The host's description of itself by `relation`
/// (`GetLogicalProcessorInformationEx`): of each entry, its bytes.
fn described(relation: u32) -> Option<Vec<Vec<u8>>> {
    let describe = host!("kernel32.dll", "GetLogicalProcessorInformationEx": extern "system" fn(u32, *mut u8, *mut u32) -> i32);
    let mut len = 0u32;
    describe(relation, std::ptr::null_mut(), &mut len);
    // (In 8-byte words: the entries hold 8-byte masks.)
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    if len == 0 || describe(relation, words.as_mut_ptr().cast(), &mut len) == 0 {
        return None;
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).take(len as usize).collect();
    let mut entries = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let size = word(&bytes, at + 4, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return None;
        }
        if word(&bytes, at, 4) as u32 == relation {
            entries.push(bytes[at..at + size].to_vec());
        }
        at += size;
    }
    Some(entries)
}

/// The `n` bytes of `bytes` at `at` as a number.
fn word(bytes: &[u8], at: usize, n: usize) -> u64 {
    bytes[at..at + n].iter().rev().fold(0u64, |v, &b| v << 8 | u64::from(b))
}

/// The host's cores: of each, its efficiency class and its processors.
fn classed_cores() -> Result<Vec<(u8, u64)>, NoCores> {
    /// A `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` of a core with one group:
    /// relationship and size, flags, efficiency class, 20 reserved bytes,
    /// the group count at 30, the group's mask at 32 and its number at 40.
    const ENTRY: usize = 48;
    let mut found = Vec::new();
    for entry in described(CORE).ok_or(NoCores::NotTold)? {
        if entry.len() < ENTRY {
            return Err(NoCores::NotTold);
        }
        if word(&entry, 30, 2) != 1 || word(&entry, 40, 2) != 0 {
            return Err(NoCores::Groups);
        }
        found.push((entry[9], word(&entry, 32, 8)));
    }
    Ok(found)
}

/// The processors under the largest L3 cache(s), restricted to the fastest core class.
///
/// On symmetric multi-CCD CPUs, equally sized L3 domains would otherwise be
/// unioned and disable `fast` placement. Pick the lowest-numbered domain only
/// when it can provide all console processors; otherwise preserve the union.
fn largest_cache_mask(caches: &[(u64, u64)], fast: u64) -> u64 {
    let largest = caches
        .iter()
        .filter(|(_, mask)| *mask & fast != 0)
        .map(|(size, _)| *size)
        .max();
    let Some(largest) = largest else {
        return 0;
    };
    let mut masks: Vec<u64> = caches
        .iter()
        .filter(|(size, mask)| *size == largest && *mask & fast != 0)
        .map(|(_, mask)| *mask & fast)
        .collect();
    masks.sort_unstable();
    masks.dedup();
    masks.sort_unstable_by_key(|mask| mask.trailing_zeros());
    if masks.len() > 1
        && let Some(mask) = masks
            .iter()
            .copied()
            .find(|mask| mask.count_ones() >= CONSOLE_PROCESSORS as u32)
    {
        return mask;
    }
    masks.into_iter().fold(0, |all, mask| all | mask)
}

/// The host's better cores, as a mask of their processors: of its cores of
/// the fastest class, those under the largest third-level cache where cache
/// sizes differ, or one sufficiently large domain when equal-sized L3 caches
/// span multiple CCDs; otherwise all of that class. `None` where the host
/// does not describe its cores or has several processor groups.
fn better() -> Option<(u64, u64)> {
    /// A cache's entry: its level at 8, its size at 12, its processors'
    /// mask at 40 and their group at 48.
    const ENTRY: usize = 56;
    let cores = classed_cores().ok()?;
    let fastest = cores.iter().map(|core| core.0).max()?;
    let fast = cores.iter().filter(|core| core.0 == fastest).fold(0, |all, core| all | core.1);
    // (size, the processors under it) of each third-level cache over them.
    let caches: Vec<(u64, u64)> = described(CACHE)
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry.len() >= ENTRY && entry[8] == 3 && word(entry, 48, 2) == 0)
        .map(|entry| (word(entry, 12, 4), word(entry, 40, 8)))
        .filter(|cache| cache.1 & fast != 0)
        .collect();
    let under = largest_cache_mask(&caches, fast);
    let preferred = if under & fast != 0 { under & fast } else { fast };
    // A second equal-class cache domain is not an efficiency core: the class mask is returned too.
    Some((preferred, fast))
}

/// What `LARP_CORES` asks for (the module's text). `Split` is the default on
/// AMD multi-CCD hosts: title threads keep the preferred L3 domain while
/// layer frame and background workers run on the other CCD when at least
/// eight fastest-class processors remain. `LARP_CORES=fast` restores the old
/// placement. Adapted from Tequila v0.5.x (NEAT/VODKA, GPL-3.0-or-later).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Split,
    Fast,
    Title,
    Free,
}

fn parse_mode(raw: Option<&str>) -> Option<Mode> {
    match raw.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "" | "auto" | "split" => Some(Mode::Split),
        "fast" => Some(Mode::Fast),
        "title" => Some(Mode::Title),
        "free" => Some(Mode::Free),
        _ => None,
    }
}

/// The mode, read when first asked ([`start`]).
fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let raw = std::env::var("LARP_CORES").ok();
        let mode = parse_mode(raw.as_deref()).unwrap_or_else(|| {
            tracing::warn!(?raw, "thread placement: unknown LARP_CORES; fast is used (split, auto, fast, title or free)");
            Mode::Fast
        });
        // Other vendors can have multiple L3 domains without Ryzen CCDs.
        let mode = if mode == Mode::Split && larp_gpu::cpus::cpu_vendor() != larp_gpu::cpus::CpuVendor::Amd {
            Mode::Fast
        } else {
            mode
        };
        if mode == Mode::Free {
            tracing::info!("thread placement: LARP_CORES=free; nothing is bound");
        }
        mode
    })
}

/// Reads the mode and the processors threads are bound to, and has the
/// layer's frame threads bound as they start. Called once, before any title
/// code runs.
pub fn start() {
    let selected = placement();
    if selected.bound.is_some() || selected.layer.is_some() {
        larp_gpu::on_frame_thread(frame_thread);
        #[cfg(feature = "diagnostics")]
        larp_gpu::on_report(report);
    }
    // Decoupled from binding: background workers go to the chosen background
    // processors in every mode, bound title threads or not.
    if background_ecores_mask().is_some() {
        larp_gpu::on_background_thread(bind_background_ecores);
    }
    recordside::start();
}

/// The efficiency cores the process may use, when [`spare_cores`] finds some.
static BACKGROUND_MASK: AtomicU64 = AtomicU64::new(0);

/// The slower-class processors of `allowed` (where there are at least four of
/// them beside at least four of the fast class), else none.
fn spare_cores(allowed: u64, fast: u64) -> u64 {
    let slow = allowed & !fast;
    if slow.count_ones() >= 4 && (allowed & fast).count_ones() >= 4 { slow } else { 0 }
}

/// `LARP_BG_ECORES` (default on, `0`/`off` restores): background decompression
/// and in-world pipeline compile workers run on the efficiency cores. Source
/// recompdev/tequila (v0.1.0, recompdev) via vodka v0.6.3 360e65a (skuza-oss), GPL-3.0. Read once.
fn background_ecores_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_BG_ECORES"))
}

fn background_ecores_mask() -> Option<usize> {
    if !background_ecores_enabled() {
        return None;
    }
    let bg = BACKGROUND_MASK.load(Relaxed);
    (bg.count_ones() >= 4).then_some(bg as usize)
}

/// Binds (`ecores_only = true`) or unbinds (`false`) the current background worker
/// thread onto the efficiency cores, so background decompression and compiles do not
/// preempt the title's threads on the fast cores.
pub(crate) fn bind_background_ecores(ecores_only: bool) {
    let Some(bg_mask) = background_ecores_mask() else { return };
    // Restore the worker's original affinity on bulk loads: its inherited mask
    // may be narrower than the process-wide one.
    thread_local! { static OLD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
    let previous = OLD.get();
    if ecores_only == (previous != 0) {
        return;
    }
    let set = host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize);
    let old = set(current_thread(), if ecores_only { bg_mask } else { previous });
    if old == 0 {
        tracing::debug!("thread placement: background affinity request declined");
        return;
    }
    OLD.set(if ecores_only { old } else { 0 });
    static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ecores_only && !LOGGED.swap(true, Relaxed) {
        tracing::info!(
            ecores = listed(bg_mask as u64),
            count = bg_mask.count_ones(),
            "thread placement: background decompression and in-world pipeline workers offloaded to background processors (LARP_BG_ECORES=1)"
        );
    }
}

#[derive(Clone, Copy, Default)]
struct Placement {
    /// Title mask. Frame threads share it unless a split is active.
    bound: Option<usize>,
    /// Separate frame pool only when the topology allows a hard split.
    layer: Option<usize>,
}

/// Chooses the title and layer masks for a topology and `allowed` mask.
/// Pure, so the split rules are tested without a host.
fn select_placement(cores: &[(u8, u64)], allowed: u64, preferred: u64, fast: u64, mode: Mode) -> Placement {
    // A process may have only the second sibling, or only a different L3 domain.
    let mut title = preferred & allowed;
    if title == 0 {
        title = fast & allowed;
    }
    if title == 0 {
        title = allowed;
    }
    // Only the other fastest-class processors are eligible; a hybrid's
    // E-cores never count toward the split.
    let rest = fast & allowed & !title;
    let split = mode == Mode::Split
        && (title == preferred || title.count_ones() >= CONSOLE_PROCESSORS as u32)
        && rest.count_ones() >= 8
        && cores.iter().all(|&(_, mask)| mask & !fast == 0);
    let frame = if split { rest } else { title };
    let restrict = |mask: u64| (mask != 0 && mask != allowed).then_some(mask as usize);
    let bound = match mode {
        Mode::Split if split => restrict(title),
        Mode::Split | Mode::Fast => {
            restrict(title).filter(|mask| mask.count_ones() as usize >= CONSOLE_PROCESSORS)
        }
        Mode::Title | Mode::Free => None,
    };
    let layer = split.then_some(frame as usize);
    Placement { bound, layer }
}

/// The processors the title's threads and the layer's frame threads are
/// bound to (the module's text), computed once.
fn placement() -> Placement {
    static SELECTED: OnceLock<Placement> = OnceLock::new();
    *SELECTED.get_or_init(|| {
        let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
        let get = host!("kernel32.dll", "GetProcessAffinityMask": extern "system" fn(*mut c_void, *mut usize, *mut usize) -> i32);
        let (mut allowed, mut system) = (0usize, 0usize);
        if get(process, &mut allowed, &mut system) == 0 {
            tracing::warn!("thread placement: the host would not say the process's processors; nothing is bound");
            return Placement::default();
        }
        let Some((better, fast)) = better() else {
            tracing::info!("thread placement: the host does not describe its cores in one group; nothing is bound");
            return Placement::default();
        };
        let cores = classed_cores().unwrap_or_default();
        let selected = select_placement(&cores, allowed as u64, better, fast, mode());
        let background = selected
            .layer
            .map_or_else(|| spare_cores(allowed as u64, fast), |layer| layer as u64);
        BACKGROUND_MASK.store(background, Relaxed);
        if selected.bound.is_none() && selected.layer.is_none() {
            tracing::info!(
                processors = listed(allowed as u64),
                "thread placement: the host's cores are all alike to the process (or too few better processors to bind); nothing is bound"
            );
        } else {
            tracing::info!(
                bound = ?selected.bound.map(|m| listed(m as u64)),
                layer = ?selected.layer.map(|m| listed(m as u64)),
                split = selected.layer.is_some(),
                free = listed(allowed as u64),
                background = ?background_ecores_mask().map(|m| listed(m as u64)),
                "thread placement: selected title, layer and background processors"
            );
        }
        selected
    })
}

fn bound_to() -> Option<usize> {
    placement().bound
}

/// Effective logical processor count available to title threads (the title
/// CCD in a split, else the bound pool or all processors).
pub(crate) fn effective_title_threads() -> usize {
    placement()
        .bound
        .map_or_else(|| std::thread::available_parallelism().map_or(8, |n| n.get()), |mask| mask.count_ones() as usize)
}

/// Whose a bound thread is.
#[derive(Clone, Copy)]
enum Side {
    Title,
    Layer,
}

/// Threads bound so far: the title's, the layer's frame threads; and binds
/// the host refused.
static BOUND_THREADS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Binds `thread` to its side's processors, if any.
fn bind(thread: *mut c_void, side: Side) {
    let selected = placement();
    let mask = match side {
        Side::Title => selected.bound,
        Side::Layer => selected.layer.or(selected.bound),
    };
    let Some(mask) = mask else { return };
    let set = host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize);
    if set(thread, mask) == 0 {
        if BOUND_THREADS[2].fetch_add(1, Relaxed) == 0 {
            tracing::warn!(
                error = %std::io::Error::last_os_error(),
                "thread placement: the host refused to bind a thread; it runs on all of the process's processors"
            );
        }
        return;
    }
    BOUND_THREADS[side as usize].fetch_add(1, Relaxed);
}

fn current_thread() -> *mut c_void {
    host!("kernel32.dll", "GetCurrentThread": extern "system" fn() -> *mut c_void)()
}

/// Binds the calling thread, one that runs title code, where the title's
/// threads run (the module's text), and gives it the console's floating
/// point mode ([`console_float_mode`]). Called first by such a thread.
pub fn title_thread() {
    console_float_mode();
    if recordside::on() {
        // (The first is the title's main thread.)
        recordside::register(current_thread(), recordside::title_thread_class(), 0, false);
    }
    bind(current_thread(), Side::Title);
}

/// MXCSR's flush-to-zero (results) and denormals-are-zero (inputs) bits.
const FTZ_DAZ: u32 = 0x8000 | 0x0040;

/// Whether title threads get [`FTZ_DAZ`]: on unless `LARP_DENORMALS=keep`.
fn flush_denormals() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let keep = std::env::var("LARP_DENORMALS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("keep"));
        tracing::info!(
            flush = !keep,
            "title threads: denormal floats flushed to zero as on the console (LARP_DENORMALS=keep turns it off)"
        );
        !keep
    })
}

/// Sets flush-to-zero and denormals-are-zero on the calling thread, as the
/// console runs title code. A Windows thread starts with both off, and the
/// title's audio (reverb tails, filters and voices fading out) then decays
/// into denormal floats, which the processor handles 10 to 100 times
/// slower: the more tails a session has left decaying, the more CPU the
/// mixer needs, until it misses its 5 ms blocks and the sound crackles
/// (after 20 to 30 minutes of play, the CPU time rising all the while).
pub fn console_float_mode() {
    if !flush_denormals() {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        let mut csr = 0u32;
        // SAFETY: reads and writes this thread's SSE control word; only the
        // two denormal bits change.
        unsafe {
            std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut csr, options(nostack));
            csr |= FTZ_DAZ;
            std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const csr, options(nostack));
        }
    }
}

/// A title thread's start routine and its parameter, for [`title_start`].
struct Start {
    start: extern "system" fn(*mut c_void) -> u32,
    parameter: *mut c_void,
}

/// Where a title image's new thread starts: the console's floating point
/// mode first, then the title's own start routine.
extern "system" fn title_start(start: *mut c_void) -> u32 {
    // SAFETY: made by `CreateThread` below with `Box::into_raw`, for this
    // thread alone.
    let Start { start, parameter } = *unsafe { Box::from_raw(start.cast::<Start>()) };
    console_float_mode();
    start(parameter)
}

/// Whether the calling thread is one of the frame threads `recordside` sorted
/// (the title's main, render, recording, submit and job threads, the layer's
/// frame threads); false where it is not sorted (`LARP_RECORD_SIDE` unset).
pub(crate) fn frame_thread_now() -> bool {
    recordside::frame_thread_now()
}

/// [`title_thread`] for a thread of the layer's that does a frame's work
/// (`larp_gpu::on_frame_thread`).
fn frame_thread() {
    if recordside::on() {
        let class = recordside::frame_thread_class();
        recordside::register(current_thread(), class, 0, false);
    }
    bind(current_thread(), Side::Layer);
}

/// The report's line, when threads were bound since the last one.
#[cfg(feature = "diagnostics")]
fn report() {
    static SAID: Mutex<[u64; 3]> = Mutex::new([0; 3]);
    let now: [u64; 3] = std::array::from_fn(|i| BOUND_THREADS[i].load(Relaxed));
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if *said == now {
        return;
    }
    *said = now;
    tracing::debug!(
        "thread placement: bound to the better cores so far: {} title threads, {} of the layer's frame threads; \
         {} binds refused",
        now[0],
        now[1],
        now[2]
    );
}

/// `CREATE_SUSPENDED`.
const CREATE_SUSPENDED: u32 = 4;

/// A title image's new thread, bound where the title's threads run (the
/// module's text) before it runs: created suspended, bound, then let go
/// unless the title asked for it suspended.
pub extern "system" fn CreateThread(
    attributes: *const c_void,
    stack: usize,
    start: *const c_void,
    parameter: *mut c_void,
    flags: u32,
    id: *mut u32,
) -> *mut c_void {
    let create = host!("kernel32.dll", "CreateThread": extern "system" fn(*const c_void, usize, *const c_void, *mut c_void, u32, *mut u32) -> *mut c_void);
    // The title's own start and parameter, before the console's float mode
    // wrapper ([`title_start`]): `LARP_RECORD_SIDE` names the thread by them.
    let (title_start_at, title_parameter) = (start as usize, parameter as usize);
    // The title's start routine behind ours, which sets the console's
    // floating point mode first ([`title_start`]).
    let (start, parameter, wrapped) = if !start.is_null() && flush_denormals() {
        // SAFETY: the title passes a thread start routine.
        let routine = unsafe { std::mem::transmute::<*const c_void, extern "system" fn(*mut c_void) -> u32>(start) };
        let wrapped = Box::into_raw(Box::new(Start { start: routine, parameter }));
        (title_start as *const c_void, wrapped.cast::<c_void>(), Some(wrapped))
    } else {
        (start, parameter, None)
    };
    let free_if_not_made = |thread: *mut c_void| {
        if thread.is_null()
            && let Some(wrapped) = wrapped
        {
            // SAFETY: no thread was made to take it.
            drop(unsafe { Box::from_raw(wrapped) });
        }
        thread
    };
    let sorted = recordside::on();
    if bound_to().is_none() && !sorted {
        return free_if_not_made(create(attributes, stack, start, parameter, flags, id));
    }
    let thread = free_if_not_made(create(attributes, stack, start, parameter, flags | CREATE_SUSPENDED, id));
    if thread.is_null() {
        return thread;
    }
    if sorted {
        // (Before it runs: its priority under `1` too.)
        let (class, detail) = recordside::title_class(title_start_at, title_parameter);
        recordside::register(thread, class, detail, true);
        recordside::created(thread, class);
    }
    bind(thread, Side::Title);
    if flags & CREATE_SUSPENDED == 0 {
        host!("kernel32.dll", "ResumeThread": extern "system" fn(*mut c_void) -> u32)(thread);
    }
    thread
}

/// `LARP_AFFINITY_MODES` (default on, `0`/`off` restores): `SetThreadAffinityMask` is handled
/// in every placement mode (a console mask is dropped in `fast` and `free`, translated in
/// `title`, and the answer is the mask the thread already has). Source larp-city 1a5c5002
/// (ExzoTikStyle), GPL-3.0. Read once.
fn affinity_modes_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_AFFINITY_MODES"))
}

fn place_affinity_mask(mode: Mode, mask: usize, place_title: impl FnOnce(u64) -> Placed) -> Placed {
    if mask == 0 {
        return Placed::AsItIs;
    }
    match mode {
        Mode::Title => place_title(mask as u64),
        Mode::Split | Mode::Fast | Mode::Free => Placed::Dropped,
    }
}

fn apply_affinity_mask(
    thread: *mut c_void,
    mask: usize,
    action: Placed,
    set: impl FnOnce(*mut c_void, usize) -> usize,
    current: impl FnOnce(*mut c_void) -> usize,
    note: impl FnOnce(u64, Option<u64>, bool),
) -> usize {
    match action {
        Placed::AsItIs => set(thread, mask),
        Placed::Host(host_mask) => {
            let previous = set(thread, host_mask as usize);
            note(mask as u64, Some(host_mask), previous != 0);
            previous
        }
        Placed::Dropped => {
            note(mask as u64, None, true);
            current(thread)
        }
    }
}

/// The mask `thread` currently runs on, as `SetThreadAffinityMask` would have returned had it
/// changed it (`0` if `thread` is not a valid thread handle).
fn current_thread_mask(thread: *mut c_void) -> usize {
    let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
    let mut previous = GroupAffinity { mask: 0, group: 0, reserved: [0; 3] };
    if get(thread, &mut previous) == 0 { 0 } else { previous.mask }
}

/// A title image's mask for a thread: in [`Mode::Fast`] not passed on (the
/// module's text; the answer is the mask the thread is taken to have, the
/// better cores); in the other modes the host's call as it is.
pub extern "system" fn SetThreadAffinityMask(thread: *mut c_void, mask: usize) -> usize {
    static SAID: std::sync::Once = std::sync::Once::new();
    if recordside::on() {
        recordside::title_affinity(thread);
    }
    if affinity_modes_on() {
        let action = place_affinity_mask(mode(), mask, placed);
        return apply_affinity_mask(
            thread,
            mask,
            action,
            |thread, mask| {
                host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize)(thread, mask)
            },
            current_thread_mask,
            said,
        );
    }
    match bound_to() {
        Some(bound) => {
            SAID.call_once(|| {
                tracing::debug!(
                    asked = listed(mask as u64),
                    "thread placement: a title image places a thread with SetThreadAffinityMask; not passed on"
                )
            });
            bound
        }
        None => host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize)(thread, mask),
    }
}

fn host_cores() -> Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    // (efficiency class, the core's processors)
    let found = classed_cores()?;
    // On a host with two kinds of core, the faster kind (the higher class).
    let fastest = found.iter().map(|core| core.0).max().ok_or(NoCores::NotTold)?;
    let mut masks: Vec<u64> = found.iter().filter(|core| core.0 == fastest && core.1 != 0).map(|core| core.1).collect();
    masks.sort_unstable_by_key(|mask| mask.trailing_zeros());
    if masks.len() < CONSOLE_PROCESSORS {
        return Err(NoCores::Few(masks.len()));
    }
    Ok(std::array::from_fn(|k| masks[k]))
}

/// The processors of `mask` as text: "8-12", "0-7, 13".
fn listed(mask: u64) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut n = 0;
    while n < 64 {
        if mask >> n & 1 == 0 {
            n += 1;
            continue;
        }
        let first = n;
        while n < 64 && mask >> n & 1 == 1 {
            n += 1;
        }
        out.push(if n - 1 == first { format!("{first}") } else { format!("{first}-{}", n - 1) });
    }
    out.join(", ")
}

/// What the layer does with a mask the title places a thread with, in
/// [`Mode::Title`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placed {
    /// A mask of console processors: these host processors.
    Host(u64),
    /// A mask of console processors on a host with no core for each: the
    /// thread is not placed.
    Dropped,
    /// Not console processors (no processor, or one past the console's:
    /// the title's mask of "all", which it makes from the host's own
    /// count): to the host as it is.
    AsItIs,
}

fn placed(mask: u64) -> Placed {
    if mask == 0 || mask >> CONSOLE_PROCESSORS != 0 {
        return Placed::AsItIs;
    }
    match cores() {
        Ok(cores) => Placed::Host(
            (0..CONSOLE_PROCESSORS).filter(|k| mask >> k & 1 == 1).fold(0, |host, k| host | cores[k]),
        ),
        Err(_) => Placed::Dropped,
    }
}

/// Says each mask of console processors the title places threads with once,
/// with what became of it.
fn said(mask: u64, host: Option<u64>, done: bool) {
    static SAID: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.contains(&mask) {
        return;
    }
    said.push(mask);
    match host {
        Some(host) => tracing::debug!(
            console = listed(mask),
            host = listed(host),
            accepted = done,
            "thread placement: the title places a thread on console processors; it runs on the host's"
        ),
        None => tracing::debug!(console = listed(mask), "thread placement: the title places a thread on console processors; not passed on"),
    }
}

/// The title's placement of a thread: not passed on, or translated from the
/// console's processors to the host's, by the mode (the module's text).
pub extern "system" fn SetThreadGroupAffinity(
    thread: *mut c_void,
    affinity: *const GroupAffinity,
    previous: *mut GroupAffinity,
) -> i32 {
    let set = host!("kernel32.dll", "SetThreadGroupAffinity": extern "system" fn(*mut c_void, *const GroupAffinity, *mut GroupAffinity) -> i32);
    if recordside::on() {
        recordside::title_affinity(thread);
    }
    if affinity.is_null() {
        return set(thread, affinity, previous);
    }
    // SAFETY: the title passes a `GROUP_AFFINITY`.
    let asked = unsafe { affinity.read_unaligned() };
    let placed = if mode() == Mode::Title { placed(asked.mask as u64) } else { Placed::Dropped };
    match placed {
        Placed::AsItIs => set(thread, affinity, previous),
        Placed::Host(mask) => {
            // (The group as the title has it: it reads the thread's own
            // first, and the cores are all of group 0.)
            let host = GroupAffinity { mask: mask as usize, ..asked };
            let done = set(thread, &host, previous);
            said(asked.mask as u64, Some(mask), done != 0);
            done
        }
        Placed::Dropped => {
            said(asked.mask as u64, None, true);
            if previous.is_null() {
                return 1;
            }
            // What the thread has, as the call would have told it.
            let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
            get(thread, previous)
        }
    }
}

/// `THREAD_PRIORITY_TIME_CRITICAL`: preserved unconditionally so the title's
/// real-time audio mixer never drops below audio priority.
const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;

/// Parses `LARP_TITLE_PRIORITY_MAX` and falls back to `NORMAL` (`0`) on
/// 6-core/12-thread and smaller pools (unclamped on larger CPUs).
fn parse_title_priority_max(raw: Option<&str>, logical: usize) -> Option<i32> {
    if let Some(raw) = raw {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("off") || s.eq_ignore_ascii_case("none") {
            return None;
        }
        if let Ok(v) = s.parse::<i32>() {
            return Some(v.clamp(-2, THREAD_PRIORITY_TIME_CRITICAL));
        }
    }
    (logical <= 12).then_some(0)
}

/// Caps title thread priority requests on 6-core/12-thread and smaller CPUs
/// (`LARP_TITLE_PRIORITY_MAX`, unclamped on larger CPUs; MiniXS #501).
/// Ported from Shiraz `2c3c4197` (after Darner `0feb1b3e5`, davetheshrew, PR #1177,
/// GPL-3.0-or-later): the title's job threads ask for highest priority and spin
/// while waiting; holding them at `THREAD_PRIORITY_NORMAL` (`0`) leaves the
/// layer's own threads more room. `THREAD_PRIORITY_TIME_CRITICAL` (`>= 15`, the
/// title's audio thread) is always kept. `LARP_TITLE_PRIORITY_MAX=1` restores
/// `ABOVE_NORMAL`; `off`/`none` disables the cap.
fn title_priority_max() -> Option<i32> {
    static MAX: OnceLock<Option<i32>> = OnceLock::new();
    *MAX.get_or_init(|| {
        let raw = std::env::var("LARP_TITLE_PRIORITY_MAX").ok();
        let logical = effective_title_threads();
        let cap = parse_title_priority_max(raw.as_deref(), logical);
        if let Some(raw) = raw.as_deref().map(str::trim)
            && let Some(max_priority) = cap
            && !raw.is_empty()
        {
            tracing::info!(max_priority, "title thread priority cap set via LARP_TITLE_PRIORITY_MAX");
        } else if let Some(max_priority) = cap {
            tracing::info!(
                max_priority,
                logical,
                "title thread priority capped at NORMAL (0) on <=12T bound/logical pool (Shiraz 2c3c4197 after Darner; \
                 LARP_TITLE_PRIORITY_MAX=1 is ABOVE_NORMAL, =off disables)"
            );
        }
        cap
    })
}

/// Clamps non-realtime title priority requests to `cap` while always preserving
/// `THREAD_PRIORITY_TIME_CRITICAL` (`>= 15`).
fn clamp_priority(asked: i32, cap: Option<i32>) -> i32 {
    if asked >= THREAD_PRIORITY_TIME_CRITICAL {
        return asked;
    }
    match cap {
        Some(max_p) if asked > max_p => max_p,
        _ => asked,
    }
}

/// A title image's priority for a thread: when `LARP_RECORD_SIDE` is off,
/// non-realtime requests are capped via [`title_priority_max`] (preserving
/// `THREAD_PRIORITY_TIME_CRITICAL`); when `LARP_RECORD_SIDE` is set, it counts
/// calls by thread class and applies its mapped levels ([`recordside`]).
pub extern "system" fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32 {
    if !recordside::on() {
        let clamped = clamp_priority(priority, title_priority_max());
        return host!("kernel32.dll", "SetThreadPriority": extern "system" fn(*mut c_void, i32) -> i32)(thread, clamped);
    }
    recordside::title_priority(thread, priority)
}

/// Whether `LARP_PRIORITY_BOOST` leaves the title's turning off of Windows' wake boosts unanswered
/// (default on; `0`, `off` and `allow` pass the title's call on as asked). Source VIctory-MA 23b77851
/// (MahanYTT; its switch is the same, with `allow`), GPL-3.0.
fn keep_wake_boost(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some(v) if v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("allow"))
}

/// The title's `SetProcessPriorityBoost`: a call that turns the boosts off for the whole process (the
/// layer's own threads included) is answered done and not passed on, so Windows' boost for threads
/// that wake from a wait stays; a call that turns them on goes through. `LARP_PRIORITY_BOOST=0`
/// passes every call as asked.
pub extern "system" fn SetProcessPriorityBoost(process: *mut c_void, disable: i32) -> i32 {
    static KEEP: OnceLock<bool> = OnceLock::new();
    let keep = *KEEP.get_or_init(|| keep_wake_boost(std::env::var("LARP_PRIORITY_BOOST").ok().as_deref()));
    if keep && disable != 0 {
        tracing::debug!("priority boost: the title's call to turn Windows' wake boosts off is not passed on");
        return 1;
    }
    host!("kernel32.dll", "SetProcessPriorityBoost": extern "system" fn(*mut c_void, i32) -> i32)(process, disable)
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "placement",
        dlls: &[
            "kernel32.dll",
            "kernelbase.dll",
            "api-ms-win-core-processtopology-*",
            "api-ms-win-core-processthreads-*",
        ],
        exports: vec![
            hle_export!(SetThreadGroupAffinity),
            hle_export!(SetThreadAffinityMask),
            hle_export!(SetThreadPriority),
            hle_export!(SetProcessPriorityBoost),
            hle_export!(CreateThread),
        ],
    }
}

#[cfg(all(test, target_arch = "x86_64"))]
mod tests {
    use super::*;

    #[test]
    fn background_cores_need_four_slow_and_four_fast_processors() {
        assert_eq!(spare_cores(0xffff, 0x0fff), 0xf000);
        assert_eq!(spare_cores(0x7fff, 0x0fff), 0);  // three slow cores: too few
        assert_eq!(spare_cores(0xffff, 0xffff), 0);
        assert_eq!(spare_cores(0xf001, 0x0fff), 0);
        assert_eq!(spare_cores(0x00ff, 0x000f), 0x00f0);
        assert_eq!(spare_cores(0xffff, 0x0007), 0);
    }

    #[test]
    fn symmetric_l3_domains_choose_one_console_sized_domain() {
        let first = 0xffff;
        let second = 0xffff_0000;
        assert_eq!(
            largest_cache_mask(&[(32, second), (32, first)], first | second),
            first
        );
    }

    #[test]
    fn symmetric_l3_domains_smaller_than_console_keep_the_union() {
        let first = 0x0fff;
        let second = 0x0fff_0000;
        assert_eq!(
            largest_cache_mask(&[(32, first), (32, second)], first | second),
            first | second
        );
    }

    #[test]
    fn symmetric_l3_tie_uses_the_exact_console_processor_threshold() {
        let fourteen = (1u64 << CONSOLE_PROCESSORS) - 1;
        let second_fourteen = fourteen << 16;
        assert_eq!(
            largest_cache_mask(
                &[(32, second_fourteen), (32, fourteen)],
                fourteen | second_fourteen
            ),
            fourteen
        );

        let thirteen = (1u64 << (CONSOLE_PROCESSORS - 1)) - 1;
        let second_thirteen = thirteen << 16;
        assert_eq!(
            largest_cache_mask(
                &[(32, second_thirteen), (32, thirteen)],
                thirteen | second_thirteen
            ),
            thirteen | second_thirteen
        );
    }

    #[test]
    fn unequal_l3_sizes_keep_the_largest_domain() {
        let first = 0xffff;
        let second = 0xffff_0000;
        assert_eq!(
            largest_cache_mask(&[(32, first), (96, second)], first | second),
            second
        );
    }

    #[test]
    fn a_single_largest_l3_domain_keeps_existing_selection() {
        let larger_cache = 0x0fff;
        let smaller_cache = 0xffff_0000;
        assert_eq!(
            largest_cache_mask(
                &[(96, larger_cache), (32, smaller_cache)],
                larger_cache | smaller_cache
            ),
            larger_cache
        );
    }

    #[test]
    fn selected_l3_mask_is_limited_to_the_fastest_class() {
        let first = 0xffff;
        let fastest = 0x00ff;
        assert_eq!(largest_cache_mask(&[(96, first)], fastest), fastest);
    }

    #[test]
    fn no_l3_cache_data_returns_an_empty_mask() {
        assert_eq!(largest_cache_mask(&[], u64::MAX), 0);
    }

    fn mxcsr() -> u32 {
        let mut csr = 0u32;
        // SAFETY: reads this thread's SSE control word.
        unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut csr, options(nostack)) };
        csr
    }

    extern "system" fn report(out: *mut c_void) -> u32 {
        // A denormal times one: kept with the bits off, zero with them on.
        let tiny = std::hint::black_box(f32::from_bits(1));
        // SAFETY: the test passes a `[u32; 2]` that outlives the thread.
        unsafe { out.cast::<[u32; 2]>().write([mxcsr(), (tiny * std::hint::black_box(1.0f32)).to_bits()]) };
        7
    }

    /// A title thread starts with denormals flushed, and its own routine
    /// gets its parameter and gives its exit code.
    #[test]
    fn title_threads_flush_denormals() {
        let mut seen = [0u32; 2];
        let thread = CreateThread(
            std::ptr::null(),
            0,
            report as *const c_void,
            (&raw mut seen).cast(),
            0,
            std::ptr::null_mut(),
        );
        assert!(!thread.is_null());
        let wait = host!("kernel32.dll", "WaitForSingleObject": extern "system" fn(*mut c_void, u32) -> u32);
        let code = host!("kernel32.dll", "GetExitCodeThread": extern "system" fn(*mut c_void, *mut u32) -> i32);
        assert_eq!(wait(thread, 10_000), 0);
        let mut exit = 0;
        assert!(code(thread, &mut exit) != 0);
        assert_eq!(exit, 7);
        assert_eq!(seen[0] & FTZ_DAZ, FTZ_DAZ, "mxcsr {:#x}", seen[0]);
        assert_eq!(seen[1], 0, "the denormal was kept");
        host!("kernel32.dll", "CloseHandle": extern "system" fn(*mut c_void) -> i32)(thread);
    }

    #[test]
    fn affinity_mask_dropped_in_fast_and_free_title_translates_zero_passes() {
        let slot = 0u8;
        let thread = (&raw const slot).cast_mut().cast::<c_void>();
        for mode in [Mode::Fast, Mode::Free] {
            let action = place_affinity_mask(mode, 1 << 4, |_| unreachable!("only Title translates"));
            assert_eq!(action, Placed::Dropped);
            let mut noted = None;
            let returned = apply_affinity_mask(
                thread,
                1 << 4,
                action,
                |_, _| panic!("must not pass the mask on"),
                |_| 0x303c03,
                |asked, host, done| noted = Some((asked, host, done)),
            );
            assert_eq!(returned, 0x303c03);
            assert_eq!(noted, Some((1 << 4, None, true)));
        }
        for mode in [Mode::Fast, Mode::Title, Mode::Free] {
            assert_eq!(place_affinity_mask(mode, 0, |_| unreachable!()), Placed::AsItIs);
        }
        let translated = place_affinity_mask(Mode::Title, 1 << 2, |asked| {
            assert_eq!(asked, 1 << 2);
            Placed::Host(0x30)
        });
        let mut forwarded = None;
        let returned = apply_affinity_mask(
            thread,
            1 << 2,
            translated,
            |t, m| {
                forwarded = Some((t, m));
                0xffff
            },
            |_| panic!("a translated mask does not ask the current one"),
            |_, _, _| {},
        );
        assert_eq!((forwarded, returned), (Some((thread, 0x30)), 0xffff));
    }

    #[test]
    fn split_is_automatic_on_amd_and_parses_all_modes() {
        use super::parse_mode;
        for raw in [None, Some(""), Some("auto"), Some(" Split ")] {
            assert_eq!(parse_mode(raw), Some(Mode::Split));
        }
        assert_eq!(parse_mode(Some("fast")), Some(Mode::Fast));
        assert_eq!(parse_mode(Some("PRIMARY")), None);
        assert_eq!(parse_mode(Some("title")), Some(Mode::Title));
        assert_eq!(parse_mode(Some("free")), Some(Mode::Free));
        assert_eq!(parse_mode(Some("unknown")), None);
    }

    #[test]
    fn split_partitions_equal_and_asymmetric_ccds_within_process_affinity() {
        let cores: Vec<_> = (0..16).map(|i| (1, 3u64 << (i * 2))).collect();
        let fast = cores.iter().fold(0, |all, &(_, mask)| all | mask);
        let (first, second) = (0xffff, 0xffff_0000);
        let equal = largest_cache_mask(&[(32, first), (32, second)], fast);
        let split = |allowed| select_placement(&cores, allowed, equal, fast, Mode::Split);
        let both = split(fast);
        assert_eq!((both.bound, both.layer), (Some(0xffff), Some(0xffff_0000)));
        let x3d = largest_cache_mask(&[(32, first), (96, second)], fast);
        let reversed = select_placement(&cores, fast, x3d, fast, Mode::Split);
        assert_eq!((reversed.bound, reversed.layer), (both.layer, both.bound));

        // Exactly eight spare threads suffice. Seven fall back to fast.
        let partial = split(0xff_ffff);
        assert_eq!(partial.layer, Some(0xff_0000));
        assert_eq!(split(0x7f_ffff).layer, None);
        let restricted = split(second | 1);
        assert_eq!((restricted.bound, restricted.layer), (None, None));
        assert_eq!(split(second).bound, None);
        assert_eq!(split(second).layer, None);
        for mode in [Mode::Fast, Mode::Free, Mode::Title] {
            assert_eq!(select_placement(&cores, fast, equal, fast, mode).layer, None);
        }

        // 7900X3D: six cores per CCD, only one with the larger cache.
        let fast = 0xff_ffff;
        let preferred = largest_cache_mask(&[(96, 0xfff), (32, 0xff_f000)], fast);
        let six = select_placement(&cores[..12], fast, preferred, fast, Mode::Split);
        assert_eq!((six.bound, six.layer), (Some(0xfff), Some(0xff_f000)));
        // 7900X: two small equal domains still keep their existing union.
        let equal = largest_cache_mask(&[(32, 0xfff), (32, 0xff_f000)], fast);
        let all = select_placement(&cores[..12], fast, equal, fast, Mode::Split);
        assert_eq!((all.bound, all.layer), (None, None));
    }

    #[test]
    fn split_leaves_single_ccd_and_hybrid_frame_pools_unchanged() {
        let mut cores: Vec<_> = (0..8).map(|i| (1, 3u64 << (i * 2))).collect();
        let single = select_placement(&cores, 0xffff, 0xffff, 0xffff, Mode::Split);
        assert_eq!((single.bound, single.layer), (None, None));
        cores.extend((16..24).map(|i| (0, 1 << i)));
        let fast = cores.iter().filter(|c| c.0 == 1).fold(0, |all, &(_, mask)| all | mask);
        let hybrid = select_placement(&cores, 0xff_ffff, fast, fast, Mode::Split);
        assert_eq!((hybrid.bound, hybrid.layer), (Some(0xffff), None));
        assert_eq!(super::spare_cores(0xff_ffff, fast), 0xff_0000);
        let small = select_placement(&cores, 0xff_0fff, fast, fast, Mode::Split);
        assert_eq!((small.bound, small.layer), (None, None));
    }

    #[test]
    fn the_wake_boost_is_kept_unless_the_switch_says_otherwise() {
        use super::keep_wake_boost;
        assert!(keep_wake_boost(None));
        assert!(keep_wake_boost(Some("1")));
        assert!(keep_wake_boost(Some("keep")));
        for off in ["0", "off", "OFF", " allow ", "Allow"] {
            assert!(!keep_wake_boost(Some(off)), "{off:?}");
        }
    }

    #[test]
    fn title_priority_cap_defaults_normal_on_small_pools_and_keeps_time_critical() {
        assert_eq!(parse_title_priority_max(None, 12), Some(0));
        assert_eq!(parse_title_priority_max(None, 8), Some(0));
        assert_eq!(parse_title_priority_max(None, 16), None);
        assert_eq!(parse_title_priority_max(Some("off"), 8), None);
        assert_eq!(parse_title_priority_max(Some(" NONE "), 12), None);
        assert_eq!(parse_title_priority_max(Some("1"), 16), Some(1));
        assert_eq!(parse_title_priority_max(Some("99"), 12), Some(THREAD_PRIORITY_TIME_CRITICAL));
        assert_eq!(parse_title_priority_max(Some("-99"), 12), Some(-2));

        assert_eq!(clamp_priority(2, Some(0)), 0);
        assert_eq!(clamp_priority(1, Some(0)), 0);
        assert_eq!(clamp_priority(0, Some(0)), 0);
        assert_eq!(clamp_priority(-1, Some(0)), -1);
        assert_eq!(clamp_priority(-2, Some(0)), -2);
        assert_eq!(clamp_priority(THREAD_PRIORITY_TIME_CRITICAL, Some(0)), THREAD_PRIORITY_TIME_CRITICAL);
        assert_eq!(clamp_priority(THREAD_PRIORITY_TIME_CRITICAL + 1, Some(0)), THREAD_PRIORITY_TIME_CRITICAL + 1);
        assert_eq!(clamp_priority(2, None), 2);
    }
}
