//! Handing memory the process does not touch back to Windows
//! (`VICTORY_RAM_TRIM=census` or `soft`; off unless asked for).
//!
//! Ported from Darner (darner-hub d8a3dec, `crates/darner-gpu/src/ramtrim.rs`,
//! GPL-3.0-or-later), whose pipeline gate is KyleS98/VIctory-Neo's (commits
//! `87f89c5`, `18231b9`, `bbb0995`, `d9d2c3d`, GPL-3.0-or-later). Left out:
//! `whole` (the whole working set emptied at once: 17.5 -> 19.1 fps on a 5070
//! Ti with 31 GB, but a 2 s hitch each time), and the classes `own` and
//! `title` of `soft`, which need a page map this fork does not have. Added:
//! `census`, the pipeline library's file and deleted files left alone, and
//! pages taken by their own protection ([`takeable`]).
//!
//! **What this frees is RAM, not commit.** Pages are taken out of the
//! process's working set (`VirtualUnlock` of pages that are not locked). A
//! page taken out keeps its contents: a clean page of a file goes to the
//! standby list (free memory at once, and a read brings it back from there or
//! from the file). Only such pages are taken here. Commit charge (private
//! bytes, what the page file must back) does not move at all.
//!
//! - `census`: takes nothing. Once a minute a line says how much of the
//!   working set is (1) display-driver shader-cache files, (2) other
//!   read-only mapped files, (3) the rest, and what `soft` could take at most.
//!   It decides whether `soft` is worth trying: a PC that holds 25.9 GB in
//!   RAM and 27.0 GB private may have little of it in files.
//! - `soft`: the census too, and while free RAM is under a tenth of the PC's
//!   memory (3 to 8 GiB; `VICTORY_RAM_TRIM_FREE_MB`), or the working set over
//!   two fifths of it (6 to 20 GiB; `VICTORY_RAM_TRIM_SET_MB`), a few MB of
//!   cold file pages a frame (`VICTORY_RAM_TRIM_SLICE_MB`, default 4, 1 to 64;
//!   and at most 2 ms of work a frame), on a thread of its own woken once a
//!   frame. It goes on until free RAM is a gigabyte over the line and the
//!   working set an eighth under its line, or nothing cold is left. Classes,
//!   in order:
//!   1. `driver-cache`: mappings of the display driver's shader cache files
//!      (NVIDIA `*.nvph` and the `DXCache`/`GLCache` folders, AMD's
//!      `DxCache`/`DxcCache`, `D3DSCache`). Read while pipelines are made,
//!      then not until a new one is (Neo measured 13.1 GB of 40 cold here).
//!      Only after a minute with no pipeline made or loaded and none waiting.
//!   2. `mapped-file`: other mapped files, 1 MB or more. Not images
//!      (executables and libraries), not sections without a file (the page
//!      file backs them: those are data), not the pipeline library's file (it
//!      has its own trim, `pipeline::library::trim`), not deleted files. After
//!      10 s with no pipeline when the PC is short of RAM, a minute when only
//!      the working set is large.
//!
//!   What is "cold" is checked afterwards: when a range comes round again,
//!   what of it is in memory again was touched since. A range of which more
//!   than a quarter came back is left alone for 1, 2, 4 ... 16 rounds.
//!
//! **Never while the driver makes pipelines** ([`gate_open`]): Neo traced a
//! launch stall (the watchdog) to a Direct3D thread inside NVIDIA's
//! `NvMemMapStoragex.dll` holding the driver's lock while the pages of its
//! cache files, trimmed shortly before, came back.
//!
//! In both classes the view must be read-only ([`read_only_view`]), and of it
//! a page is taken only when `QueryWorkingSetEx` says it is resident, its own
//! protection is read-only, and it is not locked and not a large page. So a
//! page that was or may be written, a guarded one and a locked one stay, also
//! where an address found a minute ago is something else by now.
//!
//! A hard minimum working set (`VICTORY_KEEP_RAM_GB`) stops `soft` at that
//! size. With `soft`, every 600 frames a line: the working set at the last
//! line and now, the MB taken out by class, what came back, and the
//! milliseconds spent.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock};

use windows_sys::Win32::System::ProcessStatus::PSAPI_WORKING_SET_EX_INFORMATION;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
/// Console addresses lie below this; the host's allocations above
/// (`crate::procmem`).
const HOST: usize = 1 << 40;
const PAGE: usize = 4096;
/// Frames between two lines.
const EVERY: u64 = 600;
/// Mapped files under this size are left alone.
const SMALLEST: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Off,
    Census,
    Soft,
}

/// `VICTORY_RAM_TRIM`: `census` or `soft`; anything else (unset, `0`) off.
fn mode_of(spec: Option<&str>) -> Mode {
    match spec.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("census") => Mode::Census,
        Some("soft") => Mode::Soft,
        _ => Mode::Off,
    }
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| mode_of(std::env::var("VICTORY_RAM_TRIM").ok().as_deref()))
}

/// The two lines of a PC of `total` bytes: free memory under which it is
/// short, and the working set over which the process holds too much.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lines {
    short: u64,
    large: u64,
}

/// A tenth of the PC's memory (3 to 8 GiB) and two fifths (6 to 20 GiB), or
/// what is given in MB (`VICTORY_RAM_TRIM_FREE_MB`, `VICTORY_RAM_TRIM_SET_MB`).
fn lines(total: u64, free_mb: Option<u64>, set_mb: Option<u64>) -> Lines {
    Lines {
        short: free_mb.map_or((total / 10).clamp(3 * GIB, 8 * GIB), |mb| mb * MIB),
        large: set_mb.map_or((total / 5 * 2).clamp(6 * GIB, 20 * GIB), |mb| mb * MIB),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// Free RAM under the short line.
    Short,
    /// The working set over the large line.
    Large,
}

/// Whether the driver has been left alone long enough for `why`: 10 s when
/// short of memory, a minute for the process's size. `busy`: pipelines wait
/// to be made or a library call runs, which holds always.
fn gate_open(why: Why, quiet_ms: u64, busy: bool) -> bool {
    !busy && quiet_ms >= if why == Why::Short { 10_000 } else { 60_000 }
}

/// Whether trimming goes on (`armed`: it went on last time). It starts at a
/// line and stops a gigabyte of free memory over the short line and an eighth
/// under the large one; never at the hard minimum working set `floor`, if one
/// is set.
fn soft_wanted(lines: Lines, free: u64, working_set: u64, floor: Option<u64>, armed: bool) -> Option<Why> {
    if floor.is_some_and(|floor| working_set <= floor) {
        None
    } else if free < lines.short + if armed { GIB } else { 0 } {
        Some(Why::Short)
    } else if working_set >= if armed { lines.large - lines.large / 8 } else { lines.large } {
        Some(Why::Large)
    } else {
        None
    }
}

/// The classes of `soft`, in the order they are taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    DriverCache = 0,
    MappedFile = 1,
}
const CLASSES: usize = 2;
const CLASS_NAMES: [&str; CLASSES] = ["driver-cache", "mapped-file"];

/// Whether a class may be taken now: the driver's cache files only after a
/// minute with no pipeline whatever the reason, the rest by [`gate_open`].
fn class_open(class: Class, why: Why, quiet_ms: u64, busy: bool) -> bool {
    match class {
        Class::DriverCache => !busy && quiet_ms >= 60_000,
        Class::MappedFile => gate_open(why, quiet_ms, busy),
    }
}

/// Rounds a range is left alone after one in which `back` of the `taken`
/// bytes it lost last round had come back (`skipped`: the rounds it was left
/// alone the last time): more than a quarter back doubles it (1 to 16), less
/// starts again at none.
fn backoff(back: u64, taken: u64, skipped: u32) -> u32 {
    if taken > 0 && back.saturating_mul(4) > taken { (skipped * 2).clamp(1, 16) } else { 0 }
}

/// Whose a mapped file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum File {
    /// A display driver's shader cache.
    Driver,
    /// The host pipeline library's, or one that was deleted or replaced while
    /// it is mapped: pages of such a file can be lost once they leave memory
    /// (measured, the notes of `pipeline::library`).
    Kept,
    Other,
}

/// Whose the mapped file of that name is (a device path or a plain one).
fn file_of(name: &str) -> File {
    let lower = name.to_ascii_lowercase().replace('/', "\\");
    let file = lower.rsplit('\\').next().unwrap_or("");
    if file.starts_with("host-pipelines.") || lower.contains("\\$extend\\$deleted\\") {
        return File::Kept;
    }
    let driver = (file.len() > 5 && file.ends_with(".nvph"))
        || ["\\nvidia\\dxcache\\", "\\nvidia\\glcache\\", "\\amd\\dxcache\\", "\\amd\\dxccache\\", "\\d3dscache\\"]
            .iter()
            .any(|dir| lower.contains(dir));
    if driver { File::Driver } else { File::Other }
}

/// Whether nothing may have written a mapped-file region with that
/// protection: read-only views only, so no page of them is dirty.
fn read_only_view(protect: u32) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_GUARD, PAGE_NOCACHE, PAGE_READONLY, PAGE_WRITECOMBINE};
    protect & (PAGE_GUARD | PAGE_NOCACHE | PAGE_WRITECOMBINE) == 0 && matches!(protect & 0xff, PAGE_READONLY | PAGE_EXECUTE_READ)
}

/// What a region of a mapped file is to us.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    /// `soft` may take pages of it.
    Take(Class),
    /// It may have been written, or is guarded.
    Written(File),
    /// Left alone for another reason: [`File::Kept`], or small.
    Kept,
}

fn view_of(file: File, protect: u32, bytes: usize) -> View {
    match file {
        File::Kept => View::Kept,
        _ if !read_only_view(protect) => View::Written(file),
        File::Driver => View::Take(Class::DriverCache),
        File::Other if bytes >= SMALLEST => View::Take(Class::MappedFile),
        File::Other => View::Kept,
    }
}

/// The pages of a `QueryWorkingSetEx` answer that may be taken out: resident
/// (bit 0), of a read-only protection (bits 4 to 14), not locked (bit 22), not
/// large (bit 23).
fn takeable(flags: usize) -> bool {
    flags & 1 != 0 && read_only_view(((flags >> 4) & 0x7ff) as u32) && flags & (1 << 22) == 0 && flags & (1 << 23) == 0
}

/// Runs of takeable pages among `flags` (page `i` at `base + i * PAGE`), as
/// (first page, pages).
fn runs(flags: &[usize]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, f) in flags.iter().enumerate() {
        if takeable(*f) {
            match out.last_mut() {
                Some((first, n)) if *first + *n == i => *n += 1,
                _ => out.push((i, 1)),
            }
        }
    }
    out
}

// ---- figures for the line ----

/// Bytes taken out by class since the last line, what came back, us spent,
/// frames the pipeline gate held.
static TAKEN: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static BACK: AtomicU64 = AtomicU64::new(0);
static SPENT_US: AtomicU64 = AtomicU64::new(0);
static GATED: AtomicU64 = AtomicU64::new(0);

/// From the once-a-second sweep: the driver's quiet time and whether it is
/// busy, and what `soft` is to do.
static QUIET_MS: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicBool = AtomicBool::new(true);
/// `soft`: 0 nothing, 1 short, 2 large.
static WANT: AtomicU32 = AtomicU32::new(0);
/// [`crate::pipeline::made_so_far`] at the last sweep: a slice stops when it
/// moved.
static MADE_SEEN: AtomicU64 = AtomicU64::new(0);

/// The process's hard minimum working set in bytes, if one is set
/// (`VICTORY_KEEP_RAM_GB`).
fn hard_minimum() -> Option<u64> {
    use windows_sys::Win32::System::Memory::GetProcessWorkingSetSizeEx;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let (mut min, mut max, mut flags) = (0usize, 0usize, 0u32);
    // SAFETY: our own process and out pointers.
    let ok = unsafe { GetProcessWorkingSetSizeEx(GetCurrentProcess(), &mut min, &mut max, &mut flags) } != 0;
    (ok && flags & 1 != 0).then_some(min as u64)
}

fn the_lines(total: u64) -> Lines {
    static GIVEN: OnceLock<(Option<u64>, Option<u64>)> = OnceLock::new();
    let (free, set) = *GIVEN.get_or_init(|| {
        let mb = |k: &str| std::env::var(k).ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|v| *v > 0);
        (mb("VICTORY_RAM_TRIM_FREE_MB"), mb("VICTORY_RAM_TRIM_SET_MB"))
    });
    lines(total, free, set)
}

/// How long the display driver has been left alone, ms: since a host pipeline
/// was last made or loaded; 0 while one waits or a library call runs.
fn quiet(now: u64, busy: bool) -> u64 {
    static SINCE: AtomicU64 = AtomicU64::new(0);
    let made = crate::pipeline::made_so_far();
    if busy || MADE_SEEN.swap(made, Relaxed) != made || SINCE.load(Relaxed) == 0 {
        SINCE.store(now.max(1), Relaxed);
        return 0;
    }
    now.saturating_sub(SINCE.load(Relaxed))
}

/// Called by `crate::residency::refresh` (the sweep, about once a second)
/// with the PC's free and whole memory.
pub(crate) fn second(free: u64, total: u64) {
    let mode = mode();
    if mode == Mode::Off || total == 0 {
        return;
    }
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::coarse_ms().max(1);
    if now.saturating_sub(LAST.load(Relaxed)) < 900 {
        return;
    }
    LAST.store(now, Relaxed);
    census::start();
    if mode != Mode::Soft {
        return;
    }
    let lines = the_lines(total);
    let floor = hard_minimum();
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::info!(
            "RAM trim (VICTORY_RAM_TRIM=soft): file pages the process does not touch are handed back below {} MB free or above \
             {} MB held, never while pipelines are made; it frees RAM, not commit{}",
            lines.short / MIB,
            lines.large / MIB,
            floor.map_or(String::new(), |b| format!(
                "; a hard minimum working set of {} MB is set (VICTORY_KEEP_RAM_GB) and stops it there",
                b / MIB
            ))
        );
    }
    let busy = crate::pipeline::driver_busy();
    let quiet_ms = quiet(now, busy);
    BUSY.store(busy, Relaxed);
    QUIET_MS.store(quiet_ms, Relaxed);
    let armed = WANT.load(Relaxed) != 0;
    let want = soft_wanted(lines, free, crate::compilemem::process_memory().working, floor, armed);
    WANT.store(
        match want {
            None => 0,
            Some(Why::Short) => 1,
            Some(Why::Large) => 2,
        },
        Relaxed,
    );
    if want.is_some() {
        soft::start();
    }
}

/// Once a frame (the frame's end, any thread): wakes `soft`'s thread and says
/// the line every 600 frames.
pub(crate) fn frame(frame: u64) {
    if mode() != Mode::Soft {
        return;
    }
    if WANT.load(Relaxed) != 0 {
        soft::wake();
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    static SET_AT_LINE: AtomicU64 = AtomicU64::new(0);
    let next = NEXT.load(Relaxed);
    if next == 0 {
        NEXT.store(frame + EVERY, Relaxed);
        SET_AT_LINE.store(crate::compilemem::process_memory().working, Relaxed);
        return;
    }
    if frame < next || NEXT.compare_exchange(next, frame + EVERY, Relaxed, Relaxed).is_err() {
        return;
    }
    let set = crate::compilemem::process_memory().working;
    let before = SET_AT_LINE.swap(set, Relaxed);
    let taken: [u64; CLASSES] = std::array::from_fn(|k| TAKEN[k].swap(0, Relaxed));
    let classes = CLASS_NAMES.iter().zip(taken).map(|(n, b)| format!("{n} {}", b / MIB)).collect::<Vec<_>>().join(", ");
    tracing::info!(
        "RAM trim (VICTORY_RAM_TRIM=soft), frame {frame}: working set {} -> {} MB over 600 frames, {} MB free; taken out MB: \
         {classes}; came back {} MB; {} ms spent; held for pipelines {} times",
        before / MIB,
        set / MIB,
        crate::residency::physical_free() / MIB,
        BACK.swap(0, Relaxed) / MIB,
        SPENT_US.swap(0, Relaxed) / 1000,
        GATED.swap(0, Relaxed),
    );
}

/// Runs `work` on a thread of low priority, off the frame's cores.
fn low_thread(name: &'static str, work: fn()) {
    let spawned = std::thread::Builder::new().name(name.into()).spawn(move || {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        crate::cores::keep_off_the_frames_cores(name);
        // SAFETY: this thread's own priority.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        work();
    });
    if let Err(error) = spawned {
        tracing::warn!(%error, name, "no thread for the RAM trim");
    }
}

/// What `QueryWorkingSetEx` says of the `n` pages from page `first` on
/// (addresses over [`PAGE`]), into `info`; `false` if it says nothing.
fn ask(first: usize, n: usize, info: &mut Vec<PSAPI_WORKING_SET_EX_INFORMATION>) -> bool {
    use windows_sys::Win32::System::ProcessStatus::K32QueryWorkingSetEx;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    info.clear();
    info.extend((0..n).map(|i| PSAPI_WORKING_SET_EX_INFORMATION {
        VirtualAddress: ((first + i) * PAGE) as *mut _,
        ..Default::default()
    }));
    let bytes = size_of_val(info.as_slice()) as u32;
    // SAFETY: a sized buffer of the structures the query fills, our own
    // process; it reads nothing of the pages.
    n > 0 && unsafe { K32QueryWorkingSetEx(GetCurrentProcess(), info.as_mut_ptr().cast(), bytes) } != 0
}

/// The flags of one answer of [`ask`].
fn flags(entry: &PSAPI_WORKING_SET_EX_INFORMATION) -> usize {
    // SAFETY: the union's plain-integer view.
    unsafe { entry.VirtualAttributes.Flags }
}

/// Pages asked about at a time.
const ASKED: usize = 1024;

/// Takes the takeable pages of `[at, at + len)` out of the working set, up to
/// [`ASKED`] pages at a time. Returns the bytes found resident and taken.
/// `info`: a buffer kept between calls.
fn take_range(at: usize, len: usize, info: &mut Vec<PSAPI_WORKING_SET_EX_INFORMATION>) -> u64 {
    use windows_sys::Win32::System::Memory::VirtualUnlock;
    let last = (at + len).div_ceil(PAGE);
    let mut taken = 0u64;
    let mut page = at / PAGE;
    let mut found: Vec<usize> = Vec::with_capacity(ASKED);
    while page < last {
        let n = (last - page).min(ASKED);
        if ask(page, n, info) {
            found.clear();
            found.extend(info.iter().map(flags));
            for (p, count) in runs(&found) {
                // SAFETY: `VirtualUnlock` of pages that are not locked fails
                // (ERROR_NOT_LOCKED) and takes them out of the working set,
                // the documented way to do so; their contents stay. Locked
                // pages are not in a run. An address freed meanwhile only
                // makes the call fail.
                unsafe { VirtualUnlock(((page + p) * PAGE) as *const _, count * PAGE) };
                taken += (count * PAGE) as u64;
            }
        }
        page += n;
    }
    taken
}

/// The bytes of `[at, at + len)` in the working set. `pause` is called
/// between two askings.
fn resident_in(at: usize, len: usize, info: &mut Vec<PSAPI_WORKING_SET_EX_INFORMATION>, mut pause: impl FnMut()) -> u64 {
    let last = (at + len).div_ceil(PAGE);
    let mut page = at / PAGE;
    let mut there = 0u64;
    while page < last {
        let n = (last - page).min(ASKED);
        if ask(page, n, info) {
            there += info.iter().filter(|entry| flags(entry) & 1 != 0).count() as u64 * PAGE as u64;
        }
        page += n;
        pause();
    }
    there
}

/// The committed regions of mapped files at host addresses: address, bytes,
/// and what it is to us. Not images, not sections without a file.
fn mapped_views() -> Vec<(usize, usize, View)> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQuery};
    use windows_sys::Win32::System::ProcessStatus::K32GetMappedFileNameW;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let (library_at, library_len) = crate::pipeline::library_view();
    let mut out = Vec::new();
    let mut files: std::collections::HashMap<usize, Option<File>> = std::collections::HashMap::new();
    let mut at = HOST;
    let mut asked = 0u32;
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY (the loop): questions about our own address space.
    while unsafe { VirtualQuery(at as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } != 0 {
        let (base, bytes) = (info.BaseAddress as usize, info.RegionSize);
        if info.State == MEM_COMMIT && info.Type == MEM_MAPPED {
            // (None: no file, the page file's.)
            let file = *files.entry(info.AllocationBase as usize).or_insert_with(|| {
                let mut name = [0u16; 520];
                // SAFETY: our own process and a sized buffer.
                let n =
                    unsafe { K32GetMappedFileNameW(GetCurrentProcess(), base as *const _, name.as_mut_ptr(), name.len() as u32) } as usize;
                (n > 0).then(|| file_of(&String::from_utf16_lossy(&name[..n.min(name.len())])))
            });
            if let Some(file) = file {
                let library = base < library_at + library_len && library_at < base + bytes;
                out.push((base, bytes, view_of(if library { File::Kept } else { file }, info.Protect, bytes)));
            }
        }
        let Some(next) = base.checked_add(bytes.max(PAGE)) else { break };
        at = next;
        asked += 1;
        // Each question takes the address space's lock on its own; a pause now
        // and then lets the submitting thread's calls in.
        if asked.is_multiple_of(64) {
            std::thread::yield_now();
        }
    }
    out
}

/// What of the process's memory is in files, once a minute.
mod census {
    use super::*;

    const EVERY: std::time::Duration = std::time::Duration::from_secs(60);

    pub(super) fn start() {
        static STARTED: std::sync::Once = std::sync::Once::new();
        STARTED.call_once(|| low_thread("victory-ram-census", run));
    }

    fn run() {
        loop {
            std::thread::sleep(EVERY);
            line();
        }
    }

    /// Bytes in the working set, of the mapped files.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct Found {
        /// `soft` may take it, by [`Class`].
        pub(super) take: [u64; CLASSES],
        /// In views that may be written: the driver's caches, other files.
        pub(super) written: [u64; 2],
        /// Left alone ([`View::Kept`]).
        pub(super) kept: u64,
    }

    impl Found {
        pub(super) fn add(&mut self, view: View, bytes: u64) {
            match view {
                View::Take(class) => self.take[class as usize] += bytes,
                View::Written(File::Driver) => self.written[0] += bytes,
                View::Written(_) => self.written[1] += bytes,
                View::Kept => self.kept += bytes,
            }
        }

        /// (1) the driver's shader-cache files, (2) other read-only files,
        /// (3) the rest of a working set of `set` bytes.
        pub(super) fn parts(&self, set: u64) -> [u64; 3] {
            let driver = self.take[Class::DriverCache as usize] + self.written[0];
            let files = self.take[Class::MappedFile as usize];
            [driver, files, set.saturating_sub(driver + files)]
        }
    }

    fn line() {
        let began = std::time::Instant::now();
        let views = mapped_views();
        let mut found = Found::default();
        let mut info = Vec::with_capacity(ASKED);
        let mut asked = 0u32;
        for &(at, bytes, view) in &views {
            let there = resident_in(at, bytes, &mut info, || {
                asked += 1;
                // A question takes the working set's lock for its pages; a rest
                // after every few keeps the faults of the game's threads going.
                if asked.is_multiple_of(8) {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            });
            found.add(view, there);
        }
        let process = crate::compilemem::process_memory();
        let [driver, files, rest] = found.parts(process.working);
        tracing::info!(
            "RAM census (VICTORY_RAM_TRIM): working set {} MB = driver shader-cache files {} MB ({} of it in views that may be \
             written) + other read-only mapped files {} MB + the rest {} MB; of the rest, in mapped files that may be written {} MB, \
             in the pipeline library's file, deleted and small files {} MB. 'soft' may take at most {} MB. Private {} MB, the PC has \
             {} MB free; {} regions of mapped files, {} ms to look",
            process.working / MIB,
            driver / MIB,
            found.written[0] / MIB,
            files / MIB,
            rest / MIB,
            found.written[1] / MIB,
            found.kept / MIB,
            found.take.iter().sum::<u64>() / MIB,
            process.private / MIB,
            crate::residency::physical_free() / MIB,
            views.len(),
            began.elapsed().as_millis(),
        );
    }
}

/// `soft`'s thread and its list of ranges.
mod soft {
    use super::*;

    struct Wake {
        frames: Mutex<u64>,
        moved: Condvar,
    }
    static WAKE: Wake = Wake { frames: Mutex::new(0), moved: Condvar::new() };

    pub(super) fn start() {
        static STARTED: std::sync::Once = std::sync::Once::new();
        STARTED.call_once(|| low_thread("victory-ram-trim", run));
    }

    pub(super) fn wake() {
        if let Ok(mut n) = WAKE.frames.try_lock() {
            *n += 1;
            WAKE.moved.notify_one();
        }
    }

    fn slice_bytes() -> u64 {
        static SLICE: OnceLock<u64> = OnceLock::new();
        *SLICE.get_or_init(|| {
            std::env::var("VICTORY_RAM_TRIM_SLICE_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(4).clamp(1, 64) * MIB
        })
    }
    const SLICE_TIME: std::time::Duration = std::time::Duration::from_millis(2);
    /// A list is made again after this long.
    const LIST_MS: u64 = 60_000;

    #[derive(Clone, Copy)]
    struct Range {
        at: usize,
        len: usize,
        class: Class,
        /// Where the next piece starts.
        done: usize,
        /// Resident bytes found (and taken) in this range this round.
        found: u64,
    }

    #[derive(Default, Clone, Copy)]
    struct Past {
        /// What was taken of the range the last round it was gone through.
        taken: u64,
        /// Rounds left to leave it alone, and the rounds of the last time.
        skip: u32,
        skipped: u32,
    }

    #[derive(Default)]
    struct State {
        list: Vec<Range>,
        at: usize,
        /// When the list was made (`crate::host::coarse_ms`; 0: none yet).
        made_at: u64,
        past: std::collections::HashMap<(usize, u8), Past>,
        info: Vec<PSAPI_WORKING_SET_EX_INFORMATION>,
    }

    fn run() {
        let mut state = State::default();
        let mut seen = 0u64;
        loop {
            {
                let frames = WAKE.frames.lock().unwrap_or_else(|e| e.into_inner());
                let (frames, _) = WAKE
                    .moved
                    .wait_timeout_while(frames, std::time::Duration::from_secs(1), |n| *n == seen)
                    .unwrap_or_else(|e| e.into_inner());
                if *frames == seen {
                    continue;
                }
                seen = *frames;
            }
            let why = match WANT.load(Relaxed) {
                1 => Why::Short,
                2 => Why::Large,
                _ => continue,
            };
            let (quiet_ms, busy) = (QUIET_MS.load(Relaxed), BUSY.load(Relaxed));
            // (The driver's cache files need more: [`class_open`].)
            if !gate_open(why, quiet_ms, busy) {
                GATED.fetch_add(1, Relaxed);
                continue;
            }
            let began = std::time::Instant::now();
            slice(&mut state, why, quiet_ms, busy);
            SPENT_US.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        }
    }

    fn slice(state: &mut State, why: Why, quiet_ms: u64, busy: bool) {
        let began = std::time::Instant::now();
        let now = crate::host::coarse_ms().max(1);
        // (A list gone through waits for its minute: the walk of the address
        // space is the dear part, and Darner's, made again at once, ran every
        // other frame where little is mapped.)
        if state.made_at == 0 || now.saturating_sub(state.made_at) >= LIST_MS {
            close_round(state);
            make_list(state);
            state.made_at = now;
            // The list's walk is this frame's work.
            return;
        }
        let made = MADE_SEEN.load(Relaxed);
        let budget = slice_bytes();
        let mut taken = 0u64;
        while state.at < state.list.len() && taken < budget && began.elapsed() < SLICE_TIME {
            // A pipeline made or loaded since the sweep looked, or one waiting,
            // loading or compiling on any thread now: stop at once. (`busy` is
            // the sweep's, a second old. A call that starts inside this piece
            // is seen at the next one.)
            if crate::pipeline::made_so_far() != made || crate::pipeline::driver_busy() {
                GATED.fetch_add(1, Relaxed);
                return;
            }
            let range = &mut state.list[state.at];
            let key = (range.at, range.class as u8);
            if !class_open(range.class, why, quiet_ms, busy) || state.past.get(&key).is_some_and(|p| p.skip > 0) {
                state.at += 1;
                continue;
            }
            let piece = (range.len - range.done).min(4 << 20);
            let got = take_range(range.at + range.done, piece, &mut state.info);
            range.done += piece;
            range.found += got;
            taken += got;
            TAKEN[range.class as usize].fetch_add(got, Relaxed);
            if range.done >= range.len {
                state.at += 1;
            }
        }
    }

    /// The end of a round: what came back of each range gone through is what it
    /// had in memory again, of what was taken last round.
    fn close_round(state: &mut State) {
        let mut seen = std::collections::HashSet::new();
        for range in &state.list {
            let key = (range.at, range.class as u8);
            seen.insert(key);
            let past = state.past.entry(key).or_default();
            if past.skip > 0 {
                past.skip -= 1;
                continue;
            }
            if range.done < range.len {
                continue;
            }
            // `found` this round is what was in memory again, of `taken` last
            // round (the first round: nothing known yet).
            if past.taken > 0 {
                BACK.fetch_add(range.found.min(past.taken), Relaxed);
                let skip = backoff(range.found, past.taken, past.skipped);
                past.skip = skip;
                if skip > 0 {
                    past.skipped = skip;
                }
            }
            past.taken = range.found;
        }
        state.past.retain(|k, _| seen.contains(k));
    }

    /// A new list: the read-only mapped files at host addresses, the driver's
    /// caches first.
    fn make_list(state: &mut State) {
        let range = |at: usize, len: usize, class: Class| Range { at, len, class, done: 0, found: 0 };
        let mut list: Vec<Range> = mapped_views()
            .into_iter()
            .filter_map(|(at, len, view)| match view {
                View::Take(class) => Some(range(at, len, class)),
                View::Written(_) | View::Kept => None,
            })
            .collect();
        list.sort_by_key(|r| (r.class as u8, r.at));
        state.list = list;
        state.at = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{
        PAGE_EXECUTE_READ, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY,
    };

    #[test]
    fn the_mode_is_named() {
        assert_eq!(mode_of(None), Mode::Off);
        assert_eq!(mode_of(Some("")), Mode::Off);
        assert_eq!(mode_of(Some("0")), Mode::Off);
        assert_eq!(mode_of(Some("1")), Mode::Off);
        // (Darner's third mode is left out.)
        assert_eq!(mode_of(Some("whole")), Mode::Off);
        assert_eq!(mode_of(Some(" Census ")), Mode::Census);
        assert_eq!(mode_of(Some("soft")), Mode::Soft);
    }

    #[test]
    fn the_lines_follow_the_pcs_memory() {
        assert_eq!(lines(32 * GIB, None, None), Lines { short: 32 * GIB / 10, large: 32 * GIB / 5 * 2 });
        assert_eq!(lines(16 * GIB, None, None), Lines { short: 3 * GIB, large: 16 * GIB / 5 * 2 });
        assert_eq!(lines(8 * GIB, None, None), Lines { short: 3 * GIB, large: 6 * GIB });
        assert_eq!(lines(128 * GIB, None, None), Lines { short: 8 * GIB, large: 20 * GIB });
        assert_eq!(lines(64 * GIB, Some(5000), Some(12000)), Lines { short: 5000 * MIB, large: 12000 * MIB });
    }

    #[test]
    fn nothing_while_pipelines_are_made() {
        // Busy: never, however long ago the last one was made.
        assert!(!gate_open(Why::Short, 600_000, true) && !gate_open(Why::Large, 600_000, true));
        // Short: after 10 s quiet; the size: after a minute.
        assert!(!gate_open(Why::Short, 9_999, false) && gate_open(Why::Short, 10_000, false));
        assert!(!gate_open(Why::Large, 59_999, false) && gate_open(Why::Large, 60_000, false));
        // The driver's cache files: a minute, whatever the reason; the rest by the gate.
        assert!(!class_open(Class::DriverCache, Why::Short, 59_999, false));
        assert!(class_open(Class::DriverCache, Why::Short, 60_000, false));
        assert!(!class_open(Class::DriverCache, Why::Large, 600_000, true));
        assert!(class_open(Class::MappedFile, Why::Short, 10_000, false));
        assert!(!class_open(Class::MappedFile, Why::Large, 10_000, false));
        assert!(!class_open(Class::MappedFile, Why::Short, 600_000, true));
    }

    #[test]
    fn soft_goes_on_past_the_line_it_started_at() {
        let l = lines(32 * GIB, None, None);
        assert_eq!(soft_wanted(l, l.short - 1, 0, None, false), Some(Why::Short));
        assert_eq!(soft_wanted(l, l.short, 0, None, false), None);
        // Once on: until a gigabyte over the short line.
        assert_eq!(soft_wanted(l, l.short + GIB - 1, 0, None, true), Some(Why::Short));
        assert_eq!(soft_wanted(l, l.short + GIB, 0, None, true), None);
        // And an eighth under the large line.
        assert_eq!(soft_wanted(l, 16 * GIB, l.large, None, false), Some(Why::Large));
        assert_eq!(soft_wanted(l, 16 * GIB, l.large - 1, None, false), None);
        assert_eq!(soft_wanted(l, 16 * GIB, l.large - 1, None, true), Some(Why::Large));
        assert_eq!(soft_wanted(l, 16 * GIB, l.large - l.large / 8 - 1, None, true), None);
        // At the hard minimum working set (`VICTORY_KEEP_RAM_GB`): not at all.
        assert_eq!(soft_wanted(l, GIB, 20 * GIB, Some(20 * GIB), true), None);
        assert_eq!(soft_wanted(l, GIB, 20 * GIB + 1, Some(20 * GIB), true), Some(Why::Short));
    }

    #[test]
    fn a_range_that_comes_back_is_left_alone_longer() {
        // Nothing known, or little back: none.
        assert_eq!(backoff(0, 0, 0), 0);
        assert_eq!(backoff(100, 400, 0), 0);
        // More than a quarter back: 1, 2, 4 ... 16 rounds.
        assert_eq!(backoff(101, 400, 0), 1);
        assert_eq!(backoff(400, 400, 1), 2);
        assert_eq!(backoff(400, 400, 8), 16);
        assert_eq!(backoff(400, 400, 16), 16);
        // Cold again: back to none.
        assert_eq!(backoff(0, 400, 16), 0);
    }

    #[test]
    fn files_are_told_apart() {
        assert_eq!(file_of(r"\Device\HarddiskVolume3\Users\x\AppData\Local\NVIDIA\DXCache\0011223344556677.nvph"), File::Driver);
        assert_eq!(file_of("0011223344556677.NVPH"), File::Driver);
        assert_eq!(file_of(r"\Device\HarddiskVolume3\Users\x\AppData\Local\AMD\DxcCache\abc.parc"), File::Driver);
        assert_eq!(file_of(r"\Device\HarddiskVolume3\Users\x\AppData\Local\D3DSCache\x\y.idx"), File::Driver);
        assert_eq!(file_of(r"\Device\HarddiskVolume3\a.nvph\data.bin"), File::Other);
        assert_eq!(file_of(".nvph"), File::Other);
        assert_eq!(file_of(""), File::Other);
        // The pipeline library's file, and one deleted or replaced while mapped.
        assert_eq!(file_of(r"\Device\HarddiskVolume3\cache\host-pipelines.bin"), File::Kept);
        assert_eq!(file_of(r"\Device\HarddiskVolume3\cache\host-pipelines.next"), File::Kept);
        assert_eq!(file_of(r"\Device\HarddiskVolume3\$Extend\$Deleted\001A0000000B1C2D7E8F9A0B"), File::Kept);
        assert_eq!(file_of(r"\Device\HarddiskVolume3\$Extend\$Deleted\x.nvph"), File::Kept);
    }

    #[test]
    fn only_read_only_views_are_taken() {
        assert!(read_only_view(PAGE_READONLY) && read_only_view(PAGE_EXECUTE_READ));
        for other in [PAGE_READWRITE, PAGE_WRITECOPY, PAGE_NOACCESS, PAGE_READONLY | PAGE_GUARD, 0] {
            assert!(!read_only_view(other), "{other:#x}");
        }
        assert_eq!(view_of(File::Driver, PAGE_READONLY, PAGE), View::Take(Class::DriverCache));
        assert_eq!(view_of(File::Driver, PAGE_READWRITE, 64 << 20), View::Written(File::Driver));
        assert_eq!(view_of(File::Other, PAGE_READONLY, SMALLEST), View::Take(Class::MappedFile));
        assert_eq!(view_of(File::Other, PAGE_READONLY, SMALLEST - PAGE), View::Kept);
        assert_eq!(view_of(File::Other, PAGE_READWRITE, 64 << 20), View::Written(File::Other));
        assert_eq!(view_of(File::Other, PAGE_READONLY | PAGE_GUARD, 64 << 20), View::Written(File::Other));
        assert_eq!(view_of(File::Kept, PAGE_READONLY, 64 << 20), View::Kept);
        assert_eq!(view_of(File::Kept, PAGE_READWRITE, 64 << 20), View::Kept);
    }

    /// The three parts of the census add up to the working set, the driver's
    /// files whole, whether they may be written or not.
    #[test]
    fn the_census_parts_are_the_working_set() {
        let mut found = census::Found::default();
        found.add(View::Take(Class::DriverCache), 5);
        found.add(View::Written(File::Driver), 7);
        found.add(View::Take(Class::MappedFile), 11);
        found.add(View::Written(File::Other), 13);
        found.add(View::Kept, 17);
        assert_eq!(found, census::Found { take: [5, 11], written: [7, 13], kept: 17 });
        assert_eq!(found.parts(100), [12, 11, 77]);
        // (Pages come and go while it is taken.)
        assert_eq!(found.parts(20), [12, 11, 0]);
    }

    #[test]
    fn only_resident_unlocked_small_read_only_pages_are_taken() {
        let (valid, locked, large) = (1usize, 1usize << 22, 1usize << 23);
        let of = |protect: u32| valid | (protect as usize) << 4;
        let read = of(PAGE_READONLY);
        // (A share count, the shared bit and a node beside them.)
        assert!(takeable(read) && takeable(of(PAGE_EXECUTE_READ)) && takeable(read | 0xe | 1 << 15 | 1 << 16));
        assert!(!takeable(read & !1) && !takeable(read | locked) && !takeable(read | large));
        assert!(!takeable(of(PAGE_READWRITE)) && !takeable(of(PAGE_WRITECOPY)) && !takeable(of(PAGE_READONLY | PAGE_GUARD)));
        assert_eq!(runs(&[read, read, 0, read | locked, read, read, read | large]), vec![(0, 2), (4, 2)]);
        assert_eq!(runs(&[of(PAGE_READWRITE); 4]), vec![]);
        assert_eq!(runs(&[]), vec![]);
    }

    /// What the kernel does with pages taken out this way: a mapped read-only
    /// file leaves memory and reads back the same, and a locked page of it is
    /// left, and left locked.
    #[test]
    fn a_read_only_file_leaves_memory_and_reads_back_but_for_a_locked_page() {
        use std::io::Write;
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, UnmapViewOfFile, VirtualLock, VirtualUnlock,
        };
        const PAGES: usize = 512;
        let len = PAGES * PAGE;
        let bytes: Vec<u8> = (0..len).map(|i| (i * 7 + i / PAGE) as u8).collect();
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&bytes).unwrap();
        let mut info = Vec::new();
        // SAFETY: a view of our own file, used only here.
        unsafe {
            let section = CreateFileMappingW(file.as_raw_handle(), std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null());
            assert!(!section.is_null());
            let view = MapViewOfFile(section, FILE_MAP_READ, 0, 0, len);
            CloseHandle(section);
            assert!(!view.Value.is_null());
            let at = view.Value as usize;
            let seen = std::slice::from_raw_parts(at as *const u8, len);
            assert!(seen == bytes, "the file's bytes");
            // Page 3 locked: left in.
            assert!(VirtualLock((at + 3 * PAGE) as *const _, PAGE) != 0);
            // (Windows may take some itself on a PC short of memory.)
            assert!(resident_in(at, len, &mut info, || ()) > len as u64 / 2);
            let taken = take_range(at, len, &mut info);
            assert!(taken > 0 && taken <= (len - PAGE) as u64, "{taken}");
            assert_eq!(resident_in(at + 3 * PAGE, PAGE, &mut info, || ()), PAGE as u64, "the locked page is there");
            assert!(resident_in(at, len, &mut info, || ()) < len as u64 / 2, "most of the file left the working set");
            assert!(seen == bytes, "the same bytes come back");
            assert!(VirtualUnlock((at + 3 * PAGE) as *const _, PAGE) != 0, "the locked page stayed locked");
            UnmapViewOfFile(view);
        }
    }

    /// Memory that may be written is not touched, whatever the list says.
    #[test]
    fn written_memory_is_left_alone() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, VirtualAlloc, VirtualFree};
        let len = 64 * PAGE;
        let mut info = Vec::new();
        // SAFETY: memory of our own, used only here.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).cast::<u8>();
            assert!(!at.is_null());
            for i in 0..len {
                *at.add(i) = (i * 7) as u8;
            }
            assert_eq!(take_range(at as usize, len, &mut info), 0);
            for i in 0..len {
                assert_eq!(*at.add(i), (i * 7) as u8);
            }
            VirtualFree(at.cast(), 0, MEM_RELEASE);
        }
    }
}
