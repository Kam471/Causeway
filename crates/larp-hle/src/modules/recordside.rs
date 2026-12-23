//! `LARP_RECORD_SIDE`: the priority of the title's recording side (extras
//! package, GPL-3.0-or-later).
//!
//! Ported part: `priority`. The render thread and the recording threads are
//! raised to the job pools' level (highest) at their creation and held there
//! at every later call of the title on them (a call asking another value is
//! counted and not let through). `report` and `verify` measure the premise
//! and change nothing.
//!
//! NOT ported, and why: `reserve` (the record side bound to its own share of
//! the fast processors, the job pools and the layer's helpers to the rest),
//! the arm cycle, the process wake boost and the per-arm tables. `reserve`
//! needs the placement module's threads bound by class; this tree binds every
//! title thread and every layer frame thread to one mask (placement.rs), and
//! splitting it is a rewrite of placement, not of this item. The author's
//! measured effect (-31 % of the frame-to-frame jumps, 30 ms+ jumps 9.5 ->
//! 1.8 a minute) was the pair priority+reserve; priority alone was never
//! flown.
//!
//! Off (unset, empty or `0`): nothing of this runs; one cached load per
//! thread creation and per `SetThreadPriority` call.
//!
//! How a thread is told apart [the exe's code]: every title thread of the
//! frame is made by one function that hands `CreateThread` the same start (a
//! trampoline) and a block of {entry, argument, handle}; the entry names the
//! thread (render, recording, submit, job worker), and a job worker's
//! argument is its record, whose pool (+8) holds the pool's number (+0x10).
//! The trampoline's first bytes are checked against the exe's and said once;
//! a start that is not the trampoline is "direct", an entry in no table is
//! "unrecognised", and nothing is raised for either, so another build gives
//! no class, never a wrong one.
//!
//! Values: `report` | `verify` | `1`; `LARP_RECORD_SIDE_PARTS`
//! (`priority,reserve`, the author's default; here `reserve` is said not to
//! be live). The author's best flight used `1`,
//! `LARP_RECORD_SIDE_PARTS=priority,reserve`, `LARP_RECORD_SIDE_POOLS=wide`
//! and `LARP_RECORD_SIDE_RESERVE=5`; the package's later code clamps the
//! reserve to 10 to 12. None of the reserve's values are read here.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Mutex, OnceLock};

use crate::modules::files::host;

/// `THREAD_PRIORITY_HIGHEST`.
const THREAD_PRIORITY_HIGHEST: i32 = 2;
const THREAD_PRIORITY_ERROR_RETURN: i32 = 0x7fff_ffff;
const STILL_ACTIVE: u32 = 259;
const DUPLICATE_SAME_ACCESS: u32 = 2;

/// What `LARP_RECORD_SIDE` asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    Off,
    Report,
    Verify,
    Live,
}

pub(super) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("LARP_RECORD_SIDE").as_deref().map(str::trim) {
        Err(_) | Ok("") | Ok("0") => Mode::Off,
        Ok("report") => Mode::Report,
        Ok("verify") => Mode::Verify,
        Ok("1") => Mode::Live,
        Ok(other) => {
            tracing::warn!("record side: LARP_RECORD_SIDE={other} is none of report, verify and 1; off");
            Mode::Off
        }
    })
}

/// Whether the switch is set at all.
pub(super) fn on() -> bool {
    mode() != Mode::Off
}

fn mode_text() -> &'static str {
    match mode() {
        Mode::Off => "unset",
        Mode::Report => "report",
        Mode::Verify => "verify",
        Mode::Live => "1",
    }
}

/// The halves of `1` (`LARP_RECORD_SIDE_PARTS`, default both).
#[derive(Clone, Copy)]
struct Parts {
    priority: bool,
    reserve: bool,
}

fn parts() -> Parts {
    static PARTS: OnceLock<Parts> = OnceLock::new();
    *PARTS.get_or_init(|| match std::env::var("LARP_RECORD_SIDE_PARTS") {
        Err(_) => Parts { priority: true, reserve: true },
        Ok(text) => {
            let mut parts = Parts { priority: false, reserve: false };
            for word in text.split([',', ' ', '+']).map(str::trim).filter(|w| !w.is_empty()) {
                match word {
                    "priority" => parts.priority = true,
                    "reserve" => parts.reserve = true,
                    other => tracing::warn!("record side: LARP_RECORD_SIDE_PARTS: {other} is neither priority nor reserve; left out"),
                }
            }
            parts
        }
    })
}

fn parts_text() -> String {
    let p = parts();
    match (p.priority, p.reserve) {
        (true, true) => "priority,reserve".into(),
        (true, false) => "priority".into(),
        (false, true) => "reserve".into(),
        (false, false) => "none".into(),
    }
}

/// Whether `1` sets priorities.
fn live_priority() -> bool {
    mode() == Mode::Live && parts().priority
}

// ------------------------------------------------------------ the title's threads

// The title's thread entries and the trampoline's first bytes: title data (`larp_title`).
larp_title::items!("crates-larp-hle-src-modules-recordside");

fn process() -> *mut c_void {
    host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)()
}

/// `n` bytes of this process at `at`, or `None` where they cannot be read.
fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    if at == 0 {
        return None;
    }
    let rpm = host!("kernel32.dll", "ReadProcessMemory": extern "system" fn(*mut c_void, *const c_void, *mut c_void, usize, *mut usize) -> i32);
    let mut buf = [0u8; N];
    let mut got = 0usize;
    (rpm(process(), at as *const c_void, buf.as_mut_ptr().cast(), N, &mut got) != 0 && got == N).then_some(buf)
}

fn read_usize(at: usize) -> Option<usize> {
    read::<8>(at).map(usize::from_le_bytes)
}

fn read_u32(at: usize) -> Option<u32> {
    read::<4>(at).map(u32::from_le_bytes)
}

/// Whether the trampoline's bytes in the running image are the exe's: as on
/// disk, or with its `mov rdx, gs:[0x58]` rewritten by the loader's static-TLS
/// redirection (`larp_loader` tls.rs), which every title image mapped with a
/// TLS index other than 0 gets. Said once.
fn trampoline_checked(base: usize) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let found = read::<21>(base + TRAMPOLINE);
        let tls_patched = |b: &[u8; 21]| {
            b[..5] == TRAMPOLINE_BYTES[..5] && b[5] == 0xE8 && b[10..14] == [0x0F, 0x1F, 0x40, 0x00] && b[14..] == TRAMPOLINE_BYTES[14..]
        };
        match found {
            Some(b) if b == TRAMPOLINE_BYTES => tracing::info!("record side: the title's thread trampoline is as in the exe"),
            Some(b) if tls_patched(&b) => tracing::info!(
                "record side: the title's thread trampoline is as in the exe, its TLS load redirected by the loader"
            ),
            other => {
                tracing::warn!(
                    found = other.map_or("unreadable".to_string(), |b| b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")),
                    expected = TRAMPOLINE_BYTES.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" "),
                    "record side: the title's thread trampoline has other bytes than the exe's; its threads are still sorted by \
                     their entry (unknown entries count as unrecognised)"
                );
            }
        }
    });
}

/// Lines (from the world up) at which the render thread or the recording
/// threads had not been sorted: must be zero.
static NOT_CLASSIFIED: AtomicU64 = AtomicU64::new(0);

/// The class of a thread a title image creates with `start` and `parameter`,
/// and a detail (the entry's offset in the title, or the start).
pub(super) fn title_class(start: usize, parameter: usize) -> (Class, usize) {
    let Some(base) = crate::runtime::main_image() else { return (Class::Direct, start) };
    if start != base + TRAMPOLINE {
        return (Class::Direct, start.wrapping_sub(base));
    }
    trampoline_checked(base);
    let Some(entry) = read_usize(parameter) else { return (Class::Unknown, 0) };
    let rva = entry.wrapping_sub(base);
    let class = match rva {
        RENDER => Class::Render,
        RECORDER => Class::Recorder,
        SUBMIT => Class::Submit,
        JOB_WORKER => {
            let pool = read_usize(parameter + 8).and_then(|record| read_usize(record + 8)).and_then(|pool| read_u32(pool + 0x10));
            match pool {
                Some(0) => Class::Pool0,
                Some(1) => Class::Pool1,
                Some(2) => Class::PoolLow,
                Some(3) => Class::Pool3,
                _ => Class::Unknown,
            }
        }
        rva if OTHER_TITLE.contains(&rva) => Class::OtherTitle,
        _ => Class::Unknown,
    };
    (class, rva)
}

/// The class of a thread `placement::title_thread` binds: the first is the
/// title's main thread.
pub(super) fn title_thread_class() -> Class {
    static FIRST: AtomicBool = AtomicBool::new(true);
    if FIRST.swap(false, Relaxed) { Class::Main } else { Class::TitleTask }
}

/// The class of the calling layer frame thread, by its name.
pub(super) fn frame_thread_class() -> Class {
    let current = std::thread::current();
    match current.name() {
        Some("larp-relay") => Class::Relay,
        Some("larp-land") => Class::Lander,
        Some("larp-late-wait" | "larp-value-wait" | "larp-textures" | "larp-frame-pacer" | "larp-mips-ahead" | "larp-upload-arenas") => Class::Helper,
        Some(name) if name.starts_with("larp-wide-") => Class::Helper,
        Some(name) if name.starts_with("larp-pipelines-urgent-") => Class::Helper,
        _ => Class::LayerUnknown,
    }
}

/// A thread sorted.
struct Known {
    class: Class,
    /// A handle of ours (duplicated), to read it at report time.
    handle: usize,
    /// The title's call at its creation (`Thread_CreateWithPriorityAffinity`
    /// sets the priority right after `CreateThread`) is yet to come: it does
    /// not count as undoing.
    creation_call: bool,
}

static THREADS: Mutex<Option<HashMap<u32, Known>>> = Mutex::new(None);

/// Per class: threads seen, the title's priority calls, its affinity calls.
static SEEN: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
static PRIORITY_CALLS: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
static AFFINITY_CALLS: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
/// The title's calls on threads not sorted (made before the switch saw them).
static UNSORTED_CALLS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Must be zero under `1`.
static REFUSED_PRIORITIES: AtomicU64 = AtomicU64::new(0);
static WOULD_UNDO: AtomicU64 = AtomicU64::new(0);
/// The first unrecognised threads, said in the line.
static UNRECOGNISED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// The first direct starts (information).
static DIRECT: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn thread_id(thread: *mut c_void) -> u32 {
    host!("kernel32.dll", "GetThreadId": extern "system" fn(*mut c_void) -> u32)(thread)
}

/// Sorts `thread` (a handle, the pseudo-handle of the calling thread
/// included) into `class`: a handle of ours kept to read it.
pub(super) fn register(thread: *mut c_void, class: Class, detail: usize, creation_call: bool) {
    let id = thread_id(thread);
    if id == 0 {
        return;
    }
    let duplicate = host!("kernel32.dll", "DuplicateHandle": extern "system" fn(*mut c_void, *mut c_void, *mut c_void, *mut *mut c_void, u32, i32, u32) -> i32);
    let mut handle: *mut c_void = std::ptr::null_mut();
    if duplicate(process(), thread, process(), &mut handle, 0, 0, DUPLICATE_SAME_ACCESS) == 0 {
        handle = std::ptr::null_mut();
    }
    SEEN[class as usize].fetch_add(1, Relaxed);
    if class.unrecognised() {
        let mut list = UNRECOGNISED.lock().unwrap_or_else(|e| e.into_inner());
        if list.len() < 8 {
            list.push(match class {
                Class::LayerUnknown => format!("layer '{}'", std::thread::current().name().unwrap_or("unnamed")),
                _ => format!("title+{detail:#x}"),
            });
        }
    }
    if class == Class::Direct {
        let mut list = DIRECT.lock().unwrap_or_else(|e| e.into_inner());
        if list.len() < 8 && !list.contains(&detail) {
            list.push(detail);
        }
    }
    let mut threads = THREADS.lock().unwrap_or_else(|e| e.into_inner());
    let old = threads.get_or_insert_with(HashMap::new).insert(id, Known { class, handle: handle as usize, creation_call });
    if let Some(old) = old.filter(|old| old.handle != 0) {
        host!("kernel32.dll", "CloseHandle": extern "system" fn(*mut c_void) -> i32)(old.handle as *mut c_void);
    }
}

/// Whether the calling thread is sorted into a frame class ([`Class::frame`]);
/// false where it is not sorted (`LARP_RECORD_SIDE` unset). For `LARP_AUDIO_MMCSS`
/// (DILIH larp-dilih 1.3).
pub(super) fn frame_thread_now() -> bool {
    let id = host!("kernel32.dll", "GetCurrentThreadId": extern "system" fn() -> u32)();
    THREADS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|t| t.get(&id)).is_some_and(|k| k.class.frame())
}

/// Threads sorted as unrecognised so far.
fn unrecognised_count() -> u64 {
    CLASSES.iter().filter(|c| c.unrecognised()).map(|&c| SEEN[c as usize].load(Relaxed)).sum()
}

/// At a title thread's creation under `1`: its mapped priority, before it runs.
pub(super) fn created(thread: *mut c_void, class: Class) {
    if !live_priority() {
        return;
    }
    if let Some(p) = class.mapped_priority() {
        let set = host!("kernel32.dll", "SetThreadPriority": extern "system" fn(*mut c_void, i32) -> i32);
        if set(thread, p) == 0 {
            REFUSED_PRIORITIES.fetch_add(1, Relaxed);
        }
    }
}

/// The class of the thread a handle names, and whether this is its creation
/// call (cleared by a priority call).
fn lookup(thread: *mut c_void, priority_call: bool) -> Option<(Class, bool)> {
    let id = thread_id(thread);
    let mut threads = THREADS.lock().unwrap_or_else(|e| e.into_inner());
    let known = threads.as_mut()?.get_mut(&id)?;
    let creation = known.creation_call;
    if priority_call {
        known.creation_call = false;
    }
    Some((known.class, creation))
}

/// The title's `SetThreadPriority` (placement's export): counted by class;
/// under `1`'s `priority`, a mapped class gets its mapped value whatever was
/// asked.
pub(super) fn title_priority(thread: *mut c_void, asked: i32) -> i32 {
    let set = host!("kernel32.dll", "SetThreadPriority": extern "system" fn(*mut c_void, i32) -> i32);
    // (Background mode begin/end is no level: as asked, and not kept.)
    let level = !matches!(asked, 0x10000 | 0x20000);
    match lookup(thread, true) {
        None => {
            UNSORTED_CALLS[0].fetch_add(1, Relaxed);
            set(thread, asked)
        }
        Some((class, creation)) => {
            PRIORITY_CALLS[class as usize].fetch_add(1, Relaxed);
            match class.mapped_priority().filter(|_| live_priority() && level) {
                Some(p) => {
                    if asked != p && !creation {
                        WOULD_UNDO.fetch_add(1, Relaxed);
                    }
                    let done = set(thread, p);
                    if done == 0 {
                        REFUSED_PRIORITIES.fetch_add(1, Relaxed);
                    }
                    done
                }
                None => set(thread, asked),
            }
        }
    }
}

/// The title's affinity calls, counted by class.
pub(super) fn title_affinity(thread: *mut c_void) {
    match lookup(thread, false) {
        Some((class, _)) => AFFINITY_CALLS[class as usize].fetch_add(1, Relaxed),
        None => UNSORTED_CALLS[1].fetch_add(1, Relaxed),
    };
}

// ------------------------------------------------------------ the line

/// A class's threads as they are now.
#[derive(Default)]
struct Now {
    live: u32,
    /// base priority -> threads
    priorities: BTreeMap<i32, u32>,
    /// processors -> threads
    masks: BTreeMap<u64, u32>,
}

#[repr(C)]
#[derive(Default)]
struct GroupAffinity {
    mask: usize,
    group: u16,
    reserved: [u16; 3],
}

/// The process's base priority (its class), and a thread's base priority from
/// its relative one.
fn class_base() -> i32 {
    let get = host!("kernel32.dll", "GetPriorityClass": extern "system" fn(*mut c_void) -> u32);
    match get(process()) {
        0x40 => 4,
        0x4000 => 6,
        0x8000 => 10,
        0x80 => 13,
        0x100 => 24,
        _ => 8,
    }
}

fn base_priority(class_base: i32, relative: i32) -> i32 {
    let realtime = class_base >= 16;
    match relative {
        15 => {
            if realtime {
                31
            } else {
                15
            }
        }
        -15 => {
            if realtime {
                16
            } else {
                1
            }
        }
        r => class_base + r,
    }
}

fn now() -> BTreeMap<Class, Now> {
    let exit_code = host!("kernel32.dll", "GetExitCodeThread": extern "system" fn(*mut c_void, *mut u32) -> i32);
    let priority = host!("kernel32.dll", "GetThreadPriority": extern "system" fn(*mut c_void) -> i32);
    let affinity = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
    let base = class_base();
    let mut out: BTreeMap<Class, Now> = BTreeMap::new();
    let threads = THREADS.lock().unwrap_or_else(|e| e.into_inner());
    for known in threads.iter().flat_map(|t| t.values()) {
        let handle = known.handle as *mut c_void;
        if handle.is_null() {
            continue;
        }
        let mut code = 0u32;
        if exit_code(handle, &mut code) == 0 || code != STILL_ACTIVE {
            continue;
        }
        let entry = out.entry(known.class).or_default();
        entry.live += 1;
        let p = priority(handle);
        if p != THREAD_PRIORITY_ERROR_RETURN {
            *entry.priorities.entry(base_priority(base, p)).or_default() += 1;
        }
        let mut ga = GroupAffinity::default();
        if affinity(handle, &mut ga) != 0 {
            *entry.masks.entry(ga.mask as u64).or_default() += 1;
        }
    }
    out
}

fn counted<K: std::fmt::Display>(map: &BTreeMap<K, u32>) -> String {
    if map.is_empty() {
        return "-".into();
    }
    map.iter().map(|(k, n)| format!("{k}x{n}")).collect::<Vec<_>>().join(" ")
}

/// The line: `label` says when.
fn line(label: &str) -> String {
    let now = now();
    let base = class_base();
    let mut text = format!(
        "record side (LARP_RECORD_SIDE={}, parts {}; reserve not in this port, {label}): prio = base priority (process \
         class base {base}), cpus = processors bound; calls = the title's SetThreadPriority/affinity calls on the class \
         since start",
        mode_text(),
        parts_text()
    );
    let mut mixed: Vec<&str> = Vec::new();
    for class in CLASSES {
        let i = class as usize;
        let seen = SEEN[i].load(Relaxed);
        let (p, a) = (PRIORITY_CALLS[i].load(Relaxed), AFFINITY_CALLS[i].load(Relaxed));
        if !class.frame() && seen == 0 && p == 0 && a == 0 {
            continue;
        }
        let empty = Now::default();
        let n = now.get(&class).unwrap_or(&empty);
        if class.frame() && n.priorities.len() > 1 {
            mixed.push(class.name());
        }
        let cpus: BTreeMap<String, u32> = n.masks.iter().map(|(m, c)| (super::listed(*m), *c)).collect();
        let cpus = if cpus.is_empty() { "-".into() } else { cpus.iter().map(|(m, c)| format!("[{m}]x{c}")).collect::<Vec<_>>().join(" ") };
        text.push_str(&format!("; {} {}/{seen}: prio {} cpus {} calls {p}/{a}", class.name(), n.live, counted(&n.priorities), cpus));
        if matches!(mode(), Mode::Verify | Mode::Live) {
            let verb = if mode() == Mode::Verify { "would set" } else { "set" };
            let prio = class.mapped_priority().filter(|_| parts().priority).map(|r| base_priority(base, r).to_string());
            if let Some(prio) = prio {
                text.push_str(&format!(" ({verb} prio {prio})"));
            }
        }
    }
    let unsorted = [UNSORTED_CALLS[0].load(Relaxed), UNSORTED_CALLS[1].load(Relaxed)];
    if unsorted != [0, 0] {
        text.push_str(&format!("; calls on unsorted threads {}/{}", unsorted[0], unsorted[1]));
    }
    let direct = DIRECT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !direct.is_empty() {
        text.push_str(&format!(
            "; direct starts {}",
            direct.iter().map(|d| format!("{d:#x}")).collect::<Vec<_>>().join(" ")
        ));
    }
    let unclassified = NOT_CLASSIFIED.load(Relaxed);
    let unrecognised = unrecognised_count();
    let names = UNRECOGNISED.lock().unwrap_or_else(|e| e.into_inner()).join(", ");
    let unrecognised = if unrecognised == 0 { "0".into() } else { format!("{unrecognised} ({names})") };
    let mixed = if mixed.is_empty() { "0".into() } else { format!("{} ({})", mixed.len(), mixed.join(", ")) };
    match mode() {
        Mode::Off => {}
        Mode::Report => text.push_str(&format!("; unrecognised {unrecognised}, frame side not sorted {unclassified}")),
        Mode::Verify => text.push_str(&format!(
            "; must be zero: unrecognised {unrecognised}, frame side not sorted {unclassified}, mixed {mixed}"
        )),
        Mode::Live => text.push_str(&format!(
            "; must be zero: unrecognised {unrecognised}, frame side not sorted {unclassified}, refused priority sets {}, \
             title calls that would have undone {}, mixed {mixed}",
            REFUSED_PRIORITIES.load(Relaxed),
            WOULD_UNDO.load(Relaxed)
        )),
    }
    text
}

/// At each line from the world up on: if the render thread or the recording
/// threads were never sorted, one WARN and the must-be-zero count.
fn unsorted_warning() {
    let (render, recording) = (SEEN[Class::Render as usize].load(Relaxed), SEEN[Class::Recorder as usize].load(Relaxed));
    if render > 0 && recording > 0 {
        return;
    }
    NOT_CLASSIFIED.fetch_add(1, Relaxed);
    tracing::warn!(
        "record side: NOT WORKING: the title's frame side is not sorted (render threads {render}, recording threads \
         {recording}; title direct {}, unrecognised {}): nothing of LARP_RECORD_SIDE={} applies to them",
        SEEN[Class::Direct as usize].load(Relaxed),
        unrecognised_count(),
        mode_text()
    );
}

/// Says the mode and starts the lines. Called once from `placement::start`,
/// before title code runs.
pub(super) fn start() {
    if !on() {
        return;
    }
    let p = parts();
    tracing::info!(
        "record side (LARP_RECORD_SIDE={}, parts {}): {}; a line once the world is up and every 5 s",
        mode_text(),
        parts_text(),
        match mode() {
            Mode::Report => "the title's frame threads are sorted and counted; nothing is changed".to_string(),
            Mode::Verify => "as report, with what 1 would set; nothing is changed".to_string(),
            _ => if p.priority {
                "render and recording threads at the job pools' level (highest), held there".to_string()
            } else {
                "no part of 1 is live (PARTS has neither priority nor reserve)".to_string()
            },
        }
    );
    if p.reserve {
        tracing::warn!(
            "record side: LARP_RECORD_SIDE_PARTS has reserve, but this port has no reserve (the record side's own \
             processors need placement's threads bound by class); priority only"
        );
    }
    let _ = std::thread::Builder::new().name("larp-record-side".into()).spawn(|| {
        let mut said = false;
        let mut last = std::time::Instant::now();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            if !said {
                // (Or, with nothing sorted as recording, 900 frames: the lines
                // then say loudly that the frame side is not sorted.)
                let frames = larp_gpu::frame::current();
                if (SEEN[Class::Recorder as usize].load(Relaxed) > 0 && frames >= 300) || frames >= 900 {
                    said = true;
                    last = std::time::Instant::now();
                    unsorted_warning();
                    tracing::info!("{}", line("world up"));
                }
                continue;
            }
            if last.elapsed() >= std::time::Duration::from_secs(5) {
                last = std::time::Instant::now();
                unsorted_warning();
                tracing::info!("{}", line("5 s"));
            }
        }
    });
}

// ------------------------------------------------------------ classes

/// A thread's class.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub(super) enum Class {
    Main,
    Render,
    Recorder,
    Submit,
    Pool0,
    Pool1,
    Pool3,
    PoolLow,
    Relay,
    Lander,
    Helper,
    /// A title thread of the trampoline with a known entry that is no frame
    /// thread (audio, watchdog, pollers, streaming, movies...).
    OtherTitle,
    /// A layer thread that runs title code (task queues, callbacks).
    TitleTask,
    /// A thread a title image creates with its own start (the crash handler,
    /// the movie library's).
    Direct,
    /// A trampoline thread whose entry is in no table, or a job worker of a
    /// pool number not known.
    Unknown,
    /// A layer frame thread with a name not known.
    LayerUnknown,
}

const CLASSES: [Class; 16] = [
    Class::Main,
    Class::Render,
    Class::Recorder,
    Class::Submit,
    Class::Pool0,
    Class::Pool1,
    Class::Pool3,
    Class::PoolLow,
    Class::Relay,
    Class::Lander,
    Class::Helper,
    Class::OtherTitle,
    Class::TitleTask,
    Class::Direct,
    Class::Unknown,
    Class::LayerUnknown,
];

impl Class {
    fn name(self) -> &'static str {
        match self {
            Class::Main => "main",
            Class::Render => "render",
            Class::Recorder => "recording",
            Class::Submit => "submit",
            Class::Pool0 => "pool0",
            Class::Pool1 => "pool1",
            Class::Pool3 => "pool3",
            Class::PoolLow => "low pool",
            Class::Relay => "relay",
            Class::Lander => "lander",
            Class::Helper => "layer helpers",
            Class::OtherTitle => "other title",
            Class::TitleTask => "layer-run title",
            Class::Direct => "title direct",
            Class::Unknown => "unrecognised title",
            Class::LayerUnknown => "unrecognised layer",
        }
    }

    /// The frame classes, always printed and checked for mixed priorities.
    fn frame(self) -> bool {
        (self as usize) <= Class::Helper as usize
    }

    fn unrecognised(self) -> bool {
        matches!(self, Class::Unknown | Class::LayerUnknown)
    }

    /// What `1`'s `priority` sets (relative to the process's class): the job
    /// pools' level, highest.
    fn mapped_priority(self) -> Option<i32> {
        matches!(self, Class::Render | Class::Recorder).then_some(THREAD_PRIORITY_HIGHEST)
    }
}
