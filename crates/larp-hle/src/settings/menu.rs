//! The settings menu over the game: toggled with F10, driven by a pad's
//! d-pad or left stick, A and B and the shoulders, or by the keyboard's
//! arrows, Enter, Escape, Tab, Q / E and the page keys (`crate::modules::gameinput`
//! gives the buttons held at each of its polls). While it is open, and
//! until what was held as it closed is let go (at most [`SWALLOW_MAX`];
//! larpcity 2cf1ff7), the title is given no pad or keyboard input. Drawn by
//! `larp_gpu::overlay`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use larp_game::settings::{Page, Setting, Target, When};
use larp_gpu::overlay::{self, Band, Panel, Row, Span, Tone};

use super::{Pick, QUEUED, State, file, save, share, state};

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;
/// Not the menu's: the first-person key (`LARP_FIRST_PERSON_KEY`, F8)
/// switches the `first_person` option, menu open or not.
pub const FIRST_PERSON: u32 = 0x200;
pub const RESET_ROW: u32 = 0x400;

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);
/// The longest the input held as the menu closes is kept from the title
/// (larpcity 2cf1ff7, #1254): long enough for a slow close, short enough
/// that a stuck key cannot lock it out.
pub(crate) const SWALLOW_MAX: Duration = Duration::from_secs(2);

/// How long every key must be up after the import's file dialog closed.
const DIALOG_RELEASE: Duration = Duration::from_millis(300);

/// One poll while the menu waits for the keys to come up after the file
/// dialog: the deadline to keep waiting for, or `None` when it is over. A key
/// down (the dialog's Enter, Esc, a click) puts the deadline off again.
fn release_step(until: Instant, now: Instant, anything: bool) -> Option<Instant> {
    if anything {
        Some(now + DIALOG_RELEASE)
    } else if now >= until {
        None
    } else {
        Some(until)
    }
}

/// The digital input held as the menu closed (its actions, the pad's
/// buttons, the keys), kept from the title until each is let go or
/// [`SWALLOW_MAX`] has passed. A stick's drift or a key pressed after the
/// close does not keep it (larpcity 2cf1ff7).
#[derive(Clone, Debug)]
pub(crate) struct Swallow {
    actions: u32,
    pad_buttons: u32,
    vks: Vec<u8>,
    deadline: Instant,
}

/// `LARP_F10_STICK_RELEASE` (default on): a stick held toward a direction as F10
/// closes no longer extends the swallow once the closing button is let go.
fn stick_release() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_F10_STICK_RELEASE"))
}

/// Legacy F10 settings overlay (opt-in; off by default). Use the native
/// in-game Settings tab (VISE + NativeSettings) otherwise.
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| enabled_of(std::env::var("LARP_MENU").ok().as_deref()))
}

fn enabled_of(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

pub fn menu_keys() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_MENU_KEYS"))
}

/// Whether a press of the menu's toggle is the menu's: always to close it,
/// to open it only when the menu is [`enabled`].
fn toggle_on(open: bool, enabled: bool) -> bool {
    open || enabled
}

impl Swallow {
    pub(crate) fn start(actions: u32, pad_buttons: u32, raw_vks: &[u8], now: Instant) -> Self {
        Self { actions, pad_buttons, vks: raw_vks.to_vec(), deadline: now + SWALLOW_MAX }
    }

    fn any_held(&self, held: u32, pad_buttons: u32, raw_vks: &[u8]) -> bool {
        // Directions also come from the analog stick; physical D-pad buttons and
        // arrow keys are tracked by their own bits and key codes (larpcity
        // 9b63489, Altroo). `LARP_F10_STICK_RELEASE=0` keeps the old test.
        let actions = if stick_release() { self.actions & !DIRECTIONS } else { self.actions };
        held & actions != 0
            || pad_buttons & self.pad_buttons != 0
            || self.vks.iter().any(|vk| raw_vks.contains(vk))
    }

    pub(crate) fn active(&self, held: u32, pad_buttons: u32, raw_vks: &[u8], now: Instant) -> bool {
        now < self.deadline && self.any_held(held, pad_buttons, raw_vks)
    }
}

const COLUMNS: u16 = 76;
/// The menu's style, as a row of the classic panel (not one of the options).
const STYLE_ROW: usize = usize::MAX;
/// The settings export and import, rows of the classic panel after the style.
const EXPORT_ROW: usize = usize::MAX - 1;
const IMPORT_ROW: usize = usize::MAX - 2;

/// Whether a row of a page is one of these and no option.
fn special(o: usize) -> bool {
    o >= IMPORT_ROW
}

/// The live clock rows (SomeRandomGame's Debug page, as rows of the menu's
/// own here): sentinels below [`STYLE_ROW`], at the end of the first page;
/// `MAX - 8` and down, clear of the other rows' sentinels (`MAX - 1` and
/// `MAX - 2` are taken elsewhere).
/// Nothing is written unless the player uses a row ([`crate::gameclock`]).
const TIME_ROW: usize = usize::MAX - 8;
const PRESET_ROW: usize = usize::MAX - 9;
const FREEZE_ROW: usize = usize::MAX - 10;
const WSET_ROW: usize = usize::MAX - 11;
const WCYCLE_ROW: usize = usize::MAX - 12;
const CLOCK_ROWS: [usize; 5] = [TIME_ROW, PRESET_ROW, FREEZE_ROW, WSET_ROW, WCYCLE_ROW];

/// Whether the Weather Set and Weather Cycle rows are shown: only with
/// `LARP_WEATHER_ROWS=1` (exactly `1`, read once), as the title may write
/// the active set and cycle into the player's save. Off, neither menu
/// (the classic pages, nor the new look's tabs) has the rows and their
/// steps are not reached; time of day, presets and freeze stay on.
pub(super) fn weather_rows() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_WEATHER_ROWS").is_some_and(|v| v == "1"))
}

/// Whether clock row `id` is shown (the weather rows, 3 and 4, only with
/// [`weather_rows`]).
fn clock_shown(id: usize) -> bool {
    !matches!(id, 3 | 4) || weather_rows()
}

/// The clock row sentinel `o` is, as an id (0 time of day, 1 time preset,
/// 2 freeze time, 3 weather set, 4 weather cycle); `None` for an option
/// or the style row.
fn clock_id(o: usize) -> Option<usize> {
    CLOCK_ROWS.iter().position(|&r| r == o)
}

/// A clock row's label.
pub(super) fn clock_label(id: usize) -> &'static str {
    match id {
        0 => "Time of Day (HH:MM:SS)",
        1 => "Time Preset",
        2 => "Freeze Time",
        3 => "Weather Set",
        _ => "Weather Cycle",
    }
}

/// What a clock row does, for the panel's description lines.
pub(super) fn clock_about(id: usize) -> &'static str {
    match id {
        0 => "Live in-game clock (build 1.0.2.1). Press Enter to adjust live: Left/Right +/-1 hour, Up/Down +/-15 min.",
        1 => "Instantly jumps time of day to the next preset: Dawn (06:00), Noon (12:00), Sunset (18:30), Night (23:00).",
        2 => "Locks the in-game clock at the current time so lighting and sun position never drift.",
        3 => "Live weather set index in the weather manager state. Press Enter to step live: Left/Right by 1.",
        _ => "Live weather cycle index (the season within the set) in the weather manager state. Press Enter to step live: Left/Right by 1.",
    }
}

/// A clock row's value now, and whether the title backs it (`false`:
/// `n/a`, the build did not verify).
pub(super) fn clock_value(id: usize) -> (String, bool) {
    match id {
        0 => match crate::gameclock::read_clock() {
            Some((h, m, s)) => (format!("{h:02}:{m:02}:{s:02}"), true),
            None => ("n/a".into(), false),
        },
        1 => {
            if crate::gameclock::clock_supported() {
                ("[Next Preset]".into(), true)
            } else {
                ("n/a".into(), false)
            }
        }
        2 => {
            if crate::gameclock::clock_supported() {
                (if crate::gameclock::freeze_time_enabled() { "on" } else { "off" }.into(), true)
            } else {
                ("n/a".into(), false)
            }
        }
        3 => match crate::gameclock::read_weather() {
            Some(w) => (format!("#{set}", set = w.set), true),
            None => ("n/a".into(), false),
        },
        _ => match crate::gameclock::read_weather() {
            Some(w) => (format!("#{cycle}", cycle = w.cycle), true),
            None => ("n/a".into(), false),
        },
    }
}

/// Steps or runs clock row `id` for held actions `act` (live stepping,
/// while a row is being adjusted): the line for the panel's note.
pub(super) fn clock_step_note(id: usize, act: u32) -> String {
    let res = match id {
        0 => {
            let delta_min = if act & LEFT != 0 {
                -60
            } else if act & RIGHT != 0 {
                60
            } else if act & UP != 0 {
                -15
            } else {
                15
            };
            crate::gameclock::step_clock_minutes(delta_min).map(|(h, m, s)| format!("Time of Day -> {h:02}:{m:02}:{s:02}"))
        }
        3 | 4 if !weather_rows() => Ok(String::new()),
        3 => {
            let step = if act & (LEFT | UP) != 0 { -1 } else { 1 };
            crate::gameclock::step_weather_set(step).map(|v| format!("Weather set -> #{v}"))
        }
        4 => {
            let step = if act & (LEFT | UP) != 0 { -1 } else { 1 };
            crate::gameclock::step_weather_cycle(step).map(|v| format!("Weather cycle -> #{v}"))
        }
        _ => Ok(String::new()),
    };
    match res {
        Ok(msg) => msg,
        Err(err) => err,
    }
}

/// Runs clock row `id`'s one-off action (the next time preset, or the
/// freeze toggle): the line for the panel's note.
pub(super) fn clock_run_note(id: usize) -> String {
    match id {
        1 => {
            let cur_h = crate::gameclock::read_clock().map_or(0, |(h, _, _)| h);
            let (name, h, m) = crate::gameclock::next_preset(cur_h);
            match crate::gameclock::set_clock_hms(h, m, 0) {
                Ok((hh, mm, ss)) => format!("Time Preset -> {name} ({hh:02}:{mm:02}:{ss:02})."),
                Err(e) => e,
            }
        }
        2 => match crate::gameclock::toggle_freeze_time() {
            Ok(true) => "Freeze Time enabled.".into(),
            Ok(false) => "Freeze Time disabled.".into(),
            Err(e) => e,
        },
        _ => String::new(),
    }
}

/// Options shown at once; the list scrolls past them.
const VISIBLE: usize = 14;
const LABEL_AT: u16 = 2;
const VALUE_AT: u16 = 34;
const WHEN_AT: u16 = 60;
/// Rows of the selected option's description: room for the longest (the
/// frame generator's, about 520 characters at 74 a row).
const ABOUT_ROWS: usize = 8;
/// Rows of when its change takes effect.
const EFFECT_ROWS: usize = 3;

#[derive(Default)]
pub(super) struct Menu {
    open: bool,
    page: usize,
    /// Per page: the option the cursor is on and the first one shown.
    cursor: [usize; 2],
    top: [usize; 2],
    /// While a value is being chosen: its index in the option's picks
    /// (0 the default).
    edit: Option<usize>,
    /// Only the last single-row reset is reversible. Never carry a pick
    /// across an import, another manual edit, or closing the menu.
    last_reset: Option<(usize, usize)>,
    /// What was held at the last poll, and the pads' buttons and the keys.
    held: u32,
    last_pad_buttons: u32,
    last_vks: Vec<u8>,
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    resets: ResetEdits,
    /// Closed, and the title gets nothing while what closed it is held
    /// (bounded by [`SWALLOW_MAX`]).
    swallow: Option<Swallow>,
    /// A line for the next panel (a refused change).
    pub(super) note: Option<String>,
    /// After the import's file dialog closed: the menu and the title get no
    /// input until every key has been up this long (the dialog's Enter / Esc
    /// may still be down, or its focus not yet back).
    dialog_release: Option<Instant>,
    /// The menu's own file (style, see-through, text size) as key and value;
    /// `None` until read.
    values: Option<BTreeMap<String, String>>,
    /// Where the cursor is in the new look.
    pub(super) look: super::look::Place,
}

impl Menu {
    /// Reads the menu's own file once, before the menu first shows.
    pub(super) fn read_values(&mut self, settings: &std::path::Path) {
        self.values = Some(super::menu_values(settings));
    }
}

/// The menu's own file as it stands: read once, then as changed.
fn values(s: &State) -> BTreeMap<String, String> {
    s.menu.values.clone().unwrap_or_else(|| super::menu_values(&s.path))
}

/// A value of the menu's own file.
pub(super) fn value(s: &State, key: &str) -> Option<String> {
    match &s.menu.values {
        Some(v) => v.get(key).cloned(),
        None => super::menu_values(&s.path).remove(key),
    }
}

/// A value of the menu's own file set (`None`: taken out) and the file written.
pub(super) fn set_value(s: &mut State, key: &str, to: Option<&str>) {
    let mut v = values(s);
    match to {
        Some(to) => v.insert(key.to_owned(), to.to_owned()),
        None => v.remove(key),
    };
    let text: String = v.iter().map(|(k, x)| format!("{k} = {x}\n")).collect();
    s.menu.values = Some(v);
    let path = super::menu_path(&s.path);
    if let Err(e) = save(&path, &text) {
        println!("settings       menu: menu file not written ({e})");
        s.menu.note = Some(not_saved_note(&path, &e));
    }
}

/// Whether the classic panel is shown: the new look is the default, and
/// `style = classic` in the menu's file asks for the panel.
pub(super) fn classic(s: &State) -> bool {
    value(s, "style").as_deref() == Some("classic")
}

/// The see-through choices of the new look's background, in percent.
pub(super) const SEES: [u8; 9] = [0, 10, 20, 30, 40, 50, 60, 70, 80];
/// Darner's: a fifth of the game shows through.
pub(super) const SEE_DEFAULT: u8 = 20;

/// How much of the game shows through the new look, in percent.
pub(super) fn see(s: &State) -> u8 {
    value(s, "see").and_then(|v| v.parse().ok()).filter(|v| SEES.contains(v)).unwrap_or(SEE_DEFAULT)
}

/// The see-through set to `to` and kept in the menu's file.
pub(super) fn set_see(s: &mut State, to: u8) {
    set_value(s, "see", Some(&to.to_string()));
}

/// The other style, kept in its file.
pub(super) fn switch_style(s: &mut State) {
    let to = !classic(s);
    set_value(s, "style", Some(if to { "classic" } else { "new" }));
}

const PAGES: [Page; 2] = [Page::Picture, Page::Untested];

pub(super) fn available(def: &Setting) -> bool {
    larp_game::settings::active(def)
        && (!matches!(def.target, Target::MouseSpeed { .. }) || crate::modules::gameinput::tuning::enabled())
}

/// The options of page `page`, by index into the state's: not one given
/// at the launch alone.
fn on_page(s: &State, page: usize) -> Vec<usize> {
    let mut list: Vec<usize> = (0..s.opts.len())
        .filter(|&i| s.opts[i].def.page == PAGES[page] && !s.opts[i].def.at_launch() && available(s.opts[i].def))
        .collect();
    // The first page ends with the way to the new look, the export and
    // import of the settings, then the live clock rows (the weather ones
    // only with [`weather_rows`]).
    if page == 0 {
        list.extend([STYLE_ROW, EXPORT_ROW, IMPORT_ROW]);
        list.extend(CLOCK_ROWS.iter().enumerate().filter(|&(id, _)| clock_shown(id)).map(|(_, &r)| r));
    }
    list
}

/// Where `pick` stands in an option's picks: the default first.
pub(super) fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

pub(super) fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

/// Whether the menu leaves out choice `index` (as [`index`] counts it) of
/// `def`: Native / DLAA on a Series S, where the title asserts at a native
/// render size (`larp_gpu::dlss` answers it as Quality there anyway).
pub(super) fn hidden(def: &Setting, index: usize) -> bool {
    matches!(def.target, Target::UpscalerScale)
        && pick(index).is_some_and(|i| def.choices[i].value >= 0.98)
        && larp_gpu::console::current() == larp_gpu::console::Console::SeriesS
}

/// The index of 100% in the mouse choices. INI files may contain an
/// explicit 100% even though it is equivalent to leaving the key out.
pub(super) fn mouse_neutral(def: &Setting) -> Option<usize> {
    matches!(def.target, Target::MouseSpeed { .. })
        .then(|| def.choices.iter().position(|c| c.value == 1.0))
        .flatten()
}

/// The next choice from `from` by `step` (1 or `n - 1`) of `n`, past those
/// the menu leaves out.
pub(super) fn step_choice(def: &Setting, from: usize, step: usize, n: usize) -> usize {
    if let Some(neutral) = mouse_neutral(def) {
        // Leave default at 95% or 105%. Treat the ends like a slider so
        // repeated input cannot suddenly jump from fastest to slowest.
        let pos = pick(from).unwrap_or(neutral);
        let next = if step == 1 { (pos + 1).min(def.choices.len() - 1) } else { pos.saturating_sub(1) };
        return if next == neutral { 0 } else { next + 1 };
    }
    let mut at = from;
    for _ in 0..n {
        at = (at + step) % n;
        if !hidden(def, at) {
            break;
        }
    }
    at
}

/// Whether the prompts follow the device used last (`LARP_PROMPTS=live` or
/// `follow`, as `apps/larp` reads it at the start): the keyboard icons row
/// then picks only the look shown before any input. Read once.
pub(super) fn prompts_live() -> bool {
    static LIVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LIVE.get_or_init(|| prompts_live_of(std::env::var("LARP_PROMPTS").ok().as_deref()))
}

fn prompts_live_of(text: Option<&str>) -> bool {
    text.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "live" | "follow"))
}

/// The keyboard icons row says how the prompts behave: with live prompts,
/// what it picks is only the look before any input.
pub(super) fn live_prompts_row(def: &Setting) -> bool {
    def.target == Target::KeyPrompts && prompts_live()
}

/// A mouse event over the open menu, from the window's thread: where, in
/// the new look's reference measures (1920 x 1080, as it is painted).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mouse {
    Move(f32, f32),
    Left(f32, f32),
    Right,
    /// Notches of the wheel, up positive.
    Wheel(i32),
}

/// The mouse events since the last poll (at most [`MOUSE_MAX`]).
static MOUSE: std::sync::Mutex<Vec<Mouse>> = std::sync::Mutex::new(Vec::new());
const MOUSE_MAX: usize = 32;
/// The wheel's delta short of a notch.
static WHEEL_REST: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

fn mouse_queue() -> std::sync::MutexGuard<'static, Vec<Mouse>> {
    MOUSE.lock().unwrap_or_else(|e| e.into_inner())
}

/// A window message while the menu is open (`crate::modules::gameinput`
/// calls it from the window's thread): the cursor's moves, the left and
/// right buttons and the wheel are noted for the next poll. Nothing is
/// taken from the window: the message goes on as before.
pub fn mouse_message(hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    let at = || {
        let mut rect = windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: a plain query on a window of this process.
        let ok = unsafe { wm::GetClientRect(hwnd, &mut rect) } != 0 && rect.right > 0 && rect.bottom > 0;
        let (x, y) = ((lparam & 0xffff) as u16 as i16 as f32, ((lparam >> 16) & 0xffff) as u16 as i16 as f32);
        ok.then(|| reference_point(x, y, rect.right as f32, rect.bottom as f32))
    };
    let event = match message {
        wm::WM_MOUSEMOVE => at().map(|(x, y)| Mouse::Move(x, y)),
        wm::WM_LBUTTONDOWN => at().map(|(x, y)| Mouse::Left(x, y)),
        wm::WM_RBUTTONDOWN => Some(Mouse::Right),
        wm::WM_MOUSEWHEEL => {
            use std::sync::atomic::Ordering::Relaxed;
            let delta = i32::from((wparam >> 16) as u16 as i16);
            let all = WHEEL_REST.load(Relaxed) + delta;
            WHEEL_REST.store(all % 120, Relaxed);
            (all / 120 != 0).then_some(Mouse::Wheel(all / 120))
        }
        _ => None,
    };
    let Some(event) = event else { return };
    let mut queue = mouse_queue();
    // Moves since the last poll: only the last counts.
    if let (Mouse::Move(..), Some(Mouse::Move(..))) = (event, queue.last()) {
        queue.pop();
    }
    if queue.len() < MOUSE_MAX {
        queue.push(event);
    }
}

/// A point of a client area `w` x `h` in the new look's reference measures:
/// the look is a 1920 x 1080 picture scaled into the middle of the output.
pub(super) fn reference_point(x: f32, y: f32, w: f32, h: f32) -> (f32, f32) {
    let k = (w / 1920.0).min(h / 1080.0).max(1e-6);
    let (ox, oy) = ((w - 1920.0 * k) / 2.0, (h - 1080.0 * k) / 2.0);
    ((x - ox) / k, (y - oy) / k)
}

/// The menu's share of a poll of the input: `held`, the actions held now,
/// `pad_buttons` the pads' buttons held (no stick or trigger) and
/// `raw_vks` the keys held. True if the title is to get no input from this
/// poll.
pub fn input(held: u32, pad_buttons: u32, raw_vks: &[u8]) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return false;
    };
    let pressed = held & !s.menu.held;
    // The mouse's events since the last poll: used only while the menu is
    // open and nothing else has the input.
    let mouse = std::mem::take(&mut *mouse_queue());
    s.menu.held = held;
    s.menu.last_pad_buttons = pad_buttons;
    s.menu.last_vks.clear();
    s.menu.last_vks.extend_from_slice(raw_vks);
    // The settings import's file dialog ran on a thread of its own: take its
    // result, and give the title and the menu nothing while it is open.
    if let Some(result) = share::take_picked() {
        s.menu.last_reset = None;
        let note = share::finish_pick(s, result);
        s.menu.note = Some(note);
        s.menu.dialog_release = Some(Instant::now() + DIALOG_RELEASE);
        if s.menu.open {
            show(s);
        }
        return true;
    }
    if share::picking() {
        return true;
    }
    if let Some(until) = s.menu.dialog_release {
        let anything = held != 0 || pad_buttons != 0 || !raw_vks.is_empty();
        s.menu.dialog_release = release_step(until, Instant::now(), anything);
        // Whatever was down at the end counts as released: nothing fires from it.
        s.menu.held = if s.menu.dialog_release.is_some() { held } else { 0 };
        return true;
    }
    if pressed & FIRST_PERSON != 0
        && let Some(o) = s.opts.iter().position(|o| o.def.target == Target::FirstPerson)
    {
        let env = s.opts[o].env.clone();
        let var = s.opts[o].def.env.unwrap_or_default();
        if let Some((text, _)) = env {
            tracing::info!("first person: fixed by {var}={text} in the environment; the key does nothing");
        } else {
            // Its choices are off, on.
            change(s, o, Some(usize::from(!crate::firstperson::on())));
        }
        if s.menu.open {
            show(s);
        }
    }
    if menu_keys() && (s.menu.open || pressed & TOGGLE != 0) && (pressed != 0 || !mouse.is_empty()) {
        use crate::modules::gameinput::{LastInput, last_input};
        if !raw_vks.is_empty() || (pressed == 0 && !mouse.is_empty()) {
            s.menu.look.pad = false;
        } else if matches!(last_input(), Some(LastInput::Pad | LastInput::PlayStationPad)) {
            s.menu.look.pad = true;
        }
    }
    if pressed & TOGGLE != 0 && toggle_on(s.menu.open, enabled()) {
        if s.menu.open {
            close(s);
        } else {
            s.menu.open = true;
            s.menu.swallow = None;
            s.menu.look.mouse_at = None;
            show(s);
        }
        return true;
    }
    if !s.menu.open {
        return post_close_step(&mut s.menu.swallow, held, pad_buttons, raw_vks, Instant::now());
    }
    let now = Instant::now();
    let mut act = pressed;
    match s.menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.menu.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            s.menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    if act != 0 {
        act_on(s, act);
    }
    // The mouse on the new look (the classic panel is the keyboard's and the pad's).
    let moused = !mouse.is_empty() && s.menu.open && !classic(s) && super::look::mouse(s, &mouse);
    let settled = s.menu.resets.ready(now, held);
    if settled {
        flush_resets(s);
    }
    if (act != 0 || moused || settled) && s.menu.open {
        show(s);
    }
    true
}

/// After the menu closed: whether the title still gets nothing this poll
/// (what closed it is still held, within [`SWALLOW_MAX`]); the swallow ends
/// once not.
fn post_close_step(swallow: &mut Option<Swallow>, held: u32, pad_buttons: u32, raw_vks: &[u8], now: Instant) -> bool {
    let Some(sw) = swallow.as_ref() else {
        return false;
    };
    if sw.active(held, pad_buttons, raw_vks, now) {
        return true;
    }
    if sw.any_held(held, pad_buttons, raw_vks) {
        tracing::warn!("settings menu: what closed it was still held after {} ms; the title gets it again", SWALLOW_MAX.as_millis());
    }
    *swallow = None;
    false
}

pub(super) fn close(s: &mut State) {
    flush_resets(s);
    s.menu.open = false;
    s.menu.last_reset = None;
    s.menu.look.choosing = None;
    s.menu.edit = None;
    s.menu.repeat = None;
    s.menu.dialog_release = None;
    s.menu.note = None;
    s.menu.swallow = Some(Swallow::start(s.menu.held, s.menu.last_pad_buttons, &s.menu.last_vks, Instant::now()));
    super::look::forget_hits();
    overlay::hide();
}

fn act_on(s: &mut State, act: u32) {
    if !classic(s) {
        super::look::act_on(s, act);
        return;
    }
    let page = s.menu.page;
    let list = on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let Some(&o) = list.get(at) else { return };
    s.menu.note = None;
    if act == RESET_ROW {
        if !special(o) && clock_id(o).is_none() {
            reset_row(s, o);
        }
        return;
    }
    if special(o) {
        match o {
            EXPORT_ROW => {
                if act & CONFIRM != 0 {
                    s.menu.note = Some(share::export(s));
                }
            }
            IMPORT_ROW => {
                if act & CONFIRM != 0 {
                    s.menu.note = Some(share::start_import(s));
                }
            }
            // The style: a press turns it over.
            _ => {
                if act & CONFIRM != 0 {
                    switch_style(s);
                }
            }
        }
        return;
    }
    if let Some(id) = clock_id(o) {
        // A clock row being stepped live (CONFIRM entered it): the arrows
        // step it at once, CONFIRM or BACK leaves.
        if s.menu.edit.is_some() {
            if act & (CONFIRM | BACK) != 0 {
                s.menu.edit = None;
            } else if act & DIRECTIONS != 0 {
                s.menu.note = Some(clock_step_note(id, act));
            }
            return;
        }
        if act & CONFIRM != 0 {
            match id {
                0 if crate::gameclock::clock_supported() => s.menu.edit = Some(0),
                0 => {
                    s.menu.note = Some("Clock controls unavailable: title bytes do not match build 1.0.2.1.".into());
                }
                1 | 2 => s.menu.note = Some(clock_run_note(id)),
                _ if crate::gameclock::weather_supported() => s.menu.edit = Some(0),
                _ => {
                    s.menu.note = Some("Weather controls unavailable: no weather sets are loaded.".into());
                }
            }
            return;
        }
        // Not confirming: fall through to moving and paging below.
    }
    if let Some(e) = s.menu.edit {
        let def = s.opts[o].def;
        let n = def.choices.len() + 1;
        if act & (UP | LEFT) != 0 {
            s.menu.edit = Some(step_choice(def, e, n - 1, n));
        } else if act & (DOWN | RIGHT) != 0 {
            s.menu.edit = Some(step_choice(def, e, 1, n));
        } else if act & CONFIRM != 0 {
            s.menu.edit = None;
            if !hidden(def, e) {
                change(s, o, pick(e));
            }
        } else if act & BACK != 0 {
            s.menu.edit = None;
        }
        return;
    }
    if act & UP != 0 {
        s.menu.cursor[page] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[page] = (at + 1) % list.len();
    } else if act & (LEFT | PREV_PAGE) != 0 {
        s.menu.page = (page + PAGES.len() - 1) % PAGES.len();
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        s.menu.page = (page + 1) % PAGES.len();
    } else if act & CONFIRM != 0 {
        match super::env_var(s.opts[o].def).filter(|_| s.opts[o].env.is_some()) {
            Some(var) => {
                s.menu.note = Some(format!("Set by the launcher ({var}): change it there."))
            }
            None => s.menu.edit = Some(index(s.opts[o].wanted)),
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }
    // The cursor's row stays in view.
    let page = s.menu.page;
    let at = s.menu.cursor[page];
    let top = &mut s.menu.top[page];
    if at < *top {
        *top = at;
    } else if at >= *top + VISIBLE {
        *top = at + 1 - VISIBLE;
    }
}

/// The menu's foot line when a settings file could not be written: the
/// change shows and may hold this run, but is gone at the next start.
fn not_saved_note(path: &std::path::Path, e: &std::io::Error) -> String {
    larp_core::i18n::format("menu.note.not_saved", &[&path.display(), e])
}

/// Some(None) resets this row. Some(Some(i)) restores the preceding pick.
fn reset_pick(o: usize, wanted: Pick, previous: Option<(usize, usize)>, fixed: bool) -> Option<Pick> {
    if fixed {
        None
    } else if wanted.is_some() {
        Some(None)
    } else {
        previous.filter(|&(row, _)| row == o).map(|(_, i)| Some(i))
    }
}

pub(super) fn reset_target(s: &State, o: usize) -> Option<Pick> {
    if !menu_keys() {
        return None;
    }
    let opt = s.opts.get(o)?;
    reset_pick(o, opt.wanted, s.menu.last_reset, opt.env.is_some())
        .filter(|&pick| pick.is_none_or(|i| i < opt.def.choices.len() && !hidden(opt.def, index(pick))))
}

pub(super) fn reset_row(s: &mut State, o: usize) {
    if let Some(to) = reset_target(s, o) {
        let old = s.opts[o].wanted;
        s.menu.edit = None;
        s.menu.look.choosing = None;
        change(s, o, to);
        s.menu.last_reset = old.map(|i| (o, i));
    }
}

// A press can repeat after 350 ms, and a wheel or a pad can produce a
// whole burst. Save every choice but offer only the last value of each
// expensive row to the renderer. The check rides on the existing menu poll.
const RESET_QUIET: Duration = Duration::from_millis(240);

fn settle_resets() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_F10_SETTLE"))
}

#[derive(Default)]
struct ResetEdits {
    rows: Vec<usize>,
    changed: Option<Instant>,
}

impl ResetEdits {
    fn touch(&mut self, row: usize, now: Instant) {
        if !self.rows.contains(&row) {
            self.rows.push(row);
        }
        self.changed = Some(now);
    }

    fn ready(&self, now: Instant, held: u32) -> bool {
        held & DIRECTIONS == 0 && self.changed.is_some_and(|t| now.saturating_duration_since(t) >= RESET_QUIET)
    }

    fn drain(&mut self) -> Vec<usize> {
        self.changed = None;
        std::mem::take(&mut self.rows)
    }
}

fn changed_since_request(wanted: Pick, running: Pick, queued: Option<Pick>) -> bool {
    wanted != queued.unwrap_or(running)
}

fn flush_resets(s: &mut State) {
    for row in s.menu.resets.drain() {
        let opt = &s.opts[row];
        if changed_since_request(opt.wanted, opt.running, opt.queued) {
            give_choice(s, row);
        }
    }
}

fn give_choice(s: &mut State, o: usize) -> String {
    let opt = &mut s.opts[o];
    let (def, to) = (opt.def, opt.wanted);
    let when = match opt.when(s.live) {
        w @ (When::Now | When::Reset) if !def.target.in_block() => {
            opt.running = to;
            super::ours(def, to.map(|i| def.choices[i].value));
            if w == When::Now { "at once, by the layer" } else { "at the title's frame reset, which the layer asks for" }
                .to_owned()
        }
        w @ (When::Now | When::Reset) => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
            if w == When::Now { "at once" } else { "at once, by the title's frame reset" }.to_owned()
        }
        When::Start(why) => format!("at the next start ({why})"),
    };
    // An upscaler change makes the title's own temporal anti-aliasing
    // redundant (or not): a TAA left at the title's default is written again.
    if def.target == Target::Upscaler
        && s.live
        && let Some(taa) = s.opts.iter_mut().find(|opt| opt.def.key == "taa")
        && taa.wanted.is_none()
        && taa.running.is_none()
        && taa.env.is_none()
    {
        taa.queued = Some(None);
        QUEUED.store(true, std::sync::atomic::Ordering::Release);
    }
    when
}

/// Save the choice immediately. A live picture reset can wait for input to settle.
pub(super) fn change(s: &mut State, o: usize, to: Pick) {
    // Where the settings file could not drop the old `fullscreen` option,
    // the display-mode row keeps even a window explicitly, so the old option
    // never counts again at the next start.
    let to = if s.opts[o].def.target == Target::DisplayMode
        && to.is_none()
        && super::display::old_option_left(&s.file)
    {
        Some(0)
    } else {
        to
    };
    let opt = &mut s.opts[o];
    if opt.wanted == to {
        return;
    }
    s.menu.last_reset = None;
    let (was, def) = (opt.text(opt.wanted), opt.def);
    opt.wanted = to;
    let text = to.map_or("default", |i| def.choices[i].text);
    if file::reread() {
        s.file.reread(std::fs::read_to_string(&s.path));
    }
    s.file.set(def.key, text, def.page);
    let saved = match save(&s.path, &s.file.text()) {
        Ok(()) => format!("written to {}", s.path.display()),
        Err(e) => {
            // On screen too: in a fullscreen game the log is not seen.
            s.menu.note = Some(not_saved_note(&s.path, &e));
            format!("not written to {} ({e})", s.path.display())
        }
    };
    let when = if s.menu.open && matches!(s.opts[o].when(s.live), When::Reset) && settle_resets() {
        s.menu.resets.touch(o, Instant::now());
        "after the last adjustment".to_owned()
    } else {
        give_choice(s, o)
    };
    println!(
        "settings       menu: {} {} -> {}, {when}; {saved}",
        def.key,
        was,
        s.opts[o].text(to)
    );
}

/// Words of `text` in lines of at most `width` characters.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("one line at least");
        if !line.is_empty() && line.len() + 1 + word.len() > width {
            lines.push(word.to_owned());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span {
        column,
        text: text.into(),
        tone,
    }
}

fn row(band: Band, spans: Vec<Span>) -> Row {
    Row { band, spans }
}

fn rule() -> Row {
    row(Band::Rule, Vec::new())
}

fn when_text(when: When) -> (&'static str, Tone) {
    match when {
        When::Now => ("now", Tone::Now),
        When::Reset => ("now, resets", Tone::Now),
        When::Start(_) => ("next start", Tone::Later),
    }
}

/// The menu as it stands, shown from the next present: the new look when
/// it paints, the classic panel otherwise.
fn show(s: &State) {
    if !classic(s) && super::look::show(s) {
        return;
    }
    super::look::forget_hits();
    show_classic(s);
}

/// The classic panel for the menu as it stands.
fn show_classic(s: &State) {
    let page = s.menu.page;
    let list = on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let top = s.menu.top[page];
    let mut rows = Vec::new();
    let mut title = vec![span(1, "Settings", Tone::Heading)];
    let mut column = 46;
    for (i, name) in ["Picture", "Untested"].iter().enumerate() {
        let tone = if i == page { Tone::Value } else { Tone::Dim };
        let text = if i == page {
            format!("[{name}]")
        } else {
            format!(" {name} ")
        };
        let width = text.len() as u16 + 2;
        title.push(span(column, text, tone));
        column += width;
    }
    rows.push(row(Band::Title, title));
    let about_page = match PAGES[page] {
        Page::Picture => "Read in the title's code.",
        Page::Untested => "Read by the title; their effect on this host is not known.",
    };
    rows.push(row(
        Band::Plain,
        vec![
            span(1, about_page, Tone::Dim),
            span(WHEN_AT + 6, format!("{}/{}", at + 1, list.len()), Tone::Dim),
        ],
    ));
    rows.push(rule());
    for slot in 0..VISIBLE {
        let Some(&o) = list.get(top + slot) else {
            rows.push(row(Band::Plain, Vec::new()));
            continue;
        };
        let selected = top + slot == at;
        let label_tone = if selected { Tone::Heading } else { Tone::Text };
        if special(o) {
            let (label, value) = match o {
                STYLE_ROW => ("Menu style", if classic(s) { "classic" } else { "new" }),
                EXPORT_ROW => (
                    share::phrase("look.share.export.label", "Export settings"),
                    share::phrase("look.share.export.value", "Export now"),
                ),
                _ => (
                    share::phrase("look.share.import.label", "Import settings"),
                    share::phrase("look.share.import.value", "Choose file..."),
                ),
            };
            rows.push(row(
                if selected { Band::Selected } else { Band::Plain },
                vec![
                    span(LABEL_AT, label, label_tone),
                    span(VALUE_AT, value, Tone::Value),
                    span(WHEN_AT, "now", Tone::Now),
                ],
            ));
            continue;
        }
        if let Some(id) = clock_id(o) {
            let (value, ok) = clock_value(id);
            let value =
                if selected && s.menu.edit.is_some() && matches!(id, 0 | 3 | 4) { format!("< {value} >") } else { value };
            rows.push(row(
                if selected { Band::Selected } else { Band::Plain },
                vec![
                    span(LABEL_AT, clock_label(id), label_tone),
                    span(VALUE_AT, value, if ok { Tone::Value } else { Tone::Fixed }),
                    span(WHEN_AT, "live", Tone::Now),
                ],
            ));
            continue;
        }
        let opt = &s.opts[o];
        let mut spans = vec![span(LABEL_AT, opt.def.label, label_tone)];
        match (&opt.env, s.menu.edit.filter(|_| selected)) {
            (Some((text, _)), _) => {
                let text = if opt.def.target == Target::DisplayMode { opt.shown() } else { text.clone() };
                spans.push(span(VALUE_AT, text, Tone::Value));
                spans.push(span(WHEN_AT, "launcher", Tone::Fixed));
            }
            (None, Some(e)) => {
                spans.push(span(
                    VALUE_AT,
                    format!("< {} >", opt.text(pick(e))),
                    Tone::Value,
                ));
                let (w, t) = when_text(opt.when(s.live));
                spans.push(span(WHEN_AT, w, t));
            }
            (None, None) => {
                let value = if opt.def.target == Target::DisplayMode { opt.shown() } else { opt.text(opt.wanted) };
                spans.push(span(VALUE_AT, value, Tone::Value));
                let (w, t) = if !opt.def.works() {
                    ("no effect", Tone::Fixed)
                } else if live_prompts_row(opt.def) {
                    ("live", Tone::Now)
                } else {
                    when_text(opt.when(s.live))
                };
                spans.push(span(WHEN_AT, w, t));
            }
        }
        rows.push(row(
            if selected {
                Band::Selected
            } else {
                Band::Plain
            },
            spans,
        ));
    }
    rows.push(rule());
    let special_row = list.get(at).copied().filter(|&o| special(o));
    let clock_selected = list.get(at).and_then(|&o| clock_id(o));
    let selected = list.get(at).filter(|&&o| !special(o) && clock_id(o).is_none()).map(|&o| &s.opts[o]);
    let mut about = match (selected, special_row) {
        (Some(o), _) => wrap(o.def.about, (COLUMNS - 2) as usize),
        (None, Some(STYLE_ROW)) => wrap(
            "The look of this menu: the new one, or the classic text panel.",
            (COLUMNS - 2) as usize,
        ),
        (None, Some(EXPORT_ROW)) => wrap(
            &format!(
                "Writes every F10 setting to {} beside settings.ini and shows it in Explorer, so you can share it. Folders, paths and anything specific to this PC are left out.",
                share::FILE_NAME
            ),
            (COLUMNS - 2) as usize,
        ),
        (None, Some(_)) => wrap(
            "Reads an exported .ini chosen in the Windows dialog and applies it. Unknown keys are ignored; invalid values, folders and paths are skipped.",
            (COLUMNS - 2) as usize,
        ),
        (None, None) => clock_selected.map_or_else(Vec::new, |id| wrap(clock_about(id), (COLUMNS - 2) as usize)),
    };
    // A description longer than its rows ends in "..." on its last.
    if about.len() > ABOUT_ROWS {
        about.truncate(ABOUT_ROWS);
        if let Some(last) = about.last_mut() {
            last.truncate(last.floor_char_boundary((COLUMNS as usize - 6).min(last.len())));
            last.push_str(" ...");
        }
    }
    about.resize(ABOUT_ROWS, String::new());
    for line in about.into_iter().take(ABOUT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }
    let (effect, effect_tone, state_line) = match selected {
        None if special_row == Some(STYLE_ROW) => ("Takes effect at once.".to_owned(), Tone::Now, String::new()),
        None if clock_selected.is_some() => ("Takes effect at once.".to_owned(), Tone::Now, String::new()),
        None if special_row.is_some() => (
            share::phrase(
                "look.share.effect",
                "Most settings apply at once; the ones that wait for the next start are said after the import.",
            )
            .to_owned(),
            Tone::Now,
            String::new(),
        ),
        Some(o) => match (&o.env, super::env_var(o.def)) {
            (Some((text, _)), Some(var)) => (
                format!("Set by the launcher: {var}={text}. This menu and settings.ini do not change it while that is set; change it in the launcher."),
                Tone::Fixed,
                String::new(),
            ),
            _ if live_prompts_row(o.def) => (
                "LARP_PROMPTS=live: the prompts follow the device used last (key caps after a key or the mouse, PlayStation after a DualSense, Xbox after another pad). This row picks only the look before any input, at the next start.".to_owned(),
                Tone::Now,
                String::new(),
            ),
            _ if !o.def.works() => (
                "Not working yet: nothing in the game was found to read this value, so changing it does nothing.".to_owned(),
                Tone::Fixed,
                String::new(),
            ),
            _ => {
                let when = o.when(s.live);
                let tone = if matches!(when, When::Now | When::Reset) {
                    Tone::Now
                } else {
                    Tone::Later
                };
                let running = if o.wanted != o.running && !matches!(when, When::Now | When::Reset) {
                    format!("This run: {}.", o.text(o.running))
                } else {
                    super::ours_status(o.def.target)
                };
                (file::when(when), tone, running)
            }
        },
        None => (String::new(), Tone::Dim, String::new()),
    };
    let mut effect = wrap(&effect, (COLUMNS - 2) as usize);
    effect.resize(EFFECT_ROWS, String::new());
    for line in effect.into_iter().take(EFFECT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, effect_tone)]));
    }
    let line = s.menu.note.clone().unwrap_or(state_line);
    rows.push(row(Band::Plain, vec![span(1, line, Tone::Later)]));
    if s.manager.is_none() && selected.is_some_and(|o| o.def.target.in_block()) {
        let last = rows.len() - 1;
        rows[last] = row(
            Band::Plain,
            vec![span(
                1,
                "No hooks for this build: the title's settings are not changed.",
                Tone::Fixed,
            )],
        );
    }
    rows.push(rule());
    let hints = if menu_keys() && s.menu.edit.is_some() {
        "Left/Right choose   A/Enter set   B/Esc cancel   X/Bksp reset or undo"
    } else if s.menu.edit.is_some() {
        "Left/Right choose   A/Enter set   B/Esc cancel"
    } else if menu_keys() {
        "Up/Down move   Left/Right page   A/Enter edit   X/Bksp reset   B/Esc back"
    } else if crate::modules::gameinput::menu_shortcut() == Some(0x75) {
        "Up/Down move   Left/Right page   A/Enter change   B/Esc close   F6 hide"
    } else if crate::modules::gameinput::menu_shortcut().is_none() {
        "Up/Down move   Left/Right page   A/Enter change   B/Esc close"
    } else {
        "Up/Down move   Left/Right page   A/Enter change   B/Esc close   F10 hide"
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    overlay::show(Panel {
        columns: COLUMNS,
        rows,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reset_burst_waits_out_repeats_and_keeps_each_row_once() {
        let mut edits = ResetEdits::default();
        let t = Instant::now();
        assert!(!edits.ready(t, 0));
        edits.touch(3, t);
        assert!(!edits.ready(t + REPEAT_AFTER, RIGHT));
        edits.touch(3, t + REPEAT_AFTER);
        let next = t + REPEAT_AFTER + REPEAT_EVERY;
        edits.touch(4, next);
        edits.touch(3, next);
        assert!(!edits.ready(next, 0));
        assert!(!edits.ready(next + RESET_QUIET - Duration::from_millis(1), 0));
        assert!(edits.ready(next + RESET_QUIET, 0));
        assert_eq!(edits.drain(), vec![3, 4]);
        assert!(!edits.ready(next + RESET_QUIET, 0));
        edits.touch(7, next);
        assert_eq!(edits.drain(), vec![7]); // closing early
        assert!(edits.drain().is_empty());
    }

    #[test]
    fn returning_to_the_current_or_already_queued_value_needs_no_reset() {
        assert!(!changed_since_request(None, None, None));
        assert!(!changed_since_request(Some(2), Some(2), None));
        assert!(!changed_since_request(None, Some(1), Some(None)));
        assert!(!changed_since_request(Some(2), None, Some(Some(2))));
        assert!(changed_since_request(None, Some(2), None));
        assert!(changed_since_request(Some(1), Some(1), Some(Some(2))));
    }

    #[test]
    fn both_mouse_sliders_start_in_the_middle_and_stop_at_their_limits() {
        for key in ["mouse_speed", "mouse_aim_speed"] {
            let def = larp_game::settings::SETTINGS.iter().find(|s| s.key == key).unwrap();
            assert!(!def.target.in_block());
            let n = def.choices.len() + 1;
            let lower = step_choice(def, 0, n - 1, n);
            let upper = step_choice(def, 0, 1, n);
            assert_eq!(def.choices[lower - 1].text, "95%");
            assert_eq!(def.choices[upper - 1].text, "105%");
            assert_eq!(step_choice(def, upper, n - 1, n), 0);
            assert_eq!(step_choice(def, lower, 1, n), 0);
            assert_eq!(step_choice(def, n - 1, 1, n), n - 1);
            assert_eq!(step_choice(def, 1, n - 1, n), 1);
        }
    }

    #[test]
    fn reset_is_one_row_reversible_and_respects_launcher_values() {
        assert_eq!(reset_pick(1, Some(4), None, false), Some(None));
        assert_eq!(reset_pick(1, None, Some((1, 4)), false), Some(Some(4)));
        assert_eq!(reset_pick(2, None, Some((1, 4)), false), None);
        assert_eq!(reset_pick(1, None, None, false), None);
        assert_eq!(reset_pick(1, None, Some((1, 4)), true), None);
        assert_eq!(reset_pick(1, Some(1), None, true), None);
    }

    /// `LARP_MENU`: opt-in (off by default); only 1/on/true/yes enable F10.
    #[test]
    fn toggle_opens_only_when_enabled() {
        assert!(!enabled_of(None));
        assert!(!enabled_of(Some("")));
        assert!(!enabled_of(Some("0")));
        assert!(!enabled_of(Some("off")));
        assert!(!enabled_of(Some("false")));
        assert!(enabled_of(Some("1")));
        assert!(enabled_of(Some(" ON ")));
        assert!(enabled_of(Some("True")));
        assert!(enabled_of(Some("yes")));
        assert!(toggle_on(false, true));
        assert!(!toggle_on(false, false));
        assert!(toggle_on(true, false));
        assert!(toggle_on(true, true));
    }

    /// A stick direction on both sides of the close does not extend the swallow
    /// (larpcity 9b63489); a real arrow key still does.
    #[test]
    fn stick_direction_does_not_extend_the_swallow() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(10);
        let stick = Swallow::start(LEFT, 0, &[], t0);
        assert!(!stick.active(LEFT, 0, &[], t1));
        let arrow = Swallow::start(LEFT, 0, &[0x25], t0);
        assert!(arrow.active(LEFT, 0, &[0x25], t1));
        assert!(!arrow.active(LEFT, 0, &[], t1));
    }

    /// Live prompts as `apps/larp` reads `LARP_PROMPTS`.
    #[test]
    fn live_prompts_are_read_as_the_start_reads_them() {
        assert!(prompts_live_of(Some("live")));
        assert!(prompts_live_of(Some(" Follow ")));
        assert!(!prompts_live_of(Some("xbox")));
        assert!(!prompts_live_of(Some("playstation")));
        assert!(!prompts_live_of(None));
    }

    /// What closed the menu is kept from the title until it is let go, at
    /// most [`SWALLOW_MAX`]; other keys, other buttons and a stick's drift
    /// do not keep it (larpcity 2cf1ff7).
    #[test]
    fn closing_swallow_holds_only_what_closed_it_and_only_until_the_cap() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(20);
        // Closed by Esc or by a pad's B.
        let sw = Swallow::start(BACK, 0x8, &[0x1B], t0);
        assert!(sw.active(BACK, 0x8, &[0x1B], t1));
        assert!(sw.active(0, 0x8, &[], t1));
        assert!(sw.active(0, 0, &[0x1B], t1));
        // Once those are released, a movement key, another button or a
        // stick's drift (which is no button) must not keep the title's input off.
        assert!(!sw.active(0, 0, &[b'W'], t1));
        assert!(!sw.active(0, 0x4, &[], t1));
        assert!(!sw.active(0, 0, &[], t1));
        // A stuck key gives the title its input back at the cap.
        assert!(sw.active(BACK, 0x8, &[0x1B], t0 + Duration::from_millis(1_000)));
        assert!(!sw.active(BACK, 0x8, &[0x1B], t0 + SWALLOW_MAX));
    }

    /// A close chord stays swallowed while either button is held, so the
    /// other one does not leak into the title (larpcity 2cf1ff7).
    #[test]
    fn a_close_chord_holds_until_both_buttons_are_let_go() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(20);
        let sw = Swallow::start(TOGGLE, 0x1 | 0x2, &[], t0);
        assert!(sw.active(0, 0x2, &[], t1));
        assert!(!sw.active(0, 0, &[], t1));
    }

    /// The polls after a close keep the title's input off only while the
    /// closing input is held, then clear the swallow.
    #[test]
    fn after_the_import_dialog_the_keys_must_come_up_first() {
        let t0 = Instant::now();
        let until = t0 + DIALOG_RELEASE;
        // Enter still down: the wait starts over from now.
        let later = t0 + DIALOG_RELEASE * 2;
        assert_eq!(release_step(until, later, true), Some(later + DIALOG_RELEASE));
        // Nothing down but the time is not up (the focus may not be back yet).
        assert_eq!(release_step(until, t0 + Duration::from_millis(10), false), Some(until));
        // Up for the whole time: over.
        assert_eq!(release_step(until, until, false), None);
    }

    /// The polls after a close keep the title's input off only while the
    /// closing input is held, then clear the swallow.
    #[test]
    fn post_close_step_blocks_until_release_then_clears() {
        let t0 = Instant::now();
        let mut sw = Some(Swallow::start(TOGGLE, 0x3, &[0x79], t0));
        assert!(post_close_step(&mut sw, TOGGLE, 0x3, &[0x79], t0 + Duration::from_millis(50)));
        assert!(sw.is_some());
        assert!(!post_close_step(&mut sw, 0, 0, &[], t0 + Duration::from_millis(80)));
        assert!(sw.is_none());
        assert!(!post_close_step(&mut sw, 0, 0, &[b'W'], t0 + Duration::from_millis(100)));
    }
}
