//! The performance panel, in a corner of the output: the title's frame rate and frame time over
//! the last second (with the rate frame generation presents at, while it runs, in brackets after
//! the title's) and a graph of the last frames' times, the same pair for the slowest hundredth and
//! thousandth of the last minute's frames and for its longest frame, how busy the card is and what
//! a frame copies, how busy the processors are (this process and the whole PC), the process's and
//! the card's memory (the card's as use / the limit of the kept textures / budget), what of the
//! card's memory each of the layer's pools holds
//! (`crate::hostmem`), the host pipelines made and being made, and the draws, dispatches and
//! indirect executions dropped and the shaders translated since the start. F9 (`larp_hle`'s
//! gameinput) goes through its sizes: small (one line painted by [`super::painted`]: the rate, the
//! frame time and the 1 % low), monitor (frame times and output), medium (diagnostics) and off.
//! Shown from the start with `LARP_PERF_OVERLAY` (`mini`, `monitor`, or `1` or `medium`). The settings menu shows
//! beside it.
//!
//! Hidden, a present reads one atomic here (and, at most every 50 ms, F9: [`poll_key`]). Shown, each of the title's frames at the host's present
//! notes its time ([`frame`]), and four times a second the panel is made anew from counts kept
//! elsewhere: atomics, the frame line's per-second figures ([`second`]) and the system's memory
//! queries; no lock of the submission path is taken.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

pub(crate) mod monitor;

/// The configured host virtual key for the performance overlay. The default
/// is F9; zero disables the shortcut and leaves the key to the game.
static PANEL_KEY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0x78);

/// The key read by [`poll_key`] and by `larp_hle`'s gameinput.
pub fn panel_key() -> u8 {
    PANEL_KEY.load(Ordering::Relaxed)
}

/// Changes the overlay key live. A key held across the change must be
/// released before it can cycle the panel again.
pub fn set_panel_key(vk: u8) {
    if PANEL_KEY.swap(vk, Ordering::AcqRel) != vk {
        RELEASE_FIRST.store(vk != 0, Ordering::Release);
    }
}

/// Set when the configured key changed: the next held state primes the edge
/// without toggling, and clears once the key is seen released.
static RELEASE_FIRST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether `vk` is the configured overlay shortcut (off means no key).
pub fn is_panel_key(vk: u8) -> bool {
    vk != 0 && vk == panel_key()
}

/// F9 keeps the compact readout first. Turning off the monitor restores
/// the original three choices, including the original names in settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Off = 0,
    Small = 1,
    Monitor = 2,
    Medium = 3,
}

impl Size {
    pub fn of(n: u32) -> Size {
        let order = cycle(monitor::enabled());
        order[n as usize % order.len()]
    }

    fn index(self, order: &[Self]) -> u32 {
        order.iter().position(|&s| s == self).unwrap_or(1) as u32
    }

    pub(super) fn painted(self) -> bool {
        matches!(self, Self::Small | Self::Monitor)
    }
}

fn cycle(enabled: bool) -> &'static [Size] {
    if enabled {
        &[Size::Off, Size::Small, Size::Monitor, Size::Medium]
    } else {
        &[Size::Off, Size::Small, Size::Medium]
    }
}

pub(super) fn guide() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_F9_GUIDE", "F9 pacing, frame generation status and quick hide")
}

fn initial_size(value: &str, guided: bool) -> Size {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" => Size::Off,
        "mini" | "small" => Size::Small,
        "compact" if guided => Size::Small,
        "monitor" => Size::Monitor,
        _ => Size::Medium,
    }
}

/// Presses of F9 so far (see [`Size::of`]), with the environment's start
/// size; [`UNREAD`] until the environment was read.
static TOGGLES: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;

/// [`TOGGLES`], read from the environment the first time.
fn toggles() -> u32 {
    let t = TOGGLES.load(Ordering::Acquire);
    if t != UNREAD {
        return t;
    }
    let start = initial_size(&std::env::var("LARP_PERF_OVERLAY").unwrap_or_default(), guide());
    let index = start.index(cycle(monitor::enabled()));
    let _ = TOGGLES.compare_exchange(UNREAD, index, Ordering::AcqRel, Ordering::Acquire);
    TOGGLES.load(Ordering::Acquire)
}

/// The panel's size now.
pub fn size() -> Size {
    Size::of(toggles())
}

/// Whether the performance overlay key is held, as last seen.
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Whether the F10 settings menu is open (used by [`poll_key`] so Page Up /
/// Page Down tab navigation never toggles the performance overlay).
static MENU_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Updates whether the settings menu is open (called by `larp_hle`'s input path).
pub fn set_menu_open(open: bool) {
    MENU_OPEN.store(open, Ordering::Relaxed);
}

/// The edge rule for [`key`] and [`prime`]: `(toggle, new_release_first)`.
/// A configured key change primes the held state without toggling until the
/// key has been released once.
pub fn edge_action(enabled: bool, release_first: bool, held_before: bool, held_now: bool) -> (bool, bool) {
    if !enabled {
        return (false, false);
    }
    if release_first {
        return (false, held_now);
    }
    (!held_before && held_now, false)
}

fn apply_key(held: bool, allow_toggle: bool) {
    let enabled = panel_key() != 0;
    let release_first = RELEASE_FIRST.load(Ordering::Acquire);
    let next_held = if enabled { held } else { false };
    let before = HELD.swap(next_held, Ordering::AcqRel);
    let (mut toggle, next_release) = edge_action(enabled, release_first, before, held);
    if !allow_toggle {
        toggle = false;
    }
    RELEASE_FIRST.store(next_release, Ordering::Release);
    if toggle {
        trigger();
    }
}

/// The overlay key seen held or not (by the title's input or by [`poll_key`]):
/// a press shows the next size.
pub fn key(held: bool) {
    apply_key(held, true);
}

/// Updates the key state without cycling the panel (used while F10 keeps
/// Page Up / Page Down as its tab keys).
pub fn prime(held: bool) {
    apply_key(held, false);
}

fn trigger() {
    // Only query modifiers on the overlay key edge. A pad chord still cycles normally.
    let down = |vk| {
        // SAFETY: VK_SHIFT or VK_CONTROL, a plain key state query.
        (unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk) }) < 0
    };
    match shortcut(guide(), down(0x10), down(0x11)) {
        Shortcut::Cycle => toggle(),
        Shortcut::Hide => quick_hide(),
        Shortcut::Reset => {
            // Keep the view and last quick-hide selection. Reset both
            // histories under the same lock order as a size change.
            let mut held = sampler::lock();
            *held = None;
            super::painted::sized(Size::Off);
        }
    }
}

#[test]
fn key_edges_prime_across_live_changes_and_off_disables() {
    assert_eq!(edge_action(false, false, false, true), (false, false));
    assert_eq!(edge_action(true, false, false, true), (true, false));
    assert_eq!(edge_action(true, false, true, true), (false, false));
    assert_eq!(edge_action(true, false, true, false), (false, false));
    // The first state after a key change never toggles, even if held.
    assert_eq!(edge_action(true, true, false, true), (false, true));
    assert_eq!(edge_action(true, true, true, true), (false, true));
    // Release clears the prime; the next press toggles.
    assert_eq!(edge_action(true, true, true, false), (false, false));
    assert_eq!(edge_action(true, false, false, true), (true, false));
}

#[derive(Debug, PartialEq, Eq)]
enum Shortcut {
    Cycle,
    Hide,
    Reset,
}

fn shortcut(guide: bool, shift: bool, ctrl: bool) -> Shortcut {
    match (guide, shift, ctrl) {
        (true, true, _) => Shortcut::Hide,
        (true, false, true) => Shortcut::Reset,
        _ => Shortcut::Cycle,
    }
}

#[test]
fn reset_shortcut_does_not_intercept_quick_hide_or_legacy_cycle() {
    for shift in [false, true] {
        for ctrl in [false, true] {
            assert_eq!(shortcut(false, shift, ctrl), Shortcut::Cycle);
        }
    }
    assert_eq!(shortcut(true, false, false), Shortcut::Cycle);
    assert_eq!(shortcut(true, true, false), Shortcut::Hide);
    assert_eq!(shortcut(true, false, true), Shortcut::Reset);
    assert_eq!(shortcut(true, true, true), Shortcut::Hide);
}

fn quick_target(current: Size, saved: u32, order: &[Size]) -> (Size, u32) {
    if current != Size::Off {
        (Size::Off, current.index(order))
    } else {
        let previous = order.get(saved as usize).copied().filter(|s| *s != Size::Off);
        let first = if order.contains(&Size::Monitor) { Size::Monitor } else { Size::Small };
        (previous.unwrap_or(first), saved)
    }
}

fn quick_hide() {
    static SAVED: AtomicU32 = AtomicU32::new(0);
    let (next, saved) = quick_target(size(), SAVED.load(Ordering::Relaxed), cycle(monitor::enabled()));
    SAVED.store(saved, Ordering::Relaxed);
    set_size(next);
}

#[test]
fn compact_alias_and_shift_f9_restore_the_view_without_changing_the_cycle() {
    assert_eq!(initial_size(" Compact ", true), Size::Small);
    assert_eq!(initial_size("compact", false), Size::Medium);
    assert_eq!(initial_size("detail", true), Size::Medium);
    for enabled in [true, false] {
        let order = cycle(enabled);
        assert_eq!(quick_target(Size::Off, 0, order).0, if enabled { Size::Monitor } else { Size::Small });
        for &view in &order[1..] {
            let (off, save) = quick_target(view, 0, order);
            assert_eq!(off, Size::Off);
            assert_eq!(quick_target(off, save, order).0, view);
        }
    }
}

/// The overlay key read while the game's window has the focus, at most every [`POLL_EVERY_MS`]: the title does not
/// poll its input at every moment (at the start, while it loads), and a press then was lost. (A
/// press is held for longer than that, and the queries are system calls: not made at each present.)
fn poll_key() {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1;
    let last = LAST.load(Ordering::Relaxed);
    if last != 0 && now - last < POLL_EVERY_MS {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    let vk = panel_key();
    if vk == 0 {
        key(false);
        return;
    }
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0u32;
    // SAFETY: plain queries of the foreground window and the key's state.
    let ours = unsafe {
        let window = GetForegroundWindow();
        !window.is_invalid() && GetWindowThreadProcessId(window, Some(&mut pid)) != 0 && pid == std::process::id()
    };
    if ours {
        // SAFETY: as above.
        let held = unsafe { GetAsyncKeyState(i32::from(vk)) } as u16 & 0x8000 != 0;
        if MENU_OPEN.load(Ordering::Relaxed) && matches!(vk, 0x21 | 0x22) {
            prime(held);
        } else {
            key(held);
        }
    }
}

/// The time between two readings of the overlay key by [`poll_key`].
const POLL_EVERY_MS: u64 = 50;

/// The next size: small, medium, off, and small again.
pub fn toggle() {
    toggles();
    // Under the sampler's lock, so that a panel being made as it is hidden
    // is not shown after.
    let _sampler = sampler::lock();
    let now = Size::of(TOGGLES.fetch_add(1, Ordering::AcqRel).wrapping_add(1));
    if now == Size::Off {
        super::hide_corner();
    }
    super::painted::sized(now);
}

/// Shows the panel at `size` from now on (the settings menu): as F9 would after enough presses.
pub fn set_size(size: Size) {
    toggles();
    let _sampler = sampler::lock();
    let t = TOGGLES.load(Ordering::Acquire);
    let order = cycle(monitor::enabled());
    let count = order.len() as u32;
    let ahead = (size.index(order) + count - t % count) % count;
    if ahead == 0 {
        return;
    }
    TOGGLES.store(t + ahead, Ordering::Release);
    if size == Size::Off {
        super::hide_corner();
    }
    super::painted::sized(Size::of(t + ahead));
}

/// Sessions of the panel so far: one more each time it shows after being off, so that its history
/// starts anew then but not from size to size.
fn session(t: u32) -> u32 {
    t / cycle(monitor::enabled()).len() as u32
}

#[test]
fn monitor_adds_one_step_and_leaves_legacy_settings_selectable() {
    for enabled in [true, false] {
        let order = cycle(enabled);
        assert_eq!(order[0], Size::Off);
        assert_eq!(order[1], Size::Small);
        assert_eq!(order.last(), Some(&Size::Medium));
        assert_eq!(order.contains(&Size::Monitor), enabled);
        for &size in order {
            assert_eq!(order[size.index(order) as usize], size);
        }
    }
    assert_eq!(Size::Monitor.index(cycle(false)), 1);
}

/// Target frames per rendered frame (0 with generation off) and whether AMD is active.
/// Streamline reports its extra presents via `presented_more`, the same counter as NGX.
pub(super) fn generation() -> (u32, bool) {
    match crate::dlssfg::running() {
        Some(g) => (crate::dlssfg::generated_each() + 1, matches!(g, crate::dlssfg::Generator::Fsr)),
        None => (0, false),
    }
}

/// Swap chain presents so far, on either path (the title's frames, and
/// frame generation's own with them).
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// Frames shown by a present beyond the one it was given: those frame
/// generation adds to it.
pub(crate) fn presented_more(n: u64) {
    PRESENTS.fetch_add(n, Ordering::Relaxed);
}

/// The frame line's figures of its last second, as f32 bits (NaN before
/// the first): the card's busy share in percent (NaN too while it is not
/// known), and the megabytes of title memory a frame copied.
static BUSY: AtomicU32 = AtomicU32::new(u32::MAX);
static COPIED: AtomicU32 = AtomicU32::new(u32::MAX);

/// The frame line's figures of the second just counted (`host`'s meter).
pub(crate) fn second(busy_percent: f64, copied_mb: f64) {
    BUSY.store(
        (busy_percent as f32).to_bits(),
        Ordering::Relaxed,
    );
    COPIED.store((copied_mb as f32).to_bits(), Ordering::Relaxed);
}

/// CPU use over the last second or more: this process's and the whole PC's,
/// in percent of all the PC's logical processors, and the busiest thread of
/// this process, in percent of one processor (near 100% that thread is what
/// holds the frame rate back). `None` until two readings a second apart.
pub(super) fn cpu_percent() -> Option<(f32, f32, f32)> {
    use std::sync::Mutex;
    use std::time::Instant;

    /// One reading: when, this process's kernel + user time, and the PC's
    /// idle and kernel + user time (all in 100 ns units).
    #[derive(Clone, Copy)]
    struct Reading {
        at: Instant,
        process: u64,
        idle: u64,
        total: u64,
    }
    /// The last reading, the figures of the last full second, and each
    /// thread's kernel + user time at the last reading.
    static LAST: Mutex<(
        Option<Reading>,
        Option<(f32, f32, f32)>,
        Vec<(u32, u64)>,
    )> = Mutex::new((None, None, Vec::new()));

    /// Each thread of this process: its id and kernel + user time.
    #[cfg(windows)]
    fn threads() -> Vec<(u32, u64)> {
        use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        };
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcessId, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
        };
        let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
        let mut out = Vec::new();
        // SAFETY: a thread snapshot walked with a sized entry; each thread
        // handle is opened for queries only and closed.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let me = GetCurrentProcessId();
            let mut entry: THREADENTRY32 = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
            let mut more = Thread32First(snap, &mut entry) != 0;
            while more {
                if entry.th32OwnerProcessID == me {
                    let handle = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, entry.th32ThreadID);
                    if !handle.is_null() {
                        let zero = FILETIME {
                            dwLowDateTime: 0,
                            dwHighDateTime: 0,
                        };
                        let (mut c, mut e, mut k, mut u) = (zero, zero, zero, zero);
                        if GetThreadTimes(handle, &mut c, &mut e, &mut k, &mut u) != 0 {
                            out.push((entry.th32ThreadID, ticks(k) + ticks(u)));
                        }
                        CloseHandle(handle);
                    }
                }
                more = Thread32Next(snap, &mut entry) != 0;
            }
            CloseHandle(snap);
        }
        out
    }
    #[cfg(not(windows))]
    fn threads() -> Vec<(u32, u64)> {
        Vec::new()
    }

    #[cfg(windows)]
    fn read() -> Option<Reading> {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, GetProcessTimes, GetSystemTimes,
        };
        let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        let (mut idle, mut sys_kernel, mut sys_user) = (zero, zero, zero);
        // SAFETY: plain queries filling the FILETIMEs given.
        let ok = unsafe {
            GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user)
                != 0
                && GetSystemTimes(&mut idle, &mut sys_kernel, &mut sys_user) != 0
        };
        // The PC's kernel time includes its idle time.
        ok.then(|| Reading {
            at: Instant::now(),
            process: ticks(kernel) + ticks(user),
            idle: ticks(idle),
            total: ticks(sys_kernel) + ticks(sys_user),
        })
    }
    #[cfg(not(windows))]
    fn read() -> Option<Reading> {
        None
    }

    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = read()?;
    match last.0 {
        Some(before) if now.at.duration_since(before.at).as_secs_f32() >= 1.0 => {
            let total = now.total.saturating_sub(before.total);
            let wall = now.at.duration_since(before.at).as_secs_f64() * 1e7;
            let threads = threads();
            if total > 0 {
                let busy = total.saturating_sub(now.idle.saturating_sub(before.idle));
                let process = now.process.saturating_sub(before.process);
                let pct = |part: u64| (part as f64 * 100.0 / total as f64).clamp(0.0, 100.0) as f32;
                let busiest = threads
                    .iter()
                    .filter_map(|&(id, t)| last.2.iter().find(|p| p.0 == id).map(|p| t.saturating_sub(p.1)))
                    .max()
                    .unwrap_or(0);
                let one_core = (busiest as f64 * 100.0 / wall).clamp(0.0, 100.0) as f32;
                last.1 = Some((pct(process), pct(busy), one_core));
            }
            last.0 = Some(now);
            last.2 = threads;
        }
        Some(_) => {}
        None => {
            last.0 = Some(now);
            last.2 = threads();
        }
    }
    last.1
}

pub(crate) use sampler::frame;

/// Frame times (ms) for the 1% low, 0.1% low, and longest frame. Both F9
/// panels use the mean duration of the slowest fraction of title frames.
pub(super) fn frame_lows(times: impl ExactSizeIterator<Item = f32>) -> Option<[f32; 3]> {
    let count = times.len();
    if count < 100 {
        return None;
    }
    let mut samples: Vec<_> = times.collect();
    let one = count.div_ceil(100);
    let tenth = count.div_ceil(1000);
    let descending = |a: &f32, b: &f32| b.total_cmp(a);
    samples.select_nth_unstable_by(one - 1, descending);
    let tail = &mut samples[..one];
    tail.sort_unstable_by(descending);
    Some([tail.iter().sum::<f32>() / one as f32, tail[..tenth].iter().sum::<f32>() / tenth as f32, tail[0]])
}

#[cfg(test)]
#[test]
fn frame_lows_match_the_sorted_tail_across_cutoffs_and_ties() {
    for n in [0usize, 99, 100, 101, 200, 999, 1000, 1001, 3600] {
        let mut times: Vec<_> = (0..n).map(|i| (i * 37 % 53 + 5) as f32).collect();
        let got = frame_lows(times.iter().copied());
        if n < 100 {
            assert_eq!(got, None);
            continue;
        }
        times.sort_by(|a, b| b.total_cmp(a));
        let mean = |k: usize| times[..k].iter().sum::<f32>() / k as f32;
        assert_eq!(got, Some([mean(n.div_ceil(100)), mean(n.div_ceil(1000)), times[0]]));
    }
}

mod sampler {
    use std::collections::VecDeque;
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    use super::super::{Band, Panel, Row, Span, Tone};
    use crate::hostmem::{Place, Pool};
    use super::{BUSY, COPIED, Ordering, PRESENTS, Size, TOGGLES, session, toggles};

    /// The panel's width in characters with English labels: its values are
    /// laid against it, and [`Panel::fit`] widens the panel when a
    /// translated label needs more. The graph has a bar for each three
    /// pixels of the width before scaling ([`graph`] frames).
    const COLUMNS: u16 = 30;
    /// The frames the graph has bars for at a panel `columns` wide.
    fn graph(columns: u16) -> usize {
        usize::from(columns) * 4
    }
    /// How often the panel is made anew.
    const REFRESH: Duration = Duration::from_millis(250);
    /// The frames the rate and the time are of: the last second's.
    const RATE_OVER_MS: f32 = 1000.0;
    /// The frames the lows and the longest frame are of: the last minute's.
    const LOWS_OVER_MS: f32 = 60_000.0;
    /// The samples of the presents' count the presented rate is over (the
    /// last second's, at [`REFRESH`]).
    const PRESENT_SAMPLES: usize = 5;

    /// What the panel is made from, kept while it shows.
    pub(super) struct Sampler {
        /// The [`session`] it was started in: shown again, it starts anew.
        session: u32,
        last: Instant,
        /// The last frames' times, milliseconds, oldest first.
        times: VecDeque<f32>,
        /// The times of the last [`LOWS_OVER_MS`] of frames, oldest first,
        /// and their sum.
        minute: VecDeque<f32>,
        minute_ms: f32,
        refreshed: Option<Instant>,
        /// The presents' count at the last refreshes, oldest first.
        presents: VecDeque<(Instant, u64)>,
        /// The widest the panel was made while it shows: it does not
        /// narrow again as a row comes and goes or a figure loses a digit,
        /// which would move every value at the refresh.
        columns: u16,
    }

    static SAMPLER: Mutex<Option<Sampler>> = Mutex::new(None);

    pub(super) fn lock() -> MutexGuard<'static, Option<Sampler>> {
        SAMPLER.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One of the title's frames reached the host's present (on either
    /// path).
    pub(crate) fn frame() {
        super::poll_key();
        let size = Size::of(toggles());
        if size == Size::Off {
            return;
        }
        if size.painted() {
            // Both painted panels share the same minute of frame times.
            super::super::painted::frame(PRESENTS.load(Ordering::Relaxed));
            return;
        }
        let mut held = lock();
        let t = TOGGLES.load(Ordering::Acquire);
        if Size::of(t) != Size::Medium {
            return;
        }
        let now = Instant::now();
        if held.as_ref().is_none_or(|s| s.session != session(t)) {
            *held = Some(Sampler {
                session: session(t),
                last: now,
                times: VecDeque::with_capacity(graph(COLUMNS) + 1),
                minute: VecDeque::new(),
                minute_ms: 0.0,
                refreshed: None,
                presents: VecDeque::with_capacity(PRESENT_SAMPLES + 1),
                columns: COLUMNS,
            });
        }
        let s = held.as_mut().expect("made above");
        if s.refreshed.is_some() {
            let ms = now.duration_since(s.last).as_secs_f32() * 1000.0;
            s.times.push_back(ms);
            while s.times.len() > graph(s.columns) {
                s.times.pop_front();
            }
            s.minute.push_back(ms);
            s.minute_ms += ms;
            while s.minute.len() > 1 && s.minute_ms - s.minute[0] >= LOWS_OVER_MS {
                s.minute_ms -= s.minute.pop_front().unwrap_or(0.0);
            }
        }
        s.last = now;
        if s.refreshed.is_some_and(|at| now.duration_since(at) < REFRESH) {
            return;
        }
        s.refreshed = Some(now);
        s.presents.push_back((now, PRESENTS.load(Ordering::Relaxed)));
        if s.presents.len() > PRESENT_SAMPLES {
            s.presents.pop_front();
        }
        let panel = s.panel().fit(s.columns);
        s.columns = panel.columns;
        super::super::show_in_corner(panel);
    }

    fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
        Span {
            column,
            text: text.into(),
            tone,
        }
    }

    /// A span that ends at the panel's right edge.
    fn right(text: impl Into<String>, tone: Tone) -> Span {
        let text = text.into();
        span(COLUMNS.saturating_sub(larp_core::i18n::display_width(&text) as u16), text, tone)
    }

    /// A row of a label at the left and its value at the right.
    fn line(label: &str, value: impl Into<String>, tone: Tone) -> Row {
        Row {
            band: Band::Plain,
            spans: vec![span(0, label, Tone::Dim), right(value, tone)],
        }
    }

    /// The integrity row, under the pipelines': the draws, mesh dispatches,
    /// dispatches and indirect executions not run on the host since the start
    /// (`drops`), and the shaders translated, not found in the cache, since
    /// the start (`misses`). Both 0 in the value tone, else in the warning
    /// tone. Label and value fit [`COLUMNS`] up to "999999 / 99999".
    /// (Legend v0.3.0 4357d25, GPL-3.0-or-later.)
    fn integrity_row(drops: u64, misses: u64) -> Row {
        let tone = if drops == 0 && misses == 0 { Tone::Value } else { Tone::Fixed };
        line(larp_core::i18n::text("perf.drops_misses"), format!("{drops} / {misses}"), tone)
    }

    /// A frame time as the rate it makes and itself, in the columns every
    /// such row shares: "<rate> fps  <time> ms", the time with a decimal
    /// under 100 ms.
    fn rate_and_time(ms: f32) -> String {
        let time = if ms < 99.95 { format!("{ms:.1}") } else { format!("{ms:.0}") };
        format!("{:>3.0} fps {time:>6} ms", 1000.0 / ms.max(0.001))
    }

    fn gb(bytes: u64) -> f64 {
        bytes as f64 / f64::from(1u32 << 30)
    }

    /// A size as the pools' rows give it: GB with a decimal from 1 GB on,
    /// else MB.
    fn size(bytes: u64) -> String {
        if bytes >= 1 << 30 { format!("{:.1} GB", gb(bytes)) } else { format!("{} MB", bytes >> 20) }
    }

    /// A pool's colour, distinct from the others' on the panel's dark
    /// ground.
    fn colour(pool: Pool) -> [u8; 3] {
        match pool {
            Pool::Streamed => [86, 156, 255],
            Pool::Textures => [255, 146, 72],
            Pool::Copies => [96, 206, 124],
            Pool::FedHeap => [236, 206, 76],
            Pool::Geometry => [184, 124, 255],
            Pool::RayTracing => [255, 98, 124],
            Pool::Bind => [80, 214, 214],
            Pool::FrameGen => [244, 124, 206],
            Pool::Sharpen => [140, 232, 176],
            Pool::Upload => [168, 196, 92],
            Pool::ReadBack => [204, 164, 126],
            Pool::Diagnostics => [164, 164, 196],
            Pool::AliasPool => [226, 232, 120],
        }
    }

    /// The rate frame generation presents at, in the head.
    const GENERATED: [u8; 3] = [132, 204, 148];

    /// The free space of the layer's heaps, what is under [`ROW_LEAST`]
    /// together, and the card's memory no pool names.
    const FREE: [u8; 3] = [112, 132, 162];
    const OTHER: [u8; 3] = [136, 140, 150];
    const UNNAMED: [u8; 3] = [84, 92, 110];

    /// A pool with less than this on the card has no row of its own.
    const ROW_LEAST: u64 = 64 << 20;

    /// The card's memory by the layer's pools, under the `VRAM` row: a bar
    /// of the pools and the free space of the layer's heaps stacked,
    /// largest first, and the memory no pool names after them, on a scale
    /// whose whole width is the larger of `budget` and `used` (or of what
    /// the pools hold), with a mark at the budget; then, largest first, a
    /// row for each of these of [`ROW_LEAST`] or more, its name in its
    /// colour and its size, with a bar of its share of the same scale
    /// under it; the smaller ones, whatever they are, in one row.
    fn memory(rows: &mut Vec<Row>, budget: u64, used: u64) {
        let a = crate::hostmem::now();
        let mut parts: Vec<(&str, u64, [u8; 3])> =
            a.largest(Place::Card).into_iter().map(|(p, bytes)| (p.name(), bytes, colour(p))).collect();
        if a.free[Place::Card as usize] > 0 {
            parts.push((larp_core::i18n::text("perf.heaps_free"), a.free[Place::Card as usize], FREE));
        }
        parts.sort_by_key(|&(_, bytes, _)| std::cmp::Reverse(bytes));
        let named = a.total(Place::Card);
        let unnamed = used.saturating_sub(named);
        let scale = budget.max(used).max(named).max(1);
        let share = |bytes: u64| (u128::from(bytes) * u128::from(u16::MAX) / u128::from(scale)) as u16;
        let meter = |parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8| Row {
            band: Band::Meter { parts, mark, thick },
            spans: Vec::new(),
        };
        let stacked = parts.iter().map(|&(_, bytes, c)| (share(bytes), c)).chain([(share(unnamed), UNNAMED)]).collect();
        rows.push(meter(stacked, Some(share(budget)), 4));
        if unnamed > 0 {
            let at = parts.iter().position(|p| p.1 < unnamed).unwrap_or(parts.len());
            parts.insert(at, (larp_core::i18n::text("perf.unnamed_vram"), unnamed, UNNAMED));
        }
        let small: u64 = parts.iter().filter(|p| p.1 < ROW_LEAST).map(|p| p.1).sum();
        parts.retain(|p| p.1 >= ROW_LEAST);
        if small > 0 {
            parts.push((larp_core::i18n::text("perf.smaller_pools"), small, OTHER));
        }
        for (name, bytes, c) in parts {
            // The remainder's name in the panel's dim tone: its colour is
            // dimmer, as its bar's place is.
            let tone = if c == UNNAMED { Tone::Dim } else { Tone::Rgb(c) };
            let spans = vec![span(0, name, tone), right(size(bytes), Tone::Text)];
            rows.push(Row { band: Band::Plain, spans });
            rows.push(meter(vec![(share(bytes), c)], None, 2));
        }
    }

    impl Sampler {
        fn panel(&self) -> Panel {
            // The title's frames: the last second's rate, large, and its
            // frame time; after the rate, in brackets, what the swap chain
            // was given while frame generation runs.
            let (mut n, mut sum) = (0u32, 0.0f32);
            for &ms in self.times.iter().rev() {
                if sum >= RATE_OVER_MS {
                    break;
                }
                (n, sum) = (n + 1, sum + ms);
            }
            let (each, _) = super::generation();
            let shown = match (self.presents.front(), self.presents.back()) {
                (Some(&(t0, c0)), Some(&(t1, c1))) if each > 1 && t1 > t0 => {
                    Some((c1 - c0) as f64 / t1.duration_since(t0).as_secs_f64())
                }
                _ => None,
            };
            let longest = self.times.iter().copied().fold(0.0f32, f32::max);
            let mut head = Vec::new();
            if n > 0 {
                let rate = format!("{:.0}", n as f32 * 1000.0 / sum);
                let mut after = rate.chars().count() as u16 * 2 + 1;
                head.push(span(0, rate, Tone::Heading));
                if let Some(shown) = shown {
                    let shown = format!("({shown:.0})");
                    let width = shown.chars().count() as u16;
                    head.push(span(after, shown, Tone::Rgb(GENERATED)));
                    after += width + 1;
                }
                head.push(span(after, "fps", Tone::Dim));
                head.push(right(format!("{:.1} ms", sum / n as f32), Tone::Value));
            } else {
                head.push(span(0, "-", Tone::Dim));
                head.push(span(3, "fps", Tone::Dim));
            }
            let mut rows = vec![Row { band: Band::Head, spans: head }];
            // The frames' times, a bar each, the top of the graph the
            // longest (at least 33.3 ms, a frame at 30 fps); one more than
            // half again as long as the median is a hitch.
            let mut sorted: Vec<f32> = self.times.iter().copied().collect();
            sorted.sort_by(f32::total_cmp);
            let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
            let top = longest.max(1000.0 / 30.0);
            let bars = self
                .times
                .iter()
                .map(|&ms| {
                    let tone = if ms > 1.5 * median { Tone::Fixed } else { Tone::Value };
                    ((ms / top * 255.0).clamp(0.0, 255.0) as u8, tone)
                })
                .collect();
            rows.push(Row {
                band: Band::Bars(bars),
                spans: Vec::new(),
            });
            // The last minute's frames: the slowest hundredth and the
            // slowest thousandth of them, each as the mean of those
            // frames' times (at least one frame), and the longest.
            if let Some([one, tenth, longest]) = super::frame_lows(self.minute.iter().copied()) {
                rows.push(line(larp_core::i18n::text("perf.1pct_low"), rate_and_time(one), Tone::Value));
                rows.push(line(larp_core::i18n::text("perf.01pct_low"), rate_and_time(tenth), Tone::Value));
                rows.push(line(larp_core::i18n::text("perf.longest"), rate_and_time(longest), Tone::Dim));
            } else {
                for key in ["perf.1pct_low", "perf.01pct_low", "perf.longest"] {
                    rows.push(line(larp_core::i18n::text(key), "-", Tone::Dim));
                }
            }
            // The card's last second, from the frame line.
            let [busy, copied] =
                [&BUSY, &COPIED].map(|v| f32::from_bits(v.load(Ordering::Relaxed)));
            if !copied.is_nan() {
                let busy = if busy.is_nan() {
                    "-".to_owned()
                } else {
                    format!("{busy:.0}%")
                };
                rows.push(line(
                    "GPU",
                    format!("{busy}  {copied:.0} MB/frame"),
                    Tone::Value,
                ));
            }
            // The processors: this process's share of all of them, and the
            // whole PC's (near 100% the PC is the limit, not the card).
            if let Some((own, pc, busiest)) = super::cpu_percent() {
                let tone = if pc >= 90.0 { Tone::Fixed } else { Tone::Value };
                rows.push(line("CPU", format!("{own:.0}%  PC {pc:.0}%"), tone));
                let tone = if busiest >= 90.0 { Tone::Fixed } else { Tone::Value };
                rows.push(line("busiest thread", format!("{busiest:.0}%"), tone));
            }
            // Memory: the process's committed private memory, labelled
            // Commit, not RAM: it counts pages committed whether in the PC's
            // physical memory or not, so it reads above the resident figure
            // (`crate::host::private_bytes`: one counter, no walk of the
            // working set on the present thread); the card's own memory in
            // use, the target the layer aims to stay under
            // (`crate::cardmem`) and the budget, then that memory by the
            // layer's pools ([`memory`]); and the PC's memory shared with
            // the card once it is used.
            rows.push(line("RAM", format!("{:.1} GB", gb(crate::host::private_resident())), Tone::Value));
            if let Some(g) = crate::host::host().and_then(|h| h.video_memory_groups()) {
                let over = |group: [u64; 4]| if group[1] > group[0] { Tone::Fixed } else { Tone::Value };
                let target = crate::cardmem::figures().map_or(g[0][0], |f| f.target());
                rows.push(line("VRAM", format!("{:.1} / {:.1} / {:.1} GB", gb(g[0][1]), gb(target), gb(g[0][0])), over(g[0])));
                memory(&mut rows, g[0][0], g[0][1]);
                if g[1][1] >= 1 << 29 {
                    rows.push(line(
                        larp_core::i18n::text("perf.shared"),
                        format!("{:.1} / {:.1} GB", gb(g[1][1]), gb(g[1][0])),
                        over(g[1]),
                    ));
                }
            }
            // Host pipelines retained for use; and, while any is being
            // made, those being made now and those queued behind them (the
            // queue's count holds both).
            let [_, _, making, waiting] = crate::pipeline::host_counts();
            let ready = crate::pipeline::live_host_count();
            rows.push(line(larp_core::i18n::text("perf.pipelines"), ready.to_string(), Tone::Value));
            rows.push(integrity_row(
                crate::draw::dropped_total() + crate::list::indirect_dropped_total(),
                crate::shader_cache::counts().1,
            ));
            if waiting > 0 {
                let queued = waiting.saturating_sub(making);
                rows.push(line(
                    larp_core::i18n::text("perf.compiling"),
                    larp_core::i18n::format("perf.compiling_detail", &[&making, &queued]),
                    Tone::Fixed,
                ));
            }
            Panel { columns: COLUMNS, rows }
        }
    }

    #[cfg(test)]
    mod integrity_tests {
        use super::{integrity_row, COLUMNS};
        use crate::overlay::{Band, Panel, Row, Span, Tone};

        #[test]
        fn a_clean_run_shows_zero_drops_and_misses_in_the_value_tone() {
            let row = integrity_row(0, 0);
            assert_eq!(row.band, Band::Plain);
            assert_eq!(row.spans.len(), 2);
            assert_eq!(row.spans[0].column, 0);
            assert_eq!(row.spans[0].tone, Tone::Dim);
            assert_eq!(row.spans[0].text, "drops / misses");
            assert_eq!(row.spans[1].text, "0 / 0");
            assert_eq!(row.spans[1].tone, Tone::Value);
            // The value ends at the panel's right edge.
            assert_eq!(row.spans[1].column + 5, COLUMNS);
            // Added under a pipelines row, it keeps the panel's width and the other rows.
            let before = Panel {
                columns: COLUMNS,
                rows: vec![Row {
                    band: Band::Plain,
                    spans: vec![
                        Span { column: 0, text: "pipelines".to_owned(), tone: Tone::Dim },
                        Span { column: COLUMNS - 3, text: "123".to_owned(), tone: Tone::Value },
                    ],
                }],
            };
            let before_fit = before.clone().fit(COLUMNS);
            let mut after = before;
            after.rows.push(integrity_row(0, 0));
            let after_fit = after.fit(COLUMNS);
            assert_eq!(after_fit.columns, COLUMNS, "no widening");
            assert_eq!(after_fit.columns, before_fit.columns);
            assert_eq!(&after_fit.rows[..before_fit.rows.len()], &before_fit.rows[..]);
            assert_eq!(after_fit.rows.last(), Some(&row));
        }

        #[test]
        fn any_drop_or_miss_shows_in_the_warning_tone() {
            let cases = [(3, 0, "3 / 0"), (0, 12, "0 / 12"), (1234, 56, "1234 / 56")];
            for (drops, misses, text) in cases {
                let row = integrity_row(drops, misses);
                assert_eq!(row.spans[0].text, "drops / misses");
                assert_eq!(row.spans[0].tone, Tone::Dim);
                assert_eq!(row.spans[1].text, text);
                assert_eq!(row.spans[1].tone, Tone::Fixed);
                let width = larp_core::i18n::display_width(text) as u16;
                assert_eq!(row.spans[1].column + width, COLUMNS);
            }
            // The widest value the row is made for still fits, two columns clear of the label.
            let wide = Panel { columns: COLUMNS, rows: vec![integrity_row(999_999, 99_999)] };
            let wide = wide.fit(COLUMNS);
            assert_eq!(wide.columns, COLUMNS, "no widening");
            assert_eq!(wide.rows[0].spans[1].column, 16);
        }
    }
}
