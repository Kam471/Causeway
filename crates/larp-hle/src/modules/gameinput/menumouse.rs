//! The mouse on the title's menus and map, ported from Darner's
//! `gameinput.rs` (v2026.12.04.01): the system cursor shows and points.
//!
//! On a menu the item under the cursor is selected (`mouselook`'s screen
//! hook), left click is A, right click B, the wheel the d-pad's up and
//! down, the side buttons the shoulders. On the map the cursor is the map's
//! own: dragging with the left (or middle) button pans it 1:1, the wheel
//! zooms about the cursor, a left click (no drag) is A (a waypoint), right
//! click B, a middle click X.
//!
//! The window's thread feeds it (`window_message`), the poll takes the pad
//! it makes (`pad`), the title's map and menu threads take the cursor, drag
//! and zoom (`mouselook`).

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use super::{A, B, DOWN, LEFT_SHOULDER, PadState, RIGHT_SHOULDER, UP, X};

/// What the mouse is for now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiMode {
    /// The world (or F10, or no hooks): not the menus'.
    #[default]
    None,
    Menu,
    Map,
}

/// Drag past this (squared pixels) before the map pans.
const DRAG_THRESHOLD_SQ: i64 = 16;
/// How long a click's button is pressed.
const PULSE: Duration = Duration::from_millis(80);
/// A wheel notch on a menu: pressed this long, then let go this long.
const WHEEL_PULSE: Duration = Duration::from_millis(70);
const WHEEL_GAP: Duration = Duration::from_millis(40);

/// One drag step since the map last took one: where the cursor was and is
/// (normalized to the client area), and by how many pixels it moved.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DragStep {
    pub prev_norm: [f32; 2],
    pub cur_norm: [f32; 2],
    pub dx_px: i32,
    pub dy_px: i32,
}

static CURSOR_X: AtomicU32 = AtomicU32::new(0x3f00_0000);
static CURSOR_Y: AtomicU32 = AtomicU32::new(0x3f00_0000);
static HOVER_SEQ: AtomicU64 = AtomicU64::new(0);
static HOVER_TAKEN: AtomicU64 = AtomicU64::new(0);
static MAP_CURSOR_ACTIVE: AtomicBool = AtomicBool::new(false);
static ZOOM_WHEEL: AtomicI32 = AtomicI32::new(0);
static DRAG: Mutex<Option<DragStep>> = Mutex::new(None);

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The cursor, normalized to the client area (0..1 each way).
pub fn cursor_norm() -> [f32; 2] {
    [f32::from_bits(CURSOR_X.load(Ordering::Relaxed)), f32::from_bits(CURSOR_Y.load(Ordering::Relaxed))]
}

/// The cursor, if it moved since a menu last took it.
pub fn take_hover_if_moved() -> Option<[f32; 2]> {
    let seq = HOVER_SEQ.load(Ordering::Acquire);
    (HOVER_TAKEN.swap(seq, Ordering::AcqRel) != seq).then(cursor_norm)
}

/// The map's cursor follows the mouse (it moved, clicked or scrolled on the map).
pub fn map_cursor_active() -> bool {
    MAP_CURSOR_ACTIVE.load(Ordering::Relaxed)
}

pub fn set_map_cursor_active(on: bool) {
    MAP_CURSOR_ACTIVE.store(on, Ordering::Relaxed);
}

/// The wheel's delta on the map since it was last taken (positive: in).
pub fn take_zoom_wheel() -> i32 {
    ZOOM_WHEEL.swap(0, Ordering::AcqRel)
}

/// The drag since it was last taken.
pub fn take_drag() -> Option<DragStep> {
    lock(&DRAG).take()
}

/// The map pans by a touchpad's one-finger drag, from whichever thread reads
/// the pad (`delta`: of the screen's width and height, right and down
/// positive): the pan the mouse's own drag makes there.
pub fn touchpad_pan(delta: [f32; 2]) {
    if delta == [0.0, 0.0] {
        return;
    }
    set_map_cursor_active(true);
    let (w, h) = foreground_size().unwrap_or((1920, 1080));
    let (dx, dy) = ((delta[0] * w as f32).round() as i32, (delta[1] * h as f32).round() as i32);
    // One drag step of the size of this touch: the two points the map's
    // camera casts between, and the pixels it takes without the cast.
    let prev = [0.5, 0.5];
    let cur = [(prev[0] + delta[0]).clamp(0.02, 0.98), (prev[1] + delta[1]).clamp(0.12, 0.98)];
    let mut drag = lock(&DRAG);
    match drag.as_mut() {
        Some(step) => {
            step.cur_norm = cur;
            step.dx_px = step.dx_px.saturating_add(dx);
            step.dy_px = step.dy_px.saturating_add(dy);
        }
        None => {
            *drag = Some(DragStep { prev_norm: prev, cur_norm: cur, dx_px: dx, dy_px: dy });
        }
    }
}

/// The map zooms a touchpad's pinch (`delta`: wheel units, 120 a notch).
pub fn touchpad_zoom(delta: i32) {
    if delta == 0 {
        return;
    }
    set_map_cursor_active(true);
    ZOOM_WHEEL.fetch_add(delta, Ordering::Relaxed);
}

/// The foreground window's client area, in pixels.
fn foreground_size() -> Option<(i32, i32)> {
    // SAFETY: a plain query.
    let hwnd = unsafe { wm::GetForegroundWindow() };
    if hwnd.is_null() { None } else { client(hwnd) }
}

pub(super) fn discard_pending() {
    *lock(&UI) = Ui::default();
    clear_map_inputs();
    set_map_cursor_active(false);
}

fn clear_map_inputs() {
    ZOOM_WHEEL.store(0, Ordering::Relaxed);
    *lock(&DRAG) = None;
}

#[derive(Clone, Copy, Debug, Default)]
struct Held {
    down: bool,
    origin: (i32, i32),
    last: (i32, i32),
    origin_norm: [f32; 2],
    last_norm: [f32; 2],
    dragged: bool,
}

/// On unless LARP_MAP_DRAG_RELEASE is 0/off: a map move whose
/// wparam lacks a button lets that button's drag go (larpcity pull
/// request 6921, tasoby with s-shipkov).
fn map_drag_release_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_MAP_DRAG_RELEASE"))
}

/// The squared distance of a press from its origin. Signed 16-bit client
/// coordinates can be 65,535 pixels apart, which overflows `i32` squared
/// (larpcity ce0419e, Altroo). `LARP_MAP_DRAG_WIDE=0`: the old `i32` sum.
fn drag_distance_sq(dx: i32, dy: i32) -> i64 {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| larp_core::switch_on("LARP_MAP_DRAG_WIDE")) {
        i64::from(dx).pow(2) + i64::from(dy).pow(2)
    } else {
        i64::from(dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy)))
    }
}

impl Held {
    fn press(&mut self, at: (i32, i32), norm: [f32; 2]) {
        *self = Held { down: true, origin: at, last: at, origin_norm: norm, last_norm: norm, dragged: false };
    }

    /// The pixels moved and the step's start, `None` short of a drag.
    fn moved(&mut self, at: (i32, i32), norm: [f32; 2]) -> Option<((i32, i32), [f32; 2])> {
        if !self.down {
            return None;
        }
        let from = if self.dragged {
            (self.last, self.last_norm)
        } else {
            let (dx, dy) = (at.0 - self.origin.0, at.1 - self.origin.1);
            if drag_distance_sq(dx, dy) < DRAG_THRESHOLD_SQ {
                return None;
            }
            self.dragged = true;
            (self.origin, self.origin_norm)
        };
        self.last = at;
        self.last_norm = norm;
        Some(((at.0 - from.0.0, at.1 - from.0.1), from.1))
    }
}

#[derive(Debug, Default)]
struct Ui {
    mode: UiMode,
    lmb: Held,
    mmb: Held,
    rmb: bool,
    xb1: bool,
    xb2: bool,
    pulses: Vec<(u32, Instant)>,
    wheel_steps: i32,
    wheel_rest: i32,
    /// The wheel's press: up or down, and since when; then a gap until.
    wheel_now: Option<(bool, Instant)>,
    wheel_free_at: Option<Instant>,
}

static UI: Mutex<Ui> = Mutex::new(Ui {
    mode: UiMode::None,
    lmb: Held { down: false, origin: (0, 0), last: (0, 0), origin_norm: [0.5; 2], last_norm: [0.5; 2], dragged: false },
    mmb: Held { down: false, origin: (0, 0), last: (0, 0), origin_norm: [0.5; 2], last_norm: [0.5; 2], dragged: false },
    rmb: false,
    xb1: false,
    xb2: false,
    pulses: Vec::new(),
    wheel_steps: 0,
    wheel_rest: 0,
    wheel_now: None,
    wheel_free_at: None,
});

impl Ui {
    /// Lets go of the buttons a move's wparam no longer has down. Without
    /// mouse capture a button let go outside the window sends that window no
    /// WM_*BUTTONUP, so the next move back inside is the first word of it
    /// (larpcity pull request 6921; upstream's mapmouse.rs has no
    /// counterpart here, and its swallow flags have none either: a held
    /// button here is Held.down, the right button a plain bool). The
    /// caller gates this on LARP_MAP_DRAG_RELEASE; 0/off never calls
    /// it and restores the old drag-until-button-up exactly.
    fn drop_released(&mut self, wparam: usize) {
        const MK_LBUTTON: usize = 0x0001;
        const MK_RBUTTON: usize = 0x0002;
        const MK_MBUTTON: usize = 0x0010;
        if wparam & MK_LBUTTON == 0 {
            self.lmb = Held::default();
        }
        if wparam & MK_RBUTTON == 0 {
            self.rmb = false;
        }
        if wparam & MK_MBUTTON == 0 {
            self.mmb = Held::default();
        }
    }

    fn pulse(&mut self, button: u32) {
        self.pulses.retain(|(b, _)| *b != button);
        self.pulses.push((button, Instant::now()));
    }

    /// Follows the mode: a new mode starts clean (a button held across
    /// the change is never a click in it).
    fn sync(&mut self, mode: UiMode) {
        if self.mode != mode {
            *self = Ui { mode, ..Default::default() };
            clear_map_inputs();
            if mode != UiMode::Map {
                set_map_cursor_active(false);
            }
        }
    }
}

fn client(hwnd: *mut std::ffi::c_void) -> Option<(i32, i32)> {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a plain query on a window of this process.
    (unsafe { wm::GetClientRect(hwnd, &mut rect) } != 0 && rect.right > 0 && rect.bottom > 0)
        .then_some((rect.right, rect.bottom))
}

fn norm_at(x: i32, y: i32, size: (i32, i32)) -> [f32; 2] {
    [(x as f32 / size.0 as f32).clamp(0.0, 1.0), (y as f32 / size.1 as f32).clamp(0.0, 1.0)]
}

/// A window message while the mouse is the menus' (`mode` not `None`):
/// the cursor's position, clicks, drags and the wheel. Returns whether it
/// was taken (the bindings do not see it).
pub(super) fn window_message(mode: UiMode, hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) -> bool {
    let mut ui = lock(&UI);
    ui.sync(mode);
    if mode == UiMode::None {
        return false;
    }
    let at = ((lparam & 0xffff) as u16 as i16 as i32, ((lparam >> 16) & 0xffff) as u16 as i16 as i32);
    let size = client(hwnd);
    let norm = size.map_or_else(cursor_norm, |s| norm_at(at.0, at.1, s));
    let place = |norm: [f32; 2]| {
        let moved = cursor_norm() != norm;
        CURSOR_X.store(norm[0].to_bits(), Ordering::Relaxed);
        CURSOR_Y.store(norm[1].to_bits(), Ordering::Relaxed);
        if moved {
            HOVER_SEQ.fetch_add(1, Ordering::AcqRel);
        }
    };
    let map = mode == UiMode::Map;
    match message {
        wm::WM_MOUSEMOVE => {
            // Before the cursor place and the drag below: a button let go
            // outside the window (no capture, so no WM_*BUTTONUP reached
            // this window) ends its drag at this first move back inside,
            // even when the client size cannot be read.
            if map && map_drag_release_on() {
                ui.drop_released(wparam);
            }
            if size.is_some() {
                place(norm);
            }
            if map {
                set_map_cursor_active(true);
                let step = ui.lmb.moved(at, norm).or_else(|| ui.mmb.moved(at, norm));
                if let Some(((dx, dy), prev)) = step {
                    let mut drag = lock(&DRAG);
                    match drag.as_mut() {
                        Some(s) => {
                            s.cur_norm = norm;
                            s.dx_px = s.dx_px.saturating_add(dx);
                            s.dy_px = s.dy_px.saturating_add(dy);
                        }
                        None => *drag = Some(DragStep { prev_norm: prev, cur_norm: norm, dx_px: dx, dy_px: dy }),
                    }
                }
            }
        }
        wm::WM_LBUTTONDOWN => {
            place(norm);
            ui.lmb.press(at, norm);
            if map {
                set_map_cursor_active(true);
            } else {
                ui.pulse(A);
            }
        }
        wm::WM_LBUTTONUP => {
            let was = std::mem::take(&mut ui.lmb);
            if map && was.down && !was.dragged {
                ui.pulse(A);
            }
        }
        wm::WM_MBUTTONDOWN if map => {
            place(norm);
            set_map_cursor_active(true);
            ui.mmb.press(at, norm);
        }
        wm::WM_MBUTTONUP if map => {
            let was = std::mem::take(&mut ui.mmb);
            if was.down && !was.dragged {
                ui.pulse(X);
            }
        }
        wm::WM_MBUTTONDOWN | wm::WM_MBUTTONUP => {}
        wm::WM_RBUTTONDOWN => {
            if map {
                set_map_cursor_active(true);
            }
            ui.rmb = true;
            ui.pulse(B);
        }
        wm::WM_RBUTTONUP => ui.rmb = false,
        wm::WM_XBUTTONDOWN | wm::WM_XBUTTONUP => {
            let down = message == wm::WM_XBUTTONDOWN;
            let (held, button) =
                if (wparam >> 16) & 0xffff == 2 { (&mut ui.xb2, RIGHT_SHOULDER) } else { (&mut ui.xb1, LEFT_SHOULDER) };
            *held = down;
            if down {
                ui.pulse(button);
            }
        }
        wm::WM_MOUSEWHEEL => {
            let delta = i32::from((wparam >> 16) as u16 as i16);
            if map && crate::mouselook::map_zoom_hooked() {
                set_map_cursor_active(true);
                ZOOM_WHEEL.fetch_add(delta, Ordering::Relaxed);
            } else {
                ui.wheel_rest += delta;
                let notches = ui.wheel_rest / 120;
                ui.wheel_rest %= 120;
                ui.wheel_steps = (ui.wheel_steps + notches).clamp(-16, 16);
            }
        }
        _ => return false,
    }
    true
}

/// The pad the mouse makes on the menus now; `buttons` the mouse buttons
/// held now (bits by virtual key, as `GetAsyncKeyState` has them), so a
/// release the window missed lets go.
pub(super) fn pad(mode: UiMode, buttons_held: u32) -> PadState {
    let mut ui = lock(&UI);
    ui.sync(mode);
    if mode == UiMode::None {
        return PadState::default();
    }
    let held = |vk: u32| buttons_held & (1 << vk) != 0;
    if !held(1) {
        ui.lmb = Held::default();
    }
    if !held(2) {
        ui.rmb = false;
    }
    if !held(4) {
        ui.mmb = Held::default();
    }
    if !held(5) {
        ui.xb1 = false;
    }
    if !held(6) {
        ui.xb2 = false;
    }
    let now = Instant::now();
    ui.pulses.retain(|(_, at)| now.duration_since(*at) < PULSE);
    let mut buttons = ui.pulses.iter().fold(0, |v, (b, _)| v | b);
    if mode == UiMode::Menu && ui.lmb.down {
        buttons |= A;
    }
    if ui.rmb {
        buttons |= B;
    }
    if ui.xb1 {
        buttons |= LEFT_SHOULDER;
    }
    if ui.xb2 {
        buttons |= RIGHT_SHOULDER;
    }
    // The wheel: one press per notch, a gap between.
    if let Some((_, since)) = ui.wheel_now
        && now.duration_since(since) >= WHEEL_PULSE
    {
        ui.wheel_now = None;
        ui.wheel_free_at = Some(now + WHEEL_GAP);
    }
    if ui.wheel_now.is_none() && ui.wheel_steps != 0 && ui.wheel_free_at.is_none_or(|t| now >= t) {
        let up = ui.wheel_steps > 0;
        ui.wheel_steps -= if up { 1 } else { -1 };
        ui.wheel_now = Some((up, now));
    }
    let mut pad = PadState { buttons, ..Default::default() };
    if let Some((up, _)) = ui.wheel_now {
        match mode {
            UiMode::Menu => pad.buttons |= if up { UP } else { DOWN },
            // The map without the zoom hook: the triggers zoom.
            _ => {
                if up {
                    pad.right_trigger = 1.0;
                } else {
                    pad.left_trigger = 1.0;
                }
            }
        }
    }
    pad
}

#[cfg(test)]
mod drag_distance_tests {
    use super::{DRAG_THRESHOLD_SQ, Held, Ui, drag_distance_sq};

    #[test]
    fn a_press_65535_pixels_away_is_past_the_threshold() {
        let (lo, hi) = (i32::from(i16::MIN), i32::from(i16::MAX));
        assert!(drag_distance_sq(hi - lo, hi - lo) >= DRAG_THRESHOLD_SQ);
        assert_eq!(drag_distance_sq(3, 4), 25);
        assert!(drag_distance_sq(1, 1) < DRAG_THRESHOLD_SQ);
    }

    #[test]
    fn a_button_let_go_outside_the_window_ends_its_drag_at_the_next_move() {
        // WM_MOUSEMOVE's wparam: MK_LBUTTON 0x0001, MK_RBUTTON 0x0002, MK_MBUTTON 0x0010.
        let dragging = |x| Held {
            down: true,
            origin: (100, 100),
            last: (x, 100),
            origin_norm: [0.5, 0.5],
            last_norm: [0.5, 0.5],
            dragged: true,
        };
        let mut ui = Ui::default();
        ui.lmb = dragging(120);
        ui.mmb = dragging(120);
        ui.rmb = true;

        // Left still down: its drag goes on; middle and right were let go.
        ui.drop_released(0x0001);
        assert!(ui.lmb.down && !ui.mmb.down && !ui.rmb);
        assert_eq!(
            ui.lmb.moved((130, 100), [0.6, 0.5]),
            Some(((10, 0), [0.5, 0.5]))
        );
        assert_eq!(ui.mmb.moved((130, 100), [0.6, 0.5]), None);

        // Left let go outside the window: a move back in drags nothing.
        ui.drop_released(0);
        assert!(!ui.lmb.down);
        assert_eq!(ui.lmb.moved((150, 100), [0.7, 0.5]), None);
    }
}
