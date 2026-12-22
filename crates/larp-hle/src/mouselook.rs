//! Native 1:1 mouse aiming for the 1.0.2.1 retail build, ported from
//! Darner's `mousehook.rs` (v2026.12.04.01; its places are title data,
//! `larp_title`).
//!
//! `look_pull` fills the `LookInputBlock` both cameras read
//! (`camOrbitAimRigNode::Update`, `camFirstPersonOrFreeCam::Update`) with
//! their heading and pitch deltas in radians. Its entry is hooked
//! (`larp_loader::callhook`) to take its return; when it returns, the raw
//! mouse counts gathered since (`WM_INPUT`) are scaled by the sensitivity
//! and the camera's own zoom scale (`+0x30`, `+0x34`) and added to its
//! heading (`+0x00`) and pitch (`+0x04`).
//!
//! The mouse is captured (hidden, held in the client area, its counts
//! taken) while the window has the focus, F10 is closed and the title is
//! in the world and not on a pause, frontend, shop or modal screen (its
//! globals, as Darner reads them). The weapon wheel gives the mouse back to
//! the right stick (`gameinput::mnk`).
//!
//! On the title's menus and map the cursor shows and points (Darner's map
//! and fwui hooks, below; the input side is `gameinput::menumouse`): the
//! menu item under it is selected, and the map's cursor follows it, a drag
//! pans the map and the wheel zooms about it. `LARP_MAP_MOUSE=wheel` keeps
//! the mouse captured on the map: no cursor, the buttons as in play, and a
//! notch a trigger press (the game's own zoom steps); `LARP_MAP_DRAG_SENS`
//! (2.5: 1:1) and `LARP_MAP_DRAG_INVERT=1` shape the drag (larpcity
//! `mapmouse.rs`, GPL-3.0, commit `248631e`). Not ported: the vehicle
//! camera's auto-centre.
//!
//! The look's scale in a vehicle and an aircraft (`VehicleSensitivity`,
//! `AircraftSensitivity` in `bindings.ini`, or `LARP_MOUSE_SENS_VEHICLE`,
//! `LARP_MOUSE_SENS_AIRCRAFT`) comes by the seat (`vehicle::seat`;
//! larp-dilih 1.2.4).
//!
//! `LARP_MOUSE_SWIPE=1` keeps the counts across a frame or streaming hitch
//! (350 ms rather than 100) and lets the two cameras of one engine tick share
//! them; `LARP_RAWINPUT_THREAD=1` drains `WM_INPUT` on a thread of its own
//! (LarpCeption d2f1ae8).
//!
//! `LARP_MOUSE_CAMERA_STEADY` (on unless `0` or `off`; larpcity PR #6923,
//! gamingwithhomie, from VODKA) refines the hitch rule: a gap up to 250 ms
//! (350 ms with the swipe fix) keeps its motion only while the mouse moved
//! within the last 100 ms, a look whose two scales the title zeroed adds
//! nothing, and a 5 s delivery summary lands in the log while the mouse
//! moves. `LARP_MOUSE_RAW_THREAD=1` is PR #6923's opt-in name for the
//! raw-input thread above.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use larp_loader::callhook::{self, Regs};

// The build, the look function and the title globals the capture reads: title data (`larp_title`).
larp_title::items!("crates-larp-hle-src-mouselook");

/// Radians per mouse count at a zoom scale of 1 (Darner's default).
const DEFAULT_SENS: f32 = 0.0015;
/// Counts older than this when the look runs again are dropped: the
/// cameras did not run (a map, a cut-scene), and the camera must not jump.
const STALE_US: u64 = 100_000;
/// With `LARP_MOUSE_SWIPE=1`: 350 ms, so a frame or streaming hitch past
/// 100 ms does not throw a whole swipe away (LarpCeption d2f1ae8).
const SWIPE_STALE_US: u64 = 350_000;
/// A second look camera that asks within this time gets the same counts
/// (Darner's rule).
const BLEND_US: u64 = 1_500;
/// With `LARP_MOUSE_CAMERA_STEADY`: a gap this long or longer is a slow frame
/// (a hitch), not a menu or the map, when the mouse kept moving through it:
/// the motion is still the camera's. At 20-30 fps a hitch past [`STALE_US`]
/// happens several times a minute.
const HITCH_US: u64 = 250_000;
/// How often the look's delivery summary is logged while the mouse moves
/// (`LARP_MOUSE_CAMERA_STEADY`).
const STATS_EVERY_US: u64 = 5_000_000;
/// With `LARP_MOUSE_SWIPE=1`: one within this long whose engine millisecond
/// clock is the same tick's gets them too (so not only 1.5 ms by the wall
/// clock; LarpCeption d2f1ae8).
const BLEND_TICK_US: u64 = 45_000;

/// `LARP_MOUSE_SWIPE=1`: the two slow-frame fixes of LarpCeption `d2f1ae8`,
/// the longer stale limit ([`SWIPE_STALE_US`]) and the engine-tick share
/// between the two look cameras ([`shares_look`]). Off unless set; read once.
fn swipe_fix() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_MOUSE_SWIPE").as_deref().map(str::trim) == Ok("1"))
}

/// `LARP_MOUSE_CAMERA_STEADY` (on unless `0` or `off`): PR #6923's slow-frame
/// freshness, look lock and delivery log ([`motion_fresh`], [`look_scales`],
/// [`LookStats`]). Off restores the old swipe/stale rule and zoom mapping
/// exactly, and logs no delivery line. Read once.
fn steady_fix() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_MOUSE_CAMERA_STEADY"))
}

/// Whether motion gathered since the last ask still belongs to the camera:
/// `gap_us` since that ask, `since_motion_us` since the last packet, and
/// `cap_us` the hitch ceiling (250 ms, or 350 ms with the swipe fix here).
/// A short gap always does; a gap up to the cap does when the mouse moved
/// within [`STALE_US`] (a slow frame while turning); a longer gap (a menu,
/// the map, a cutscene) never does, so the view does not jump afterwards.
fn motion_fresh(gap_us: u64, since_motion_us: u64, cap_us: u64) -> bool {
    gap_us < STALE_US || (gap_us < cap_us && since_motion_us < STALE_US)
}

/// The look scales the title left in the block (`+0x30` heading, `+0x34`
/// pitch; less while zoomed or aiming), or `None` when steady and it zeroed
/// both: the title has locked the look (a minigame or scripted camera), and
/// the stick moves nothing there, so the mouse must not either. A value out
/// of range otherwise counts as 1, as before.
fn look_scales(zoom_x: f32, zoom_y: f32, steady: bool) -> Option<(f32, f32)> {
    if steady && zoom_x == 0.0 && zoom_y == 0.0 {
        return None;
    }
    let pick = |z: f32| if z.is_finite() && (0.02..=2.0).contains(&z) { z } else { 1.0 };
    Some((pick(zoom_x), pick(zoom_y)))
}

/// Counts of how raw motion reached the look, for one log line every
/// [`STATS_EVERY_US`] while the mouse moves. A *hole* is an ask that got no
/// motion between two that did: with the mouse turning steadily, that is a
/// frame whose motion was still waiting in a message queue, and the next
/// ask gets two frames' worth (the stall-then-jump of a batched pump).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LookStats {
    since_us: u64,
    asks: u32,
    moving: u32,
    holes: u32,
    dropped: u32,
    max_counts: u32,
    /// Whether the last two asks got motion (newest in bit 0).
    recent: u8,
}

impl LookStats {
    const NEW: Self = Self { since_us: 0, asks: 0, moving: 0, holes: 0, dropped: 0, max_counts: 0, recent: 0 };

    /// One ask that took `counts` (`|dx| + |dy|`); `dropped`: its motion
    /// was not fresh and was thrown away.
    fn note(&mut self, counts: u32, dropped: bool) {
        self.asks += 1;
        if dropped {
            self.dropped += 1;
        }
        let moved = counts > 0;
        if moved {
            self.moving += 1;
            self.max_counts = self.max_counts.max(counts);
            if self.recent & 0b11 == 0b10 {
                self.holes += 1;
            }
        }
        self.recent = (self.recent << 1) | u8::from(moved);
    }

    /// The counts so far when [`STATS_EVERY_US`] has passed since the last
    /// summary and the mouse moved in it; starts the next period then.
    fn take_due(&mut self, now: u64) -> Option<Self> {
        if self.since_us == 0 {
            self.since_us = now;
            return None;
        }
        if now.saturating_sub(self.since_us) < STATS_EVERY_US {
            return None;
        }
        let out = *self;
        *self = Self { since_us: now, recent: self.recent, ..Self::NEW };
        (out.moving > 0 || out.dropped > 0).then_some(out)
    }
}

/// How the motion reached the look lately (`LookStats`).
static LOOK_STATS: std::sync::Mutex<LookStats> = std::sync::Mutex::new(LookStats::NEW);

fn note_look_stats(counts: u32, dropped: bool, now: u64) {
    let due = {
        let mut s = LOOK_STATS.lock().unwrap_or_else(|e| e.into_inner());
        s.note(counts, dropped);
        s.take_due(now)
    };
    if let Some(s) = due {
        tracing::info!(
            asks = s.asks,
            with_motion = s.moving,
            holes = s.holes,
            dropped = s.dropped,
            max_counts = s.max_counts,
            raw_thread = RAWINPUT_THREAD.load(Ordering::Acquire),
            "mouse camera: delivery over the last 5 s (holes: an ask without motion between two with it)"
        );
    }
}

/// `LARP_RAWINPUT_THREAD=1`: our own thread drains the mouse's raw input
/// ([`start_raw_input_thread`]), so the title's frame does not hold an 8 kHz
/// mouse's packets. Off unless set; read once.
fn rawinput_thread_asked() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        raw_thread_requested(
            std::env::var("LARP_RAWINPUT_THREAD").ok().as_deref(),
            std::env::var("LARP_MOUSE_RAW_THREAD").ok().as_deref(),
        )
    })
}

/// Whether the raw-input thread is asked for: this tree's
/// `LARP_RAWINPUT_THREAD` (exactly `1`, as before) or PR #6923's
/// `LARP_MOUSE_RAW_THREAD` (`1`, `on`, `true` or `yes`). Either starts the
/// same thread; neither is on by default.
fn raw_thread_requested(rawinput_thread: Option<&str>, mouse_raw_thread: Option<&str>) -> bool {
    rawinput_thread.map(str::trim) == Some("1")
        || mouse_raw_thread.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// Where the process's mouse raw input goes, against the raw thread's window.
#[derive(Debug, PartialEq, Eq)]
enum MouseOwner {
    Ours,
    /// Another window (0: no window, the input follows the focus).
    Other(usize),
    Unregistered,
}

/// The owner of the generic-desktop mouse (page 1, usage 2) among
/// `(page, usage, target window)` registrations.
fn mouse_owner(devices: &[(u16, u16, usize)], ours: usize) -> MouseOwner {
    match devices.iter().find(|&&(page, usage, _)| page == 0x01 && usage == 0x02) {
        Some(&(_, _, target)) if target == ours => MouseOwner::Ours,
        Some(&(_, _, target)) => MouseOwner::Other(target),
        None => MouseOwner::Unregistered,
    }
}

/// The process's raw-input registrations (`None`: they could not be read).
fn registered_devices() -> Option<Vec<(u16, u16, usize)>> {
    use windows_sys::Win32::UI::Input::{GetRegisteredRawInputDevices, RAWINPUTDEVICE};
    let mut list = vec![RAWINPUTDEVICE { usUsagePage: 0, usUsage: 0, dwFlags: 0, hwndTarget: std::ptr::null_mut() }; 8];
    for _ in 0..3 {
        let mut count = list.len() as u32;
        // SAFETY: `list` has room for `count` entries of the size given.
        let got = unsafe { GetRegisteredRawInputDevices(list.as_mut_ptr(), &mut count, size_of::<RAWINPUTDEVICE>() as u32) };
        if got != u32::MAX {
            list.truncate(got as usize);
            return Some(list.iter().map(|d| (d.usUsagePage, d.usUsage, d.hwndTarget as usize)).collect());
        }
        if count as usize <= list.len() {
            return None;
        }
        list.resize(count as usize, list[0]);
    }
    None
}

fn window_alive(hwnd: usize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
    // SAFETY: a plain handle validity query; invalid/stale handles return 0.
    hwnd != 0 && unsafe { IsWindow(hwnd as *mut std::ffi::c_void) } != 0
}

fn window_class(hwnd: usize) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut buf = [0u16; 128];
    // SAFETY: a plain class-name query into a stack buffer.
    let n = unsafe { GetClassNameW(hwnd as *mut std::ffi::c_void, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

#[derive(Debug, PartialEq, Eq)]
enum OwnerAction {
    /// We still own raw mouse input; keep the dedicated thread active.
    Keep,
    /// Pause `RAWINPUT_THREAD` without re-registering while unfocused or
    /// parked for another live window that currently owns raw mouse input.
    Wait,
    /// Re-register our dedicated `HWND_MESSAGE` window and resume `RAWINPUT_THREAD`.
    Reclaim,
    /// Hand over permanently and exit the dedicated thread.
    Yield,
}

#[derive(Default)]
struct ReclaimState {
    streak: u8,
    healthy_ticks: u8,
    /// Foreign window we parked for after it took raw mouse input. While it
    /// stays alive (`IsWindow`), we never fight it; if it is destroyed (such
    /// as an ephemeral overlay helper window), we can reclaim once focused.
    parked_foreign: Option<usize>,
}

impl ReclaimState {
    fn step(
        &mut self,
        owner: &MouseOwner,
        game_window: usize,
        game_focused: bool,
        is_window: impl Fn(usize) -> bool,
    ) -> OwnerAction {
        match *owner {
            MouseOwner::Ours => {
                self.parked_foreign = None;
                if self.streak > 0 {
                    self.healthy_ticks = self.healthy_ticks.saturating_add(1);
                    if self.healthy_ticks >= RAW_OWNER_HEALTHY_RESET_TICKS {
                        self.streak = 0;
                        self.healthy_ticks = 0;
                    }
                }
                return OwnerAction::Keep;
            }
            MouseOwner::Other(0) => {
                self.parked_foreign = None;
                return OwnerAction::Yield;
            }
            _ => {}
        }

        // Without a known game window we cannot safely check focus or tell the
        // title's window from another component: hand over immediately (#377).
        if game_window == 0 {
            self.parked_foreign = None;
            return OwnerAction::Yield;
        }

        // Stay parked while a foreign window that took raw input is still alive,
        // even if `window_message` registered `game_window` once in the meantime.
        // An overlay that unregistered the mouse is done with it, window or not:
        // nobody else would register it again (VODKA e9debac0).
        if let Some(foreign) = self.parked_foreign
            && *owner != MouseOwner::Unregistered
            && is_window(foreign)
        {
            self.healthy_ticks = 0;
            return OwnerAction::Wait;
        }

        match *owner {
            MouseOwner::Other(hwnd) if hwnd != game_window => {
                self.healthy_ticks = 0;
                self.parked_foreign = Some(hwnd);
                if is_window(hwnd) {
                    OwnerAction::Wait
                } else {
                    self.reclaim_when_focused(game_focused)
                }
            }
            MouseOwner::Other(_) => {
                self.healthy_ticks = 0;
                self.reclaim_when_focused(game_focused)
            }
            MouseOwner::Unregistered => {
                self.healthy_ticks = 0;
                if self.parked_foreign.is_some() {
                    self.reclaim_when_focused(game_focused)
                } else {
                    OwnerAction::Yield
                }
            }
            MouseOwner::Ours => unreachable!(),
        }
    }

    fn reclaim_when_focused(&mut self, game_focused: bool) -> OwnerAction {
        if !game_focused {
            return OwnerAction::Wait;
        }
        if self.streak >= RAW_OWNER_RECLAIM_MAX_STREAK {
            self.parked_foreign = None;
            return OwnerAction::Yield;
        }
        self.parked_foreign = None;
        self.streak += 1;
        OwnerAction::Reclaim
    }
}

/// Windows keeps one raw mouse target per process. Overlays can temporarily
/// redirect raw mouse input onto the game window or a short-lived helper
/// window that is destroyed when the overlay closes. Park politely while a
/// foreign window stays alive or the game is unfocused, reclaim bounded by
/// [`RAW_OWNER_RECLAIM_MAX_STREAK`] once focused again, and hand over
/// permanently on persistent contention or explicit unregistration (#377).
/// Ported from VODKA ff08ad60 and e9debac0.
fn check_raw_mouse_owner(ours: *mut std::ffi::c_void, state: &mut ReclaimState) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let game_window = GAME_WINDOW.load(Ordering::Relaxed);
    // SAFETY: a plain query.
    let game_focused = game_window != 0 && unsafe { GetForegroundWindow() } as usize == game_window;
    check_raw_mouse_owner_for(ours, game_window, game_focused, state)
}

fn check_raw_mouse_owner_for(
    ours: *mut std::ffi::c_void,
    game_window: usize,
    game_focused: bool,
    state: &mut ReclaimState,
) -> bool {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RIDEV_INPUTSINK, RegisterRawInputDevices};
    let Some(devices) = registered_devices() else { return true };
    let owner = mouse_owner(&devices, ours as usize);
    let prev_parked = state.parked_foreign;
    match state.step(&owner, game_window, game_focused, window_alive) {
        OwnerAction::Keep => {
            RAWINPUT_THREAD.store(true, Ordering::Release);
            true
        }
        OwnerAction::Wait => {
            // Pause the dedicated thread once while unfocused or parked for a
            // live foreign window so the game-window fallback stays coherent
            // without fighting the active owner on every 1 s timer tick.
            if RAWINPUT_THREAD.load(Ordering::Relaxed) {
                RAW_WINDOW.store(0, Ordering::Relaxed);
                RAWINPUT_THREAD.store(false, Ordering::Release);
            }
            if state.parked_foreign != prev_parked
                && let Some(hwnd) = state.parked_foreign
                && window_alive(hwnd)
            {
                tracing::info!(
                    target_window = format_args!("{hwnd:#x}"),
                    class = %window_class(hwnd),
                    "mouse aiming: another component took the raw mouse input; pausing dedicated raw-input thread until target window closes"
                );
            }
            true
        }
        OwnerAction::Reclaim => {
            let rid = RAWINPUTDEVICE {
                usUsagePage: 0x01,
                usUsage: 0x02,
                dwFlags: RIDEV_INPUTSINK,
                hwndTarget: ours,
            };
            // SAFETY: re-registers mouse raw input for this thread's message-only window.
            if unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } != 0
            {
                RAWINPUT_THREAD.store(true, Ordering::Release);
                let recovered_foreign = prev_parked.or(match owner {
                    MouseOwner::Other(h) if h != game_window => Some(h),
                    _ => None,
                });
                if let Some(foreign) = recovered_foreign {
                    tracing::info!(
                        previous_window = format_args!("{foreign:#x}"),
                        attempt = state.streak,
                        "mouse aiming: reclaimed raw mouse input for dedicated thread after temporary window closed"
                    );
                } else {
                    tracing::info!(
                        target_window = format_args!("{game_window:#x}"),
                        class = %window_class(game_window),
                        attempt = state.streak,
                        "mouse aiming: reclaimed raw mouse input from game window for dedicated thread"
                    );
                }
                true
            } else {
                tracing::warn!(
                    error = %std::io::Error::last_os_error(),
                    "mouse aiming: failed to reclaim raw mouse input; dedicated raw-input thread stops, falling back to game window pump"
                );
                false
            }
        }
        OwnerAction::Yield => {
            match owner {
                MouseOwner::Ours => {}
                MouseOwner::Other(0) => tracing::warn!(
                    "mouse aiming: another component took the raw mouse input (registered without a target window); the dedicated raw-input thread stops, falling back to game window pump"
                ),
                MouseOwner::Other(hwnd) if game_window != 0 && hwnd == game_window => {
                    tracing::warn!(
                        target_window = format_args!("{hwnd:#x}"),
                        class = %window_class(hwnd),
                        reclaims = state.streak,
                        "mouse aiming: raw mouse input repeatedly redirected to the game window; the dedicated raw-input thread stops, falling back to game window pump"
                    );
                }
                MouseOwner::Other(hwnd) => tracing::warn!(
                    target_window = format_args!("{hwnd:#x}"),
                    class = %window_class(hwnd),
                    "mouse aiming: another component took the raw mouse input; the dedicated raw-input thread stops, falling back to game window pump"
                ),
                MouseOwner::Unregistered => tracing::warn!(
                    "mouse aiming: the raw mouse input was unregistered by another component; the dedicated raw-input thread stops, falling back to game window pump"
                ),
            }
            false
        }
    }
}

/// Whether the look on `block` is the one the last look was: a second camera
/// within [`BLEND_US`] of the wall clock gets the same counts, and with the
/// swipe fix also one within [`BLEND_TICK_US`] that the engine's millisecond
/// clock puts in the same tick (on a slow frame the second camera came past
/// 1.5 ms, one turned and the other did not, and the character flicked).
fn shares_look(block: usize, last_block: usize, engine_ms: u32, last_engine_ms: u32, elapsed_us: u64, same_tick: bool) -> bool {
    if block == last_block || last_block == 0 {
        return false;
    }
    if elapsed_us < BLEND_US {
        return true;
    }
    same_tick && elapsed_us < BLEND_TICK_US && engine_ms != 0 && engine_ms == last_engine_ms
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static AFTER: AtomicUsize = AtomicUsize::new(0);
static SENS_BITS: AtomicU32 = AtomicU32::new(0);
/// The look times this in a vehicle (`VehicleSensitivity`) and an aircraft
/// (`AircraftSensitivity`), as `f32` bits; 1 outside them.
static VEH_SENS_BITS: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static AIR_SENS_BITS: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static INVERT_Y: AtomicBool = AtomicBool::new(false);
/// The look's own multiplier now (`set_look_scale`; 0: none): a weapon aimed
/// on foot slows (or speeds) the look by the player's `LARP_ADS_SENS`.
static LOOK_SCALE_BITS: AtomicU32 = AtomicU32::new(0);
static CAPTURED: AtomicBool = AtomicBool::new(false);
static RAW: crate::rawmotion::RawMotion = crate::rawmotion::RawMotion::new();
/// Raw counts routed to a virtual right stick instead of the camera
/// ([`set_stick_routed`]): the minigame the title is in needs a stick.
static STICK_DX: AtomicI32 = AtomicI32::new(0);
static STICK_DY: AtomicI32 = AtomicI32::new(0);
static STICK_ROUTED: AtomicBool = AtomicBool::new(false);
/// When the look last ran (µs since start), and the block, the engine's
/// millisecond clock and the counts it took: a second camera blending in
/// gets the same counts (`shares_look`).
static LAST_LOOK_US: AtomicU64 = AtomicU64::new(0);
/// When the last raw motion packet arrived (µs since start; 0: never).
static LAST_MOTION_US: AtomicU64 = AtomicU64::new(0);
static LATCH: std::sync::Mutex<(usize, u64, u32, i32, i32)> = std::sync::Mutex::new((0, 0, 0, 0, 0));
/// Most recent title window seen by [`window_message`] or a captured
/// [`set_captured`] call, so uncaptured calls during focus loss cannot record
/// a foreign foreground window.
static GAME_WINDOW: AtomicUsize = AtomicUsize::new(0);
/// The window raw input was registered for.
static RAW_WINDOW: AtomicUsize = AtomicUsize::new(0);
/// The raw-input thread owns `WM_INPUT` (`LARP_RAWINPUT_THREAD=1`); paused
/// while unfocused or parked for a live foreign owner.
static RAWINPUT_THREAD: AtomicBool = AtomicBool::new(false);
/// Consecutive 1 s checks allowed to reclaim raw mouse input before treating
/// contention as persistent and handing over permanently to the game window.
const RAW_OWNER_RECLAIM_MAX_STREAK: u8 = 3;
/// Consecutive healthy ticks owning raw mouse input before clearing the reclaim
/// streak so repeated transient overlay takeovers keep recovering.
const RAW_OWNER_HEALTHY_RESET_TICKS: u8 = 2;

thread_local! {
    /// Active `look_pull` calls on this thread: (real return, block).
    static LOOK_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

fn now_us() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64
}

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

/// The look hook is in: the mouse aims 1:1.
pub fn installed() -> bool {
    BASE.load(Ordering::Acquire) != 0
}

/// Installs the look hook if mouse and keyboard is on (`bindings.ini`), its
/// `NativeAim` not off and the image (`blake3_hex`) is [`BUILD`]. Call
/// before the title runs.
pub fn install_for(blake3_hex: &str, base: usize) {
    let Some(aim) = crate::modules::gameinput::aim_settings() else { return };
    if !aim.native {
        tracing::info!("mouse aiming: through the right stick (NativeAim = 0)");
        return;
    }
    if blake3_hex != BUILD {
        tracing::info!("mouse aiming: through the right stick (no look hook for this build)");
        return;
    }
    // SAFETY: the image of [`BUILD`] at `base`, before the title runs.
    unsafe { install(base, aim.sensitivity, aim.invert_y, aim.menus, aim.vehicle, aim.aircraft) };
}

/// Installs the look hook: `base` the title's image, of [`BUILD`];
/// `sensitivity` radians per count (`None`: the default), `invert_y` up and
/// down swapped, and the look's scales in a vehicle and an aircraft.
///
/// # Safety
/// `base` is the mapped title image of [`BUILD`], and no title thread runs.
pub unsafe fn install(
    base: usize,
    sensitivity: Option<f32>,
    invert_y: bool,
    menus: bool,
    vehicle_scale: f32,
    aircraft_scale: f32,
) {
    let sens = sensitivity.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(DEFAULT_SENS).clamp(0.00005, 0.05);
    SENS_BITS.store(sens.to_bits(), Ordering::Relaxed);
    INVERT_Y.store(invert_y, Ordering::Relaxed);
    VEH_SENS_BITS.store(vehicle_scale.clamp(0.05, 10.0).to_bits(), Ordering::Relaxed);
    AIR_SENS_BITS.store(aircraft_scale.clamp(0.05, 10.0).to_bits(), Ordering::Relaxed);
    let stub = match callhook::after_stub(look_returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!("mouse aiming: not in, its return stub was not made: {e}");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    BASE.store(base, Ordering::Release);
    // SAFETY: the caller's promise; `hook_entry` compares the prologue first.
    match unsafe { callhook::hook_entry(base + LOOK_PULL, &LOOK_PULL_PROLOGUE, look_entered) } {
        Ok(()) => {
            tracing::info!(
                at = format_args!("{:#x}", PREFERRED + LOOK_PULL),
                sensitivity = sens,
                invert_y,
                "mouse aiming: 1:1 through the title's look (released on its menus, F10 and the weapon wheel)"
            );
            // SAFETY: as this function.
            if menus {
                unsafe { install_menus(base) };
            }
            if rawinput_thread_asked() {
                let _ = start_raw_input_thread();
            }
        }
        Err(e) => {
            BASE.store(0, Ordering::Release);
            tracing::warn!("mouse aiming: not in, the look's entry is not the code expected: {e}");
        }
    }
}

unsafe extern "C" fn look_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers and return slot.
    let regs = unsafe { &mut *regs };
    let block = regs.rcx;
    if !ptr_ok(block) {
        return;
    }
    LOOK_CALLS.with(|c| c.borrow_mut().push((regs.ret, block)));
    regs.ret = AFTER.load(Ordering::Relaxed) as u64;
}

unsafe extern "C" fn look_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, block)) = LOOK_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: the stub's return-address slot.
    unsafe { *slot = ret };
    let base = BASE.load(Ordering::Relaxed);
    // In a car or an aircraft the look is the sensitivity times what the
    // settings give it (`VehicleSensitivity`, `AircraftSensitivity`), and
    // a weapon aimed on foot times its own (`look_scale`).
    let (veh, air) = (f32::from_bits(VEH_SENS_BITS.load(Ordering::Relaxed)), f32::from_bits(AIR_SENS_BITS.load(Ordering::Relaxed)));
    // The seat is read only when a multiplier asks for it.
    let scale = if veh == 1.0 && air == 1.0 {
        1.0
    } else {
        match crate::vehicle::seat() {
            crate::vehicle::Seat::AircraftPilot => air,
            crate::vehicle::Seat::Driver | crate::vehicle::Seat::Passenger => veh,
            crate::vehicle::Seat::None => 1.0,
        }
    };
    let sens = f32::from_bits(SENS_BITS.load(Ordering::Relaxed)) * look_scale() * scale;
    // SAFETY: `block` is the live `LookInputBlock` the look just filled.
    let (zoom_x, zoom_y) = unsafe {
        (
            (block as *const u8).add(0x30).cast::<f32>().read_unaligned(),
            (block as *const u8).add(0x34).cast::<f32>().read_unaligned(),
        )
    };
    let Some((sx, sy)) = look_scales(zoom_x, zoom_y, steady_fix()) else {
        // Steady and the title locked the look on this block (both scales
        // zeroed): add nothing and hold the motion for another block.
        return;
    };
    let inv_y = INVERT_Y.load(Ordering::Relaxed);
    // For Frame Warp's online camera calibration: radians per raw mouse count
    // on each axis (the same sign convention as the observed camera delta).
    let fw_scale = [sens * sx, if inv_y { sens * sy } else { -sens * sy }];
    let (dx, dy) = take_delta(block as usize, engine_ms(), fw_scale);
    if dx == 0 && dy == 0 {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: `block` is the live `LookInputBlock` the look just filled;
        // the engine clock lies in the image's data.
        unsafe {
            // RAGE axes: mouse right turns clockwise (heading down), mouse
            // up (dy < 0) raises the pitch.
            let dh = -(dx as f32) * sens * sx;
            let dp = if inv_y { dy as f32 } else { -(dy as f32) } * sens * sy;
            let heading = (block as *mut u8).cast::<f32>();
            let pitch = (block as *mut u8).add(0x04).cast::<f32>();
            let (h, p) = (heading.read_unaligned(), pitch.read_unaligned());
            heading.write_unaligned(if h.is_finite() { h + dh } else { dh });
            pitch.write_unaligned(if p.is_finite() { p + dp } else { dp });
            // As a pad's look would leave it: the input fresh, now.
            let now_ms = ((base + ENGINE_TIME_MS) as *const u32).read_unaligned();
            (block as *mut u8).add(0x8c).cast::<f32>().write_unaligned(1.0);
            (block as *mut u8).add(0x90).cast::<u32>().write_unaligned(now_ms);
            (block as *mut u8).add(0x94).write(1);
        }
    });
}

/// The counts for one run of the look on `block`, with the engine's
/// millisecond clock at that moment and the radians-per-count `scale` for
/// Frame Warp's input watermark.
fn take_delta(block: usize, engine_ms: u32, scale: [f32; 2]) -> (i32, i32) {
    let now = now_us();
    let last = LAST_LOOK_US.swap(now, Ordering::Relaxed);
    let stale = if swipe_fix() { SWIPE_STALE_US } else { STALE_US };
    let steady = steady_fix();
    let blocked = !CAPTURED.load(Ordering::Relaxed)
        || radial_wheel_active()
        || STICK_ROUTED.load(Ordering::Relaxed)
        || map_wheel_now();
    // Steady: PR #6923's freshness (a hitch keeps its motion only while the
    // mouse was moving; the swipe fix raises the hitch ceiling from 250 ms
    // to this tree's 350 ms). Off: the old gap-only rule, exactly.
    let fresh = if steady {
        let cap = if swipe_fix() { SWIPE_STALE_US } else { HITCH_US };
        let since_motion = now.saturating_sub(LAST_MOTION_US.load(Ordering::Relaxed));
        last != 0 && motion_fresh(now.saturating_sub(last), since_motion, cap)
    } else {
        now.saturating_sub(last) <= stale
    };
    if blocked || !fresh {
        if steady && !blocked {
            // An ask whose motion was not fresh: count what was thrown away
            // (taking empties the tally, as the old clear did).
            let (dx, dy) = RAW.take();
            let counts = dx.unsigned_abs().saturating_add(dy.unsigned_abs());
            note_look_stats(0, counts > 0, now);
        } else {
            RAW.clear();
        }
        larp_gpu::framewarp::discard_mouse();
        return (0, 0);
    }
    let mut latch = LATCH.lock().unwrap_or_else(|e| e.into_inner());
    let (last_block, last_us, last_engine, last_dx, last_dy) = *latch;
    let elapsed = now.saturating_sub(last_us);
    if shares_look(block, last_block, engine_ms, last_engine, elapsed, swipe_fix()) {
        return (last_dx, last_dy);
    }
    let (dx, dy) = RAW.take();
    if steady_fix() {
        let counts = dx.unsigned_abs().saturating_add(dy.unsigned_abs());
        note_look_stats(counts, false, now);
    }
    // Only a fresh drain advances Frame Warp's consumed-input watermark.
    larp_gpu::framewarp::mark_input_consumed(scale);
    *latch = (block, now, engine_ms, dx, dy);
    (dx, dy)
}

/// The engine's millisecond clock (`ENGINE_TIME_MS`), 0 when the image is
/// not known.
fn engine_ms() -> u32 {
    let base = BASE.load(Ordering::Relaxed);
    if base == 0 {
        return 0;
    }
    // SAFETY: `base + ENGINE_TIME_MS` lies inside the image's data.
    unsafe { ((base + ENGINE_TIME_MS) as *const u32).read_unaligned() }
}

/// Whether the mouse is captured for the look now.
pub fn captured() -> bool {
    CAPTURED.load(Ordering::Relaxed)
}

/// Routes raw mouse motion to the pad's right stick (`take_stick_delta`) rather
/// than to the 1:1 look: the weapon wheel, a right-stick minigame, a puzzle
/// drag. The counts gathered before the change are dropped.
pub fn set_stick_routed(on: bool) {
    if STICK_ROUTED.swap(on, Ordering::Relaxed) != on {
        STICK_DX.store(0, Ordering::Relaxed);
        STICK_DY.store(0, Ordering::Relaxed);
        larp_gpu::framewarp::set_look_locked(on);
        larp_gpu::framewarp::discard_mouse();
    }
}

/// The raw counts routed to the stick since they were last taken.
pub fn take_stick_delta() -> [i32; 2] {
    [STICK_DX.swap(0, Ordering::AcqRel), STICK_DY.swap(0, Ordering::AcqRel)]
}

/// Scales the look by `scale` (1.0: no change) from the next look on: the
/// mouse and keyboard's aiming sensitivity while a weapon is aimed on foot
/// (`LARP_ADS_SENS`, set by `gameinput::mnk` each poll).
pub fn set_look_scale(scale: f32) {
    let bits = if scale.is_finite() && scale > 0.0 && (scale - 1.0).abs() > 1e-4 { scale.to_bits() } else { 0 };
    LOOK_SCALE_BITS.store(bits, Ordering::Relaxed);
}

/// The look's multiplier now ([`set_look_scale`]; 1.0 when it is not set).
fn look_scale() -> f32 {
    match LOOK_SCALE_BITS.load(Ordering::Relaxed) {
        0 => 1.0,
        bits => f32::from_bits(bits),
    }
}

/// Captures the mouse (`on`) for the look in `hwnd`, or lets it go: held in
/// the client area while captured. Called every poll; the counts gathered
/// while not captured are dropped.
pub fn set_captured(hwnd: *mut std::ffi::c_void, on: bool) {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ClipCursor, GetClientRect};
    let was = CAPTURED.swap(on, Ordering::Relaxed);
    if !on {
        RAW.clear();
        STICK_DX.store(0, Ordering::Relaxed);
        STICK_DY.store(0, Ordering::Relaxed);
        larp_gpu::framewarp::set_look_locked(true);
        larp_gpu::framewarp::discard_mouse();
        if was {
            // SAFETY: releases the clip.
            unsafe { ClipCursor(std::ptr::null()) };
        }
        return;
    }
    if !hwnd.is_null() {
        GAME_WINDOW.store(hwnd as usize, Ordering::Relaxed);
    }
    larp_gpu::framewarp::set_look_locked(STICK_ROUTED.load(Ordering::Relaxed));
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a window of this process; plain queries and a clip.
    unsafe {
        if GetClientRect(hwnd, &mut rect) == 0 {
            return;
        }
        let mut tl = POINT { x: rect.left, y: rect.top };
        let mut br = POINT { x: rect.right, y: rect.bottom };
        if ClientToScreen(hwnd, &mut tl) == 0 || ClientToScreen(hwnd, &mut br) == 0 || br.x - tl.x <= 4 || br.y - tl.y <= 4 {
            return;
        }
        let clip = RECT { left: tl.x + 1, top: tl.y + 1, right: br.x - 1, bottom: br.y - 1 };
        ClipCursor(&clip);
    }
}

/// A mouse packet for the look, while the mouse is captured.
fn raw_packet(lparam: isize) {
    if CAPTURED.load(Ordering::Relaxed) {
        crate::vehicle::note_mouse_motion();
        raw_input(lparam);
    }
}

/// The raw-input thread's window procedure: the mouse's packets, as the
/// title's window would have had them.
extern "system" fn raw_input_sink(
    hwnd: windows_sys::Win32::Foundation::HWND,
    message: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    if message == wm::WM_INPUT {
        raw_packet(lparam);
    }
    // SAFETY: the default procedure for a window of ours.
    unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// Starts the thread of `LARP_RAWINPUT_THREAD=1` (or PR #6923's
/// `LARP_MOUSE_RAW_THREAD=1`): a message-only window
/// registered with `RIDEV_INPUTSINK` at the highest priority, so an 8 kHz
/// mouse's packets are drained as they arrive, not once a title frame
/// (LarpCeption d2f1ae8). False when it is not in: the title's window has
/// the packets then.
fn start_raw_input_thread() -> bool {
    use std::sync::mpsc;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RIDEV_INPUTSINK, RegisterRawInputDevices};
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    let (tx, rx) = mpsc::sync_channel::<Result<(), &'static str>>(1);
    let spawned = std::thread::Builder::new().name("larp-rawinput".to_owned()).spawn(move || {
        // SAFETY: plain Win32 calls on this thread: its own window class and
        // its own message-only window.
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            let instance = GetModuleHandleW(std::ptr::null());
            let class: Vec<u16> = "larp.rawinput\0".encode_utf16().collect();
            let window_class = wm::WNDCLASSW {
                lpfnWndProc: Some(raw_input_sink),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            if wm::RegisterClassW(&window_class) == 0 {
                let _ = tx.send(Err("RegisterClassW failed"));
                return;
            }
            let window = wm::CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                wm::HWND_MESSAGE,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if window.is_null() {
                let _ = tx.send(Err("CreateWindowExW(HWND_MESSAGE) failed"));
                return;
            }
            let device = RAWINPUTDEVICE {
                usUsagePage: 0x01,
                usUsage: 0x02,
                dwFlags: RIDEV_INPUTSINK,
                hwndTarget: window,
            };
            if RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
                let _ = wm::DestroyWindow(window);
                let _ = tx.send(Err("RegisterRawInputDevices(RIDEV_INPUTSINK) failed"));
                return;
            }
            RAWINPUT_THREAD.store(true, Ordering::Release);
            let _ = tx.send(Ok(()));
            // PR #6923's ownership check (once a second): park for a live
            // foreign owner or unfocused game, reclaim transient redirects
            // after focus returns, and hand over on persistent contention or
            // explicit unregistration (VODKA ff08ad60 / e9debac0).
            let _ = wm::SetTimer(window, 1, 1000, None);
            let mut reclaim = ReclaimState::default();
            let mut message: wm::MSG = std::mem::zeroed();
            while wm::GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                if message.message == wm::WM_TIMER && message.wParam == 1 {
                    if !check_raw_mouse_owner(window, &mut reclaim) {
                        break;
                    }
                    continue;
                }
                wm::DispatchMessageW(&message);
            }
            RAWINPUT_THREAD.store(false, Ordering::Release);
            RAW_WINDOW.store(0, Ordering::Relaxed);
            let _ = wm::KillTimer(window, 1);
            let _ = wm::DestroyWindow(window);
        }
    });
    if spawned.is_err() {
        tracing::warn!("mouse aiming: the raw-input thread did not start; the title's window has the mouse");
        return false;
    }
    match rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(Ok(())) => {
            tracing::info!("mouse aiming: the mouse's raw input is on its own thread (LARP_RAWINPUT_THREAD=1)");
            true
        }
        Ok(Err(why)) => {
            tracing::warn!(why, "mouse aiming: no raw-input thread; the title's window has the mouse");
            false
        }
        Err(_) => {
            tracing::warn!("mouse aiming: the raw-input thread did not answer; the title's window has the mouse");
            false
        }
    }
}

/// A window message for the look: raw input registered for the window the
/// first time it sends one, and `WM_INPUT`'s counts gathered while
/// captured. Every message goes on to the window.
pub fn window_message(hwnd: *mut std::ffi::c_void, message: u32, lparam: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_INPUT;
    if !hwnd.is_null() {
        GAME_WINDOW.store(hwnd as usize, Ordering::Relaxed);
    }
    if !installed() || hwnd.is_null() {
        return;
    }
    // With the raw-input thread, the mouse's packets go to its own message
    // window and none reaches the title's (`LARP_RAWINPUT_THREAD=1`).
    if RAWINPUT_THREAD.load(Ordering::Acquire) {
        return;
    }
    // The window with the focus (the title's or the one shown in), on its
    // own thread; again only when the focus moves to another of ours.
    // SAFETY: a plain query.
    let foreground = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if foreground == hwnd && RAW_WINDOW.swap(hwnd as usize, Ordering::Relaxed) != hwnd as usize {
        register_raw(hwnd);
    }
    if message == WM_INPUT {
        raw_packet(lparam);
    }
}

fn register_raw(hwnd: *mut std::ffi::c_void) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    // The mouse (generic desktop page, usage 2), its messages to `hwnd`.
    let rid = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: 0, hwndTarget: hwnd };
    // SAFETY: one device entry for a window of this process, on its thread.
    if unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        tracing::warn!(error = %std::io::Error::last_os_error(), "mouse aiming: raw mouse input not registered");
    } else {
        tracing::info!("mouse aiming: raw mouse input registered on the game window");
    }
}

fn raw_input(lparam: isize) {
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE,
    };
    let mut buf = [0u64; 8];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: a buffer as large as a mouse's RAWINPUT (48 bytes on x64).
    let read = unsafe {
        GetRawInputData(lparam as HRAWINPUT, RID_INPUT, buf.as_mut_ptr().cast(), &mut size, size_of::<RAWINPUTHEADER>() as u32)
    };
    if read == u32::MAX || (read as usize) < size_of::<RAWINPUTHEADER>() {
        return;
    }
    // SAFETY: aligned, and at least the header was read.
    let raw = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
    if raw.header.dwType != RIM_TYPEMOUSE {
        return;
    }
    // SAFETY: a mouse's input.
    let mouse = unsafe { &raw.data.mouse };
    // Relative motion only (a tablet's absolute positions are left out).
    if mouse.usFlags & MOUSE_MOVE_ABSOLUTE as u16 == 0 {
        // At least 4 raw counts in one packet: nudging the desk is not the
        // mouse (live prompts follow the last device used).
        if mouse.lLastX.saturating_abs().saturating_add(mouse.lLastY.saturating_abs()) >= 4 {
            crate::modules::gameinput::note_input(crate::modules::gameinput::LastInput::KeyboardMouse);
        }
        if STICK_ROUTED.load(Ordering::Relaxed) {
            STICK_DX.fetch_add(mouse.lLastX, Ordering::Relaxed);
            STICK_DY.fetch_add(mouse.lLastY, Ordering::Relaxed);
        } else {
            if mouse.lLastX != 0 || mouse.lLastY != 0 {
                LAST_MOTION_US.store(now_us(), Ordering::Relaxed);
            }
            RAW.add(mouse.lLastX, mouse.lLastY);
            larp_gpu::framewarp::record_mouse_counts(mouse.lLastX, mouse.lLastY);
        }
    }
}

/// Whether a HUD component of `hash` shows, in the HUD manager's sorted
/// table (`entries`, `count` 16-byte entries), as the title's own HUD
/// test judges it.
///
/// # Safety
/// `entries` points at `count` entries of the live table.
unsafe fn hud_comp_visible(base: usize, entries: u64, count: usize, hash: u32) -> bool {
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let entry = entries + (mid * 16) as u64;
        // SAFETY: inside the table (the caller).
        let entry_hash = unsafe { (entry as *const u32).read_unaligned() };
        match entry_hash.cmp(&hash) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => {
                // SAFETY: pointers checked before each read.
                unsafe {
                    let comp = ((entry + 8) as *const u64).read_unaligned();
                    if !ptr_ok(comp) {
                        return false;
                    }
                    let vtbl = (comp as *const u64).read_unaligned();
                    if !ptr_ok(vtbl) || ((vtbl + 0x28) as *const u64).read_unaligned() != (base + HUD_STD_STATE_VFN) as u64 {
                        return false;
                    }
                    if ((comp + 0x3a) as *const u8).read() != 2 || ((comp + 0x38) as *const u16).read_unaligned() != 0 {
                        return false;
                    }
                    let vis = ((comp + 0x34) as *const u32).read_unaligned();
                    return (vis & 2) != 0 || (vis & 1) == 0;
                }
            }
        }
    }
    false
}

/// The HUD manager's table: (entries, count), where it reads.
///
/// # Safety
/// `base` is the title's image of [`BUILD`].
unsafe fn hud_table(base: usize) -> Option<(u64, usize)> {
    // SAFETY: the image's data (the caller), pointers checked.
    unsafe {
        let mgr = ((base + UI_HUD_MGR) as *const u64).read_unaligned();
        if !ptr_ok(mgr) {
            return None;
        }
        let entries = ((mgr + 0x20) as *const u64).read_unaligned();
        let count = ((mgr + 0x28) as *const u16).read_unaligned() as usize;
        ((1..=4096).contains(&count) && ptr_ok(entries)).then_some((entries, count))
    }
}

/// The weapon / equipment / radio wheel shows (and no pause or shop menu).
pub fn radial_wheel_active() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || map_active() {
        return false;
    }
    // SAFETY: `BASE` is set only for the image of [`BUILD`].
    unsafe {
        let byte = |rva: usize| *((base + rva) as *const u8);
        if byte(UI_FRONTEND_ACTIVE) != 0
            || byte(USER_PAUSE) != 0
            || byte(MENU_PAUSE) != 0
            || byte(SYS_PAUSE) != 0
            || ((base + LOCAL_PLAYER) as *const u64).read_unaligned() == 0
        {
            return false;
        }
        let Some((entries, count)) = hud_table(base) else { return false };
        if hud_comp_visible(base, entries, count, HUD_PAUSE_MENU) || hud_comp_visible(base, entries, count, HUD_SHOP_MENU) {
            return false;
        }
        hud_comp_visible(base, entries, count, HUD_QUICK_SELECT)
    }
}

/// Why the mouse is not the look's now, of the title's screens: frontend,
/// pause, no player yet, the pause or shop menu, a modal; `None` in the
/// world (the weapon wheel included).
pub fn menu_or_paused() -> Option<&'static str> {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return None;
    }
    if map_active() {
        return Some("map");
    }
    // SAFETY: `BASE` is set only for the image of [`BUILD`].
    unsafe {
        let byte = |rva: usize| *((base + rva) as *const u8);
        if byte(UI_FRONTEND_ACTIVE) != 0 {
            return Some("frontend");
        }
        if byte(USER_PAUSE) != 0 {
            return Some("user_pause");
        }
        if byte(MENU_PAUSE) != 0 {
            return Some("menu_pause");
        }
        if byte(SYS_PAUSE) != 0 {
            return Some("sys_pause");
        }
        if ((base + LOCAL_PLAYER) as *const u64).read_unaligned() == 0 {
            return Some("no_local_player");
        }
        if let Some((entries, count)) = hud_table(base) {
            if hud_comp_visible(base, entries, count, HUD_PAUSE_MENU) {
                return Some("pause_menu");
            }
            if hud_comp_visible(base, entries, count, HUD_SHOP_MENU) {
                return Some("shop_menu");
            }
            if hud_comp_visible(base, entries, count, HUD_QUICK_SELECT) {
                return None;
            }
        }
        if ((base + EXTRA_PAUSE) as *const u32).read_unaligned() != 0 {
            return Some("extra_pause");
        }
        let modal = ((base + UI_MODAL_MGR) as *const u64).read_unaligned();
        if ptr_ok(modal) && ((modal + 0x14) as *const u32).read_unaligned() != 0 {
            return Some("modal");
        }
    }
    None
}

// ---- The map and the menus (Darner's map and fwui hooks) ----

// The map's globals and functions and their first bytes: title data (`larp_title`).
larp_title::items!("crates-larp-hle-src-mouselook--2");
/// The map counts as open this long after its handler last updated.
const MAP_UPDATE_STALE_US: u64 = 250_000;
/// Map drag: Darner's default 2.5, at which the map follows the cursor 1:1.
const MAP_DRAG_SENS: f32 = 2.5;

// The screens' and widgets' functions and their first bytes: title data (`larp_title`).
larp_title::items!("crates-larp-hle-src-mouselook--3");

static MAP_CAM_AFTER: AtomicUsize = AtomicUsize::new(0);
static LIVE_MAP_HANDLER: AtomicUsize = AtomicUsize::new(0);
static LIVE_MAP_CAM: AtomicUsize = AtomicUsize::new(0);
static LAST_MAP_UPDATE_US: AtomicU64 = AtomicU64::new(0);
static MAP_HOOKED: AtomicBool = AtomicBool::new(false);
static MAP_ZOOM_HOOKED: AtomicBool = AtomicBool::new(false);
static MAP_HELPERS_OK: AtomicBool = AtomicBool::new(false);
static MAP_RAYCAST_OK: AtomicBool = AtomicBool::new(false);
static LOGGED_MAP: AtomicBool = AtomicBool::new(false);
/// The menus' and the map's mouse is on (`MenuMouse`, its hooks tried).
static MENUS_ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Active `get_map_cam` calls from the map's update on this thread: the real return.
    static MAP_CAM_CALLS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

use crate::modules::gameinput::menumouse::{self as mm, UiMode};

/// What the mouse does on the world map (`LARP_MAP_MOUSE`; unset or anything
/// else: the cursor, clicks, drag and wheel as before).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapMouse {
    /// Cursor, click, drag and wheel zoom about the cursor.
    #[default]
    Full,
    /// `wheel`: the wheel only, each notch zooming as a trigger press does;
    /// the mouse stays captured (no cursor), its buttons keep their play
    /// actions, and the map is moved with the keys.
    Wheel,
}

fn map_mouse_of(value: Option<&str>) -> MapMouse {
    match value.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("wheel") => MapMouse::Wheel,
        _ => MapMouse::Full,
    }
}

fn map_mouse() -> MapMouse {
    static MODE: OnceLock<MapMouse> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = map_mouse_of(std::env::var("LARP_MAP_MOUSE").ok().as_deref());
        if mode != MapMouse::Full {
            tracing::info!(?mode, "menu mouse: the map takes the mouse as LARP_MAP_MOUSE says");
        }
        mode
    })
}

/// The map takes only the wheel (`LARP_MAP_MOUSE=wheel`): the mouse stays
/// captured, its buttons are the bindings', and each notch is a trigger press.
pub fn map_wheel_only() -> bool {
    map_mouse() == MapMouse::Wheel
}

/// Whether the wheel-only map is open now.
pub fn map_wheel_now() -> bool {
    map_wheel_only() && map_active()
}

/// How far a drag of the map moves it (`LARP_MAP_DRAG_SENS`, 2.5: the map
/// follows the cursor 1:1; `LARP_MAP_DRAG_INVERT=1` turns the drag around).
fn map_drag_sens() -> f32 {
    static SENS: OnceLock<f32> = OnceLock::new();
    *SENS.get_or_init(|| {
        std::env::var("LARP_MAP_DRAG_SENS")
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(MAP_DRAG_SENS)
            .clamp(0.05, 50.0)
    })
}

fn map_drag_invert() -> bool {
    static INVERT: OnceLock<bool> = OnceLock::new();
    *INVERT.get_or_init(|| std::env::var("LARP_MAP_DRAG_INVERT").is_ok_and(|v| v.trim() == "1"))
}

/// The sign a drag's world delta is multiplied by: -1 with
/// `LARP_MAP_DRAG_INVERT=1`.
fn map_drag_sign() -> f32 {
    if map_drag_invert() { -1.0 } else { 1.0 }
}

/// What the mouse is for now: the map, a menu, or the world (also with F10
/// open, or without the hooks).
pub fn ui_mode() -> UiMode {
    if !MENUS_ON.load(Ordering::Relaxed) || crate::modules::gameinput::f10_open() {
        return UiMode::None;
    }
    if map_active() {
        // `wheel` leaves the map to the keys: no cursor of ours.
        return if map_wheel_only() { UiMode::None } else { UiMode::Map };
    }
    if menu_or_paused().is_some() { UiMode::Menu } else { UiMode::None }
}

/// The wheel zooms the map about the cursor (else the triggers zoom it).
pub fn map_zoom_hooked() -> bool {
    MAP_ZOOM_HOOKED.load(Ordering::Relaxed)
}

fn image_bytes(base: usize, rva: usize, n: usize) -> &'static [u8] {
    // SAFETY: inside the image of [`BUILD`] (its offsets).
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct Vec4([f32; 4]);

#[repr(C)]
struct HitTarget {
    widget: u64,
    slot_idx: i32,
    sub_idx: i32,
    item_id0: i32,
    item_id1: i32,
}

impl HitTarget {
    fn widget(widget: u64) -> Self {
        Self { widget, slot_idx: -1, sub_idx: -1, item_id0: -1, item_id1: -1 }
    }
}

unsafe fn widget_from_holder(holder: u64) -> Option<u64> {
    if !ptr_ok(holder) {
        return None;
    }
    // SAFETY: a widget holder (the title's widget getter reads `+0x10`).
    let w = unsafe { ((holder + 0x10) as *const u64).read_unaligned() };
    ptr_ok(w).then_some(w)
}

unsafe fn widget_visible(w: u64) -> bool {
    if !ptr_ok(w) {
        return false;
    }
    // SAFETY: an `fwuiWidget`; as the title's visibility test reads it.
    unsafe {
        ptr_ok((w as *const u64).read_unaligned())
            && ((w + 0x148) as *const u32).read_unaligned() & 0x400 == 0
            && ((w + 0x153) as *const u8).read() == 1
            && ((w + 0x155) as *const u8).read() == 1
    }
}

unsafe fn map_handler_bound(base: usize, handler: u64) -> bool {
    if base == 0 || !ptr_ok(handler) {
        return false;
    }
    // SAFETY: checked pointer; the handler's vtable, its behaviour active
    // (`+0x3c`) and its input bound (`+0x48`).
    unsafe {
        (handler as *const u64).read_unaligned() == (base + MAP_INPUT_HANDLER_VTABLE) as u64
            && ((handler + 0x3c) as *const u8).read() != 0
            && ptr_ok(((handler + 0x48) as *const u64).read_unaligned())
    }
}

unsafe fn map_active_at(base: usize, handler: u64, cam: u64, recent: bool) -> bool {
    // SAFETY: the handler checked first; the camera a visible widget with a viewport.
    unsafe {
        if !recent || !map_handler_bound(base, handler) {
            return false;
        }
        let cam = if ptr_ok(cam) && cam & 0x0f == 0 {
            cam
        } else {
            match widget_from_holder(((handler + 0x30) as *const u64).read_unaligned()) {
                Some(c) => c,
                None => return false,
            }
        };
        widget_visible(cam) && ptr_ok(((cam + 0x1c0) as *const u64).read_unaligned())
    }
}

/// The title's map is open and updating.
pub fn map_active() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !MAP_HOOKED.load(Ordering::Relaxed) {
        return false;
    }
    let last = LAST_MAP_UPDATE_US.load(Ordering::Acquire);
    let recent = last != 0 && now_us().saturating_sub(last) <= MAP_UPDATE_STALE_US;
    // SAFETY: the image of [`BUILD`].
    unsafe {
        map_active_at(
            base,
            LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64,
            LIVE_MAP_CAM.load(Ordering::Acquire) as u64,
            recent,
        )
    }
}

fn forget_map() {
    LIVE_MAP_HANDLER.store(0, Ordering::Release);
    LIVE_MAP_CAM.store(0, Ordering::Release);
    LAST_MAP_UPDATE_US.store(0, Ordering::Release);
    mm::set_map_cursor_active(false);
}

unsafe extern "C" fn map_update_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let handler = unsafe { (*regs).rcx };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: checked pointers.
    unsafe {
        if base == 0
            || !ptr_ok(handler)
            || (handler as *const u64).read_unaligned() != (base + MAP_INPUT_HANDLER_VTABLE) as u64
        {
            return;
        }
        if map_handler_bound(base, handler) {
            LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
            LAST_MAP_UPDATE_US.store(now_us().max(1), Ordering::Release);
        } else if LIVE_MAP_HANDLER.load(Ordering::Relaxed) == handler as usize {
            forget_map();
        }
    }
}

unsafe extern "C" fn map_bind_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let handler = unsafe { (*regs).rcx };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: checked pointers.
    unsafe {
        if !map_handler_bound(base, handler) {
            return;
        }
        LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
        LAST_MAP_UPDATE_US.store(now_us().max(1), Ordering::Release);
        if let Some(cam) = widget_from_holder(((handler + 0x30) as *const u64).read_unaligned())
            && cam & 0x0f == 0
        {
            LIVE_MAP_CAM.store(cam as usize, Ordering::Release);
        }
    }
}

unsafe extern "C" fn map_unbound(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let handler = unsafe { (*regs).rcx as usize };
    if handler != 0 && LIVE_MAP_HANDLER.load(Ordering::Acquire) == handler {
        forget_map();
    }
}

/// The map re-centres its cursor (`call MAP_SET_CURSOR_NORM` in its
/// handler): to the mouse's, while the mouse has the map.
unsafe extern "C" fn map_center_cursor_before(regs: *mut Regs) {
    if ui_mode() != UiMode::Map || !mm::map_cursor_active() {
        return;
    }
    // SAFETY: `callhook`'s saved registers.
    let regs = unsafe { &*regs };
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !ptr_ok(regs.rcx) || !ptr_ok(regs.rdx) {
        return;
    }
    // SAFETY: `rdx` the call's cursor buffer (`[f32; 4]` on its stack).
    unsafe {
        (regs.rdx as *mut [f32; 2]).write_unaligned(mm::cursor_norm());
        if MAP_HELPERS_OK.load(Ordering::Relaxed) && ((regs.rcx + 0x159) as *const u8).read() == 0 {
            let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
            set_active(regs.rcx, 1);
        }
    }
}

unsafe extern "C" fn map_get_cam_before(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers and return slot.
    let regs = unsafe { &mut *regs };
    MAP_CAM_CALLS.with(|c| c.borrow_mut().push(regs.ret));
    regs.ret = MAP_CAM_AFTER.load(Ordering::Relaxed) as u64;
}

unsafe fn ensure_map_cursor(base: usize, handler: u64) {
    if !MAP_HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: a live handler on the map's thread; as the map's handler starts its cursor.
    unsafe {
        if ((handler + 0x159) as *const u8).read() == 0 {
            let init: unsafe extern "C" fn(u64) = std::mem::transmute(base + MAP_INIT_CURSOR);
            let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
            init(handler);
            set_active(handler, 1);
        }
    }
}

unsafe fn after_pan_or_zoom(base: usize, handler: u64, cam: u64) {
    if !MAP_HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: live handler and camera; the helpers' prologues checked.
    unsafe {
        ((cam + 0x48b) as *mut u8).write(2);
        let on_drag_post: unsafe extern "C" fn(u64) = std::mem::transmute(base + MAP_ON_DRAG_POST);
        on_drag_post(cam);
        let mgr = ((base + MAP_MGR) as *const u64).read_unaligned();
        if ptr_ok(mgr) {
            let reset_idle: unsafe extern "C" fn(u64) = std::mem::transmute(base + MAP_MGR_RESET_IDLE);
            reset_idle(mgr);
        }
        let mark_panned: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_MARK_PANNED);
        mark_panned(handler, 1);
    }
}

unsafe fn cancel_pan_lerp(cam: u64) {
    // SAFETY: a live camera.
    unsafe {
        if ((cam + 0x350) as *const u32).read_unaligned() != 0 {
            ((cam + 0x350) as *mut u32).write_unaligned(0);
            ((cam + 0x478) as *mut u32).write_unaligned(0);
        }
    }
}

/// A drag as the world's motion under the cursor: both cursor points cast
/// onto the map's plane.
unsafe fn drag_world_delta(base: usize, cam: u64, step: mm::DragStep) -> Option<[f32; 2]> {
    if !MAP_RAYCAST_OK.load(Ordering::Relaxed) || step.prev_norm == step.cur_norm {
        return None;
    }
    let safe = |p: [f32; 2]| (0.02..=0.98).contains(&p[0]) && (0.12..=0.98).contains(&p[1]);
    let (a, b) = if safe(step.prev_norm) && safe(step.cur_norm) {
        (step.prev_norm, step.cur_norm)
    } else {
        let dx = (step.cur_norm[0] - step.prev_norm[0]).clamp(-0.8, 0.8);
        let dy = (step.cur_norm[1] - step.prev_norm[1]).clamp(-0.7, 0.7);
        ([0.5 - 0.5 * dx, 0.5 - 0.5 * dy], [0.5 + 0.5 * dx, 0.5 + 0.5 * dy])
    };
    // SAFETY: a live camera; the cast's prologue checked.
    unsafe {
        let viewport = ((cam + 0x1c0) as *const u64).read_unaligned();
        let plane = ((cam + 0x308) as *const f32).read_unaligned();
        if !ptr_ok(viewport) || !plane.is_finite() {
            return None;
        }
        let to_world: unsafe extern "C" fn(u64, *const [f32; 4], f32, *mut [f32; 4]) -> u8 =
            std::mem::transmute(base + MAP_SCREEN_NORM_TO_WORLD);
        let (pa, pb) = (Vec4([a[0], a[1], 0.0, 0.0]), Vec4([b[0], b[1], 0.0, 0.0]));
        let (mut wa, mut wb) = (Vec4([f32::NAN; 4]), Vec4([f32::NAN; 4]));
        if to_world(viewport, &pa.0, plane, &mut wa.0) == 0 || to_world(viewport, &pb.0, plane, &mut wb.0) == 0 {
            return None;
        }
        let k = map_drag_sens() / 2.5 * map_drag_sign();
        let (dx, dy) = ((wa.0[0] - wb.0[0]) * k, (wa.0[1] - wb.0[1]) * k);
        (dx.is_finite() && dy.is_finite() && (dx != 0.0 || dy != 0.0) && dx.hypot(dy) <= 8_000.0).then_some([dx, dy])
    }
}

/// Without the cast: pixels rotated by the map's heading over its zoom.
fn drag_pixels_delta(dx: i32, dy: i32, heading_deg: f32, zoom: f32) -> [f32; 2] {
    let (u, v) = (-(dx as f32), dy as f32);
    let zoom = if zoom.is_finite() && zoom > 0.05 { zoom } else { 1.0 };
    let (s, c) = if heading_deg.is_finite() { heading_deg.to_radians().sin_cos() } else { (0.0, 1.0) };
    let k = map_drag_sens() / zoom * map_drag_sign();
    [(u * c + v * s) * k, (v * c - u * s) * k]
}

unsafe extern "C" fn map_cam_returned(rax: u64, slot: *mut u64) {
    let Some(ret) = MAP_CAM_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: the stub's return-address slot.
    unsafe { *slot = ret };
    let base = BASE.load(Ordering::Acquire);
    let handler = LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64;
    let cam = rax;
    // SAFETY: pointers checked before the map's state is read.
    if base == 0 || !ptr_ok(cam) || cam & 0x0f != 0 || !unsafe { map_active_at(base, handler, cam, true) } {
        let _ = (mm::take_drag(), mm::take_zoom_wheel());
        return;
    }
    LIVE_MAP_CAM.store(cam as usize, Ordering::Release);
    LAST_MAP_UPDATE_US.store(now_us().max(1), Ordering::Release);
    if !LOGGED_MAP.swap(true, Ordering::Relaxed) {
        tracing::info!("menu mouse: the map is open, its cursor follows the mouse");
    }
    if ui_mode() != UiMode::Map {
        let _ = (mm::take_drag(), mm::take_zoom_wheel());
        return;
    }
    // Opening: what is queued waits.
    // SAFETY: a live camera.
    if unsafe { ((cam + 0x450) as *const u32).read_unaligned() } != 0 {
        return;
    }
    let drag = mm::take_drag();
    let wheel = mm::take_zoom_wheel();
    let follow = mm::map_cursor_active();
    if !follow && drag.is_none() && wheel == 0 {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: handler and camera live on this, the map's, thread; every
        // function called had its prologue checked at install.
        unsafe {
            if follow && MAP_HELPERS_OK.load(Ordering::Relaxed) {
                ensure_map_cursor(base, handler);
                // Not locked onto a blip or pulled toward one while the mouse points.
                ((cam + 0x48b) as *mut u8).write(2);
                let norm = mm::cursor_norm();
                let set_norm: unsafe extern "C" fn(u64, *const [f32; 2]) =
                    std::mem::transmute(base + MAP_SET_CURSOR_NORM);
                let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
                set_norm(handler, &norm);
                set_active(handler, 1);
            }
            if let Some(step) = drag {
                ensure_map_cursor(base, handler);
                cancel_pan_lerp(cam);
                let delta = drag_world_delta(base, cam, step).unwrap_or_else(|| {
                    let heading = ((cam + 0x238) as *const f32).read_unaligned();
                    let zoom = ((cam + 0x314) as *const f32).read_unaligned();
                    drag_pixels_delta(step.dx_px, step.dy_px, heading, zoom)
                });
                if delta.iter().all(|d| d.is_finite()) && delta != [0.0, 0.0] {
                    let d = Vec4([delta[0], delta[1], 0.0, 0.0]);
                    let add: unsafe extern "C" fn(u64, *const [f32; 4]) -> u8 =
                        std::mem::transmute(base + MAP_ADD_TARGET_DELTA);
                    let _ = add(cam, &d.0);
                    after_pan_or_zoom(base, handler, cam);
                }
            }
            if wheel != 0 && MAP_ZOOM_HOOKED.load(Ordering::Relaxed) {
                ensure_map_cursor(base, handler);
                cancel_pan_lerp(cam);
                if ((cam + 0x3cc) as *const u8).read() != 0 {
                    // An interior's map: out of it on a wheel down (unless the title locks it).
                    let mgr = ((base + MAP_MGR) as *const u64).read_unaligned();
                    let locked = ptr_ok(mgr) && ((mgr + 0x486) as *const u8).read() != 0;
                    if wheel < 0 && !locked && MAP_HELPERS_OK.load(Ordering::Relaxed) {
                        let set_interior: unsafe extern "C" fn(u64, u8, u8) =
                            std::mem::transmute(base + MAP_SET_INTERIOR_MODE);
                        let set_active: unsafe extern "C" fn(u64, u8) =
                            std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
                        set_interior(cam, 0, 1);
                        set_active(handler, 1);
                        after_pan_or_zoom(base, handler, cam);
                    }
                } else {
                    let factor = 1.24_f32.powf((wheel as f32 / 120.0).clamp(-12.0, 12.0));
                    if factor.is_finite() && factor > 0.0 {
                        let [x, y] = mm::cursor_norm();
                        let pivot = Vec4([x, y, 0.0, 0.0]);
                        let zoom: unsafe extern "C" fn(u64, f32, *const [f32; 4]) -> u8 =
                            std::mem::transmute(base + MAP_ZOOM_STEP_PIVOT);
                        let _ = zoom(cam, factor, &pivot.0);
                        after_pan_or_zoom(base, handler, cam);
                    }
                }
            }
        }
    });
}

unsafe fn focus_input_active(node: u64) -> bool {
    // SAFETY: checked pointers; as the title's focus test reads them.
    unsafe {
        ptr_ok(node) && {
            let p = ((node + 0x48) as *const u64).read_unaligned();
            ptr_ok(p) && ((p + 0x20) as *const u8).read() != 0
        }
    }
}

unsafe fn top_root_widget(mut w: u64) -> u64 {
    for _ in 0..16 {
        // SAFETY: checked pointers; the parent at `+0x70`.
        let parent = unsafe { ((w + 0x70) as *const u64).read_unaligned() };
        if !ptr_ok(parent) || parent == w {
            break;
        }
        w = parent;
    }
    w
}

unsafe fn widget_bounds(base: usize, w: u64) -> Option<[f32; 4]> {
    let mut rect = Vec4::default();
    // SAFETY: a live widget; the prologue checked.
    unsafe {
        let get: unsafe extern "C" fn(u64, *mut [f32; 4]) = std::mem::transmute(base + FWUI_GET_BOUNDS);
        get(w, &mut rect.0);
    }
    (rect.0.iter().all(|v| v.is_finite()) && rect.0[2] > 1e-4 && rect.0[3] > 1e-4).then_some(rect.0)
}

/// The area of `rect` (x, y, w, h) if it holds the point.
fn rect_area_at(rect: [f32; 4], px: f32, py: f32) -> Option<f32> {
    let [x, y, w, h] = rect;
    const EPS: f32 = 0.001;
    (w > 0.0 && h > 0.0 && px >= x - EPS && px <= x + w + EPS && py >= y - EPS && py <= y + h + EPS)
        .then_some(w * h)
}

#[derive(Clone, Copy)]
enum Hover {
    /// A focus controller's (`mgr == false`) or a focus manager's widget.
    Widget { mgr: bool, root: u64, widget: u64 },
    /// An item of a list.
    ListItem { mgr: bool, root: u64, list: u64, list_widget: u64, id0: i32 },
}

/// The smallest under the cursor wins.
fn consider(best: &mut Option<(f32, Hover)>, area: f32, hover: Hover) {
    if area > 0.0 && best.is_none_or(|(a, _)| area < a) {
        *best = Some((area, hover));
    }
}

unsafe fn hovered_list_item(base: usize, root: u64, px: f32, py: f32, depth: usize) -> Option<(i32, f32)> {
    // SAFETY: live widgets; the prologues checked.
    unsafe {
        if depth > 5 || !widget_visible(root) {
            return None;
        }
        let count = ((root + 0x16c) as *const i32).read_unaligned();
        let children = ((root + 0x170) as *const u64).read_unaligned();
        if !(1..=512).contains(&count) || !ptr_ok(children) {
            return None;
        }
        let dyn_list: unsafe extern "C" fn(u64) -> u64 = std::mem::transmute(base + FWUI_DYN_LIST_WIDGET);
        let item_id0: unsafe extern "C" fn(u64, i32) -> i32 = std::mem::transmute(base + FWUI_LIST_ITEM_ID0);
        let is_list = dyn_list(root) != 0;
        let mut best: Option<(i32, f32)> = None;
        for i in 0..count as usize {
            let child = ((children + (i * 8) as u64) as *const u64).read_unaligned();
            if !widget_visible(child) {
                continue;
            }
            if let Some((id, area)) = hovered_list_item(base, child, px, py, depth + 1)
                && best.is_none_or(|(_, a)| area < a)
            {
                best = Some((id, area));
            }
            if is_list
                && let Some(bounds) = widget_bounds(base, child)
                && let Some(area) = rect_area_at(bounds, px, py)
                && best.is_none_or(|(_, a)| area < a)
            {
                let id = item_id0(root, i as i32);
                if id != -1 {
                    best = Some((id, area));
                }
            }
        }
        best
    }
}

/// Walks a focus controller's (`mgr == false`) or a sibling focus
/// manager's tree for what is under the cursor; their layouts differ by a
/// few offsets.
#[allow(clippy::too_many_arguments)]
unsafe fn walk_focus(
    base: usize,
    mgr: bool,
    root: u64,
    node: u64,
    px: f32,
    py: f32,
    depth: usize,
    best: &mut Option<(f32, Hover)>,
) {
    let (children_at, count_at, list_at, focusable) =
        if mgr { (0x58, 0x60, 0x198, base + FWUI_IS_FOCUSABLE_2) } else { (0x60, 0x68, 0x1a8, base + FWUI_IS_FOCUSABLE_1) };
    // SAFETY: live focus nodes (checked as they are reached); prologues checked.
    unsafe {
        if depth > 6 || !focus_input_active(node) {
            return;
        }
        let focusable: unsafe extern "C" fn(u64) -> u8 = std::mem::transmute(focusable);
        let count = ((node + count_at) as *const u16).read_unaligned() as usize;
        let children = ((node + children_at) as *const u64).read_unaligned();
        if (1..=256).contains(&count) && ptr_ok(children) {
            for i in 0..count {
                let child = ((children + (i * 8) as u64) as *const u64).read_unaligned();
                if !focus_input_active(child) {
                    continue;
                }
                let Some(w) = widget_from_holder(((child + 0x30) as *const u64).read_unaligned()) else { continue };
                if !widget_visible(w) {
                    continue;
                }
                let sub = ((child + count_at) as *const u16).read_unaligned();
                if sub > 0 {
                    walk_focus(base, mgr, root, child, px, py, depth + 1, best);
                }
                if focusable(child) == 0 {
                    continue;
                }
                if ((child + list_at) as *const u32).read_unaligned() != 0 {
                    if let Some((id0, area)) = hovered_list_item(base, w, px, py, 0) {
                        consider(best, area, Hover::ListItem { mgr, root, list: child, list_widget: w, id0 });
                    }
                } else if sub == 0
                    && let Some(bounds) = widget_bounds(base, w)
                    && let Some(area) = rect_area_at(bounds, px, py)
                {
                    consider(best, area, Hover::Widget { mgr, root, widget: w });
                }
            }
        } else if ((node + list_at) as *const u32).read_unaligned() != 0
            && focusable(node) != 0
            && let Some(w) = widget_from_holder(((node + 0x30) as *const u64).read_unaligned())
            && let Some((id0, area)) = hovered_list_item(base, w, px, py, 0)
        {
            consider(best, area, Hover::ListItem { mgr, root, list: node, list_widget: w, id0 });
        }
    }
}

/// The title's screens take their focus (`ecx` the count,
/// `rdx` the screens): first, what the cursor moved onto is selected.
unsafe extern "C" fn ui_screens_before(regs: *mut Regs) {
    if ui_mode() != UiMode::Menu {
        return;
    }
    let Some([nx, ny]) = mm::take_hover_if_moved() else { return };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: `callhook`'s saved registers.
    let regs = unsafe { &*regs };
    let count = regs.rcx as u32 as usize;
    let screens = regs.rdx;
    if base == 0 || !(1..=64).contains(&count) || !ptr_ok(screens) {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: the screens' live focus objects, checked as read; every
        // function called had its prologue checked at install.
        unsafe {
            let mut best = None;
            for i in 0..count {
                let wrapper = ((screens + (i * 8) as u64) as *const u64).read_unaligned();
                if !ptr_ok(wrapper) {
                    continue;
                }
                let kind = ((wrapper + 8) as *const u8).read();
                let obj = (wrapper as *const u64).read_unaligned();
                if kind > 1 || !focus_input_active(obj) {
                    continue;
                }
                let Some(root_w) = widget_from_holder(((obj + 0x30) as *const u64).read_unaligned()) else {
                    continue;
                };
                if !widget_visible(root_w) {
                    continue;
                }
                let (px, py) = match widget_bounds(base, top_root_widget(root_w)) {
                    Some([rx, ry, rw, rh]) => (rx + nx * rw, ry + ny * rh),
                    None => (nx, ny),
                };
                walk_focus(base, kind == 1, obj, obj, px, py, 0, &mut best);
            }
            let Some((_, hover)) = best else { return };
            let set_target = |mgr: bool, root: u64, widget: u64| {
                let (at, how) = if mgr { (FWUI_MGR_SET_TARGET, 2) } else { (FWUI_CTRL_SET_TARGET, 3) };
                let f: unsafe extern "C" fn(u64, *const HitTarget, u32) = std::mem::transmute(base + at);
                let target = HitTarget::widget(widget);
                f(root, &target, how);
            };
            match hover {
                Hover::Widget { mgr, root, widget } => set_target(mgr, root, widget),
                Hover::ListItem { mgr, root, list, list_widget, id0 } => {
                    if list != root {
                        set_target(mgr, root, list_widget);
                    }
                    let (current, wanted, how, process) =
                        if mgr { (0x190, 0x178, 2, FWUI_MGR_PROCESS_FOCUS) } else { (0x19c, 0x180, 3, FWUI_CTRL_PROCESS_FOCUS) };
                    if ((list + current) as *const i32).read_unaligned() != id0 {
                        ((list + wanted) as *mut u32).write_unaligned(id0 as u32);
                        ((list + wanted + 4) as *mut u32).write_unaligned(u32::MAX);
                        let f: unsafe extern "C" fn(u64, u32, u8) = std::mem::transmute(base + process);
                        f(list, how, 1);
                    }
                }
            }
        }
    });
}

/// The map's and the menus' hooks, after the look's.
///
/// # Safety
/// As [`install`].
unsafe fn install_menus(base: usize) {
    MENUS_ON.store(true, Ordering::Release);
    let same = |rva: usize, bytes: &[u8]| image_bytes(base, rva, bytes.len()) == bytes;
    // SAFETY (each hook below): the image of [`BUILD`] before the title
    // runs; each entry's prologue (or call site's target) is compared first.
    match unsafe { callhook::hook_entry(base + MAP_UPDATE_ENTRY, &MAP_UPDATE_PROLOGUE, map_update_entered) } {
        Ok(()) => {
            let bind = unsafe { callhook::hook_entry(base + MAP_BIND_INPUT, &MAP_BIND_PROLOGUE, map_bind_entered) };
            let unbind = if same(MAP_UNBIND_INPUT, &MAP_UNBIND_CHECK) {
                unsafe { callhook::hook_entry(base + MAP_UNBIND_INPUT, &MAP_UNBIND_PROLOGUE, map_unbound) }
            } else {
                Ok(())
            };
            let dtor = unsafe { callhook::hook_entry(base + MAP_DTOR_ENTRY, &MAP_DTOR_PROLOGUE, map_unbound) };
            if let Err(e) = bind.and(unbind).and(dtor) {
                tracing::warn!("menu mouse: a map hook is not in ({e}); the map may keep the mouse a moment longer");
            }
            MAP_HOOKED.store(true, Ordering::Release);
        }
        Err(e) => tracing::warn!("menu mouse: no map (its update is not the code expected: {e})"),
    }
    if MAP_HOOKED.load(Ordering::Relaxed) && same(MAP_ADD_TARGET_DELTA, &MAP_ADD_TARGET_DELTA_PROLOGUE) {
        match callhook::after_stub(map_cam_returned) {
            Ok(stub) => {
                MAP_CAM_AFTER.store(stub, Ordering::Relaxed);
                match unsafe {
                    callhook::redirect_call(base + MAP_GET_CAM_SITE, base + MAP_GET_CAM_TARGET, map_get_cam_before)
                } {
                    Ok(()) => {
                        MAP_ZOOM_HOOKED
                            .store(same(MAP_ZOOM_STEP_PIVOT, &MAP_ZOOM_STEP_PIVOT_PROLOGUE), Ordering::Release);
                        MAP_RAYCAST_OK.store(
                            same(MAP_SCREEN_NORM_TO_WORLD, &MAP_SCREEN_NORM_TO_WORLD_PROLOGUE),
                            Ordering::Release,
                        );
                        let helpers = same(MAP_SET_INTERIOR_MODE, &MAP_SET_INTERIOR_MODE_PROLOGUE)
                            && same(MAP_ON_DRAG_POST, &MAP_ON_DRAG_POST_PROLOGUE)
                            && same(MAP_SET_CURSOR_NORM, &MAP_SET_CURSOR_NORM_PROLOGUE)
                            && same(MAP_INIT_CURSOR, &MAP_INIT_CURSOR_PROLOGUE)
                            && same(MAP_SET_CURSOR_ACTIVE, &MAP_SET_CURSOR_ACTIVE_PROLOGUE)
                            && same(MAP_MARK_PANNED, &MAP_MARK_PANNED_PROLOGUE)
                            && same(MAP_MGR_RESET_IDLE, &MAP_MGR_RESET_IDLE_PROLOGUE);
                        MAP_HELPERS_OK.store(helpers, Ordering::Release);
                        if helpers
                            && let Err(e) = unsafe {
                                callhook::redirect_call(
                                    base + MAP_CENTER_CURSOR_SITE,
                                    base + MAP_SET_CURSOR_NORM,
                                    map_center_cursor_before,
                                )
                            }
                        {
                            tracing::warn!("menu mouse: the map's cursor re-centring is not hooked ({e})");
                        }
                        tracing::info!(
                            zoom = map_zoom_hooked(),
                            raycast = MAP_RAYCAST_OK.load(Ordering::Relaxed),
                            helpers,
                            "menu mouse: map cursor, drag and wheel zoom hooked"
                        );
                    }
                    Err(e) => tracing::warn!("menu mouse: no map drag (its call is not the code expected: {e})"),
                }
            }
            Err(e) => tracing::warn!("menu mouse: no map drag (no return stub: {e})"),
        }
    }
    let fwui = same(FWUI_GET_BOUNDS, &FWUI_GET_BOUNDS_PROLOGUE)
        && same(FWUI_IS_FOCUSABLE_1, &FWUI_IS_FOCUSABLE_1_PROLOGUE)
        && same(FWUI_IS_FOCUSABLE_2, &FWUI_IS_FOCUSABLE_2_PROLOGUE)
        && same(FWUI_DYN_LIST_WIDGET, &FWUI_DYN_LIST_WIDGET_PROLOGUE)
        && same(FWUI_LIST_ITEM_ID0, &FWUI_LIST_ITEM_ID0_PROLOGUE)
        && same(FWUI_CTRL_PROCESS_FOCUS, &FWUI_CTRL_PROCESS_FOCUS_PROLOGUE)
        && same(FWUI_CTRL_SET_TARGET, &FWUI_CTRL_SET_TARGET_PROLOGUE)
        && same(FWUI_MGR_PROCESS_FOCUS, &FWUI_MGR_PROCESS_FOCUS_PROLOGUE)
        && same(FWUI_MGR_SET_TARGET, &FWUI_MGR_SET_TARGET_PROLOGUE);
    if !fwui {
        tracing::warn!("menu mouse: no hover-to-select (the menus' code is not as expected)");
    } else {
        match unsafe { callhook::hook_entry(base + UI_SCREENS_LOOP, &UI_SCREENS_LOOP_PROLOGUE, ui_screens_before) } {
            Ok(()) => tracing::info!("menu mouse: hover-to-select on the title's menus hooked"),
            Err(e) => tracing::warn!("menu mouse: no hover-to-select ({e})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_mouse_names_only_the_wheel() {
        assert_eq!(map_mouse_of(None), MapMouse::Full);
        assert_eq!(map_mouse_of(Some(" Wheel ")), MapMouse::Wheel);
        assert_eq!(map_mouse_of(Some("wheel")), MapMouse::Wheel);
        assert_eq!(map_mouse_of(Some("1")), MapMouse::Full);
        assert_eq!(map_mouse_of(Some("")), MapMouse::Full);
    }

    /// A second look camera gets the last look's counts within 1.5 ms of the
    /// wall clock; with `LARP_MOUSE_SWIPE=1`, also one in the same engine
    /// tick, up to 45 ms (LarpCeption d2f1ae8).
    #[test]
    fn a_second_camera_shares_the_look_of_its_tick() {
        assert!(shares_look(0x2000, 0x1000, 5_000, 5_000, 1_200, false));
        assert!(!shares_look(0x2000, 0x1000, 5_000, 5_000, 2_000, false));
        assert!(shares_look(0x2000, 0x1000, 5_000, 5_000, 12_000, true));
        assert!(!shares_look(0x2000, 0x1000, 5_025, 5_000, 12_000, true));
        assert!(!shares_look(0x2000, 0x1000, 5_000, 5_000, 60_000, true));
        // The first look, or the same camera twice, shares nothing.
        assert!(!shares_look(0x2000, 0, 5_000, 0, 500, true));
        assert!(!shares_look(0x1000, 0x1000, 5_000, 5_000, 500, true));
        // No engine clock is no tick.
        assert!(!shares_look(0x2000, 0x1000, 0, 0, 12_000, true));
    }

    /// Steady freshness (PR #6923): a short gap keeps the motion; a hitch
    /// keeps it only while the mouse was moving; a menu-length gap never
    /// does. The cap is 250 ms, or this tree's 350 ms swipe ceiling.
    #[test]
    fn motion_survives_a_hitch_but_not_a_menu() {
        assert!(motion_fresh(16_000, 1_000_000, HITCH_US), "an ordinary frame, the mouse just started");
        assert!(motion_fresh(STALE_US - 1, u64::MAX, HITCH_US));
        assert!(motion_fresh(180_000, 3_000, HITCH_US), "a 180 ms frame while turning");
        assert!(motion_fresh(HITCH_US - 1, STALE_US - 1, HITCH_US));
        assert!(!motion_fresh(180_000, STALE_US, HITCH_US), "a 180 ms frame, the mouse long still");
        assert!(!motion_fresh(HITCH_US, 0, HITCH_US), "a menu or the map, even while moving");
        assert!(!motion_fresh(2_000_000, 0, HITCH_US));
        assert!(motion_fresh(300_000, 3_000, SWIPE_STALE_US), "the swipe ceiling keeps a 300 ms hitch");
        assert!(!motion_fresh(300_000, 3_000, HITCH_US), "without it, 300 ms is a menu");
    }

    /// Both scales zeroed is the title's look lock when steady; off keeps
    /// the old mapping (0 counts as 1) exactly.
    #[test]
    fn look_scale_respects_the_titles_lock() {
        assert_eq!(look_scales(0.0, 0.0, true), None);
        assert_eq!(look_scales(-0.0, 0.0, true), None);
        assert_eq!(look_scales(0.0, 0.0, false), Some((1.0, 1.0)));
        assert_eq!(look_scales(1.0, 1.0, true), Some((1.0, 1.0)));
        assert_eq!(look_scales(0.35, 0.35, true), Some((0.35, 0.35)), "aiming / zoomed");
        assert_eq!(look_scales(0.0, 0.5, true), Some((1.0, 0.5)), "one axis alone is not a lock");
        assert_eq!(look_scales(f32::NAN, 5.0, true), Some((1.0, 1.0)));
    }

    /// Holes are asks without motion between two with it; a summary comes
    /// once per period and only when something moved.
    #[test]
    fn look_stats_count_holes_and_summarise_per_period() {
        let mut s = LookStats::NEW;
        assert_eq!(s.take_due(10), None, "the first call starts the period");
        for c in [5, 0, 7, 0, 0, 3, 4, 0, 9] {
            s.note(c, false);
        }
        s.note(0, true);
        assert_eq!(s.asks, 10);
        assert_eq!(s.moving, 5);
        assert_eq!(s.holes, 2, "5,0,7 and 4,0,9; 7,0,0,3 is two still asks, not a hole");
        assert_eq!(s.max_counts, 9);
        assert_eq!(s.dropped, 1);
        assert_eq!(s.take_due(10 + STATS_EVERY_US - 1), None);
        let out = s.take_due(10 + STATS_EVERY_US).expect("due");
        assert_eq!(out.holes, 2);
        assert_eq!((s.asks, s.holes, s.moving), (0, 0, 0), "the next period starts empty");
        s.note(0, false);
        assert_eq!(s.take_due(10 + 2 * STATS_EVERY_US), None, "nothing moved: no line");
    }

    /// Either thread name asks for the same thread; the tree's own name
    /// keeps its exact "1" rule, PR #6923's takes the usual switch words.
    #[test]
    fn either_raw_thread_name_asks_for_the_thread() {
        assert!(!raw_thread_requested(None, None));
        assert!(raw_thread_requested(Some("1"), None));
        assert!(!raw_thread_requested(Some("on"), None), "the old name is exactly 1, as before");
        assert!(!raw_thread_requested(Some("0"), Some("0")));
        assert!(raw_thread_requested(None, Some("1")));
        assert!(raw_thread_requested(None, Some(" On ")));
        assert!(raw_thread_requested(None, Some("yes")));
        assert!(!raw_thread_requested(None, Some("2")));
    }

    #[test]
    fn the_mouse_owner_is_read_from_the_mouse_entry_only() {
        let ours = 0x1234;
        assert_eq!(mouse_owner(&[], ours), MouseOwner::Unregistered);
        assert_eq!(mouse_owner(&[(0x01, 0x06, ours)], ours), MouseOwner::Unregistered, "a keyboard is not the mouse");
        assert_eq!(mouse_owner(&[(0x01, 0x06, 0x99), (0x01, 0x02, ours)], ours), MouseOwner::Ours);
        assert_eq!(mouse_owner(&[(0x01, 0x02, 0x99)], ours), MouseOwner::Other(0x99));
        assert_eq!(mouse_owner(&[(0x01, 0x02, 0)], ours), MouseOwner::Other(0));
        assert_eq!(mouse_owner(&[(0x0d, 0x02, ours)], ours), MouseOwner::Unregistered, "another usage page");
    }

    #[test]
    fn reclaim_state_recovers_game_window_and_ephemeral_foreign_takeover() {
        use super::{OwnerAction, RAW_OWNER_RECLAIM_MAX_STREAK, ReclaimState};
        let game = 0x2000usize;
        let ephemeral = 0x9000usize;
        let other_foreign = 0xA000usize;
        let mut state = ReclaimState::default();

        // While the game window is unfocused, wait without burning streak.
        assert_eq!(state.step(&MouseOwner::Other(game), game, false, |_| true), OwnerAction::Wait);
        assert_eq!(state.step(&MouseOwner::Other(game), game, false, |_| true), OwnerAction::Wait);
        assert_eq!(state.streak, 0);

        // Once focused again, reclaim succeeds and resets after sustained ownership.
        assert_eq!(state.step(&MouseOwner::Other(game), game, true, |_| true), OwnerAction::Reclaim);
        assert_eq!(state.streak, 1);
        assert_eq!(state.step(&MouseOwner::Ours, game, true, |_| true), OwnerAction::Keep);
        assert_eq!(state.streak, 1);
        assert_eq!(state.step(&MouseOwner::Ours, game, true, |_| true), OwnerAction::Keep);
        assert_eq!(state.streak, 0);

        // A live foreign window parks politely, even if the game re-registers.
        assert_eq!(
            state.step(&MouseOwner::Other(ephemeral), game, true, |h| h == ephemeral),
            OwnerAction::Wait
        );
        assert_eq!(state.parked_foreign, Some(ephemeral));
        assert_eq!(
            state.step(&MouseOwner::Other(game), game, true, |h| h == ephemeral),
            OwnerAction::Wait
        );

        // Once the ephemeral foreign window is destroyed, wait if unfocused, then reclaim on focus.
        assert_eq!(state.step(&MouseOwner::Unregistered, game, false, |_| false), OwnerAction::Wait);
        assert_eq!(state.parked_foreign, Some(ephemeral));
        assert_eq!(state.step(&MouseOwner::Unregistered, game, true, |_| false), OwnerAction::Reclaim);
        assert_eq!(state.parked_foreign, None);
        assert_eq!(state.streak, 1);
        assert_eq!(state.step(&MouseOwner::Ours, game, true, |_| false), OwnerAction::Keep);
        assert_eq!(state.step(&MouseOwner::Ours, game, true, |_| false), OwnerAction::Keep);
        assert_eq!(state.streak, 0);

        // An overlay that lets the mouse go but keeps its window open: reclaim once focused.
        let mut kept_open = ReclaimState::default();
        assert_eq!(kept_open.step(&MouseOwner::Other(ephemeral), game, true, |_| true), OwnerAction::Wait);
        assert_eq!(kept_open.step(&MouseOwner::Unregistered, game, false, |_| true), OwnerAction::Wait);
        assert_eq!(kept_open.step(&MouseOwner::Unregistered, game, true, |_| true), OwnerAction::Reclaim);
        assert_eq!(kept_open.streak, 1);

        // If a destroyed foreign window is replaced by another live foreign window, stay parked.
        assert_eq!(
            state.step(&MouseOwner::Other(ephemeral), game, true, |h| h == ephemeral),
            OwnerAction::Wait
        );
        assert_eq!(
            state.step(&MouseOwner::Other(other_foreign), game, true, |h| h == other_foreign),
            OwnerAction::Wait
        );
        assert_eq!(state.parked_foreign, Some(other_foreign));
        assert_eq!(state.streak, 0);

        // Persistent contention on the game window yields once the streak cap is reached.
        let mut contend = ReclaimState::default();
        for expected in 1..=RAW_OWNER_RECLAIM_MAX_STREAK {
            assert_eq!(
                contend.step(&MouseOwner::Other(game), game, true, |_| false),
                OwnerAction::Reclaim
            );
            assert_eq!(contend.streak, expected);
        }
        assert_eq!(contend.step(&MouseOwner::Other(game), game, true, |_| false), OwnerAction::Yield);

        // Null target, unknown game window, and unparked unregistration still yield immediately.
        let mut fresh = ReclaimState::default();
        assert_eq!(fresh.step(&MouseOwner::Other(0), game, true, |_| true), OwnerAction::Yield);
        assert_eq!(fresh.step(&MouseOwner::Other(ephemeral), 0, true, |_| true), OwnerAction::Yield);
        assert_eq!(fresh.step(&MouseOwner::Other(game), 0, false, |_| true), OwnerAction::Yield);
        assert_eq!(fresh.step(&MouseOwner::Unregistered, game, true, |_| true), OwnerAction::Yield);
    }
}
