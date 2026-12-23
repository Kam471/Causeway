//! PlayStation pads read straight from HID: the PS4's DualShock 4 (both
//! revisions and Sony's wireless adapter) and the PS5's DualSense and
//! DualSense Edge. They are not XInput devices, so without a remapper (Steam
//! Input, DS4Windows) XInput never lists them. Reports can be USB or
//! Bluetooth. A scan thread looks for new pads every [`SCAN`]; each pad has a
//! reader thread that keeps its latest state until the pad goes away, and
//! sends the pad the motor speeds the title last asked for. By default XInput
//! has priority over HID, since a remapper can present the same pad twice.
//!
//! `LARP_DS_TRIGGERS=1` also forwards the title's adaptive-trigger effects
//! to a DualSense (off by default). `LARP_DS_TRIGGER_RUMBLE=wall` (the older
//! `DARNER_DS_TRIGGER_RUMBLE` still works) plays the title's trigger rumble
//! as a firm wall instead of a vibration.
//!
//! `LARP_DS_NOTCH=1` (with `LARP_DS_TRIGGERS`) adds the PS5 build's R2
//! throttle notch in cars, and `LARP_DS_RUMBLE_CURVE=1` its split of the
//! title's single-strength rumble between the two motors; both only while
//! SDL has a DualSense open (`larp_loader::vehicle_notch`, `ps5_rumble`; off
//! by default). From larp-dilih 1.2.4 / 1.2.4.2 (RicerBoy/DropItLikeItsHot,
//! GPL-3.0), which carries them from larp-frontier RC1 and larp 1.2.0
//! (lobomfz/VIctory-xmem#273, first in Darner).
//!
//! With `LARP_DS_HAPTICS=1` (the audio-haptics path in `super::haptics`),
//! SDL keeps reading the pad but the DualSense's motors are written through
//! an output-only second HID handle (`host::start_sink`): SDL's own rumble
//! packet sets the pad's "disable audio haptics" bit, which would silence the
//! haptics channel while it plays. The reader backend above is not started on
//! that path; replacing SDL's input with it is a later step.
//!
//! The DualShock 4 reading and the rumble reports (both pads, with the CRC
//! that Bluetooth output reports carry) are ported from
//! FrancescoGelosoEterea/VIscosity, commit d8db7a0 (`gameinput/hid.rs`, by
//! marquezini), GPL-3.0 like this crate. Its report layouts are the ones
//! Linux's `hid-playstation` and `hid-sony` drivers read and write. This
//! reader opens Sony's pads only; other HID pads are [`super::generic`]'s.

use super::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

const SONY: u16 = 0x054C;
/// The DualShock 4 wireless adapter: a USB device that sends the USB
/// reports of the pad paired with it, and reports while no pad is.
const DONGLE: u16 = 0x0BA0;

/// The pads we read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sony {
    DualShock4,
    DualSense,
}

impl Sony {
    /// The pad with this vendor and product id, `None` for anything else.
    pub(super) fn of(vendor: u16, product: u16) -> Option<Sony> {
        match (vendor, product) {
            // Both revisions, and the wireless adapter.
            (SONY, 0x05C4 | 0x09CC | DONGLE) => Some(Sony::DualShock4),
            // DualSense and DualSense Edge.
            (SONY, 0x0CE6 | 0x0DF2) => Some(Sony::DualSense),
            _ => None,
        }
    }

    /// The calibration feature report: asking for it switches a pad on
    /// Bluetooth from its short reports to the full ones.
    #[cfg(windows)]
    fn full_reports_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x02,
            Sony::DualSense => 0x05,
        }
    }

    /// The feature report with the pad's Bluetooth address at 1..7: the
    /// DualSense's on both transports, the DualShock 4's over USB only.
    #[cfg(windows)]
    fn pairing_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x12,
            Sony::DualSense => 0x09,
        }
    }

    #[cfg(windows)]
    fn name(self) -> &'static str {
        match self {
            Sony::DualShock4 => "DualShock 4",
            Sony::DualSense => "DualSense",
        }
    }
}

/// A DualSense or DualSense Edge, by vendor and product id.
pub(super) fn is_dualsense(vendor: u16, product: u16) -> bool {
    Sony::of(vendor, product) == Some(Sony::DualSense)
}

/// A DualShock 4 or a DualSense (or the DualShock 4's adapter), by vendor
/// and product id: its presses pick PlayStation prompts.
pub(super) fn is_playstation(vendor: u16, product: u16) -> bool {
    Sony::of(vendor, product).is_some()
}

/// One DualSense adaptive-trigger effect: the eleven bytes Sony's output
/// report carries (mode, then ten parameters).
pub(super) type Trigger = [u8; 11];

/// The latest effect on each trigger. Zero mode means no active effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Triggers {
    pub left: Trigger,
    pub right: Trigger,
}

/// Real adaptive-trigger & lightbar presets as the title's PlayStation version sets them
/// (its control settings), for the 1.0.2.1 build.
pub(super) mod title_presets {
    use super::{Trigger, encode_multi_position};

    /// 10-zone `Strength` curves (`0` = disabled, `1..=8` = resistance level).
    pub const RIFLE_SHOTGUN_SNIPER: [u8; 10] = [1, 1, 1, 1, 1, 1, 1, 2, 2, 1];
    pub const VEH_BRAKE_HEAVY: [u8; 10] = [0, 0, 0, 2, 3, 5, 5, 3, 2, 2];

    /// Lightbar RGB colors from `<Category>lightEffects</Category>`.
    pub const LIGHTBAR_MAGENTA: [u8; 3] = [0xF3, 0x30, 0xD9];
    pub const LIGHTBAR_RED: [u8; 3] = [0xFF, 0x00, 0x00];
    pub const LIGHTBAR_AMBER: [u8; 3] = [0x94, 0x4F, 0x00];
    pub const LIGHTBAR_WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];

    pub fn resistance(strengths: [u8; 10]) -> Trigger {
        encode_multi_position(0x21, strengths, 0)
    }
}

/// `LARP_DS_TRIGGERS=1`: forward the title's DualSense effects & trigger rumble.
/// `LARP_DS_TRIGGERS=2`: fixed strong feedback test on both triggers.
/// `LARP_DS_TRIGGERS=3`: the title's PlayStation preset demo (left = brake curve, right = rifle break).
pub(super) fn enabled() -> bool {
    static ENABLED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        matches!(
            std::env::var("LARP_DS_TRIGGERS").as_deref(),
            Ok("1" | "2" | "3")
        )
    });
    *ENABLED
}

fn trigger_mode_override() -> Option<&'static str> {
    static MODE: std::sync::LazyLock<Option<&'static str>> = std::sync::LazyLock::new(|| {
        match std::env::var("LARP_DS_TRIGGERS").as_deref() {
            Ok("2") => Some("2"),
            Ok("3") => Some("3"),
            _ => None,
        }
    });
    *MODE
}

/// The adaptive triggers' strength in percent: `LARP_DS_TRIGGER_STRENGTH`
/// (`100%`, `75`, `50%`, `25`); full when unset or not a number.
pub(super) fn strength() -> u8 {
    static STRENGTH: std::sync::LazyLock<u8> = std::sync::LazyLock::new(|| {
        parse_strength(std::env::var("LARP_DS_TRIGGER_STRENGTH").ok().as_deref())
    });
    *STRENGTH
}

fn parse_strength(given: Option<&str>) -> u8 {
    given
        .and_then(|v| v.trim().trim_end_matches('%').trim().parse::<u8>().ok())
        .map_or(100, |p| p.clamp(10, 100))
}

/// Optional DualSense lightbar override via `LARP_DS_LIGHTBAR`
/// (`#RRGGBB`, `RRGGBB`, `red`, `amber`, `magenta`, `white`).
pub(super) fn configured_lightbar() -> Option<[u8; 3]> {
    static LIGHTBAR: std::sync::LazyLock<Option<[u8; 3]>> = std::sync::LazyLock::new(|| {
        let raw = std::env::var("LARP_DS_LIGHTBAR").ok()?;
        parse_lightbar_color(&raw)
    });
    *LIGHTBAR
}

fn parse_lightbar_color(raw: &str) -> Option<[u8; 3]> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("off") {
        return Some([0, 0, 0]);
    }
    if s.eq_ignore_ascii_case("blue") {
        return Some(LIGHTBAR_DEFAULT);
    }
    if s.eq_ignore_ascii_case("red") {
        return Some(title_presets::LIGHTBAR_RED);
    }
    if s.eq_ignore_ascii_case("amber") || s.eq_ignore_ascii_case("orange") {
        return Some(title_presets::LIGHTBAR_AMBER);
    }
    if s.eq_ignore_ascii_case("magenta") || s.eq_ignore_ascii_case("pink") {
        return Some(title_presets::LIGHTBAR_MAGENTA);
    }
    if s.eq_ignore_ascii_case("white") {
        return Some(title_presets::LIGHTBAR_WHITE);
    }
    let hex = s.strip_prefix('#').unwrap_or(s);
    // Six ASCII hex digits, and nothing else: a six-byte value holding a
    // longer character (a pasted zero-width space, a euro sign) passed the
    // length check and then panicked on the slice below (larpcity d6fd79f).
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

/// `LARP_DS_TOUCHPAD`: the touchpad click is View (on unless `0`).
pub(super) fn touchpad_view() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        !std::env::var("LARP_DS_TOUCHPAD").is_ok_and(|v| {
            let v = v.trim();
            v == "0" || v.eq_ignore_ascii_case("off")
        })
    });
    *ON
}

/// `LARP_DS_PLAYER_INDEX`: each pad that opens gets its slot as SDL's
/// player index, which lights the DualSense's player LEDs (on unless `0`).
pub(super) fn player_index() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        !std::env::var("LARP_DS_PLAYER_INDEX").is_ok_and(|v| {
            let v = v.trim();
            v == "0" || v.eq_ignore_ascii_case("off")
        })
    });
    *ON
}

/// The colour the F10 row picked this run: `None` nothing picked yet (the
/// environment's, then the title's), `Some(None)` "dynamic" (the title's) and
/// `Some(Some(rgb))` a fixed colour (larpcity 32fbe23).
static LIVE_LIGHTBAR: std::sync::Mutex<Option<Option<[u8; 3]>>> = std::sync::Mutex::new(None);

/// The light bar as the F10 row just picked it: `None` or `"dynamic"` gives
/// it back to the title (and `LARP_DS_LIGHTBAR`).
pub(super) fn set_live_lightbar(spec: Option<&str>) {
    let parsed = spec.and_then(|s| {
        let s = s.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("dynamic") {
            None
        } else {
            parse_lightbar_color(s)
        }
    });
    if parsed.is_none() {
        let mut title = TITLE_LIGHTBAR
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if title.is_none() {
            // The pad's own PlayStation blue, as the PS5 build starts.
            *title = Some(LIGHTBAR_DEFAULT);
        }
    }
    *LIVE_LIGHTBAR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(parsed);
}

/// The F10 row back at its default: the environment's colour again, else the
/// title's own.
pub(super) fn clear_live_lightbar() {
    *LIVE_LIGHTBAR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

/// The light bar colour: the F10 row's when it picked one, else
/// `LARP_DS_LIGHTBAR`'s if set, else the title's own last one (only captured
/// with `LARP_DS_LIGHTBAR_TITLE=1`).
pub(super) fn lightbar() -> Option<[u8; 3]> {
    let live = *LIVE_LIGHTBAR.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match live {
        Some(Some(rgb)) => Some(rgb),
        Some(None) => title_lightbar(),
        None => configured_lightbar().or_else(title_lightbar),
    }
}

/// `LARP_DS_LIGHTBAR_TITLE=1`: the light bar follows the title's own colour
/// and changes with it (police lights and the like, as the PS5 build shows
/// them). The colour comes from the pad apply hook (`install_hook`), so it
/// needs `LARP_DS_TRIGGERS=1` too. Off by default: the one colour at connect.
pub(super) fn lightbar_title() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        matches!(
            std::env::var("LARP_DS_LIGHTBAR_TITLE")
                .as_deref()
                .map(str::trim),
            Ok("1" | "on")
        )
    });
    *ON
}

/// The colour the PS5 build puts back with a type 2 effect on the light bar.
const LIGHTBAR_DEFAULT: [u8; 3] = [0, 0, 0x40];

/// The light bar colour the title's own effects asked for last (target 4 of
/// its effect objects). `None` until the title sends one, and always without
/// `LARP_DS_LIGHTBAR_TITLE`. From LarpCeption (larpalpatin/LarpCeption
/// v1.2.0-rea-super2, GPL-3.0, `TITLE_LIGHTBAR`), which has it from larp
/// 1.2.0 and lobomfz/VIctory-xmem#273 (`pad_effects.rs`).
static TITLE_LIGHTBAR: std::sync::Mutex<Option<[u8; 3]>> = std::sync::Mutex::new(None);

fn title_lightbar() -> Option<[u8; 3]> {
    *TITLE_LIGHTBAR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A light bar effect's colour: type 1 carries it in the first three value
/// bytes (`+0x10`), type 2 puts the default back; another type says nothing.
#[cfg(any(windows, test))]
fn lightbar_effect(ty: i32, values: [u8; 16]) -> Option<[u8; 3]> {
    match ty {
        1 => Some([values[0], values[1], values[2]]),
        2 => Some(LIGHTBAR_DEFAULT),
        _ => None,
    }
}

/// SDL may see a new wireless pad while a stale USB handle still looks
/// open. Ask the output thread to re-enumerate, even without rumble.
pub(super) fn note_dualsense() {
    #[cfg(windows)]
    if super::haptics::bluetooth_enabled() {
        host::REFRESH_OUTPUT.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// `LARP_DS_TRIGGERS` is on.
pub(super) fn triggers_on() -> bool {
    enabled()
}

/// `LARP_DS_HAPTICS=1`: audio haptics owns the pad's channels 3/4, so the
/// DualSense's motors must not go through SDL: its rumble packets set the
/// pad's "disable audio haptics" bit (`ucEnableBits1 |= 0x02`).
pub(super) fn audio_haptics() -> bool {
    // Hooked, not merely playing: the link is opened once per run.
    super::haptics::is_hooked()
}

/// Starts the output-only DualSense HID link used for rumble while audio
/// haptics is on; SDL keeps the input handle.
pub(super) fn start_native_rumble() {
    #[cfg(windows)]
    host::start_sink();
}

/// Stops the native rumble link before the process ends.
pub(super) fn stop_native_rumble() {
    #[cfg(windows)]
    host::stop_sink();
}

/// Sets the native rumble link's motors; `false` when it is not open, and the
/// caller falls back to SDL (documented risk: that packet disables audio
/// haptics until the next native report).
pub(super) fn native_rumble(low: u16, high: u16) -> bool {
    #[cfg(windows)]
    {
        host::sink_rumble(low, high)
    }
    #[cfg(not(windows))]
    {
        let _ = (low, high);
        false
    }
}

/// `LARP_DS_HID_RETRY`: the native HID output loop counts a report as sent
/// only once the write succeeded, so a failed write (a motor stop, a trigger
/// release) is tried again on the next pass. On unless `0` or `off`.
/// From larp-duelsense d59d17f (iPrintScreen).
pub(super) fn hid_retry() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        !std::env::var("LARP_DS_HID_RETRY").is_ok_and(|v| {
            let v = v.trim();
            v == "0" || v.eq_ignore_ascii_case("off")
        })
    });
    *ON
}

pub(super) fn release_retry() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_DS_RELEASE_RETRY"))
}

/// A normal output report has a next pass on which the native reader can
/// try a failed write again. Its opening and closing reset reports don't.
/// Keep the same handle, event and exact packet for a single extra attempt.
/// A write of either kind must have completed or been cancelled and joined
/// before another can start. See the write_checked in host.
#[cfg(any(windows, test))]
fn send_trigger_reset(retry: bool, packet: &[u8], mut write: impl FnMut(&[u8]) -> bool) -> bool {
    write(packet) || (retry && write(packet))
}

#[cfg(any(windows, test))]
fn reset_complete(retry: bool, sent: u32, expected: usize) -> bool {
    !retry || sent as usize == expected
}

/// `LARP_DS_PLAYER_LED`: the native HID output loop lights the DualSense's
/// centre player LED (Player 1) while the game runs and clears it on release.
/// On unless `0` or `off`. From larp-duelsense d59d17f (iPrintScreen).
pub(super) fn player_led() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        !std::env::var("LARP_DS_PLAYER_LED").is_ok_and(|v| {
            let v = v.trim();
            v == "0" || v.eq_ignore_ascii_case("off")
        })
    });
    *ON
}

/// The lifecycle fixes are on unless `LARP_DS_LIFECYCLE=0`.
pub(super) fn lifecycle() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        !std::env::var("LARP_DS_LIFECYCLE").is_ok_and(|v| {
            let v = v.trim();
            v == "0" || v.eq_ignore_ascii_case("off")
        })
    });
    *ON
}

/// A strong vibration on both triggers: full force on every zone. It stays
/// until the process ends, so a pad that takes it is easy to tell from one
/// that does not.
fn test_effect() -> Triggers {
    Triggers {
        left: zone_effect(0x21, 7, 0),
        right: zone_effect(0x21, 7, 0),
    }
}

/// Sends real the title's own PlayStation presets (left = heavy brake curve, right = rifle break).
fn title_demo_effect() -> Triggers {
    Triggers {
        left: title_presets::resistance(title_presets::VEH_BRAKE_HEAVY),
        right: title_presets::resistance(title_presets::RIFLE_SHOTGUN_SNIPER),
    }
}

/// Cleanly disables an adaptive trigger motor (DualSense mode `0x05`).
pub(super) const fn effect_off() -> Trigger {
    [0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}

/// Encodes a 10-zone `Strength` array (`0` = zone inactive, `1..=8` = force)
/// into DualSense's 11-byte multi-position payload (`0x21` Feedback,
/// `0x25` Weapon, or `0x26` Vibration with `frequency_hz` at byte 9).
pub(super) fn encode_multi_position(mode: u8, strengths: [u8; 10], frequency_hz: u8) -> Trigger {
    let mut effect = [0u8; 11];
    let mut mask = 0u16;
    let mut packed = 0u32;
    for (zone, &strength) in strengths.iter().enumerate() {
        if strength == 0 {
            continue;
        }
        mask |= 1u16 << zone;
        let force = u32::from(strength.min(8) - 1);
        packed |= force << (3 * zone);
    }
    if mask == 0 {
        return effect_off();
    }
    effect[0] = mode;
    effect[1] = (mask & 0xFF) as u8;
    effect[2] = ((mask >> 8) & 0x03) as u8;
    effect[3..7].copy_from_slice(&packed.to_le_bytes());
    effect[9] = frequency_hz;
    effect
}

/// Sony's uniform zone-bitmask form across all 10 zones (`force` in `0..=7`).
fn zone_effect(mode: u8, force: u8, frequency: u8) -> Trigger {
    let mut effect = [0u8; 11];
    effect[0] = mode;
    effect[1] = 0xFF; // zones 0..7
    effect[2] = 0x03; // zones 8..9
    let force = u32::from(force.min(7));
    let mut bits = 0u32;
    for zone in 0..10 {
        bits |= force << (3 * zone);
    }
    effect[3..7].copy_from_slice(&bits.to_le_bytes());
    effect[9] = frequency;
    effect
}

#[cfg(test)]
fn param_to_zone(pos: f32) -> usize {
    (pos.clamp(0.0, 1.0) * 9.0).round() as usize
}

#[cfg(test)]
fn param_to_strength(val: f32) -> u8 {
    if val <= 0.0 {
        0
    } else {
        (val.clamp(0.0, 1.0) * 7.0).round() as u8 + 1
    }
}

/// Encodes a range-based feedback/weapon/vibration effect using `start..=end`.
#[cfg(test)]
fn range_effect(mode: u8, start_pos: f32, end_pos: f32, strength: f32, frequency: u8) -> Trigger {
    let start = param_to_zone(start_pos);
    let end = param_to_zone(end_pos).max(start);
    let force = param_to_strength(strength);
    if force == 0 {
        return if mode == 0x26 {
            zone_effect(0x26, 0, frequency)
        } else {
            effect_off()
        };
    }
    let mut strengths = [0u8; 10];
    for s in &mut strengths[start..=end] {
        *s = force;
    }
    encode_multi_position(mode, strengths, frequency)
}

/// Encodes a linear slope across `start_pos..=end_pos` into 10-zone `0x21`.
#[cfg(test)]
fn slope_effect(start_pos: f32, end_pos: f32, strength: f32) -> Trigger {
    let start = param_to_zone(start_pos);
    let end = param_to_zone(end_pos).max(start);
    let peak = param_to_strength(strength);
    if peak == 0 {
        return effect_off();
    }
    let span = (end - start).max(1) as f32;
    let mut strengths = [0u8; 10];
    for (idx, z) in (start..=end).enumerate() {
        let t = idx as f32 / span;
        let val = (1.0 + t * f32::from(peak - 1)).round() as u8;
        strengths[z] = val.clamp(1, 8);
    }
    encode_multi_position(0x21, strengths, 0)
}

static HOOKED: std::sync::Mutex<Triggers> = std::sync::Mutex::new(Triggers {
    left: [0; 11],
    right: [0; 11],
});
static LEVELS: std::sync::Mutex<Triggers> = std::sync::Mutex::new(Triggers {
    left: [0; 11],
    right: [0; 11],
});
/// Both triggers released.
const RELEASED_TRIGGERS: Triggers = Triggers {
    left: effect_off(),
    right: effect_off(),
};
/// The game is ending: both triggers released from now on.
static RELEASED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Set by `super::sdl` once it sent the release to the pads.
pub(super) static RELEASE_SENT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(super) fn released() -> bool {
    RELEASED.load(std::sync::atomic::Ordering::Acquire)
}

/// Before the process ends: release the triggers, waiting a little for
/// SDL's thread to send the packet (a trigger left with an effect keeps it
/// until the pad is switched off).
pub(super) fn end() {
    if !triggers_on() {
        return;
    }
    RELEASED.store(true, std::sync::atomic::Ordering::Release);
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(200);
    while !RELEASE_SENT.load(std::sync::atomic::Ordering::Acquire)
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
}

fn lock_triggers(slot: &'static std::sync::Mutex<Triggers>) -> Triggers {
    *slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The effects to send: the title's own effects (from the hook) when it
/// built any this frame, otherwise the trigger levels GameInput's
/// `SetRumble` carries.
pub(super) fn triggers() -> Triggers {
    if released() || super::focus::background() {
        return RELEASED_TRIGGERS;
    }
    match trigger_mode_override() {
        Some("2") => return test_effect(),
        Some("3") => return title_demo_effect(),
        _ => {}
    }
    per_trigger(lock_triggers(&HOOKED), lock_triggers(&LEVELS))
}

/// Each trigger's effect: the title's own (from the hook) when it has one on
/// that trigger, else the level `SetRumble` carries for it. The title keeps
/// an effect until it changes or releases it, so an effect on one trigger
/// must not hide the other trigger's level.
fn per_trigger(built: Triggers, levels: Triggers) -> Triggers {
    let pick = |own: Trigger, level: Trigger| if own[0] != 0 { own } else { level };
    Triggers {
        left: pick(built.left, levels.left),
        right: pick(built.right, levels.right),
    }
}

/// Resolves the hardware report triggers from the previous sent state and the
/// newly desired state: if a previously active trigger (`mode != 0 && mode != 0x05`)
/// drops to zero, emit `effect_off()` (`0x05`) so the hardware releases it.
pub(super) fn resolve_trigger_transition(sent: Triggers, wanted: Triggers) -> Triggers {
    let transition = |prev: Trigger, next: Trigger| -> Trigger {
        if next[0] != 0 {
            next
        } else if prev[0] != 0 && prev[0] != 0x05 {
            effect_off()
        } else {
            [0u8; 11]
        }
    };
    Triggers {
        left: transition(sent.left, wanted.left),
        right: transition(sent.right, wanted.right),
    }
}

/// The length of the effects part of the DualSense's output report (SDL's
/// `DS5EffectsState_t`): what `SDL_SendGamepadEffect` takes for this pad.
pub(super) const EFFECTS_LEN: usize = 47;

/// The effects part that sets the triggers that carry an effect (enable
/// bits `0x04` right, `0x08` left, the effects at 10 and 21) and leaves the
/// rest (motors, lights) as it is; `None` when neither carries one.
pub(super) fn effects_packet(triggers: Triggers) -> Option<[u8; EFFECTS_LEN]> {
    let mut packet = [0u8; EFFECTS_LEN];
    if triggers.right[0] != 0 {
        packet[0] |= 0x04;
        packet[10..21].copy_from_slice(&triggers.right);
    }
    if triggers.left[0] != 0 {
        packet[0] |= 0x08;
        packet[21..32].copy_from_slice(&triggers.left);
    }
    (packet[0] != 0).then_some(packet)
}

/// Stands for an effect we did not send: a DualSense just opened may still
/// hold one from an earlier run that ended before it released it. Never
/// sent: [`resolve_trigger_transition`] turns it into a release.
pub(super) const UNKNOWN_TRIGGERS: Triggers = Triggers {
    left: [0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    right: [0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
};

/// The title's trigger levels from `SetRumble` (`params[2]`, `params[3]`).
pub(super) fn set_levels(left: f32, right: f32) {
    let mut levels = LEVELS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *levels = Triggers {
        left: vibration(left),
        right: vibration(right),
    };
}

/// The trigger rumble style the F10 row picked: `None` follows
/// `LARP_DS_TRIGGER_RUMBLE`.
const STYLE_FOLLOW: u8 = 0;
const STYLE_RUMBLE: u8 = 1;
const STYLE_WALL: u8 = 2;
static RUMBLE_STYLE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(STYLE_FOLLOW);

/// The F10 row's trigger rumble style: `Some(true)` the rigid wall, `Some(false)`
/// the vibration with a frequency, `None` the environment's.
pub(super) fn set_trigger_rumble_style(wall: Option<bool>) {
    RUMBLE_STYLE.store(
        match wall {
            None => STYLE_FOLLOW,
            Some(false) => STYLE_RUMBLE,
            Some(true) => STYLE_WALL,
        },
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// `LARP_DS_TRIGGER_RUMBLE=wall`, else `DARNER_DS_TRIGGER_RUMBLE=wall` (the
/// name this build read before), read once rather than on every `SetRumble`;
/// the F10 row wins over both.
fn trigger_rumble_wall() -> bool {
    match RUMBLE_STYLE.load(std::sync::atomic::Ordering::Relaxed) {
        STYLE_WALL => true,
        STYLE_RUMBLE => false,
        _ => {
            static WALL: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
                std::env::var("LARP_DS_TRIGGER_RUMBLE")
                    .or_else(|_| std::env::var("DARNER_DS_TRIGGER_RUMBLE"))
                    .is_ok_and(|v| v.trim().eq_ignore_ascii_case("wall"))
            });
            *WALL
        }
    }
}

/// Maps a scalar trigger rumble level (`0.0..=1.0`) to DualSense adaptive-trigger
/// vibration (`0x26`) with dynamic frequency (`28..=80` Hz), or `0x21` rigid wall
/// when `LARP_DS_TRIGGER_RUMBLE=wall`.
fn vibration(level: f32) -> Trigger {
    vibration_as(level, trigger_rumble_wall(), lifecycle())
}

/// [`vibration`] with its switches given. `floor` (on with the lifecycle
/// fixes, `LARP_DS_LIFECYCLE`, so `0` restores the old payload): a level that
/// rounds to force 0 is no effect, never the all-zones payload with packed
/// force 0, which the pad plays as its lowest step (resistance level 1 as a
/// wall) for as long as the title holds such a level; a held effect is then
/// released by [`resolve_trigger_transition`]. Upstream larp #875, as larp
/// 1.2.0 and LarpCeption (larpalpatin/LarpCeption v1.2.0-rea-super2,
/// GPL-3.0, `vibration_for_mode`) carry it.
fn vibration_as(level: f32, wall: bool, floor: bool) -> Trigger {
    if level <= 0.0 {
        return [0u8; 11];
    }
    let clamped = level.clamp(0.0, 1.0);
    let force = (clamped * 7.0).round() as u8;
    if floor && force == 0 {
        return [0u8; 11];
    }
    if wall {
        zone_effect(0x21, force, 0)
    } else {
        let freq = (28.0 + clamped * 52.0).round() as u8;
        zone_effect(0x26, force, freq)
    }
}

// The title's effect type is the DualSense mode for the low values (3 slope,
// 4 vibration, 6 weapon); the high ones are its own enum and go to the modes
// the PS5 dispatcher uses for them. 10 is a vibration strength the original
// method still applies, so it is left alone here.
#[cfg(test)]
fn trigger_mode(ty: i32) -> u8 {
    match ty {
        1 => 0x01,
        3 => 0x03,
        4 => 0x04,
        5 => 0x05,
        6 => 0x06,
        7 => 0x21,  // feedback
        8 => 0x08,
        9 => 0x09,
        11 => 0x0b,
        59 => 0x25, // bow
        68 => 0x26, // galloping
        79 => 0x21, // feedback
        _ => 0,
    }
}

#[cfg(test)]
fn effect(ty: i32, params: [f32; 3]) -> Trigger {
    let start = params[0];
    let end = if params[1] > 0.0 { params[1] } else { 1.0 };
    let strength = params[2];
    match trigger_mode(ty) {
        0 | 0x12 => [0u8; 11],
        0x05 => effect_off(),
        0x03 => slope_effect(start, end, strength),
        0x04 | 0x26 => {
            let freq = if params[1] > 1.0 {
                params[1].clamp(1.0, 250.0).round() as u8
            } else {
                0x40
            };
            range_effect(0x26, start, 1.0, strength, freq)
        }
        0x06 | 0x25 => range_effect(0x25, start, end, strength, 0),
        _ => range_effect(0x21, start, end, strength, 0),
    }
}

/// `LARP_DS_NOTCH=1`: the PS5 build's R2 throttle notch in cars (one bump at
/// 70% of the pull), run after the title's vehicle trigger producer
/// (`larp_loader::vehicle_notch`). It reaches the pad as one of the title's
/// trigger effects, so it needs `LARP_DS_TRIGGERS` too. Off unless `1`.
fn notch_on() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        matches!(
            std::env::var("LARP_DS_NOTCH").as_deref().map(str::trim),
            Ok("1")
        )
    });
    *ON
}

/// `LARP_DS_RUMBLE_CURVE=1`: the title's single-strength rumble is split
/// between the two motors as the PS5 build splits it for a DualSense
/// (`larp_loader::ps5_rumble`), not as the Xbox build does. Off unless `1`.
fn rumble_curve_on() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        matches!(
            std::env::var("LARP_DS_RUMBLE_CURVE").as_deref().map(str::trim),
            Ok("1")
        )
    });
    *ON
}

/// SDL's reader has a DualSense open ([`dualsense_open`]).
static DUALSENSE_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// SDL's reader says each tick whether it has a DualSense open. The R2 notch
/// and the PS5 rumble curve wait in standby until it has one, at the start or
/// later (a pad plugged in later, or a Bluetooth pad that wakes late: larp-dilih
/// 1.2.4.2, its #239), and go back to standby when the last one goes.
pub(super) fn dualsense_open(open: bool) {
    use std::sync::atomic::Ordering;
    if DUALSENSE_OPEN.swap(open, Ordering::AcqRel) == open {
        return;
    }
    sync_ps5_hooks();
    if notch_on() || rumble_curve_on() {
        let notch = notch_on() && enabled();
        let rumble_curve = rumble_curve_on();
        tracing::info!(
            notch,
            rumble_curve,
            "DualSense {}: the PS5 R2 notch and rumble curve {}",
            if open { "open" } else { "gone" },
            if open { "on (as switched)" } else { "in standby" }
        );
    }
}

/// Turns the R2 notch and the PS5 rumble curve on or off: each only with its
/// switch and while SDL has a DualSense open. Before their hooks are placed
/// this only sets their flags; a hook that was not placed is never called.
fn sync_ps5_hooks() {
    let open = DUALSENSE_OPEN.load(std::sync::atomic::Ordering::Acquire);
    larp_loader::vehicle_notch::set_active(open && notch_on() && enabled());
    larp_loader::ps5_rumble::set_active(open && rumble_curve_on());
}

/// Places the PS5 rumble curve's hook, in standby until a DualSense is open
/// (`LARP_DS_RUMBLE_CURVE=1`; it does not need `LARP_DS_TRIGGERS`).
#[cfg(windows)]
fn install_rumble_curve() {
    if !rumble_curve_on() {
        return;
    }
    let Some(base) = crate::runtime::main_image() else {
        return;
    };
    // SAFETY: the mapped title image, before its code runs (from
    // [`install_hook`], before the title's threads start).
    unsafe { larp_loader::ps5_rumble::install(base, IMAGE_MAX, false) };
    // SDL's reader may have opened a DualSense while the hook was placed.
    sync_ps5_hooks();
}

// The pad apply's places and the image's size: title data (`larp_title`).
larp_title::items!("crates-larp-hle-src-modules-gameinput-playstation");

/// Points the title's pad apply at [`apply_hook`], which forwards the effects
/// it builds and then runs the original. Only with `LARP_DS_TRIGGERS=1`,
/// and only when the slot still holds the expected function.
#[cfg(windows)]
pub(super) fn install_hook() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    install_rumble_curve();
    if !enabled() {
        return;
    }
    let Some(base) = crate::runtime::main_image() else {
        return;
    };
    let slot = (base + APPLY_SLOT_RVA) as *mut usize;
    let original = base + APPLY_RVA;
    // SAFETY: the slot is in the mapped image's read-only data.
    if unsafe { std::ptr::read_volatile(slot) } != original {
        tracing::debug!("adaptive triggers: the pad apply slot is not this build's");
        return;
    }
    let mut old = 0;
    // SAFETY: the slot is inside the mapped image.
    if unsafe {
        VirtualProtect(
            slot.cast(),
            std::mem::size_of::<usize>(),
            PAGE_READWRITE,
            &mut old,
        )
    } == 0
    {
        tracing::warn!("adaptive triggers: could not make the pad apply slot writable");
        return;
    }
    // SAFETY: writable now, and the original is called before it is replaced.
    unsafe { std::ptr::write_volatile(slot, apply_hook as *const () as usize) };
    // SAFETY: restore the page's protection.
    unsafe {
        VirtualProtect(
            slot.cast(),
            std::mem::size_of::<usize>(),
            old,
            &mut old,
        )
    };
    ORIGINAL.store(original, std::sync::atomic::Ordering::Release);
    tracing::info!(strength = strength(), "adaptive triggers: forwarding the title's DualSense effects");
    if notch_on() {
        let log = std::env::var("LARP_PAD_EFFECTS_LOG").is_ok_and(|v| v.trim() == "1");
        // SAFETY: the mapped title image, before its code runs.
        unsafe { larp_loader::vehicle_notch::install(base, IMAGE_MAX, log, false) };
        // SDL's reader may have opened a DualSense while the hook was placed.
        sync_ps5_hooks();
    }
}

#[cfg(windows)]
static ORIGINAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(windows)]
unsafe extern "system" fn apply_hook(
    pad: *mut std::ffi::c_void,
    list: *const std::ffi::c_void,
) -> u8 {
    use std::sync::atomic::Ordering;
    // The R2 notch reads the right trigger from the pad object.
    if notch_on() {
        larp_loader::vehicle_notch::set_pad(pad as usize);
    }
    let original = ORIGINAL.load(Ordering::Acquire);
    if original == 0 {
        return 0;
    }
    // SAFETY: the slot held this function until [`install_hook`] replaced it.
    let original: unsafe extern "system" fn(*mut std::ffi::c_void, *const std::ffi::c_void) -> u8 =
        unsafe { std::mem::transmute(original) };
    // SAFETY: forwarded from the title's call.
    let result = unsafe { original(pad, list) };
    if let Some(base) = crate::runtime::main_image() {
        // SAFETY: the list is the title's, and `capture` checks every pointer.
        unsafe { capture(base, list) };
    }
    result
}

/// Reads the effect objects the title built and keeps the last one of each
/// trigger. The list is `{ pointer, count }` at `list`.
///
/// The title sends an effect when it changes, not every frame: a trigger
/// keeps its effect until the title sends another or releases it. So this
/// starts from the state it kept and an apply that omits a trigger leaves
/// it alone (as Darner's PS5 capture does); the SDL-era capture here used to
/// reset both triggers on every apply that did not name one.
#[cfg(windows)]
unsafe fn capture(base: usize, list: *const std::ffi::c_void) {
    if list.is_null() {
        return;
    }
    // SAFETY: the title passes this layout.
    let objects =
        unsafe { std::ptr::read_unaligned(list.cast::<*const *const std::ffi::c_void>()) };
    let count = unsafe { std::ptr::read_unaligned((list as *const u8).add(8).cast::<u32>()) };
    if objects.is_null() || count == 0 || count > 64 {
        return;
    }
    let in_image = |address: usize, size: usize| {
        address >= base && address.saturating_add(size) <= base.saturating_add(IMAGE_MAX)
    };
    let mut found = lock_triggers(&HOOKED);
    for index in 0..count as usize {
        // SAFETY: checked pointer array.
        let object = unsafe { std::ptr::read_unaligned(objects.add(index)) };
        // The objects are heap allocations; only their vtable and getter
        // have to be in the title image.
        if object.is_null() {
            continue;
        }
        // SAFETY: the object starts with its vtable.
        let vtable = unsafe { std::ptr::read_unaligned(object.cast::<usize>()) };
        if !in_image(vtable, 16) {
            continue;
        }
        // SAFETY: the type getter is the object's second vtable method.
        let getter = unsafe { std::ptr::read_unaligned((vtable as *const usize).add(1)) };
        if !in_image(getter, 1) {
            continue;
        }
        let getter: unsafe extern "system" fn(*const std::ffi::c_void) -> i32 =
            unsafe { std::mem::transmute(getter) };
        // SAFETY: a method of this object's vtable.
        let ty = unsafe { getter(object) };
        // SAFETY: the object has its target at +8 and its values from +0x10.
        let target = unsafe { std::ptr::read_unaligned((object as *const u8).add(8).cast::<u32>()) };
        // Targets: 0 and 1 are the rumble motors (they reach the pad as
        // rumble already), 2 L2, 3 R2, 4 the light bar (kept only with
        // `LARP_DS_LIGHTBAR_TITLE`; SDL's thread sends it, `sdl::lights`).
        if target == 4 {
            if lightbar_title() {
                // SAFETY: the effect object's sixteen value bytes.
                let values = unsafe {
                    std::ptr::read_unaligned((object as *const u8).add(0x10).cast::<[u8; 16]>())
                };
                if let Some(colour) = lightbar_effect(ty, values) {
                    static SAID: std::sync::atomic::AtomicBool =
                        std::sync::atomic::AtomicBool::new(false);
                    if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        tracing::info!(
                            "adaptive triggers: the light bar follows the title's colour"
                        );
                    }
                    *TITLE_LIGHTBAR
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(colour);
                }
            }
            continue;
        }
        let slot = match target {
            2 => &mut found.left,
            3 => &mut found.right,
            _ => continue,
        };
        // SAFETY: the effect object's sixteen value bytes.
        let values = unsafe {
            std::ptr::read_unaligned((object as *const u8).add(0x10).cast::<[u8; 16]>())
        };
        let Some(effect) = super::ps5_trigger::decode(ty, &values) else {
            continue;
        };
        // A release is no effect: the pad loop sends the pad its release.
        let bytes = super::ps5_trigger::encode(super::ps5_trigger::scaled(effect, strength()));
        *slot = if bytes[0] == 0x05 { [0; 11] } else { bytes };
    }
    *HOOKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = found;
}

/// The D-pad hat (low nibble of the first button byte): 0 up, clockwise in
/// eighths, 8 and above centred.
fn hat(value: u8) -> u32 {
    match value & 0xF {
        0 => UP,
        1 => UP | RIGHT,
        2 => RIGHT,
        3 => RIGHT | DOWN,
        4 => DOWN,
        5 => DOWN | LEFT,
        6 => LEFT,
        7 => LEFT | UP,
        _ => 0,
    }
}

/// Face buttons in the first button byte, the rest in the second and third
/// (the PS button and the mute button have no console pad button). Both pads
/// lay the three bytes out alike; the DualShock 4's Share is the
/// DualSense's Create.
const BUTTONS: [(usize, u8, u32); 11] = [
    (0, 0x10, X), // square
    (0, 0x20, A), // cross
    (0, 0x40, B), // circle
    (0, 0x80, Y), // triangle
    (1, 0x01, LEFT_SHOULDER),
    (1, 0x02, RIGHT_SHOULDER),
    (1, 0x10, VIEW), // create
    (1, 0x20, MENU), // options
    (1, 0x40, LEFT_STICK),
    (1, 0x80, RIGHT_STICK),
    (2, 0x02, VIEW), // touchpad click
];

/// Offsets of `(sticks, triggers, buttons)` inside a Sony HID input report
/// (larpcity d256160).
fn report_offsets(pad: Sony, report_id: u8, bluetooth: bool) -> Option<(usize, usize, usize)> {
    match (pad, report_id, bluetooth) {
        (Sony::DualSense, 0x01, false) => Some((1, 5, 8)),
        (Sony::DualSense, 0x31, true) => Some((2, 6, 9)),
        (Sony::DualSense, 0x01, true) => Some((1, 8, 5)),
        (Sony::DualShock4, 0x01, _) => Some((1, 8, 5)),
        (Sony::DualShock4, 0x11, _) => Some((3, 10, 7)),
        _ => None,
    }
}

/// Raw `(create_or_share_held, touchpad_click_held)` bits of a Sony HID report.
fn raw_clicks(pad: Sony, report: &[u8], bluetooth: bool) -> (bool, bool) {
    let Some(&report_id) = report.first() else {
        return (false, false);
    };
    let Some((_, _, buttons)) = report_offsets(pad, report_id, bluetooth) else {
        return (false, false);
    };
    if report.len() < buttons + 3 {
        return (false, false);
    }
    let bytes = &report[buttons..buttons + 3];
    (bytes[1] & 0x10 != 0, bytes[2] & 0x02 != 0)
}

/// A touchpad click on the right half as `MENU`, keeping `VIEW` while
/// Create/Share is held with it.
fn apply_split_click(state: &mut PadState, create_held: bool) {
    if !create_held {
        state.buttons &= !VIEW;
    }
    state.buttons |= MENU;
}

/// The pad in one input report, `None` for a report of another kind.
/// `bluetooth`: the pad is connected over Bluetooth, where the DualSense's
/// full report is 0x31 (one byte further in) and 0x01 is the short report
/// the pad sends before it was asked for the full one. The DualShock 4's
/// 0x01 is the same report over USB and Bluetooth (buttons before the
/// triggers, as in the DualSense's short one), and its full Bluetooth report
/// 0x11 is that two bytes further in; 0x11 is never a USB report, so it
/// needs no transport.
pub(super) fn parse(pad: Sony, report: &[u8], bluetooth: bool) -> Option<PadState> {
    // Offsets of the sticks (LX LY RX RY), the triggers (L2 R2) and the
    // three button bytes.
    let (sticks, triggers, buttons) = report_offsets(pad, *report.first()?, bluetooth)?;
    if report.len() < sticks + 4 || report.len() < triggers + 2 || report.len() < buttons + 3 {
        return None;
    }
    let bytes = &report[buttons..buttons + 3];
    // 0 to 255 with 128 centred; down is positive on the pad, up here.
    let axis = |v: u8| ((f32::from(v) - 127.5) / 127.5).clamp(-1.0, 1.0);
    Some(PadState {
        buttons: BUTTONS
            .iter()
            .filter(|&&(byte, mask, _)| bytes[byte] & mask != 0)
            .fold(hat(bytes[0]), |all, &(_, _, bit)| all | bit),
        left_trigger: f32::from(report[triggers]) / 255.0,
        right_trigger: f32::from(report[triggers + 1]) / 255.0,
        left_x: axis(report[sticks]),
        left_y: -axis(report[sticks + 1]),
        right_x: axis(report[sticks + 2]),
        right_y: -axis(report[sticks + 3]),
    })
}

/// How far a DualSense trigger has to travel to read as fully pressed: 95%.
///
/// The Xbox build's input checks ask for a press of very nearly 1.0 in
/// places, and a DualSense trigger often stops a few percent short of its
/// end (wear, unit to unit, further under resistance). Source: larpcity
/// 088add1 (hlriffel). `LARP_DS_FULL_PRESS=0` leaves the readings as they come.
#[cfg(any(windows, test))]
const FULL_PRESS: f32 = 0.95;

/// Where a trigger that read fully pressed lets go of full again: 80% of its
/// raw travel. Trigger resistance, trigger vibration and the R2 throttle notch
/// push a fully held trigger back by a few steps, so without this latch the
/// throttle swings between about 0.9 and 1.0 and the automatic gearbox shifts
/// up and down by itself. Source: GimzzyLarp a70cd23 / Palmline (DismalWraps)
/// b7661fc (GPL-3.0), adapted to this tree's full-press stretch.
#[cfg(any(windows, test))]
const FULL_RELEASE: f32 = 0.80;

/// Which triggers of one DualSense are held at full, carried across reports.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct FullHold {
    left: bool,
    right: bool,
}

#[cfg(any(windows, test))]
impl FullHold {
    /// Rescales both triggers so that [`FULL_PRESS`] of their travel reads as
    /// 1.0, keeping the pull proportional below it; once a trigger reaches its
    /// end it stays full until it is let back below [`FULL_RELEASE`].
    pub(super) fn apply(&mut self, state: &mut PadState) {
        for (held, value) in [
            (&mut self.left, &mut state.left_trigger),
            (&mut self.right, &mut state.right_trigger),
        ] {
            *held = *value >= FULL_PRESS || (*held && *value >= FULL_RELEASE);
            *value = if *held { 1.0 } else { (*value / FULL_PRESS).min(1.0) };
        }
    }
}

/// `LARP_DS_FULL_PRESS` (default on, `0`/`off` = off).
#[cfg(any(windows, test))]
pub(super) fn full_press_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_DS_FULL_PRESS"))
}

/// The Bluetooth address in a pairing feature report (0x09, the address at
/// 1..7 on both transports), `None` when it is too short or all zeros.
fn mac(pairing: &[u8]) -> Option<[u8; 6]> {
    let mac: [u8; 6] = pairing.get(1..7)?.try_into().ok()?;
    (mac != [0; 6]).then_some(mac)
}

/// The Bluetooth address in the serial number Windows gives a Bluetooth HID
/// device (twelve hex digits, the first byte first as the address is
/// written; separators allowed), in the pairing report's order (last byte
/// first), `None` for anything else. A DualShock 4 on Bluetooth has no
/// pairing report to ask, and without the address its USB twin is not
/// recognised: only that is lost when this reads nothing.
fn serial_mac(serial: &str) -> Option<[u8; 6]> {
    let digits: Vec<u8> = serial
        .bytes()
        .filter(|c| !matches!(c, b':' | b'-'))
        .map(|c| char::from(c).to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    if digits.len() != 12 {
        return None;
    }
    let mut mac = [0u8; 6];
    // Last byte first.
    for (byte, pair) in mac.iter_mut().rev().zip(digits.chunks(2)) {
        *byte = pair[0] << 4 | pair[1];
    }
    (mac != [0; 6]).then_some(mac)
}

/// The DualShock 4 adapter's report while no pad is paired with it: bit 2
/// of byte 31 of its 64-byte USB report, which a pad (wired or through the
/// adapter) leaves clear (as Linux's `hid-sony` reads it).
fn dongle_empty(report: &[u8]) -> bool {
    report.len() >= 64 && report[0] == 0x01 && report[31] & 0x04 != 0
}

/// CRC-32 (IEEE) as Sony's Bluetooth output reports carry it.
pub(super) fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = !0u32;
    for byte in parts.iter().flat_map(|p| p.iter()) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// The output report that sets the motors (`low` the left, heavy one;
/// `high` the right, light one) and, on a DualSense, the adaptive-trigger
/// effects in `triggers`. Over Bluetooth the report is 78 bytes ending in
/// its CRC (seeded with 0xA2, the HID output header). Windows takes a write
/// as long as the device's longest output report (`length`, 547 bytes for
/// these pads over Bluetooth), so the report is padded with zeros to that
/// after the CRC, which stays at 74.
#[cfg(test)]
pub(super) fn rumble_report(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
) -> Vec<u8> {
    rumble_report_with_lightbar(pad, bluetooth, length, low, high, triggers, None)
}

#[cfg(test)]
pub(super) fn rumble_report_with_lightbar(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
    lightbar: Option<[u8; 3]>,
) -> Vec<u8> {
    rumble_report_player(pad, bluetooth, length, low, high, triggers, lightbar, None, false)
}

/// `LARP_DS_HAPTICS_FLAGS` (on unless `0` or `off`): DualSense reports set
/// the rumble-emulation and audio-haptics-off flags only while a motor runs
/// (or to stop them on release), as SDL does. Off restores 0x03 on every
/// DualSense report. From larpcity/larp#3116 via funk-larp 50bc6834.
fn haptics_flags_gated() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_DS_HAPTICS_FLAGS"))
}

fn haptics_flags_for(pad: Sony, low: u8, high: u8, stop_motors: bool, gate: bool) -> u8 {
    match pad {
        Sony::DualSense if !gate || stop_motors || low != 0 || high != 0 => 0x03,
        Sony::DualSense => 0x00,
        Sony::DualShock4 => 0x01,
    }
}

/// A report stops motors for sure when an earlier report ran them and the
/// wanted speeds are now zero; still-zero reports (trigger or light-bar
/// changes) are not stops and leave the audio haptics alone.
fn motors_stopping(sent: (u16, u16), wanted: (u16, u16)) -> bool {
    wanted == (0, 0) && sent != (0, 0)
}

/// Whether `dualsense-ps5.dll` is already loaded in the process and exports
/// lightbar or streaming control hooks. Checked once without loading anything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ExternalMod {
    pub lights: bool,
    pub streaming: bool,
}

#[cfg(windows)]
pub(super) fn external_mod() -> ExternalMod {
    static FOUND: std::sync::OnceLock<ExternalMod> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        let name: Vec<u16> = "dualsense-ps5.dll\0".encode_utf16().collect();
        // SAFETY: queries an already-loaded module only; never loads or frees it.
        let module = unsafe { GetModuleHandleW(name.as_ptr()) };
        if module.is_null() {
            return ExternalMod::default();
        }
        // SAFETY: `module` is a live loaded module in this process.
        let lights = unsafe { GetProcAddress(module, c"dualsense_ps5_lights".as_ptr().cast()) }.is_some();
        let streaming = unsafe { GetProcAddress(module, c"dualsense_ps5_streaming".as_ptr().cast()) }.is_some();
        if lights || streaming {
            tracing::info!(
                lights,
                streaming,
                "DualSense: detected dualsense-ps5.dll; yielding owned lights/haptics to avoid double-driving the pad"
            );
        }
        ExternalMod { lights, streaming }
    })
}

#[cfg(not(windows))]
pub(super) fn external_mod() -> ExternalMod {
    ExternalMod::default()
}

/// Latest measured Bluetooth DualSense input-report rate in Hz (`0` = unknown / USB).
static BT_LINK_HZ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub(super) fn bt_link_hz() -> Option<u32> {
    match BT_LINK_HZ.load(std::sync::atomic::Ordering::Relaxed) {
        0 => None,
        hz => Some(hz),
    }
}

/// Parsed DualSense battery telemetry from a full `0x01` (USB) or `0x31` (BT) report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Battery {
    pub pct: u8,
    pub charging: bool,
    pub discharging: bool,
}

/// Extracts battery percentage (`0..=100`, clamped from Sony's `0..=10` nibble)
/// and charge status from a full DualSense input report.
pub(super) fn parse_dualsense_battery(report: &[u8], bluetooth: bool) -> Option<Battery> {
    let offset = match (*report.first()?, bluetooth) {
        (0x01, false) => 53,
        (0x31, true) => 54,
        _ => return None,
    };
    let status = *report.get(offset)?;
    let raw_level = status & 0x0F;
    let pct = raw_level.min(10) * 10;
    let power = (status >> 4) & 0x0F;
    Some(Battery {
        pct,
        charging: power == 0x01,
        discharging: power == 0x00,
    })
}

/// Extracts the DualSense mic-mute button state (pressed = `true`) from an input report.
pub(super) fn parse_dualsense_mute(report: &[u8], bluetooth: bool) -> Option<bool> {
    let (_, _, buttons) = report_offsets(Sony::DualSense, *report.first()?, bluetooth)?;
    let b2 = *report.get(buttons + 2)?;
    Some(b2 & 0x04 != 0)
}

/// `LARP_DS_LOW_BATTERY_PULSE` (default on; `0`/`off` disables).
pub(super) fn low_battery_pulse_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_DS_LOW_BATTERY_PULSE"))
}

/// Gentle amber/red slow pulse colour when discharging at <= 15% battery.
pub(super) fn low_battery_color(elapsed_ms: u64) -> [u8; 3] {
    // 2.4 s smooth sine pulse between deep red and warm amber.
    let phase = (elapsed_ms % 2400) as f32 / 2400.0 * std::f32::consts::TAU;
    let t = (phase.sin() * 0.5 + 0.5).clamp(0.0, 1.0);
    let lerp = |a: u8, b: u8| -> u8 { (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8 };
    [lerp(0x50, 0xB8), lerp(0x06, 0x44), 0x00]
}

/// Snapshot written atomically to `<LARP_DATA_DIR>/pad-status.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StatusSnapshot {
    pub name: &'static str,
    pub bluetooth: bool,
    pub battery_pct: Option<u8>,
    pub charging: bool,
    pub bt_link_hz: Option<u32>,
    pub haptics_active: bool,
}

impl StatusSnapshot {
    fn to_json(self, updated_unix_ms: u64) -> String {
        let transport = if self.bluetooth { "bt" } else { "usb" };
        let battery = match self.battery_pct {
            Some(p) => p.to_string(),
            None => "null".to_owned(),
        };
        let hz = match self.bt_link_hz {
            Some(h) => h.to_string(),
            None => "null".to_owned(),
        };
        format!(
            "{{\"name\":\"{}\",\"transport\":\"{}\",\"batteryPct\":{},\"charging\":{},\"btLinkHz\":{},\"hapticsActive\":{},\"updatedUnixMs\":{}}}",
            self.name, transport, battery, self.charging, hz, self.haptics_active, updated_unix_ms
        )
    }
}

/// Writes `pad-status.json` atomically on state change or at most every 5 s.
pub(super) struct StatusWriter {
    path: Option<std::path::PathBuf>,
    last: Option<StatusSnapshot>,
    last_written: Option<std::time::Instant>,
}

impl StatusWriter {
    const MIN_REFRESH: std::time::Duration = std::time::Duration::from_secs(5);

    pub(super) fn from_env() -> Self {
        let path = std::env::var_os("LARP_DATA_DIR")
            .filter(|v| !v.is_empty())
            .map(|dir| std::path::PathBuf::from(dir).join("pad-status.json"));
        Self::new(path)
    }

    pub(super) fn new(path: Option<std::path::PathBuf>) -> Self {
        Self {
            path,
            last: None,
            last_written: None,
        }
    }

    pub(super) fn update(&mut self, snap: StatusSnapshot, now: std::time::Instant) {
        let changed = self.last != Some(snap);
        let due = self.last_written.is_none_or(|t| now.saturating_duration_since(t) >= Self::MIN_REFRESH);
        if !changed && !due {
            return;
        }
        self.last = Some(snap);
        self.last_written = Some(now);
        let Some(path) = self.path.as_ref() else {
            return;
        };
        let updated_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let json = snap.to_json(updated_ms);
        let tmp = path.with_extension("json.tmp");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::write(&tmp, json.as_bytes()).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }

    pub(super) fn clear(&mut self) {
        self.last = None;
        self.last_written = None;
        if let Some(path) = self.path.as_ref() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The centre player LED: the control flag and the pattern (Player 1).
pub(super) fn set_player_indicator(common: &mut [u8], active: bool) {
    common[1] |= 0x10;
    common[43] = if active { 0x04 } else { 0 };
}

/// Sets the DualSense mic-mute LED control bit (`valid_flag1 |= 0x01`) and state.
pub(super) fn set_mute_led(common: &mut [u8], muted: bool) {
    common[1] |= 0x01;
    common[8] = u8::from(muted);
}

/// `rumble_report_with_lightbar` plus the DualSense player LED: `None` leaves
/// it alone (the old report), `Some(on)` lights or clears it.
/// From larp-duelsense d59d17f (iPrintScreen).
#[allow(clippy::too_many_arguments)]
pub(super) fn rumble_report_player(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
    lightbar: Option<[u8; 3]>,
    player: Option<bool>,
    stop_motors: bool,
) -> Vec<u8> {
    rumble_report_full(
        pad,
        bluetooth,
        length,
        low,
        high,
        triggers,
        lightbar,
        player,
        None,
        stop_motors,
    )
}

/// Full DualSense/DualShock 4 output report builder including optional mic-mute LED.
#[allow(clippy::too_many_arguments)]
pub(super) fn rumble_report_full(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
    lightbar: Option<[u8; 3]>,
    player: Option<bool>,
    mute_led: Option<bool>,
    stop_motors: bool,
) -> Vec<u8> {
    let (low, high) = ((low >> 8) as u8, (high >> 8) as u8);
    let min_usb = if pad == Sony::DualSense && (lightbar.is_some() || player.is_some()) {
        48
    } else {
        32
    };
    let mut r = vec![0u8; if bluetooth { 78 } else { length.max(min_usb) }];
    // Where the part both transports share (flags, then the motors) starts.
    let common = match (pad, bluetooth) {
        (Sony::DualSense, false) => {
            r[0] = 0x02;
            1
        }
        (Sony::DualSense, true) => {
            r[0] = 0x31;
            r[1] = 0x00; // sequence 0
            r[2] = 0x10; // the tag Sony's driver sends
            3
        }
        (Sony::DualShock4, false) => {
            r[0] = 0x05;
            1
        }
        (Sony::DualShock4, true) => {
            r[0] = 0x11;
            r[1] = 0xC0; // a HID report, with a CRC
            3
        }
    };
    // DualSense: rumble emulation (0x01) and audio haptics off (0x02) only
    // while a motor runs (or to stop them on exit), as SDL does; with both
    // clear the pad plays the USB audio haptics on its actuators again
    // (larpcity/larp#3116; every report setting them silenced the haptics).
    // Plus the triggers that carry an effect. DualShock 4: the motors only.
    r[common] = haptics_flags_for(pad, low, high, stop_motors, haptics_flags_gated());
    let motors = match pad {
        Sony::DualSense => common + 2,
        Sony::DualShock4 => common + 3,
    };
    r[motors] = high;
    r[motors + 1] = low;
    if pad == Sony::DualSense {
        if let Some(muted) = mute_led
            && r.len() > common + 8
        {
            set_mute_led(&mut r[common..], muted);
        }
        if let Some(active) = player
            && r.len() > common + 43
        {
            set_player_indicator(&mut r[common..], active);
        }
        if triggers.right[0] != 0 {
            r[common] |= 0x04;
            r[common + 10..common + 21].copy_from_slice(&triggers.right);
        }
        if triggers.left[0] != 0 {
            r[common] |= 0x08;
            r[common + 21..common + 32].copy_from_slice(&triggers.left);
        }
        if let Some([red, green, blue]) = lightbar
            && r.len() > common + 46
        {
            // DS_OUTPUT_VALID_FLAG1_LIGHTBAR_CONTROL_ENABLE (0x04)
            r[common + 1] |= 0x04;
            r[common + 38] |= 0x02; // lightbar setup enable
            r[common + 41] = 0x02; // enable LEDs immediately
            r[common + 44] = red;
            r[common + 45] = green;
            r[common + 46] = blue;
        }
    }
    if bluetooth {
        let crc = crc32(&[&[0xA2], &r[..74]]);
        r[74..].copy_from_slice(&crc.to_le_bytes());
        r.resize(length.max(78), 0);
    }
    r
}

#[cfg(windows)]
pub(super) use host::{hid_paths, pads, rumble};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Off,
    Auto,
    Both,
}

/// `LARP_DUALSENSE`, named before the DualShock 4 was read and kept for
/// both: 0 reads no PlayStation pad, 1 reads them beside XInput's pads, and
/// anything else only while XInput lists none.
#[cfg(windows)]
pub(super) fn mode() -> Mode {
    static MODE: std::sync::LazyLock<Mode> =
        std::sync::LazyLock::new(|| match std::env::var("LARP_DUALSENSE").as_deref() {
            Ok("0") => Mode::Off,
            Ok("1") => Mode::Both,
            _ => Mode::Auto,
        });
    *MODE
}

#[cfg(windows)]
static CONNECTED_NOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(windows)]
static SDL_PLAYSTATION_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// SDL's reader says each tick whether it has a PlayStation pad open
/// (DualSense or DualShock 4), for the PS5 feel's hooks.
pub(super) fn sdl_playstation_open(open: bool) {
    #[cfg(windows)]
    SDL_PLAYSTATION_OPEN.store(open, std::sync::atomic::Ordering::Release);
    #[cfg(not(windows))]
    let _ = open;
}

/// Whether a PlayStation pad is open now, without listing HID devices.
#[cfg(windows)]
pub(super) fn connected() -> bool {
    mode() != Mode::Off
        && (CONNECTED_NOW.load(std::sync::atomic::Ordering::Acquire)
            || SDL_PLAYSTATION_OPEN.load(std::sync::atomic::Ordering::Acquire))
}

#[cfg(not(windows))]
pub(super) fn connected() -> bool {
    false
}

/// Whether a PlayStation pad (DualSense, DualSense Edge or DualShock 4) is
/// connected, read from the HID device paths alone, without opening one:
/// the runner draws PlayStation prompts at the start when it is (unless
/// `LARP_PROMPTS=xbox`).
/// None with `LARP_DUALSENSE=0`, which reads no PlayStation pad.
#[cfg(windows)]
pub(super) fn present() -> bool {
    mode() != Mode::Off && hid_paths().iter().any(|path| in_path(&String::from_utf16_lossy(path)).is_some())
}

/// `LARP_PS_SLOT_KEEP` (default on; `0` or `off` = a HID pad takes the slot
/// by its place among the empty ones, as before): a native PlayStation pad
/// keeps its slot, and so its rumble, when a pad in a lower slot goes away.
/// Source: larpcity ab5927c5 (YoshiNb).
pub(super) fn slot_keep() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_PS_SLOT_KEEP"))
}

/// Read every XInput slot first: a takeover must release its HID owner before
/// even the lowest vacant slot tries to claim that device in this poll.
#[cfg(any(windows, test))]
pub(super) fn read_xinput_slots<T>(
    mut read: impl FnMut(usize) -> Option<T>,
    mut release_hid: impl FnMut(usize),
) -> [Option<T>; super::PADS] {
    std::array::from_fn(|slot| {
        let state = read(slot);
        if state.is_some() {
            release_hid(slot);
        }
        state
    })
}

/// Keep the device already routed to this slot, or take an unclaimed HID pad.
#[cfg(any(windows, test))]
pub(super) fn hid_for_slot(
    slot: usize,
    pads: &[(u64, PadState)],
    owner: impl Fn(usize) -> u64,
) -> Option<(u64, PadState)> {
    if pads.is_empty() {
        return None;
    }
    let current = owner(slot);
    pads.iter()
        .find(|(id, _)| *id == current)
        .or_else(|| pads.iter().find(|(id, _)| !(0..super::PADS).any(|i| owner(i) == *id)))
        .copied()
}

/// The PlayStation pad a HID device path names by its vendor and product
/// id: `vid_054c&pid_0ce6` on USB, `vid&0002054c_pid&0ce6` on Bluetooth.
pub(super) fn in_path(path: &str) -> Option<Sony> {
    let path = path.to_ascii_lowercase();
    let hex = |key: &str| -> Option<u16> {
        let at = path.find(key)? + key.len();
        u16::from_str_radix(path.get(at..at + 4)?, 16).ok()
    };
    let vendor = hex("vid_").or_else(|| hex("vid&0002"))?;
    let product = hex("pid_").or_else(|| hex("pid&"))?;
    Sony::of(vendor, product)
}

#[cfg(windows)]
mod host {
    use super::super::{haptics, idle};
    use haptics::bluetooth::{BtHaptics, REPORT_SIZE};
    use haptics::link::{Check as LinkCheck, Verdict as LinkVerdict, Watch as LinkWatch};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{LazyLock, Mutex, Once, PoisonError};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
        SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    };
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData,
        HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid, HidD_GetPreparsedData,
        HidD_GetSerialNumberString, HidP_GetCaps,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::IO::{
        CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
    };
    use windows_sys::Win32::System::Threading::CreateEventW;

    use super::{
        Battery, DONGLE, PadState, SONY, Sony, StatusSnapshot, StatusWriter, Triggers,
        apply_split_click, dongle_empty, effect_off, external_mod, lightbar, low_battery_color,
        low_battery_pulse_on, mac, motors_stopping, parse, parse_dualsense_battery,
        parse_dualsense_mute, raw_clicks, resolve_trigger_transition, rumble_report_full,
        rumble_report_player, serial_mac, triggers,
    };

    /// How often to look for newly connected pads.
    const SCAN: Duration = Duration::from_secs(2);

    /// A pad in full-report mode sends reports all the time (hundreds a
    /// second); this long without one and we ask it whether it is still
    /// there. Over Bluetooth Windows can keep the device after the pad is
    /// switched off or out of range, and a read then waits for ever.
    const QUIET_MS: u32 = 500;

    /// The longest a reader waits for a rumble report to go out before it
    /// gives up on it and reads on.
    const WRITE_MS: u32 = 100;

    struct Pad {
        /// This connection's: a pad that reconnects gets a new one.
        id: u64,
        path: Vec<u16>,
        /// The pad's Bluetooth address, the same over USB and Bluetooth:
        /// one pad seen through both is opened once.
        mac: Option<[u8; 6]>,
        /// `None` until the first report, and while the pad is silent.
        state: Option<PadState>,
        /// The motor speeds (low, high) the title asked for last; the
        /// reader sends them when they change.
        rumble: (u16, u16),
        /// The D-pad buttons a touchpad swipe tapped, until when: a swipe is
        /// a tap, so it is given for a moment rather than held.
        touch_pulse: Option<(u32, Instant)>,
    }

    /// The open pads, in the order they were found.
    static PADS: Mutex<Vec<Pad>> = Mutex::new(Vec::new());

    fn lock() -> std::sync::MutexGuard<'static, Vec<Pad>> {
        PADS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Paths found to be a pad already open over its other transport, with
    /// its address: not opened again on every scan (two feature reports
    /// and a log line each time) while that pad stays open.
    static TWINS: Mutex<Vec<(Vec<u16>, [u8; 6])>> = Mutex::new(Vec::new());

    /// Non-blocking overlapped input reader attached to a [`Sink`] handle so
    /// `sink_loop` can probe Bluetooth link rate, battery, mute button, and
    /// idle activity without ever blocking output writes.
    struct SinkInput {
        handle: usize,
        event: usize,
        buf: Box<[u8]>,
        overlapped: Box<OVERLAPPED>,
        pending: bool,
    }

    // SAFETY: `SinkInput` uniquely owns its event handle, heap `OVERLAPPED`,
    // and input buffer; access is serialized by `SINKS` mutex and any pending
    // overlapped read is cancelled and completed before drop.
    unsafe impl Send for SinkInput {}

    impl SinkInput {
        fn new(handle: HANDLE, input_len: usize) -> Option<Self> {
            if input_len == 0 {
                return None;
            }
            // SAFETY: unnamed manual-reset event; no security attributes.
            let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
            if event.is_null() {
                return None;
            }
            // SAFETY: zero-initialized overlapped structure owned on the heap.
            let overlapped = Box::new(unsafe { std::mem::zeroed::<OVERLAPPED>() });
            let mut reader = Self {
                handle: handle as usize,
                event: event as usize,
                buf: vec![0u8; input_len].into_boxed_slice(),
                overlapped,
                pending: false,
            };
            reader.start();
            Some(reader)
        }

        fn start(&mut self) {
            if self.pending {
                return;
            }
            // SAFETY: reset overlapped before starting a new ReadFile.
            unsafe {
                *self.overlapped = std::mem::zeroed();
                self.overlapped.hEvent = self.event as HANDLE;
                let started = ReadFile(
                    self.handle as HANDLE,
                    self.buf.as_mut_ptr(),
                    self.buf.len() as u32,
                    std::ptr::null_mut(),
                    &mut *self.overlapped,
                );
                if started != 0 || GetLastError() == ERROR_IO_PENDING {
                    self.pending = true;
                }
            }
        }

        /// Drains up to `max_reports` immediately available input reports.
        fn drain(&mut self, max_reports: usize, mut on_report: impl FnMut(&[u8])) {
            for _ in 0..max_reports {
                if !self.pending {
                    self.start();
                    if !self.pending {
                        break;
                    }
                }
                let mut got = 0;
                // SAFETY: zero-ms poll of the pending overlapped ReadFile.
                let done = unsafe {
                    GetOverlappedResultEx(self.handle as HANDLE, &*self.overlapped, &mut got, 0, 0)
                };
                if done == 0 {
                    break;
                }
                self.pending = false;
                if got > 0 {
                    on_report(&self.buf[..got as usize]);
                }
                self.start();
            }
        }
    }

    impl Drop for SinkInput {
        fn drop(&mut self) {
            // SAFETY: cancel and wait before freeing `buf` / `overlapped` / `event`.
            unsafe {
                if self.pending {
                    let mut got = 0;
                    CancelIoEx(self.handle as HANDLE, &*self.overlapped);
                    GetOverlappedResult(self.handle as HANDLE, &*self.overlapped, &mut got, 1);
                    self.pending = false;
                }
                let _ = CloseHandle(self.event as HANDLE);
            }
        }
    }

    /// The output-only link to a DualSense used while audio haptics
    /// (`LARP_DS_HAPTICS=1`) owns the pad's channels 3/4. SDL keeps its own
    /// read/write handle; Windows allows another one because both are opened
    /// with FILE_SHARE_READ|FILE_SHARE_WRITE (SDL's hidapi uses the same).
    struct Sink {
        input: Option<SinkInput>,
        handle: usize,
        event: usize,
        bluetooth: bool,
        output: usize,
        mac: Option<[u8; 6]>,
    }

    impl Drop for Sink {
        fn drop(&mut self) {
            // Cancel and finish the input read before closing `handle`.
            self.input = None;
            // SAFETY: ours, opened here; each closed once.
            unsafe {
                let _ = CloseHandle(self.event as HANDLE);
                let _ = CloseHandle(self.handle as HANDLE);
            }
        }
    }

    /// The open output links (a pad seen over both transports has two).
    static SINKS: Mutex<Vec<Sink>> = Mutex::new(Vec::new());
    /// The motor speeds the title last asked for.
    static SINK_WANTED: Mutex<(u16, u16)> = Mutex::new((0, 0));
    static SINK_STARTED: Once = Once::new();
    /// A link is open: rumble can go through it rather than SDL.
    static SINK_READY: AtomicBool = AtomicBool::new(false);
    pub(super) static REFRESH_OUTPUT: AtomicBool = AtomicBool::new(false);
    /// The could-not-open warning was said.
    static SINK_SAID: AtomicBool = AtomicBool::new(false);
    /// The game is ending: write silence, close, and let the thread return.
    static SINK_STOP: AtomicBool = AtomicBool::new(false);

    /// Starts the sink thread: it opens the controller's HID device for
    /// output, beside SDL's handle, and writes the motor speeds it is left.
    pub(in super::super) fn start_sink() {
        SINK_STARTED.call_once(|| {
            // Open before the title runs, so the first rumble is ours and
            // SDL's packet never gets the chance to disable audio haptics.
            let sinks = open_sinks();
            SINK_READY.store(!sinks.is_empty(), Ordering::Relaxed);
            *SINKS.lock().unwrap_or_else(PoisonError::into_inner) = sinks;
            if let Err(error) = std::thread::Builder::new()
                .name("DualSense rumble".into())
                .spawn(sink_loop)
            {
                tracing::warn!(
                    %error,
                    "adaptive triggers: the native rumble thread did not start; SDL rumbles instead"
                );
            }
        });
    }

    /// Whether a rumble report can go out over the native link.
    pub(in super::super) fn sink_ready() -> bool {
        SINK_READY.load(Ordering::Relaxed)
    }

    /// Leaves the motors at these speeds for the sink thread; `false` when
    /// no link is open, so the caller keeps SDL's rumble.
    pub(in super::super) fn sink_rumble(low: u16, high: u16) -> bool {
        if !sink_ready() {
            return false;
        }
        *SINK_WANTED.lock().unwrap_or_else(PoisonError::into_inner) = (low, high);
        true
    }

    /// Writes silence and closes the links before the process ends.
    pub(in super::super) fn stop_sink() {
        if SINK_STARTED.is_completed() {
            SINK_STOP.store(true, Ordering::Release);
        }
    }

    fn sink_loop() {
        let mut sent = (0u16, 0u16);
        let mut sent_synth_mode = false;
        // Causeway uses SDL for input and an existing native output link
        // for motors. Use this thread for the actuator samples too. A
        // second HID writer in the input reader would miss SDL-only pads.
        let mut wireless = wireless_link();
        let mut report = [0u8; REPORT_SIZE];
        let mut retry: Option<Instant> = None;
        let mut announced = false;
        let mut warned = false;
        let start = Instant::now();
        let min_rate = haptics::link::min_rate();
        let mut link_check = LinkCheck::new(min_rate, start);
        let mut link_watch = LinkWatch::new();
        let mut link_parked_logged = false;
        let mut idle_timer = idle::IdleTimer::new(idle::configured_minutes(), start);
        let mut battery: Option<Battery> = None;
        let mut mute_down = false;
        let mut muted = false;
        let mut mute_dirty = false;
        let mut last_pulse = start;
        let mut status_writer = StatusWriter::from_env();
        let ext = external_mod();
        loop {
            let now = Instant::now();
            if SINK_STOP.load(Ordering::Relaxed) {
                if let Some(stream) = wireless.as_mut()
                    && stream.silence(&mut report)
                {
                    let _ = write_wireless(&report);
                }
                haptics::set_bluetooth_output(false);
                haptics::set_rumble_for_synth(0, 0);
                super::BT_LINK_HZ.store(0, Ordering::Relaxed);
                status_writer.clear();
                let _ = write_sinks(0, 0, true);
                SINKS.lock().unwrap_or_else(PoisonError::into_inner).clear();
                SINK_READY.store(false, Ordering::Relaxed);
                return;
            }
            if REFRESH_OUTPUT.swap(false, Ordering::AcqRel)
                || retry.is_some_and(|at| now >= at)
            {
                // New connection, or a report failed and its retry delay
                // elapsed. A reconnected pad always gets a fresh sequence.
                haptics::set_bluetooth_output(false);
                wireless = None;
                SINKS.lock().unwrap_or_else(PoisonError::into_inner).clear();
                SINK_READY.store(false, Ordering::Relaxed);
                super::BT_LINK_HZ.store(0, Ordering::Relaxed);
                status_writer.clear();
                sent = (0, 0);
                retry = None;
                link_check.reset(now);
                link_watch.reset();
                link_parked_logged = false;
                idle_timer.reset(now);
                battery = None;
            }
            if SINKS.lock().unwrap_or_else(PoisonError::into_inner).is_empty() {
                let sinks = open_sinks();
                if sinks.is_empty() {
                    haptics::note_usb_link(false);
                    SINK_READY.store(false, Ordering::Relaxed);
                    super::BT_LINK_HZ.store(0, Ordering::Relaxed);
                    status_writer.clear();
                    if !SINK_SAID.swap(true, Ordering::Relaxed) {
                        tracing::warn!(
                            "audio haptics: no DualSense HID device opened for output beside SDL; rumble keeps using SDL, whose packets disable audio haptics while they play"
                        );
                    }
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
                *SINKS.lock().unwrap_or_else(PoisonError::into_inner) = sinks;
                SINK_READY.store(true, Ordering::Relaxed);
                // Clear any stale rumble left over from SDL or a prior owner
                // when taking over the DualSense HID link with motors idle.
                if *SINK_WANTED.lock().unwrap_or_else(PoisonError::into_inner) == (0, 0) {
                    let _ = write_sinks(0, 0, true);
                }
                link_check.reset(now);
                link_watch.reset();
                link_parked_logged = false;
                idle_timer.reset(now);
                if retry.is_none() {
                    wireless = wireless_link();
                    announced = false;
                }
            }
            // Non-blocking input poll for BT link rate, battery, mute LED, and idle off.
            let (has_bt, has_usb, bt_mac) = {
                let mut sinks = SINKS.lock().unwrap_or_else(PoisonError::into_inner);
                let has_bt = sinks.iter().any(|s| s.bluetooth);
                let has_usb = sinks.iter().any(|s| !s.bluetooth);
                let bt_mac = sinks.iter().find(|s| s.bluetooth).and_then(|s| s.mac);
                for sink in sinks.iter_mut() {
                    let is_bt = sink.bluetooth;
                    if let Some(reader) = sink.input.as_mut() {
                        reader.drain(64, |buf| {
                            if is_bt {
                                let _ = link_check.note_report(now);
                                if matches!(link_check.verdict(), LinkVerdict::Fast(_))
                                    && link_watch.note_report(now)
                                {
                                    if !link_parked_logged {
                                        tracing::warn!(
                                            "DualSense Bluetooth haptics: link stalled; parking for 10 s before re-probe"
                                        );
                                        link_parked_logged = true;
                                    }
                                    haptics::set_bluetooth_output(false);
                                    wireless = None;
                                }
                                if let Some(snap) = idle::snapshot_from_dualsense_report(buf, true) {
                                    idle_timer.note_report(snap, now);
                                }
                            }
                            if let Some(b) = parse_dualsense_battery(buf, is_bt) {
                                battery = Some(b);
                            }
                            if let Some(pressed) = parse_dualsense_mute(buf, is_bt) {
                                if pressed && !mute_down {
                                    muted = !muted;
                                    mute_dirty = true;
                                }
                                mute_down = pressed;
                            }
                        });
                    }
                }
                (has_bt, has_usb, bt_mac)
            };
            // Advance BT link-rate probe & stall watch / auto-recovery.
            if has_bt {
                let verdict = link_check.poll(now);
                super::BT_LINK_HZ.store(link_check.measured_hz().unwrap_or(0), Ordering::Relaxed);
                match verdict {
                    LinkVerdict::Slow(hz) => {
                        if wireless.is_some() {
                            if !link_parked_logged {
                                tracing::warn!(
                                    hz,
                                    min_hz = min_rate,
                                    "DualSense Bluetooth haptics: slow link; parking for 10 s before re-probe"
                                );
                                link_parked_logged = true;
                            }
                            link_watch.park(now);
                            haptics::set_bluetooth_output(false);
                            wireless = None;
                        }
                    }
                    LinkVerdict::Fast(_) => {
                        if link_watch.poll(now) {
                            if !link_parked_logged {
                                tracing::warn!(
                                    "DualSense Bluetooth haptics: link stalled; parking for 10 s before re-probe"
                                );
                                link_parked_logged = true;
                            }
                            haptics::set_bluetooth_output(false);
                            wireless = None;
                        }
                    }
                    LinkVerdict::Pending | LinkVerdict::Unseen => {}
                }
                if link_watch.take_recheck_ready(now) {
                    link_check.reset(now);
                    link_parked_logged = false;
                    if wireless.is_none() && haptics::bluetooth_enabled() && !ext.streaming {
                        tracing::info!("DualSense Bluetooth haptics: re-probing link rate");
                        wireless = wireless_link();
                    }
                }
                // Idle auto-power-off (Bluetooth DualSense with known MAC only).
                if let Some(mac) = bt_mac
                    && idle_timer.expired(now)
                {
                    tracing::info!(
                        minutes = idle::configured_minutes(),
                        "DualSense idle timeout expired; disconnecting Bluetooth pad"
                    );
                    let _ = idle::disconnect_bluetooth_device(mac);
                    idle_timer.reset(now);
                }
            } else {
                super::BT_LINK_HZ.store(0, Ordering::Relaxed);
            }
            // Publish live pad-status.json snapshot (throttled inside StatusWriter).
            status_writer.update(
                StatusSnapshot {
                    name: "DualSense",
                    bluetooth: has_bt && !has_usb,
                    battery_pct: battery.map(|b| b.pct),
                    charging: battery.is_some_and(|b| b.charging),
                    bt_link_hz: if has_bt { link_check.measured_hz() } else { None },
                    haptics_active: haptics::active() && !ext.streaming,
                },
                now,
            );
            // Rumble handling (opt-in synthesized rumble keeps audio haptics active).
            let wanted = *SINK_WANTED.lock().unwrap_or_else(PoisonError::into_inner);
            haptics::set_rumble_for_synth(wanted.0, wanted.1);
            let use_synth = haptics::synth::enabled() && haptics::active() && !ext.streaming;
            if use_synth {
                if !sent_synth_mode && sent != (0, 0) {
                    let _ = write_sinks(0, 0, true);
                    sent = (0, 0);
                }
                sent_synth_mode = true;
            } else {
                sent_synth_mode = false;
                if wanted != sent {
                    let stop = motors_stopping(sent, wanted);
                    if !write_sinks(wanted.0, wanted.1, stop) {
                        // The pad went away: close what is left and look again.
                        SINKS.lock().unwrap_or_else(PoisonError::into_inner).clear();
                        SINK_READY.store(false, Ordering::Relaxed);
                        haptics::set_bluetooth_output(false);
                        super::BT_LINK_HZ.store(0, Ordering::Relaxed);
                        status_writer.clear();
                        wireless = None;
                        sent = (0, 0);
                        continue;
                    }
                    sent = wanted;
                }
            }
            // Mute LED sync & low-battery pulse (yields to explicit lightbar / external mod).
            let pulse_active = low_battery_pulse_on()
                && !ext.lights
                && lightbar().is_none()
                && battery.is_some_and(|b| b.discharging && b.pct <= 15);
            let pulse_due = pulse_active && now.saturating_duration_since(last_pulse) >= Duration::from_millis(100);
            if mute_dirty || pulse_due {
                let (low_out, high_out) = if use_synth { (0, 0) } else { sent };
                let color = if pulse_due {
                    last_pulse = now;
                    Some(low_battery_color(now.saturating_duration_since(start).as_millis() as u64))
                } else {
                    None
                };
                let mute_opt = if mute_dirty {
                    mute_dirty = false;
                    Some(muted)
                } else {
                    None
                };
                let _ = write_sinks_extra(low_out, high_out, false, color, mute_opt);
            }
            let mut wait = Duration::from_millis(5);
            if !ext.streaming
                && let Some(stream) = wireless.as_mut()
                && haptics::bluetooth_output()
            {
                if stream.poll(Instant::now(), &mut report, haptics::take_for_bluetooth) {
                    if !write_wireless(&report) {
                        if !warned {
                            tracing::warn!("DualSense Bluetooth haptics write failed. Keeping rumble and retrying after two seconds");
                            warned = true;
                        }
                        haptics::set_bluetooth_output(false);
                        wireless = None;
                        retry = Some(Instant::now() + SCAN);
                        continue;
                    }
                    if !announced {
                        tracing::info!("DualSense Bluetooth haptics: sent first actuator report");
                        announced = true;
                        warned = false;
                    }
                }
                wait = stream.wait(Instant::now(), wait);
            }
            std::thread::sleep(wait);
        }
    }

    fn wireless_link() -> Option<BtHaptics> {
        let (usb, bluetooth) = {
            let sinks = SINKS.lock().unwrap_or_else(PoisonError::into_inner);
            (sinks.iter().any(|s| !s.bluetooth), sinks.iter().any(|s| s.bluetooth))
        };
        haptics::note_usb_link(usb);
        let open = haptics::bluetooth_enabled() && bluetooth && !external_mod().streaming;
        haptics::set_bluetooth_output(open);
        if open {
            haptics::on_playstation_connected();
            Some(BtHaptics::default())
        } else {
            None
        }
    }

    /// Consume the audio block once. Every wireless DualSense receives
    /// the same sequence, and no wired or DualShock link gets a packet.
    fn write_wireless(report: &[u8; REPORT_SIZE]) -> bool {
        let sinks = SINKS.lock().unwrap_or_else(PoisonError::into_inner);
        let mut sent = false;
        for sink in sinks.iter().filter(|s| s.bluetooth) {
            if !write(sink.handle as HANDLE, sink.event as HANDLE, report) {
                return false;
            }
            sent = true;
        }
        sent
    }

    /// Every controller HID device present, opened for output only, ordered
    /// USB-first so wired DualSense links always take priority over Bluetooth
    /// when both transports are present.
    fn open_sinks() -> Vec<Sink> {
        let mut sinks = Vec::new();
        for path in hid_paths() {
            let text = String::from_utf16_lossy(&path).to_ascii_lowercase();
            if super::in_path(&text) != Some(Sony::DualSense) {
                continue;
            }
            if let Some(sink) = open_sink(&path, &text) {
                sinks.push(sink);
            }
        }
        sinks.sort_by_key(|sink| sink.bluetooth);
        sinks
    }

    fn open_sink(path: &[u16], text: &str) -> Option<Sink> {
        let mut name = path.to_vec();
        name.push(0);
        // SAFETY: a terminated path; no security attributes or template.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let Some(reports) = Reports::for_device(handle) else {
            // SAFETY: just opened.
            unsafe { CloseHandle(handle) };
            return None;
        };
        if reports.output == 0 {
            // SAFETY: just opened.
            unsafe { CloseHandle(handle) };
            return None;
        }
        // SAFETY: an unnamed manual-reset event; no security attributes.
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            // SAFETY: just opened.
            unsafe { CloseHandle(handle) };
            return None;
        }
        // The Bluetooth HID service in the path; reports longer than USB's
        // 64 bytes are Bluetooth's too.
        let bluetooth = text.contains("{00001124-") || reports.output > 64;
        let mut feature_buf = reports.feature;
        let bt_mac = if bluetooth {
            address(handle, Sony::DualSense, true, &mut feature_buf)
        } else {
            None
        };
        let input = SinkInput::new(handle, reports.input.len());
        Some(Sink {
            input,
            handle: handle as usize,
            event: event as usize,
            bluetooth,
            output: reports.output,
            mac: bt_mac,
        })
    }

    /// Writes the motors to every open link; `false` when one did not take it.
    fn write_sinks(low: u16, high: u16, stop_motors: bool) -> bool {
        write_sinks_extra(low, high, stop_motors, None, None)
    }

    fn write_sinks_extra(
        low: u16,
        high: u16,
        stop_motors: bool,
        lightbar_override: Option<[u8; 3]>,
        mute_led: Option<bool>,
    ) -> bool {
        let mut sinks = SINKS.lock().unwrap_or_else(PoisonError::into_inner);
        for sink in sinks.iter_mut() {
            let report = rumble_report_full(
                Sony::DualSense,
                sink.bluetooth,
                sink.output,
                low,
                high,
                Triggers::default(),
                lightbar_override,
                None,
                mute_led,
                stop_motors,
            );
            if !write(sink.handle as HANDLE, sink.event as HANDLE, &report) {
                return false;
            }
        }
        true
    }


    /// The open pads' latest states with their connection ids, oldest
    /// connection first, without the pads that are silent or yet to report;
    /// the first call starts looking for them.
    pub(in super::super) fn pads() -> Vec<(u64, PadState)> {
        static STARTED: LazyLock<()> = LazyLock::new(|| {
            std::thread::spawn(|| {
                loop {
                    scan();
                    std::thread::sleep(SCAN);
                }
            });
        });
        LazyLock::force(&STARTED);
        let now = Instant::now();
        lock()
            .iter()
            .filter_map(|pad| {
                let mut state = pad.state?;
                // A swipe's tap, until it ends (the pad listening or not).
                if let Some((buttons, until)) = pad.touch_pulse
                    && now < until
                {
                    state.buttons |= buttons;
                }
                Some((pad.id, state))
            })
            .collect()
    }

    /// Asks pad `id` (a connection id from [`pads`]) to run its motors at
    /// these speeds; its reader sends them with the next report. A pad that
    /// went away is ignored.
    pub(in super::super) fn rumble(id: u64, low: u16, high: u16) {
        if let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
            pad.rumble = (low, high);
        }
    }

    /// Windows sizes each report buffer for its top-level HID collection.
    /// The calibration and pairing reports use the same feature buffer; an
    /// output report is written as long as `output`, 0 when the pad
    /// declares none (then it does not rumble).
    struct Reports {
        input: Vec<u8>,
        feature: Vec<u8>,
        output: usize,
    }

    impl Reports {
        fn for_device(handle: HANDLE) -> Option<Self> {
            let mut data = 0;
            // SAFETY: the device is open and the output is writable.
            if !unsafe { HidD_GetPreparsedData(handle, &mut data) } {
                return None;
            }
            let mut caps = HIDP_CAPS::default();
            // SAFETY: `data` was obtained above and is released after its last use.
            let status = unsafe { HidP_GetCaps(data, &mut caps) };
            unsafe { HidD_FreePreparsedData(data) };
            if status != HIDP_STATUS_SUCCESS
                || caps.InputReportByteLength == 0
                || caps.FeatureReportByteLength == 0
            {
                return None;
            }
            Some(Self {
                input: vec![0; usize::from(caps.InputReportByteLength)],
                feature: vec![0; usize::from(caps.FeatureReportByteLength)],
                output: usize::from(caps.OutputReportByteLength),
            })
        }
    }

    /// Feature report `id` into `buffer` (its first byte), `false` when the
    /// pad did not answer. A round trip to the pad, so over Bluetooth it also
    /// tells whether the pad is still there.
    fn feature(handle: HANDLE, id: u8, buffer: &mut [u8]) -> bool {
        buffer.fill(0);
        buffer[0] = id;
        // SAFETY: the buffer is as long as we say.
        unsafe { HidD_GetFeature(handle, buffer.as_mut_ptr().cast(), buffer.len() as u32) }
    }

    /// Asks for the calibration report: it switches a pad on Bluetooth to
    /// full reports (DualSense 0x31, DualShock 4 0x11), again after it
    /// reconnected; over USB it changes nothing. `false` when the pad did
    /// not answer.
    fn full_reports(handle: HANDLE, pad: Sony, buffer: &mut [u8]) -> bool {
        feature(handle, pad.full_reports_feature(), buffer)
    }

    /// The pad's Bluetooth address, `None` when it does not tell: from its
    /// pairing report, or for a DualShock 4 on Bluetooth (no pairing report
    /// there) from the serial number Windows gives the device.
    fn address(handle: HANDLE, pad: Sony, bluetooth: bool, buffer: &mut [u8]) -> Option<[u8; 6]> {
        if pad == Sony::DualShock4 && bluetooth {
            let mut serial = [0u16; 128];
            // SAFETY: the buffer is as long as we say, in bytes.
            let ok = unsafe {
                HidD_GetSerialNumberString(
                    handle,
                    serial.as_mut_ptr().cast(),
                    size_of_val(&serial) as u32,
                )
            };
            let end = serial.iter().position(|&c| c == 0).unwrap_or(serial.len());
            return ok
                .then(|| serial_mac(&String::from_utf16_lossy(&serial[..end])))
                .flatten();
        }
        feature(handle, pad.pairing_feature(), buffer)
            .then(|| mac(buffer))
            .flatten()
    }

    /// Writes one output report, waiting at most [`WRITE_MS`] for it;
    /// `false` when it did not go out (the reader then notices a pad that
    /// went away on its own).
    fn write(handle: HANDLE, event: HANDLE, report: &[u8]) -> bool {
        write_checked(handle, event, report, false)
    }

    fn write_checked(handle: HANDLE, event: HANDLE, report: &[u8], check_length: bool) -> bool {
        // SAFETY: plain data; only the event is set.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event;
        let mut put = 0;
        // SAFETY: the report and `overlapped` outlive the write: every way
        // out below waits for it to end first.
        let started = unsafe {
            WriteFile(
                handle,
                report.as_ptr(),
                report.len() as u32,
                std::ptr::null_mut(),
                &mut overlapped,
            )
        };
        // SAFETY: plain query.
        if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
            return false;
        }
        // SAFETY: the write started above.
        if unsafe { GetOverlappedResultEx(handle, &overlapped, &mut put, WRITE_MS, 0) } != 0 {
            return super::reset_complete(check_length, put, report.len());
        }
        // SAFETY: cancel the write and wait for it to end, so nothing reads
        // the report once we return.
        unsafe {
            CancelIoEx(handle, &overlapped);
            GetOverlappedResult(handle, &overlapped, &mut put, 1);
        }
        false
    }

    /// Opens the pads not open yet, each with a reader thread.
    fn scan() {
        let paths = hid_paths();
        {
            let pads = lock();
            // A twin whose pad went away is opened again: over USB, say,
            // after the Bluetooth link dropped with the cable still in.
            TWINS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(path, mac)| {
                    paths.contains(path) && pads.iter().any(|pad| pad.mac == Some(*mac))
                });
        }
        for path in paths {
            // Cheap filter before opening anything: Sony's vendor id is in
            // the path, as `vid_054c` (USB) or `vid&0002054c` (Bluetooth).
            let lower = String::from_utf16_lossy(&path).to_ascii_lowercase();
            if !lower.contains("054c") {
                continue;
            }
            if lock().iter().any(|pad| pad.path == path)
                || TWINS
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .iter()
                    .any(|(twin, _)| *twin == path)
            {
                continue;
            }
            let Some((handle, mut reports, pad, dongle)) = open(&path) else {
                continue;
            };
            // The Bluetooth HID service in the path; reports longer than USB's
            // 64 bytes are Bluetooth's too.
            let bluetooth = lower.contains("{00001124-") || reports.input.len() > 64;
            let link = Link {
                pad,
                dongle,
                bluetooth,
            };
            let name = pad.name();
            // A paired pad that is switched off can still be listed over
            // Bluetooth, and the DualShock 4 adapter without a pad: it does
            // not answer.
            if !full_reports(handle, pad, &mut reports.feature) {
                tracing::debug!(path = %lower, pad = name, "PlayStation pad listed but not answering");
                // SAFETY: just opened, nothing else has it.
                unsafe { CloseHandle(handle) };
                continue;
            }
            let mac = address(handle, pad, bluetooth, &mut reports.feature);
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            let id = {
                let mut pads = lock();
                let twin = mac.is_some() && pads.iter().any(|pad| pad.mac == mac);
                (!twin).then(|| {
                    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                    pads.push(Pad {
                        id,
                        path: path.clone(),
                        mac,
                        state: None,
                        rumble: (0, 0),
                        touch_pulse: None,
                    });
                    id
                })
            };
            let Some(id) = id else {
                tracing::info!(path = %lower, pad = name, bluetooth, "PlayStation pad already open over the other transport");
                if let Some(mac) = mac {
                    TWINS
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((path, mac));
                }
                // SAFETY: just opened, nothing else has it.
                unsafe { CloseHandle(handle) };
                continue;
            };
            tracing::info!(path = %lower, pad = name, bluetooth, "PlayStation pad connected");
            super::CONNECTED_NOW.store(true, Ordering::Release);
            // A connecting pad rearms suspended audio-haptics capture (LARP_PAD_HAPTICS_REARM, larpcity PR #6861).
            haptics::on_playstation_connected();
            if pad == Sony::DualSense && bluetooth {
                super::note_dualsense();
            }
            let raw = handle as usize;
            if let Err(error) = std::thread::Builder::new()
                .name("PlayStation pad reader".into())
                .spawn(move || read(raw as HANDLE, id, link, mac, reports))
            {
                {
                    let mut pads = lock();
                    pads.retain(|pad| pad.id != id);
                    super::CONNECTED_NOW.store(!pads.is_empty(), Ordering::Release);
                }
                // SAFETY: just opened, and no reader has it.
                unsafe { CloseHandle(handle) };
                tracing::warn!(%error, "could not start a PlayStation pad reader");
            }
        }
    }

    /// What a reader needs to know about its pad.
    #[derive(Clone, Copy)]
    struct Link {
        pad: Sony,
        /// The DualShock 4 adapter, which reports while no pad is paired.
        dongle: bool,
        bluetooth: bool,
    }

    /// Reads reports until the pad goes away, then forgets it. Between
    /// reports it sends the pad the motor speeds the title asked for, when
    /// they changed: here rather than on the title's thread, which a write
    /// to a pad that went quiet would hold up.
    fn read(handle: HANDLE, id: u64, link: Link, bt_mac: Option<[u8; 6]>, mut reports: Reports) {
        let Link {
            pad: kind,
            dongle,
            bluetooth,
        } = link;
        // Sets the state (and the swipe's pulse, when it changes), and tells
        // the motor speeds the title wants.
        let set = |state: Option<PadState>, pulse: Option<Option<(u32, Instant)>>| {
            lock().iter_mut().find(|pad| pad.id == id).map(|pad| {
                pad.state = state;
                if let Some(pulse) = pulse {
                    pad.touch_pulse = pulse;
                }
                pad.rumble
            })
        };
        // The touchpad's gestures (`LARP_DS_TOUCHPAD`): one per connection.
        let touchpad_mode = super::super::touchpad::mode();
        let mut touchpad = super::super::touchpad::TouchpadTracker::new();
        let mut full_hold = super::FullHold::default();
        let start = Instant::now();
        let mut link_check = LinkCheck::new(haptics::link::min_rate(), start);
        let mut idle_timer = idle::IdleTimer::new(idle::configured_minutes(), start);
        let mut battery: Option<Battery> = None;
        let mut mute_down = false;
        let mut muted = false;
        let mut mute_dirty = false;
        let mut last_pulse = start;
        let mut status_writer = StatusWriter::from_env();
        let ext = external_mod();
        // SAFETY: unnamed manual-reset events; no security attributes.
        let (event, wrote) = unsafe {
            (
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
            )
        };
        // The speeds and effects the pad was sent last (a new connection's
        // motors are still) and the ones the title wants.
        let (mut sent, mut wanted) = ((0, 0), (0, 0));
        let mut sent_triggers = Triggers::default();
        let mut sent_lightbar: Option<[u8; 3]> = None;
        let mut write_failed = false;
        // Clear any leftover adaptive-trigger resistance from a previous
        // session before the title sets new effects (#1285).
        release_adaptive_triggers(handle, wrote, kind, bluetooth, reports.output, true);
        let why = 'pad: loop {
            if event.is_null() {
                break 'pad "no event";
            }
            let now = Instant::now();
            let wanted_triggers = triggers();
            let explicit_lightbar = if ext.lights { None } else { lightbar() };
            let pulse_active = kind == Sony::DualSense
                && low_battery_pulse_on()
                && !ext.lights
                && explicit_lightbar.is_none()
                && battery.is_some_and(|b| b.discharging && b.pct <= 15);
            let pulse_lightbar = if pulse_active
                && now.saturating_duration_since(last_pulse) >= Duration::from_millis(100)
            {
                last_pulse = now;
                Some(low_battery_color(now.saturating_duration_since(start).as_millis() as u64))
            } else {
                None
            };
            let outgoing_lightbar = explicit_lightbar.or(pulse_lightbar);
            let need_lightbar = outgoing_lightbar.is_some() && outgoing_lightbar != sent_lightbar;
            if (wanted != sent || wanted_triggers != sent_triggers || need_lightbar || mute_dirty)
                && reports.output > 0
                && !wrote.is_null()
            {
                let outgoing_triggers = resolve_trigger_transition(sent_triggers, wanted_triggers);
                let stop = motors_stopping(sent, wanted);
                let retry = super::hid_retry();
                let mute_opt = if kind == Sony::DualSense && mute_dirty {
                    Some(muted)
                } else {
                    None
                };
                if !retry {
                    sent = wanted;
                    sent_triggers = wanted_triggers;
                    if outgoing_lightbar.is_some() {
                        sent_lightbar = outgoing_lightbar;
                    }
                    mute_dirty = false;
                }
                let report = rumble_report_full(
                    kind,
                    bluetooth,
                    reports.output,
                    wanted.0,
                    wanted.1,
                    outgoing_triggers,
                    outgoing_lightbar,
                    super::player_led().then_some(true),
                    mute_opt,
                    stop,
                );
                let written = write(handle, wrote, &report);
                if retry && written {
                    sent = wanted;
                    sent_triggers = wanted_triggers;
                    if outgoing_lightbar.is_some() {
                        sent_lightbar = outgoing_lightbar;
                    }
                    mute_dirty = false;
                }
                if !written && !write_failed {
                    write_failed = true;
                    tracing::info!(
                        pad = kind.name(),
                        bluetooth,
                        "a PlayStation pad rumble report did not go out"
                    );
                }
            }
            // SAFETY: plain data; only the event is set.
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            overlapped.hEvent = event;
            let mut got = 0;
            // SAFETY: the buffer and `overlapped` outlive the read: every way
            // out below waits for it to end first.
            let started = unsafe {
                ReadFile(
                    handle,
                    reports.input.as_mut_ptr(),
                    reports.input.len() as u32,
                    std::ptr::null_mut(),
                    &mut overlapped,
                )
            };
            // SAFETY: plain query.
            if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
                break 'pad "read failed";
            }
            loop {
                // SAFETY: the read started above.
                let done =
                    unsafe { GetOverlappedResultEx(handle, &overlapped, &mut got, QUIET_MS, 0) };
                if done != 0 {
                    if got == 0 {
                        break 'pad "read nothing";
                    }
                    break;
                }
                // SAFETY: plain query.
                if unsafe { GetLastError() } != WAIT_TIMEOUT {
                    break 'pad "read failed";
                }
                // Silent: whatever was held is not held any more, and the
                // pad may be gone without the read failing.
                touchpad.reset();
                set(None, Some(None));
                if !full_reports(handle, kind, &mut reports.feature) {
                    // SAFETY: cancel the read and wait for it to end, so
                    // nothing writes into the input buffer once we return.
                    unsafe {
                        CancelIoEx(handle, &overlapped);
                        GetOverlappedResult(handle, &overlapped, &mut got, 1);
                    }
                    break 'pad "not answering";
                }
            }
            let report = &reports.input[..got as usize];
            if kind == Sony::DualSense {
                let now = Instant::now();
                if bluetooth {
                    let _ = link_check.note_report(now);
                    if let Some(hz) = link_check.measured_hz() {
                        super::BT_LINK_HZ.store(hz, Ordering::Relaxed);
                    }
                    if let Some(snap) = idle::snapshot_from_dualsense_report(report, true) {
                        idle_timer.note_report(snap, now);
                    }
                    if let Some(mac) = bt_mac
                        && idle_timer.expired(now)
                    {
                        tracing::info!(
                            minutes = idle::configured_minutes(),
                            "DualSense idle timeout expired; disconnecting Bluetooth pad"
                        );
                        let _ = idle::disconnect_bluetooth_device(mac);
                        break 'pad "idle off";
                    }
                }
                if let Some(b) = parse_dualsense_battery(report, bluetooth) {
                    battery = Some(b);
                }
                if let Some(pressed) = parse_dualsense_mute(report, bluetooth) {
                    if pressed && !mute_down {
                        muted = !muted;
                        mute_dirty = true;
                    }
                    mute_down = pressed;
                }
                status_writer.update(
                    StatusSnapshot {
                        name: kind.name(),
                        bluetooth,
                        battery_pct: battery.map(|b| b.pct),
                        charging: battery.is_some_and(|b| b.charging),
                        bt_link_hz: if bluetooth { link_check.measured_hz() } else { None },
                        haptics_active: haptics::active() && !ext.streaming,
                    },
                    now,
                );
            }
            // The adapter without a pad: nothing held, and no pad listed.
            let mut pulse_update: Option<Option<(u32, Instant)>> = None;
            let state = if dongle && dongle_empty(report) {
                touchpad.reset();
                pulse_update = Some(None);
                Some(None)
            } else {
                parse(kind, report, bluetooth).map(|mut state| {
                    if kind == Sony::DualSense && super::full_press_on() {
                        full_hold.apply(&mut state);
                    }
                    if touchpad_mode != super::super::touchpad::TouchpadMode::Off {
                        let packets = super::super::touchpad::parse_report(kind, report, bluetooth);
                        let (create_held, click_held) = raw_clicks(kind, report, bluetooth);
                        let now = Instant::now();
                        let out = touchpad.update(
                            touchpad_mode,
                            &packets,
                            click_held,
                            crate::mouselook::map_active(),
                            super::super::f10_open(),
                            now,
                        );
                        if out.click_as_menu {
                            apply_split_click(&mut state, create_held);
                        }
                        if out.map_pan != [0.0, 0.0] {
                            super::super::menumouse::touchpad_pan(out.map_pan);
                        }
                        if out.map_zoom != 0 {
                            super::super::menumouse::touchpad_zoom(out.map_zoom);
                        }
                        if out.clear_pulse {
                            pulse_update = Some(None);
                        }
                        if out.pulse_buttons != 0 {
                            pulse_update = Some(Some((
                                out.pulse_buttons,
                                now + super::super::touchpad::PULSE_DURATION,
                            )));
                        }
                    }
                    Some(state)
                })
            };
            if let Some(state) = state
                && let Some(asked) = set(state, pulse_update)
            {
                wanted = asked;
            }
        };
        tracing::info!(
            why,
            pad = kind.name(),
            bluetooth,
            "PlayStation pad disconnected"
        );
        if kind == Sony::DualSense {
            if bluetooth {
                super::BT_LINK_HZ.store(0, Ordering::Relaxed);
            }
            status_writer.clear();
        }
        // Release adaptive triggers before closing the HID handle so resistance
        // does not stick until the pad is power-cycled (#1285).
        release_adaptive_triggers(handle, wrote, kind, bluetooth, reports.output, false);
        {
            let mut pads = lock();
            pads.retain(|pad| pad.id != id);
            super::CONNECTED_NOW.store(!pads.is_empty(), Ordering::Release);
        }
        // SAFETY: ours, and nothing uses them any more.
        unsafe {
            for event in [event, wrote] {
                if !event.is_null() {
                    CloseHandle(event);
                }
            }
            CloseHandle(handle);
        }
    }

    /// Writes DualSense `effect_off` (mode `0x05`) on both triggers. No-op for
    /// DualShock 4 or when output reports / write event are unavailable.
    fn release_adaptive_triggers(
        handle: HANDLE,
        wrote: HANDLE,
        kind: Sony,
        bluetooth: bool,
        output_len: usize,
        player_on: bool,
    ) {
        if kind != Sony::DualSense || output_len == 0 || wrote.is_null() {
            return;
        }
        let off = Triggers {
            left: effect_off(),
            right: effect_off(),
        };
        let report = rumble_report_player(
            kind,
            bluetooth,
            output_len,
            0,
            0,
            off,
            None,
            super::player_led().then_some(player_on),
            true,
        );
        let retry = super::hid_retry() && super::release_retry();
        if !super::send_trigger_reset(retry, &report, |bytes|write_checked(handle, wrote, bytes, retry)) {
            tracing::debug!(
                pad = kind.name(),
                bluetooth,
                "DualSense adaptive-trigger release report did not go out"
            );
        }
    }

    /// The pad at `path` opened for reading and writing, which pad it is and
    /// whether it is the DualShock 4 adapter; `None` when it is something
    /// else or cannot be opened.
    fn open(path: &[u16]) -> Option<(HANDLE, Reports, Sony, bool)> {
        let mut name = path.to_vec();
        name.push(0);
        // SAFETY: a terminated path; no security attributes or template.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut attributes = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        // SAFETY: an open device and room for its attributes.
        let ours = unsafe { HidD_GetAttributes(handle, &mut attributes) }
            .then(|| Sony::of(attributes.VendorID, attributes.ProductID))
            .flatten();
        if let Some(pad) = ours
            && let Some(reports) = Reports::for_device(handle)
        {
            let dongle = attributes.VendorID == SONY && attributes.ProductID == DONGLE;
            return Some((handle, reports, pad, dongle));
        }
        // SAFETY: just opened.
        unsafe { CloseHandle(handle) };
        None
    }

    /// The device paths of the HID devices present, without terminators
    /// (also [`super::super::generic`]'s scan).
    pub(in super::super) fn hid_paths() -> Vec<Vec<u16>> {
        let mut paths = Vec::new();
        // SAFETY: plain queries into buffers we own; the list is destroyed
        // before returning.
        unsafe {
            let mut guid = std::mem::zeroed();
            HidD_GetHidGuid(&mut guid);
            let set = SetupDiGetClassDevsW(
                &guid,
                std::ptr::null(),
                std::ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            );
            if set == INVALID_HANDLE_VALUE as isize {
                return paths;
            }
            for index in 0.. {
                let mut interface = SP_DEVICE_INTERFACE_DATA {
                    cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                    ..std::mem::zeroed()
                };
                if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, index, &mut interface)
                    == 0
                {
                    break;
                }
                let mut size = 0;
                SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &interface,
                    std::ptr::null_mut(),
                    0,
                    &mut size,
                    std::ptr::null_mut(),
                );
                if size == 0 {
                    continue;
                }
                // u64s keep the detail's alignment.
                let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
                let detail = buffer
                    .as_mut_ptr()
                    .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
                (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &interface,
                    detail,
                    size,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                ) == 0
                {
                    continue;
                }
                let start = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
                let room = (size as usize
                    - std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath))
                    / 2;
                let wide = std::slice::from_raw_parts(start, room);
                let end = wide.iter().position(|&c| c == 0).unwrap_or(room);
                paths.push(wide[..end].to_vec());
            }
            SetupDiDestroyDeviceInfoList(set);
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn opening_and_closing_resets_retry_once_only_when_needed() {
        use super::{
            Sony, Triggers, effect_off, reset_complete, rumble_report_player, send_trigger_reset,
        };
        let off = Triggers {
            left: effect_off(),
            right: effect_off(),
        };
        for (radio, len) in [(false, 48), (true, 78)] {
            for opening in [true, false] {
                let request = rumble_report_player(
                    Sony::DualSense,
                    radio,
                    len,
                    0,
                    0,
                    off,
                    None,
                    Some(opening),
                    true,
                );
                for (on, first, second, count, expected) in [
                    (true, true, false, 1, true),
                    (true, false, true, 2, true),
                    (true, false, false, 2, false),
                    (false, false, true, 1, false),
                    (false, true, true, 1, true),
                ] {
                    let mut attempts = 0;
                    let ok = send_trigger_reset(on, &request, |sent| {
                        attempts += 1;
                        assert_eq!(sent, request.as_slice());
                        if attempts == 1 { first } else { second }
                    });
                    assert_eq!(attempts, count);
                    assert_eq!(ok, expected);
                }
                assert!(!reset_complete(true, 0, len));
                assert!(!reset_complete(true, len as u32 - 1, len));
                assert!(reset_complete(true, len as u32, len));
                assert!(reset_complete(false, 0, len));
            }
        }
    }

    #[test]
    fn native_hid_slots_keep_rumble_owners_when_a_lower_slot_disconnects() {
        use super::super::{PADS, PadState};
        use super::hid_for_slot;
        let mut owners = [u64::MAX; PADS];
        let a = PadState { buttons: 1, ..PadState::default() };
        let b = PadState { buttons: 2, ..PadState::default() };
        let poll = |owners: &mut [u64; PADS], pads: &[(u64, PadState)]| {
            for slot in 1..owners.len() {
                owners[slot] = hid_for_slot(slot, pads, |i| owners[i]).map_or(u64::MAX, |(id, _)| id);
            }
            *owners
        };
        assert_eq!(poll(&mut owners, &[(7, a), (8, b)]), [u64::MAX, 7, 8, u64::MAX]);
        assert_eq!(poll(&mut owners, &[(8, b)]), [u64::MAX, u64::MAX, 8, u64::MAX]);
        assert_eq!(poll(&mut owners, &[(8, b), (9, a)]), [u64::MAX, 9, 8, u64::MAX]);
        assert_eq!(poll(&mut owners, &[(9, a), (8, b)]), [u64::MAX, 9, 8, u64::MAX]);
    }

    #[test]
    fn an_xinput_takeover_releases_its_hid_owner_first() {
        use super::super::{PADS, PadState};
        use super::{hid_for_slot, read_xinput_slots};
        let mut owners = [u64::MAX, 7, 8, 9];
        let pressed = PadState { buttons: 1, ..PadState::default() };
        let other = PadState::default();
        let pads = [(7, other), (8, other), (9, pressed)];
        let xinput = read_xinput_slots(|slot| (slot == 3).then_some(other), |slot| owners[slot] = u64::MAX);
        let readings: [Option<PadState>; PADS] = std::array::from_fn(|slot| {
            xinput[slot].or_else(|| {
                let (id, state) = hid_for_slot(slot, &pads, |i| owners[i])?;
                owners[slot] = id;
                Some(state)
            })
        });
        assert_eq!(readings[0].map(|p| p.buttons), Some(1));
        assert_eq!(owners, [9, 7, 8, u64::MAX]);
    }

    /// A trigger that stops a few percent short of its end reads as fully
    /// pressed, and the pull stays proportional below that (larpcity 088add1).
    #[test]
    fn a_trigger_reads_full_a_little_before_its_end() {
        use super::super::PadState;
        use super::FullHold;
        let read = |left: u8, right: u8| {
            let mut state = PadState {
                left_trigger: f32::from(left) / 255.0,
                right_trigger: f32::from(right) / 255.0,
                ..PadState::default()
            };
            FullHold::default().apply(&mut state);
            (state.left_trigger, state.right_trigger)
        };
        assert_eq!(read(243, 255), (1.0, 1.0));
        assert_eq!(read(249, 243), (1.0, 1.0));
        let (short, rest) = read(242, 0);
        assert!(short < 1.0 && (short - 242.0 / 255.0 / 0.95).abs() < 1e-6, "{short}");
        assert_eq!(rest, 0.0);
    }

    /// A trigger held at its end under resistance or vibration stays full
    /// until let back below 80% (GimzzyLarp a70cd23 / Palmline b7661fc).
    #[test]
    fn a_trigger_held_at_its_end_reads_full_while_effects_push_it() {
        use super::{FullHold, parse, Sony};
        let mut hold = FullHold::default();
        let mut read = |r2: u8| {
            let mut report = [0u8; 64];
            report[0] = 0x01;
            report[1..5].copy_from_slice(&[128; 4]);
            report[8] = 0x08; // D-pad centred
            report[6] = r2;
            let mut state = parse(Sony::DualSense, &report, false).unwrap();
            hold.apply(&mut state);
            assert_eq!(state.left_trigger, 0.0);
            state.right_trigger
        };
        // Part of the way, never at the end: proportional, nothing held.
        assert_eq!(read(0), 0.0);
        assert!(read(128) < read(180));
        assert!(read(235) < 1.0);
        assert!(read(226) < read(235));
        // At the end, stopped short by the resistance, then pushed about.
        assert_eq!(read(245), 1.0);
        for r2 in [238, 226, 255, 231, 244, 225, 249, 208] {
            assert_eq!(read(r2), 1.0, "R2 at {r2}");
        }
        // Let back: the pull counts again, and does not catch on the way up.
        assert!(read(190) < 0.8);
        assert!(read(235) < 1.0);
        assert_eq!(read(0), 0.0);
    }

    /// An effect the title keeps on one trigger leaves the other trigger
    /// to `SetRumble`'s level; a trigger with an effect of its own keeps it.
    #[test]
    fn an_effect_on_one_trigger_leaves_the_other_to_its_level() {
        use super::{Triggers, per_trigger};
        let mut weapon = [0u8; 11];
        weapon[..4].copy_from_slice(&[0x25, 0x44, 0x00, 0x07]);
        let mut level = [0u8; 11];
        level[0] = 0x26;
        level[9] = 40;
        let built = Triggers { left: [0; 11], right: weapon };
        let levels = Triggers { left: level, right: level };
        assert_eq!(per_trigger(built, levels), Triggers { left: level, right: weapon });
        assert_eq!(per_trigger(Triggers::default(), levels), levels, "no effect: the levels");
        assert_eq!(per_trigger(built, Triggers::default()), built, "no level: the effects");
    }

    #[test]
    fn a_playstation_pad_is_found_by_its_device_path() {
        use super::{Sony, in_path};
        let usb = r"\\?\HID#VID_054C&PID_0CE6&MI_03#8&1a2b3c&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let bluetooth = r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#9&2b3c4d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let edge = r"\\?\HID#VID_054C&PID_0DF2#7&aa&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let ds4 = r"\\?\HID#VID_054C&PID_09CC#7&bb&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let xbox = r"\\?\HID#VID_045E&PID_0B13&IG_00#7&cc&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let sony_other = r"\\?\HID#VID_054C&PID_1234#7&dd&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(in_path(usb), Some(Sony::DualSense));
        assert_eq!(in_path(bluetooth), Some(Sony::DualSense));
        assert_eq!(in_path(edge), Some(Sony::DualSense));
        assert_eq!(in_path(ds4), Some(Sony::DualShock4));
        assert_eq!(in_path(xbox), None);
        assert_eq!(in_path(sony_other), None);
        // Sony headphones share the vendor id: not a pad.
        let headphones = r"\\?\hid#{0000111e-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0d58#a&2&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(in_path(headphones), None);
        assert_eq!(in_path("no ids here"), None);
    }

    use super::*;

    #[test]
    fn the_pairing_report_holds_the_address() {
        let mut pairing = [0u8; 20];
        pairing[0] = 0x09;
        pairing[1..7].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(mac(&pairing), Some([1, 2, 3, 4, 5, 6]));
        // a pad that answered with nothing cannot be told apart
        assert_eq!(mac(&[0x09; 1]), None);
        assert_eq!(mac(&[0x09, 0, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn a_usb_report_reads_as_a_pad() {
        let mut report = [0u8; 64];
        report[0] = 0x01;
        report[1..5].copy_from_slice(&[0, 255, 128, 128]); // left stick: left, down
        report[5] = 255; // L2
        report[8] = 0x20 | 2; // cross, D-pad right
        report[9] = 0x20 | 0x01; // options, L1
        let pad = parse(Sony::DualSense, &report, false).unwrap();
        assert_eq!(pad.buttons, A | RIGHT | MENU | LEFT_SHOULDER);
        assert_eq!(
            (pad.left_x, pad.left_y, pad.left_trigger),
            (-1.0, -1.0, 1.0)
        );
        assert!(pad.right_x.abs() < 0.01 && pad.right_y.abs() < 0.01);
    }

    #[test]
    fn bluetooth_reports_read_one_byte_further_in() {
        let mut report = [0u8; 78];
        report[0] = 0x31;
        report[2..6].copy_from_slice(&[128, 0, 255, 128]); // left up, right right
        report[7] = 255; // R2
        report[9] = 0x80 | 8; // triangle, D-pad centred
        let pad = parse(Sony::DualSense, &report, true).unwrap();
        assert_eq!(pad.buttons, Y);
        assert_eq!(
            (pad.left_y, pad.right_x, pad.right_trigger),
            (1.0, 1.0, 1.0)
        );
        // the same bytes over USB are not a pad report
        assert_eq!(parse(Sony::DualSense, &report, false), None);
    }

    #[test]
    fn the_short_bluetooth_report_reads_too() {
        let mut report = [0u8; 78];
        report[0] = 0x01;
        report[1..5].copy_from_slice(&[128; 4]);
        report[5] = 0x40 | 4; // circle, D-pad down
        report[7] = 0x02; // touchpad click
        report[8] = 128; // L2 halfway
        let pad = parse(Sony::DualSense, &report, true).unwrap();
        assert_eq!(pad.buttons, B | DOWN | VIEW);
        assert!((pad.left_trigger - 0.5).abs() < 0.01);
    }

    // Ported from VIscosity's hid.rs tests (commit d8db7a0), adapted to
    // this reader: sticks centre at 127.5 here, so 128 reads as nearly 0.

    /// A DualSense USB report: sticks, triggers, counter, three button
    /// bytes, the rest zero.
    fn dualsense_usb(sticks: [u8; 4], triggers: [u8; 2], buttons: [u8; 3]) -> Vec<u8> {
        let mut r = vec![0u8; 64];
        r[0] = 0x01;
        r[1..5].copy_from_slice(&sticks);
        r[5..7].copy_from_slice(&triggers);
        r[8..11].copy_from_slice(&buttons);
        r
    }

    fn at_rest(v: f32) -> bool {
        v.abs() < 0.01
    }

    #[test]
    fn a_dualsense_on_usb_reads_as_a_console_pad() {
        // Cross, R1, Options, D-pad down-left; left stick fully up and
        // left, right stick at rest, L2 full.
        let r = dualsense_usb([0, 0, 128, 128], [255, 0], [0x20 | 5, 0x02 | 0x20, 0]);
        let pad = parse(Sony::DualSense, &r, false).unwrap();
        assert_eq!(pad.buttons, A | RIGHT_SHOULDER | MENU | DOWN | LEFT);
        assert_eq!((pad.left_x, pad.left_y), (-1.0, 1.0));
        assert!(at_rest(pad.right_x) && at_rest(pad.right_y));
        assert_eq!((pad.left_trigger, pad.right_trigger), (1.0, 0.0));
    }

    #[test]
    fn a_dualsense_on_bluetooth_reads_in_both_report_forms() {
        // The full report: the USB layout one byte later.
        let usb = dualsense_usb([255, 255, 0, 255], [0, 128], [0x80 | 8, 0x40, 0x02]);
        let mut full = vec![0x31, 0x00];
        full.extend(&usb[1..]);
        full.resize(78, 0);
        let pad = parse(Sony::DualSense, &full, true).unwrap();
        assert_eq!(pad, parse(Sony::DualSense, &usb, false).unwrap());
        assert_eq!(pad.buttons, Y | LEFT_STICK | VIEW);
        assert_eq!(
            (pad.left_x, pad.left_y, pad.right_x, pad.right_y),
            (1.0, -1.0, -1.0, -1.0)
        );
        // The short report before the full ones are asked for: buttons
        // before triggers.
        let short = [0x01, 128, 128, 128, 128, 0x10, 0x01, 0, 0, 255];
        let pad = parse(Sony::DualSense, &short, true).unwrap();
        assert_eq!(pad.buttons, X | UP | LEFT_SHOULDER);
        assert_eq!(pad.right_trigger, 1.0);
    }

    #[test]
    fn a_dualshock_4_reads_on_usb_and_bluetooth() {
        let mut usb = vec![0u8; 64];
        usb[0] = 0x01;
        usb[1..5].copy_from_slice(&[128, 128, 255, 0]);
        usb[5] = 0x40 | 2; // circle, D-pad right
        usb[6] = 0x10 | 0x80; // share, R3
        usb[7] = 0x02; // touchpad click
        usb[8] = 0;
        usb[9] = 255;
        let pad = parse(Sony::DualShock4, &usb, false).unwrap();
        assert_eq!(pad.buttons, B | RIGHT | VIEW | RIGHT_STICK);
        assert_eq!(
            (pad.right_x, pad.right_y, pad.right_trigger),
            (1.0, 1.0, 1.0)
        );
        assert!(at_rest(pad.left_x) && at_rest(pad.left_y) && pad.left_trigger == 0.0);
        // The same 0x01 report on Bluetooth, before the full ones: the 10
        // bytes the pad sends then.
        assert_eq!(parse(Sony::DualShock4, &usb[..10], true), Some(pad));
        // The full Bluetooth report: two bytes further in.
        let mut bt = vec![0x11, 0xC0, 0x00];
        bt.extend(&usb[1..]);
        bt.resize(547, 0);
        assert_eq!(parse(Sony::DualShock4, &bt, true), Some(pad));
        // Reports that are not input state, or too short.
        assert_eq!(parse(Sony::DualShock4, &[0x05, 0, 0], false), None);
        assert_eq!(parse(Sony::DualShock4, &usb[..9], false), None);
        assert_eq!(parse(Sony::DualSense, &[], false), None);
        // A DualShock 4 report is not a DualSense's, nor the other way.
        assert_eq!(parse(Sony::DualSense, &bt, true), None);
        assert_eq!(parse(Sony::DualShock4, &[0x31; 78], true), None);
    }

    #[test]
    fn the_adapter_without_a_pad_reads_as_no_pad() {
        let mut report = [0u8; 64];
        report[0] = 0x01;
        assert!(!dongle_empty(&report));
        report[31] = 0x04;
        assert!(dongle_empty(&report));
        // only the 64-byte USB report says so
        assert!(!dongle_empty(&report[..32]));
    }

    #[test]
    fn a_bluetooth_serial_number_holds_the_address_last_byte_first() {
        let pairing = Some([0x56, 0x34, 0x12, 0xEF, 0xCD, 0xAB]);
        assert_eq!(serial_mac("abcdef123456"), pairing);
        assert_eq!(serial_mac("AB:CD:EF:12:34:56"), pairing);
        assert_eq!(serial_mac("ab-cd-ef-12-34-56"), pairing);
        assert_eq!(serial_mac("000000000000"), None);
        assert_eq!(serial_mac("abcdef12345"), None);
        assert_eq!(serial_mac("abcdef1234567"), None);
        assert_eq!(serial_mac("Wireless Controller"), None);
        assert_eq!(serial_mac(""), None);
    }

    #[test]
    fn the_crc_is_ieee_crc_32() {
        assert_eq!(crc32(&[b"1234", b"56789"]), 0xCBF4_3926);
    }

    #[test]
    fn rumble_reports_put_the_motors_where_sony_reads_them() {
        let r = rumble_report(Sony::DualSense, false, 48, 0xFF00, 0x8000, Triggers::default());
        assert_eq!(r.len(), 48);
        assert_eq!(&r[..5], &[0x02, 0x03, 0x00, 0x80, 0xFF]);
        let r = rumble_report(Sony::DualShock4, false, 32, 0x1000, 0x2000, Triggers::default());
        assert_eq!(r.len(), 32);
        assert_eq!(&r[..6], &[0x05, 0x01, 0x00, 0x00, 0x20, 0x10]);
        // Over Bluetooth the CRC ends the 78-byte report however long the
        // write is.
        for pad in [Sony::DualSense, Sony::DualShock4] {
            for length in [78, 547] {
                let r = rumble_report(pad, true, length, 0xFFFF, 0, Triggers::default());
                assert_eq!(r.len(), length);
                let crc = crc32(&[&[0xA2], &r[..74]]);
                assert_eq!(&r[74..78], &crc.to_le_bytes());
                assert!(r[78..].iter().all(|&b| b == 0));
            }
        }
        let r = rumble_report(Sony::DualSense, true, 547, 0xFFFF, 0, Triggers::default());
        assert_eq!(&r[..7], &[0x31, 0x00, 0x10, 0x03, 0x00, 0x00, 0xFF]);
        let r = rumble_report(Sony::DualShock4, true, 547, 0xFFFF, 0, Triggers::default());
        assert_eq!(&r[..8], &[0x11, 0xC0, 0x00, 0x01, 0x00, 0x00, 0x00, 0xFF]);
    }

    #[test]
    fn dualsense_reports_carry_trigger_effects() {
        let triggers = Triggers {
            right: [0x06, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            left: [0x03, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20],
        };
        // Still motors: no rumble emulation, so the audio haptics play on.
        let r = rumble_report(Sony::DualSense, false, 48, 0, 0, triggers);
        assert_eq!(r[1], 0x04 | 0x08);
        assert_eq!(&r[11..22], &triggers.right);
        assert_eq!(&r[22..33], &triggers.left);

        // Bluetooth moves the shared part three bytes in, so the effects do
        // too.
        let r = rumble_report(Sony::DualSense, true, 547, 0, 0, triggers);
        assert_eq!(r[3], 0x04 | 0x08);
        assert_eq!(&r[13..24], &triggers.right);
        assert_eq!(&r[24..35], &triggers.left);

        // The DualShock 4 has no adaptive triggers; only the motors.
        let r = rumble_report(Sony::DualShock4, false, 32, 0, 0, triggers);
        assert_eq!(r[1], 0x01);
        assert!(r[2..].iter().all(|&b| b == 0));
    }

    /// A DualSense report turns on rumble emulation, and with it switches
    /// off audio haptics, only while a motor runs (as SDL does): trigger or
    /// light-bar reports with still motors leave the audio haptics playing
    /// (larpcity/larp#3116 via funk-larp 50bc6834). `LARP_DS_HAPTICS_FLAGS=0`
    /// restores the old 0x03 on every DualSense report.
    #[test]
    fn still_motors_leave_the_audio_haptics_on() {
        let still = rumble_report(Sony::DualSense, false, 48, 0, 0, Triggers::default());
        assert_eq!(still[1] & 0x03, 0, "no rumble emulation, audio haptics on");
        let still_bt = rumble_report(Sony::DualSense, true, 78, 0, 0, Triggers::default());
        assert_eq!(still_bt[3] & 0x03, 0);
        let running = rumble_report(Sony::DualSense, false, 48, 0x4000, 0, Triggers::default());
        assert_eq!(running[1] & 0x03, 0x03);
        // The exit report stops the motors for sure.
        let release = rumble_report_player(
            Sony::DualSense,
            false,
            48,
            0,
            0,
            Triggers::default(),
            None,
            None,
            true,
        );
        assert_eq!(release[1] & 0x03, 0x03);
        // A DualShock 4 has no audio haptics: its motor flag stays.
        let ds4 = rumble_report(Sony::DualShock4, false, 32, 0, 0, Triggers::default());
        assert_eq!(ds4[1] & 0x01, 0x01);
        // The rollback switch keeps 0x03 on a still DualSense report.
        assert_eq!(haptics_flags_for(Sony::DualSense, 0, 0, false, false), 0x03);
        assert_eq!(haptics_flags_for(Sony::DualSense, 0, 0, false, true), 0x00);
        assert_eq!(haptics_flags_for(Sony::DualSense, 0, 1, false, true), 0x03);
        assert_eq!(haptics_flags_for(Sony::DualSense, 0, 0, true, true), 0x03);
        // A nonzero-to-zero motor change is a stop (0x03); zero-to-zero or
        // running reports are not.
        assert!(motors_stopping((0x4000, 0), (0, 0)));
        assert!(!motors_stopping((0, 0), (0, 0)));
        assert!(!motors_stopping((0, 0), (0x4000, 0)));
        assert!(!motors_stopping((0x1000, 0), (0x4000, 0)));
    }

    #[test]
    fn trigger_modes_map_the_title_effect_types() {
        assert_eq!(effect(3, [0.0, 1.0, 0.5])[0], 0x21); // slope -> 10-zone ramp
        assert_eq!(effect(4, [0.5, 0.0, 0.0])[0], 0x26); // vibration
        assert_eq!(effect(6, [0.2, 0.8, 1.0])[0], 0x25); // weapon
        assert_eq!(effect(7, [0.2, 0.8, 1.0])[0], 0x21);
        assert_eq!(effect(59, [0.0, 0.0, 0.0])[0], 0x05); // zero strength -> off
        assert_eq!(effect(10, [0.0; 3])[0], 0);
        // Range-aware weapon (0.5..=1.0 -> zones 5..=9): mask 0b11_1110_0000 = 0x03E0.
        let weapon = effect(6, [0.5, 1.0, 1.0]);
        assert_eq!(weapon[0], 0x25);
        assert_eq!(&weapon[1..3], &[0xE0, 0x03]);
    }

    #[test]
    fn trigger_levels_use_the_vibration_form_and_release_cleanly() {
        let eff = vibration(1.0);
        assert_eq!(eff[0], 0x26);
        assert_eq!(&eff[1..3], &[0xFF, 0x03]);
        assert_eq!(&eff[3..7], &[0xFF, 0xFF, 0xFF, 0x3F]);
        assert_eq!(eff[9], 80);
        assert_eq!(vibration(0.0), [0u8; 11]);

        let active = Triggers {
            left: eff,
            right: [0u8; 11],
        };
        let released = resolve_trigger_transition(active, Triggers::default());
        assert_eq!(released.left, effect_off());
        assert_eq!(released.right, [0u8; 11]);
    }

    /// #875 (larp 1.2.0, LarpCeption): a level below the lowest step is no
    /// effect, not the all-zones payload with packed force 0.
    #[test]
    fn a_level_below_the_lowest_step_is_no_effect() {
        assert_eq!(vibration_as(0.05, false, true), [0u8; 11]);
        assert_eq!(vibration_as(0.05, true, true), [0u8; 11]);
        assert_eq!(vibration_as(f32::NAN, false, true), [0u8; 11]);
        // `LARP_DS_LIFECYCLE=0`: the old payload, the lowest step on every zone.
        assert_eq!(vibration_as(0.05, false, false), zone_effect(0x26, 0, 31));
        assert_eq!(vibration_as(0.05, true, false), zone_effect(0x21, 0, 0));
        // The first real step still plays ...
        let low = vibration_as(0.1, false, true);
        assert_eq!(low[0], 0x26);
        assert_eq!(low, zone_effect(0x26, 1, 33));
        // ... and is released when the level drops below it.
        let held = Triggers {
            left: [0; 11],
            right: low,
        };
        let next = Triggers {
            left: [0; 11],
            right: vibration_as(0.05, false, true),
        };
        assert_eq!(resolve_trigger_transition(held, next).right, effect_off());
    }

    #[test]
    fn title_presets_encode_multi_position_and_lightbar() {
        let pistol = title_presets::resistance([1, 1, 1, 1, 1, 1, 1, 1, 2, 1]);
        assert_eq!(pistol[0], 0x21);
        assert_eq!(&pistol[1..3], &[0xFF, 0x03]);
        // Zone 8 has strength 2 (encoded 1), others have strength 1 (encoded 0).
        let packed = u32::from_le_bytes(pistol[3..7].try_into().unwrap());
        assert_eq!((packed >> (3 * 8)) & 0x7, 1);
        assert_eq!((packed >> (3 * 7)) & 0x7, 0);

        let brake = title_presets::resistance(title_presets::VEH_BRAKE_HEAVY);
        assert_eq!(brake[0], 0x21);
        // Zones 0..=2 disabled (0), zones 3..=9 enabled -> 0b11_1111_1000 = 0x03F8.
        assert_eq!(&brake[1..3], &[0xF8, 0x03]);

        let usb = rumble_report_with_lightbar(
            Sony::DualSense,
            false,
            48,
            0,
            0,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_MAGENTA),
        );
        assert_eq!(usb[2] & 0x04, 0x04);
        assert_eq!(&usb[45..48], &[0xF3, 0x30, 0xD9]);

        let bt = rumble_report_with_lightbar(
            Sony::DualSense,
            true,
            547,
            0,
            0,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_RED),
        );
        assert_eq!(bt[4] & 0x04, 0x04);
        assert_eq!(&bt[47..50], &[0xFF, 0x00, 0x00]);
    }

    /// The player LED (larp-duelsense d59d17f): untouched by default, lit or
    /// cleared on request, and the old report is unchanged without it.
    #[test]
    fn player_led_is_opt_in_per_report() {
        let old = rumble_report_with_lightbar(
            Sony::DualSense, false, 48, 0, 0, Triggers::default(), None,
        );
        assert_eq!(old[1], 0x00);
        let none = rumble_report_player(
            Sony::DualSense, false, 48, 0, 0, Triggers::default(), None, None, false,
        );
        assert_eq!(none[..48], old[..48]);
        let on = rumble_report_player(
            Sony::DualSense, false, 48, 0, 0, Triggers::default(), None, Some(true), false,
        );
        assert_eq!((on[2], on[44]), (0x10, 0x04));
        let off = rumble_report_player(
            Sony::DualSense, false, 48, 0, 0, Triggers::default(), None, Some(false), false,
        );
        assert_eq!((off[2], off[44]), (0x10, 0));
    }

    /// The colour words: off, the PlayStation blue, and the named presets;
    /// a six-byte value that is not six ASCII hex digits is no colour and no
    /// panic (larpcity 32fbe23, d6fd79f).
    #[test]
    fn lightbar_colour_parses_off_blue_and_six_hex_digits_only() {
        use super::{LIGHTBAR_DEFAULT, parse_lightbar_color, title_presets};
        assert_eq!(parse_lightbar_color("off"), Some([0, 0, 0]));
        assert_eq!(parse_lightbar_color(" OFF "), Some([0, 0, 0]));
        assert_eq!(parse_lightbar_color("blue"), Some(LIGHTBAR_DEFAULT));
        assert_eq!(parse_lightbar_color("#FF0080"), Some([0xFF, 0x00, 0x80]));
        assert_eq!(parse_lightbar_color("ff0080"), Some([0xFF, 0x00, 0x80]));
        assert_eq!(parse_lightbar_color("red "), Some(title_presets::LIGHTBAR_RED));
        assert_eq!(parse_lightbar_color("invalid"), None);
        // A zero-width space and three digits: six bytes, four characters.
        assert_eq!(parse_lightbar_color("\u{200b}123"), None);
        assert_eq!(parse_lightbar_color("+1+2+3"), None);
        assert_eq!(parse_lightbar_color("12345g"), None);
    }

    /// The F10 row's colour wins over the environment's and the title's, and
    /// "dynamic" gives the light bar back (larpcity 32fbe23).
    #[test]
    fn a_live_lightbar_choice_wins_and_dynamic_gives_it_back() {
        use super::{
            LIGHTBAR_DEFAULT, LIVE_LIGHTBAR, TITLE_LIGHTBAR, lightbar, set_live_lightbar,
            title_presets,
        };
        static STATE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = STATE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                *LIVE_LIGHTBAR
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                *TITLE_LIGHTBAR
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            }
        }
        let _reset = Reset;

        set_live_lightbar(Some("off"));
        assert_eq!(lightbar(), Some([0, 0, 0]));
        set_live_lightbar(Some("magenta"));
        assert_eq!(lightbar(), Some(title_presets::LIGHTBAR_MAGENTA));
        set_live_lightbar(Some("blue"));
        assert_eq!(lightbar(), Some(LIGHTBAR_DEFAULT));
        set_live_lightbar(Some("dynamic"));
        assert_eq!(lightbar(), Some(LIGHTBAR_DEFAULT));
        *TITLE_LIGHTBAR
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(title_presets::LIGHTBAR_RED);
        assert_eq!(lightbar(), Some(title_presets::LIGHTBAR_RED));
    }

    /// The row's trigger rumble style wins over the environment's, and unset
    /// goes back to it (larpcity 174ff25).
    #[test]
    fn the_trigger_rumble_style_row_wins_over_the_environment() {
        use super::{set_trigger_rumble_style, trigger_rumble_wall};
        static STATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let was = trigger_rumble_wall();
        set_trigger_rumble_style(Some(true));
        assert!(trigger_rumble_wall());
        set_trigger_rumble_style(Some(false));
        assert!(!trigger_rumble_wall());
        set_trigger_rumble_style(None);
        assert_eq!(trigger_rumble_wall(), was);
    }

    /// The title's light bar effects (target 4): type 1 carries the colour,
    /// type 2 the PS5 build's default; other types leave it as it is.
    #[test]
    fn title_light_bar_effects_give_their_colour() {
        let mut values = [0u8; 16];
        values[..4].copy_from_slice(&[0xFF, 0x00, 0x20, 0x99]);
        assert_eq!(lightbar_effect(1, values), Some([0xFF, 0x00, 0x20]));
        assert_eq!(lightbar_effect(2, values), Some(LIGHTBAR_DEFAULT));
        assert_eq!(lightbar_effect(0, values), None);
        assert_eq!(lightbar_effect(5, values), None);
    }

    #[test]
    fn strength_reads_percent_and_defaults_to_full() {
        use super::parse_strength;
        assert_eq!(parse_strength(None), 100);
        assert_eq!(parse_strength(Some("50%")), 50);
        assert_eq!(parse_strength(Some(" 25 ")), 25);
        assert_eq!(parse_strength(Some("200%")), 100);
        assert_eq!(parse_strength(Some("full")), 100);
        assert_eq!(parse_strength(Some("0")), 10);
    }

    #[test]
    fn sony_pads_are_known_by_vendor_and_product() {
        assert_eq!(Sony::of(0x054C, 0x0CE6), Some(Sony::DualSense));
        assert_eq!(Sony::of(0x054C, 0x0DF2), Some(Sony::DualSense));
        assert_eq!(Sony::of(0x054C, 0x05C4), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x09CC), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x0BA0), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x0268), None); // DualShock 3
        assert_eq!(Sony::of(0x045E, 0x0B12), None);
    }

    #[test]
    fn battery_and_mute_parse_usb_and_bluetooth_reports() {
        let mut usb = [0u8; 64];
        usb[0] = 0x01;
        usb[10] = 0x04; // mute pressed
        usb[53] = 0x08; // discharging, level 8 -> 80%
        assert_eq!(
            parse_dualsense_battery(&usb, false),
            Some(Battery { pct: 80, charging: false, discharging: true })
        );
        assert_eq!(parse_dualsense_mute(&usb, false), Some(true));

        usb[53] = 0x1F; // charging, raw level 15 clamped to 10 -> 100%
        usb[10] = 0x00;
        assert_eq!(
            parse_dualsense_battery(&usb, false),
            Some(Battery { pct: 100, charging: true, discharging: false })
        );
        assert_eq!(parse_dualsense_mute(&usb, false), Some(false));

        let mut bt = [0u8; 78];
        bt[0] = 0x31;
        bt[11] = 0x04;
        bt[54] = 0x01; // discharging, level 1 -> 10%
        assert_eq!(
            parse_dualsense_battery(&bt, true),
            Some(Battery { pct: 10, charging: false, discharging: true })
        );
        assert_eq!(parse_dualsense_mute(&bt, true), Some(true));
        assert_eq!(parse_dualsense_battery(&[0x01; 10], false), None);
    }

    #[test]
    fn mute_led_and_low_battery_pulse_encode_cleanly() {
        let r = rumble_report_full(
            Sony::DualSense,
            false,
            48,
            0,
            0,
            Triggers::default(),
            None,
            None,
            Some(true),
            false,
        );
        assert_eq!(r[2] & 0x01, 0x01);
        assert_eq!(r[9], 1);

        let a = low_battery_color(0);
        let b = low_battery_color(600);
        assert_ne!(a, b);
        assert!(a[0] > 0 && b[0] > a[0] && b[2] == 0);
    }

    #[test]
    fn status_writer_writes_atomically_throttles_and_removes_on_clear() {
        let dir = std::env::temp_dir().join(format!("larp-pad-status-test-{}", std::process::id()));
        let path = dir.join("pad-status.json");
        let mut writer = StatusWriter::new(Some(path.clone()));
        let t0 = std::time::Instant::now();
        let snap = StatusSnapshot {
            name: "DualSense",
            bluetooth: true,
            battery_pct: Some(85),
            charging: false,
            bt_link_hz: Some(250),
            haptics_active: true,
        };
        writer.update(snap, t0);
        let text = std::fs::read_to_string(&path).expect("pad-status.json written");
        assert!(text.contains("\"name\":\"DualSense\""), "{text}");
        assert!(text.contains("\"transport\":\"bt\""), "{text}");
        assert!(text.contains("\"batteryPct\":85"), "{text}");
        assert!(text.contains("\"charging\":false"), "{text}");
        assert!(text.contains("\"btLinkHz\":250"), "{text}");
        assert!(text.contains("\"hapticsActive\":true"), "{text}");
        assert!(text.contains("\"updatedUnixMs\":"), "{text}");

        writer.clear();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With a pad connected: sends the fixed test effect (feedback on the
    /// right trigger, a weapon stop on the left) for a few seconds. A pad that
    /// takes it is easy to tell from one that does not.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a pad: cargo test -p darner-hle connected_playstation_triggers -- --ignored --nocapture"]
    fn connected_playstation_triggers() {
        use std::time::{Duration, Instant};
        // `test_mode` is read once, and nothing else has asked yet.
        // SAFETY: this test runs by itself; no other thread reads the environment.
        unsafe { std::env::set_var("LARP_DS_TRIGGERS", "2") };
        let found = Instant::now();
        while pads().is_empty() && found.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("sending the fixed trigger effect for 8 seconds");
        std::thread::sleep(Duration::from_secs(8));
    }

    /// With a pad connected: rumbles each PlayStation pad for a second, then
    /// prints every change of state for `DARNER_PAD_SECONDS` (default 20).
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a pad: cargo test -p darner-hle connected_playstation_pads -- --ignored --nocapture"]
    fn connected_playstation_pads() {
        use std::time::{Duration, Instant};
        let found = Instant::now();
        while pads().is_empty() && found.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let ids: Vec<u64> = pads().iter().map(|&(id, _)| id).collect();
        eprintln!("PlayStation pads: {ids:?}");
        for &id in &ids {
            rumble(id, 0xFFFF, 0x8000);
        }
        std::thread::sleep(Duration::from_secs(1));
        for &id in &ids {
            rumble(id, 0, 0);
        }
        let seconds = std::env::var("DARNER_PAD_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(20);
        let end = Instant::now() + Duration::from_secs(seconds);
        let mut last = Vec::new();
        while Instant::now() < end {
            let now = pads();
            if now != last {
                for (id, pad) in &now {
                    eprintln!(
                        "pad {id}: buttons {:#06x} lt {:.2} rt {:.2} left ({:.2}, {:.2}) right ({:.2}, {:.2})",
                        pad.buttons,
                        pad.left_trigger,
                        pad.right_trigger,
                        pad.left_x,
                        pad.left_y,
                        pad.right_x,
                        pad.right_y
                    );
                }
                last = now;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}
