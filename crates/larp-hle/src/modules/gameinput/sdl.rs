//! Host pads through SDL3's gamepad API: XInput's pads, and those XInput
//! does not see, the DualShock 4 and the playstation over USB and Bluetooth.
//! `SDL3.dll` is loaded at run time from the folder `LARP_SDL_PATH` names,
//! else from beside the executable; without it, or when SDL's gamepads do
//! not start, the pads come from XInput (`super::host`). The keyboard is
//! read as with XInput (`host::keys`).
//!
//! One thread owns SDL. It starts it, then every [`TICK`] updates the pads,
//! opens those that came and closes those that went, writes each slot's
//! state into a snapshot, and applies the motor speeds the title asked for.
//! [`Sdl::pad`] reads the snapshot and never calls SDL. Pads take the lowest
//! free slot in the order SDL lists them (the order they connected); a slot
//! is free again when its pad goes. A pad beyond the slots gets one when
//! one is free.
//!
//! SDL has no packet number: the thread counts the changes of each pad's
//! state it sees, and that count stands in for XInput's in the counters and
//! the edge lines ([`super::Packets`]): it rises by more than one between
//! two polls when the pad changed more than once between them.
//!
//! SDL's video subsystem is not started, so SDL makes no window to show;
//! its joystick code makes message-only windows, which no enumeration of
//! windows lists.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
};

use super::gyro;
use super::playstation::{self, Triggers};
use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PADS, Packets, PadState, RIGHT,
    RIGHT_SHOULDER, RIGHT_STICK, Rumbler, Source, UP, VIEW, X, Y, host, lock,
};

/// The thread's period. XInput is read at each poll (`super::POLL`, 8 ms);
/// a snapshot is at most this much older than SDL's state when a poll
/// reads it.
const TICK: Duration = Duration::from_millis(1);
/// How long the hub's start waits for SDL to start before it gives up on it.
const START_WAIT: Duration = Duration::from_secs(10);
/// SDL runs a rumble for a duration; the title, as XInput, sets a speed
/// that holds until the next. A speed is sent for this long and sent again
/// after [`RUMBLE_RESEND`] (SDL then only moves its end), so it holds until
/// the title changes it, and ends by itself should this thread stop.
const RUMBLE_HOLD_MS: u32 = 2000;
const RUMBLE_RESEND: Duration = Duration::from_secs(1);
/// A trigger at least this far down (of 32767) counts as down in the edge
/// lines: half way, as XInput's 128 of 255.
const TRIGGER_DOWN: i16 = 16384;
/// How long a trigger packet SDL refused waits before it is tried again
/// (`LARP_DS_LIFECYCLE`; without it a refused packet is never retried).
const EFFECT_RETRY: Duration = Duration::from_millis(250);

const SDL_INIT_GAMEPAD: u32 = 0x2000;

/// `SDL_GamepadButton` by position (south: Xbox A, PlayStation cross), and
/// our bit for it. Not given to the title: guide, touchpad, paddles, misc.
const BUTTONS: [(c_int, u32); 14] = [
    (0, A), // south
    (1, B), // east
    (2, X), // west
    (3, Y), // north
    (4, VIEW),
    (6, MENU), // start
    (7, LEFT_STICK),
    (8, RIGHT_STICK),
    (9, LEFT_SHOULDER),
    (10, RIGHT_SHOULDER),
    (11, UP),
    (12, DOWN),
    (13, LEFT),
    (14, RIGHT),
];
/// `SDL_GAMEPAD_BUTTON_TOUCHPAD`: the touchpad click, View with
/// `LARP_DS_TOUCHPAD` (on by default, as on Causeway).
const TOUCHPAD: c_int = 20;
/// The least time between two trigger effect packets to one pad: the title
/// changes them at most once a frame, the thread ticks every millisecond.
const EFFECT_GAP: Duration = Duration::from_millis(4);
/// `SDL_GamepadAxis`: left x and y, right x and y, left and right trigger.
const AXES: usize = 6;

/// SDL's hints for a process that is not SDL's app, set before it starts
/// (`SDL_hints.h`).
const HINTS: [(&CStr, &CStr); 3] = [
    // SDL would set the system timer to 1 ms for the process: the title's
    // timing would then differ with SDL3.dll there or not.
    (c"SDL_TIMER_RESOLUTION", c"0"),
    // SDL would turn SIGINT and SIGTERM into a quit event nobody here reads
    // (documented for POSIX; set wherever).
    (c"SDL_NO_SIGNAL_HANDLERS", c"1"),
    // The pads are read whatever window has focus, as XInput reads them;
    // focus is the layer's to judge (the keyboard's).
    (c"SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", c"1"),
];

type Gamepad = *mut c_void;
type ReadSensor = unsafe extern "C" fn(Gamepad, c_int, *mut f32, c_int) -> bool;
const SDL_SENSOR_GYRO: c_int = 2;
type Export = unsafe extern "system" fn() -> isize;

/// The SDL functions used, with their signatures from SDL 3.4's headers.
macro_rules! api {
    ($($field:ident: $name:literal => $ty:ty,)*) => {
        struct Api {
            $($field: $ty,)*
        }

        impl Api {
            fn bind(find: impl Fn(&CStr) -> Result<Export, String>) -> Result<Api, String> {
                Ok(Api {
                    $($field: {
                        let f = find($name)?;
                        // SAFETY: SDL's export of that name, of that signature.
                        unsafe { std::mem::transmute::<Export, $ty>(f) }
                    },)*
                })
            }
        }
    };
}

api! {
    get_version: c"SDL_GetVersion" => unsafe extern "C" fn() -> c_int,
    set_main_ready: c"SDL_SetMainReady" => unsafe extern "C" fn(),
    set_hint: c"SDL_SetHint" => unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    init: c"SDL_Init" => unsafe extern "C" fn(u32) -> bool,
    quit: c"SDL_Quit" => unsafe extern "C" fn(),
    get_error: c"SDL_GetError" => unsafe extern "C" fn() -> *const c_char,
    free: c"SDL_free" => unsafe extern "C" fn(*mut c_void),
    set_joystick_events_enabled: c"SDL_SetJoystickEventsEnabled" => unsafe extern "C" fn(bool),
    set_gamepad_events_enabled: c"SDL_SetGamepadEventsEnabled" => unsafe extern "C" fn(bool),
    update_gamepads: c"SDL_UpdateGamepads" => unsafe extern "C" fn(),
    get_gamepads: c"SDL_GetGamepads" => unsafe extern "C" fn(*mut c_int) -> *mut u32,
    open_gamepad: c"SDL_OpenGamepad" => unsafe extern "C" fn(u32) -> Gamepad,
    close_gamepad: c"SDL_CloseGamepad" => unsafe extern "C" fn(Gamepad),
    gamepad_connected: c"SDL_GamepadConnected" => unsafe extern "C" fn(Gamepad) -> bool,
    get_gamepad_name: c"SDL_GetGamepadName" => unsafe extern "C" fn(Gamepad) -> *const c_char,
    get_gamepad_button: c"SDL_GetGamepadButton" => unsafe extern "C" fn(Gamepad, c_int) -> bool,
    get_gamepad_axis: c"SDL_GetGamepadAxis" => unsafe extern "C" fn(Gamepad, c_int) -> i16,
    rumble_gamepad: c"SDL_RumbleGamepad" => unsafe extern "C" fn(Gamepad, u16, u16, u32) -> bool,
}

/// `SDL_HINT_OVERRIDE`: ensures our process-safety hints win over environment
/// overrides when `SDL_SetHintWithPriority` is exported by `SDL3.dll`.
const SDL_HINT_OVERRIDE: c_int = 2;

/// SDL functions for the playstation extras (`super::playstation`). Looked up
/// apart from [`Api`]: an `SDL3.dll` without them still gives the pads,
/// only without the extras.
struct Extras {
    enable_sensor: Option<unsafe extern "C" fn(Gamepad, c_int, bool) -> bool>,
    read_sensor: Option<ReadSensor>,
    get_gamepad_vendor: Option<unsafe extern "C" fn(Gamepad) -> u16>,
    get_gamepad_product: Option<unsafe extern "C" fn(Gamepad) -> u16>,
    send_gamepad_effect: Option<unsafe extern "C" fn(Gamepad, *const c_void, c_int) -> bool>,
    set_gamepad_led: Option<unsafe extern "C" fn(Gamepad, u8, u8, u8) -> bool>,
    set_gamepad_player_index: Option<unsafe extern "C" fn(Gamepad, c_int) -> bool>,
    get_gamepad_power_info: Option<unsafe extern "C" fn(Gamepad, *mut c_int) -> c_int>,
    get_hint: Option<unsafe extern "C" fn(*const c_char) -> *const c_char>,
    set_hint_with_priority:
        Option<unsafe extern "C" fn(*const c_char, *const c_char, c_int) -> bool>,
    /// A PlayStation touchpad's fingers (`LARP_DS_TOUCHPAD`): how many the
    /// pad has, and where one is (down, x and y in 0..1, pressure).
    get_num_touchpads: Option<unsafe extern "C" fn(Gamepad) -> c_int>,
    get_touchpad_finger:
        Option<unsafe extern "C" fn(Gamepad, c_int, c_int, *mut bool, *mut f32, *mut f32, *mut f32) -> bool>,
}

impl Extras {
    fn bind(find: impl Fn(&CStr) -> Option<Export>) -> Extras {
        // SAFETY: SDL's exports of these names, of these signatures (SDL 3.2+).
        unsafe {
            Extras {
                enable_sensor: find(c"SDL_SetGamepadSensorEnabled").map(|f| std::mem::transmute(f)),
                read_sensor: find(c"SDL_GetGamepadSensorData").map(|f| std::mem::transmute(f)),
                get_gamepad_vendor: find(c"SDL_GetGamepadVendor").map(|f| std::mem::transmute(f)),
                get_gamepad_product: find(c"SDL_GetGamepadProduct").map(|f| std::mem::transmute(f)),
                send_gamepad_effect: find(c"SDL_SendGamepadEffect").map(|f| std::mem::transmute(f)),
                set_gamepad_led: find(c"SDL_SetGamepadLED").map(|f| std::mem::transmute(f)),
                set_gamepad_player_index: find(c"SDL_SetGamepadPlayerIndex")
                    .map(|f| std::mem::transmute(f)),
                get_gamepad_power_info: find(c"SDL_GetGamepadPowerInfo")
                    .map(|f| std::mem::transmute(f)),
                get_hint: find(c"SDL_GetHint").map(|f| std::mem::transmute(f)),
                set_hint_with_priority: find(c"SDL_SetHintWithPriority")
                    .map(|f| std::mem::transmute(f)),
                get_num_touchpads: find(c"SDL_GetNumGamepadTouchpads").map(|f| std::mem::transmute(f)),
                get_touchpad_finger: find(c"SDL_GetGamepadTouchpadFinger")
                    .map(|f| std::mem::transmute(f)),
            }
        }
    }

    /// Enable motion reports only on a requested, capable pad.
    fn gyro(&self, gamepad: Gamepad, slot: usize) -> Option<ReadSensor> {
        let gain = gyro::configured()?;
        if let (Some(enable), Some(read)) = (self.enable_sensor, self.read_sensor)
            // SAFETY: a live pad on the SDL thread. Closing it releases the sensor.
            && unsafe { enable(gamepad, SDL_SENSOR_GYRO, true) }
        {
            tracing::info!(slot, gain, "gyro aim: SDL motion ready, hold LT on foot");
            Some(read)
        } else {
            tracing::info!(slot, "gyro aim: no SDL motion sensor, using the stick");
            None
        }
    }

    /// Whether `gamepad` is a DualShock 4 or a DualSense.
    fn playstation(&self, gamepad: Gamepad) -> bool {
        let (Some(vendor), Some(product)) = (self.get_gamepad_vendor, self.get_gamepad_product) else {
            return false;
        };
        // SAFETY: an open gamepad.
        unsafe { playstation::is_playstation(vendor(gamepad), product(gamepad)) }
    }

    /// The touchpad's fingers as they are now, as one frame: SDL keeps no
    /// per-report packets, and the thread reads it every tick.
    fn touch_packets(&self, gamepad: Gamepad) -> super::touchpad::TouchPackets {
        let (Some(count), Some(finger)) = (self.get_num_touchpads, self.get_touchpad_finger) else {
            return super::touchpad::TouchPackets::default();
        };
        // SAFETY: an open gamepad.
        if unsafe { count(gamepad) } < 1 {
            return super::touchpad::TouchPackets::default();
        }
        let mut points = [None, None];
        for i in 0..2 {
            let mut down = false;
            let (mut x, mut y, mut pressure) = (0.0f32, 0.0f32, 0.0f32);
            // SAFETY: an open gamepad, into locals.
            let got = unsafe {
                finger(gamepad, 0, i as c_int, &mut down, &mut x, &mut y, &mut pressure)
            };
            if got && down {
                let (width, height) = (super::touchpad::DS_WIDTH, super::touchpad::DS_HEIGHT);
                points[i] = Some(super::touchpad::TouchPoint {
                    id: i as u8,
                    x: (x * f32::from(width)).clamp(0.0, f32::from(width - 1)) as u16,
                    y: (y * f32::from(height)).clamp(0.0, f32::from(height - 1)) as u16,
                });
            }
        }
        super::touchpad::TouchPackets::single(super::touchpad::TouchFrame {
            width: super::touchpad::DS_WIDTH,
            height: super::touchpad::DS_HEIGHT,
            points,
        })
    }

    /// Whether `gamepad` is a DualSense that effects can be sent to.
    fn dualsense(&self, gamepad: Gamepad) -> bool {
        let (Some(vendor), Some(product), Some(_)) = (
            self.get_gamepad_vendor,
            self.get_gamepad_product,
            self.send_gamepad_effect,
        ) else {
            return false;
        };
        // SAFETY: an open gamepad.
        unsafe { playstation::is_dualsense(vendor(gamepad), product(gamepad)) }
    }
}

impl Api {
    /// `SDL3.dll` from `LARP_SDL_PATH`'s folder or the executable's, and its
    /// path.
    fn load() -> Result<(Api, Extras, PathBuf), String> {
        let folder = match larp_core::config::env_path("LARP_SDL_PATH") {
            Some(folder) => folder,
            None => std::env::current_exe()
                .map_err(|e| format!("no SDL3.dll: the executable's folder is not known ({e})"))?
                .parent()
                .map(PathBuf::from)
                .unwrap_or_default(),
        };
        let path = folder.join("SDL3.dll");
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a terminated path.
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            return Err(format!(
                "SDL3.dll not loaded from {} ({}; LARP_SDL_PATH names its folder)",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }
        let api = Api::bind(|name| {
            // SAFETY: a loaded module and a terminated name.
            unsafe { GetProcAddress(module, name.as_ptr().cast()) }
                .ok_or_else(|| format!("{} has no {}", path.display(), name.to_string_lossy()))
        })?;
        let extras = Extras::bind(|name| {
            // SAFETY: a loaded module and a terminated name.
            unsafe { GetProcAddress(module, name.as_ptr().cast()) }
        });
        Ok((api, extras, path))
    }

    /// SDL's message for the last error on this thread.
    fn error(&self) -> String {
        // SAFETY: SDL's own string, valid until its next call on this thread.
        unsafe { text((self.get_error)()) }
    }

    /// The pads SDL lists now, in the order they connected; `None` when SDL
    /// fails to say.
    fn gamepads(&self) -> Option<Vec<u32>> {
        let mut count = 0;
        // SAFETY: room for the count.
        let list = unsafe { (self.get_gamepads)(&mut count) };
        if list.is_null() {
            return None;
        }
        // SAFETY: SDL's array of `count` ids, freed with SDL_free.
        let ids = unsafe { std::slice::from_raw_parts(list, count.max(0) as usize) }.to_vec();
        // SAFETY: as above.
        unsafe { (self.free)(list.cast()) };
        Some(ids)
    }
}

/// A C string of SDL's, or "" for none.
///
/// # Safety
/// `s` is null or a terminated string.
unsafe fn text(s: *const c_char) -> String {
    if s.is_null() {
        String::new()
    } else {
        // SAFETY: the caller's.
        unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
    }
}

/// A slot's pad as the poll reads it.
#[derive(Clone, Copy)]
struct Snapshot {
    state: PadState,
    motion: Option<gyro::Sample>,
    /// What is down, in [`Packets`]' layout.
    down: u32,
    /// The changes of the slot's state the thread has seen.
    changes: u32,
    /// A DualShock 4 or a DualSense: its presses pick PlayStation prompts.
    playstation: bool,
}

/// Between the thread and the source.
struct Shared {
    pads: Mutex<[Option<Snapshot>; PADS]>,
    /// The motor speeds the title asked for last per slot (low, high) that
    /// the thread has not sent yet.
    rumble: Mutex<[Option<(u16, u16)>; PADS]>,
}

/// The source: SDL's pads, the keyboard as with XInput.
pub(super) struct Sdl {
    shared: Arc<Shared>,
    packets: Packets,
    aim: [gyro::Aim; PADS],
}

/// Per slot, the battery of the pad there: SDL's percentage and
/// `SDL_PowerState` (`SDL_GetGamepadPowerInfo`), for `LARP_INPUT_BATTERY`.
/// `None` where no pad is open, or SDL does not say.
static POWER: Mutex<[Option<(i32, i32)>; PADS]> = Mutex::new([None; PADS]);

/// The battery of the pad in `slot`: SDL's percentage and power state.
#[allow(dead_code)]
pub(super) fn power(slot: usize) -> Option<(i32, i32)> {
    if slot >= PADS {
        return None;
    }
    lock(&POWER)[slot]
}

impl Source for Sdl {
    fn live_pad(&self) -> bool {
        true
    }

    fn pad(&mut self, slot: usize) -> Option<PadState> {
        let Some(pad) = lock(&self.shared.pads)[slot] else {
            self.packets.gone(slot);
            self.aim[slot] = gyro::Aim::default();
            return None;
        };
        self.packets.read(slot, pad.changes, pad.down, &pad.state);
        if pad.state.pressed() {
            super::note_input(if pad.playstation {
                super::LastInput::PlayStationPad
            } else {
                super::LastInput::Pad
            });
        }
        let mut state = pad.state;
        self.aim[slot].apply(&mut state, pad.motion);
        Some(state)
    }

    fn keys(&mut self) -> Vec<KeyState> {
        host::keys()
    }

    /// Leaves the speeds for the thread, which owns SDL.
    fn rumbler(&self) -> Rumbler {
        let shared = self.shared.clone();
        Box::new(move |slot, low, high| lock(&shared.rumble)[slot] = Some((low, high)))
    }
}

/// Starts SDL on a thread of its own and, once its gamepads run and the pads
/// there are open, the source over them; why not, when it does not start.
pub(super) fn start() -> Result<Box<dyn Source>, String> {
    let shared = Arc::new(Shared {
        pads: Mutex::new([None; PADS]),
        rumble: Mutex::new([None; PADS]),
    });
    // Unbuffered: a thread that starts after the wait gave up finds no one
    // to tell, and stops SDL.
    let (ready, started) = std::sync::mpsc::sync_channel(0);
    let theirs = shared.clone();
    std::thread::spawn(move || {
        larp_tracy::thread_name("gameinput: sdl");
        run(ready, &theirs);
    });
    match started.recv_timeout(START_WAIT) {
        Ok(Ok(what)) => {
            tracing::info!("host pads: from {what}");
            Ok(Box::new(Sdl {
                shared,
                packets: Packets::default(),
                aim: Default::default(),
            }))
        }
        Ok(Err(why)) => Err(why),
        Err(RecvTimeoutError::Timeout) => Err(format!(
            "SDL's gamepads did not start within {} s",
            START_WAIT.as_secs()
        )),
        Err(RecvTimeoutError::Disconnected) => Err("SDL's thread ended before SDL started".into()),
    }
}

/// SDL loaded, its hints set and its gamepads started.
fn sdl() -> Result<(Api, Extras, String), String> {
    let (api, extras, path) = Api::load()?;
    // A hint another program set to 0 keeps SDL out of enhanced mode, and
    // then every effect packet is refused with no other symptom. Warn once
    // (`LARP_DS_LIFECYCLE`); do not force the hint, which would change the
    // Bluetooth report mode.
    if playstation::lifecycle()
        && let Some(get_hint) = extras.get_hint
    {
        // SAFETY: a terminated hint name; SDL's own string or null.
        let value = unsafe { text(get_hint(c"SDL_JOYSTICK_ENHANCED_REPORTS".as_ptr())) };
        if value.trim() == "0" {
            tracing::warn!(
                "host pads: SDL_JOYSTICK_ENHANCED_REPORTS is 0, so SDL refuses every trigger effect this run"
            );
        }
    }
    // SAFETY: SDL's functions, called on the one thread that calls SDL, with
    // terminated strings.
    unsafe {
        // SDL_Init refuses a process whose entry point is not SDL's without it.
        (api.set_main_ready)();
        for (name, value) in HINTS {
            match extras.set_hint_with_priority {
                Some(set_with_priority) => {
                    set_with_priority(name.as_ptr(), value.as_ptr(), SDL_HINT_OVERRIDE);
                }
                None => {
                    (api.set_hint)(name.as_ptr(), value.as_ptr());
                }
            }
        }
        if !(api.init)(SDL_INIT_GAMEPAD) {
            let why = api.error();
            (api.quit)();
            return Err(format!("SDL's gamepads did not start: {why}"));
        }
        // Nothing reads SDL's events here: the state is read from the pads.
        (api.set_joystick_events_enabled)(false);
        (api.set_gamepad_events_enabled)(false);
    }
    // SAFETY: as above.
    let version = unsafe { (api.get_version)() };
    let what = format!(
        "SDL {}.{}.{} ({})",
        version / 1_000_000,
        version / 1000 % 1000,
        version % 1000,
        path.display()
    );
    Ok((api, extras, what))
}

/// One pad may reject an exit packet while another accepts it. Keep separate
/// clocks and retry only the refused release on a later SDL tick. At most
/// two attempts fit this policy. The existing shutdown deadline is unchanged.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum ExitReset {
    #[default]
    First,
    Retry(Instant),
    Failed,
}

impl ExitReset {
    fn may_send(self, now: Instant) -> bool {
        match self {
            Self::First => true,
            Self::Retry(due) => now >= due,
            Self::Failed => false,
        }
    }

    fn refused(self, now: Instant) -> Self {
        match self {
            Self::First => Self::Retry(now + EFFECT_GAP),
            _ => Self::Failed,
        }
    }
}

/// A pad SDL opened, in a slot.
struct Pad {
    id: u32,
    gamepad: Gamepad,
    gyro: Option<ReadSensor>,
    motion: Option<gyro::Sample>,
    name: String,
    raw: Raw,
    /// The speeds being held, and when they were last sent.
    rumble: Option<((u16, u16), Instant)>,
    /// A DualSense: the effects it was sent last, and the earliest time the
    /// next packet may go (the effects gap, or the retry gap after a refusal).
    triggers: Option<(Triggers, Instant)>,
    exit_reset: ExitReset,
    dualsense: bool,
    /// Which DualSense triggers are held at full across reports.
    full_hold: playstation::FullHold,
    /// A DualShock 4 or a DualSense: its presses pick PlayStation prompts.
    playstation: bool,
    /// The light bar colour it was sent last (`LARP_DS_LIGHTBAR_TITLE`).
    lightbar: Option<[u8; 3]>,
    /// The touchpad's gestures (`LARP_DS_TOUCHPAD`).
    touchpad: super::touchpad::TouchpadTracker,
    /// A swipe's D-pad tap, until when.
    pulse: Option<(u32, Instant)>,
    /// A right-half click this tick is Menu (`split`).
    split_click: bool,
    /// The state handed over last, gestures and all.
    published: PadState,
}

/// A pad's state as SDL gives it: our button bits, the axes.
#[derive(Clone, Copy, Default, PartialEq)]
struct Raw {
    buttons: u32,
    axes: [i16; AXES],
    /// The touchpad is clicked (`LARP_DS_TOUCHPAD`'s halves read it even when
    /// the click is not View).
    click: bool,
}

impl Raw {
    fn read(api: &Api, gamepad: Gamepad) -> Raw {
        // SAFETY: an open gamepad and SDL's button and axis numbers.
        unsafe {
            // The touchpad click is View (Causeway's mapping); off with
            // `LARP_DS_TOUCHPAD=0`. Pads without a touchpad never report it.
            let click = (api.get_gamepad_button)(gamepad, TOUCHPAD);
            let touchpad = if playstation::touchpad_view() && click { VIEW } else { 0 };
            Raw {
                buttons: BUTTONS
                    .iter()
                    .filter(|&&(button, _)| (api.get_gamepad_button)(gamepad, button))
                    .fold(touchpad, |all, (_, bit)| all | bit),
                axes: std::array::from_fn(|axis| (api.get_gamepad_axis)(gamepad, axis as c_int)),
                click,
            }
        }
    }

    /// Raw values, no dead zone, as XInput's (`host::convert`): sticks -1
    /// to 1 with up positive (SDL's y is positive down), triggers 0 to 1.
    fn state(&self) -> PadState {
        let [
            left_x,
            left_y,
            right_x,
            right_y,
            left_trigger,
            right_trigger,
        ] = self.axes.map(f32::from);
        let stick = |v: f32| (v / 32767.0).clamp(-1.0, 1.0);
        let trigger = |v: f32| (v / 32767.0).clamp(0.0, 1.0);
        PadState {
            buttons: self.buttons,
            left_trigger: trigger(left_trigger),
            right_trigger: trigger(right_trigger),
            left_x: stick(left_x),
            left_y: stick(-left_y),
            right_x: stick(right_x),
            right_y: stick(-right_y),
        }
    }

    /// What is down, in [`Packets`]' layout: XInput's button bits, the
    /// triggers past half way above them.
    fn down(&self) -> u32 {
        u32::from(host::xinput_buttons(self.buttons))
            | u32::from(self.axes[4] >= TRIGGER_DOWN) << 16
            | u32::from(self.axes[5] >= TRIGGER_DOWN) << 17
    }
}

/// What the thread keeps across ticks.
struct Thread<'a> {
    api: Api,
    extras: Extras,
    shared: &'a Shared,
    pads: [Option<Pad>; PADS],
    /// Per slot, the changes of its state seen, a pad coming counting as
    /// one: it only rises, whichever pad is in the slot.
    changes: [u32; PADS],
    /// Pads SDL did not open, not tried again while it lists them.
    refused: Vec<u32>,
    /// SDL refused a rumble (said once).
    rumble_refused: bool,
    /// Audio haptics is on but the native rumble link is not open (said once).
    native_refused: bool,
    /// SDL refused a trigger effect (said once).
    effect_refused: bool,
    /// SDL refused a light bar colour (said once).
    light_refused: bool,
    /// SDL refused a player index (said once).
    player_index_refused: bool,
}

/// The thread that owns SDL: starts it, tells `ready` how it went, then
/// ticks for as long as the process runs.
fn run(ready: SyncSender<Result<String, String>>, shared: &Shared) {
    let (api, extras, what) = match sdl() {
        Ok(started) => started,
        Err(why) => {
            let _ = ready.send(Err(why));
            return;
        }
    };
    let mut thread = Thread {
        api,
        extras,
        shared,
        pads: [const { None }; PADS],
        changes: [0; PADS],
        refused: Vec::new(),
        rumble_refused: false,
        native_refused: false,
        effect_refused: false,
        light_refused: false,
        player_index_refused: false,
    };
    // The first poll sees the pads there are.
    thread.tick();
    if ready.send(Ok(what)).is_err() {
        thread.stop();
        return;
    }
    loop {
        std::thread::sleep(TICK);
        thread.tick();
    }
}

impl Thread<'_> {
    fn tick(&mut self) {
        pump();
        // SAFETY: SDL's call, on its thread.
        unsafe { (self.api.update_gamepads)() };
        self.plug();
        // The R2 notch and the PS5 rumble curve follow the DualSense: in
        // standby until one is open, back to it when the last one goes.
        playstation::dualsense_open(self.pads.iter().flatten().any(|pad| pad.dualsense));
        // The PS5 feel's hooks act on any open PlayStation pad.
        playstation::sdl_playstation_open(self.pads.iter().flatten().any(|pad| pad.playstation));
        self.read();
        self.lights();
        self.rumble();
        self.effects();
    }

    /// Closes the pads that went, opens those that came.
    fn plug(&mut self) {
        let Some(listed) = self.api.gamepads() else {
            return;
        };
        for slot in 0..PADS {
            let Some(pad) = &self.pads[slot] else {
                continue;
            };
            // SAFETY: an open gamepad.
            if listed.contains(&pad.id) && unsafe { (self.api.gamepad_connected)(pad.gamepad) } {
                continue;
            }
            tracing::info!(slot, "host pads: disconnected: {}", pad.name);
            // SAFETY: an open gamepad, closed once.
            unsafe { (self.api.close_gamepad)(pad.gamepad) };
            self.pads[slot] = None;
            lock(&self.shared.pads)[slot] = None;
            lock(&POWER)[slot] = None;
        }
        self.refused.retain(|id| listed.contains(id));
        for id in listed {
            if self.refused.contains(&id) || self.pads.iter().flatten().any(|p| p.id == id) {
                continue;
            }
            let Some(slot) = self.pads.iter().position(Option::is_none) else {
                return;
            };
            // SAFETY: an id SDL listed.
            let gamepad = unsafe { (self.api.open_gamepad)(id) };
            if gamepad.is_null() {
                tracing::warn!(
                    id,
                    "host pads: SDL did not open a pad, it is left out: {}",
                    self.api.error()
                );
                self.refused.push(id);
                continue;
            }
            // SAFETY: an open gamepad; its name or null.
            let name = unsafe { text((self.api.get_gamepad_name)(gamepad)) };
            tracing::info!(slot, "host pads: connected: {name}");
            let raw = Raw::read(&self.api, gamepad);
            // The slot is the pad's player index: SDL derives a playstation's
            // five player LEDs (and the colour it starts with) from it, and
            // with none it writes them all dark (`LARP_DS_PLAYER_INDEX`).
            if playstation::player_index()
                && let Some(set_index) = self.extras.set_gamepad_player_index
            {
                // SAFETY: an open gamepad.
                let set = unsafe { set_index(gamepad, slot as c_int) };
                if !set && !self.player_index_refused {
                    self.player_index_refused = true;
                    tracing::warn!(
                        slot,
                        "host pads: SDL refused the player index: {}",
                        self.api.error()
                    );
                }
            }
            let is_dualsense = self.extras.dualsense(gamepad);
            let is_playstation = self.extras.playstation(gamepad);
            if is_dualsense {
                playstation::note_dualsense();
                if playstation::touchpad_view() {
                    static SAID: std::sync::atomic::AtomicBool =
                        std::sync::atomic::AtomicBool::new(false);
                    if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        tracing::info!("host pads: touchpad click is View");
                    }
                }
                // With the title's own colour the tick sends the light bar as
                // it changes; without the switch, the one colour at connect.
                if !playstation::lightbar_title() {
                    self.light(gamepad, slot);
                }
            }
            self.pads[slot] = Some(Pad {
                id,
                gamepad,
                gyro: self.extras.gyro(gamepad, slot),
                motion: None,
                name,
                raw,
                rumble: None,
                // A DualSense may hold an effect an earlier run left on: its
                // first packet releases both triggers.
                triggers: is_dualsense
                    .then(|| (playstation::UNKNOWN_TRIGGERS, Instant::now() + EFFECT_GAP)),
                exit_reset: ExitReset::First,
                dualsense: is_dualsense,
                full_hold: playstation::FullHold::default(),
                playstation: is_playstation,
                lightbar: None,
                touchpad: super::touchpad::TouchpadTracker::new(),
                pulse: None,
                split_click: false,
                published: raw.state(),
            });
            self.changes[slot] = self.changes[slot].wrapping_add(1);
            lock(&self.shared.pads)[slot] = Some(Snapshot {
                state: raw.state(),
                motion: None,
                down: raw.down(),
                changes: self.changes[slot],
                playstation: is_playstation,
            });
        }
    }

    /// The open pads' states into the snapshot.
    fn read(&mut self) {
        let mut changed = [None; PADS];
        let mut power = [None; PADS];
        let mode = super::touchpad::mode();
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            if super::battery_switch()
                && let Some(get_power) = self.extras.get_gamepad_power_info
            {
                let mut percent = 0;
                // SAFETY: an open gamepad, and room for the percentage.
                let state = unsafe { get_power(pad.gamepad, &mut percent) };
                power[slot] = Some((percent, state));
            }
            let raw = Raw::read(&self.api, pad.gamepad);
            // The touchpad's gestures (`LARP_DS_TOUCHPAD`): a touchpad no
            // fingers reach leaves its frame empty, and nothing moves.
            if mode != super::touchpad::TouchpadMode::Off {
                let packets = self.extras.touch_packets(pad.gamepad);
                let out = pad.touchpad.update(
                    mode,
                    &packets,
                    raw.click,
                    crate::mouselook::map_active(),
                    super::f10_open(),
                    Instant::now(),
                );
                pad.split_click = out.click_as_menu;
                if out.map_pan != [0.0, 0.0] {
                    super::menumouse::touchpad_pan(out.map_pan);
                }
                if out.map_zoom != 0 {
                    super::menumouse::touchpad_zoom(out.map_zoom);
                }
                if out.pulse_buttons != 0 {
                    pad.pulse =
                        Some((out.pulse_buttons, Instant::now() + super::touchpad::PULSE_DURATION));
                } else if out.clear_pulse {
                    pad.pulse = None;
                }
            }
            let now = Instant::now();
            let mut state = raw.state();
            // A DualSense trigger stops a few percent short of its end (the HID path's
            // 95% rule, larpcity 088add1, `LARP_DS_FULL_PRESS`), and a trigger held at
            // its end stays full until let back below 80% (GimzzyLarp a70cd23).
            if pad.dualsense && playstation::full_press_on() {
                pad.full_hold.apply(&mut state);
            }
            if let Some((buttons, until)) = pad.pulse {
                if now < until {
                    state.buttons |= buttons;
                } else {
                    pad.pulse = None;
                }
            }
            if pad.split_click {
                state.buttons = (state.buttons & !VIEW) | MENU;
            }
            let mut motion = None;
            if state.left_trigger >= gyro::TRIGGER && let Some(read) = pad.gyro {
                let mut rate = [0.0; 3];
                // SAFETY: the connected pad's enabled gyro and room for three floats.
                if unsafe { read(pad.gamepad, SDL_SENSOR_GYRO, rate.as_mut_ptr(), 3) } {
                    motion = gyro::Sample::update(pad.motion, pad.id, rate, now);
                }
            }
            // Sensor noise must not count as new button packets.
            let physical = raw != pad.raw || state != pad.published;
            if physical {
                pad.raw = raw;
                pad.published = state;
                self.changes[slot] = self.changes[slot].wrapping_add(1);
            }
            if physical || motion != pad.motion {
                pad.motion = motion;
                changed[slot] = Some(Snapshot {
                    state,
                    motion,
                    down: raw.down(),
                    changes: self.changes[slot],
                    playstation: pad.playstation,
                });
            }
        }
        if changed.iter().any(Option::is_some) {
            let mut snapshot = lock(&self.shared.pads);
            for (slot, pad) in changed.into_iter().enumerate() {
                if pad.is_some() {
                    snapshot[slot] = pad;
                }
            }
        }
        if super::battery_switch() && self.extras.get_gamepad_power_info.is_some() {
            *lock(&POWER) = power;
        }
    }

    /// Sends the speeds the title asked for, and again those held (a request
    /// for an empty slot is dropped, as XInput's fails); 0, 0 stops.
    fn rumble(&mut self) {
        let asked = std::mem::take(&mut *lock(&self.shared.rumble));
        // The game is ending: nothing starts them. With the lifecycle fix the
        // motors stop here, whatever the trigger feature says; without it
        // `effects` stops them, as before.
        if playstation::released() {
            if playstation::lifecycle() {
                for pad in self.pads.iter_mut().flatten() {
                    if pad.rumble.take().is_some() {
                        Self::stop_motors(&self.api, pad);
                    }
                }
            }
            return;
        }
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            let held = pad
                .rumble
                .filter(|(_, sent)| sent.elapsed() >= RUMBLE_RESEND)
                .map(|(speeds, _)| speeds);
            let Some(speeds @ (low, high)) = asked[slot].or(held) else {
                continue;
            };
            let stop = speeds == (0, 0);
            // Audio haptics plays on the pad's channels 3/4, and SDL's rumble
            // packet sets the pad's "disable audio haptics" bit. While it is
            // on, a DualSense is rumbled through our own HID report (flag
            // 0x03, as Darner writes it) and SDL only sends trigger effects.
            let native = playstation::audio_haptics()
                && pad.dualsense
                && playstation::native_rumble(low, high);
            if playstation::audio_haptics() && pad.dualsense && !native && !self.native_refused {
                self.native_refused = true;
                tracing::warn!(
                    slot,
                    "host pads: the DualSense HID device is not open for output beside SDL; rumble uses SDL, whose packets disable audio haptics while they play"
                );
            }
            // SAFETY: an open gamepad.
            let sent = native
                || unsafe {
                    (self.api.rumble_gamepad)(
                        pad.gamepad,
                        low,
                        high,
                        if stop { 0 } else { RUMBLE_HOLD_MS },
                    )
                };
            if !sent && !native && !self.rumble_refused {
                self.rumble_refused = true;
                tracing::warn!(
                    slot,
                    "host pads: SDL refused a rumble, the pad stays still: {}",
                    self.api.error()
                );
            }
            pad.rumble = (!stop).then(|| (speeds, Instant::now()));
        }
    }

    /// Stops the pad's motors the way `rumble` starts them: our report while
    /// audio haptics is on, SDL otherwise.
    fn stop_motors(api: &Api, pad: &Pad) {
        if playstation::audio_haptics() && pad.dualsense && playstation::native_rumble(0, 0) {
            return;
        }
        // SAFETY: an open gamepad.
        unsafe { (api.rumble_gamepad)(pad.gamepad, 0, 0, 0) };
    }

    /// `LARP_DS_LIGHTBAR`'s colour on a playstation just opened.
    fn light(&self, gamepad: Gamepad, slot: usize) {
        let (Some(set_led), Some([red, green, blue])) =
            (self.extras.set_gamepad_led, playstation::lightbar())
        else {
            return;
        };
        // SAFETY: an open gamepad.
        if !unsafe { set_led(gamepad, red, green, blue) } {
            tracing::warn!(
                slot,
                "host pads: SDL refused the light bar colour: {}",
                self.api.error()
            );
        }
    }

    /// Sends each playstation the light bar colour that changed: the F10
    /// row's, else `LARP_DS_LIGHTBAR`'s, else the title's own
    /// (`LARP_DS_LIGHTBAR_TITLE`); with no colour at all, the pad keeps its
    /// own.
    fn lights(&mut self) {
        // The row's colour or `LARP_DS_LIGHTBAR`'s, else the title's own with
        // `LARP_DS_LIGHTBAR_TITLE=1`: sent again whenever it changes.
        let Some(set_led) = self.extras.set_gamepad_led else {
            return;
        };
        let colour = playstation::lightbar();
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            if !pad.dualsense || pad.lightbar == colour {
                continue;
            }
            let Some([red, green, blue]) = colour else {
                continue;
            };
            // SAFETY: an open gamepad.
            if unsafe { set_led(pad.gamepad, red, green, blue) } {
                pad.lightbar = colour;
            } else if !self.light_refused {
                self.light_refused = true;
                tracing::warn!(
                    slot,
                    "host pads: SDL refused the light bar colour: {}",
                    self.api.error()
                );
            }
        }
    }

    /// Sends each playstation the trigger effects wanted now when they differ
    /// from those it was sent last (Causeway's release rules: an effect that
    /// ends is released once). Without `playstation::triggers_on` no effect is
    /// sent, but a pad that may hold one still gets its release — a playstation
    /// that comes after an earlier run ended with an effect on
    /// (`LARP_DS_LIFECYCLE`). Once the game ends, the motors stop too.
    fn effects(&mut self) {
        let Some(send) = self.extras.send_gamepad_effect else {
            return;
        };
        // Settled at the first call: this thread's first tick opens the pads
        // there are before it gets here.
        let active = playstation::triggers_on();
        if !active && !playstation::lifecycle() {
            return;
        }
        let released = playstation::released();
        let check_exit = released && playstation::lifecycle() && playstation::release_retry();
        let mut all_released = true;
        // With the trigger feature off nothing of ours is on the pad; the
        // wanted effects are empty, and `resolve_trigger_transition` turns
        // the first one into a release.
        let wanted = if active {
            playstation::triggers()
        } else {
            Triggers::default()
        };
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            if released && pad.rumble.take().is_some() {
                Self::stop_motors(&self.api, pad);
            }
            let Some((sent, at)) = pad.triggers else {
                continue;
            };
            // `at` is when the next packet may go: the effects gap after a
            // send, or the retry gap after SDL refused one.
            if wanted == sent || (!released && at > Instant::now()) {
                continue;
            }
            if check_exit && !pad.exit_reset.may_send(Instant::now()) {
                all_released = false;
                continue;
            }
            let next = playstation::resolve_trigger_transition(sent, wanted);
            let Some(packet) = playstation::effects_packet(next) else {
                pad.triggers = Some((wanted, Instant::now() + EFFECT_GAP));
                continue;
            };
            if !playstation::lifecycle() {
                // As larp was: the pad is recorded as holding the effects
                // before they go, and a refusal is not retried.
                pad.triggers = Some((wanted, Instant::now() + EFFECT_GAP));
            }
            // SAFETY: an open gamepad and the packet's bytes.
            let ok = unsafe { send(pad.gamepad, packet.as_ptr().cast(), packet.len() as c_int) };
            if check_exit && !ok {
                all_released = false;
                pad.exit_reset = pad.exit_reset.refused(Instant::now());
                if pad.exit_reset == ExitReset::Failed {
                    tracing::warn!(slot, "adaptive triggers: SDL refused both exit resets");
                }
            }
            if ok && wanted != Triggers::default() {
                static SAID: std::sync::atomic::AtomicBool =
                    std::sync::atomic::AtomicBool::new(false);
                if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    tracing::info!("adaptive triggers: SDL is sending the title's effects");
                }
            }
            if !ok && !self.effect_refused {
                self.effect_refused = true;
                tracing::warn!(
                    slot,
                    "adaptive triggers: SDL refused a trigger effect, the triggers stay as they are: {}",
                    self.api.error()
                );
            }
            if playstation::lifecycle() {
                // Only what SDL took counts as sent; a refused packet is tried
                // again after `EFFECT_RETRY`.
                pad.triggers = Some(if ok {
                    (wanted, Instant::now() + EFFECT_GAP)
                } else {
                    (sent, Instant::now() + EFFECT_RETRY)
                });
            }
        }
        if released && all_released {
            playstation::RELEASE_SENT.store(true, std::sync::atomic::Ordering::Release);
        }
    }

    /// Closes the pads and stops SDL.
    fn stop(&mut self) {
        for pad in self.pads.iter_mut().filter_map(Option::take) {
            // SAFETY: an open gamepad, closed once.
            unsafe { (self.api.close_gamepad)(pad.gamepad) };
        }
        // SAFETY: SDL's call, on the thread that started it.
        unsafe { (self.api.quit)() };
    }
}

/// The messages of this thread's windows: any window SDL made on it gets
/// them here, as an app's event loop would give them.
fn pump() {
    // SAFETY: room for a message; a message taken is handed on as is.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod exit_tests {
    use super::{EFFECT_GAP, ExitReset, Instant};

    #[test]
    fn a_failed_exit_waits_one_gap_and_has_one_retry_per_pad() {
        let start = Instant::now();
        let mut pads = [ExitReset::First; 2];
        assert!(pads[0].may_send(start));
        pads[0] = pads[0].refused(start);
        assert!(!pads[0].may_send(start));
        assert!(pads[1].may_send(start));
        let next = start + EFFECT_GAP;
        assert!(pads[0].may_send(next));
        pads[1] = pads[1].refused(next);
        pads[0] = pads[0].refused(next);
        assert!(!pads[0].may_send(next + EFFECT_GAP));
        assert!(!pads[1].may_send(next));
        assert!(pads[1].may_send(next + EFFECT_GAP));
    }
}
