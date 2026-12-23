//! `gameinput.dll`: input devices from the host. The title gets two: one
//! gamepad and the keyboard, both connected from the start to the end.
//!
//! The host's pads (host slots 0-3) come from SDL3 when its DLL is there
//! and starts (`sdl`: XInput's pads and the DualShock 4 and DualSense
//! too), else from XInput (`host`). Every poll they are joined into the one
//! gamepad ([`merged`]), with the keyboard's and mouse's stand-in presses
//! on top (`FALLBACK_BUTTONS`, or `mnk` with a bindings file). The title
//! is one player's: which host slot a pad sits in, what else the host lists
//! as a pad ahead of it (a keyboard's analog-joystick interface, a virtual
//! pad), and a pad that sleeps, goes and comes back in another slot are
//! then nothing the title has to follow: its device never changes.
//!
//! A poll thread turns host state into readings (a new one per change).
//! `LARP_INPUT_SCRIPT` plays a script of presses on host slot 0 (`script`).
#![allow(non_snake_case)]
// Title code calls these through the objects, passing pointers the real API
// would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::VecDeque;
use std::ffi::c_void;
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use super::xasync::{E_INVALIDARG, E_NOTIMPL};
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleExport, HleModule};

pub(crate) mod menumouse;
pub(crate) mod mnk;
pub(crate) mod tuning;
mod apple;
pub(crate) use apple::check_gamepads;
pub use apple::{check_apple_memory, monitor_apple_memory};
mod drop_pause;
mod focus;
pub(crate) use focus::verify_input;
mod mouse;
mod padcursor;
mod padwatch;
mod pedal;
mod pressure;
pub(crate) use mnk::aim_settings;
pub(crate) mod strength;

/// The F10 settings menu has the input.
pub(crate) fn f10_open() -> bool {
    mnk::MENU_OPEN.load(Ordering::Relaxed)
}
mod gyro;
mod idle;
mod pad_tune;
mod pad_poll;
mod feel;
mod haptics;
mod playstation;
mod ps5_trigger;
mod script;
mod sdl;
mod stats;
mod touchpad;

pub(crate) fn gyro_requested() -> bool {
    gyro::configured().is_some()
}

/// Whether a PlayStation pad (DualSense, DualSense Edge, or DualShock 4) is connected over HID.
pub fn playstation_pad_present() -> bool {
    playstation::present()
}

/// Installs the DualSense adaptive-trigger hook when `LARP_DS_TRIGGERS=1` is
/// set, the PS5 feel when a PlayStation pad is present at startup
/// (`LARP_DS_PS5_FEEL`, default auto), and the audio-haptics mixer hook when
/// `LARP_DS_HAPTICS=1` is, and registers a console control handler so Ctrl+C
/// and a console close release the pads cleanly.
pub fn install_dualsense_triggers() {
    playstation::install_hook();
    haptics::install();
    #[cfg(windows)]
    install_console_ctrl_handler();
}

/// The F10 "Light bar colour" row: a DualSense's light bar at that colour
/// (`None`, or `"dynamic"`: the title's own, or `LARP_DS_LIGHTBAR`'s), from
/// the next report it sends (larpcity 32fbe23).
pub fn set_dualsense_lightbar(colour: Option<&str>) {
    playstation::set_live_lightbar(colour);
}

/// The F10 "Light bar colour" row back at its default: `LARP_DS_LIGHTBAR`'s
/// colour, else the title's own.
pub fn reset_dualsense_lightbar() {
    playstation::clear_live_lightbar();
}

/// The F10 "Pad haptics" row: turns the audio haptics on or off while the
/// game runs; false when the mixer is not hooked, and the change needs the
/// next start (larpcity 32fbe23).
pub fn set_dualsense_haptics(mode: &str) -> bool {
    haptics::set_live_mode(mode)
}

/// Whether the audio haptics can be turned on and off while the game runs
/// (the mixer's hook is in): the F10 row's status line.
pub fn dualsense_haptics_live() -> bool {
    haptics::is_hooked()
}

/// Whether the DualSense's actuators play the haptics now.
pub fn dualsense_haptics_active() -> bool {
    haptics::active()
}

/// Whether there is no wired DualSense audio endpoint.
pub fn dualsense_haptics_no_usb() -> bool {
    haptics::no_endpoint()
}

/// True while a wireless output link owns the pad mix.
pub fn dualsense_haptics_wireless() -> bool {
    haptics::bluetooth_output()
}

pub fn dualsense_bluetooth_enabled() -> bool {
    haptics::bluetooth_enabled()
}

/// Measured Bluetooth DualSense input-report rate in Hz, if available.
pub fn dualsense_bt_link_hz() -> Option<u32> {
    playstation::bt_link_hz()
}

/// The F10 "Haptics gain" row: the actuator gain in dB, at once.
pub fn set_dualsense_haptics_gain_db(db: f32) {
    haptics::set_gain_db(db);
}

/// The F10 "Haptics gain" row back at its default (+8 dB, or 0 dB while the
/// PS5 feel patches the title's haptics gain).
pub fn reset_dualsense_haptics_gain_default() {
    haptics::reset_gain_db();
}

/// The F10 "Trigger rumble style" row: `Some(true)` the rigid wall,
/// `Some(false)` the vibration with a frequency, `None` the environment's
/// (`LARP_DS_TRIGGER_RUMBLE=wall`) (larpcity 174ff25).
pub fn set_dualsense_trigger_rumble(wall: Option<bool>) {
    playstation::set_trigger_rumble_style(wall);
}

/// Before the process ends, from any exit path (the title's end, a crash, a
/// console control event): release a DualSense's adaptive triggers, stop the
/// audio-haptics player and the motors of a connected XInput pad (larpcity
/// bb3ce1d). The first call does it; later ones wait for it and return.
pub fn end() {
    static ENDED: std::sync::Once = std::sync::Once::new();
    ENDED.call_once(|| {
        playstation::end();
        haptics::end();
        host::stop_xinput_rumble();
    });
}

/// Whether the title's motor levels reach the pads (`pad_rumble`,
/// `LARP_RUMBLE=off`): on unless the option or the variable says off. The
/// menu's row sets it while the title runs; the rumble thread stops the
/// motors once when it goes off.
static RUMBLE_ON: AtomicBool = AtomicBool::new(true);

/// Turns the pads' motors off or on (`pad_rumble`, `LARP_RUMBLE`; the
/// settings' `ours`, at load and on the menu's row).
pub fn set_rumble_enabled(on: bool) {
    RUMBLE_ON.store(on, Ordering::Relaxed);
}

/// [`set_rumble_enabled`]'s state now.
pub fn rumble_enabled() -> bool {
    RUMBLE_ON.load(Ordering::Relaxed)
}

/// Whether a console-control exit first drains queued saves
/// (LARP_CONSOLE_ORDERLY, on unless 0 or off; off restores the pad-only
/// release). From larpcity 6d00aae1 (Dr.Jumbled, GPL-3.0-or-later), adapted:
/// this tree has no orderly-shutdown hook registry and no crash marker to
/// clear, so the orderly step is the save drain lifecycle's end already runs.
#[cfg(any(windows, test))]
fn console_orderly() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_CONSOLE_ORDERLY"))
}

/// What a console control event does before Windows' default handler ends
/// the process: for Ctrl+C (0), Ctrl+Break (1) and closing the console
/// window (2) it runs orderly (drain queued saves, so a run the player ended
/// is not lost mid-save), then release (the pads). Other events (log-off,
/// shut-down) do neither. Runs on the thread Windows makes for the event
/// while other threads still run: a panic in either step is caught here, so
/// the other step still runs and nothing unwinds into Windows.
#[cfg(any(windows, test))]
fn on_console_ctrl(ctrl_type: u32, orderly: impl FnOnce(), release: impl FnOnce()) {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    if ctrl_type > 2 {
        return;
    }
    if catch_unwind(AssertUnwindSafe(orderly)).is_err() {
        tracing::warn!("console control: draining the queued saves panicked; the pads are still released");
    }
    if catch_unwind(AssertUnwindSafe(release)).is_err() {
        tracing::warn!("console control: releasing the pads panicked");
    }
}

#[cfg(test)]
mod console_ctrl_tests {
    use super::on_console_ctrl;
    use std::cell::{Cell, RefCell};

    #[test]
    fn ctrl_c_break_and_close_run_the_orderly_step_then_release_the_pads() {
        for ctrl_type in [0, 1, 2] {
            let order = RefCell::new(Vec::new());
            on_console_ctrl(ctrl_type, || order.borrow_mut().push("orderly"), || order.borrow_mut().push("release"));
            assert_eq!(*order.borrow(), ["orderly", "release"], "event {ctrl_type}");
        }
        for ctrl_type in [5, 6] {
            let (orderly, release) = (Cell::new(0), Cell::new(0));
            on_console_ctrl(ctrl_type, || orderly.set(orderly.get() + 1), || release.set(release.get() + 1));
            assert_eq!((orderly.get(), release.get()), (0, 0), "event {ctrl_type}");
        }
    }

    #[test]
    fn a_panicking_orderly_step_still_releases_the_pads_and_does_not_unwind() {
        let released = Cell::new(false);
        on_console_ctrl(0, || panic!("a shutdown step failed"), || released.set(true));
        assert!(released.get(), "the pads are released after a step panicked");
    }
}

/// Releases the pads when Ctrl+C, Ctrl+Break or the console's close reaches the
/// process, before the default handler ends it (larpcity bb3ce1d).
#[cfg(windows)]
fn install_console_ctrl_handler() {
    use windows_sys::Win32::System::Console::{
        SetConsoleCtrlHandler,
    };
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    // SAFETY: the console calls this with the event's type on a thread of its
    // own; it only releases the pads and lets the default handler end us.
    unsafe extern "system" fn on_ctrl(ctrl_type: u32) -> i32 {
        on_console_ctrl(
            ctrl_type,
            || {
                if console_orderly() {
                    // Drain queued saves (the orderly half of lifecycle's end,
                    // minus its pipeline-cache save, which a console exit
                    // still skips as before) before the pads are released.
                    super::xgamesave::at_exit();
                }
            },
            end,
        );
        0 // FALSE: Windows' default handler then ends the process.
    }
    INSTALLED.call_once(|| {
        // SAFETY: a process-lifetime handler of the console's type.
        unsafe {
            SetConsoleCtrlHandler(Some(on_ctrl), 1);
        }
    });
}

/// `LARP_INPUT_BATTERY`: the pad's battery in the input report. Off here;
/// the SDL path still compiles its power query.
fn battery_switch() -> bool {
    false
}

/// The documented errors.
pub const DEVICE_DISCONNECTED: HRESULT = 0x838A_0001_u32 as i32;
pub const DEVICE_NOT_FOUND: HRESULT = 0x838A_0002_u32 as i32;
pub const READING_NOT_FOUND: HRESULT = 0x838A_0003_u32 as i32;
pub const REFERENCE_TOO_OLD: HRESULT = 0x838A_0004_u32 as i32;
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;

/// Input kinds (bits) our devices have.
const KEYBOARD_KIND: u32 = 0x10;
const GAMEPAD_KIND: u32 = 0x4_0000;
/// Device status of a connected device: connected, input enabled.
const STATUS_CONNECTED: u32 = 0x3;
const ASYNC_ENUMERATION: u32 = 1;

/// Gamepad buttons; the title maps each bit to one of its pad buttons.
const MENU: u32 = 0x1;
const VIEW: u32 = 0x2;
const A: u32 = 0x4;
const B: u32 = 0x8;
const X: u32 = 0x10;
const Y: u32 = 0x20;
const UP: u32 = 0x40;
const DOWN: u32 = 0x80;
const LEFT: u32 = 0x100;
const RIGHT: u32 = 0x200;
const LEFT_SHOULDER: u32 = 0x400;
const RIGHT_SHOULDER: u32 = 0x800;
const LEFT_STICK: u32 = 0x1000;
const RIGHT_STICK: u32 = 0x2000;

/// Host pad slots: what the host's source lists, joined into [`PAD`].
const PADS: usize = 4;
/// The title's devices: the gamepad, the keyboard.
const PAD: usize = 0;
const KEYBOARD: usize = 1;
const DEVICES: usize = 2;

/// Readings kept per device for next/previous lookups.
const HISTORY: usize = 32;
const POLL: Duration = Duration::from_millis(8);

/// The keyboard's stand-in gamepad (virtual key, button); README lists it.
/// Sticks: W/A/S/D left, I/J/K/L right; triggers Z and C.
const FALLBACK_BUTTONS: [(u8, u32); 14] = [
    (0x1B, MENU), // Esc
    (0x09, VIEW), // Tab
    (0x0D, A),    // Enter
    (0x08, B),    // Backspace
    (b'X', X),
    (b'Y', Y),
    (0x26, UP), // arrows
    (0x28, DOWN),
    (0x25, LEFT),
    (0x27, RIGHT),
    (b'Q', LEFT_SHOULDER),
    (b'E', RIGHT_SHOULDER),
    (b'F', LEFT_STICK),
    (b'H', RIGHT_STICK),
];

/// A gamepad reading: triggers 0 to 1, sticks -1 to 1 (up positive).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PadState {
    buttons: u32,
    left_trigger: f32,
    right_trigger: f32,
    left_x: f32,
    left_y: f32,
    right_x: f32,
    right_y: f32,
}

fn pad_menu_chord(pads: &[Option<PadState>; PADS]) -> bool {
    pads.iter().flatten().any(|pad| pad.buttons == (MENU | VIEW))
}

impl PadState {
    /// Whether anything on the pad is pressed or held off its rest.
    fn pressed(&self) -> bool {
        self.buttons != 0
            || [self.left_trigger, self.right_trigger, self.left_x, self.left_y, self.right_x, self.right_y]
                .iter()
                .any(|v| v.abs() > 0.25)
    }
}

/// The kind of device the player used last, for live prompts
/// (`LARP_PROMPTS=live`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastInput {
    /// A key, a mouse button/wheel, or deliberate mouse movement.
    KeyboardMouse,
    /// An Xbox / generic host pad read through XInput or SDL.
    Pad,
    /// A DualSense / DualSense Edge / DualShock 4 read over native HID or SDL.
    PlayStationPad,
}

/// [`LastInput`] encoded as a u8; 0 until any input is seen.
static LAST_INPUT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

impl LastInput {
    const fn code(self) -> u8 {
        match self {
            Self::KeyboardMouse => 1,
            Self::Pad => 2,
            Self::PlayStationPad => 3,
        }
    }

    const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::KeyboardMouse),
            2 => Some(Self::Pad),
            3 => Some(Self::PlayStationPad),
            _ => None,
        }
    }
}

pub(crate) fn note_input(input: LastInput) {
    if focus::background() {
        return;
    }
    // A resting pad sleeps while the keyboard and mouse play (LARP_PAD_WAKE).
    if input == LastInput::KeyboardMouse {
        note_kbm_activity();
    }
    // Read first: this runs on every input poll, and a store of the same value still dirties the cache line.
    if LAST_INPUT.load(Ordering::Relaxed) != input.code() {
        LAST_INPUT.store(input.code(), Ordering::Relaxed);
    }
}

/// The kind of device the player used last; `None` until any input is seen.
pub fn last_input() -> Option<LastInput> {
    LastInput::from_code(LAST_INPUT.load(Ordering::Relaxed))
}

/// Bound `(gas, brake)` virtual keys for keyboard driving trigger key-cap prompts.
pub fn driving_key_caps() -> (Vec<u8>, Vec<u8>) {
    mouse::driving_key_caps()
}

/// A pad of the host's (not the script, not the keyboard) has pressed
/// something since the start.
static HOST_PAD_USED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// [`now`] when a host pad last pressed something ([`kbm_takes_back`]).
static HOST_PAD_PRESSED_AT: AtomicU64 = AtomicU64::new(0);
/// How long every host pad rests before a key or a click gives the
/// keyboard the pads back ([`kbm_takes_back`]), in microseconds.
const KBM_RETURN_AFTER_US: u64 = 1_500_000;

/// `LARP_KBM_RETURN=1`: [`HOST_PAD_USED`] is not for the whole session; a
/// key or a click with the pads at rest gives the keyboard and mouse the
/// pads back. Off unless exactly `1`. Read once.
fn kbm_return() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_KBM_RETURN").as_deref() == Ok("1"))
}

/// Whether the keyboard takes the pads back: on, a host pad used, and it
/// last pressed something at least [`KBM_RETURN_AFTER_US`] before `now`.
fn kbm_return_due(on: bool, pad_used: bool, now: u64, pad_pressed_at: u64) -> bool {
    on && pad_used && now.saturating_sub(pad_pressed_at) >= KBM_RETURN_AFTER_US
}

/// The keyboard or mouse was used (a key held, a click) with the host pads
/// at rest: with `LARP_KBM_RETURN=1` and the pads resting long enough, they
/// press the pads again, as before any host pad was used; the next press of
/// a host pad takes them again. True when it happened.
pub(super) fn kbm_takes_back() -> bool {
    if !kbm_return_due(
        kbm_return(),
        HOST_PAD_USED.load(Ordering::Relaxed),
        now(),
        HOST_PAD_PRESSED_AT.load(Ordering::Relaxed),
    ) {
        return false;
    }
    HOST_PAD_USED.store(false, Ordering::Relaxed);
    tracing::info!("input: keyboard or mouse used with the pads at rest; the keyboard presses the pads again (LARP_KBM_RETURN)");
    true
}
/// Per host slot: the times the host's state for it changed (its packet
/// number), since the last report.
static HOST_PACKETS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];
/// Per host slot: by how much its packet number rose, since the last
/// report (above [`HOST_PACKETS`]: the host's state changed more than once
/// between two polls).
static HOST_PACKET_STEPS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];

/// What a read of a host slot with a pad feeds besides its state, for
/// either host source: the counts of its packet number ([`HOST_PACKETS`],
/// [`HOST_PACKET_STEPS`]), a debug line per press and release, and
/// [`HOST_PAD_USED`].
#[derive(Default)]
struct Packets {
    /// The packet number last seen per slot.
    packet: [Option<u32>; PADS],
    /// Per slot, what was down when last read: XInput's button bits, and
    /// above them the two triggers past half way.
    down: [u32; PADS],
}

impl Packets {
    /// A read of `slot`: its packet number (a count of the host state's
    /// changes), what is down (in [`Packets::down`]'s layout), its state.
    fn read(&mut self, slot: usize, packet: u32, down: u32, pad: &PadState) {
        let steps = self.packet[slot].map_or(0, |before| packet.wrapping_sub(before));
        if self.packet[slot] != Some(packet) {
            self.packet[slot] = Some(packet);
            HOST_PACKETS[slot].fetch_add(1, Ordering::Relaxed);
            HOST_PACKET_STEPS[slot].fetch_add(u64::from(steps), Ordering::Relaxed);
        }
        // A line per press and release, with the log's own time: beside
        // the kernel's time for the same event (`evtest` on the pad) it
        // gives the delay below this read.
        if down != self.down[slot] {
            tracing::debug!(
                "input edge: host slot {slot} buttons {:#06x} -> {:#06x}, triggers down (left, right) {:?} -> {:?}, \
                 packet number up {steps}",
                self.down[slot] & 0xffff,
                down & 0xffff,
                (self.down[slot] >> 16 & 1, self.down[slot] >> 17 & 1),
                (down >> 16 & 1, down >> 17 & 1),
            );
            self.down[slot] = down;
        }
        if pad.pressed() && kbm_return() {
            HOST_PAD_PRESSED_AT.store(now(), Ordering::Relaxed);
        }
        if !HOST_PAD_USED.load(Ordering::Relaxed) && pad.pressed() {
            HOST_PAD_USED.store(true, Ordering::Relaxed);
            tracing::debug!(slot, "input: a host pad is in use, the keyboard no longer presses the pads");
        }
    }

    /// `slot` was found empty: the next pad there starts a count of its own.
    fn gone(&mut self, slot: usize) {
        self.packet[slot] = None;
    }
}

/// One key held down: scan code (0xE0xx when extended), character, key.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct KeyState {
    scan_code: u32,
    code_point: u32,
    virtual_key: u8,
    dead_key: bool,
}

const _: () = assert!(size_of::<KeyState>() == 12 && size_of::<PadState>() == 28);

/// The host's input.
trait Source: Send {
    /// Recorded input must always advance on the original clock.
    fn live_pad(&self) -> bool {
        false
    }
    /// The pad in host slot `slot`, `None` when the slot is empty.
    fn pad(&mut self, slot: usize) -> Option<PadState>;
    /// Keys held down; none while the title's window lacks focus.
    fn keys(&mut self) -> Vec<KeyState>;
    /// What sets a pad's motor speeds on the host (slot; low frequency,
    /// left; high frequency, right). Apart from the source: the host's call
    /// can block, and must not hold up the readings.
    fn rumbler(&self) -> Rumbler;
}

type Rumbler = Box<dyn FnMut(usize, u16, u16) + Send>;

fn fallback(keys: &[KeyState]) -> PadState {
    if mouse::controls_mode() == mouse::ControlsMode::Mnk || mouse::mouse_captured() {
        return mouse::mnk_pad(keys);
    }
    let on = |vk: u8| {
        if keys.iter().any(|k| k.virtual_key == vk) {
            1.0
        } else {
            0.0
        }
    };
    PadState {
        buttons: FALLBACK_BUTTONS
            .iter()
            .filter(|(vk, _)| on(*vk) != 0.0)
            .fold(0, |all, (_, bit)| all | bit),
        left_trigger: on(b'Z'),
        right_trigger: on(b'C'),
        left_x: on(b'D') - on(b'A'),
        left_y: on(b'W') - on(b'S'),
        right_x: on(b'L') - on(b'J'),
        right_y: on(b'I') - on(b'K'),
    }
}

/// The host's pads as one: every button held on any of them, each trigger
/// its furthest press, each stick the one pushed furthest. It is how the
/// title itself joins the devices of one player, so a second pad in the
/// player's hands, or lying on the desk, acts as it would there.
fn merged(pads: &[Option<PadState>; PADS]) -> PadState {
    let reach = |x: f32, y: f32| x * x + y * y;
    let mut all = PadState::default();
    for pad in pads.iter().flatten() {
        all.buttons |= pad.buttons;
        all.left_trigger = all.left_trigger.max(pad.left_trigger);
        all.right_trigger = all.right_trigger.max(pad.right_trigger);
        if reach(pad.left_x, pad.left_y) > reach(all.left_x, all.left_y) {
            (all.left_x, all.left_y) = (pad.left_x, pad.left_y);
        }
        if reach(pad.right_x, pad.right_y) > reach(all.right_x, all.right_y) {
            (all.right_x, all.right_y) = (pad.right_x, pad.right_y);
        }
    }
    all
}

/// Standard XInput left-thumbstick centre deadzone (`7849 / 32767`).
const DEFAULT_LEFT_DEADZONE: f32 = 7849.0 / 32767.0;
/// Standard XInput right-thumbstick centre deadzone (`8689 / 32767`).
const DEFAULT_RIGHT_DEADZONE: f32 = 8689.0 / 32767.0;
/// Standard XInput trigger threshold (`30 / 255`).
const DEFAULT_TRIGGER_THRESHOLD: f32 = 30.0 / 255.0;

/// Whether the switch `var` is set (`1`, `on`, `true`, `yes`).
fn switch(var: &str) -> bool {
    std::env::var(var).ok().is_some_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
    })
}

/// `LARP_PAD_DEADZONE`: off unless set. `1`/`on` takes XInput's own radii; a
/// number 0.0 to 0.90 is one radius for both sticks. `None`: the host's
/// values as they come, as before.
fn pad_deadzone() -> Option<Option<f32>> {
    static RADIUS: OnceLock<Option<Option<f32>>> = OnceLock::new();
    *RADIUS.get_or_init(|| {
        let raw = std::env::var("LARP_PAD_DEADZONE").ok()?;
        let text = raw.trim().to_ascii_lowercase();
        if matches!(text.as_str(), "" | "0" | "off" | "false" | "no") {
            return None;
        }
        let radius = match text.as_str() {
            "1" | "on" | "true" | "yes" => None,
            _ => match text.parse::<f32>() {
                Ok(v) if v.is_finite() => Some(v.clamp(0.0, 0.90)),
                _ => {
                    tracing::warn!(
                        "input: LARP_PAD_DEADZONE={raw} is neither on nor a radius 0.0-0.90, no deadzone"
                    );
                    return None;
                }
            },
        };
        tracing::info!(
            deadzone = format_args!(
                "{}",
                radius.map_or_else(|| "XInput's own".to_owned(), |v| format!("{v:.2}"))
            ),
            "input: an inner deadzone on the host pads' sticks and triggers (LARP_PAD_DEADZONE)"
        );
        Some(radius)
    })
}

fn zero_stick_deadzone(x: &mut f32, y: &mut f32, dz: f32) {
    if x.hypot(*y) <= dz {
        *x = 0.0;
        *y = 0.0;
    }
}

/// [`apply_deadzone`] with its radii given: the sticks zeroed inside their
/// radius (noise at rest then does not cross the title's movement
/// threshold), the triggers below their threshold.
fn apply_deadzone_with(mut pad: PadState, left_dz: f32, right_dz: f32, trigger_dz: f32) -> PadState {
    zero_stick_deadzone(&mut pad.left_x, &mut pad.left_y, left_dz);
    zero_stick_deadzone(&mut pad.right_x, &mut pad.right_y, right_dz);
    if pad.left_trigger <= trigger_dz {
        pad.left_trigger = 0.0;
    }
    if pad.right_trigger <= trigger_dz {
        pad.right_trigger = 0.0;
    }
    pad
}

/// A host pad read with the inner deadzone `LARP_PAD_DEADZONE` asks for,
/// none without the switch.
fn apply_deadzone(pad: PadState) -> PadState {
    if let Some(tune) = pad_tune::configured() {
        return tune.apply(pad);
    }
    let Some(radius) = pad_deadzone() else {
        return pad;
    };
    apply_deadzone_with(
        pad,
        radius.unwrap_or(DEFAULT_LEFT_DEADZONE),
        radius.map_or(DEFAULT_RIGHT_DEADZONE, |v| v.max(DEFAULT_RIGHT_DEADZONE)),
        DEFAULT_TRIGGER_THRESHOLD,
    )
}

/// `LARP_IGNORE_PADS=1`: the host's physical pads are hidden from the title
/// (a keyboard and mouse setup beside a pad with a drifting stick).
fn ignore_physical_pads() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch("LARP_IGNORE_PADS");
        if on {
            tracing::info!("input: the host's physical pads are hidden (LARP_IGNORE_PADS)");
        }
        on
    })
}

/// `LARP_PAD_WAKE=1`: a pad lying on the desk no longer presses anything
/// while the keyboard and mouse play; a press of its buttons, triggers or
/// sticks wakes it at once.
fn pad_wake() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch("LARP_PAD_WAKE");
        if on {
            tracing::info!("input: a resting pad sleeps while the keyboard and mouse play (LARP_PAD_WAKE)");
        }
        on
    })
}

/// Something on the pad was pressed that a pad at rest does not do: a
/// button, a trigger a quarter in, or a stick pushed well out.
fn pad_deliberate_wake(pad: &PadState) -> bool {
    pad.buttons != 0
        || pad.left_trigger >= 0.25
        || pad.right_trigger >= 0.25
        || pad.left_x.hypot(pad.left_y) >= 0.70
        || pad.right_x.hypot(pad.right_y) >= 0.70
}

fn pad_resting(pad: &PadState) -> bool {
    pad.buttons == 0
        && pad.left_trigger < 0.20
        && pad.right_trigger < 0.20
        && pad.left_x.hypot(pad.left_y) < 0.55
        && pad.right_x.hypot(pad.right_y) < 0.55
}

/// A poll of the wake state `awake`: a pad that pressed something wakes it;
/// it sleeps again once the keyboard or mouse is used while every pad rests;
/// while asleep, every pad is at rest.
fn step_pad_wake(
    mut pads: [Option<PadState>; PADS],
    kbm_activity: bool,
    awake: &mut bool,
) -> [Option<PadState>; PADS] {
    if pads.iter().flatten().any(pad_deliberate_wake) {
        *awake = true;
    } else if *awake && kbm_activity && pads.iter().flatten().all(pad_resting) {
        *awake = false;
    }
    if !*awake {
        for slot in &mut pads {
            if slot.is_some() {
                *slot = Some(PadState::default());
            }
        }
    }
    pads
}

/// The host's pads as the title gets them: hidden with `LARP_IGNORE_PADS`,
/// and with `LARP_PAD_WAKE` a resting pad's drift kept from the title while
/// the keyboard and mouse play (`kbm_active`: one of them is how the player
/// plays).
fn filter_physical_pads(
    pads: [Option<PadState>; PADS],
    kbm_active: bool,
    kbm_activity: bool,
) -> [Option<PadState>; PADS] {
    if ignore_physical_pads() {
        return [None; PADS];
    }
    if !kbm_active || !pad_wake() {
        return pads;
    }
    static AWAKE: AtomicBool = AtomicBool::new(true);
    let mut awake = AWAKE.load(Ordering::Relaxed);
    let out = step_pad_wake(pads, kbm_activity, &mut awake);
    AWAKE.store(awake, Ordering::Relaxed);
    out
}

/// The player used the keyboard or mouse since the last poll: a key, a mouse
/// button or the wheel (`note_input`), or the mouse's motion (`mnk`). For
/// [`pad_wake`].
static KBM_ACTIVITY: AtomicBool = AtomicBool::new(false);

/// The keyboard or mouse was used: a resting pad sleeps at a later poll.
fn note_kbm_activity() {
    KBM_ACTIVITY.store(true, Ordering::Relaxed);
}

fn take_kbm_activity() -> bool {
    KBM_ACTIVITY.swap(false, Ordering::Relaxed)
}

/// A pad with the keyboard's stand-in state on top: its buttons added, and
/// a trigger or stick the keys drive taking the keys' value while held. A
/// trigger keeps the firmer of the pad's and the keys' press, so a key press
/// scaled by `LARP_KEY_STRENGTH` never hides a real pad's trigger; at full
/// strength a key press is 1.0 and this is the old behaviour bit for bit.
fn with_keys(pad: PadState, keys: &PadState) -> PadState {
    let or = |pad: f32, key: f32| if key != 0.0 { key } else { pad };
    PadState {
        buttons: pad.buttons | keys.buttons,
        left_trigger: pad.left_trigger.max(keys.left_trigger),
        right_trigger: pad.right_trigger.max(keys.right_trigger),
        left_x: or(pad.left_x, keys.left_x),
        left_y: or(pad.left_y, keys.left_y),
        right_x: or(pad.right_x, keys.right_x),
        right_y: or(pad.right_y, keys.right_y),
    }
}

/// The player's photo key: F11, or what `LARP_PHOTO_KEY` names (`F1`..`F12`,
/// a letter or a digit; `off`, `none` or `0` for none). The first-person
/// key wins a clash. Read once.
fn photo_key() -> Option<u8> {
    static KEY: std::sync::OnceLock<Option<u8>> = std::sync::OnceLock::new();
    *KEY.get_or_init(|| {
        photo_key_of(std::env::var("LARP_PHOTO_KEY").ok().as_deref()).filter(|&k| Some(k) != first_person_key())
    })
}

/// [`photo_key`] for the variable's text (`None`: unset, F11).
fn photo_key_of(text: Option<&str>) -> Option<u8> {
    let Some(text) = text else { return Some(0x7A) };
    let t = text.trim();
    if matches!(t.to_ascii_lowercase().as_str(), "" | "0" | "off" | "none") {
        return None;
    }
    let key = named_key(t);
    if key.is_none() {
        tracing::warn!("LARP_PHOTO_KEY={t}: not F1..F12, a letter or a digit; photos have no key");
    }
    key
}

/// A new press of the photo key ([`photo_key`]) saves the picture on
/// screen as a PNG in the photo folder (`larp_gpu::capture::photo`, as the
/// title's photo mode does; larp's own panels left out). The title is not
/// given the key.
fn photo_keys(mut keys: Vec<KeyState>) -> Vec<KeyState> {
    let Some(key) = photo_key() else { return keys };
    static HELD: AtomicBool = AtomicBool::new(false);
    let held = keys.iter().any(|k| k.virtual_key == key);
    if HELD.swap(held, Ordering::Relaxed) != held && held {
        match larp_gpu::capture::photo() {
            Some(folder) => tracing::info!(folder = %folder.display(), "photo key: the picture on screen is saved as a photo"),
            None => tracing::info!("photo key: photos are off (LARP_PHOTO=0); nothing saved"),
        }
    }
    keys.retain(|k| k.virtual_key != key);
    keys
}

/// Whether `vk` is the configured performance overlay key (F9 by default;
/// off means no key).
pub(crate) fn is_perf_key(vk: u8) -> bool {
    larp_gpu::overlay::perf::is_panel_key(vk)
}

/// Changes the performance overlay shortcut live. Causeway's flight keys
/// are fixed (not resolved per binding), so there is no reservation table to
/// refresh here.
pub(crate) fn set_perf_key(vk: u8) {
    larp_gpu::overlay::perf::set_panel_key(vk);
}

/// The performance panel's key (`larp_gpu::overlay::perf`): each press
/// shows or hides the panel. The title is not given the key. While F10 is
/// open, Page Up / Page Down stay available as its tab keys even when one
/// of them is also the overlay key.
fn perf_key(mut keys: Vec<KeyState>) -> Vec<KeyState> {
    let key = larp_gpu::overlay::perf::panel_key();
    if key == 0 {
        larp_gpu::overlay::perf::key(false);
        return keys;
    }
    let held = keys.iter().any(|k| k.virtual_key == key);
    if mnk::menu_open() && matches!(key, 0x21 | 0x22) {
        // Keep the shared edge state in sync without cycling or taking the key.
        larp_gpu::overlay::perf::prime(held);
        return keys;
    }
    // (The panel also reads the key itself now and then, for when the title
    // does not poll; both go through `perf::key` so one press is one step.)
    larp_gpu::overlay::perf::key(held);
    keys.retain(|k| k.virtual_key != key);
    keys
}

/// The edge/policy half of [`perf_key`] for the pure tests: given the
/// configured key, whether it is currently held, whether F10 is open, the
/// last seen held state and the key state after a live change, returns
/// `(consume, prime, report_held, toggle)`.
#[cfg(test)]
fn perf_key_step(
    key: u8,
    held: bool,
    menu_open: bool,
    release_first: bool,
    held_before: bool,
) -> (bool, bool, bool, bool) {
    if key == 0 {
        return (false, false, false, false);
    }
    if menu_open && matches!(key, 0x21 | 0x22) {
        return (false, true, held, false);
    }
    let (toggle, _) = larp_gpu::overlay::perf::edge_action(true, release_first, held_before, held);
    (true, false, held, toggle)
}

/// The key that switches the first-person view (`first_person`): F8, or what
/// `LARP_FIRST_PERSON_KEY` names (`F1`..`F12`, a letter or a digit; `off`,
/// `none` or `0` for none). F8 by default: F7 is the diagnostics capture
/// key, and a mod menu that opens on a key is the reason to name another.
/// Read once.
fn first_person_key() -> Option<u8> {
    static KEY: std::sync::OnceLock<Option<u8>> = std::sync::OnceLock::new();
    *KEY.get_or_init(|| {
        let mods = std::env::var("LARP_NATIVE_MODS").is_ok_and(|v| v.trim() == "1");
        first_person_key_with(std::env::var("LARP_FIRST_PERSON_KEY").ok().as_deref(), mods)
    })
}

/// [`first_person_key_of`], but with native mods on (`LARP_NATIVE_MODS=1`, experimental
/// multiplayer) an unset key is F12: the multiplayer mod opens its server browser on F8.
/// A key named in `LARP_FIRST_PERSON_KEY` wins either way; mods off, nothing changes.
fn first_person_key_with(text: Option<&str>, mods: bool) -> Option<u8> {
    if text.is_none() && mods {
        return Some(0x7B);
    }
    first_person_key_of(text)
}

/// [`first_person_key`] for the variable's text (`None`: unset, F8).
fn first_person_key_of(text: Option<&str>) -> Option<u8> {
    let Some(text) = text else { return Some(0x77) };
    let t = text.trim();
    if matches!(t.to_ascii_lowercase().as_str(), "" | "0" | "off" | "none") {
        return None;
    }
    let key = named_key(t);
    if key.is_none() {
        tracing::warn!(
            "LARP_FIRST_PERSON_KEY={t}: not F1..F12, a letter or a digit; first person has no key"
        );
    }
    key
}

/// A virtual key by name: `F1`..`F12`, or one letter or digit.
fn named_key(text: &str) -> Option<u8> {
    let t = text.trim().to_ascii_uppercase();
    if let Some(n) = t.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=12).contains(n)) {
        return Some(0x6F + n);
    }
    match t.as_bytes() {
        [c] if c.is_ascii_alphanumeric() => Some(*c),
        _ => None,
    }
}

/// Diagnostics: F7 captures the next frame with its targets
/// (`larp_gpu::capture::key`); F8, while the pass recorder is on
/// (`larp_gpu::passrec`), starts or stops its continuous recording. The
/// title is not given a key taken here, and the first-person key is never
/// taken.
#[cfg(feature = "diagnostics")]
fn record_keys(mut keys: Vec<KeyState>) -> Vec<KeyState> {
    const KEYS: [u8; 2] = [0x76, 0x77];
    static HELD: [std::sync::atomic::AtomicBool; 2] = [const { std::sync::atomic::AtomicBool::new(false) }; 2];
    let first_person = first_person_key();
    let taken = [
        first_person != Some(KEYS[0]) && !is_perf_key(KEYS[0]),
        larp_gpu::passrec::on() && first_person != Some(KEYS[1]) && !is_perf_key(KEYS[1]),
    ];
    for (i, key) in KEYS.into_iter().enumerate() {
        if !taken[i] {
            continue;
        }
        let held = keys.iter().any(|k| k.virtual_key == key);
        if HELD[i].swap(held, Ordering::Relaxed) != held && held {
            if i == 0 {
                larp_gpu::capture::key();
            } else {
                larp_gpu::passrec::key();
            }
        }
    }
    keys.retain(|k| !KEYS.iter().zip(taken).any(|(&key, taken)| taken && k.virtual_key == key));
    keys
}

/// Pick one menu key for both the polled input and the cursor handoff.
/// VISE uses F10 for its Shared Mods Hub. An explicit F6 setting leaves
/// F10 to that hub. An existing first-person or photo binding has priority.
pub(crate) fn menu_shortcut() -> Option<u8> {
    static KEY: std::sync::OnceLock<Option<u8>> = std::sync::OnceLock::new();
    *KEY.get_or_init(|| {
        let choice = std::env::var("LARP_MENU_SHORTCUT").unwrap_or_default();
        menu_shortcut_for(
            &choice,
            crate::settings::menu_enabled(),
            first_person_key(),
            photo_key(),
        )
    })
}

fn menu_shortcut_for(
    choice: &str,
    enabled: bool,
    first: Option<u8>,
    photo: Option<u8>,
) -> Option<u8> {
    if !enabled {
        return None;
    }
    let choice = choice.trim();
    if choice.eq_ignore_ascii_case("legacy") {
        // Explicit opt-in legacy F10 binding when the menu is enabled.
        return Some(0x79);
    }
    let free = |vk| first != Some(vk) && photo != Some(vk);
    if choice.eq_ignore_ascii_case("f6") && free(0x75) {
        return Some(0x75);
    }
    free(0x79).then_some(0x79)
}

#[test]
fn the_quick_menu_respects_reserved_bindings_and_releases_unused_keys() {
    let key = menu_shortcut_for;
    assert_eq!(key("", true, None, None), Some(0x79));
    assert_eq!(key("invalid", true, None, None), Some(0x79));
    assert_eq!(key(" F6 ", true, None, None), Some(0x75));
    assert_eq!(key("f6", true, Some(0x75), None), Some(0x79));
    assert_eq!(key("f6", true, None, Some(0x75)), Some(0x79));
    assert_eq!(key("f6", true, Some(0x79), Some(0x75)), None);
    assert_eq!(key("f6", true, None, Some(0x79)), Some(0x75));
    assert_eq!(key("", true, Some(0x79), None), None);
    assert_eq!(key("legacy", true, None, None), Some(0x79));
    for option in ["f6", "", "f10", "legacy"] {
        assert_eq!(key(option, false, None, None), None);
    }
}

/// The settings menu's share of a poll (`crate::settings`): the actions
/// held on the host's pads (joined) and keyboard. While the menu takes the
/// input the title gets a pad at rest and no keys.
fn menu_input(pad: PadState, keys: Vec<KeyState>, pad_toggle: bool) -> (PadState, Vec<KeyState>) {
    use crate::settings as menu;
    // Virtual keys: the arrows, Enter, Escape, Tab, Page Up, Page Down,
    // and Q / E, the tab keys the new look's footer and tab bar draw.
    const KEYS: [(u8, u32); 11] = [
        (0x26, menu::UP),
        (0x28, menu::DOWN),
        (0x25, menu::LEFT),
        (0x27, menu::RIGHT),
        (0x0D, menu::CONFIRM),
        (0x1B, menu::BACK),
        (0x09, menu::NEXT_PAGE),
        (0x21, menu::PREV_PAGE),
        (0x22, menu::NEXT_PAGE),
        (0x51, menu::PREV_PAGE),
        (0x45, menu::NEXT_PAGE),
    ];
    const BUTTONS: [(u32, u32); 8] = [
        (UP, menu::UP),
        (DOWN, menu::DOWN),
        (LEFT, menu::LEFT),
        (RIGHT, menu::RIGHT),
        (A, menu::CONFIRM),
        (B, menu::BACK),
        (LEFT_SHOULDER, menu::PREV_PAGE),
        (RIGHT_SHOULDER, menu::NEXT_PAGE),
    ];
    // A first-person key named Q or E (`LARP_FIRST_PERSON_KEY`) keeps that
    // key to itself.
    let first_person = first_person_key();
    let mut held = KEYS
        .iter()
        .filter(|(vk, _)| !(matches!(vk, 0x51 | 0x45) && first_person == Some(*vk)))
        .filter(|(vk, _)| keys.iter().any(|k| k.virtual_key == *vk))
        .fold(0, |all, (_, action)| all | action);
    held |= BUTTONS.iter().filter(|(bit, _)| pad.buttons & bit != 0).fold(0, |all, (_, action)| all | action);
    if pad_toggle || ( !keys.is_empty() && menu_shortcut().is_some_and(|vk| keys.iter().any(|k| k.virtual_key==vk))) {
        held |= menu::TOGGLE;
    }
    if menu::menu_keys()
        && ((first_person != Some(0x08) && keys.len() == 1 && keys[0].virtual_key == 0x08)
            || (keys.is_empty() && pad.buttons == X))
    {
        held |= menu::RESET_ROW;
    }
    // The first-person key (`LARP_FIRST_PERSON_KEY`, F8): a new press
    // switches the view, menu open or not.
    if first_person.is_some_and(|vk| keys.iter().any(|k| k.virtual_key == vk)) {
        held |= menu::FIRST_PERSON;
    }
    // The left stick as a d-pad.
    for (on, action) in [(pad.left_y > 0.5, menu::UP), (pad.left_y < -0.5, menu::DOWN), (pad.left_x < -0.5, menu::LEFT), (pad.left_x > 0.5, menu::RIGHT)] {
        if on {
            held |= action;
        }
    }
    let raw_vks: Vec<u8> = keys.iter().map(|k| k.virtual_key).collect();
    let taken = menu::input(held, pad.buttons, &raw_vks);
    mnk::MENU_OPEN.store(taken, Ordering::Relaxed);
    let holding = larp_gpu::pipeline::holding_input();
    larp_gpu::framewarp::set_menu_locked(taken || holding);
    if !taken && !holding && larp_gpu::framewarp::active() {
        larp_gpu::framewarp::set_vehicle(!matches!(crate::vehicle::seat(), crate::vehicle::Seat::None));
        larp_gpu::framewarp::record_stick(pad.right_x, pad.right_y);
    }
    if taken || holding { (PadState::default(), Vec::new()) } else { (pad, keys) }
}

/// While the layer makes the title's pipelines the title gets a pad at
/// rest and no keys (`larp_gpu::pipeline::holding_input`): it stands at
/// its menu, and its world starts with a press made after the last
/// pipeline. The layer's own menu and keys are served before this.
fn held_at_menu((pad, keys): (PadState, Vec<KeyState>)) -> (PadState, Vec<KeyState>) {
    if larp_gpu::pipeline::holding_input() { (PadState::default(), Vec::new()) } else { (pad, keys) }
}

#[repr(C)]
struct Table<const N: usize>([*const (); N]);
// SAFETY: function addresses only.
unsafe impl<const N: usize> Sync for Table<N> {}

/// The input object; one per hub.
#[repr(C)]
pub struct Object {
    vtable: &'static Table<22>,
    hub: *const Hub,
}

#[repr(C)]
pub struct Device {
    vtable: &'static Table<21>,
    hub: *const Hub,
    index: usize,
    info: DeviceInfo,
}

/// What a device says about itself. The title reads `id` (+0x20); the rest
/// follows the public layout and is zero where we have nothing to say.
#[repr(C)]
#[derive(Default)]
#[allow(dead_code)] // read by title code
struct DeviceInfo {
    size: u32,
    vendor: u16,
    product: u16,
    revision: u16,
    interface: u8,
    collection: u8,
    usage: [u16; 2],
    versions: [u16; 8],
    id: [u8; 32],
    root_id: [u8; 32],
    family: i32,
    capabilities: u32,
    supported_input: u32,
    rumble_motors: u32,
    /// Counts and optional detail pointers.
    rest: [u64; 26],
}

const _: () = assert!(std::mem::offset_of!(DeviceInfo, id) == 0x20);

fn kind(index: usize) -> u32 {
    if index == KEYBOARD {
        KEYBOARD_KIND
    } else {
        GAMEPAD_KIND
    }
}

impl Device {
    fn new(index: usize) -> Device {
        let mut id = [0; 32];
        id[..4].copy_from_slice(b"larp");
        id[31] = index as u8 + 1;
        let info = DeviceInfo {
            size: size_of::<DeviceInfo>() as u32,
            id,
            root_id: id,
            supported_input: kind(index),
            // Low and high frequency.
            rumble_motors: if index == PAD {
                if playstation::enabled() { 0xF } else { 0x3 }
            } else {
                0
            },
            ..Default::default()
        };
        Device {
            vtable: &DEVICE,
            hub: std::ptr::null(),
            index,
            info,
        }
    }

    fn hub(&self) -> &'static Hub {
        // SAFETY: set by `Hub::new`; hubs are never freed.
        unsafe { &*self.hub }
    }
}

#[derive(PartialEq)]
enum Value {
    Pad(PadState),
    Keys(Vec<KeyState>),
}

#[repr(C)]
pub struct Reading {
    vtable: &'static Table<25>,
    refs: AtomicU32,
    device: *const Device,
    sequence: u64,
    timestamp: u64,
    value: Value,
}

impl Reading {
    fn kind(&self) -> u32 {
        match self.value {
            Value::Pad(_) => GAMEPAD_KIND,
            Value::Keys(_) => KEYBOARD_KIND,
        }
    }
}

/// A counted reference to a reading.
struct Ref(NonNull<Reading>);

impl Ref {
    fn new(reading: Reading) -> Ref {
        Ref(NonNull::from(Box::leak(Box::new(reading))))
    }

    /// Another reference, for the title.
    fn share(&self) -> *const Reading {
        reading_add_ref(self.0.as_ptr());
        self.0.as_ptr()
    }
}

impl Deref for Ref {
    type Target = Reading;
    fn deref(&self) -> &Reading {
        // SAFETY: we hold a reference, so it is alive.
        unsafe { self.0.as_ref() }
    }
}

impl Drop for Ref {
    fn drop(&mut self) {
        reading_release(self.0.as_ptr());
    }
}

type DeviceCallback = extern "system" fn(u64, *mut c_void, *const Device, u64, u32, u32);

#[derive(Clone, Copy)]
struct Registration {
    token: u64,
    /// One device's address, or 0 for any.
    device: usize,
    kind: u32,
    status: u32,
    context: usize,
    callback: DeviceCallback,
}

impl Registration {
    fn matches(&self, devices: &[Device; DEVICES], index: usize) -> bool {
        kind(index) & self.kind != 0
            && (self.device == 0 || self.device == &devices[index] as *const Device as usize)
    }

    fn event(&self, device: usize, timestamp: u64, current: u32, previous: u32) -> Event {
        Event {
            registration: *self,
            device,
            timestamp,
            current,
            previous,
        }
    }
}

struct Event {
    registration: Registration,
    device: usize,
    timestamp: u64,
    current: u32,
    previous: u32,
}

#[derive(Default)]
struct Slot {
    connected: bool,
    sequence: u64,
    history: VecDeque<Ref>,
}

struct State {
    pad_history: usize,
    drop_pause: drop_pause::DropPause,
    slots: [Slot; DEVICES],
    callbacks: Vec<Registration>,
    /// Asynchronous enumerations, delivered by the next poll.
    pending: Vec<Event>,
    /// Device callbacks running now: token and thread.
    running: Vec<(u64, ThreadId)>,
}

pub struct Hub {
    object: Object,
    devices: [Device; DEVICES],
    /// Apart from the state: XInput can be slow, and the title reads
    /// readings every frame.
    source: Mutex<Box<dyn Source>>,
    /// Sets motor speeds on the host; taken by the rumble thread alone.
    rumbler: Mutex<Rumbler>,
    /// The motor levels the title asked for last and the rumble thread has
    /// not set yet: [`RUMBLE_SET`], the low motor's level << 16, the high's.
    rumble: AtomicU64,
    /// The motor levels set last, and whether the motors are held still
    /// (`pad_rumble` off): taken by the rumble thread alone.
    rumble_state: Mutex<(u64, bool)>,
    state: Mutex<State>,
    /// A device callback returned.
    returned: Condvar,
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// SAFETY: the back pointers are set before the hub is shared and never
// change; what changes sits behind the mutex or is atomic.
unsafe impl Send for Hub {}
// SAFETY: as above.
unsafe impl Sync for Hub {}

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Microseconds, the clock of every timestamp we hand out.
fn now() -> u64 {
    START.elapsed().as_micros() as u64
}

impl Hub {
    fn new(source: Box<dyn Source>) -> &'static Hub {
        let hub = Box::into_raw(Box::new(Hub {
            object: Object {
                vtable: &INPUT,
                hub: std::ptr::null(),
            },
            devices: std::array::from_fn(Device::new),
            rumbler: Mutex::new(source.rumbler()),
            rumble: AtomicU64::new(0),
            rumble_state: Mutex::new((0, false)),
            source: Mutex::new(source),
            state: Mutex::new(State {
                pad_history: HISTORY,
                drop_pause: Default::default(),
                slots: Default::default(),
                callbacks: Vec::new(),
                pending: Vec::new(),
                running: Vec::new(),
            }),
            returned: Condvar::new(),
        }));
        // SAFETY: just allocated and never freed; nothing else sees it yet.
        unsafe {
            (*hub).object.hub = hub;
            for device in &mut (*hub).devices {
                device.hub = hub;
            }
            &*hub
        }
    }

    /// A hub over the host's input, polled from now on.
    fn start(source: Box<dyn Source>) -> &'static Hub {
        let rate = pad_poll::parse(
            source.live_pad(),
            std::env::var("LARP_PAD_POLL_MS").ok().as_deref(),
        );
        let hub = Hub::new(source);
        if let Some(rate) = rate {
            hub.state().pad_history = rate.history();
        }
        larp_gpu::on_every_report(stats::report);
        larp_gpu::queue::on_present(stats::presented);
        let mut focus = focus::Guard::default();
        let first = hub.poll(&mut focus, false);
        std::thread::spawn(move || {
            larp_tracy::thread_name("gameinput: poll");
            super::placement::title_thread();
            if let Some(rate) = rate {
                pad_poll::run(hub, rate, first, &mut focus);
            }
            loop {
                std::thread::sleep(POLL);
                hub.poll(&mut focus, false);
            }
        });
        std::thread::spawn(move || {
            larp_tracy::thread_name("gameinput: rumble");
            loop {
                std::thread::sleep(POLL);
                hub.rumble();
            }
        });
        hub
    }

    /// Sets on the host the newest motor levels the title asked for since
    /// the last time, on every host pad: they are all the one pad's. With
    /// the motors off (`pad_rumble`, `LARP_RUMBLE=off`) they are stopped
    /// once, and the levels asked for last come back when the motors do.
    fn rumble(&self) {
        let wanted = self.rumble.swap(0, Ordering::Relaxed);
        let mut state = lock(&self.rumble_state);
        let send = focus::motors(&mut state, wanted, rumble_enabled(), focus::background());
        if let Some(levels) = send {
            let mut rumbler = lock(&self.rumbler);
            for slot in 0..PADS {
                rumbler(slot, (levels >> 16) as u16, levels as u16);
            }
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Reads the host once; device callbacks run on the calling thread.
    fn poll(&self, focus: &mut focus::Guard, extra: bool) -> pad_poll::Activity {
        stats::poll_begins();
        let (mut pads, mut keys) = {
            let asked = Instant::now();
            let mut source = lock(&self.source);
            let wait = asked.elapsed();
            let pads: [_; PADS] = std::array::from_fn(|slot| source.pad(slot));
            let typed = Instant::now();
            // An extra poll is possible only between quiet keyboard
            // readings. It must not consume a key, mouse delta or wheel.
            let keys = if extra { Vec::new() } else { source.keys() };
            stats::poll_host(wait, typed.elapsed());
            (pads, keys)
        };
        // The pad's own noise first (LARP_PAD_DEADZONE), then whether it is
        // wanted at all: hidden (LARP_IGNORE_PADS) or asleep while the
        // keyboard and mouse play (LARP_PAD_WAKE).
        for pad in pads.iter_mut().flatten() {
            *pad = apply_deadzone(*pad);
        }
        // Keep actual slot presence for disconnect handling. Filter the
        // readings before hotkeys, merged inputs and the menu see them.
        focus.poll(&mut pads, &mut keys, &self.rumble);
        let settings_key = !extra && focus.shortcuts(&mut keys);
        let present = pads.iter().any(Option::is_some);
        let kbm_active = mnk::enabled() || mouse::controls_mode() != mouse::ControlsMode::Pad;
        let typing = !keys.is_empty() || (!extra && take_kbm_activity());
        let pads = filter_physical_pads(pads, kbm_active, typing);
        // A notice when the controller goes, and L3 + R3 for the performance panel.
        padwatch::poll(present, &merged(&pads));
        stats::host_pads(&pads, now());
        // A pad in use and the window fullscreen: no cursor (LARP_PAD_HIDES_CURSOR).
        for pad in pads.iter().flatten() {
            padcursor::poll(pad);
        }
        #[cfg(feature = "diagnostics")]
        let keys = record_keys(keys);
        // Check the actual controllers before merging them. Two users
        // pressing one button each must not accidentally open settings.
        static PAD_MENU: OnceLock<bool> = OnceLock::new();
        let combo = *PAD_MENU.get_or_init(|| std::env::var("LARP_MENU_PAD").as_deref() == Ok("1"));
        let toggle = settings_key || (combo && keys.is_empty() && pad_menu_chord(&pads));
        let host = pad_tune::face_map(merged(&pads));
        let (pad, keys) = held_at_menu(menu_input(host, photo_keys(perf_key(keys)), toggle));
        let blocked = mnk::MENU_OPEN.load(Ordering::Relaxed) || larp_gpu::pipeline::holding_input();
        let (events, clear) = self
            .state()
            .poll(&self.devices, pad, keys, present, blocked, extra);
        stats::polled();
        self.deliver(events);
        pad_poll::classify(present, clear && !typing && !blocked && focus.allow_extra(), host.pressed())
    }

    /// Runs callbacks, never under our lock: they call back into us. One
    /// unregistered since the event was taken does not run, and
    /// `UnregisterCallback` waits for one that runs.
    fn deliver(&self, events: Vec<Event>) {
        let me = std::thread::current().id();
        for e in events {
            let r = e.registration;
            {
                let mut state = self.state();
                if !state.callbacks.iter().any(|c| c.token == r.token) {
                    continue;
                }
                state.running.push((r.token, me));
            }
            (r.callback)(
                r.token,
                r.context as *mut c_void,
                &self.devices[e.device],
                e.timestamp,
                e.current,
                e.previous,
            );
            let mut state = self.state();
            if let Some(i) = state.running.iter().position(|&x| x == (r.token, me)) {
                state.running.swap_remove(i);
            }
            self.returned.notify_all();
        }
    }

    fn index(&self, device: *const Device) -> Option<usize> {
        self.devices.iter().position(|d| std::ptr::eq(d, device))
    }
}

impl State {
    /// A poll's state for the two devices: `pad` the host's pads joined,
    /// `keys` the keyboard's.
    fn poll(
        &mut self,
        devices: &[Device; DEVICES],
        pad: PadState,
        keys: Vec<KeyState>,
        any_pad: bool,
        blocked: bool,
        extra: bool,
    ) -> (Vec<Event>, bool) {
        let now = now();
        let mut events = std::mem::take(&mut self.pending);
        // The keyboard's and mouse's presses on the pad: from bindings.ini
        // when it is on (`mnk`), with a host pad or without; else the fixed
        // table's keys until a host pad has pressed something (with a pad
        // in the user's hands the keyboard is a keyboard; with
        // `LARP_KBM_RETURN=1`, until a key is held with the pads at rest).
        if !keys.is_empty() && !pad.pressed() {
            kbm_takes_back();
        }
        // A controller-only sample follows a normal one with no held
        // keyboard state. Leave pointer motion and bindings on their usual
        // clock, even if a mouse event just arrived.
        let typed = if extra || focus::background() {
            PadState::default()
        } else {
            match mnk::sample(&keys) {
                Some(pad) => pad,
                None if HOST_PAD_USED.load(Ordering::Relaxed) => PadState::default(),
                None => fallback(&keys),
            }
        };
        let clear = keys.is_empty() && typed == PadState::default();
        // The prompts follow the last device: a key or the keyboard's pad,
        // unless a host pad is pressed in the same poll.
        if !pad.pressed() && (!keys.is_empty() || typed.pressed()) {
            note_input(LastInput::KeyboardMouse);
        }
        // While the pad in use is gone, no stand-in: the title shows its own "controller
        // disconnected" screen (`LARP_PAD_DROP_PAUSE`).
        let held_back = drop_pause::on()
            && self.drop_pause.poll(drop_pause::Seen { any_pad, last: last_input(), blocked });
        let pad_value = (!held_back).then(|| Value::Pad(with_keys(pad, &typed)));
        self.update(devices, PAD, pad_value, now, &mut events);
        if !extra {
            self.update(devices, KEYBOARD, Some(Value::Keys(keys)), now, &mut events);
        }
        (events, clear)
    }

    /// Records a device's state: a reading when it changed, callbacks when
    /// the device came or went.
    fn update(
        &mut self,
        devices: &[Device; DEVICES],
        index: usize,
        value: Option<Value>,
        now: u64,
        events: &mut Vec<Event>,
    ) {
        let slot = &mut self.slots[index];
        let was = slot.connected;
        slot.connected = value.is_some();
        if let Some(value) = value
            && (!was || slot.history.back().is_none_or(|r| r.value != value))
        {
            slot.sequence += 1;
            if matches!(value, Value::Pad(_)) {
                stats::changed(index, slot.sequence, now);
            }
            let limit = if index == PAD {
                self.pad_history
            } else {
                HISTORY
            };
            if slot.history.len() == limit {
                slot.history.pop_front();
            }
            slot.history.push_back(Ref::new(Reading {
                vtable: &READING,
                refs: AtomicU32::new(1),
                device: &devices[index],
                sequence: slot.sequence,
                timestamp: now,
                value,
            }));
        }
        if was != slot.connected {
            tracing::debug!(device = index, connected = !was, "input device: connection changed");
            let (current, previous) = if was {
                (0, STATUS_CONNECTED)
            } else {
                (STATUS_CONNECTED, 0)
            };
            events.extend(
                self.callbacks
                    .iter()
                    .filter(|r| r.matches(devices, index) && r.status & STATUS_CONNECTED != 0)
                    .map(|r| r.event(index, now, current, previous)),
            );
        }
    }
}

/// Optional native Mac pipe, otherwise SDL or XInput. The keyboard
/// remains attached to the application window in all three modes.
fn host() -> Box<dyn Source> {
    if let Some(apple) = apple::start() {
        return apple;
    }
    match sdl::start() {
        Ok(sdl) => sdl,
        Err(why) => {
            tracing::warn!("host pads: from XInput, which sees no DualShock 4 or DualSense: {why}");
            Box::new(host::Host::default())
        }
    }
}

static HUB: LazyLock<&'static Hub> = LazyLock::new(|| Hub::start(script::wrap(host())));

type This = *const Object;
type Out = *mut *const c_void;

/// The DLL's only export (ordinal 1): the input object, static and shared.
pub extern "system" fn GameInputCreate(out: *mut This) -> HRESULT {
    tracing::debug!("GameInputCreate: called");
    larp_gpu::on_window_input(mnk::window_message);
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null; the title passes room for a pointer.
    unsafe { out.write(&HUB.object) };
    S_OK
}

fn hub(this: This) -> &'static Hub {
    // SAFETY: `this` is a hub's object; hubs are never freed.
    unsafe { &*(*this).hub }
}

/// Clears a COM out pointer and returns `hr`.
fn fail(out: Out, hr: HRESULT) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null; the title passes room for a pointer.
        unsafe { out.write(std::ptr::null()) };
    }
    hr
}

/// Gives the title a reference to `reading`, or fails as with none.
fn hand(out: Out, reading: Option<&Ref>) -> HRESULT {
    match reading {
        _ if out.is_null() => E_INVALIDARG,
        Some(reading) => {
            // SAFETY: checked non-null; the title passes room for a pointer.
            unsafe { out.write(reading.share().cast()) };
            S_OK
        }
        None => fail(out, READING_NOT_FOUND),
    }
}

extern "system" fn no_interface(_: *const c_void, _iid: *const c_void, out: Out) -> HRESULT {
    tracing::warn!("input: QueryInterface not implemented");
    fail(out, E_NOINTERFACE)
}
/// The input object and devices live as long as the process.
extern "system" fn add_ref(_: *const c_void) -> u32 {
    1
}

extern "system" fn timestamp(_: This) -> u64 {
    stats::timestamp();
    now()
}

extern "system" fn current_reading(
    this: This,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    stats::call(stats::Call::Current, hub.index(device));
    let state = hub.state();
    let newest = |i: usize| {
        state.slots[i]
            .history
            .back()
            .filter(|r| r.kind() & kind != 0)
    };
    let found = if device.is_null() {
        (0..DEVICES)
            .filter(|&i| state.slots[i].connected)
            .filter_map(newest)
            .max_by_key(|r| r.timestamp)
    } else {
        match hub.index(device) {
            None => return fail(out, E_INVALIDARG),
            Some(i) if !state.slots[i].connected => return fail(out, DEVICE_DISCONNECTED),
            Some(i) => newest(i),
        }
    };
    tracing::trace!(
        kind = format_args!("{kind:#x}"),
        device = ?hub.index(device),
        sequence = found.map(|r| r.sequence),
        "input: current reading"
    );
    counted(&state, hub.index(device), found, true);
    hand(out, found)
}

/// Counts what a reading call on `device` answers (`stats`).
fn counted(state: &State, device: Option<usize>, found: Option<&Ref>, current: bool) {
    match found {
        Some(r) if matches!(r.value, Value::Pad(_)) => {
            // SAFETY: our readings name one of the hub's devices.
            let index = unsafe { (*r.device).index };
            let newest = state.slots[index].sequence;
            stats::pad_reading(index, r.sequence, r.timestamp, newest, current);
        }
        Some(_) => {}
        None => stats::failed(device, false),
    }
}

/// The reading after (`forward`) or before `reference` on its device.
fn relative(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
    forward: bool,
) -> HRESULT {
    if reference.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let hub = hub(this);
    // SAFETY: a reading we handed out and the title still holds.
    let reference = unsafe { &*reference };
    let call = if forward {
        stats::Call::Next
    } else {
        stats::Call::Previous
    };
    stats::call(call, hub.index(reference.device));
    // shortcut: with no device given only the reference's device is walked,
    // not every device's readings in time order; the title walks
    // only keyboard readings (one device) and the current pad's previous one.
    let Some(index) = hub.index(reference.device) else {
        return fail(out, E_INVALIDARG);
    };
    if !device.is_null() && !std::ptr::eq(device, reference.device) {
        return fail(out, E_INVALIDARG);
    }
    let state = hub.state();
    let history = &state.slots[index].history;
    if history
        .front()
        .is_none_or(|oldest| reference.sequence < oldest.sequence)
    {
        stats::failed(Some(index), true);
        return fail(out, REFERENCE_TOO_OLD);
    }
    let wanted = |r: &&Ref| r.kind() & kind != 0;
    let found = if forward {
        history
            .iter()
            .filter(|r| r.sequence > reference.sequence)
            .find(wanted)
    } else {
        history
            .iter()
            .rev()
            .filter(|r| r.sequence < reference.sequence)
            .find(wanted)
    };
    counted(&state, Some(index), found, false);
    hand(out, found)
}
extern "system" fn next_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, true)
}
extern "system" fn previous_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, false)
}
/// The device's reading at `time`, among those still kept.
extern "system" fn temporal_reading(
    this: This,
    time: u64,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    stats::call(stats::Call::Temporal, hub.index(device));
    let Some(index) = hub.index(device) else {
        return fail(out, E_INVALIDARG);
    };
    let state = hub.state();
    let history = &state.slots[index].history;
    let found = history.iter().rev().find(|r| r.timestamp <= time);
    counted(&state, Some(index), found, false);
    hand(out, found)
}

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

fn token(out: *mut u64) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)) };
    }
    S_OK
}

// shortcut: reading callbacks never run; the title registers none
// (it polls).
extern "system" fn register_reading(
    _: This,
    _device: *const c_void,
    _kind: u32,
    _threshold: f32,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    tracing::warn!("input: reading callbacks are never called");
    token(out)
}

/// Device callbacks run on our poll thread when a device comes or goes.
/// Enumeration reports the devices already there: blocking on the caller's
/// thread before we return (the title registers holding a lock its callback
/// takes again), asynchronous on the next poll.
extern "system" fn register_device(
    this: This,
    device: *const Device,
    kind: u32,
    status: u32,
    enumeration: u32,
    context: *mut c_void,
    callback: Option<DeviceCallback>,
    out: *mut u64,
) -> HRESULT {
    let Some(callback) = callback else {
        return E_INVALIDARG;
    };
    let hub = hub(this);
    let registration = Registration {
        token: NEXT_TOKEN.fetch_add(1, Ordering::Relaxed),
        device: device as usize,
        kind,
        status,
        context: context as usize,
        callback,
    };
    let mut found = Vec::new();
    {
        let mut state = hub.state();
        if enumeration != 0 && status & STATUS_CONNECTED != 0 {
            let now = now();
            found = (0..DEVICES)
                .filter(|&i| state.slots[i].connected && registration.matches(&hub.devices, i))
                .map(|i| registration.event(i, now, STATUS_CONNECTED, 0))
                .collect();
        }
        tracing::debug!(
            kind = format_args!("{kind:#x}"),
            enumeration,
            devices = found.len(),
            "input: device callback registered"
        );
        state.callbacks.push(registration);
        if enumeration == ASYNC_ENUMERATION {
            state.pending.append(&mut found);
        }
    }
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(registration.token) };
    }
    hub.deliver(found);
    S_OK
}
/// Guide button and keyboard layout callbacks: neither ever changes here.
extern "system" fn register_other(
    _: This,
    _device: *const c_void,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    token(out)
}

fn forget(this: This, token: u64) {
    let mut state = hub(this).state();
    state.callbacks.retain(|r| r.token != token);
    state.pending.retain(|e| e.registration.token != token);
}
extern "system" fn stop_callback(this: This, token: u64) {
    forget(this, token);
}
/// Stops the callback, then waits up to `timeout` µs for a call of it that
/// is running; false on time-out, or from inside that callback (it cannot
/// wait for itself), as documented. Either way it is never called again.
extern "system" fn unregister_callback(this: This, token: u64, timeout: u64) -> bool {
    forget(this, token);
    let hub = hub(this);
    let me = std::thread::current().id();
    let deadline = Instant::now().checked_add(Duration::from_micros(timeout));
    let mut state = hub.state();
    loop {
        let running = state.running.iter().filter(|r| r.0 == token);
        if running.clone().any(|r| r.1 == me) {
            return false;
        }
        if running.count() == 0 {
            return true;
        }
        state = match deadline {
            None => hub.returned.wait(state).unwrap_or_else(PoisonError::into_inner),
            Some(deadline) => {
                let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                    return false;
                };
                let waited = hub.returned.wait_timeout(state, left);
                waited.unwrap_or_else(PoisonError::into_inner).0
            }
        };
    }
}

/// Dispatcher and aggregate device: no title of ours asks for them.
extern "system" fn create_dispatcher(_: This, out: Out) -> HRESULT {
    tracing::warn!("input: dispatcher not implemented");
    fail(out, E_NOTIMPL)
}
extern "system" fn create_aggregate(_: This, _kind: u32, out: Out) -> HRESULT {
    tracing::warn!("input: aggregate device not implemented");
    fail(out, E_NOTIMPL)
}
extern "system" fn find_by_id(this: This, id: *const [u8; 32], out: Out) -> HRESULT {
    if id.is_null() || out.is_null() {
        return fail(out, E_INVALIDARG);
    }
    // SAFETY: checked non-null; the title passes a device id.
    let id = unsafe { &*id };
    match hub(this).devices.iter().find(|d| d.info.id == *id) {
        Some(device) => {
            // SAFETY: checked non-null.
            unsafe { out.write((device as *const Device).cast()) };
            S_OK
        }
        None => fail(out, DEVICE_NOT_FOUND),
    }
}
/// Lookup by object, platform handle or platform string: our devices have
/// none of these.
extern "system" fn find_device(_: This, _value: *const c_void, out: Out) -> HRESULT {
    fail(out, DEVICE_NOT_FOUND)
}
extern "system" fn enable_oem_device(
    _: This,
    _vendor: u16,
    _product: u16,
    _interface: u8,
    _collection: u8,
) -> HRESULT {
    S_OK
}
extern "system" fn set_focus_policy(_: This, _policy: u32) {}

static INPUT: Table<22> = Table([
    no_interface as *const (),        // 0x00
    add_ref as *const (),             // 0x08 AddRef
    add_ref as *const (),             // 0x10 Release
    timestamp as *const (),           // 0x18
    current_reading as *const (),     // 0x20
    next_reading as *const (),        // 0x28
    previous_reading as *const (),    // 0x30
    temporal_reading as *const (),    // 0x38
    register_reading as *const (),    // 0x40
    register_device as *const (),     // 0x48
    register_other as *const (),      // 0x50 guide button
    register_other as *const (),      // 0x58 keyboard layout
    stop_callback as *const (),       // 0x60
    unregister_callback as *const (), // 0x68
    create_dispatcher as *const (),   // 0x70
    create_aggregate as *const (),    // 0x78
    find_by_id as *const (),          // 0x80
    find_device as *const (),         // 0x88 by object
    find_device as *const (),         // 0x90 by platform handle
    find_device as *const (),         // 0x98 by platform string
    enable_oem_device as *const (),   // 0xa0
    set_focus_policy as *const (),    // 0xa8
]);

extern "system" fn device_info(this: *const Device) -> *const DeviceInfo {
    // SAFETY: one of our devices.
    unsafe { &(*this).info }
}
extern "system" fn device_status(this: *const Device) -> u32 {
    // SAFETY: one of our devices.
    let device = unsafe { &*this };
    if device.hub().state().slots[device.index].connected {
        STATUS_CONNECTED
    } else {
        0
    }
}
// shortcut: trigger motors are dropped. XInput has none; SDL drives them
// (`SDL_RumbleGamepadTriggers`) on pads that have them, and is not asked to.
// The title sends trigger levels in slot 0x50.
extern "system" fn set_rumble(this: *const Device, params: *const [f32; 4]) {
    // SAFETY: one of our devices.
    let device = unsafe { &*this };
    if device.index != PAD || focus::background() {
        return;
    }
    let [low, high, left_trigger, right_trigger] = if params.is_null() {
        [0.0; 4]
    } else {
        // SAFETY: checked non-null; four motor levels.
        unsafe { *params }
    };
    if playstation::enabled() {
        playstation::set_levels(left_trigger, right_trigger);
    }
    let strength = pad_tune::vibration();
    let speed = |level| pad_tune::motor(level, strength);
    // The call returns at once, as the API's does: the levels are left for
    // the rumble thread, which sets the newest on the host. The title calls
    // this from its input update; the host's call can block, and under the
    // source's lock it held up the readings as well.
    let asked = Instant::now();
    let wanted = RUMBLE_SET | u64::from(speed(low)) << 16 | u64::from(speed(high));
    device.hub().rumble.store(wanted, Ordering::Relaxed);
    stats::rumble(asked.elapsed());
}

const RUMBLE_SET: u64 = 1 << 32;
extern "system" fn unsupported<const SLOT: usize>(_: *const c_void) -> HRESULT {
    tracing::warn!(
        slot = format_args!("{SLOT:#x}"),
        "input device: method not implemented"
    );
    E_NOTIMPL
}

static DEVICE: Table<21> = Table([
    no_interface as *const (),        // 0x00
    add_ref as *const (),             // 0x08 AddRef
    add_ref as *const (),             // 0x10 Release
    device_info as *const (),         // 0x18
    device_status as *const (),       // 0x20
    unsupported::<0x28> as *const (), // battery
    unsupported::<0x30> as *const (), // force feedback
    unsupported::<0x38> as *const (), //
    unsupported::<0x40> as *const (), //
    unsupported::<0x48> as *const (), // haptics
    set_rumble as *const (),          // 0x50
    unsupported::<0x58> as *const (), // input synchronization
    unsupported::<0x60> as *const (), //
    unsupported::<0x68> as *const (), // power off
    unsupported::<0x70> as *const (), // raw device access
    unsupported::<0x78> as *const (), //
    unsupported::<0x80> as *const (), //
    unsupported::<0x88> as *const (), //
    unsupported::<0x90> as *const (), //
    unsupported::<0x98> as *const (), //
    unsupported::<0xa0> as *const (), //
]);

fn reading<'a>(this: *const Reading) -> &'a Reading {
    // SAFETY: a reading we handed out and the title still holds.
    unsafe { &*this }
}
extern "system" fn reading_add_ref(this: *const Reading) -> u32 {
    reading(this).refs.fetch_add(1, Ordering::Relaxed) + 1
}
extern "system" fn reading_release(this: *const Reading) -> u32 {
    let left = reading(this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        // SAFETY: the last reference is gone; `Ref::new` boxed it.
        drop(unsafe { Box::from_raw(this.cast_mut()) });
    }
    left
}
extern "system" fn input_kind(this: *const Reading) -> u32 {
    reading(this).kind()
}
extern "system" fn sequence_number(this: *const Reading, kind: u32) -> u64 {
    let reading = reading(this);
    if reading.kind() & kind != 0 {
        reading.sequence
    } else {
        0
    }
}
extern "system" fn reading_timestamp(this: *const Reading) -> u64 {
    reading(this).timestamp
}
extern "system" fn reading_device(this: *const Reading, out: *mut *const Device) {
    if !out.is_null() {
        // SAFETY: checked non-null; devices need no reference.
        unsafe { out.write(reading(this).device) };
    }
}
extern "system" fn key_count(this: *const Reading) -> u32 {
    match &reading(this).value {
        Value::Keys(keys) => keys.len() as u32,
        Value::Pad(_) => 0,
    }
}
extern "system" fn key_state(this: *const Reading, count: u32, out: *mut KeyState) -> u32 {
    let Value::Keys(keys) = &reading(this).value else {
        return 0;
    };
    if out.is_null() {
        return 0;
    }
    let n = keys.len().min(count as usize);
    // SAFETY: the title passes room for `count` keys.
    unsafe { std::ptr::copy_nonoverlapping(keys.as_ptr(), out, n) };
    n as u32
}
extern "system" fn gamepad_state(this: *const Reading, out: *mut PadState) -> bool {
    match &reading(this).value {
        Value::Pad(state) if !out.is_null() => {
            // SAFETY: checked non-null.
            unsafe { out.write(*state) };
            true
        }
        _ => false,
    }
}
/// Kinds our devices do not have: no count, no state.
extern "system" fn nothing(_: *const c_void) -> usize {
    0
}

static READING: Table<25> = Table([
    no_interface as *const (),      // 0x00
    reading_add_ref as *const (),   // 0x08
    reading_release as *const (),   // 0x10
    input_kind as *const (),        // 0x18
    sequence_number as *const (),   // 0x20
    reading_timestamp as *const (), // 0x28
    reading_device as *const (),    // 0x30
    nothing as *const (),           // 0x38 raw report
    nothing as *const (),           // 0x40 controller axes, buttons, switches
    nothing as *const (),           // 0x48
    nothing as *const (),           // 0x50
    nothing as *const (),           // 0x58
    nothing as *const (),           // 0x60
    nothing as *const (),           // 0x68
    key_count as *const (),         // 0x70
    key_state as *const (),         // 0x78
    nothing as *const (),           // 0x80 mouse
    nothing as *const (),           // 0x88 touch
    nothing as *const (),           // 0x90
    nothing as *const (),           // 0x98 motion
    nothing as *const (),           // 0xa0 arcade stick
    nothing as *const (),           // 0xa8 flight stick
    gamepad_state as *const (),     // 0xb0
    nothing as *const (),           // 0xb8 racing wheel
    nothing as *const (),           // 0xc0 UI navigation
]);

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "gameinput",
        dlls: &["gameinput.dll"],
        // Titles import it by ordinal only.
        exports: vec![HleExport {
            name: "#1",
            address: GameInputCreate as *const () as usize,
        }],
    }
}

/// Host input: XInput pads, the keyboard while our process has focus.
mod host {
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
    };
    use windows_sys::Win32::UI::Input::XboxController::{
        XINPUT_GAMEPAD, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK,
        XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT,
        XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_LEFT_THUMB,
        XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_RIGHT_THUMB, XINPUT_GAMEPAD_START,
        XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE, XINPUT_VIBRATION, XInputGetState,
        XInputSetState,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, WM_ACTIVATE, WM_APPCOMMAND, WM_KEYDOWN,
        WM_KEYUP, WM_SETFOCUS, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    use super::*;

    /// Asking XInput about an empty slot is slow (up to 67 ms),
    /// so a thread of its own does it, this often
    /// ([`empty_slots`]); the poll thread asks only about slots with a pad.
    const EMPTY_SLOT_RECHECK: Duration = Duration::from_secs(1);
    /// Per host slot: a pad was there when it was last asked about.
    static CONNECTED: [std::sync::atomic::AtomicBool; PADS] = [const { std::sync::atomic::AtomicBool::new(false) }; PADS];
    /// A trigger pressed past this counts as down in the edge lines.
    const TRIGGER_DOWN: u8 = 128;

    /// Asks XInput about every slot that had no pad when last asked.
    fn empty_slots() {
        for (slot, connected) in CONNECTED.iter().enumerate() {
            if connected.load(Ordering::Relaxed) {
                continue;
            }
            let mut state = XINPUT_STATE::default();
            let asked = Instant::now();
            // SAFETY: room for the state.
            let found = unsafe { XInputGetState(slot as u32, &mut state) } == 0;
            stats::get_state(asked.elapsed(), false);
            connected.store(found, Ordering::Relaxed);
        }
    }

    const BUTTONS: [(u16, u32); 14] = [
        (XINPUT_GAMEPAD_START, MENU),
        (XINPUT_GAMEPAD_BACK, VIEW),
        (XINPUT_GAMEPAD_A, A),
        (XINPUT_GAMEPAD_B, B),
        (XINPUT_GAMEPAD_X, X),
        (XINPUT_GAMEPAD_Y, Y),
        (XINPUT_GAMEPAD_DPAD_UP, UP),
        (XINPUT_GAMEPAD_DPAD_DOWN, DOWN),
        (XINPUT_GAMEPAD_DPAD_LEFT, LEFT),
        (XINPUT_GAMEPAD_DPAD_RIGHT, RIGHT),
        (XINPUT_GAMEPAD_LEFT_SHOULDER, LEFT_SHOULDER),
        (XINPUT_GAMEPAD_RIGHT_SHOULDER, RIGHT_SHOULDER),
        (XINPUT_GAMEPAD_LEFT_THUMB, LEFT_STICK),
        (XINPUT_GAMEPAD_RIGHT_THUMB, RIGHT_STICK),
    ];

    /// Raw values, no dead zone: titles apply their own.
    pub(super) fn convert(pad: &XINPUT_GAMEPAD) -> PadState {
        let stick = |v: i16| (f32::from(v) / 32767.0).max(-1.0);
        PadState {
            buttons: BUTTONS
                .iter()
                .filter(|(host, _)| pad.wButtons & host != 0)
                .fold(0, |all, (_, bit)| all | bit),
            left_trigger: f32::from(pad.bLeftTrigger) / 255.0,
            right_trigger: f32::from(pad.bRightTrigger) / 255.0,
            left_x: stick(pad.sThumbLX),
            left_y: stick(pad.sThumbLY),
            right_x: stick(pad.sThumbRX),
            right_y: stick(pad.sThumbRY),
        }
    }

    /// Our button bits as XInput's.
    pub(super) fn xinput_buttons(buttons: u32) -> u16 {
        BUTTONS.iter().filter(|(_, bit)| buttons & bit != 0).fold(0, |all, (host, _)| all | host)
    }

    /// Native PlayStation HID pad IDs currently assigned to each slot.
    static PS_SLOT_IDS: [AtomicU64; PADS] = [const { AtomicU64::new(u64::MAX) }; PADS];

    /// One slot's XInput state, or none (and the slot marked gone) when the
    /// read fails.
    fn xinput_state(slot: usize, packets: &mut Packets) -> Option<XINPUT_STATE> {
        if CONNECTED[slot].load(Ordering::Relaxed) {
            let mut state = XINPUT_STATE::default();
            let asked = Instant::now();
            // SAFETY: room for the state.
            let failed = unsafe { XInputGetState(slot as u32, &mut state) } != 0;
            stats::get_state(asked.elapsed(), !failed);
            if !failed {
                return Some(state);
            }
            CONNECTED[slot].store(false, Ordering::Relaxed);
            packets.gone(slot);
        }
        None
    }

    #[derive(Default)]
    pub(super) struct Host {
        xinput: [Option<XINPUT_STATE>; PADS],
        packets: Packets,
        ps_cache: Vec<(u64, PadState)>,
    }

    impl Source for Host {
        fn live_pad(&self) -> bool {
            true
        }

        fn pad(&mut self, slot: usize) -> Option<PadState> {
            // The slots are asked about once here, so that the first poll
            // sees the pads there are, then by a thread of their own.
            static EMPTY: std::sync::Once = std::sync::Once::new();
            EMPTY.call_once(|| {
                empty_slots();
                std::thread::spawn(|| {
                    larp_tracy::thread_name("gameinput: empty slots");
                    loop {
                        std::thread::sleep(EMPTY_SLOT_RECHECK);
                        empty_slots();
                    }
                });
            });
            if slot == 0 {
                self.ps_cache = if super::playstation::mode() == super::playstation::Mode::Off {
                    Vec::new()
                } else {
                    super::playstation::pads()
                };
            }
            let keep = super::playstation::slot_keep();
            if slot == 0 && keep {
                // Every XInput slot first: a takeover releases its HID owner
                // before a vacant slot tries to claim that device this poll.
                self.xinput = super::playstation::read_xinput_slots(
                    |i| xinput_state(i, &mut self.packets),
                    |i| PS_SLOT_IDS[i].store(u64::MAX, Ordering::Relaxed),
                );
            }
            let state = if keep {
                self.xinput[slot]
            } else {
                let state = xinput_state(slot, &mut self.packets);
                if state.is_some() {
                    PS_SLOT_IDS[slot].store(u64::MAX, Ordering::Relaxed);
                }
                state
            };
            if let Some(state) = state {
                let down = u32::from(state.Gamepad.wButtons)
                    | (u32::from(state.Gamepad.bLeftTrigger >= TRIGGER_DOWN) << 16)
                    | (u32::from(state.Gamepad.bRightTrigger >= TRIGGER_DOWN) << 17);
                let pad = convert(&state.Gamepad);
                self.packets.read(slot, state.dwPacketNumber, down, &pad);
                if pad.pressed() {
                    note_input(LastInput::Pad);
                }
                return Some(pad);
            }
            // Fall back to native PlayStation HID pads (DualSense / DualShock 4) in empty slots.
            let hid = if keep {
                super::playstation::hid_for_slot(slot, &self.ps_cache, |i| {
                    PS_SLOT_IDS[i].load(Ordering::Relaxed)
                })
            } else {
                let empty_before = (0..slot)
                    .filter(|&i| !CONNECTED[i].load(Ordering::Relaxed))
                    .count();
                self.ps_cache.get(empty_before).copied()
            };
            if let Some((ps_id, ps_pad)) = hid {
                PS_SLOT_IDS[slot].store(ps_id, Ordering::Relaxed);
                if ps_pad.pressed() {
                    note_input(LastInput::PlayStationPad);
                }
                return Some(ps_pad);
            }
            PS_SLOT_IDS[slot].store(u64::MAX, Ordering::Relaxed);
            None
        }

        fn keys(&mut self) -> Vec<KeyState> {
            keys()
        }

        fn rumbler(&self) -> Rumbler {
            Box::new(|slot, low, high| {
                let ps_id = PS_SLOT_IDS[slot].load(Ordering::Relaxed);
                if ps_id != u64::MAX {
                    super::playstation::rumble(ps_id, low, high);
                    return;
                }
                // Every slot is asked to rumble; XInput is slow on an empty one.
                if !CONNECTED[slot].load(Ordering::Relaxed) {
                    return;
                }
                let speeds = XINPUT_VIBRATION {
                    wLeftMotorSpeed: low,
                    wRightMotorSpeed: high,
                };
                let asked = Instant::now();
                // SAFETY: a valid vibration; an empty slot just fails.
                unsafe { XInputSetState(slot as u32, &speeds) };
                stats::set_state(asked.elapsed());
            })
        }
    }

    /// Stops the motors of every connected XInput pad on exit (larpcity
    /// bb3ce1d): a pad's last effect would otherwise spin until it sleeps.
    pub(super) fn stop_xinput_rumble() {
        let speeds = XINPUT_VIBRATION { wLeftMotorSpeed: 0, wRightMotorSpeed: 0 };
        for (slot, connected) in CONNECTED.iter().enumerate() {
            if connected.load(Ordering::Relaxed) {
                // SAFETY: a valid vibration; an empty slot just fails.
                unsafe { XInputSetState(slot as u32, &speeds) };
            }
        }
    }

    /// Whether idle key polling is gated on the last-input tick
    /// (LARP_IDLE_KEY_POLL, VODKA PR #2871; default on, 0/off restores
    /// the every-poll full-range scan exactly). Read once.
    fn idle_key_poll() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| larp_core::switch_on("LARP_IDLE_KEY_POLL"))
    }

    /// Defined and OEM Win32 virtual-key codes in 0x08..=0xFE, excluding
    /// generic modifier keys 0x10..=0x12 (left/right modifiers 0xA0..=0xA5
    /// are queried instead) and reserved/unassigned slots. Only the gated
    /// path scans this list; the switch-off path keeps the old full range.
    const VALID_VKS: &[u8] = &[
        0x08, 0x09, 0x0C, 0x0D, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D,
        0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x2B, 0x2C,
        0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x41, 0x42,
        0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51,
        0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x5B, 0x5C, 0x5D, 0x5F, 0x60, 0x61,
        0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x6B, 0x6C, 0x6D, 0x6E, 0x6F, 0x70,
        0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x7B, 0x7C, 0x7D, 0x7E, 0x7F,
        0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x90, 0x91, 0x92, 0x93, 0x94, 0x95, 0x96,
        0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xAB, 0xAC, 0xAD, 0xAE,
        0xAF, 0xB0, 0xB1, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF,
        0xC0, 0xC1, 0xC2, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7,
        0xE9, 0xEA, 0xEB, 0xEC, 0xED, 0xEE, 0xEF, 0xF0, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7,
        0xF8, 0xF9, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE,
    ];

    /// Minimum elapsed GetTickCount time past LASTINPUTINFO dwTime before
    /// idle-skip activates (32 ms is over two 15.6 ms system timer ticks),
    /// closing the same-tick window where a key press shares dwTime with a
    /// preceding mouse/keyboard event.
    const INPUT_TICK_SETTLE_MS: u32 = 32;

    /// Safety rescan cadence while completely idle (125 polls, about 1 s
    /// at an 8 ms poll), in case a virtual input driver bypasses both
    /// GetLastInputInfo and the window message hook.
    const SAFETY_RESCAN_POLLS: u32 = 125;

    static KEY_EVENT_EPOCH: AtomicU64 = AtomicU64::new(0);

    /// Secondary wakeup hook from mnk::window_message (for synthetic
    /// PostMessage key events that bypass the kernel raw input thread);
    /// the primary zero-latency wakeup is GetLastInputInfo, so short taps
    /// are never delayed by the frame-rate message pump.
    pub(super) fn note_window_message(message: u32) {
        if matches!(
            message,
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP | WM_APPCOMMAND | WM_SETFOCUS
                | WM_ACTIVATE
        ) {
            KEY_EVENT_EPOCH.fetch_add(1, Ordering::Release);
        }
    }

    #[derive(Default)]
    struct KeyPollTracker {
        was_focused: bool,
        last_fg_hwnd: usize,
        had_held: bool,
        last_input_tick: u32,
        tick_settled: bool,
        last_epoch: u64,
        idle_polls: u32,
    }

    impl KeyPollTracker {
        fn on_unfocused(&mut self) {
            self.was_focused = false;
            self.last_fg_hwnd = 0;
            self.had_held = false;
            self.tick_settled = false;
            self.idle_polls = 0;
        }

        fn should_scan(
            &mut self,
            fg_hwnd: usize,
            input_tick: Option<u32>,
            now_tick: u32,
            epoch: u64,
        ) -> bool {
            let input_idle = input_tick.is_some_and(|tick| {
                self.tick_settled
                    && tick == self.last_input_tick
                    && now_tick.wrapping_sub(tick) >= INPUT_TICK_SETTLE_MS
            });
            let need = !self.was_focused
                || fg_hwnd != self.last_fg_hwnd
                || self.had_held
                || epoch != self.last_epoch
                || !input_idle
                || self.idle_polls >= SAFETY_RESCAN_POLLS;
            if !need {
                self.idle_polls = self.idle_polls.saturating_add(1);
            }
            need
        }

        fn record_scan(
            &mut self,
            fg_hwnd: usize,
            input_tick: Option<u32>,
            now_tick: u32,
            epoch: u64,
            any_held: bool,
            raced: bool,
        ) {
            self.was_focused = true;
            self.last_fg_hwnd = fg_hwnd;
            self.had_held = any_held;
            self.last_epoch = epoch;
            self.idle_polls = 0;
            if raced {
                self.tick_settled = false;
            } else if let Some(tick) = input_tick {
                self.last_input_tick = tick;
                self.tick_settled = now_tick.wrapping_sub(tick) >= INPUT_TICK_SETTLE_MS;
            } else {
                self.tick_settled = false;
            }
        }
    }

    thread_local! {
        static KEY_POLL: std::cell::RefCell<KeyPollTracker> =
            std::cell::RefCell::new(KeyPollTracker::default());
    }

    /// Tick timestamp of the last hardware or injected keyboard/mouse
    /// event from the kernel raw input thread (unaffected by gamepad HID
    /// or title message pump stalls).
    fn last_input_tick() -> Option<u32> {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: cbSize matches LASTINPUTINFO.
        (unsafe { GetLastInputInfo(&mut info) } != 0).then_some(info.dwTime)
    }

    fn key_states(held: impl Iterator<Item = u8>) -> Vec<KeyState> {
        held.map(|vk| KeyState {
            // SAFETY: plain query.
            scan_code: unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC_EX) },
            virtual_key: vk,
            // shortcut: no characters (code point 0);
            // the title reads scan codes and virtual keys only.
            ..Default::default()
        })
        .collect()
    }

    /// Keys held down while our process has focus, none without it.
    pub(super) fn keys() -> Vec<KeyState> {
        if !idle_key_poll() {
            // The old path, exactly: every poll scans the full range
            // while our process has focus.
            if !focused() {
                return Vec::new();
            }
            // Left/right modifier keys only, as devices report them; no
            // mouse buttons (below 0x08).
            let held = (0x08..=0xFE_u8)
                .filter(|vk| !(0x10..=0x12).contains(vk))
                // SAFETY: plain queries.
                .filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0);
            return key_states(held);
        }
        let Some(fg_hwnd) = focused_hwnd() else {
            KEY_POLL.with(|cell| cell.borrow_mut().on_unfocused());
            return Vec::new();
        };
        let input_tick = last_input_tick();
        // SAFETY: plain tick-count query.
        let now_tick = unsafe { GetTickCount() };
        let epoch = KEY_EVENT_EPOCH.load(Ordering::Acquire);
        let need_scan = KEY_POLL.with(|cell| {
            cell.borrow_mut().should_scan(fg_hwnd, input_tick, now_tick, epoch)
        });
        if !need_scan {
            return Vec::new();
        }
        // Left/right modifier keys only, as devices report them; no
        // mouse buttons (below 0x08).
        let held = VALID_VKS
            .iter()
            .copied()
            // SAFETY: plain queries.
            .filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0);
        let states = key_states(held);
        let tick_after = last_input_tick();
        let epoch_after = KEY_EVENT_EPOCH.load(Ordering::Acquire);
        let raced = tick_after != input_tick || epoch_after != epoch;
        KEY_POLL.with(|cell| {
            cell.borrow_mut().record_scan(
                fg_hwnd,
                input_tick,
                now_tick,
                epoch,
                !states.is_empty(),
                raced,
            );
        });
        states
    }

    /// The foreground window is one of ours (the title's or our fallback).
    pub(super) fn focused() -> bool {
        let mut process = 0;
        // SAFETY: plain queries; a null window gives process 0.
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
            process == GetCurrentProcessId()
        }
    }

    /// The foreground window if it belongs to our process (the title's
    /// or our fallback).
    fn focused_hwnd() -> Option<usize> {
        let mut process = 0;
        // SAFETY: plain queries; a null window gives process 0.
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_null() {
                return None;
            }
            GetWindowThreadProcessId(fg, &mut process);
            (process == GetCurrentProcessId()).then_some(fg as usize)
        }
    }

    #[cfg(test)]
    mod key_poll_tests {
        use super::*;

        #[test]
        fn valid_vks_table_is_sorted_unique_and_covers_standard_and_intl_keys() {
            assert!(VALID_VKS.windows(2).all(|w| w[0] < w[1]));
            assert!(VALID_VKS
                .iter()
                .all(|&vk| (0x08..=0xFE).contains(&vk) && !(0x10..=0x12).contains(&vk)));
            for vk in (b'0'..=b'9').chain(b'A'..=b'Z').chain(0x70..=0x87).chain(0xA0..=0xA5) {
                assert!(VALID_VKS.binary_search(&vk).is_ok(), "missing vk {vk:#x}");
            }
            for &vk in &[
                0x08u8, 0x09, 0x0D, 0x1A, 0x1B, 0x20, 0x25, 0x26, 0x27, 0x28, 0x2C, 0x2D, 0x2E, 0x92,
                0xC1, 0xC2, 0xE2, 0xE7,
            ] {
                assert!(VALID_VKS.binary_search(&vk).is_ok(), "missing vk {vk:#x}");
            }
        }

        #[test]
        fn last_input_tick_succeeds_on_windows() {
            assert!(last_input_tick().is_some());
        }

        #[test]
        fn key_poll_tracker_uses_last_input_tick_with_settle_and_wraparound() {
            let mut t = KeyPollTracker::default();
            let hwnd = 0x1234usize;

            // First focused poll always scans; if the input tick is not yet
            // settled (under 32 ms), later polls keep scanning until the
            // settle window passes.
            assert!(t.should_scan(hwnd, Some(1000), 1000, 1));
            t.record_scan(hwnd, Some(1000), 1000, 1, false, false);
            assert!(t.should_scan(hwnd, Some(1000), 1016, 1));
            t.record_scan(hwnd, Some(1000), 1016, 1, false, false);

            // Once 32 ms or more have elapsed with no new input, the
            // settle scan arms idle-skip.
            assert!(t.should_scan(hwnd, Some(1000), 1032, 1));
            t.record_scan(hwnd, Some(1000), 1032, 1, false, false);

            // Idle polls skip until the safety cadence elapses.
            for i in 0..SAFETY_RESCAN_POLLS {
                assert!(!t.should_scan(hwnd, Some(1000), 1040 + i * 8, 1));
            }
            assert!(t.should_scan(hwnd, Some(1000), 2040, 1));
            t.record_scan(hwnd, Some(1000), 2040, 1, false, false);

            // Immediate wakeup on any input tick change, even with no
            // window-message epoch bump (short taps during frame stalls).
            assert!(t.should_scan(hwnd, Some(2048), 2048, 1));
            t.record_scan(hwnd, Some(2048), 2048, 1, true, false);

            // While a key is held, every poll scans so releases are not delayed.
            assert!(t.should_scan(hwnd, Some(2048), 2100, 1));
            t.record_scan(hwnd, Some(2048), 2100, 1, false, false);
            assert!(!t.should_scan(hwnd, Some(2048), 2108, 1));

            // The window-message epoch still wakes if the tick did not change.
            assert!(t.should_scan(hwnd, Some(2048), 2116, 2));
            t.record_scan(hwnd, Some(2048), 2116, 2, false, false);

            // A mid-scan race forces the next poll to rescan.
            assert!(!t.should_scan(hwnd, Some(2048), 2124, 2));
            t.record_scan(hwnd, Some(2048), 2124, 2, false, true);
            assert!(t.should_scan(hwnd, Some(2048), 2132, 2));
            t.record_scan(hwnd, Some(2048), 2132, 2, false, false);

            // Focus loss and regain, or a foreground switch, forces a scan.
            t.on_unfocused();
            assert!(t.should_scan(hwnd, Some(2048), 2140, 2));
            t.record_scan(hwnd, Some(2048), 2140, 2, false, false);
            assert!(t.should_scan(0x9999, Some(2048), 2148, 2));
            t.record_scan(0x9999, Some(2048), 2148, 2, false, false);

            // A GetLastInputInfo failure always falls back to scanning.
            assert!(t.should_scan(0x9999, None, 2156, 2));

            // 32-bit tick wraparound across u32::MAX stays settled.
            let near_max = u32::MAX - 10;
            assert!(t.should_scan(hwnd, Some(near_max), near_max.wrapping_add(40), 2));
            t.record_scan(hwnd, Some(near_max), near_max.wrapping_add(40), 2, false, false);
            assert!(!t.should_scan(hwnd, Some(near_max), near_max.wrapping_add(48), 2));
            assert!(t.should_scan(hwnd, Some(near_max.wrapping_add(50)), near_max.wrapping_add(50), 2));
        }
    }
}

#[cfg(test)]
mod first_person_key_tests {
    use super::{first_person_key_of, first_person_key_with};

    /// F8 by default (F7 is the capture key); `F1`..`F12`, a letter or a
    /// digit; `off`, `none`, `0` and nothing switch nothing.
    #[test]
    fn the_key_is_f8_unless_named() {
        assert_eq!(first_person_key_of(None), Some(0x77));
        assert_eq!(first_person_key_of(Some("F8")), Some(0x77));
        assert_eq!(first_person_key_of(Some(" f12 ")), Some(0x7B));
        assert_eq!(first_person_key_of(Some("v")), Some(b'V'));
        assert_eq!(first_person_key_of(Some("7")), Some(b'7'));
        for off in ["", "0", "off", "OFF", "none"] {
            assert_eq!(first_person_key_of(Some(off)), None, "{off}");
        }
        // Not a key the parser knows: no key, not the default.
        assert_eq!(first_person_key_of(Some("F13")), None);
        assert_eq!(first_person_key_of(Some("Mouse1")), None);
    }

    /// Native mods on (experimental multiplayer): unset moves to F12, a named key stays.
    #[test]
    fn native_mods_move_the_default_off_f8() {
        assert_eq!(first_person_key_with(None, false), Some(0x77));
        assert_eq!(first_person_key_with(None, true), Some(0x7B));
        assert_eq!(first_person_key_with(Some("F8"), true), Some(0x77));
        assert_eq!(first_person_key_with(Some("v"), true), Some(b'V'));
        assert_eq!(first_person_key_with(Some("off"), true), None);
    }
}

#[cfg(test)]
mod photo_key_tests {
    use super::photo_key_of;

    /// F11 by default; a named key; `off`, `none`, `0` and nothing for none.
    #[test]
    fn the_key_is_f11_unless_named() {
        assert_eq!(photo_key_of(None), Some(0x7A));
        assert_eq!(photo_key_of(Some("f12")), Some(0x7B));
        assert_eq!(photo_key_of(Some("p")), Some(b'P'));
        for off in ["", "0", "off", "None"] {
            assert_eq!(photo_key_of(Some(off)), None, "{off}");
        }
        assert_eq!(photo_key_of(Some("PrintScreen")), None);
    }
}

#[cfg(test)]
mod perf_key_tests {
    use super::perf_key_step;

    /// The overlay key edge is physical: a key held across a live key
    /// change does not toggle until released and pressed again, off consumes
    /// nothing, and F10 keeps Page Up / Page Down while it is open.
    #[test]
    fn overlay_key_edges_handle_off_live_changes_and_menu_tabs() {
        // Off: never consumed, no toggle.
        assert_eq!(perf_key_step(0, true, false, false, false), (false, false, false, false));
        // Fresh F9 press, then held: one toggle.
        assert_eq!(perf_key_step(0x78, true, false, false, false), (true, false, true, true));
        assert_eq!(perf_key_step(0x78, true, false, false, true), (true, false, true, false));
        // Key changed to F12 while F12 was already held: primed, no toggle.
        assert_eq!(perf_key_step(0x7b, true, false, true, false), (true, false, true, false));
        assert_eq!(perf_key_step(0x7b, false, false, true, true), (true, false, false, false));
        assert_eq!(perf_key_step(0x7b, true, false, false, false), (true, false, true, true));
        // Page Up / Page Down stay F10's tab keys while the menu is open.
        for vk in [0x21, 0x22] {
            assert_eq!(perf_key_step(vk, true, true, false, false), (false, true, true, false));
            assert_eq!(perf_key_step(vk, true, false, false, false), (true, false, true, true));
        }
        // F9 still toggles while F10 is open.
        assert_eq!(perf_key_step(0x78, true, true, false, false), (true, false, true, true));
    }
}

#[cfg(test)]
mod kbm_return_tests {
    use super::{KBM_RETURN_AFTER_US, kbm_return_due};

    /// Only with the switch on, a pad used, and the pads at rest long enough.
    #[test]
    fn the_keyboard_comes_back_only_after_the_pads_rest() {
        let at = 10_000_000;
        assert!(!kbm_return_due(false, true, at + KBM_RETURN_AFTER_US, at), "off: the latch stays");
        assert!(!kbm_return_due(true, false, at + KBM_RETURN_AFTER_US, at), "no pad used: nothing to give back");
        assert!(!kbm_return_due(true, true, at + KBM_RETURN_AFTER_US - 1, at), "the pad pressed just now");
        assert!(kbm_return_due(true, true, at + KBM_RETURN_AFTER_US, at));
        // A press stamped after the poll's time (another thread) is no rest.
        assert!(!kbm_return_due(true, true, at, at + 5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_controller_samples_leave_keys_alone_and_keep_the_history_window() {
        let devices: [Device; DEVICES] = std::array::from_fn(Device::new);
        for ms in ["2", "4", "8"] {
            let cap = pad_poll::parse(true, Some(ms)).map_or(HISTORY, |r| r.history());
            let mut state = State {
                pad_history: cap,
                drop_pause: Default::default(),
                slots: Default::default(),
                callbacks: Vec::new(),
                pending: Vec::new(),
                running: Vec::new(),
            };
            let mut events = Vec::new();
            state.update(
                &devices,
                KEYBOARD,
                Some(Value::Keys(Vec::new())),
                1,
                &mut events,
            );
            for i in 0..cap + 7 {
                let pad = PadState {
                    buttons: if i % 2 == 0 { X } else { 0 },
                    ..PadState::default()
                };
                let (events, clear) = state.poll(&devices, pad, Vec::new(), true, false, true);
                assert!(events.is_empty() && clear);
            }
            assert_eq!(state.slots[PAD].history.len(), cap);
            assert_eq!(state.slots[PAD].history.front().unwrap().sequence, 8);
            assert_eq!(state.slots[KEYBOARD].sequence, 1);
            assert_eq!(state.slots[KEYBOARD].history.back().unwrap().timestamp, 1);
        }
    }

    #[test]
    fn f10_chord_needs_both_buttons_on_one_pad() {
        let mut pads = [None; PADS];
        let pressed = |buttons| Some(PadState { buttons, ..Default::default() });
        pads[0] = pressed(MENU);
        pads[1] = pressed(VIEW);
        assert!(!pad_menu_chord(&pads));
        pads[1] = pressed(MENU | VIEW | X);
        assert!(!pad_menu_chord(&pads));
        pads[1] = pressed(MENU | VIEW);
        assert!(pad_menu_chord(&pads));
    }

    /// A pad connecting beside the keyboard's stand-in pad leaves the
    /// title's gamepad connected (larpcity 61f7309b tasoby, GPL-3.0-or-later,
    /// adapted as a regression test): this tree merges every host pad and the
    /// stand-in keys into the one PAD device, so a pad connecting is a state
    /// change on a device that stays connected, never a disconnect of the
    /// device the title took as its gamepad. Upstream needed a takeover
    /// device move for its separate fallback device; here the merged device
    /// already has the property, and this pins it.
    #[test]
    fn a_pad_connecting_beside_the_stand_in_leaves_the_titles_gamepad_connected() {
        extern "system" fn ignore(_: u64, _: *mut c_void, _: *const Device, _: u64, _: u32, _: u32) {}
        let devices: [Device; DEVICES] = std::array::from_fn(Device::new);
        let mut s = State {
            pad_history: HISTORY,
            drop_pause: Default::default(),
            slots: Default::default(),
            callbacks: vec![Registration {
                token: 1,
                device: 0,
                kind: GAMEPAD_KIND,
                status: STATUS_CONNECTED,
                context: 0,
                callback: ignore,
            }],
            pending: Vec::new(),
            running: Vec::new(),
        };
        let told = |s: &mut State, any_pad: bool| {
            let (events, _) = s.poll(&devices, PadState::default(), Vec::new(), any_pad, false, false);
            events.iter().map(|e| (e.device, e.current & STATUS_CONNECTED != 0)).collect::<Vec<(usize, bool)>>()
        };
        assert_eq!(told(&mut s, false), [(PAD, true)]);
        // The title is told of no change: no disconnect, no reconnect.
        assert_eq!(told(&mut s, true), []);
        assert_eq!(told(&mut s, true), []);
    }

    /// A resting pad's drift reads as rest with the XInput radii, a stick
    /// and a trigger a player uses stay as they are (thanos 3fdebc2).
    #[test]
    fn deadzone_zeros_resting_drift_but_preserves_intentional_deflection() {
        let drift = PadState {
            left_y: -0.21,
            right_y: -0.15,
            left_trigger: 0.05,
            ..Default::default()
        };
        let deadzoned = |pad: PadState| {
            apply_deadzone_with(pad, DEFAULT_LEFT_DEADZONE, DEFAULT_RIGHT_DEADZONE, DEFAULT_TRIGGER_THRESHOLD)
        };
        assert_eq!(deadzoned(drift), PadState::default());

        let tilted = PadState {
            left_x: 0.65,
            left_y: -0.40,
            right_trigger: 0.80,
            ..Default::default()
        };
        assert_eq!(deadzoned(tilted), tilted);
    }

    /// A pad with a heavy drift stays silent while the keyboard and mouse
    /// play, wakes on a real press, and sleeps again once it is set down
    /// (thanos 3fdebc2).
    #[test]
    fn idle_pad_suppression_silences_heavy_drift_until_deliberate_pad_input() {
        let heavy_drift = PadState {
            left_y: -0.41,
            right_y: -0.15,
            ..Default::default()
        };
        let mut awake = false;

        // Resting 41% stick drift stays muted when the keyboard and mouse
        // start up.
        let out = step_pad_wake([Some(heavy_drift), None, None, None], false, &mut awake);
        assert!(!awake);
        assert_eq!(out[0], Some(PadState::default()));

        // A deliberate button press wakes the pad immediately.
        let with_btn = PadState {
            buttons: A,
            ..heavy_drift
        };
        let out = step_pad_wake([Some(with_btn), None, None, None], true, &mut awake);
        assert!(awake);
        assert_eq!(out[0], Some(with_btn));

        // Setting it down and touching the keyboard or mouse returns it to sleep.
        let out = step_pad_wake([Some(heavy_drift), None, None, None], true, &mut awake);
        assert!(!awake);
        assert_eq!(out[0], Some(PadState::default()));
    }

    /// KEY PRESS STRENGTH scales only what keys and mouse buttons press: a
    /// real pad's trigger is not scaled, and a firmer pad trigger stays firm
    /// beside a lighter scaled key press. At full strength a key press is
    /// digital 1.0 and gives the old result (the key's press or the pad's).
    #[test]
    fn key_strength_scales_keys_but_a_real_pad_trigger_keeps_priority() {
        let p = super::strength::scaled(1.0, 60.0);
        assert!((p - 0.6).abs() < 1e-6);
        let keys = PadState { left_trigger: p, right_trigger: p, ..Default::default() };
        let pad = PadState { left_trigger: 1.0, right_trigger: 0.35, ..Default::default() };
        let out = with_keys(pad, &keys);
        assert_eq!(out.left_trigger, 1.0, "the pad's full left trigger stays full");
        assert!((out.right_trigger - 0.6).abs() < 1e-6, "the key's 60% right trigger presses it");
        // Unpressed keys leave the pad's own triggers alone.
        let out = with_keys(pad, &PadState::default());
        assert_eq!((out.left_trigger, out.right_trigger), (1.0, 0.35));
        // Full strength: digital key press (1.0) is the old key-or-pad value.
        let full = PadState { left_trigger: 1.0, right_trigger: 1.0, ..Default::default() };
        let half = PadState { left_trigger: 0.4, right_trigger: 0.4, ..Default::default() };
        let out = with_keys(half, &full);
        assert_eq!((out.left_trigger, out.right_trigger), (1.0, 1.0));
        let out = with_keys(half, &PadState::default());
        assert_eq!((out.left_trigger, out.right_trigger), (0.4, 0.4));
    }
}
