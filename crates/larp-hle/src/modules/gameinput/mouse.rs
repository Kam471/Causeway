//! Full Mouse & Keyboard support (`LARP_CONTROLS=auto|mnk|pad`), ported
//! from gamingwithhomie/larp (`6ad6d8778`, GPL-3.0-or-later). The keyboard
//! stand-in for a pad when `bindings.ini` (`mnk`, `LARP_MNK_BINDINGS`) is
//! not set; with it set, `mnk` has the keyboard and mouse and this is off.
//!
//! - Raw Input (`WM_INPUT`) mouse look mapped to the right analog stick
//! - Mouse buttons: LMB = Right Trigger (Shoot/Gas), RMB = Left Trigger (Aim/Brake),
//!   MMB = Right Stick Click, XButton1 = LB, XButton2 = RB
//! - Scroll wheel: up = D-pad Left, down = D-pad Right (`LARP_WHEEL_SCROLL_INVERT`)
//! - PC GTA keybinds, changed by `controls.ini` (`LARP_CONTROLS_INI`, else the
//!   folder above `larp.exe`'s, else `larp.exe`'s own)
//! - Cursor captured on a click in the window (in `mnk` mode, or `auto` before a
//!   pad has pressed anything); let go on focus loss, `F10` (taken back once its
//!   menu closes), `Alt+Tab`, or once a pad presses something (the keyboard and
//!   mouse no longer press the pad then)

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU8, AtomicUsize, Ordering};

use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ControlsMode {
    Auto,
    Mnk,
    Pad,
}

pub(super) fn controls_mode() -> ControlsMode {
    static MODE: OnceLock<ControlsMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let v = std::env::var("LARP_CONTROLS")
            .or_else(|_| std::env::var("DARNER_CONTROLS"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        match v.as_str() {
            "mnk" | "kbm" | "kb" | "mouse" | "keyboard" => ControlsMode::Mnk,
            "pad" | "controller" | "gamepad" => ControlsMode::Pad,
            _ => ControlsMode::Auto,
        }
    })
}

fn mnk_enabled() -> bool {
    controls_mode() != ControlsMode::Pad
}

static RAW: crate::rawmotion::RawMotion = crate::rawmotion::RawMotion::new();
static WHEEL_ACCUM: AtomicI32 = AtomicI32::new(0);

pub(super) fn precise_wheel() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_loader::rosetta_wine() && larp_core::switch_on("LARP_ROSETTA_SCROLL"))
}

fn scroll() -> std::sync::MutexGuard<'static, crate::apple_scroll::Wheel> {
    static SCROLL: OnceLock<std::sync::Mutex<crate::apple_scroll::Wheel>> = OnceLock::new();
    SCROLL.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn elapsed_ms() -> u64 {
    static ORIGIN: OnceLock<std::time::Instant> = OnceLock::new();
    ORIGIN.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

fn release_wheel() {
    if precise_wheel() {
        *scroll() = Default::default();
    }
}

static MOUSE_BUTTONS: AtomicU32 = AtomicU32::new(0);
static CAPTURED: AtomicBool = AtomicBool::new(false);
/// The capture across the F10 settings menu's open/close (larpcity 2cf1ff7):
/// `MENU_CAP_IDLE`, `MENU_CAP_F10_PENDING` (F10 let go of the capture before
/// the poll thread opened the menu) or `MENU_CAP_OPEN` (the menu had it: taken
/// back off the first mouse message after it closes).
const MENU_CAP_IDLE: u8 = 0;
const MENU_CAP_F10_PENDING: u8 = 1;
const MENU_CAP_OPEN: u8 = 2;
static MENU_CAPTURE: AtomicU8 = AtomicU8::new(MENU_CAP_IDLE);
/// The window raw input was last registered for.
static RAW_WINDOW: AtomicUsize = AtomicUsize::new(0);
static SENS_BITS: AtomicU32 = AtomicU32::new(0);
static INVERT_Y: AtomicBool = AtomicBool::new(false);
static WHEEL_INVERT: AtomicBool = AtomicBool::new(false);
/// `wheel_radial_panels` / `LARP_WHEEL_RADIAL_PANELS`: scrolling the wheel while the radial wheel is
/// open steps its panels (LB / RB) instead of sending D-pad Left / Right. On unless `0` / `off`.
static WHEEL_RADIAL_PANELS: AtomicBool = AtomicBool::new(true);

const MB_LEFT: u32 = 1 << 0;
const MB_RIGHT: u32 = 1 << 1;
const MB_MIDDLE: u32 = 1 << 2;
const MB_X1: u32 = 1 << 3;
const MB_X2: u32 = 1 << 4;

struct Bindings {
    /// Virtual key -> pad button bit.
    buttons: Vec<(u8, u32)>,
    left_trigger_vk: u8,
    right_trigger_vk: u8,
    move_up: u8,
    move_down: u8,
    move_left: u8,
    move_right: u8,
}

fn parse_vk(name: &str) -> Option<u8> {
    let s = name.trim().to_ascii_uppercase();
    if s.len() == 1 {
        let b = s.as_bytes()[0];
        if b.is_ascii_alphanumeric() {
            return Some(b);
        }
    }
    match s.as_str() {
        "SPACE" => Some(0x20),
        "SHIFT" | "LSHIFT" => Some(0x10),
        "CTRL" | "LCTRL" | "CONTROL" => Some(0x11),
        "ALT" | "LALT" => Some(0x12),
        "TAB" => Some(0x09),
        "ENTER" | "RETURN" => Some(0x0D),
        "ESC" | "ESCAPE" => Some(0x1B),
        "BACKSPACE" | "BACK" => Some(0x08),
        "UP" => Some(0x26),
        "DOWN" => Some(0x28),
        "LEFT" => Some(0x25),
        "RIGHT" => Some(0x27),
        "CAPSLOCK" | "CAPS" => Some(0x14),
        _ => None,
    }
}

/// `controls.ini`'s `key = value` lines (keys lowercased; `;` and `#` start a comment).
fn parse_ini(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|line| line.split([';', '#']).next().unwrap_or("").split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect()
}

/// The `wheel_radial_panels` choice (ported from larpcity e27c3b6, where it is opt-in; here on
/// unless `0`, `off`, `false` or `no`): the controls.ini value over the environment's.
fn parse_wheel_radial_panels(ini: Option<&str>, env: Option<&str>) -> bool {
    match ini.or(env).map(|v| v.trim().to_ascii_lowercase()) {
        None => true,
        Some(v) => !matches!(v.as_str(), "0" | "off" | "false" | "no"),
    }
}

/// Maps accumulated mouse-wheel notches to pad buttons: D-pad Left / Right, or LB / RB while the
/// radial wheel is open with `radial_panels` (larpcity e27c3b6).
fn wheel_scroll_buttons(wheel: i32, wheel_open: bool, radial_panels: bool) -> u32 {
    let panels = wheel_open && radial_panels;
    if wheel > 0 {
        if panels { LEFT_SHOULDER } else { LEFT }
    } else if wheel < 0 {
        if panels { RIGHT_SHOULDER } else { RIGHT }
    } else {
        0
    }
}

fn load_config() -> &'static Bindings {
    static CONFIG: OnceLock<Bindings> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let mut custom: HashMap<String, String> = HashMap::new();
        if let Ok(exe) = std::env::current_exe() {
            // `LARP_CONTROLS_INI` (the path the gamingwithhomie launcher templates set) first.
            let candidates = [
                larp_core::config::env_path("LARP_CONTROLS_INI"),
                exe.parent()
                    .and_then(|p| p.parent())
                    .map(|r| r.join("controls.ini")),
                exe.parent().map(|p| p.join("controls.ini")),
            ];
            for path in candidates.into_iter().flatten() {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    tracing::info!(path = %path.display(), "loaded custom controls.ini");
                    custom = parse_ini(&text);
                    break;
                }
            }
        }
        let env = |name: &str| {
            std::env::var(format!("LARP_{name}"))
                .or_else(|_| std::env::var(format!("DARNER_{name}")))
        };
        let truthy = |v: &str| v == "1" || v.eq_ignore_ascii_case("true");

        // controls.ini over the environment.
        let sens = custom
            .get("sensitivity")
            .cloned()
            .or_else(|| env("MOUSE_SENS").ok())
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.05)
            .unwrap_or(1.0);
        let invert_y = custom.get("invert_y").map_or_else(
            || env("MOUSE_INVERT_Y").is_ok_and(|v| v.trim() == "1"),
            |v| truthy(v),
        );
        let wheel_inv = custom.get("wheel_invert").map_or_else(
            || env("WHEEL_SCROLL_INVERT").is_ok_and(|v| v.trim() == "1"),
            |v| truthy(v),
        );
        let wheel_radial = parse_wheel_radial_panels(
            custom.get("wheel_radial_panels").map(String::as_str),
            env("WHEEL_RADIAL_PANELS").ok().as_deref(),
        );
        WHEEL_RADIAL_PANELS.store(wheel_radial, Ordering::Relaxed);
        tracing::info!(
            on = wheel_radial,
            "mouse: the wheel steps the radial wheel's panels (on by default; LARP_WHEEL_RADIAL_PANELS=0 or wheel_radial_panels=0 turns it off)"
        );
        SENS_BITS.store(sens.to_bits(), Ordering::Relaxed);
        INVERT_Y.store(invert_y, Ordering::Relaxed);
        WHEEL_INVERT.store(wheel_inv, Ordering::Relaxed);

        let key_for = |name: &str, default: u8| -> u8 {
            custom
                .get(name)
                .and_then(|s| parse_vk(s))
                .unwrap_or(default)
        };

        // PC GTA keybinds (beside mouse look and the triggers).
        let buttons = vec![
            (key_for("menu", 0x1B), MENU),                  // Escape -> Start/Pause
            (key_for("pause", b'P'), MENU),                 // P -> Pause
            (key_for("view", b'V'), VIEW),                  // V -> Camera / View
            (key_for("map", b'M'), MENU),                   // M -> Menu
            (key_for("sprint", 0x10), A),                   // Shift -> A (Sprint / Handbrake)
            (key_for("confirm", 0x0D), A),                  // Enter -> A
            (key_for("jump", 0x20), X),                     // Space -> X (Jump / Handbrake)
            (key_for("reload", b'R'), B),                   // R -> B (Reload / Back)
            (key_for("cancel", 0x08), B),                   // Backspace -> B
            (key_for("enter_vehicle", b'F'), Y),            // F -> Y (Enter/Exit vehicle)
            (key_for("interact", b'E'), RIGHT),             // E -> D-pad Right (Interact)
            (key_for("weapon_wheel", 0x09), LEFT_SHOULDER), // Tab -> LB (Weapon Wheel)
            (key_for("cover", b'Q'), RIGHT_SHOULDER),       // Q -> RB (Cover)
            (key_for("crouch", 0x11), LEFT_STICK),          // Ctrl -> L3 (Crouch/Stealth)
            (key_for("look_behind", b'C'), RIGHT_STICK),    // C -> R3 (Look Behind)
            (key_for("dpad_up", 0x26), UP),
            (key_for("dpad_down", 0x28), DOWN),
            (key_for("dpad_left", 0x25), LEFT),
            (key_for("dpad_right", 0x27), RIGHT),
            (b'1', UP),    // Phone / D-pad Up
            (b'2', DOWN),  // Character wheel / D-pad Down
            (b'3', LEFT),  // D-pad Left
            (b'4', RIGHT), // D-pad Right
        ];

        Bindings {
            buttons,
            left_trigger_vk: key_for("aim_key", b'Z'),
            right_trigger_vk: key_for("shoot_key", b'X'),
            move_up: key_for("move_up", b'W'),
            move_down: key_for("move_down", b'S'),
            move_left: key_for("move_left", b'A'),
            move_right: key_for("move_right", b'D'),
        }
    })
}

/// Do not change ShowCursor's thread-local count from the poll thread.
pub(super) fn discard_pending() {
    MOUSE_BUTTONS.store(0, Ordering::Relaxed);
    WHEEL_ACCUM.store(0, Ordering::Relaxed);
    release_wheel();
    RAW.clear();
}

pub(super) fn mouse_captured() -> bool {
    CAPTURED.load(Ordering::Relaxed) && !super::focus::pointer_free()
}

/// Release on the window thread and cancel an F10 handoff that would
/// otherwise recapture on the first mouse move after closing settings.
pub(super) fn release_pointer(hwnd: *mut c_void) {
    MENU_CAPTURE.store(MENU_CAP_IDLE, Ordering::Relaxed);
    if CAPTURED.load(Ordering::Relaxed) {
        set_capture(hwnd, false);
    }
}

/// Bound `(gas, brake)` virtual-key lists for keyboard driving trigger prompts.
pub(super) fn driving_key_caps() -> (Vec<u8>, Vec<u8>) {
    let cfg = load_config();
    let mut gas = Vec::new();
    let mut brake = Vec::new();
    if cfg.move_up != 0 {
        gas.push(cfg.move_up);
    }
    if cfg.right_trigger_vk != 0 && cfg.right_trigger_vk != cfg.move_up {
        gas.push(cfg.right_trigger_vk);
    }
    if cfg.move_down != 0 {
        brake.push(cfg.move_down);
    }
    if cfg.left_trigger_vk != 0 && cfg.left_trigger_vk != cfg.move_down {
        brake.push(cfg.left_trigger_vk);
    }
    (gas, brake)
}

/// Raw mouse input for `hwnd`, again each time the focus moves to another
/// of the process's windows (the title's, or the one the picture is shown in).
fn register_raw_mouse(hwnd: *mut c_void) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    // SAFETY: a plain query.
    let foreground = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if foreground != hwnd || RAW_WINDOW.swap(hwnd as usize, Ordering::Relaxed) == hwnd as usize {
        return;
    }
    let _ = load_config();
    // The mouse (generic desktop page, usage 2), its messages to `hwnd`.
    let rid = RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: 0x02,
        dwFlags: 0,
        hwndTarget: hwnd,
    };
    // SAFETY: one device entry for a window of this process, on its thread.
    if unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        tracing::warn!("mouse: RegisterRawInputDevices failed");
    } else {
        tracing::info!("mouse: Raw Input registered for KB+M camera control");
    }
}

fn set_capture(hwnd: *mut c_void, capture: bool) {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ClipCursor, GetClientRect, ShowCursor};
    if CAPTURED.swap(capture, Ordering::Relaxed) == capture {
        return;
    }
    // SAFETY: plain Win32 calls on the window's thread, with locals.
    unsafe {
        if capture {
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetClientRect(hwnd, &mut rc) != 0 {
                let mut tl = POINT {
                    x: rc.left,
                    y: rc.top,
                };
                let mut br = POINT {
                    x: rc.right,
                    y: rc.bottom,
                };
                ClientToScreen(hwnd, &mut tl);
                ClientToScreen(hwnd, &mut br);
                let clip = RECT {
                    left: tl.x,
                    top: tl.y,
                    right: br.x,
                    bottom: br.y,
                };
                ClipCursor(&clip);
            }
            while ShowCursor(0) >= 0 {}
            tracing::debug!("mouse: captured for camera look");
        } else {
            ClipCursor(std::ptr::null());
            while ShowCursor(1) < 0 {}
            MOUSE_BUTTONS.store(0, Ordering::Relaxed);
            release_wheel();
            RAW.clear();
            tracing::debug!("mouse: released");
        }
    }
}

/// What a window message does with the mouse capture for the settings menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuCapture {
    /// Nothing.
    Nothing,
    /// Let go of the capture: the menu is opening, or is open.
    Release,
    /// Take the capture back: the menu closed.
    Recapture,
}

/// One step of the F10 settings-menu capture handoff (larpcity 2cf1ff7), given
/// the state it keeps (`MENU_CAPTURE`), the message and whether the menu is
/// open: the state to keep and what to do with the capture. Kept pure so the
/// lifecycle is testable without a window.
///
/// F10 arrives as `WM_SYSKEYDOWN` (a system key), and the menu opens a poll
/// later: the capture is let go here, the menu observed open on a later
/// message, and taken back off the first mouse message after it closes.
fn capture_with_key(
    key: Option<u8>,
    state: u8,
    message: u32,
    wparam: usize,
    menu_open: bool,
    captured: bool,
) -> (u8, MenuCapture) {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    // The focus gone (or being deactivated): no handoff outlives it. The
    // handler lets the capture go itself.
    if message == wm::WM_KILLFOCUS || (message == wm::WM_ACTIVATE && (wparam & 0xFFFF) == 0) {
        return (MENU_CAP_IDLE, MenuCapture::Nothing);
    }
    if menu_open {
        return match state {
            // F10 was taken here before the poll opened the menu.
            _ if captured => (MENU_CAP_OPEN, MenuCapture::Release),
            MENU_CAP_F10_PENDING => (MENU_CAP_OPEN, MenuCapture::Nothing),
            _ => (state, MenuCapture::Nothing),
        };
    }
    if state == MENU_CAP_OPEN && matches!(message, wm::WM_MOUSEMOVE | wm::WM_INPUT) {
        return (MENU_CAP_IDLE, MenuCapture::Recapture);
    }
    // A disabled menu has no key. Never release the pointer just
    // because another add-on still uses its old shortcut.
    if captured
        && matches!(message, wm::WM_KEYDOWN | wm::WM_SYSKEYDOWN)
        && key.is_some_and(|k| usize::from(k) == wparam)
    {
        return (MENU_CAP_F10_PENDING, MenuCapture::Release);
    }
    (state, MenuCapture::Nothing)
}

#[cfg(test)]
fn menu_capture_step(
    state: u8,
    message: u32,
    wparam: usize,
    menu_open: bool,
    captured: bool,
) -> (u8, MenuCapture) {
    capture_with_key(Some(0x79), state, message, wparam, menu_open, captured)
}

#[test]
fn unused_menu_key_does_not_release_the_pointer() {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    for message in [wm::WM_KEYDOWN, wm::WM_SYSKEYDOWN] {
        for (key, press) in [(None, 0x79), (Some(0x75), 0x79), (Some(0x79), 0x75)] {
            assert_eq!(
                capture_with_key(key, MENU_CAP_IDLE, message, press, false, true),
                (MENU_CAP_IDLE, MenuCapture::Nothing)
            );
        }
        assert_eq!(
            capture_with_key(Some(0x75), MENU_CAP_IDLE, message, 0x75, false, true),
            (MENU_CAP_F10_PENDING, MenuCapture::Release)
        );
    }
}

/// A window message (through `mnk::window_message`, only while `bindings.ini`
/// is off): true when it was taken (the click that captures the cursor).
pub(super) fn handle_window_message(
    hwnd: *mut c_void,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> bool {
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    if !mnk_enabled() || hwnd.is_null() {
        return false;
    }
    register_raw_mouse(hwnd);
    // A click in the game (not on the menu) with the pads at rest takes the
    // mouse back from them (`LARP_KBM_RETURN=1`; `super::kbm_takes_back`).
    if message == wm::WM_LBUTTONDOWN && !super::f10_open() {
        super::kbm_takes_back();
    }
    let pad_used = super::HOST_PAD_USED.load(Ordering::Relaxed);
    // With a pad in the user's hands the mouse presses nothing: the cursor is theirs again.
    if pad_used && CAPTURED.load(Ordering::Relaxed) {
        set_capture(hwnd, false);
    }

    // The settings menu (F10) has the cursor: the capture is let go as it
    // opens and taken back off the first mouse message after it closes
    // (larpcity 2cf1ff7).
    let menu_open = super::f10_open();
    let (state, step) = capture_with_key(
        super::menu_shortcut(),
        MENU_CAPTURE.load(Ordering::Relaxed),
        message,
        wparam,
        menu_open,
        CAPTURED.load(Ordering::Relaxed),
    );
    MENU_CAPTURE.store(state, Ordering::Relaxed);
    match step {
        MenuCapture::Release => set_capture(hwnd, false),
        // A pad in the user's hands keeps the cursor (as above).
        MenuCapture::Recapture if !pad_used => set_capture(hwnd, true),
        _ => {}
    }

    let x_bit = || match (wparam >> 16) as u16 {
        1 => MB_X1,
        2 => MB_X2,
        _ => 0,
    };
    match message {
        wm::WM_KILLFOCUS => set_capture(hwnd, false),
        wm::WM_ACTIVATE if (wparam & 0xFFFF) == 0 => set_capture(hwnd, false),
        wm::WM_LBUTTONDOWN => {
            // On the menu the cursor is the player's: a click is not the look's.
            if menu_open {
                return false;
            }
            if !CAPTURED.load(Ordering::Relaxed) && !pad_used {
                MENU_CAPTURE.store(MENU_CAP_IDLE, Ordering::Relaxed);
                set_capture(hwnd, true);
                return true;
            }
            MOUSE_BUTTONS.fetch_or(MB_LEFT, Ordering::Relaxed);
        }
        wm::WM_LBUTTONUP => _ = MOUSE_BUTTONS.fetch_and(!MB_LEFT, Ordering::Relaxed),
        wm::WM_RBUTTONDOWN => _ = MOUSE_BUTTONS.fetch_or(MB_RIGHT, Ordering::Relaxed),
        wm::WM_RBUTTONUP => _ = MOUSE_BUTTONS.fetch_and(!MB_RIGHT, Ordering::Relaxed),
        wm::WM_MBUTTONDOWN => _ = MOUSE_BUTTONS.fetch_or(MB_MIDDLE, Ordering::Relaxed),
        wm::WM_MBUTTONUP => _ = MOUSE_BUTTONS.fetch_and(!MB_MIDDLE, Ordering::Relaxed),
        wm::WM_XBUTTONDOWN => _ = MOUSE_BUTTONS.fetch_or(x_bit(), Ordering::Relaxed),
        wm::WM_XBUTTONUP => _ = MOUSE_BUTTONS.fetch_and(!x_bit(), Ordering::Relaxed),
        wm::WM_MOUSEWHEEL if CAPTURED.load(Ordering::Relaxed) && !menu_open => {
            let delta = i32::from((wparam >> 16) as u16 as i16);
            let signed = if WHEEL_INVERT.load(Ordering::Relaxed) {
                -delta
            } else {
                delta
            };
            if precise_wheel() {
                scroll().push(elapsed_ms(), signed);
            } else {
                WHEEL_ACCUM.fetch_add(signed, Ordering::Relaxed);
            }
        }
        // F10 (larp's settings menu) gives the cursor back, and the menu
        // closing takes it back (`menu_capture_step` above).
        wm::WM_INPUT if CAPTURED.load(Ordering::Relaxed) => {
            let mut raw = std::mem::MaybeUninit::<RAWINPUT>::zeroed();
            let mut size = size_of::<RAWINPUT>() as u32;
            // SAFETY: a buffer of a whole RAWINPUT, its size given.
            let got = unsafe {
                GetRawInputData(
                    lparam as HRAWINPUT,
                    RID_INPUT,
                    raw.as_mut_ptr().cast(),
                    &mut size,
                    size_of::<RAWINPUTHEADER>() as u32,
                )
            };
            if got != u32::MAX {
                // SAFETY: zeroed, then filled by the system.
                let raw = unsafe { raw.assume_init() };
                if raw.header.dwType == RIM_TYPEMOUSE {
                    // SAFETY: a mouse's input.
                    let m = unsafe { &raw.data.mouse };
                    // Relative motion only.
                    if (m.usFlags & 1) == 0 {
                        // At least 4 raw counts in one packet: nudging the
                        // desk is not the mouse (live prompts follow the
                        // last device used).
                        if m.lLastX.saturating_abs().saturating_add(m.lLastY.saturating_abs()) >= 4 {
                            super::note_input(super::LastInput::KeyboardMouse);
                        }
                        RAW.add(m.lLastX, m.lLastY);
                    }
                }
            }
        }
        _ => {}
    }
    false
}

/// Consume pending movement even while the pointer is free. Nothing from
/// the released interval should surface on the next capture. The existing
/// uncaptured wheel and motion rules still apply when F2 is inactive.
fn pointer_sample(
    free: bool,
    buttons: u32,
    wheel: i32,
    motion: (i32, i32),
) -> (u32, i32, (i32, i32)) {
    if free {
        (0, 0, (0, 0))
    } else {
        (buttons, wheel, motion)
    }
}

/// The pad as the keyboard and mouse press it, when `LARP_CONTROLS=mnk` or the
/// mouse is captured (`fallback`).
pub(super) fn mnk_pad(keys: &[KeyState]) -> PadState {
    let cfg = load_config();
    let on = |vk: u8| -> f32 {
        if keys.iter().any(|k| k.virtual_key == vk) {
            1.0
        } else {
            0.0
        }
    };

    let mut buttons = cfg
        .buttons
        .iter()
        .filter(|(vk, _)| on(*vk) != 0.0)
        .fold(0u32, |all, (_, bit)| all | bit);

    let free = super::focus::pointer_free();
    let mb = if CAPTURED.load(Ordering::Relaxed) {
        MOUSE_BUTTONS.load(Ordering::Relaxed)
    } else {
        0
    };
    let (mb, wheel, (pending_dx, pending_dy)) =
        pointer_sample(free, mb, WHEEL_ACCUM.swap(0, Ordering::Relaxed), RAW.take());
    if mb & MB_MIDDLE != 0 {
        buttons |= RIGHT_STICK;
    }
    if mb & MB_X1 != 0 {
        buttons |= LEFT_SHOULDER;
    }
    if mb & MB_X2 != 0 {
        buttons |= RIGHT_SHOULDER;
    }

    let resolve = |direction| {
        let panels = direction != 0
            && WHEEL_RADIAL_PANELS.load(Ordering::Relaxed)
            && crate::mouselook::radial_wheel_active();
        wheel_scroll_buttons(direction, panels, true)
    };
    buttons |= if precise_wheel() {
        scroll().buttons(
            elapsed_ms(),
            !free && CAPTURED.load(Ordering::Relaxed),
            super::mnk::wheel_release_on(),
            resolve,
        )
    } else {
        resolve(wheel)
    };

    let left_trigger = if mb & MB_RIGHT != 0 {
        1.0
    } else {
        on(cfg.left_trigger_vk)
    };
    let right_trigger = if mb & MB_LEFT != 0 {
        1.0
    } else {
        on(cfg.right_trigger_vk)
    };

    let dx = pending_dx as f32;
    let dy = pending_dy as f32;
    let sens = f32::from_bits(SENS_BITS.load(Ordering::Relaxed)).max(0.05);
    // Raw mouse counts per poll to [-1, 1] stick deflection.
    static AIM: OnceLock<f32> = OnceLock::new();
    let aim = *AIM.get_or_init(|| {
        if !super::tuning::enabled() {
            return 1.0;
        }
        std::env::var("LARP_ADS_SENS").ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(1.0).clamp(0.1, 2.0)
    });
    let scale = 0.045 * sens * super::tuning::scale(aim).standard(left_trigger, || {
        crate::vehicle::seat() == crate::vehicle::Seat::None
    });
    let mut rx = (dx * scale).clamp(-1.0, 1.0);
    let y_sign = if INVERT_Y.load(Ordering::Relaxed) {
        1.0
    } else {
        -1.0
    };
    let mut ry = (dy * scale * y_sign).clamp(-1.0, 1.0);

    // I/J/K/L as the right stick while the mouse is still.
    if rx == 0.0 {
        rx = on(b'L') - on(b'J');
    }
    if ry == 0.0 {
        ry = on(b'I') - on(b'K');
    }

    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x: on(cfg.move_right) - on(cfg.move_left),
        left_y: on(cfg.move_up) - on(cfg.move_down),
        right_x: rx,
        right_y: ry,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MENU_CAP_F10_PENDING, MENU_CAP_IDLE, MENU_CAP_OPEN, MenuCapture, menu_capture_step,
        parse_ini, parse_vk, parse_wheel_radial_panels, wheel_scroll_buttons,
    };
    use super::{LEFT, LEFT_SHOULDER, RIGHT, RIGHT_SHOULDER};

    #[test]
    fn free_pointer_blocks_clicks_wheel_and_motion_together() {
        for buttons in 0..32 {
            for wheel in [-120, 0, 120] {
                let motion = (-5, 9);
                assert_eq!(super::pointer_sample(true, buttons, wheel, motion), (0, 0, (0, 0)));
                assert_eq!(
                    super::pointer_sample(false, buttons, wheel, motion),
                    (buttons, wheel, motion)
                );
            }
        }
    }

    #[test]
    fn wheel_scroll_steps_radial_panels_when_enabled_and_wheel_open() {
        // Off, or the wheel shut: D-pad Left / Right.
        assert_eq!(wheel_scroll_buttons(1, false, false), LEFT);
        assert_eq!(wheel_scroll_buttons(-1, false, false), RIGHT);
        assert_eq!(wheel_scroll_buttons(1, true, false), LEFT);
        assert_eq!(wheel_scroll_buttons(-1, true, false), RIGHT);
        assert_eq!(wheel_scroll_buttons(0, true, true), 0);
        assert_eq!(wheel_scroll_buttons(1, false, true), LEFT);
        assert_eq!(wheel_scroll_buttons(-1, false, true), RIGHT);
        // On and open: LB / RB.
        assert_eq!(wheel_scroll_buttons(1, true, true), LEFT_SHOULDER);
        assert_eq!(wheel_scroll_buttons(-1, true, true), RIGHT_SHOULDER);
    }

    #[test]
    fn wheel_radial_panels_is_on_unless_turned_off() {
        assert!(parse_wheel_radial_panels(None, None));
        assert!(!parse_wheel_radial_panels(None, Some("0")));
        assert!(!parse_wheel_radial_panels(None, Some("off")));
        assert!(parse_wheel_radial_panels(None, Some("1")));
        // controls.ini wins over the environment.
        assert!(!parse_wheel_radial_panels(Some("0"), Some("1")));
        assert!(parse_wheel_radial_panels(Some("1"), Some("0")));
    }

    #[test]
    fn ini_lines_and_keys() {
        let ini = parse_ini("[x]\nSprint = Shift ; run\n# all comment\njump=space\nbad line\n");
        assert_eq!(ini.get("sprint").map(String::as_str), Some("Shift"));
        assert_eq!(ini.get("jump").and_then(|v| parse_vk(v)), Some(0x20));
        assert_eq!(ini.len(), 2);
        assert_eq!(parse_vk("f"), Some(b'F'));
        assert_eq!(parse_vk("Mouse1"), None);
    }

    /// F10 reaches the window as `WM_SYSKEYDOWN` (a system key), not
    /// `WM_KEYDOWN`: the look lets the cursor go, and no other system key
    /// (Alt, the menu key) does (larpcity 2cf1ff7).
    #[test]
    fn f10_as_a_system_key_lets_the_capture_go_and_other_system_keys_do_not() {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        // Alt held alone.
        assert_eq!(
            menu_capture_step(MENU_CAP_IDLE, wm::WM_SYSKEYDOWN, 0x12, false, true),
            (MENU_CAP_IDLE, MenuCapture::Nothing)
        );
        assert_eq!(
            menu_capture_step(MENU_CAP_IDLE, wm::WM_SYSKEYDOWN, 0x79, false, true),
            (MENU_CAP_F10_PENDING, MenuCapture::Release)
        );
        // F10 with the cursor already the player's (F6, or a menu) arms nothing.
        assert_eq!(
            menu_capture_step(MENU_CAP_IDLE, wm::WM_SYSKEYDOWN, 0x79, false, false),
            (MENU_CAP_IDLE, MenuCapture::Nothing)
        );
        assert_eq!(
            menu_capture_step(MENU_CAP_IDLE, wm::WM_KEYDOWN, 0x79, false, false),
            (MENU_CAP_IDLE, MenuCapture::Nothing)
        );
    }

    /// F10 lets go of the capture before the poll thread opens the menu; the
    /// menu then holds the handoff, and the first mouse message after it
    /// closes takes the capture back (larpcity 2cf1ff7).
    #[test]
    fn the_menu_holds_the_capture_and_the_mouse_takes_it_back_once_it_closes() {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        let mut state = MENU_CAP_IDLE;
        let mut captured = true;

        let (next, step) = menu_capture_step(state, wm::WM_SYSKEYDOWN, 0x79, false, captured);
        assert_eq!((next, step), (MENU_CAP_F10_PENDING, MenuCapture::Release));
        state = next;
        captured = false;

        // Motion before the poll opens the menu is not a close: no early take-back.
        let (next, step) = menu_capture_step(state, wm::WM_MOUSEMOVE, 0, false, captured);
        assert_eq!((next, step), (MENU_CAP_F10_PENDING, MenuCapture::Nothing));
        state = next;

        // The menu opens (the poll saw F10 held): the handoff stands, the
        // cursor stays the player's.
        let (next, step) = menu_capture_step(state, wm::WM_INPUT, 0, true, captured);
        assert_eq!((next, step), (MENU_CAP_OPEN, MenuCapture::Nothing));
        state = next;

        // F10 again (the close) does not let go of what is already let go,
        // and does not lose the handoff.
        let (next, step) = menu_capture_step(state, wm::WM_SYSKEYDOWN, 0x79, true, captured);
        assert_eq!((next, step), (MENU_CAP_OPEN, MenuCapture::Nothing));
        state = next;

        // Closed by any route: the next mouse message takes the capture back.
        let (next, step) = menu_capture_step(state, wm::WM_MOUSEMOVE, 0, false, captured);
        assert_eq!((next, step), (MENU_CAP_IDLE, MenuCapture::Recapture));
        // And a held handoff alone (the menu opened and no message has said
        // so yet) is let go of too.
        assert_eq!(
            menu_capture_step(MENU_CAP_OPEN, wm::WM_INPUT, 0, true, true),
            (MENU_CAP_OPEN, MenuCapture::Release)
        );
    }

    /// A cursor the player already had (F6, or no capture at all) is not
    /// taken from them by the menu, and losing the focus cancels the handoff
    /// (larpcity 2cf1ff7).
    #[test]
    fn the_menu_leaves_a_free_cursor_alone_and_the_focus_cancels_the_handoff() {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        // Never captured: F10, open, close, motion: nothing.
        for (message, menu_open) in [
            (wm::WM_SYSKEYDOWN, false),
            (wm::WM_MOUSEMOVE, true),
            (wm::WM_MOUSEMOVE, false),
        ] {
            assert_eq!(
                menu_capture_step(MENU_CAP_IDLE, message, 0x79, menu_open, false),
                (MENU_CAP_IDLE, MenuCapture::Nothing)
            );
        }

        // F10 armed the handoff, the menu opened, then the focus went: the
        // close does not take the capture back.
        assert_eq!(
            menu_capture_step(MENU_CAP_F10_PENDING, wm::WM_KILLFOCUS, 0, true, false),
            (MENU_CAP_IDLE, MenuCapture::Nothing)
        );
        assert_eq!(
            menu_capture_step(MENU_CAP_OPEN, wm::WM_ACTIVATE, 0, true, false),
            (MENU_CAP_IDLE, MenuCapture::Nothing)
        );
        assert_eq!(
            menu_capture_step(MENU_CAP_IDLE, wm::WM_MOUSEMOVE, 0, false, false),
            (MENU_CAP_IDLE, MenuCapture::Nothing)
        );
    }
}
