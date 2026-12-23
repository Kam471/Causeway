//! Mouse and keyboard as a pad, from `bindings.ini` (`LARP_MNK_BINDINGS`,
//! the file's path; unset or a file that does not read: off). Ported from
//! Darner's `mnk.rs` (v2026.12.04.01): keys and mouse buttons press the
//! pad's buttons, triggers and left stick as the file binds them; the
//! mouse's motion is the right stick (the cursor kept at the window's
//! centre and hidden while the game window has the focus); each wheel notch
//! is a short press of `WheelUp` or `WheelDown`.
//!
//! Keys are read from the keyboard state the poll already has, so the F10
//! menu, which takes the keys while open, takes these too; the mouse's look
//! rests while it is open.
//!
//! Extras, each off unless the environment asks (read once, here):
//! `LARP_WALK_KEY` (keys; or `Walk` in the file) shortens the left stick to
//! `LARP_WALK_SCALE` (0.4) while held on foot; `LARP_ADS_SENS` (0.1 to 2.0)
//! scales the look while a weapon is aimed on foot (`crate::mouselook`'s
//! multiplier, or the stick's sensitivity without its hook);
//! `LARP_LMB_MELEE=1` makes the left mouse button melee on foot and unarmed
//! (presses X). The weapon those two read is `crate::vehicle`'s.
//! `LARP_STICK_DRAG=1` (or `LeftStickDrag` / `RightStickDrag` in the file)
//! makes the mouse a puzzle's stick while that key is held: it starts at the
//! centre, follows the mouse inside the unit circle and keeps its angle when
//! the mouse stops; letting go re-centres it, and `LARP_STICK_DRAG_RANGE`
//! (400 counts) is how far the mouse goes for a full stick.
//!
//! `LARP_KEYBOARD_DRIVING=1`: at the wheel the move keys are the pedals,
//! Shift and Ctrl lean, Space is the handbrake, the left button fires (RB) and
//! G / Q / H are the horn, the radio wheel and the headlights.
//! `LARP_FLIGHT_KEYS=1`: in the pilot's seat the keys fly (W / S throttle,
//! A / D yaw, the numpad and I / J / K / L pitch and roll, Space fire, G gear).
//! `LARP_FLIGHT_MOUSE=1`: in the pilot's seat the mouse pitches and rolls
//! instead of turning the camera (larpcity `mouse.rs`, `vehicle.rs`,
//! GPL-3.0).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use super::menumouse::UiMode;
use super::strength;
use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP,
    VIEW, X, Y,
};

/// The settings menu (F10) takes the input: the mouse rests and the cursor
/// is left free. Set by the poll (`menu_input`).
pub(super) static MENU_OPEN: AtomicBool = AtomicBool::new(false);

/// Whether `vk` names a mouse button (`Mouse1`..`Mouse5` are the virtual
/// keys 1, 2, 4, 5 and 6).
fn is_mouse_button(vk: u8) -> bool {
    matches!(vk, 1..=6)
}

/// The mouse buttons the window's message loop has seen down, a bit per
/// virtual key: a press the 8 ms poll races with is still seen, and a
/// release is the real button-up.
static LATCHED: AtomicU32 = AtomicU32::new(0);

fn latched(vk: u8) -> bool {
    LATCHED.load(Relaxed) & (1 << vk) != 0
}

/// Forgets every button: the focus is gone, so no button-up is coming.
pub(crate) fn forget_buttons() {
    LATCHED.store(0, Relaxed);
    crate::native_actions::clear_wheel();
}

/// A Wine app switch can leave queued wheel pulses and relative motion
/// even when it delivered a key release. Reset these on the poll thread.
pub(super) fn discard_pending() {
    forget_buttons();
    *wheel() = Wheel::default();
    let mut m = mouse();
    m.pressure.release();
    m.reset_motion(0);
    crate::mouselook::set_captured(std::ptr::null_mut(), false);
}

/// The settings menu (F10) has the keys and the mouse (`crate::native_actions`
/// asks, so its actions rest with the pad's).
pub(crate) fn menu_open() -> bool {
    MENU_OPEN.load(Relaxed)
}

/// Whether mouse button `vk` (`Mouse1`..`Mouse5` are the virtual keys 1, 2, 4,
/// 5 and 6) is down now: the message loop's latch or the state the host has.
pub(crate) fn mouse_button_held(vk: u8) -> bool {
    if !is_mouse_button(vk) || super::focus::pointer_free() {
        return false;
    }
    // SAFETY: a plain Win32 query.
    (unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }) || latched(vk)
}

/// A mouse message from the window's loop. Returns whether it was a button's.
pub(crate) fn note_button(message: u32, wparam: usize) -> bool {
    let (vk, held) = match message {
        wm::WM_LBUTTONDOWN => (1u8, true),
        wm::WM_LBUTTONUP => (1u8, false),
        wm::WM_RBUTTONDOWN => (2, true),
        wm::WM_RBUTTONUP => (2, false),
        wm::WM_MBUTTONDOWN => (4, true),
        wm::WM_MBUTTONUP => (4, false),
        // The high word of `wparam`: XBUTTON1 is Mouse4, XBUTTON2 Mouse5.
        wm::WM_XBUTTONDOWN | wm::WM_XBUTTONUP => {
            let which = ((wparam >> 16) & 0xffff) as u16;
            (if which == 2 { 6 } else { 5 }, message == wm::WM_XBUTTONDOWN)
        }
        _ => return false,
    };
    if held {
        LATCHED.fetch_or(1 << vk, Relaxed);
    } else {
        LATCHED.fetch_and(!(1 << vk), Relaxed);
    }
    true
}

const BUTTONS: &[(&str, u32)] = &[
    ("A", A),
    ("B", B),
    ("X", X),
    ("Y", Y),
    ("LB", LEFT_SHOULDER),
    ("RB", RIGHT_SHOULDER),
    ("LS", LEFT_STICK),
    ("RS", RIGHT_STICK),
    ("Menu", MENU),
    ("View", VIEW),
    ("DpadUp", UP),
    ("DpadDown", DOWN),
    ("DpadLeft", LEFT),
    ("DpadRight", RIGHT),
];
/// The triggers, the left stick's four ways and the right stick's (look,
/// beside the mouse).
const AXES: [&str; 10] =
    ["LT", "RT", "MoveLeft", "MoveRight", "MoveDown", "MoveUp", "LookLeft", "LookRight", "LookDown", "LookUp"];

/// The wheel's keys with `LARP_KEYBOARD_DRIVING` at the wheel: Space is the
/// handbrake, G the horn, Q the radio and H the headlights (larpcity's
/// Classic PC layout; each key then does that, not its on-foot binding).
const KEY_HANDBRAKE: u8 = 0x20;
const KEY_HORN: u8 = b'G';
const KEY_RADIO: u8 = b'Q';
const KEY_HEADLIGHTS: u8 = b'H';
/// Generic Shift and Ctrl: lean forward and back at the wheel.
const KEY_SHIFT: u8 = 0x10;
const KEY_CTRL: u8 = 0x11;

/// `LARP_WHEEL_KEYS_LB` (on unless `0` or `off`): Tab + Q switches the item
/// wheel's panel at the wheel. Source larpcity 9ec54bdb, gamingwithhomie.
fn wheel_keys_lb() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_WHEEL_KEYS_LB"))
}

/// `LARP_LEAN_GAMEPLAY_CAM` (on unless `0` or `off`): Shift / Ctrl lean only
/// with the gameplay camera, so Classic PC Ctrl is B in the shop menus and
/// the cinematic camera. Source larpcity e497c54e, gamingwithhomie.
fn lean_gameplay_only() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_LEAN_GAMEPLAY_CAM"))
}

/// Whether a key's on-foot binding gives way at the wheel.
fn driving_claims(vk: u8, cinematic: bool, lb_held: bool, lean_gameplay: bool) -> bool {
    (matches!(vk, KEY_SHIFT | KEY_CTRL | 0xA0..=0xA3) && !(lean_gameplay && cinematic))
        // In the cinematic camera Space is the title's again.
        || (!cinematic && vk == KEY_HANDBRAKE)
        || (!lb_held && matches!(vk, KEY_HORN | KEY_RADIO | KEY_HEADLIGHTS))
}

/// The keys that fly an aircraft in the pilot's seat (`LARP_FLIGHT_KEYS`):
/// throttle, yaw, pitch, roll, fire and the landing gear, the Classic PC
/// layout (WASD, the numpad, Space and G). The switch turns them all on at
/// once; a file that binds none of them still gets these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FlightKeys {
    throttle_up: &'static [u8],
    throttle_down: &'static [u8],
    yaw_left: &'static [u8],
    yaw_right: &'static [u8],
    pitch_down: &'static [u8],
    pitch_up: &'static [u8],
    roll_left: &'static [u8],
    roll_right: &'static [u8],
    fire: &'static [u8],
    gear: &'static [u8],
}

const FLIGHT: FlightKeys = FlightKeys {
    throttle_up: &[b'W', 0x6B],
    throttle_down: &[b'S', 0x6D],
    yaw_left: &[b'A', 0x67],
    yaw_right: &[b'D', 0x69],
    pitch_down: &[0x68, b'I'],
    pitch_up: &[0x65, b'K'],
    roll_left: &[0x64, b'J'],
    roll_right: &[0x66, b'L'],
    fire: &[0x20, 0x60],
    gear: &[b'G'],
};

impl FlightKeys {
    fn all(&self) -> impl Iterator<Item = u8> + '_ {
        [
            self.throttle_up,
            self.throttle_down,
            self.yaw_left,
            self.yaw_right,
            self.pitch_down,
            self.pitch_up,
            self.roll_left,
            self.roll_right,
            self.fire,
            self.gear,
        ]
        .into_iter()
        .flatten()
        .copied()
    }

    /// Any flight key is bound (the switch is on): only then does the pilot's
    /// seat fly by the keys.
    fn any(&self) -> bool {
        self.all().next().is_some()
    }

    fn claims(&self, vk: u8) -> bool {
        self.all().any(|k| k == vk)
    }
}

/// Of a key's axis and the mouse's, the one pushed further.
fn stronger(key: f32, mouse: f32) -> f32 {
    if mouse.abs() > key.abs() { mouse } else { key }
}

/// Which way the keys press the triggers: `bound` is the LT / RT bindings'
/// axes, `brake` the brake / throttle-down keys' axis and `gas` the gas /
/// throttle-up keys' axis (0 to 1). Each trigger takes the stronger
/// of its binding and its pedal key. `LARP_KEY_STRENGTH` then scales both
/// (`strength::both`).
fn key_triggers(bound: (f32, f32), brake: f32, gas: f32) -> (f32, f32) {
    (bound.0.max(brake), bound.1.max(gas))
}

/// The wheel as two pseudo virtual keys (0x0E and 0x0F are unassigned).
const WHEEL_UP: u8 = 0x0E;
const WHEEL_DOWN: u8 = 0x0F;
/// One notch, as `WM_MOUSEWHEEL` counts.
const WHEEL_DELTA: i32 = 120;
/// A notch presses its key this long, then lets go this long.
const WHEEL_PULSE_MS: u64 = 70;
const WHEEL_GAP_MS: u64 = 40;
/// Notches waiting, at most.
const WHEEL_QUEUE_MAX: usize = 16;

/// Wheel deltas as presses: each whole notch one short press, one after
/// another.
#[derive(Default)]
struct Wheel {
    /// Delta short of a whole notch.
    rest: i32,
    queue: VecDeque<u8>,
    /// The key being pressed, and until when (ms).
    now: Option<(u8, u64)>,
    /// No new press before this (ms).
    free_at: u64,
}

// VODKA #3702 (Kal0s-design). Both input routes must expose a release
// before pressing the next notch, even after a late poll.
pub(crate) fn wheel_release_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_WHEEL_RELEASE"))
}

impl Wheel {
    /// A delta (positive: up); a turn the other way drops what was left.
    fn scroll(&mut self, delta: i32) {
        if delta != 0 && self.rest != 0 && (delta < 0) != (self.rest < 0) {
            self.rest = 0;
        }
        self.rest = self.rest.saturating_add(delta);
        let key = if self.rest > 0 { WHEEL_UP } else { WHEEL_DOWN };
        let n = (self.rest / WHEEL_DELTA).unsigned_abs() as usize;
        self.rest %= WHEEL_DELTA;
        for _ in 0..n {
            if self.queue.len() < WHEEL_QUEUE_MAX {
                self.queue.push_back(key);
            }
        }
    }

    /// The pseudo key pressed at `ms`, if any.
    fn poll(&mut self, ms: u64) -> Option<u8> {
        self.poll_at(ms, wheel_release_on())
    }

    fn poll_at(&mut self, ms: u64, separate: bool) -> Option<u8> {
        if let Some((key, until)) = self.now {
            if ms < until {
                return Some(key);
            }
            self.now = None;
            let released = if separate { ms } else { until };
            self.free_at = released.saturating_add(WHEEL_GAP_MS);
        }
        if ms >= self.free_at
            && let Some(key) = self.queue.pop_front()
        {
            self.now = Some((key, ms + WHEEL_PULSE_MS));
            return Some(key);
        }
        None
    }
}

fn wheel() -> MutexGuard<'static, Wheel> {
    static WHEEL: OnceLock<Mutex<Wheel>> = OnceLock::new();
    WHEEL.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// A `WM_MOUSEWHEEL` delta from the window procedure: counted while mouse
/// and keyboard is on, the window has the focus and F10 is closed.
pub(crate) fn wheel_scroll(hwnd: HWND, delta: i32) {
    if enabled() && !MENU_OPEN.load(Relaxed) && !larp_gpu::cursor_free() && unsafe { wm::GetForegroundWindow() } == hwnd {
        wheel().scroll(delta);
        // On the map in `LARP_MAP_MOUSE=wheel` the notches zoom (the poll
        // takes them as trigger presses), not the weapons.
        if !crate::mouselook::map_wheel_now() {
            crate::native_actions::note_wheel(delta);
        }
    }
}

/// The native look's settings (`crate::mouselook`): `NativeAim` (1, or 0
/// for the right stick only), `AimSensitivity` (radians per mouse count,
/// unset: 0.0015), `InvertY` (0 or 1), `MenuMouse` (1, or 0 for the pad's way
/// on menus and the map), and the look times what in a vehicle
/// (`VehicleSensitivity`) and an aircraft (`AircraftSensitivity`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AimSettings {
    pub native: bool,
    pub sensitivity: Option<f32>,
    pub invert_y: bool,
    pub menus: bool,
    /// In a car, on a motorbike, a boat or a bicycle.
    pub vehicle: f32,
    /// In a plane, a helicopter or a blimp.
    pub aircraft: f32,
}

impl Default for AimSettings {
    fn default() -> Self {
        Self { native: true, sensitivity: None, invert_y: false, menus: true, vehicle: 1.0, aircraft: 1.0 }
    }
}

/// A look multiplier (`VehicleSensitivity`, `AircraftSensitivity`, and the
/// variables that set them): 0.05 to 10, as the fork's `controls.ini` has
/// them (larp-dilih).
fn multiplier(text: &str) -> Option<f32> {
    text.trim().parse::<f32>().ok().filter(|v| v.is_finite() && (0.05..=10.0).contains(v))
}

/// The variable's multiplier (`None`: unset, or not a value), for
/// [`AimSettings`].
fn env_multiplier(var: &str) -> Option<f32> {
    let text = std::env::var(var).ok()?;
    let value = multiplier(&text);
    if value.is_none() {
        tracing::warn!("mouse and keyboard: {var}={text} is not 0.05 to 10, not used");
    }
    value
}

/// The native look's settings; `None` while mouse and keyboard is off.
pub(crate) fn aim_settings() -> Option<AimSettings> {
    config().map(|b| b.aim)
}

fn flag(input: &str) -> Option<bool> {
    match input.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

struct Bindings {
    buttons: Vec<(u8, u32)>,
    axes: [Vec<u8>; 10],
    sensitivity: f32,
    /// Keys that sprint: the left stick clicked as the player starts moving with one held.
    sprint: Vec<u8>,
    sprint_mode: SprintMode,
    aim: AimSettings,
    /// Keys that walk: the left stick shortened to `walk_scale` while one is
    /// held on foot (`Walk` in the file, else `LARP_WALK_KEY`; none by default).
    walk: Vec<u8>,
    /// How short the left stick is while walking (`LARP_WALK_SCALE`; 0.4).
    walk_scale: f32,
    /// The look sensitivity multiplier while aiming a weapon on foot
    /// (`LARP_ADS_SENS`; 1.0, no change).
    ads_sens: f32,
    /// On foot and unarmed, the left mouse button also melees (presses X):
    /// `LARP_LMB_MELEE` (off by default).
    lmb_melee: bool,
    /// The puzzle drag is on (`LARP_STICK_DRAG=1`, or its keys in the file).
    drag: bool,
    /// Held: the mouse places the left / right stick where it goes, and
    /// releasing it re-centres that stick (`LeftStickDrag` / `RightStickDrag`;
    /// with `LARP_STICK_DRAG`: Mouse4, and R + Mouse5).
    left_drag: Vec<u8>,
    right_drag: Vec<u8>,
    /// Mouse counts from the centre to a full stick (`LARP_STICK_DRAG_RANGE`;
    /// 400, about half an inch at 800 DPI).
    drag_range: f32,
    /// `LARP_KEYBOARD_DRIVING`: at the wheel, move up / down are the pedals,
    /// Shift and Ctrl lean, Space is the handbrake, the left button fires and
    /// G / Q / H are the horn, the radio and the headlights.
    driving: bool,
    /// `LARP_FLIGHT_KEYS`: in the pilot's seat the keys fly the aircraft.
    flight: bool,
    /// `LARP_FLIGHT_MOUSE`: in the pilot's seat the mouse pitches and rolls.
    flight_mouse: bool,
    /// `LARP_KEY_STRENGTH`: percent (1 to 100; 100, the default, leaves a
    /// full press as before) at which keys and mouse buttons press LT and RT
    /// (`super::strength`).
    key_strength: f32,
    /// Independent Z/X levels are only defined on the built-in layout.
    pressure_keys: bool,
    dpad_keys: bool,
    gas_rise_ms: u16,
}

fn key(name: &str) -> Option<u8> {
    let name = name.trim().to_ascii_uppercase();
    if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(name.as_bytes()[0]);
    }
    if let Some(hex) = name.strip_prefix("0X") {
        return u8::from_str_radix(hex, 16).ok().filter(|v| *v > 0 && *v < 255);
    }
    Some(match name.as_str() {
        "MOUSE1" => 1,
        "MOUSE2" => 2,
        "MOUSE3" => 4,
        "MOUSE4" | "MB4" | "XBUTTON1" => 5,
        "MOUSE5" | "MB5" | "XBUTTON2" => 6,
        "WHEELUP" => WHEEL_UP,
        "WHEELDOWN" => WHEEL_DOWN,
        "BACKSPACE" | "BKSP" | "BACK" => 8,
        "TAB" => 9,
        "ENTER" => 13,
        "SHIFT" => 16,
        "CTRL" => 17,
        "ALT" => 18,
        "ESC" => 27,
        "SPACE" => 32,
        "LEFT" => 37,
        "UP" => 38,
        "RIGHT" => 39,
        "DOWN" => 40,
        "NUM0" => 0x60,
        "NUM1" => 0x61,
        "NUM2" => 0x62,
        "NUM3" => 0x63,
        "NUM4" => 0x64,
        "NUM5" => 0x65,
        "NUM6" => 0x66,
        "NUM7" => 0x67,
        "NUM8" => 0x68,
        "NUM9" => 0x69,
        "NUMMULTIPLY" => 0x6A,
        "NUMADD" | "NUMPLUS" => 0x6B,
        "NUMSUBTRACT" | "NUMMINUS" => 0x6D,
        "NUMDECIMAL" | "NUMPERIOD" => 0x6E,
        "NUMDIVIDE" => 0x6F,
        _ => return None,
    })
}

fn parse(file: &str) -> Result<Bindings, String> {
    let mut b = Bindings {
        buttons: Vec::new(),
        axes: Default::default(),
        sensitivity: 0.045,
        sprint: Vec::new(),
        sprint_mode: SprintMode::default(),
        aim: AimSettings::default(),
        walk: Vec::new(),
        walk_scale: 0.4,
        ads_sens: 1.0,
        lmb_melee: false,
        drag: false,
        left_drag: Vec::new(),
        right_drag: Vec::new(),
        drag_range: 400.0,
        driving: false,
        flight: false,
        flight_mouse: false,
        key_strength: strength::FULL,
        pressure_keys: false,
        dpad_keys: false,
        gas_rise_ms: 0,
    };
    for (i, line) in file.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let err = || format!("line {}: {}", i + 1, line);
        let (out, input) = line.split_once('=').ok_or_else(err)?;
        let out = out.trim();
        if out.eq_ignore_ascii_case("Sensitivity") {
            b.sensitivity =
                input.trim().parse::<f32>().ok().filter(|s| s.is_finite() && *s > 0.0).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("AimSensitivity") || out.eq_ignore_ascii_case("aim_sensitivity") {
            b.aim.sensitivity = Some(
                input.trim().parse::<f32>().ok().filter(|s| s.is_finite() && *s > 0.0).ok_or_else(err)?,
            );
            continue;
        }
        if out.eq_ignore_ascii_case("NativeAim") || out.eq_ignore_ascii_case("native_aim") {
            b.aim.native = flag(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("MenuMouse") {
            b.aim.menus = flag(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("SprintMode") {
            b.sprint_mode = SprintMode::parse(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("InvertY") {
            b.aim.invert_y = flag(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("WalkScale") {
            b.walk_scale = amount(input).ok_or_else(err)?.clamp(0.1, 0.95);
            continue;
        }
        if out.eq_ignore_ascii_case("AdsSens") {
            b.ads_sens = amount(input).ok_or_else(err)?.clamp(0.1, 2.0);
            continue;
        }
        if out.eq_ignore_ascii_case("LmbMelee") {
            b.lmb_melee = flag(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("StickDrag") {
            b.drag = flag(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("StickDragRange") {
            b.drag_range = amount(input).ok_or_else(err)?.clamp(50.0, 5000.0);
            continue;
        }
        if out.eq_ignore_ascii_case("KeyboardDriving") {
            b.driving = flag(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("FlightKeys") {
            b.flight = flag(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("FlightMouse") {
            b.flight_mouse = flag(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("VehicleSensitivity") || out.eq_ignore_ascii_case("vehicle_sensitivity") {
            b.aim.vehicle = multiplier(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("AircraftSensitivity") || out.eq_ignore_ascii_case("aircraft_sensitivity") {
            b.aim.aircraft = multiplier(input).ok_or_else(err)?;
            continue;
        }
        let keys = input.split(',').map(|k| key(k).ok_or_else(err)).collect::<Result<Vec<_>, _>>()?;
        if out.eq_ignore_ascii_case("Sprint") {
            b.sprint.extend(keys);
        } else if out.eq_ignore_ascii_case("Walk") {
            b.walk.extend(keys);
        } else if out.eq_ignore_ascii_case("LeftStickDrag") {
            b.left_drag.extend(keys);
            b.drag = true;
        } else if out.eq_ignore_ascii_case("RightStickDrag") {
            b.right_drag.extend(keys);
            b.drag = true;
        } else if let Some((_, bit)) = BUTTONS.iter().find(|(name, _)| name.eq_ignore_ascii_case(out)) {
            b.buttons.extend(keys.into_iter().map(|k| (k, *bit)));
        } else {
            let index = AXES.iter().position(|s| s.eq_ignore_ascii_case(out)).ok_or_else(err)?;
            b.axes[index].extend(keys);
        }
    }
    Ok(b)
}

/// `LARP_MNK_TOLERANT` (default on; `0`/`off` restores the strict parser):
/// startup keeps readable bindings when one line does not read.
fn tolerant_bindings_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_MNK_TOLERANT"))
}

fn is_action_name(out: &str) -> bool {
    ["Sprint", "Walk", "LeftStickDrag", "RightStickDrag"]
        .iter()
        .any(|n| out.eq_ignore_ascii_case(n))
        || BUTTONS.iter().any(|(name, _)| name.eq_ignore_ascii_case(out))
        || AXES.iter().any(|name| name.eq_ignore_ascii_case(out))
}

/// Startup has no earlier map to keep, so one unreadable line must not turn
/// keyboard and mouse off (VODKA e9debac0). Leave bad lines out, keep the
/// readable keys of an action list; an unreadable or off `Enabled` still keeps
/// the direct layout off.
fn parse_startup(file: &str) -> Result<Bindings, String> {
    let error = match parse(file) {
        Ok(b) => return Ok(b),
        Err(error) => error,
    };
    let mut kept = String::new();
    let mut kept_actions = 0usize;
    for (i, line) in file.trim_start_matches('\u{FEFF}').lines().enumerate() {
        let clean = line.split('#').next().unwrap_or("").trim();
        if clean.is_empty() {
            kept.push_str(line);
            kept.push('\n');
            continue;
        }
        let Some((out, input)) = clean.split_once('=') else {
            tracing::warn!(line = i + 1, text = line.trim(), "bindings.ini: ignoring what does not read on this line");
            kept.push('\n');
            continue;
        };
        let out = out.trim();
        if out.eq_ignore_ascii_case("Enabled") {
            if flag(input) == Some(true) {
                kept.push('\n');
                continue;
            }
            return Err(error);
        }
        if parse(clean).is_ok() {
            kept.push_str(line);
            kept.push('\n');
            if is_action_name(out) {
                kept_actions += 1;
            }
            continue;
        }
        if is_action_name(out) {
            let keys: Vec<_> = input.split(',').map(str::trim).filter(|k| key(k).is_some()).collect();
            let readable = format!("{out}={}", keys.join(","));
            if !keys.is_empty() && parse(&readable).is_ok() {
                kept.push_str(&readable);
                kept.push('\n');
                kept_actions += 1;
            } else {
                kept.push('\n');
            }
        } else {
            kept.push('\n');
        }
        tracing::warn!(line = i + 1, text = line.trim(), "bindings.ini: ignoring what does not read on this line");
    }
    if kept_actions == 0 {
        return Err(error);
    }
    parse(&kept)
}

/// A finite number from a setting's value.
fn amount(input: &str) -> Option<f32> {
    input.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0)
}

/// The keys `LARP_WALK_KEY` names, comma separated; none when it is unset,
/// empty, `none` or unbound.
fn walk_keys_from_env() -> Vec<u8> {
    let Ok(raw) = std::env::var("LARP_WALK_KEY") else { return Vec::new() };
    let raw = raw.trim().to_ascii_lowercase();
    if raw.is_empty() || raw == "none" || raw == "unbound" || raw == "0" {
        return Vec::new();
    }
    raw.split(',').filter_map(key).collect()
}

/// The environment's switches win over the file (each read once, here):
/// `LARP_WALK_KEY`, `LARP_WALK_SCALE`, `LARP_ADS_SENS`, `LARP_LMB_MELEE`.
fn apply_env(b: &mut Bindings) {
    let walk = walk_keys_from_env();
    if !walk.is_empty() {
        b.walk = walk;
    }
    if let Some(v) = std::env::var("LARP_WALK_SCALE").ok().and_then(|v| amount(&v)) {
        b.walk_scale = v.clamp(0.1, 0.95);
    }
    if let Some(v) = std::env::var("LARP_ADS_SENS").ok().and_then(|v| amount(&v)) {
        b.ads_sens = v.clamp(0.1, 2.0);
    }
    if std::env::var("LARP_LMB_MELEE").is_ok_and(|v| flag(&v) == Some(true)) {
        b.lmb_melee = true;
    }
    if std::env::var("LARP_STICK_DRAG").is_ok_and(|v| flag(&v) == Some(true)) {
        b.drag = true;
        // larpcity's Classic PC layout: Mouse4 for a left-stick puzzle, R or
        // Mouse5 for a right-stick one.
        if b.left_drag.is_empty() {
            b.left_drag = vec![5];
        }
        if b.right_drag.is_empty() {
            b.right_drag = vec![b'R', 6];
        }
    }
    if let Some(v) = std::env::var("LARP_STICK_DRAG_RANGE").ok().and_then(|v| amount(&v)) {
        b.drag_range = v.clamp(50.0, 5000.0);
    }
    if std::env::var("LARP_KEYBOARD_DRIVING").is_ok_and(|v| flag(&v) == Some(true)) {
        b.driving = true;
    }
    if std::env::var("LARP_FLIGHT_KEYS").is_ok_and(|v| flag(&v) == Some(true)) {
        b.flight = true;
    }
    if std::env::var("LARP_FLIGHT_MOUSE").is_ok_and(|v| flag(&v) == Some(true)) {
        b.flight_mouse = true;
    }
    // KEY PRESS STRENGTH: unset, 0 or off keeps the old full press.
    b.key_strength = strength::current();
}

/// An explicit bindings file always wins. The launcher's keyboard choice
/// otherwise selects a complete layout without writing a file or consuming
/// the separate controls.ini used by the standard input path.
const PC_KEYS: &str = "\
Menu=Esc,P,M
View=V
A=Enter
B=R,Backspace
X=Space
Y=F
DpadUp=Up,1
DpadDown=Down,2
DpadLeft=Left,3
DpadRight=Right,4,E
LB=Tab
RB=Q
LS=Ctrl
RS=C,Mouse3
LT=Mouse2,Z
RT=Mouse1,X
MoveLeft=A
MoveRight=D
MoveUp=W
MoveDown=S
LookLeft=Num4
LookRight=Num6
LookUp=Num8
LookDown=Num2
Sprint=Shift
SprintMode=HoldA
NativeAim=1
MenuMouse=1
";

fn use_pc_keys(keyboard: &str, builtin: &str, pad: bool) -> bool {
    !pad && flag(keyboard) == Some(true) && flag(builtin) != Some(false)
}

/// Read the selected bindings once. With neither choice the standard
/// controls.ini and controller fallback continue to own input.
fn config() -> Option<&'static Bindings> {
    static CONFIG: OnceLock<Option<Bindings>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let file = std::env::var_os("LARP_MNK_BINDINGS").filter(|p| !p.is_empty());
            let bindings = if let Some(path) = &file {
                std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|s| {
                    if tolerant_bindings_on() {
                        parse_startup(&s)
                    } else {
                        parse(&s)
                    }
                })
            } else if use_pc_keys(
                &std::env::var("LARP_KEYBOARD").unwrap_or_default(),
                &std::env::var("LARP_BUILTIN_BINDINGS").unwrap_or_default(),
                super::mouse::controls_mode() == super::mouse::ControlsMode::Pad,
            ) {
                parse(PC_KEYS)
            } else {
                return None;
            };
            match bindings {
                Ok(mut b) => {
                    apply_env(&mut b);
                    b.pressure_keys = file.is_none()
                        && std::env::var("LARP_TRIGGER_KEYS").is_ok_and(|v| flag(&v) == Some(true));
                    b.dpad_keys = file.is_none()
                        && std::env::var("LARP_DPAD_KEYS").is_ok_and(|v| flag(&v) == Some(true));
                    if file.is_none() && b.driving {
                        b.gas_rise_ms = std::env::var("LARP_GAS_RISE_MS").map_or(0, |v| super::pedal::rise_ms(&v));
                    }
                    // The launcher's rows over bindings.ini, as its other mouse rows are.
                    if let Some(v) = env_multiplier("LARP_MOUSE_SENS_VEHICLE") {
                        b.aim.vehicle = v;
                    }
                    if let Some(v) = env_multiplier("LARP_MOUSE_SENS_AIRCRAFT") {
                        b.aim.aircraft = v;
                    }
                    tracing::info!(
                        profile = if file.is_some() { "bindings.ini" } else { "built-in PC" },
                        buttons = b.buttons.len(),
                        sensitivity = b.sensitivity,
                        sprint = ?b.sprint_mode,
                        walk = ?b.walk,
                        walk_scale = b.walk_scale,
                        ads_sensitivity = b.ads_sens,
                        lmb_melee = b.lmb_melee,
                        vehicle = b.aim.vehicle,
                        aircraft = b.aim.aircraft,
                        key_strength = %strength::text(b.key_strength),
                        pressure_keys = b.pressure_keys,
                        dpad_keys = b.dpad_keys,
                        gas_rise_ms = b.gas_rise_ms,
                        "mouse and keyboard: direct layout active"
                    );
                    Some(b)
                }
                Err(e) => {
                    tracing::warn!("mouse and keyboard: using standard controls, could not load direct layout: {e}");
                    None
                }
            }
        })
        .as_ref()
}

pub(crate) fn enabled() -> bool {
    config().is_some()
}

pub(crate) fn pressure_keys() -> bool {
    config().is_some_and(|b| b.pressure_keys)
}

/// The cursor is hidden: mouse and keyboard on, F10 closed, the cursor held
/// at the window's centre for the look.
pub(crate) fn hides_cursor() -> bool {
    enabled() && !MENU_OPEN.load(Relaxed) && (crate::mouselook::captured() || mouse().centered)
}

// PengVIn 5ce472e uses a mouse chord. The built-in layout already uses
// both side buttons for puzzle sticks. Keep them and use left Alt only.
fn nav_direction(key: u8) -> u32 {
    match key {
        b'W' => UP,
        b'S' => DOWN,
        b'A' => LEFT,
        b'D' => RIGHT,
        _ => 0,
    }
}

fn nav_keys(held: impl Fn(u8) -> bool, captured: &mut u32) -> u32 {
    let alt = held(0xA4);
    if !alt && *captured == 0 {
        return 0;
    }
    let down = b"WASD".iter().copied().filter(|&k| held(k)).map(nav_direction).fold(0, |a, b| a | b);
    if !alt {
        // Lifting the modifier before W must not accelerate or start walking.
        *captured &= down;
        return 0;
    }
    *captured = down;
    let mut result = down;
    for pair in [UP | DOWN, LEFT | RIGHT] {
        if down & pair == pair {
            result &= !pair;
        }
    }
    result
}

// A held movement key must not fight a subsequent mouse move or drag.
// Match the user's two stick bindings and D-pad, including remapped keys.
fn map_keys_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_MAP_KEYS"))
}

#[derive(Default)]
struct MapKeys(Option<[u64; 4]>);

impl MapKeys {
    fn take_over(&mut self, b: &Bindings, keys: &[KeyState], dragging: bool) -> bool {
        let mut down = [0u64; 4];
        for key in keys {
            let vk = key.virtual_key;
            if is_mouse_button(vk) || matches!(vk, WHEEL_UP | WHEEL_DOWN) {
                continue;
            }
            if b.axes[2..].iter().any(|a| a.contains(&vk))
                || b.buttons.iter().any(|&(k, bit)| k == vk && bit & (UP | DOWN | LEFT | RIGHT) != 0)
                || b.dpad_keys && nav_direction(vk) != 0 && key_held(keys, 0xA4)
            {
                down[usize::from(vk) / 64] |= 1 << (vk % 64);
            }
        }
        let old = self.0.replace(down);
        !dragging && old.is_some_and(|old| down.into_iter().zip(old).any(|(new, was)| new & !was != 0))
    }
}

#[derive(Default)]
struct Mouse {
    nav_captured: u32,
    map_keys: MapKeys,
    pressure: super::pressure::Keys,
    pedal: super::pedal::Pedal,
    window: usize,
    velocity: [f32; 2],
    stick: [f32; 2],
    last: Option<Instant>,
    last_motion: Option<Instant>,
    centered: bool,
    /// The mouse is a minigame's right stick in this poll (it holds its angle
    /// when the mouse stops); `false` the poll before and after.
    in_minigame: bool,
    /// Where the puzzle drag has put each stick (raw, before the dead-zone
    /// clear); `None` when that drag's key is not held.
    drag_left: Option<[f32; 2]>,
    drag_right: Option<[f32; 2]>,
}

impl Mouse {
    // Motion resets every poll while the cursor is free or in a menu.
    // Preserve key levels and repeat timing across those resets.
    fn reset_motion(&mut self, window: usize) {
        // Keyboard driving is independent of pointer recentering. A real
        // focus change clears its progress even if the next poll is active.
        let pedal = if window != 0 && self.window == window {
            std::mem::take(&mut self.pedal)
        } else {
            Default::default()
        };
        let nav_captured = if window != 0 && window == self.window { self.nav_captured } else { 0 };
        let map_keys = if window != 0 && window == self.window { std::mem::take(&mut self.map_keys) } else { MapKeys::default() };
        *self = Self { window, pedal, nav_captured, map_keys, pressure: std::mem::take(&mut self.pressure), ..Self::default() };
    }
}

fn mouse() -> MutexGuard<'static, Mouse> {
    static STATE: OnceLock<Mutex<Mouse>> = OnceLock::new();
    STATE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The cursor's displacement from the client area's centre, and the cursor
/// put back there; `None` without the focus, or with the cursor outside
/// the client area before the look has it.
fn recenter(hwnd: HWND, centered: bool) -> Option<[i32; 2]> {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: plain Win32 queries on a window of this process.
    unsafe {
        if wm::GetClientRect(hwnd, &mut rect) == 0 || rect.right <= 0 || rect.bottom <= 0 {
            return None;
        }
        let mut top_left = POINT { x: 0, y: 0 };
        let mut bottom_right = POINT { x: rect.right, y: rect.bottom };
        if windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut top_left) == 0
            || windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut bottom_right) == 0
            || wm::GetCursorPos(&mut cursor) == 0
            || wm::GetForegroundWindow() != hwnd
        {
            return None;
        }
        // Not pulled from the title bar or outside before the look has it.
        if !centered
            && (cursor.x < top_left.x || cursor.x >= bottom_right.x || cursor.y < top_left.y || cursor.y >= bottom_right.y)
        {
            return None;
        }
        let center = POINT {
            x: top_left.x + (bottom_right.x - top_left.x) / 2,
            y: top_left.y + (bottom_right.y - top_left.y) / 2,
        };
        let delta = [cursor.x - center.x, cursor.y - center.y];
        if delta != [0, 0] && wm::SetCursorPos(center.x, center.y) == 0 {
            return None;
        }
        Some(delta)
    }
}

impl Mouse {
    fn update_look(&mut self, delta: [i32; 2], now: Instant, elapsed: Duration, sensitivity: f32) {
        if delta != [0, 0] {
            self.last_motion = Some(now);
            // The keyboard and mouse are playing: a resting pad sleeps
            // (`LARP_PAD_WAKE`).
            super::note_kbm_activity();
        }
        if self.last_motion.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(40)) {
            self.velocity = [0.0; 2];
            self.stick = [0.0; 2];
            return;
        }
        let seconds = elapsed.as_secs_f32().max(0.001);
        let weight = 1.0 - (-seconds / 0.020).exp();
        // Velocity filtered before it is limited: clamping bursts first
        // loses motion at low frame rates.
        for (v, d) in self.velocity.iter_mut().zip([delta[0] as f32, -(delta[1] as f32)]) {
            let target = d * sensitivity * 0.008 / seconds;
            *v += weight * (target - *v);
        }
        let length = self.velocity[0].hypot(self.velocity[1]);
        if length <= 0.001 {
            self.stick = [0.0; 2];
        } else {
            // Small movements past the controller's dead zone, direction kept.
            let gain = (0.24 + 0.76 * length.min(1.0)) / length;
            self.stick = self.velocity.map(|v| v * gain);
        }
    }

    /// A minigame's right stick: `delta` counts move it from where it was left
    /// (`sensitivity * 0.06` a count), kept inside the unit circle, so tracing
    /// a circle turns the stick round its rim and stopping holds the angle
    /// (lockpick, hotwire, fishing, the rotate-the-stick minigames).
    fn update_positional_stick(&mut self, delta: [i32; 2], sensitivity: f32) {
        let scale = sensitivity * 0.06;
        let mut x = self.stick[0] + delta[0] as f32 * scale;
        let mut y = self.stick[1] - delta[1] as f32 * scale;
        let r = x.hypot(y);
        if r > 1.0 {
            x /= r;
            y /= r;
        }
        self.stick = [x, y];
    }
}

/// The pad mouse and keyboard make now, `keys` the keyboard's held keys as
/// the poll has them; `None` while off.
pub(super) fn sample(keys: &[KeyState]) -> Option<PadState> {
    let b = config()?;
    let mut m = mouse();
    // SAFETY: plain Win32 queries.
    let hwnd = unsafe { wm::GetForegroundWindow() };
    let mut pid = 0;
    unsafe { wm::GetWindowThreadProcessId(hwnd, &mut pid) };
    if MENU_OPEN.load(Relaxed) || hwnd.is_null() || pid != std::process::id() {
        crate::mouselook::set_captured(hwnd, false);
        m.pressure.release();
        m.reset_motion(0);
        *wheel() = Wheel::default();
        crate::native_actions::clear_wheel();
        return Some(PadState::default());
    }
    if m.window != hwnd as usize {
        m.pressure.release();
        m.reset_motion(hwnd as usize);
    }
    // GIMZZY: F2 freed the pointer: the mouse is not the game's at all (no look, no buttons, no wheel);
    // the keyboard still plays.
    let free = larp_gpu::cursor_free();
    if free {
        crate::mouselook::set_captured(hwnd, false);
        m.reset_motion(hwnd as usize);
        *wheel() = Wheel::default();
        crate::native_actions::clear_wheel();
    }
    // Where the player sits, read only when a seat feature is on: the pedals
    // and the flight keys (`LARP_KEYBOARD_DRIVING`, `LARP_FLIGHT_KEYS`), the
    // walk key, the weapon's extras.
    let speed = super::tuning::scale(b.ads_sens);
    let need_seat = b.driving
        || b.flight
        || b.lmb_melee
        || speed.aim != 1.0
        || !b.walk.is_empty()
        || b.aim.vehicle != 1.0
        || b.aim.aircraft != 1.0;
    let seat = if need_seat { crate::vehicle::seat() } else { crate::vehicle::Seat::None };
    let in_vehicle = seat != crate::vehicle::Seat::None;
    let driving = b.driving && seat == crate::vehicle::Seat::Driver;
    let flying = b.flight && seat == crate::vehicle::Seat::AircraftPilot;
    let cinematic = driving && crate::vehicle::is_cinematic_camera_active();
    // The pilot's seat with the mouse flying: it is the stick, not the camera.
    let flight_mouse = flying && b.flight_mouse && !free && crate::mouselook::menu_or_paused().is_none();

    // The title's look takes the mouse 1:1 in the world; on its menus the
    // cursor is free, and on the weapon wheel the mouse is the stick.
    // A right-stick minigame (the title's own mappings say so, frame 0 with
    // `LARP_NATIVE_ACTIONS`) takes the mouse as a positional stick that keeps
    // its angle when the mouse stops.
    let minigame = !free && crate::native_actions::minigame_right_stick_active();
    // Puzzle drag (`LARP_STICK_DRAG`): while its key is held the mouse places
    // that stick, and letting go re-centres it (larpcity `mouse.rs`).
    let drag_ok = b.drag && !free && crate::mouselook::menu_or_paused().is_none();
    let drag_left = drag_ok && b.left_drag.iter().copied().any(|vk| binding_held(keys, vk));
    let drag_right = drag_ok && b.right_drag.iter().copied().any(|vk| binding_held(keys, vk));
    let dragging = drag_left || drag_right;
    if b.drag && !dragging {
        m.drag_left = None;
        m.drag_right = None;
    }
    // The mouse is a stick now (a minigame's, a puzzle's, the aircraft's), not
    // the camera.
    crate::mouselook::set_stick_routed(!free && (minigame || dragging || flight_mouse));
    if minigame != m.in_minigame {
        m.stick = [0.0; 2];
        m.velocity = [0.0; 2];
        m.in_minigame = minigame;
    }
    let native = !free
        && !minigame
        && !dragging
        && !flight_mouse
        && crate::mouselook::installed()
        && crate::mouselook::menu_or_paused().is_none();
    // `LARP_MAP_MOUSE=wheel`: the map keeps the mouse captured and moving
    // nothing; its wheel zooms as the triggers do and the buttons stay the
    // bindings' (larpcity `mapmouse.rs`, `wheel_only`).
    let map_wheel = !free && crate::mouselook::map_wheel_now();
    crate::mouselook::set_captured(hwnd, native || minigame || map_wheel || dragging || flight_mouse);
    let native = native && !crate::mouselook::radial_wheel_active();
    let now = Instant::now();
    let elapsed = m.last.map_or(Duration::from_millis(8), |last| now.duration_since(last));
    if native {
        m.velocity = [0.0; 2];
        m.stick = [0.0; 2];
        m.centered = false;
        m.last = Some(now);
    } else if free {
        // Nothing from the mouse.
    } else if map_wheel {
        // The map's wheel only: the cursor stays at the centre and nothing
        // else from the mouse reaches the map.
        if elapsed >= Duration::from_millis(8) {
            let _ = recenter(hwnd, m.centered);
            m.centered = true;
            m.last = Some(now);
        }
        m.stick = [0.0; 2];
        m.velocity = [0.0; 2];
    } else if flight_mouse {
        // The aircraft's stick: the mouse pitches and rolls (larpcity
        // `mouse.rs`, `flight_mouse`), through the same smoothing as the look.
        let delta = if crate::mouselook::installed() {
            crate::mouselook::take_stick_delta()
        } else if elapsed >= Duration::from_millis(8) {
            let displacement = recenter(hwnd, m.centered);
            let d = if m.centered { displacement.unwrap_or_default() } else { [0, 0] };
            m.centered = displacement.is_some();
            m.last = Some(now);
            d
        } else {
            [0, 0]
        };
        m.update_look(delta, now, elapsed, b.sensitivity);
        m.last = Some(now);
    } else if dragging {
        // The puzzle's stick: the mouse places it from the centre, held inside
        // the unit circle; released, it re-centres (above).
        let delta = if crate::mouselook::installed() {
            crate::mouselook::take_stick_delta()
        } else if elapsed >= Duration::from_millis(8) {
            let displacement = recenter(hwnd, m.centered);
            let d = if m.centered { displacement.unwrap_or_default() } else { [0, 0] };
            m.centered = displacement.is_some();
            m.last = Some(now);
            d
        } else {
            [0, 0]
        };
        let range = b.drag_range;
        let invert = b.aim.invert_y;
        advance_drag(&mut m.drag_left, drag_left, delta, range, invert);
        advance_drag(&mut m.drag_right, drag_right, delta, range, invert);
        m.stick = [0.0; 2];
        m.velocity = [0.0; 2];
    } else if minigame {
        // The mouse is the minigame's stick: its raw counts, or the cursor's
        // displacement when the look's hook is off.
        let delta = if crate::mouselook::installed() {
            crate::mouselook::take_stick_delta()
        } else if elapsed >= Duration::from_millis(8) {
            let displacement = recenter(hwnd, m.centered);
            let d = if m.centered { displacement.unwrap_or_default() } else { [0, 0] };
            m.centered = displacement.is_some();
            m.last = Some(now);
            d
        } else {
            [0, 0]
        };
        m.update_positional_stick(delta, b.sensitivity);
    } else if crate::mouselook::installed() && !crate::mouselook::captured() {
        // A menu: the cursor is the title's and the player's, not the look's.
        m.reset_motion(hwnd as usize);
    } else if elapsed >= Duration::from_millis(8) {
        let displacement = recenter(hwnd, m.centered);
        let delta = if m.centered { displacement.unwrap_or_default() } else { [0, 0] };
        m.centered = displacement.is_some();
        // Aiming scales the look here too (the stick path, no look hook), and
        // so does the seat: a car's or an aircraft's multiplier
        // (`VehicleSensitivity`, `AircraftSensitivity`). `seat` is read above
        // only when a multiplier asks for it.
        let scale = speed.factor(ARMED_AIMING.load(Relaxed));
        let seat_scale = match seat {
            crate::vehicle::Seat::AircraftPilot => b.aim.aircraft,
            crate::vehicle::Seat::Driver | crate::vehicle::Seat::Passenger => b.aim.vehicle,
            crate::vehicle::Seat::None => 1.0,
        };
        m.update_look(delta, now, elapsed, b.sensitivity * scale * seat_scale);
        m.last = Some(now);
    }
    // The mouse buttons held now, a bit per virtual key.
    // SAFETY: plain Win32 queries.
    let physical = [1u8, 2, 4, 5, 6]
        .into_iter()
        .filter(|vk| !free && unsafe { GetAsyncKeyState((*vk).into()) } < 0)
        .fold(0u32, |v, vk| v | 1 << vk);
    // On the title's menus and map the mouse is theirs (`menumouse`): its
    // buttons and wheel are not the bindings'. Back in the world, a button
    // still held from a menu's click does nothing until let go.
    let ui = crate::mouselook::ui_mode();
    let was_ui = UI_WAS_ON.swap(ui != UiMode::None, Relaxed);
    if ui != UiMode::None && !was_ui {
        forget_buttons();
        *wheel() = Wheel::default();
    } else if ui == UiMode::None && was_ui {
        SWALLOWED.store(physical, Relaxed);
        forget_buttons();
    }
    let swallowed = SWALLOWED.fetch_and(physical, Relaxed) & physical;
    let ui_pad = super::menumouse::pad(ui, physical);
    if ui == UiMode::Map && map_keys_on() {
        let dragging = physical & ((1 << 1) | (1 << 4)) != 0;
        if m.map_keys.take_over(b, keys, dragging) {
            super::menumouse::set_map_cursor_active(false);
        }
    } else {
        m.map_keys = MapKeys::default();
    }
    static START: OnceLock<Instant> = OnceLock::new();
    let ms = now.duration_since(*START.get_or_init(|| now)).as_millis() as u64;
    let wheel_key = wheel().poll(ms);
    let nav = if b.dpad_keys {
        nav_keys(|vk| key_held(keys, vk), &mut m.nav_captured)
    } else {
        0
    };
    let captured = m.nav_captured;
    let held = |vk: u8| match vk {
        _ if captured != 0 && captured & nav_direction(vk) != 0 => false,
        _ if ui != UiMode::None && (is_mouse_button(vk) || vk == WHEEL_UP || vk == WHEEL_DOWN) => false,
        // On the map in `LARP_MAP_MOUSE=wheel` the wheel is the zoom, not the
        // key bound to `WheelUp` / `WheelDown`; the buttons stay the bindings'.
        WHEEL_UP | WHEEL_DOWN if map_wheel => false,
        WHEEL_UP | WHEEL_DOWN => wheel_key == Some(vk),
        _ if is_mouse_button(vk) => swallowed & (1 << vk) == 0 && (latched(vk) || physical & (1 << vk) != 0),
        _ => key_held(keys, vk),
    };
    let mut axes = b.axes.each_ref().map(|keys| u8::from(keys.iter().copied().any(held)) as f32);
    if b.pressure_keys {
        // Some scripted activities appear as menus. Allow deliberate
        // keyboard trigger presses there but never scale the map's zoom.
        if map_wheel || ui == UiMode::Map {
            m.pressure.release();
        } else {
            [axes[0], axes[1]] = m.pressure.sample(now, held, b.key_strength);
        }
    }
    let moving = axes[2..6].iter().any(|a| *a != 0.0);
    let sprint_wanted = ui == UiMode::None && !map_wheel && moving && b.sprint.iter().copied().any(held);
    let sprint_buttons = lock_sprint().step(sprint_wanted, now, b.sprint_mode);
    // At the wheel and in the pilot's seat the keys that take over there do
    // that, not what they do on foot (larpcity `mouse.rs`, `eval_buttons`).
    // `LARP_WHEEL_KEYS_LB`: while a key bound to LB (the weapon / item wheel)
    // is held, the horn / radio / headlights keys keep their on-foot action.
    let lb_held = driving
        && wheel_keys_lb()
        && b.buttons.iter().any(|&(vk, bit)| bit == LEFT_SHOULDER && held(vk));
    let lean_gameplay = lean_gameplay_only();
    let seat_claims = |vk: u8| {
        (driving && driving_claims(vk, cinematic, lb_held, lean_gameplay))
            || (flying && FLIGHT.claims(vk))
    };
    let mut buttons = b.buttons.iter()
        .filter(|(vk, _)| !seat_claims(*vk) && held(*vk))
        .fold(ui_pad.buttons | nav, |v, (_, bit)| v | bit)
        | sprint_buttons;
    // The map's wheel as the triggers zoom: up zooms in (the right trigger),
    // down out (the left one), one press a notch. The map's wheel and clicks
    // are not scaled by `LARP_KEY_STRENGTH`.
    let map_triggers = if map_wheel {
        match wheel_key {
            Some(WHEEL_UP) => (0.0, 1.0),
            Some(WHEEL_DOWN) => (1.0, 0.0),
            _ => (0.0, 0.0),
        }
    } else {
        (0.0, 0.0)
    };
    // What keys and mouse buttons press: the LT / RT bindings, then at the
    // wheel or in the pilot's seat the pedal and throttle keys. `ui_pad`'s
    // menu and map wheel triggers are merged below unscaled.
    let (mut key_left_trigger, mut key_right_trigger) = if map_wheel { (0.0, 0.0) } else { (axes[0], axes[1]) };
    let mut left_x = axes[3] - axes[2];
    let mut left_y = axes[5] - axes[4];
    let wheel_open = crate::mouselook::radial_wheel_active();
    // Ramp just the W contribution. No lingering acceleration after
    // release or braking. A seat change, focus loss or pause starts fresh.
    let gas = if b.gas_rise_ms > 0 {
        let active = driving && !cinematic && !wheel_open && !map_wheel && !free && ui == UiMode::None;
        m.pedal.sample(now, b.gas_rise_ms, active, axes[5], axes[4] > 0.)
    } else {
        axes[5]
    };

    // At the wheel (`LARP_KEYBOARD_DRIVING`): move up / down are the pedals,
    // Shift and Ctrl lean, the left button fires, and G / Q / H are the horn,
    // the radio wheel and the headlights (larpcity `mouse.rs`,
    // `apply_driving_overrides` and `eval_buttons`).
    if driving {
        let on = |vk: u8| u8::from(held(vk)) as f32;
        // At the wheel MoveUp (W) is gas (RT) and MoveDown (S) is brake /
        // reverse (LT); they are key presses and scale with KEY PRESS STRENGTH.
        (key_left_trigger, key_right_trigger) =
            key_triggers((key_left_trigger, key_right_trigger), axes[4], gas);
        if !cinematic && !wheel_open {
            if held(1) {
                buttons |= RIGHT_SHOULDER;
            }
            if held(KEY_HANDBRAKE) {
                buttons |= A;
            }
        }
        if !lb_held {
            if held(KEY_HORN) {
                buttons |= LEFT_STICK;
            }
            if held(KEY_RADIO) {
                buttons |= LEFT;
            }
            if held(KEY_HEADLIGHTS) {
                buttons |= X;
            }
        }
        // `LARP_LEAN_GAMEPLAY_CAM`: lean only with the gameplay camera; in the
        // title's other vehicle cameras the move keys keep the left stick.
        if !(lean_gameplay && cinematic) {
            left_y = on(KEY_SHIFT) - on(KEY_CTRL);
        }
    }

    // The pilot's seat (`LARP_FLIGHT_KEYS`): the keys fly (larpcity
    // `apply_flight_overrides`): throttle on the triggers, pitch and roll on
    // the left stick, yaw on X / B, fire on RB and the gear on LS.
    if flying && FLIGHT.any() {
        let on = |keys: &[u8]| u8::from(keys.iter().copied().any(|vk| held(vk))) as f32;
        let free = |keys: &[u8]| u8::from(keys.iter().copied().any(|vk| !FLIGHT.claims(vk) && held(vk))) as f32;
        let (mv_left, mv_right) = (b.axes[2].as_slice(), b.axes[3].as_slice());
        let (mv_down, mv_up) = (b.axes[4].as_slice(), b.axes[5].as_slice());
        left_x = (on(FLIGHT.roll_right) - on(FLIGHT.roll_left) + free(mv_right) - free(mv_left)).clamp(-1.0, 1.0);
        left_y = (on(FLIGHT.pitch_down) - on(FLIGHT.pitch_up) + free(mv_up) - free(mv_down)).clamp(-1.0, 1.0);
        // W / throttle up presses RT, S / throttle down presses LT, as keys.
        (key_left_trigger, key_right_trigger) = key_triggers(
            (key_left_trigger, key_right_trigger),
            on(FLIGHT.throttle_down),
            on(FLIGHT.throttle_up),
        );
        if on(FLIGHT.yaw_left) > 0.0 {
            buttons |= X;
        }
        if on(FLIGHT.yaw_right) > 0.0 {
            buttons |= B;
        }
        if on(FLIGHT.fire) > 0.0 {
            buttons |= RIGHT_SHOULDER;
        }
        if on(FLIGHT.gear) > 0.0 {
            buttons |= LEFT_STICK;
        }
    }

    // KEY PRESS STRENGTH (`LARP_KEY_STRENGTH`): keys and mouse buttons press
    // LT and RT at the set percent; 100 leaves them full, as before. Only the
    // keys' press is scaled: the map wheel's zoom and `ui_pad`'s map clicks
    // stay full, and a real pad's trigger is merged unscaled in `with_keys`.
    let (key_left_trigger, key_right_trigger) =
        strength::both(key_left_trigger, key_right_trigger, b.key_strength);
    let (left_trigger, right_trigger) = if map_wheel {
        map_triggers
    } else {
        (
            key_left_trigger.max(ui_pad.left_trigger),
            key_right_trigger.max(ui_pad.right_trigger),
        )
    };

    // The weapon-aware extras (`LARP_LMB_MELEE`, `LARP_ADS_SENS`; both off by
    // default): on foot, the left mouse button melees when the player is
    // unarmed, and the look is scaled while aiming (larpcity `mouse.rs`).
    let extras = b.lmb_melee || speed.aim != 1.0;
    let on_foot = extras && !in_vehicle;
    let unarmed = if on_foot { crate::vehicle::is_unarmed() } else { None };
    if b.lmb_melee && on_foot && !wheel_open && unarmed == Some(true) && held(1) {
        buttons |= X;
    }
    // Any press aims: keys press 0 or 1 times the key strength, which may be
    // under half (Darner 7ddf6d7 changed its aim check the same way).
    let aiming = on_foot && !wheel_open && unarmed == Some(false) && left_trigger > 0.0;
    ARMED_AIMING.store(aiming, Relaxed);
    crate::mouselook::set_look_scale(speed.factor(aiming));
    // The walk key shortens the left stick on foot, its direction kept.
    if !in_vehicle && b.walk.iter().copied().any(held) {
        (left_x, left_y) = walk_stick(left_x, left_y, b.walk_scale);
    }
    // The puzzle drag's sticks, past the dead zone; while the left one is
    // dragged the look stick rests.
    let (drag_left_stick, drag_right_stick) = (m.drag_left.map(drag_output), m.drag_right.map(drag_output));
    if let Some((x, y)) = drag_left_stick {
        (left_x, left_y) = (x, y);
    }
    // `LARP_FLIGHT_MOUSE`: the pilot's stick, the mouse's push kept where it is
    // further than the keys'.
    if flight_mouse {
        left_x = stronger(left_x, m.stick[0]);
        left_y = stronger(left_y, m.stick[1]);
    }
    let (mut right_x, mut right_y) = if flight_mouse {
        (0.0, 0.0)
    } else {
        // The look keys over the mouse, each axis on its own, as before.
        (
            if axes[7] - axes[6] != 0.0 { axes[7] - axes[6] } else { m.stick[0] },
            if axes[9] - axes[8] != 0.0 { axes[9] - axes[8] } else { m.stick[1] },
        )
    };
    if let Some((x, y)) = drag_right_stick {
        (right_x, right_y) = (x, y);
    } else if dragging && drag_left {
        (right_x, right_y) = (0.0, 0.0);
    }

    Some(PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x,
        left_y,
        right_x,
        right_y,
    })
}

/// A binding's key or mouse button held now, before the menu state is known
/// (the puzzle drag's keys are read that early).
fn binding_held(keys: &[KeyState], vk: u8) -> bool {
    if is_mouse_button(vk) {
        // SAFETY: a plain Win32 query.
        (unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }) || latched(vk)
    } else {
        key_held(keys, vk)
    }
}

/// The game's stick dead zone, cleared radially for the puzzle drag (as the
/// mouse-look curve does) so a small drag already registers its direction.
const DRAG_DEAD_ZONE: f32 = 0.24;
/// Drags shorter than this (stick units) stay centred.
const DRAG_REST: f32 = 0.02;

fn normalize_unit_circle(x: f32, y: f32) -> (f32, f32) {
    let len = x.hypot(y);
    if len > 1.0 { (x / len, y / len) } else { (x, y) }
}

/// The stick's place after `delta` counts: `range` counts make a full stick,
/// mouse up is stick up (unless `invert_y`), and it stays inside the unit
/// circle, so circling the mouse turns the stick round its rim (larpcity
/// `mouse.rs`, `drag_step`).
fn drag_step(pos: [f32; 2], delta: [i32; 2], range: f32, invert_y: bool) -> [f32; 2] {
    let y_sign = if invert_y { 1.0 } else { -1.0 };
    let (x, y) =
        normalize_unit_circle(pos[0] + delta[0] as f32 / range, pos[1] + delta[1] as f32 * y_sign / range);
    [x, y]
}

/// The stick a drag place gives the game: centred while short, else its
/// direction kept and its length lifted past the pad's dead zone.
fn drag_output(pos: [f32; 2]) -> (f32, f32) {
    let len = pos[0].hypot(pos[1]);
    if len < DRAG_REST {
        return (0.0, 0.0);
    }
    let out = DRAG_DEAD_ZONE + (1.0 - DRAG_DEAD_ZONE) * len.min(1.0);
    (pos[0] / len * out, pos[1] / len * out)
}

/// Advances one stick's drag: held, it starts at the centre and follows the
/// mouse; released, it is gone (the stick recentres).
fn advance_drag(slot: &mut Option<[f32; 2]>, held: bool, delta: [i32; 2], range: f32, invert_y: bool) {
    if !held {
        *slot = None;
        return;
    }
    *slot = Some(drag_step(slot.unwrap_or([0.0; 2]), delta, range, invert_y));
}

/// Whether `vk` is held in `keys`. The poll reports Shift, Ctrl and Alt by
/// side only (`0xA0`..=`0xA5`, as devices do), so their generic keys
/// (`0x10`..=`0x12`, the names Shift, Ctrl and Alt) are either side's.
fn key_held(keys: &[KeyState], vk: u8) -> bool {
    let sides = match vk {
        0x10 => [0xA0, 0xA1],
        0x11 => [0xA2, 0xA3],
        0x12 => [0xA4, 0xA5],
        _ => [vk, vk],
    };
    keys.iter().any(|k| sides.contains(&k.virtual_key))
}

#[test]
fn alt_navigation_does_not_leak_wasd_to_walking_or_vehicle_controls() {
    let mut mask = 0;
    for (vks, want, swallow) in [
        (&[0xA5, b'W'][..], 0, 0), // AltGr never claims a direction.
        (&[0xA4, b'W', b'D'], UP | RIGHT, UP | RIGHT),
        (&[0xA4, b'W', b'S', b'A'], LEFT, UP | DOWN | LEFT),
        (&[0xA4, b'W', b'S', b'A', b'D'], 0, UP | DOWN | LEFT | RIGHT),
        (&[b'W'], 0, UP),
        (&[b'W', b'D'], 0, UP),
        (&[], 0, 0),
        (&[b'W'], 0, 0),
    ] {
        assert_eq!(nav_keys(|vk| vks.contains(&vk), &mut mask), want);
        assert_eq!(mask, swallow);
        assert_eq!(mask & (nav_direction(5) | nav_direction(6)), 0);
    }
    let mut m = Mouse { window: 1, nav_captured: UP, ..Mouse::default() };
    m.reset_motion(1);
    assert_eq!(m.nav_captured, UP);
    m.reset_motion(0);
    assert_eq!(m.nav_captured, 0);
}

/// A sprint click starts this long after the player starts moving (the
/// stick already pushed when the game sees it in), and holds this long.
const SPRINT_DELAY: Duration = Duration::from_millis(60);
const SPRINT_CLICK: Duration = Duration::from_millis(120);
/// `tap`: A pressed this long, then let go this long, over and over.
const SPRINT_TAP_ON: Duration = Duration::from_millis(70);
const SPRINT_TAP_OFF: Duration = Duration::from_millis(90);

/// How the pad sprints (`SprintMode` in bindings.ini).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SprintMode {
    /// The left stick clicked once as the player starts moving.
    #[default]
    Click,
    /// The left stick held in while moving.
    HoldLs,
    /// A tapped over and over while moving (GTA V's way).
    TapA,
    /// A held while moving.
    HoldA,
}

impl SprintMode {
    fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "click" => Self::Click,
            "hold" | "holdls" => Self::HoldLs,
            "tap" | "tapa" => Self::TapA,
            "holda" => Self::HoldA,
            _ => return None,
        })
    }
}

/// Sprint as the pad does it, while the player moves with a sprint key held
/// (never standing still, where the stick's click is another action).
#[derive(Default)]
struct Sprint {
    /// Since when sprint has been wanted.
    since: Option<Instant>,
}

impl Sprint {
    /// The pad buttons sprint presses now.
    fn step(&mut self, wanted: bool, now: Instant, mode: SprintMode) -> u32 {
        if !wanted {
            self.since = None;
            return 0;
        }
        let since = *self.since.get_or_insert(now);
        let t = now.duration_since(since);
        match mode {
            SprintMode::Click => {
                if t >= SPRINT_DELAY && t < SPRINT_DELAY + SPRINT_CLICK {
                    LEFT_STICK
                } else {
                    0
                }
            }
            SprintMode::HoldLs => LEFT_STICK,
            SprintMode::HoldA => A,
            SprintMode::TapA => {
                let period = (SPRINT_TAP_ON + SPRINT_TAP_OFF).as_micros();
                if t.as_micros() % period < SPRINT_TAP_ON.as_micros() { A } else { 0 }
            }
        }
    }
}

fn lock_sprint() -> MutexGuard<'static, Sprint> {
    static SPRINT: OnceLock<Mutex<Sprint>> = OnceLock::new();
    SPRINT.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Aiming a weapon on foot at the last poll: `ads_sens` scales the look.
static ARMED_AIMING: AtomicBool = AtomicBool::new(false);

/// The left stick shortened to `scale` (its direction kept) while walking.
fn walk_stick(x: f32, y: f32, scale: f32) -> (f32, f32) {
    let len = x.hypot(y);
    if len <= 0.001 {
        return (x, y);
    }
    (x / len * scale, y / len * scale)
}

/// Whether the weapon-aware extras are asked for (`LARP_LMB_MELEE`,
/// `LARP_ADS_SENS`): `crate::vehicle` then reads the equipped weapon.
#[allow(dead_code)]
pub(crate) fn weapon_extras_wanted() -> bool {
    config().is_some_and(|b| b.lmb_melee || super::tuning::scale(b.ads_sens).aim != 1.0)
}

/// Whether anything needs where the player sits (`LARP_KEYBOARD_DRIVING`,
/// `LARP_FLIGHT_KEYS`, the walk key, the weapon's extras): `crate::vehicle`
/// then sets the image up even with the camera auto-centre left to the title.
pub(crate) fn vehicle_seat_wanted() -> bool {
    // F10 can enable separate aim speed later. Retain a way to tell the
    // brake from the aim trigger even when starting at 100%.
    if super::tuning::enabled() && (enabled() || super::mouse::controls_mode() != super::mouse::ControlsMode::Pad) {
        return true;
    }
    config().is_some_and(|b| {
        b.driving || b.flight || !b.walk.is_empty() || b.lmb_melee || b.ads_sens != 1.0 || b.aim.vehicle != 1.0 || b.aim.aircraft != 1.0
    })
}

/// Whether keyboard driving is asked for (`LARP_KEYBOARD_DRIVING`).
pub(crate) fn keyboard_driving_wanted() -> bool {
    config().is_some_and(|b| b.driving)
}


/// The mouse was the menus' at the last poll.
static UI_WAS_ON: AtomicBool = AtomicBool::new(false);
/// Mouse buttons held since a menu let the mouse go: ignored until let go.
static SWALLOWED: AtomicU32 = AtomicU32::new(0);

/// The windows' message handler (`larp_gpu::on_window_input`): mouse
/// buttons and the wheel noted, the buttons forgotten with the focus, and
/// the cursor hidden over the client area while the look holds it. Every
/// message but a hidden cursor's goes on to the window as before.
pub(crate) fn window_message(hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) -> Option<isize> {
    super::host::note_window_message(message);
    // Our own menu (F10) open: it notes the mouse's moves, clicks and wheel
    // for its next poll; the message goes on as before.
    if MENU_OPEN.load(Relaxed) {
        crate::settings::mouse_message(hwnd, message, wparam, lparam);
    }
    if super::focus::pointer_free() {
        super::mouse::release_pointer(hwnd);
        return None;
    }
    // The prompts follow the last device used: a button or a notch of the
    // wheel is the mouse's, unless our own menu has it.
    if !MENU_OPEN.load(Relaxed)
        && matches!(
            message,
            wm::WM_LBUTTONDOWN
                | wm::WM_RBUTTONDOWN
                | wm::WM_MBUTTONDOWN
                | wm::WM_XBUTTONDOWN
                | wm::WM_MOUSEWHEEL
        )
    {
        super::note_input(super::LastInput::KeyboardMouse);
    }
    // A pad in use and the window fullscreen: no cursor (`padcursor`, LARP_PAD_HIDES_CURSOR).
    if let Some(answer) = super::padcursor::window_message(hwnd, message, lparam) {
        return Some(answer);
    }
    // Without bindings.ini: the keyboard and mouse of `LARP_CONTROLS` (`mouse`).
    if !enabled() {
        return super::mouse::handle_window_message(hwnd, message, wparam, lparam).then_some(0);
    }
    crate::mouselook::window_message(hwnd, message, lparam);
    // The title's menus and map: the cursor shows and is theirs.
    let ui = crate::mouselook::ui_mode();
    if ui != UiMode::None {
        match message {
            wm::WM_SETCURSOR if (lparam & 0xFFFF) as u32 == wm::HTCLIENT => {
                // SAFETY: plain Win32 calls on the window's thread; a system cursor.
                unsafe { wm::SetCursor(wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW)) };
                return Some(1);
            }
            wm::WM_KILLFOCUS => forget_buttons(),
            _ => {
                super::menumouse::window_message(ui, hwnd, message, wparam, lparam);
            }
        }
        return None;
    }
    match message {
        wm::WM_MOUSEWHEEL => wheel_scroll(hwnd, i32::from((wparam >> 16) as u16 as i16)),
        wm::WM_KILLFOCUS => forget_buttons(),
        wm::WM_SETCURSOR if (lparam & 0xFFFF) as u32 == wm::HTCLIENT && hides_cursor() => {
            // SAFETY: a plain Win32 call on the window's thread.
            unsafe { wm::SetCursor(std::ptr::null_mut()) };
            return Some(1);
        }
        _ => {
            note_button(message, wparam);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_fresh_map_direction_takes_back_the_pointer() {
        use super::{KeyState, MapKeys, Mouse, PC_KEYS, UP, WHEEL_UP, parse};
        let mut b = parse(PC_KEYS).unwrap();
        b.axes[2] = vec![b'J', WHEEL_UP, 1];
        b.dpad_keys = false;
        b.buttons.push((b'Z', UP));
        let key = |virtual_key| KeyState { virtual_key, ..Default::default() };
        let mut map = MapKeys::default();
        // Entering while walking, or holding a key while moving the mouse.
        assert!(!map.take_over(&b, &[key(b'W')], false));
        assert!(!map.take_over(&b, &[key(b'W')], false));
        assert!(!map.take_over(&b, &[key(b'A'), key(1), key(WHEEL_UP)], false));
        assert!(map.take_over(&b, &[key(b'J')], false));
        assert!(map.take_over(&b, &[key(b'J'), key(b'Z')], false));
        assert!(!map.take_over(&b, &[], false));
        assert!(!map.take_over(&b, &[key(b'J')], true));
        assert!(!map.take_over(&b, &[key(b'J')], false));
        let mut m = Mouse { window: 1, map_keys: map, ..Mouse::default() };
        m.reset_motion(1);
        assert!(!m.map_keys.take_over(&b, &[key(b'J')], false));
        m.reset_motion(0);
        assert!(m.map_keys.0.is_none());
    }

    #[test]
    fn late_wheel_poll_reports_a_whole_release_before_the_next_press() {
        use super::{Wheel, WHEEL_UP};
        for separate in [true, false] {
            let mut p = Wheel::default();
            p.scroll(240);
            assert_eq!(p.poll_at(500, separate), Some(WHEEL_UP));
            assert_eq!(p.poll_at(550, separate), Some(WHEEL_UP));
            if separate {
                assert_eq!(p.poll_at(900, separate), None);
                assert_eq!(p.poll_at(939, separate), None);
                assert_eq!(p.poll_at(940, separate), Some(WHEEL_UP));
            } else {
                assert_eq!(p.poll_at(900, separate), Some(WHEEL_UP));
            }
        }
    }

    #[test]
    fn wheel_keys_yield_to_the_item_wheel_and_the_lean_to_the_gameplay_camera() {
        // Tab held: the radio key keeps its on-foot action (RB at the wheel).
        assert!(driving_claims(KEY_RADIO, false, false, true));
        assert!(!driving_claims(KEY_RADIO, false, true, true));
        // A non-gameplay camera: Ctrl and Shift keep their bindings.
        assert!(driving_claims(0xA2, false, false, true));
        assert!(!driving_claims(0xA2, true, false, true));
        // Switch off: the old rule (Ctrl always leans at the wheel).
        assert!(driving_claims(0xA2, true, false, false));
        // The handbrake already yielded in the cinematic camera.
        assert!(!driving_claims(KEY_HANDBRAKE, true, false, true));
    }

    use super::*;

    #[test]
    fn an_unreadable_line_does_not_turn_input_off_at_startup() {
        let file = "\u{feff}NativeAim = 0\nMoveUp = I, F13 # forward\nA = F13\nB = C\nSensitivity = fast, 2\nnoise\n";
        assert!(parse(file).is_err());
        let b = parse_startup(file).unwrap();
        assert!(!b.aim.native);
        assert_eq!(b.axes[5], vec![b'I']);
        assert!(b.buttons.contains(&(b'C', B)));
        assert_eq!(b.sensitivity, 0.045);
        // Nothing usable left: keep input off rather than an empty live map.
        assert!(parse_startup("A = F13").is_err());
        // Never turn input on against a file that says, or may say, off.
        assert!(parse_startup("B = C\nEnabled = 0").is_err());
        assert!(parse_startup("B = C\nEnabled = nope").is_err());
        assert_eq!(parse_startup("B = C\nEnabled = 1").unwrap().buttons, vec![(b'C', B)]);
        // A readable file is read as before.
        assert_eq!(parse_startup(PC_KEYS).unwrap().axes, parse(PC_KEYS).unwrap().axes);
    }

    #[test]
    fn launcher_key_labels_work_in_bindings() {
        assert_eq!(key("MB4"), Some(5));
        assert_eq!(key("mb5"), Some(6));
        assert_eq!(key("Bksp"), Some(8));
        let b = parse("B = R, MB4\nMoveUp = W, MB5\nMoveDown = S, Bksp\n").unwrap();
        assert!(b.buttons.contains(&(5, B)));
        assert!(b.axes.iter().any(|keys| keys.contains(&6)));
        assert!(b.axes.iter().any(|keys| keys.contains(&8)));
    }

    /// Hold the walk key: the stick keeps its direction and is shortened
    /// (larpcity `mouse.rs`, `walk_stick`).
    #[test]
    fn walk_stick_keeps_direction_and_shortens() {
        let (x, y) = walk_stick(1.0, 1.0, 0.4);
        assert!((x.hypot(y) - 0.4).abs() < 1e-5);
        assert!((x - y).abs() < 1e-6 && x > 0.0);
        let (x, y) = walk_stick(0.0, -1.0, 0.4);
        assert!(x.abs() < 1e-6 && (y + 0.4).abs() < 1e-6);
        assert_eq!(walk_stick(0.0, 0.0, 0.4), (0.0, 0.0));
    }

    /// The extras' keys and values read from the file: the walk key and its
    /// scale, the aiming sensitivity, the left button's melee, the puzzle
    /// drag's keys and range. Out-of-range values are clamped; a file without
    /// them leaves everything as it was.
    #[test]
    fn the_extras_read_from_the_bindings() {
        let b = parse("Walk = L, Mouse4\nWalkScale = 0.5\nAdsSens = 0.6\nLmbMelee = 1\nKeyboardDriving = 1\nFlightKeys = 1\nFlightMouse = 1\nLeftStickDrag = Mouse4\nRightStickDrag = R, Mouse5\nStickDragRange = 300\n").unwrap();
        assert_eq!(b.walk, vec![b'L', 5]);
        assert_eq!(b.walk_scale, 0.5);
        assert_eq!(b.ads_sens, 0.6);
        assert!(b.lmb_melee);
        assert!(b.driving && b.flight && b.flight_mouse);
        assert!(b.drag);
        assert_eq!(b.left_drag, vec![5]);
        assert_eq!(b.right_drag, vec![b'R', 6]);
        assert_eq!(b.drag_range, 300.0);
        // Clamped, not refused.
        let b = parse("WalkScale = 9\nAdsSens = 9\nStickDragRange = 9000\n").unwrap();
        assert_eq!(b.walk_scale, 0.95);
        assert_eq!(b.ads_sens, 2.0);
        assert_eq!(b.drag_range, 5000.0);
        // Nothing set: nothing changes.
        let b = parse("Sensitivity = 0.045\n").unwrap();
        assert!(b.walk.is_empty() && b.left_drag.is_empty() && b.right_drag.is_empty());
        assert_eq!(b.walk_scale, 0.4);
        assert_eq!(b.ads_sens, 1.0);
        assert!(!b.lmb_melee && !b.drag && !b.driving && !b.flight && !b.flight_mouse);
    }

    /// Tracing a circle with the mouse turns the puzzle's stick round its rim;
    /// a short drag clears the pad's dead zone; letting go recentres it
    /// (larpcity `mouse.rs`, `drag_step` / `drag_output`).
    #[test]
    fn drag_step_turns_round_the_rim_and_recentres() {
        let range = 400.0;
        let rim = drag_step([0.0; 2], [400, 0], range, false);
        assert!((rim[0] - 1.0).abs() < 1e-6 && rim[1] == 0.0);
        // Past the rim the stick stays full.
        assert!(drag_step([0.0; 2], [4000, 0], range, false)[0] <= 1.0 + 1e-6);
        // Mouse up is stick up unless inverted.
        assert!(drag_step([0.0; 2], [0, -400], range, false)[1] > 0.99);
        assert!(drag_step([0.0; 2], [0, -400], range, true)[1] < -0.99);
        // Circling turns the angle, the length kept.
        let turned = drag_step(rim, [0, -400], range, false);
        assert!((turned[0].hypot(turned[1]) - 1.0).abs() < 1e-6 && turned[1] > 0.0);
        // A short place still moves the stick past the dead zone.
        let (x, y) = drag_output([0.2, 0.0]);
        assert!(x > DRAG_DEAD_ZONE && y == 0.0);
        assert_eq!(drag_output([0.0; 2]), (0.0, 0.0));
        // Released, the stick recentres.
        let mut slot = Some([0.5, 0.5]);
        advance_drag(&mut slot, false, [10, 10], range, false);
        assert_eq!(slot, None);
    }

    /// The pilot's seat's keys are claimed from the on-foot ones, and of a
    /// key's axis and the mouse's the further pushed wins.
    #[test]
    fn flight_keys_are_claimed_and_the_strongest_axis_wins() {
        assert!(FLIGHT.claims(b'W') && FLIGHT.claims(0x68) && FLIGHT.claims(0x20));
        assert!(!FLIGHT.claims(b'X'));
        assert_eq!(stronger(0.2, -0.7), -0.7);
        assert_eq!(stronger(0.6, -0.2), 0.6);
    }

    #[test]
    fn launcher_keyboard_choice_has_a_complete_opt_in_layout() {
        assert!(use_pc_keys("1", "", false));
        assert!(!use_pc_keys("", "", false));
        assert!(!use_pc_keys("1", "off", false));
        assert!(!use_pc_keys("1", "1", true));
        let b = parse(PC_KEYS).unwrap();
        for &(_, button) in BUTTONS {
            assert!(b.buttons.iter().any(|&(_, bit)| bit == button));
        }
        assert!(b.axes.iter().all(|keys| !keys.is_empty()));
        assert!(b.axes[0].contains(&2) && b.axes[1].contains(&1));
        assert_eq!(b.axes[2..6], [vec![b'A'], vec![b'D'], vec![b'S'], vec![b'W']]);
        assert!(b.axes.iter().all(|keys| !keys.contains(&b'L')), "L is the packaged walk binding");
        assert!(b.aim.native && b.aim.menus);
        assert_eq!(b.sprint, [16]);
        assert_eq!(b.sprint_mode, SprintMode::HoldA);
    }

    /// `LARP_KEY_STRENGTH` (Darner 7ddf6d7, de4dd7a): which keys and mouse
    /// buttons press the triggers in Causeway's bindings, and how a digital
    /// press becomes an analog one. In keyboard driving MoveUp (W) is the gas
    /// (RT) and MoveDown (S) the brake / reverse (LT); a mouse button bound to
    /// LT / RT presses it too. The flight keys W / S press RT / LT.
    #[test]
    fn key_triggers_map_the_driving_pedals_and_flight_throttle_and_scale() {
        let b = parse("LT = Mouse2\nRT = Mouse1\nMoveUp = W, Mouse5\nMoveDown = S\n").unwrap();
        assert_eq!(b.axes[0], vec![2], "LT binding is Mouse2");
        assert_eq!(b.axes[1], vec![1], "RT binding is Mouse1");
        assert_eq!(b.axes[4], vec![b'S'], "MoveDown (brake / reverse) is S");
        assert_eq!(b.axes[5], vec![b'W', 6], "MoveUp (gas) is W or Mouse5");
        assert_eq!(b.key_strength, strength::FULL);
        // At the wheel W (MoveUp, axes[5]) is gas (RT); S (MoveDown,
        // axes[4]) is brake / reverse (LT); the bindings press LT / RT too.
        let (lt, rt) = key_triggers((0.0, 0.0), 0.0, 1.0);
        assert_eq!((lt, rt), (0.0, 1.0), "W presses RT only");
        let (lt, rt) = key_triggers((0.0, 0.0), 1.0, 0.0);
        assert_eq!((lt, rt), (1.0, 0.0), "S presses LT only");
        let (lt, rt) = key_triggers((1.0, 1.0), 1.0, 1.0);
        assert_eq!((lt, rt), (1.0, 1.0), "pedals and bindings keep the stronger press");
        // A digital press at 60 percent is an analog 0.6 trigger on LT / RT.
        let (lt, rt) = strength::both(lt, rt, 60.0);
        assert!((lt - 0.6).abs() < 1e-6 && (rt - 0.6).abs() < 1e-6);
        let (lt, rt) = strength::both(1.0, 1.0, strength::FULL);
        assert_eq!((lt, rt), (1.0, 1.0), "100 percent leaves a full press alone");
        // Flight throttle keys: W (throttle up) presses RT, S (down) presses LT.
        assert_eq!(FLIGHT.throttle_up, &[b'W', 0x6B]);
        assert_eq!(FLIGHT.throttle_down, &[b'S', 0x6D]);
        let (lt, rt) = key_triggers((0.0, 0.0), 0.0, 1.0);
        assert_eq!((lt, rt), (0.0, 1.0));
    }

    #[test]
    fn pedal_survives_motion_reset_but_not_lost_focus_or_another_window() {
        let mut m = Mouse::default();
        let t = Instant::now();
        let second = t + Duration::from_millis(40);
        m.reset_motion(1);
        assert_eq!(m.pedal.sample(t, 500, true, 1., false), 0.1);
        m.reset_motion(1);
        let eased = m.pedal.sample(second, 500, true, 1., false);
        assert!(eased > 0.1 && eased < 0.2);
        // Separate pressure keys, mouse buttons and pad values are merged
        // independently and can always request a higher level.
        assert_eq!(key_triggers((0.2, 0.8), 0., eased), (0.2, 0.8));
        for window in [2, 0, 1] {
            m.reset_motion(window);
            assert_eq!(m.pedal.sample(second, 500, true, 1., false), 0.1);
        }
    }

    /// `VehicleSensitivity` and `AircraftSensitivity` (the fork's
    /// `vehicle_sensitivity` and `aircraft_sensitivity` spellings too) are
    /// the look's multipliers; out of 0.05 to 10 the file does not read, as
    /// its other values; unset, both are 1 (no change).
    #[test]
    fn vehicle_and_aircraft_sensitivities_scale_the_look() {
        let b = parse("LookLeft = J\nVehicleSensitivity = 0.5\nAircraftSensitivity = 1.5\n").expect("read");
        assert_eq!((b.aim.vehicle, b.aim.aircraft), (0.5, 1.5));
        let b = parse("vehicle_sensitivity = 2\naircraft_sensitivity = 0.75\n").expect("read");
        assert_eq!((b.aim.vehicle, b.aim.aircraft), (2.0, 0.75));
        let b = parse("LookLeft = J\n").expect("read");
        assert_eq!((b.aim.vehicle, b.aim.aircraft), (1.0, 1.0));
        assert!(parse("VehicleSensitivity = 0\n").is_err());
        assert!(parse("AircraftSensitivity = 20\n").is_err());
    }

    /// PR #6923's `controls.ini` spellings read in `bindings.ini` too:
    /// `native_aim` and `aim_sensitivity` mean what `NativeAim` and
    /// `AimSensitivity` mean; as every other key here, the later line wins.
    #[test]
    fn native_aim_and_aim_sensitivity_take_their_snake_case_names() {
        let b = parse("native_aim = 0\naim_sensitivity = 0.002\n").expect("read");
        assert!(!b.aim.native);
        assert_eq!(b.aim.sensitivity, Some(0.002));
        let b = parse("NativeAim = 0\nnative_aim = 1\n").expect("read");
        assert!(b.aim.native, "the later line wins, as every other binding");
        let b = parse("LookLeft = J\n").expect("read");
        assert!(b.aim.native, "unset keeps the native look on");
        assert_eq!(b.aim.sensitivity, None, "unset keeps the default radians per count");
    }
}
