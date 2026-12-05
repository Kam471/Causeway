//! DualSense extras on the pads SDL owns (`super::sdl`): adaptive-trigger
//! effects (the title's trigger rumble, and the title's own effects through
//! a hook when its numbers are given), and the light bar colour.
//!
//! Ported from Causeway (`crates/victory-hle/src/modules/gameinput/playstation.rs`,
//! GPL-3.0), which took them from Darner (cf3065b, 6da0e23, GPL-3.0): the
//! effect encodings, the release rules, the title's effect types and the hook.
//! Causeway writes its own HID output reports; here SDL owns the pad, so the
//! effects go out as the effects part of Sony's output report through
//! `SDL_SendGamepadEffect` (SDL adds the report header and, on Bluetooth, the
//! CRC), and the light bar through `SDL_SetGamepadLED`. The motors stay with
//! `SDL_RumbleGamepad` as before.
//!
//! Switches (read once):
//! - `LARP_DS_TRIGGERS`: `1` (default) the title's trigger rumble and its own
//!   effects, `0` off (larp as before), `2` a fixed strong test effect, `3`
//!   two of the title's PlayStation presets (brake curve left, rifle break
//!   right). Only acts with a DualSense open at the start.
//! - `LARP_DS_TRIGGER_RUMBLE=wall`: trigger rumble as a firm wall instead of
//!   a vibration.
//! - `LARP_DS_TRIGGER_HOOK=<apply>,<slot>,<image_max>`: where the hook goes
//!   (three hex numbers). Unset: the first line of `ds-trigger-hook.txt` in
//!   `LARP_DATA_DIR`, else in `%LOCALAPPDATA%\victory\` (Causeway's). These
//!   numbers are never kept in the source.
//! - `LARP_DS_EFFECTS_LOG=1`: logging only. The first effect of each kind and
//!   target the title builds is logged with the 16 bytes it carries; tells
//!   whether `+8` is a trigger selector (as larp reads it) or a target (as
//!   Darner does). Off by default.
//! - `LARP_DS_LIFECYCLE` (`0` restores larp as it was): what happens at the
//!   edges of an effect's life. A pad that comes or goes, or a game that
//!   ends, releases whatever a trigger still holds, whether or not
//!   `LARP_DS_TRIGGERS` is on; an empty effect list no longer releases a
//!   held effect; a packet SDL refused is tried again; the motors stop at
//!   the end even with the trigger feature off; and a hint that turns SDL's
//!   enhanced mode off is logged.
//! - `LARP_DS_WEAPON_ZONE` (`0` restores the ten-zone payload): a weapon or
//!   trigger-stop effect (the title's types 6 and 59) is sent the way mode
//!   `0x25` carries it, as a two-zone mask and one force.
//! - `LARP_DS_LIGHTBAR_TITLE` (`0` keeps the colour set at connect): the
//!   light bar shows `LARP_DS_LIGHTBAR`'s colour, else the title's own, and
//!   changes with it (police lights and the like).
//! - `LARP_DS_LIGHTBAR` (`#RRGGBB`, `red`, `amber`, `magenta`, `white`): the
//!   DualSense light bar colour. Unset: SDL's.
//! - `LARP_DS_TOUCHPAD` (`1` default, `0` off): the touchpad click is View, as
//!   on Causeway.
//! - `LARP_DS_PLAYER_INDEX` (`1` default, `0` off): each pad that opens gets
//!   its slot as SDL's player index, which lights the DualSense's player LEDs.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const SONY: u16 = 0x054C;

/// A DualSense or DualSense Edge, by SDL's vendor and product id.
pub(super) fn is_dualsense(vendor: u16, product: u16) -> bool {
    vendor == SONY && matches!(product, 0x0CE6 | 0x0DF2)
}

/// One adaptive-trigger effect: the eleven bytes Sony's output report
/// carries (mode, then ten parameters).
pub(super) type Trigger = [u8; 11];

/// The effect on each trigger. Mode 0 means no effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Triggers {
    pub left: Trigger,
    pub right: Trigger,
}

/// Adaptive-trigger and light bar presets of the title's PlayStation version
/// (its control settings), as Causeway has them.
pub(super) mod title_presets {
    use super::{Trigger, encode_multi_position};

    /// 10-zone strength curves (`0` off, `1..=8` resistance).
    pub const RIFLE_SHOTGUN_SNIPER: [u8; 10] = [1, 1, 1, 1, 1, 1, 1, 2, 2, 1];
    pub const VEH_BRAKE_HEAVY: [u8; 10] = [0, 0, 0, 2, 3, 5, 5, 3, 2, 2];

    pub const LIGHTBAR_MAGENTA: [u8; 3] = [0xF3, 0x30, 0xD9];
    pub const LIGHTBAR_RED: [u8; 3] = [0xFF, 0x00, 0x00];
    pub const LIGHTBAR_AMBER: [u8; 3] = [0x94, 0x4F, 0x00];
    pub const LIGHTBAR_WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];

    pub fn resistance(strengths: [u8; 10]) -> Trigger {
        encode_multi_position(0x21, strengths, 0)
    }
}

// ---------------------------------------------------------------- switches

/// `LARP_DS_TRIGGERS`'s value: `None` off, else `1`, `2` or `3`.
fn triggers_switch() -> Option<u8> {
    static MODE: std::sync::LazyLock<Option<u8>> = std::sync::LazyLock::new(|| {
        parse_triggers_switch(std::env::var("LARP_DS_TRIGGERS").ok().as_deref())
    });
    *MODE
}

/// Unset or blank is `1` (Causeway's Play-Wide sets `VICTORY_DS_TRIGGERS=1`);
/// `0`, `off` or anything else unknown is off.
fn parse_triggers_switch(value: Option<&str>) -> Option<u8> {
    match value.map(str::trim) {
        None | Some("") | Some("1") | Some("on") => Some(1),
        Some("2") => Some(2),
        Some("3") => Some(3),
        _ => None,
    }
}

/// Set by `super::sdl` when it opens a DualSense that SDL can send effects to.
static DUALSENSE_SEEN: AtomicBool = AtomicBool::new(false);

pub(super) fn note_dualsense() {
    DUALSENSE_SEEN.store(true, Ordering::Release);
}

/// Whether a DualSense was open at any point in this run.
fn dualsense_seen() -> bool {
    DUALSENSE_SEEN.load(Ordering::Acquire)
}

/// `LARP_DS_LIFECYCLE`: the effect's life at its edges — releases whatever a
/// trigger still holds whether or not the trigger feature is on, keeps a
/// held effect when the title's list is empty, retries a refused packet,
/// stops the motors at the end and logs a disabled enhanced mode. On unless
/// `0`; `0` is larp as it was.
pub(super) fn lifecycle() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        lifecycle_value(std::env::var("LARP_DS_LIFECYCLE").ok().as_deref())
    });
    *ON
}

fn lifecycle_value(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some("0" | "off"))
}

/// Whether the pads report the trigger motors, the title's trigger levels
/// are kept and the hook is placed: `LARP_DS_TRIGGERS` is not `0` and a
/// DualSense was open when the input started. Read once, when the title's
/// devices are made: the title asks which motors a pad has when it finds it,
/// so a DualSense connected later gets triggers from the next start (as on
/// Causeway). Otherwise Xbox pads and the keyboard keep their two motors.
pub(super) fn triggers_on() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let on = triggers_switch().is_some() && dualsense_seen();
        if triggers_switch().is_some() && !on {
            tracing::info!(
                "adaptive triggers: off, no DualSense at the start; pads report two motors"
            );
        }
        on
    });
    *ON
}

/// `LARP_DS_LIGHTBAR`'s colour.
pub(super) fn lightbar() -> Option<[u8; 3]> {
    static LIGHTBAR: std::sync::LazyLock<Option<[u8; 3]>> = std::sync::LazyLock::new(|| {
        let raw = std::env::var("LARP_DS_LIGHTBAR").ok()?;
        let colour = parse_lightbar_color(&raw);
        if colour.is_none() && !raw.trim().is_empty() {
            tracing::warn!("LARP_DS_LIGHTBAR `{raw}` is not a colour; the light bar is left alone");
        }
        colour
    });
    // `LARP_DS_LIGHTBAR` still wins over the title's own colour (Darner).
    shown_lightbar(*LIGHTBAR, title_lightbar())
}

/// The colour to show: the configured one, else the title's.
fn shown_lightbar(configured: Option<[u8; 3]>, title: Option<[u8; 3]>) -> Option<[u8; 3]> {
    configured.or(title)
}

/// The colour the PS5 build puts back with a type 2 effect on the light bar.
const LIGHTBAR_DEFAULT: [u8; 3] = [0, 0, 0x40];

/// The light bar colour the title's own effects asked for last (target 4 of
/// its effect objects: type 1 sets the colour from the bytes at `+0x10`,
/// type 2 puts the default back), as the PS5 build shows it. From Darner
/// (`playstation.rs`, lobomfz/VIctory-xmem#273, GPL-3.0). `None`: the pad's
/// own colour, or `LARP_DS_LIGHTBAR`'s.
static TITLE_LIGHTBAR: Mutex<Option<[u8; 3]>> = Mutex::new(None);

fn title_lightbar() -> Option<[u8; 3]> {
    *TITLE_LIGHTBAR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A light bar effect's colour: type 1 carries it in the first bytes at
/// `+0x10`, type 2 the default; another type for that target says nothing.
fn lightbar_effect(kind: i32, values: [u8; 16]) -> Option<[u8; 3]> {
    match kind {
        1 => Some([values[0], values[1], values[2]]),
        2 => Some(LIGHTBAR_DEFAULT),
        _ => None,
    }
}

/// `LARP_DS_LIGHTBAR_TITLE`: the light bar follows the title's colour, and
/// changes with it, instead of the one colour at connect. On unless `0`.
pub(super) fn lightbar_title() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        lightbar_title_value(std::env::var("LARP_DS_LIGHTBAR_TITLE").ok().as_deref())
    });
    *ON
}

fn lightbar_title_value(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some("0" | "off"))
}

/// `LARP_DS_TOUCHPAD`: the touchpad click is View (on unless `0`).
pub(super) fn touchpad_view() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        !matches!(
            std::env::var("LARP_DS_TOUCHPAD").as_deref().map(str::trim),
            Ok("0" | "off")
        )
    });
    *ON
}

/// `LARP_DS_PLAYER_INDEX`: a pad that opens is given its slot as SDL's player
/// index (on unless `0`), which is what the DualSense's five player LEDs and
/// SDL's default light bar colour come from.
pub(super) fn player_index() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        player_index_value(std::env::var("LARP_DS_PLAYER_INDEX").ok().as_deref())
    });
    *ON
}

fn player_index_value(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some("0" | "off"))
}

fn wall_rumble() -> bool {
    static WALL: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var("LARP_DS_TRIGGER_RUMBLE")
            .as_deref()
            .map(str::trim)
            == Ok("wall")
    });
    *WALL
}

/// `LARP_DS_WEAPON_ZONE`: a weapon effect as mode `0x25` carries it (a
/// two-zone mask and one force), not the ten-zone payload. On unless `0`.
fn weapon_zone() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        weapon_zone_value(std::env::var("LARP_DS_WEAPON_ZONE").ok().as_deref())
    });
    *ON
}

fn weapon_zone_value(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some("0" | "off"))
}

/// `LARP_DS_EFFECTS_LOG`: logs the title's effect kinds and targets once each.
pub(super) fn effects_log() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        effects_log_value(std::env::var("LARP_DS_EFFECTS_LOG").ok().as_deref())
    });
    *ON
}

fn effects_log_value(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some("1" | "on"))
}

pub(super) fn parse_lightbar_color(raw: &str) -> Option<[u8; 3]> {
    let s = raw.trim();
    for (names, colour) in [
        (&["red"][..], title_presets::LIGHTBAR_RED),
        (&["amber", "orange"][..], title_presets::LIGHTBAR_AMBER),
        (&["magenta", "pink"][..], title_presets::LIGHTBAR_MAGENTA),
        (&["white"][..], title_presets::LIGHTBAR_WHITE),
    ] {
        if names.iter().any(|name| s.eq_ignore_ascii_case(name)) {
            return Some(colour);
        }
    }
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

// ---------------------------------------------------------------- encodings

/// Releases a trigger (mode `0x05`).
pub(super) const fn effect_off() -> Trigger {
    [0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}

/// Both triggers released.
pub(super) const RELEASED_TRIGGERS: Triggers = Triggers {
    left: effect_off(),
    right: effect_off(),
};

/// Stands for an effect we did not send: a DualSense just opened may still
/// hold one from an earlier run that ended before it released it. Never
/// sent: [`resolve_trigger_transition`] turns it into a release.
pub(super) const UNKNOWN_TRIGGERS: Triggers = Triggers {
    left: [0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    right: [0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
};

/// A 10-zone strength array (`0` zone off, `1..=8` force) as the 11-byte
/// multi-position payload (`0x21` feedback, `0x25` weapon, `0x26` vibration
/// with `frequency_hz` at byte 9).
pub(super) fn encode_multi_position(mode: u8, strengths: [u8; 10], frequency_hz: u8) -> Trigger {
    let mut effect = [0u8; 11];
    let mut mask = 0u16;
    let mut packed = 0u32;
    for (zone, &strength) in strengths.iter().enumerate() {
        if strength == 0 {
            continue;
        }
        mask |= 1u16 << zone;
        packed |= u32::from(strength.min(8) - 1) << (3 * zone);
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

/// The same force (`0..=7`) on all ten zones.
fn zone_effect(mode: u8, force: u8, frequency: u8) -> Trigger {
    let mut effect = [0u8; 11];
    effect[0] = mode;
    effect[1] = 0xFF;
    effect[2] = 0x03;
    let force = u32::from(force.min(7));
    let bits = (0..10).fold(0u32, |bits, zone| bits | force << (3 * zone));
    effect[3..7].copy_from_slice(&bits.to_le_bytes());
    effect[9] = frequency;
    effect
}

fn param_to_zone(pos: f32) -> usize {
    (pos.clamp(0.0, 1.0) * 9.0).round() as usize
}

fn param_to_strength(val: f32) -> u8 {
    if val <= 0.0 {
        0
    } else {
        (val.clamp(0.0, 1.0) * 7.0).round() as u8 + 1
    }
}

/// A feedback, weapon or vibration effect over `start..=end`.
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

/// A weapon effect as mode `0x25` carries it: the two zone bits as a mask in
/// bytes 1-2 and one force in byte 3 (`0..=7`), not the ten-zone payload the
/// other multi-position modes take. Darner's encoder (`ps5_trigger.rs`,
/// GPL-3.0), whose bytes were tested on a pad: start 2, end 6 and full
/// strength are `[0x25, 0x44, 0x00, 0x07, ..]`. The zones are sent as the
/// title gives them (Darner also clamps them to 2..=8, which would move the
/// pull position asked for).
fn weapon_effect(start_pos: f32, end_pos: f32, strength: f32) -> Trigger {
    let start = param_to_zone(start_pos);
    let end = param_to_zone(end_pos).max(start);
    let force = param_to_strength(strength);
    if force == 0 {
        return effect_off();
    }
    let mask = (1u16 << start) | (1u16 << end);
    let mut effect = [0u8; 11];
    effect[0] = 0x25;
    effect[1..3].copy_from_slice(&mask.to_le_bytes());
    effect[3] = force - 1;
    effect
}

/// A rising slope over `start..=end`, as feedback (`0x21`).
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
        strengths[z] = ((1.0 + t * f32::from(peak - 1)).round() as u8).clamp(1, 8);
    }
    encode_multi_position(0x21, strengths, 0)
}

/// A trigger rumble level (`0..=1`) as a vibration (`0x26`, 28 to 80 Hz),
/// or a wall (`0x21`) with `LARP_DS_TRIGGER_RUMBLE=wall`.
fn vibration(level: f32) -> Trigger {
    vibration_as(level, wall_rumble())
}

fn vibration_as(level: f32, wall: bool) -> Trigger {
    if level.is_nan() || level <= 0.0 {
        return [0u8; 11];
    }
    let clamped = level.clamp(0.0, 1.0);
    let force = (clamped * 7.0).round() as u8;
    if wall {
        zone_effect(0x21, force, 0)
    } else {
        zone_effect(0x26, force, (28.0 + clamped * 52.0).round() as u8)
    }
}

/// The title's effect type as a DualSense mode: the low values are the
/// DualSense's own (3 slope, 4 vibration, 6 weapon); the high ones are the
/// title's enum, mapped to the modes its PS5 dispatcher uses (Causeway).
fn trigger_mode(ty: i32) -> u8 {
    match ty {
        1 => 0x01,
        3 => 0x03,
        4 => 0x04,
        5 => 0x05,
        6 => 0x06,
        7 => 0x21,
        8 => 0x08,
        9 => 0x09,
        11 => 0x0b,
        59 => 0x25,
        68 => 0x26,
        79 => 0x21,
        _ => 0,
    }
}

/// One of the title's effect objects (type and its three parameters).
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
        0x06 | 0x25 => {
            if weapon_zone() {
                weapon_effect(start, end, strength)
            } else {
                range_effect(0x25, start, end, strength, 0)
            }
        }
        _ => range_effect(0x21, start, end, strength, 0),
    }
}

/// From what a pad was last sent and what is wanted now, what to send: a
/// wanted effect as is; a trigger that held an effect (`mode` not 0 or
/// `0x05`) and is wanted with none, released; else nothing for it (mode 0).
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
/// rest (motors, lights) as it is; `None` when neither carries one. The
/// layout is the one Causeway writes after its report header.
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

// ---------------------------------------------------------------- the wanted effects

/// The title's own effects (from the hook) this frame.
static HOOKED: Mutex<Triggers> = Mutex::new(Triggers {
    left: [0; 11],
    right: [0; 11],
});
/// The title's trigger levels from `SetRumble`.
static LEVELS: Mutex<Triggers> = Mutex::new(Triggers {
    left: [0; 11],
    right: [0; 11],
});
/// The game is ending: both triggers released from now on.
static RELEASED: AtomicBool = AtomicBool::new(false);

fn read(slot: &Mutex<Triggers>) -> Triggers {
    *slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn write(slot: &Mutex<Triggers>, value: Triggers) {
    *slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = value;
}

/// The title's trigger levels (`SetRumble`'s third and fourth).
pub(super) fn set_levels(left: f32, right: f32) {
    write(
        &LEVELS,
        Triggers {
            left: vibration(left),
            right: vibration(right),
        },
    );
}

/// The game is ending: release the triggers (and, in `super::sdl`, stop
/// the motors).
fn release() {
    RELEASED.store(true, Ordering::Release);
}

pub(super) fn released() -> bool {
    RELEASED.load(Ordering::Acquire)
}

/// Set by `super::sdl` once it sent the release to the pads.
pub(super) static RELEASE_SENT: AtomicBool = AtomicBool::new(false);

/// Before the process ends: releases a DualSense's triggers and stops its
/// motors, waiting a little for SDL's thread to send it (a trigger left with
/// an effect keeps it until the pad is switched off). Nothing without
/// [`triggers_on`], as larp was; with `LARP_DS_LIFECYCLE` anything a
/// DualSense holds is released even with the trigger feature off, which is
/// the pad a run that ended with an effect on leaves stiff.
pub(super) fn end() {
    if !triggers_on() && !(lifecycle() && dualsense_seen()) {
        return;
    }
    release();
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(200);
    while !RELEASE_SENT.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // The packets SDL queued go out on its own thread.
    std::thread::sleep(std::time::Duration::from_millis(50));
}

/// The effects to send now.
pub(super) fn triggers() -> Triggers {
    wanted_triggers(
        released(),
        triggers_switch(),
        || read(&HOOKED),
        || read(&LEVELS),
    )
}

/// [`triggers`] from its inputs: released once the game ends; the test
/// presets; the title's own effects when it built any; else its levels.
fn wanted_triggers(
    released: bool,
    mode: Option<u8>,
    hooked: impl FnOnce() -> Triggers,
    levels: impl FnOnce() -> Triggers,
) -> Triggers {
    if released {
        return RELEASED_TRIGGERS;
    }
    match mode {
        Some(2) => {
            return Triggers {
                left: zone_effect(0x21, 7, 0),
                right: zone_effect(0x21, 7, 0),
            };
        }
        Some(3) => {
            return Triggers {
                left: title_presets::resistance(title_presets::VEH_BRAKE_HEAVY),
                right: title_presets::resistance(title_presets::RIFLE_SHOTGUN_SNIPER),
            };
        }
        _ => {}
    }
    let built = hooked();
    if built != Triggers::default() {
        return built;
    }
    levels()
}

// ---------------------------------------------------------------- the hook

/// Where the hook goes, as offsets from the title's image base: the title's
/// pad apply function, the vtable slot that holds it, and the end of the
/// image (the bound for the pointers the title passes). Read at run time,
/// never kept in the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HookAddresses {
    pub apply: usize,
    pub slot: usize,
    pub image_max: usize,
}

const HOOK_SWITCH: &str = "LARP_DS_TRIGGER_HOOK";
const HOOK_FILE: &str = "ds-trigger-hook.txt";

/// `<apply>,<slot>,<image_max>`: three hex numbers (`0x` optional), commas,
/// spaces allowed. The error says what is wrong, for the log.
pub(super) fn parse_hook_addresses(text: &str) -> Result<HookAddresses, String> {
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Err("empty".into());
    }
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    let [apply, slot, image_max] = parts[..] else {
        return Err(format!(
            "{} numbers, not 3 (apply,slot,image_max)",
            parts.len()
        ));
    };
    let hex = |name: &str, part: &str| -> Result<usize, String> {
        let digits = part
            .strip_prefix("0x")
            .or_else(|| part.strip_prefix("0X"))
            .unwrap_or(part);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("{name} is not a hex number"));
        }
        usize::from_str_radix(digits, 16).map_err(|_| format!("{name} is too big"))
    };
    let found = HookAddresses {
        apply: hex("apply", apply)?,
        slot: hex("slot", slot)?,
        image_max: hex("image_max", image_max)?,
    };
    if found.apply == 0 || found.apply >= found.image_max {
        return Err("apply is not inside the image (0 < apply < image_max)".into());
    }
    if found
        .slot
        .checked_add(8)
        .is_none_or(|end| end > found.image_max)
    {
        return Err("slot is not inside the image (slot + 8 <= image_max)".into());
    }
    Ok(found)
}

/// From the switch when set and not blank, else from the first file of
/// `files` that can be read (its first line that is not blank).
fn hook_addresses_from(
    switch: Option<String>,
    files: &[std::path::PathBuf],
    read_file: impl Fn(&std::path::Path) -> std::io::Result<String>,
) -> Result<HookAddresses, String> {
    if let Some(value) = switch.filter(|value| !value.trim().is_empty()) {
        return parse_hook_addresses(&value).map_err(|why| format!("{HOOK_SWITCH}: {why}"));
    }
    for path in files {
        let Ok(text) = read_file(path) else {
            continue;
        };
        let line = text
            .trim_start_matches('\u{feff}')
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("");
        return parse_hook_addresses(line).map_err(|why| format!("{}: {why}", path.display()));
    }
    Err(format!(
        "{HOOK_SWITCH} is not set and no {HOOK_FILE} was found (LARP_DATA_DIR, %LOCALAPPDATA%\\victory)"
    ))
}

fn hook_addresses() -> Result<HookAddresses, String> {
    let files: Vec<std::path::PathBuf> = [
        std::env::var_os("LARP_DATA_DIR").map(std::path::PathBuf::from),
        std::env::var_os("LOCALAPPDATA").map(|local| std::path::Path::new(&local).join("victory")),
    ]
    .into_iter()
    .flatten()
    .filter(|folder| !folder.as_os_str().is_empty())
    .map(|folder| folder.join(HOOK_FILE))
    .collect();
    hook_addresses_from(std::env::var(HOOK_SWITCH).ok(), &files, |path| {
        std::fs::read_to_string(path)
    })
}

/// The mapped image's size, from its PE header (`SizeOfImage`).
fn image_size(base: usize) -> usize {
    // SAFETY: the loader maps the image's headers: the DOS header's offset
    // of the PE header at 0x3c, that header's size of the image at 0x50.
    unsafe {
        let pe = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((pe + 0x50) as *const u32).read_unaligned() as usize
    }
}

static IMAGE_MAX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static ORIGINAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Points the title's pad apply at [`apply_hook`], which runs the original
/// and then keeps the effects it built. Only with [`triggers_on`], the
/// numbers given, and the slot holding the expected function; otherwise one
/// log line says why and the title's code is left alone (its trigger rumble
/// through `SetRumble` still reaches the pad).
pub(super) fn install_hook() {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::AcqRel) || !triggers_on() || triggers_switch() != Some(1) {
        return;
    }
    let not_placed = |why: &str| {
        tracing::warn!("adaptive triggers: the title's effects are not forwarded: {why}");
    };
    let addresses = match hook_addresses() {
        Ok(addresses) => addresses,
        Err(why) => return not_placed(&why),
    };
    let Some(base) = crate::runtime::main_image() else {
        return not_placed("the title's image is not mapped yet");
    };
    let size = image_size(base);
    if addresses.apply >= size || addresses.slot.saturating_add(8) > size {
        return not_placed("apply or slot is past the end of the title's image");
    }
    let slot = (base + addresses.slot) as *mut usize;
    let original = base + addresses.apply;
    // SAFETY: the slot is inside the mapped image (checked above).
    if unsafe { std::ptr::read_volatile(slot) } != original {
        return not_placed(
            "the pad apply slot does not hold the expected function (another build, or wrong numbers)",
        );
    }
    IMAGE_MAX.store(addresses.image_max.min(size), Ordering::Release);
    // Set before the slot points at the hook, which calls it.
    ORIGINAL.store(original, Ordering::Release);
    let mut old = 0;
    // SAFETY: the slot is inside the mapped image.
    if unsafe { VirtualProtect(slot.cast(), size_of::<usize>(), PAGE_READWRITE, &mut old) } == 0 {
        tracing::warn!("adaptive triggers: could not make the pad apply slot writable");
        return;
    }
    // SAFETY: writable now; one aligned pointer.
    unsafe { std::ptr::write_volatile(slot, apply_hook as *const () as usize) };
    // SAFETY: restores the page's protection.
    unsafe { VirtualProtect(slot.cast(), size_of::<usize>(), old, &mut old) };
    tracing::info!("adaptive triggers: forwarding the title's DualSense effects");
}

unsafe extern "system" fn apply_hook(
    pad: *mut std::ffi::c_void,
    list: *const std::ffi::c_void,
) -> u8 {
    let original = ORIGINAL.load(Ordering::Acquire);
    if original == 0 {
        return 0;
    }
    // SAFETY: the slot held this function until `install_hook` replaced it.
    let original: unsafe extern "system" fn(*mut std::ffi::c_void, *const std::ffi::c_void) -> u8 =
        unsafe { std::mem::transmute(original) };
    // SAFETY: forwarded from the title's call.
    let result = unsafe { original(pad, list) };
    if let Some(base) = crate::runtime::main_image() {
        // SAFETY: the title's list; `capture` checks every pointer.
        unsafe { capture(base, list) };
    }
    result
}

/// Logs the first effect of each kind for each target the title builds, with
/// the 16 bytes it carries, once each (from Darner's `note_target`,
/// `playstation.rs`, GPL-3.0). `LARP_DS_EFFECTS_LOG=1` only: the object's
/// `+8` is a trigger selector as larp reads it and a target as Darner reads
/// it, and the bytes at `+0x10` say which: floats in 0..1 or small integers.
fn note_target(kind: i32, target: u32, values: [u8; 16]) {
    static SEEN: Mutex<Vec<(i32, u32)>> = Mutex::new(Vec::new());
    let mut seen = SEEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if seen.len() < 64 && !seen.contains(&(kind, target)) {
        seen.push((kind, target));
        tracing::info!(
            kind,
            target,
            values = ?values,
            "adaptive triggers: first effect of this kind for this target (0/1 motors, 2 L2, 3 R2, 4 light bar as Darner reads them)"
        );
    }
}

/// Keeps the last effect the title built for each trigger. The list is
/// `{ pointer, count }` at `list` (Causeway's reading of it).
///
/// # Safety
/// `list` is null or the title's effect list.
unsafe fn capture(base: usize, list: *const std::ffi::c_void) {
    let empty = Triggers::default();
    // The title sends an effect when it changes, not every frame: a trigger
    // keeps its effect until the title sends another or releases it
    // (Darner, `playstation.rs`). An empty list is a frame that had nothing
    // to say, not a release; `LARP_DS_LIFECYCLE=0` writes the empty set as
    // larp did.
    let empty_list = |slot: &Mutex<Triggers>| {
        if !lifecycle() {
            write(slot, empty);
        }
    };
    if list.is_null() {
        return empty_list(&HOOKED);
    }
    // SAFETY: the title passes this layout.
    let objects =
        unsafe { std::ptr::read_unaligned(list.cast::<*const *const std::ffi::c_void>()) };
    // SAFETY: as above.
    let count = unsafe { std::ptr::read_unaligned((list as *const u8).add(8).cast::<u32>()) };
    if objects.is_null() || count == 0 || count > 64 {
        return empty_list(&HOOKED);
    }
    let image_max = IMAGE_MAX.load(Ordering::Acquire);
    let in_image = |address: usize, size: usize| {
        address >= base && address.saturating_add(size) <= base.saturating_add(image_max)
    };
    // A list that names one trigger does not release the other: the trigger
    // keeps its effect until the title sends another or releases it (with
    // `LARP_DS_LIFECYCLE=0`, every capture starts from nothing, as before).
    let mut found = if lifecycle() { read(&HOOKED) } else { empty };
    for index in 0..count as usize {
        // SAFETY: the title's pointer array of `count`.
        let object = unsafe { std::ptr::read_unaligned(objects.add(index)) };
        if object.is_null() {
            continue;
        }
        // SAFETY: the object starts with its vtable.
        let vtable = unsafe { std::ptr::read_unaligned(object.cast::<usize>()) };
        if !in_image(vtable, 16) {
            continue;
        }
        // SAFETY: the type getter is the vtable's second method.
        let getter = unsafe { std::ptr::read_unaligned((vtable as *const usize).add(1)) };
        if !in_image(getter, 1) {
            continue;
        }
        // SAFETY: a method of this object's vtable, inside the image.
        let getter: unsafe extern "system" fn(*const std::ffi::c_void) -> i32 =
            unsafe { std::mem::transmute(getter) };
        // SAFETY: as above.
        let ty = unsafe { getter(object) };
        // SAFETY: the object's subtype at 8 and parameters at 0x10.
        let (subtype, params, level, values) = unsafe {
            let p = (object as *const u8).add(0x10);
            (
                std::ptr::read_unaligned((object as *const u8).add(8).cast::<u32>()),
                [
                    f32::from_bits(std::ptr::read_unaligned(p.cast::<u32>())),
                    f32::from_bits(std::ptr::read_unaligned(p.add(4).cast::<u32>())),
                    f32::from_bits(std::ptr::read_unaligned(p.add(8).cast::<u32>())),
                ],
                *p,
                std::ptr::read_unaligned(p.cast::<[u8; 16]>()),
            )
        };
        if effects_log() {
            note_target(ty, subtype, values);
        }
        // Target 4 is the light bar as Darner reads the object's +8 (type 1
        // sets the colour, type 2 the pad's default). larp reads +8 as a
        // trigger selector, so only with `LARP_DS_LIGHTBAR_TITLE` is a 4
        // taken that way; such an object carries no trigger effect.
        if lightbar_title() && subtype == 4 {
            if let Some(colour) = lightbar_effect(ty, values) {
                *TITLE_LIGHTBAR
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(colour);
            }
            continue;
        }
        // Types 0 and 10 are the two trigger strengths (10 as a byte); 2
        // resets a trigger; the others are the adaptive effects.
        let built = match ty {
            0 => vibration(params[0]),
            10 => vibration(f32::from(level) / 255.0),
            2 => effect_off(),
            _ => effect(ty, params),
        };
        if built[0] == 0 {
            continue;
        }
        if subtype == 0 {
            found.left = built;
        } else {
            found.right = built;
        }
    }
    write(&HOOKED, found);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_on_unless_turned_off() {
        assert_eq!(parse_triggers_switch(None), Some(1));
        assert_eq!(parse_triggers_switch(Some("")), Some(1));
        assert_eq!(parse_triggers_switch(Some("1")), Some(1));
        assert_eq!(parse_triggers_switch(Some("2")), Some(2));
        assert_eq!(parse_triggers_switch(Some("3")), Some(3));
        assert_eq!(parse_triggers_switch(Some("0")), None);
        assert_eq!(parse_triggers_switch(Some("off")), None);
    }

    #[test]
    fn a_weapon_effect_is_a_two_zone_mask_and_one_force() {
        // Darner's pad-tested bytes: start 2, end 6, full strength.
        let weapon = weapon_effect(2.0 / 9.0, 6.0 / 9.0, 1.0);
        assert_eq!(weapon, [0x25, 0x44, 0x00, 0x07, 0, 0, 0, 0, 0, 0, 0]);
        // One zone: both bits on it; half strength is force 5, so byte 3 = 4.
        assert_eq!(
            weapon_effect(4.0 / 9.0, 4.0 / 9.0, 0.5)[..4],
            [0x25, 0x10, 0x00, 0x04]
        );
        // No strength releases the trigger.
        assert_eq!(weapon_effect(2.0 / 9.0, 6.0 / 9.0, 0.0), effect_off());
        // No ten-zone packing: byte 3 is the force, not part of a packed array.
        assert_eq!(
            weapon_effect(9.0 / 9.0, 9.0 / 9.0, 1.0)[1..4],
            [0x00, 0x02, 0x07]
        );
    }

    #[test]
    fn the_weapon_zone_switch_is_on_unless_turned_off() {
        assert!(weapon_zone_value(None));
        assert!(weapon_zone_value(Some("")));
        assert!(weapon_zone_value(Some("1")));
        assert!(!weapon_zone_value(Some("0")));
        assert!(!weapon_zone_value(Some(" off ")));
    }

    #[test]
    fn the_light_bar_shows_the_configured_colour_first() {
        let title = Some([1, 2, 3]);
        assert_eq!(shown_lightbar(Some([4, 5, 6]), title), Some([4, 5, 6]));
        assert_eq!(shown_lightbar(None, title), title);
        assert_eq!(shown_lightbar(None, None), None);
        // Type 1 carries the colour, type 2 the PS5 build's default.
        let mut values = [0u8; 16];
        values[..3].copy_from_slice(&[0x10, 0x20, 0x30]);
        assert_eq!(lightbar_effect(1, values), Some([0x10, 0x20, 0x30]));
        assert_eq!(lightbar_effect(2, values), Some([0, 0, 0x40]));
        assert_eq!(lightbar_effect(3, values), None);
    }

    #[test]
    fn the_lightbar_title_switch_is_on_unless_turned_off() {
        assert!(lightbar_title_value(None));
        assert!(lightbar_title_value(Some("")));
        assert!(lightbar_title_value(Some("1")));
        assert!(!lightbar_title_value(Some("0")));
        assert!(!lightbar_title_value(Some(" off ")));
    }

    #[test]
    fn the_player_index_switch_is_on_unless_turned_off() {
        assert!(player_index_value(None));
        assert!(player_index_value(Some("")));
        assert!(player_index_value(Some("1")));
        assert!(!player_index_value(Some("0")));
        assert!(!player_index_value(Some(" off ")));
    }

    #[test]
    fn the_lifecycle_switch_is_on_unless_turned_off() {
        assert!(lifecycle_value(None));
        assert!(lifecycle_value(Some("")));
        assert!(lifecycle_value(Some("1")));
        assert!(!lifecycle_value(Some("0")));
        assert!(!lifecycle_value(Some(" off ")));
    }

    #[test]
    fn the_effects_log_is_off_unless_asked_for() {
        assert!(!effects_log_value(None));
        assert!(!effects_log_value(Some("")));
        assert!(!effects_log_value(Some("0")));
        assert!(effects_log_value(Some("1")));
        assert!(effects_log_value(Some(" on ")));
    }

    #[test]
    fn dualsense_is_known_by_vendor_and_product() {
        assert!(is_dualsense(0x054C, 0x0CE6));
        assert!(is_dualsense(0x054C, 0x0DF2));
        assert!(!is_dualsense(0x054C, 0x09CC)); // DualShock 4
        assert!(!is_dualsense(0x045E, 0x0CE6));
    }

    #[test]
    fn multi_position_packs_three_bits_a_zone() {
        let effect = title_presets::resistance(title_presets::VEH_BRAKE_HEAVY);
        // Zones 3..9 on.
        assert_eq!(effect[0], 0x21);
        assert_eq!(
            u16::from(effect[1]) | u16::from(effect[2]) << 8,
            0b11_1111_1000
        );
        let packed = u32::from_le_bytes(effect[3..7].try_into().unwrap());
        for (zone, &strength) in title_presets::VEH_BRAKE_HEAVY.iter().enumerate() {
            let force = packed >> (3 * zone) & 7;
            if strength == 0 {
                assert_eq!(force, 0);
            } else {
                assert_eq!(force, u32::from(strength - 1), "zone {zone}");
            }
        }
        assert_eq!(encode_multi_position(0x21, [0; 10], 0), effect_off());
    }

    #[test]
    fn zone_effects_cover_all_ten_zones() {
        let effect = zone_effect(0x26, 7, 40);
        assert_eq!(effect[..3], [0x26, 0xFF, 0x03]);
        assert_eq!(
            u32::from_le_bytes(effect[3..7].try_into().unwrap()),
            0x3FFF_FFFF
        );
        assert_eq!(effect[9], 40);
    }

    #[test]
    fn trigger_levels_use_the_vibration_form_or_the_wall() {
        assert_eq!(vibration_as(0.0, false), [0; 11]);
        assert_eq!(vibration_as(f32::NAN, false), [0; 11]);
        let full = vibration_as(1.0, false);
        assert_eq!(full[0], 0x26);
        assert_eq!(full[9], 80);
        assert_eq!(vibration_as(0.5, false)[9], 54);
        let wall = vibration_as(1.0, true);
        assert_eq!((wall[0], wall[9]), (0x21, 0));
    }

    #[test]
    fn the_title_effect_types_map_to_dualsense_modes() {
        assert_eq!(effect(0, [0.0; 3]), [0; 11]);
        assert_eq!(effect(5, [0.0; 3]), effect_off());
        assert_eq!(effect(7, [0.2, 0.8, 1.0])[0], 0x21);
        assert_eq!(effect(59, [0.3, 0.6, 0.5])[0], 0x25);
        assert_eq!(effect(68, [0.0, 0.0, 1.0])[0], 0x26);
        assert_eq!(effect(68, [0.0, 0.0, 1.0])[9], 0x40);
        assert_eq!(effect(68, [0.0, 120.0, 1.0])[9], 120);
        assert_eq!(effect(3, [0.0, 1.0, 1.0])[0], 0x21);
        // A weapon effect with no strength releases.
        assert_eq!(effect(6, [0.3, 0.6, 0.0]), effect_off());
    }

    #[test]
    fn an_effect_that_ends_is_released_once() {
        let on = Triggers {
            left: vibration_as(1.0, false),
            right: [0; 11],
        };
        let out = resolve_trigger_transition(on, Triggers::default());
        assert_eq!(out.left, effect_off());
        assert_eq!(out.right, [0; 11]);
        // Once released, nothing more is sent.
        assert_eq!(
            resolve_trigger_transition(out, Triggers::default()),
            Triggers::default()
        );
        // A pad just opened is released first.
        assert_eq!(
            resolve_trigger_transition(UNKNOWN_TRIGGERS, Triggers::default()),
            RELEASED_TRIGGERS
        );
    }

    #[test]
    fn the_wanted_effects_prefer_release_presets_and_the_hook() {
        let hooked = Triggers {
            left: effect_off(),
            right: zone_effect(0x21, 3, 0),
        };
        let levels = Triggers {
            left: vibration_as(0.5, false),
            right: [0; 11],
        };
        assert_eq!(
            wanted_triggers(true, Some(2), || hooked, || levels),
            RELEASED_TRIGGERS
        );
        assert_eq!(
            wanted_triggers(false, Some(2), || hooked, || levels).left[0],
            0x21
        );
        assert_eq!(
            wanted_triggers(false, Some(1), || hooked, || levels),
            hooked
        );
        assert_eq!(
            wanted_triggers(false, Some(1), Triggers::default, || levels),
            levels
        );
    }

    #[test]
    fn the_effects_packet_has_causeways_layout() {
        let triggers = Triggers {
            left: title_presets::resistance(title_presets::VEH_BRAKE_HEAVY),
            right: zone_effect(0x26, 5, 60),
        };
        let packet = effects_packet(triggers).unwrap();
        assert_eq!(packet.len(), 47);
        assert_eq!(packet[0], 0x0C);
        // Motors, lights and the other enable bits are left alone.
        assert!(packet[1..10].iter().all(|&b| b == 0));
        assert_eq!(packet[10..21], triggers.right);
        assert_eq!(packet[21..32], triggers.left);
        assert!(packet[32..].iter().all(|&b| b == 0));
        let left_only = effects_packet(Triggers {
            left: effect_off(),
            right: [0; 11],
        })
        .unwrap();
        assert_eq!(left_only[0], 0x08);
        assert_eq!(left_only[10..21], [0; 11]);
        assert_eq!(effects_packet(Triggers::default()), None);
    }

    #[test]
    fn lightbar_colours_parse_by_name_and_hex() {
        assert_eq!(parse_lightbar_color("red"), Some([0xFF, 0, 0]));
        assert_eq!(
            parse_lightbar_color(" Amber "),
            Some(title_presets::LIGHTBAR_AMBER)
        );
        assert_eq!(parse_lightbar_color("#10a0Ff"), Some([0x10, 0xA0, 0xFF]));
        assert_eq!(parse_lightbar_color("10a0ff"), Some([0x10, 0xA0, 0xFF]));
        assert_eq!(parse_lightbar_color("#12345"), None);
        assert_eq!(parse_lightbar_color("+1+2+3"), None);
        assert_eq!(parse_lightbar_color("blue"), None);
    }

    #[test]
    fn hook_numbers_are_three_hex_numbers_inside_the_image() {
        // Made-up numbers, not the title's.
        let found = parse_hook_addresses(" 0x1000, 2000 ,0X10000 ").unwrap();
        assert_eq!(
            found,
            HookAddresses {
                apply: 0x1000,
                slot: 0x2000,
                image_max: 0x10000
            }
        );
        assert!(parse_hook_addresses("").is_err());
        assert!(parse_hook_addresses("1,2").is_err());
        assert!(parse_hook_addresses("1,zz,100").is_err());
        assert!(parse_hook_addresses("0,10,100").is_err());
        assert!(parse_hook_addresses("200,10,100").is_err());
        assert!(parse_hook_addresses("10,fc,100").is_err());
        assert!(parse_hook_addresses("10,f8,100").is_ok());
    }

    #[test]
    fn the_switch_comes_before_the_files_and_the_first_file_found_wins() {
        let files = [std::path::PathBuf::from("a"), std::path::PathBuf::from("b")];
        let read = |path: &std::path::Path| {
            if path == std::path::Path::new("b") {
                Ok("\u{feff}\n  10,20,100\n".to_string())
            } else {
                Err(std::io::Error::from(std::io::ErrorKind::NotFound))
            }
        };
        assert_eq!(
            hook_addresses_from(Some("30,40,100".into()), &files, read)
                .unwrap()
                .apply,
            0x30
        );
        assert_eq!(
            hook_addresses_from(Some("  ".into()), &files, read)
                .unwrap()
                .apply,
            0x10
        );
        let why = hook_addresses_from(Some("x".into()), &files, read).unwrap_err();
        assert!(why.starts_with("LARP_DS_TRIGGER_HOOK:"), "{why}");
        assert!(hook_addresses_from(None, &files[..1], read).is_err());
    }
}
