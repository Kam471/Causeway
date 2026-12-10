//! A DualSense's or DualShock 4's capacitive touchpad: its two finger
//! contacts read from the pad's own reports, and the gestures they make
//! (`LARP_DS_TOUCHPAD`).
//!
//! On the world map a finger pans and two finger a pinch; in the world a
//! quick four-way swipe is a tap of the D-pad; and `split` sends Menu for a
//! click on the touchpad's right half (View for the left). The touchpad's
//! click itself is View, as before (`playstation::touchpad_view`).
//!
//! `LARP_DS_TOUCHPAD`:
//! - `on`, `1` or `auto`: the map's pan and pinch, and the world's swipes;
//! - `map`: the map's pan and pinch alone;
//! - `split`: all of it, and the right half's click as Menu;
//! - unset, `0`, `off`: none of it (only the click, as this build had it).
//!
//! Report layouts follow Linux's `drivers/hid/hid-playstation.c`:
//! - DualSense USB `0x01`: 2 touch points at bytes `33..41` (`1920 x 1080`).
//! - DualSense Bluetooth `0x31`: 2 touch points at bytes `34..42`.
//! - DualShock 4 USB `0x01`: count at byte `33` (up to 3), 9-byte packets from
//!   `34` (`1920 x 943`).
//! - DualShock 4 Bluetooth `0x11`: count at byte `35` (up to 4), 9-byte
//!   packets from `36`.
//!
//! Ported from larpcity `d256160` (`gameinput/touchpad.rs`).

use std::time::{Duration, Instant};

use super::playstation::Sony;
use super::{DOWN, LEFT, RIGHT, UP};

/// Touchpad surface dimensions in raw HID counts (`hid-playstation.c`).
pub(super) const DS_WIDTH: u16 = 1920;
pub(super) const DS_HEIGHT: u16 = 1080;
pub(super) const DS4_WIDTH: u16 = 1920;
pub(super) const DS4_HEIGHT: u16 = 943;

/// Virtual D-pad pulse length emitted for a gameplay swipe: long enough to
/// register at 30 fps (33 ms) across 8 ms polls, short enough to stay a tap.
pub(super) const PULSE_DURATION: Duration = Duration::from_millis(80);

/// Minimum normalized travel before 1-finger map pan starts (~0.6 mm on
/// DualSense).
const PAN_DEADZONE: f32 = 0.012;
/// Scales touchpad normalized travel onto map viewport drag delta.
const MAP_PAN_SCALE: f32 = 1.0;

/// Minimum normalized spread/pinch change before 2-finger map zoom starts
/// (~1.3 mm).
const PINCH_DEADZONE: f32 = 0.025;
/// `WM_MOUSEWHEEL` units (120 = 1 notch) per full touchpad width of pinch
/// change.
const PINCH_WHEEL_SCALE: f32 = 1100.0;
/// Minimum accumulated wheel delta before dispatching a zoom step.
const PINCH_WHEEL_MIN_STEP: i32 = 15;

/// Gameplay swipe thresholds tuned to reject accidental thumb brushes near
/// sticks.
const SWIPE_MIN_X: f32 = 0.28;
const SWIPE_MIN_Y: f32 = 0.32;
const SWIPE_AXIS_RATIO: f32 = 1.6;
const SWIPE_MAX_DURATION: Duration = Duration::from_millis(450);
const SWIPE_COOLDOWN: Duration = Duration::from_millis(150);

/// What the touchpad does (`LARP_DS_TOUCHPAD`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TouchpadMode {
    /// Only the click, as before: no finger contacts are read.
    Off,
    /// The world map's pan and pinch alone.
    MapOnly,
    /// Those, and the world's swipes.
    Full,
    /// All of it, and a click on the right half is Menu.
    Split,
}

impl TouchpadMode {
    pub(super) fn map_enabled(self) -> bool {
        !matches!(self, Self::Off)
    }

    pub(super) fn swipes_enabled(self) -> bool {
        matches!(self, Self::Full | Self::Split)
    }

    pub(super) fn split_click(self) -> bool {
        matches!(self, Self::Split)
    }
}

/// The gesture mode `LARP_DS_TOUCHPAD` asks for; off unless it asks (the
/// click's View is `playstation::touchpad_view`'s, not this).
pub(super) fn parse_mode(raw: Option<&str>) -> TouchpadMode {
    let Some(val) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return TouchpadMode::Off;
    };
    if matches!(
        val.to_ascii_lowercase().as_str(),
        "0" | "off" | "false" | "no" | "none"
    ) {
        return TouchpadMode::Off;
    }
    if val.eq_ignore_ascii_case("map") {
        return TouchpadMode::MapOnly;
    }
    if val.eq_ignore_ascii_case("split") {
        return TouchpadMode::Split;
    }
    if matches!(
        val.to_ascii_lowercase().as_str(),
        "1" | "on" | "true" | "yes" | "auto" | "full"
    ) {
        return TouchpadMode::Full;
    }
    // Words this build does not know: none of it, rather than a guess.
    TouchpadMode::Off
}

/// The mode for this run, read once.
pub(super) fn mode() -> TouchpadMode {
    static MODE: std::sync::LazyLock<TouchpadMode> = std::sync::LazyLock::new(|| {
        let mode = parse_mode(std::env::var("LARP_DS_TOUCHPAD").ok().as_deref());
        if mode != TouchpadMode::Off {
            tracing::info!(
                mode = ?mode,
                "touchpad: the DualSense touchpad's fingers pan the map, pinch it, and swipe the d-pad (LARP_DS_TOUCHPAD)"
            );
        }
        mode
    });
    *MODE
}

/// One active capacitive finger contact decoded from a 4-byte Sony touch
/// point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TouchPoint {
    pub(super) id: u8,
    pub(super) x: u16,
    pub(super) y: u16,
}

/// One touchpad sample with up to two finger contacts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TouchFrame {
    pub(super) width: u16,
    pub(super) height: u16,
    pub(super) points: [Option<TouchPoint>; 2],
}

impl TouchFrame {
    fn first_active(&self) -> Option<TouchPoint> {
        self.points[0].or(self.points[1])
    }

    fn active_pair(&self) -> (Option<TouchPoint>, Option<TouchPoint>) {
        match self.points {
            [Some(a), Some(b)] => (Some(a), Some(b)),
            [Some(a), None] | [None, Some(a)] => (Some(a), None),
            [None, None] => (None, None),
        }
    }
}

/// A batch of touch frames from one HID input report (1 frame on a DualSense,
/// up to 3 on a DualShock 4 over USB, up to 4 over Bluetooth).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TouchPackets {
    frames: [TouchFrame; 4],
    len: usize,
}

impl TouchPackets {
    pub(super) fn as_slice(&self) -> &[TouchFrame] {
        &self.frames[..self.len]
    }

    /// The batch a poll of SDL's fingers makes: one frame.
    pub(super) fn single(frame: TouchFrame) -> TouchPackets {
        let mut out = TouchPackets::default();
        out.push(frame);
        out
    }

    fn push(&mut self, frame: TouchFrame) {
        if self.len < self.frames.len() {
            self.frames[self.len] = frame;
            self.len += 1;
        }
    }
}

fn decode_point(raw: &[u8], width: u16, height: u16) -> Option<TouchPoint> {
    if raw.len() < 4 || raw[0] & 0x80 != 0 {
        return None;
    }
    let id = raw[0] & 0x7F;
    let x = (u16::from(raw[1]) | (u16::from(raw[2] & 0x0F) << 8)).min(width.saturating_sub(1));
    let y = (u16::from(raw[2] >> 4) | (u16::from(raw[3]) << 4)).min(height.saturating_sub(1));
    Some(TouchPoint { id, x, y })
}

fn decode_pair(raw: &[u8], width: u16, height: u16) -> TouchFrame {
    TouchFrame {
        width,
        height,
        points: [decode_point(&raw[0..4], width, height), decode_point(&raw[4..8], width, height)],
    }
}

/// Decodes the capacitive frames of a Sony HID input report; an empty batch
/// for another kind of report.
pub(super) fn parse_report(pad: Sony, report: &[u8], bluetooth: bool) -> TouchPackets {
    let mut out = TouchPackets::default();
    let Some(&report_id) = report.first() else {
        return out;
    };
    match (pad, report_id, bluetooth) {
        (Sony::DualSense, 0x01, false) if report.len() >= 41 => {
            out.push(decode_pair(&report[33..41], DS_WIDTH, DS_HEIGHT));
        }
        (Sony::DualSense, 0x31, true) if report.len() >= 42 => {
            out.push(decode_pair(&report[34..42], DS_WIDTH, DS_HEIGHT));
        }
        (Sony::DualShock4, 0x01, _) if report.len() >= 43 => {
            let count = usize::from(report[33]).min(3);
            if count == 0 {
                // A full report with no touch packets: an empty frame, so
                // the gesture state resets cleanly.
                out.push(TouchFrame { width: DS4_WIDTH, height: DS4_HEIGHT, points: [None, None] });
            } else {
                for i in 0..count {
                    let off = 34 + i * 9;
                    if off + 9 <= report.len() {
                        // Byte `off` is the DS4 touch packet's timestamp.
                        out.push(decode_pair(&report[off + 1..off + 9], DS4_WIDTH, DS4_HEIGHT));
                    }
                }
            }
        }
        (Sony::DualShock4, 0x11, _) if report.len() >= 45 => {
            let count = usize::from(report[35]).min(4);
            if count == 0 {
                out.push(TouchFrame { width: DS4_WIDTH, height: DS4_HEIGHT, points: [None, None] });
            } else {
                for i in 0..count {
                    let off = 36 + i * 9;
                    if off + 9 <= report.len() {
                        out.push(decode_pair(&report[off + 1..off + 9], DS4_WIDTH, DS4_HEIGHT));
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// What one report's touchpad update asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct TouchOutput {
    /// The map's pan, in parts of the screen's width and height.
    pub(super) map_pan: [f32; 2],
    /// The map's zoom, in `WM_MOUSEWHEEL` units (120 is a notch).
    pub(super) map_zoom: i32,
    /// A D-pad button a swipe tapped, if any.
    pub(super) pulse_buttons: u32,
    /// A tap still held is to be let go of (the map opened, the menu did).
    pub(super) clear_pulse: bool,
    /// A click on the right half is Menu (`split`).
    pub(super) click_as_menu: bool,
}

#[derive(Clone, Copy, Debug)]
struct PanState {
    id: u8,
    start_x: u16,
    start_y: u16,
    last_x: u16,
    last_y: u16,
    engaged: bool,
}

#[derive(Clone, Copy, Debug)]
struct PinchState {
    ids: (u8, u8),
    start_dist: f32,
    last_dist: f32,
    wheel_accum: f32,
    engaged: bool,
}

impl PinchState {
    fn matches(&self, a: u8, b: u8) -> bool {
        self.ids == (a, b) || self.ids == (b, a)
    }
}

#[derive(Clone, Copy, Debug)]
struct SwipeState {
    id: u8,
    start_x: u16,
    start_y: u16,
    started_at: Instant,
    consumed: bool,
}

/// One pad's touchpad gestures: the map's pan and pinch, the world's swipes,
/// and the click's halves.
#[derive(Debug, Default)]
pub(super) struct TouchpadTracker {
    last_map_open: bool,
    last_clicked: bool,
    locked_click_right: bool,
    suppress_until_lift: bool,
    was_multitouch: bool,
    last_frame: Option<TouchFrame>,
    pan: Option<PanState>,
    pinch: Option<PinchState>,
    swipe: Option<SwipeState>,
    cooldown_until: Option<Instant>,
}

impl TouchpadTracker {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn update(
        &mut self,
        mode: TouchpadMode,
        packets: &TouchPackets,
        touchpad_clicked: bool,
        map_open: bool,
        settings_open: bool,
        now: Instant,
    ) -> TouchOutput {
        let mut out = TouchOutput::default();
        if mode == TouchpadMode::Off {
            return out;
        }
        if settings_open {
            self.pan = None;
            self.pinch = None;
            self.swipe = None;
            self.locked_click_right = false;
            self.last_clicked = touchpad_clicked;
            self.last_map_open = map_open;
            self.suppress_until_lift = true;
            out.clear_pulse = true;
            return out;
        }

        if map_open != self.last_map_open {
            self.last_map_open = map_open;
            self.pan = None;
            self.pinch = None;
            self.swipe = None;
            self.suppress_until_lift = true;
            out.clear_pulse = true;
        }

        if let Some(last) = packets.as_slice().last() {
            self.last_frame = Some(*last);
        }

        // Latch the half on the click's press, so a finger lifted a moment
        // before the switch never flips View and Menu.
        if mode.split_click() {
            if touchpad_clicked && !self.last_clicked {
                self.locked_click_right = self
                    .last_frame
                    .and_then(|f| f.first_active().map(|pt| pt.x >= f.width / 2))
                    .unwrap_or(false);
            } else if !touchpad_clicked {
                self.locked_click_right = false;
            }
            out.click_as_menu = touchpad_clicked && self.locked_click_right;
        } else {
            self.locked_click_right = false;
        }
        self.last_clicked = touchpad_clicked;

        if touchpad_clicked {
            self.pan = None;
            self.pinch = None;
            self.swipe = None;
            self.suppress_until_lift = true;
            return out;
        }

        for &frame in packets.as_slice() {
            let (first, second) = frame.active_pair();
            let Some(p0) = first else {
                // All fingers lifted: the next touch starts afresh.
                self.pan = None;
                self.pinch = None;
                self.swipe = None;
                self.suppress_until_lift = false;
                self.was_multitouch = false;
                continue;
            };

            if self.suppress_until_lift {
                continue;
            }

            if map_open && mode.map_enabled() {
                self.swipe = None;
                if let Some(p1) = second {
                    self.pan = None;
                    self.handle_map_pinch(frame, p0, p1, &mut out);
                } else {
                    self.pinch = None;
                    self.handle_map_pan(frame, p0, &mut out);
                }
            } else if !map_open && mode.swipes_enabled() {
                self.pan = None;
                self.pinch = None;
                if second.is_some() {
                    self.was_multitouch = true;
                    self.swipe = None;
                } else if !self.was_multitouch {
                    self.handle_gameplay_swipe(frame, p0, now, &mut out);
                }
            }
        }

        out
    }

    fn handle_map_pan(&mut self, frame: TouchFrame, pt: TouchPoint, out: &mut TouchOutput) {
        let w = f32::from(frame.width.saturating_sub(1).max(1));
        let h = f32::from(frame.height.saturating_sub(1).max(1));
        match self.pan.as_mut() {
            Some(pan) if pan.id == pt.id => {
                if !pan.engaged {
                    let dx = (f32::from(pt.x) - f32::from(pan.start_x)) / w;
                    let dy = (f32::from(pt.y) - f32::from(pan.start_y)) / h;
                    if dx.hypot(dy) >= PAN_DEADZONE {
                        pan.engaged = true;
                        pan.last_x = pt.x;
                        pan.last_y = pt.y;
                        out.map_pan[0] += dx * MAP_PAN_SCALE;
                        out.map_pan[1] += dy * MAP_PAN_SCALE;
                    }
                } else {
                    let dx = (f32::from(pt.x) - f32::from(pan.last_x)) / w;
                    let dy = (f32::from(pt.y) - f32::from(pan.last_y)) / h;
                    pan.last_x = pt.x;
                    pan.last_y = pt.y;
                    out.map_pan[0] += dx * MAP_PAN_SCALE;
                    out.map_pan[1] += dy * MAP_PAN_SCALE;
                }
            }
            _ => {
                self.pan = Some(PanState {
                    id: pt.id,
                    start_x: pt.x,
                    start_y: pt.y,
                    last_x: pt.x,
                    last_y: pt.y,
                    engaged: false,
                });
            }
        }
    }

    fn handle_map_pinch(&mut self, frame: TouchFrame, p0: TouchPoint, p1: TouchPoint, out: &mut TouchOutput) {
        let scale = f32::from(frame.width.saturating_sub(1).max(1));
        let dist = ((f32::from(p1.x) - f32::from(p0.x)) / scale)
            .hypot((f32::from(p1.y) - f32::from(p0.y)) / scale);
        match self.pinch.as_mut() {
            Some(pinch) if pinch.matches(p0.id, p1.id) => {
                if !pinch.engaged {
                    let delta = dist - pinch.start_dist;
                    if delta.abs() >= PINCH_DEADZONE {
                        pinch.engaged = true;
                        pinch.last_dist = dist;
                        pinch.wheel_accum += delta * PINCH_WHEEL_SCALE;
                    }
                } else {
                    let delta = dist - pinch.last_dist;
                    pinch.last_dist = dist;
                    pinch.wheel_accum += delta * PINCH_WHEEL_SCALE;
                }
                let emit = pinch.wheel_accum.trunc() as i32;
                if emit.abs() >= PINCH_WHEEL_MIN_STEP {
                    out.map_zoom = out.map_zoom.saturating_add(emit);
                    pinch.wheel_accum -= emit as f32;
                }
            }
            _ => {
                self.pinch = Some(PinchState {
                    ids: (p0.id, p1.id),
                    start_dist: dist,
                    last_dist: dist,
                    wheel_accum: 0.0,
                    engaged: false,
                });
            }
        }
    }

    fn handle_gameplay_swipe(&mut self, frame: TouchFrame, pt: TouchPoint, now: Instant, out: &mut TouchOutput) {
        let w = f32::from(frame.width.saturating_sub(1).max(1));
        let h = f32::from(frame.height.saturating_sub(1).max(1));
        match self.swipe.as_mut() {
            Some(swipe) if swipe.id == pt.id => {
                if swipe.consumed {
                    return;
                }
                if now.saturating_duration_since(swipe.started_at) > SWIPE_MAX_DURATION {
                    swipe.consumed = true;
                    return;
                }
                if self.cooldown_until.is_some_and(|until| now < until) {
                    return;
                }
                let dx = (f32::from(pt.x) - f32::from(swipe.start_x)) / w;
                let dy = (f32::from(pt.y) - f32::from(swipe.start_y)) / h;
                let adx = dx.abs();
                let ady = dy.abs();
                let button = if adx >= SWIPE_MIN_X && adx >= ady * SWIPE_AXIS_RATIO {
                    if dx > 0.0 { RIGHT } else { LEFT }
                } else if ady >= SWIPE_MIN_Y && ady >= adx * SWIPE_AXIS_RATIO {
                    if dy < 0.0 { UP } else { DOWN }
                } else {
                    0
                };
                if button != 0 {
                    out.pulse_buttons |= button;
                    swipe.consumed = true;
                    self.cooldown_until = Some(now + SWIPE_COOLDOWN);
                }
            }
            _ => {
                self.swipe = Some(SwipeState {
                    id: pt.id,
                    start_x: pt.x,
                    start_y: pt.y,
                    started_at: now,
                    consumed: false,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_point(active: bool, id: u8, x: u16, y: u16) -> [u8; 4] {
        [
            (if active { 0 } else { 0x80 }) | (id & 0x7F),
            (x & 0xFF) as u8,
            (((x >> 8) & 0x0F) as u8) | (((y & 0x0F) as u8) << 4),
            ((y >> 4) & 0xFF) as u8,
        ]
    }

    fn ds_usb_report(p0: Option<(u8, u16, u16)>, p1: Option<(u8, u16, u16)>) -> [u8; 64] {
        let mut r = [0u8; 64];
        r[0] = 0x01;
        r[33..37].copy_from_slice(&match p0 {
            Some((id, x, y)) => encode_point(true, id, x, y),
            None => encode_point(false, 0, 0, 0),
        });
        r[37..41].copy_from_slice(&match p1 {
            Some((id, x, y)) => encode_point(true, id, x, y),
            None => encode_point(false, 0, 0, 0),
        });
        r
    }

    fn ds_bt_report(p0: Option<(u8, u16, u16)>, p1: Option<(u8, u16, u16)>) -> [u8; 78] {
        let mut r = [0u8; 78];
        r[0] = 0x31;
        r[34..38].copy_from_slice(&match p0 {
            Some((id, x, y)) => encode_point(true, id, x, y),
            None => encode_point(false, 0, 0, 0),
        });
        r[38..42].copy_from_slice(&match p1 {
            Some((id, x, y)) => encode_point(true, id, x, y),
            None => encode_point(false, 0, 0, 0),
        });
        r
    }

    /// Off unless `LARP_DS_TOUCHPAD` asks; `on`/`1`/`auto` swipes too, `map`
    /// the map alone, `split` the halves of the click (larpcity d256160).
    #[test]
    fn parse_mode_is_off_unless_the_switch_asks() {
        assert_eq!(parse_mode(None), TouchpadMode::Off);
        assert_eq!(parse_mode(Some("")), TouchpadMode::Off);
        assert_eq!(parse_mode(Some("0")), TouchpadMode::Off);
        assert_eq!(parse_mode(Some(" OFF ")), TouchpadMode::Off);
        assert_eq!(parse_mode(Some("nonsense")), TouchpadMode::Off);
        assert_eq!(parse_mode(Some("1")), TouchpadMode::Full);
        assert_eq!(parse_mode(Some("auto")), TouchpadMode::Full);
        assert_eq!(parse_mode(Some("on")), TouchpadMode::Full);
        assert_eq!(parse_mode(Some("map")), TouchpadMode::MapOnly);
        assert_eq!(parse_mode(Some("Split")), TouchpadMode::Split);
    }

    #[test]
    fn parses_dualsense_usb_and_bluetooth_full_reports() {
        let usb = ds_usb_report(Some((7, 1234, 567)), Some((8, 1919, 1079)));
        let packets = parse_report(Sony::DualSense, &usb, false);
        assert_eq!(packets.as_slice().len(), 1);
        let f = packets.as_slice()[0];
        assert_eq!((f.width, f.height), (DS_WIDTH, DS_HEIGHT));
        assert_eq!(f.points[0], Some(TouchPoint { id: 7, x: 1234, y: 567 }));
        assert_eq!(f.points[1], Some(TouchPoint { id: 8, x: 1919, y: 1079 }));

        let bt = ds_bt_report(Some((3, 500, 200)), None);
        let packets_bt = parse_report(Sony::DualSense, &bt, true);
        assert_eq!(packets_bt.as_slice().len(), 1);
        assert_eq!(
            packets_bt.as_slice()[0].points,
            [Some(TouchPoint { id: 3, x: 500, y: 200 }), None]
        );

        // The short Bluetooth `0x01` report carries no touch data.
        assert!(parse_report(Sony::DualSense, &[0x01; 10], true).as_slice().is_empty());
    }

    #[test]
    fn parses_dualshock4_usb_and_bt_multi_packet_reports() {
        let mut usb = [0u8; 64];
        usb[0] = 0x01;
        usb[33] = 2; // 2 touch frames
        usb[35..39].copy_from_slice(&encode_point(true, 1, 100, 200));
        usb[39..43].copy_from_slice(&encode_point(false, 0, 0, 0));
        usb[44..48].copy_from_slice(&encode_point(true, 1, 400, 300));
        usb[48..52].copy_from_slice(&encode_point(true, 2, 1600, 942));

        let packets = parse_report(Sony::DualShock4, &usb, false);
        assert_eq!(packets.as_slice().len(), 2);
        assert_eq!(packets.as_slice()[0].points[0], Some(TouchPoint { id: 1, x: 100, y: 200 }));
        assert_eq!(packets.as_slice()[1].points[0], Some(TouchPoint { id: 1, x: 400, y: 300 }));
        assert_eq!(packets.as_slice()[1].points[1], Some(TouchPoint { id: 2, x: 1600, y: 942 }));

        let mut bt = [0u8; 78];
        bt[0] = 0x11;
        bt[35] = 1;
        bt[37..41].copy_from_slice(&encode_point(true, 5, 1919, 942));
        bt[41..45].copy_from_slice(&encode_point(false, 0, 0, 0));
        let packets_bt = parse_report(Sony::DualShock4, &bt, true);
        assert_eq!(packets_bt.as_slice().len(), 1);
        assert_eq!(packets_bt.as_slice()[0].points[0], Some(TouchPoint { id: 5, x: 1919, y: 942 }));

        // A full report with no packets still resets the state.
        usb[33] = 0;
        assert_eq!(
            parse_report(Sony::DualShock4, &usb, false).as_slice(),
            &[TouchFrame { width: DS4_WIDTH, height: DS4_HEIGHT, points: [None, None] }]
        );
        bt[35] = 0;
        assert_eq!(
            parse_report(Sony::DualShock4, &bt, true).as_slice(),
            &[TouchFrame { width: DS4_WIDTH, height: DS4_HEIGHT, points: [None, None] }]
        );
        assert!(parse_report(Sony::DualShock4, &[0x01; 10], true).as_slice().is_empty());
    }

    #[test]
    fn ds4_zero_count_clears_stale_right_half_touch_before_split_click() {
        let t0 = Instant::now();

        let ds4_usb = |touch: Option<(u8, u16, u16)>| {
            let mut r = [0u8; 64];
            r[0] = 0x01;
            if let Some((id, x, y)) = touch {
                r[33] = 1;
                r[35..39].copy_from_slice(&encode_point(true, id, x, y));
                r[39..43].copy_from_slice(&encode_point(false, 0, 0, 0));
            }
            r
        };
        let ds4_bt = |touch: Option<(u8, u16, u16)>| {
            let mut r = [0u8; 78];
            r[0] = 0x11;
            if let Some((id, x, y)) = touch {
                r[35] = 1;
                r[37..41].copy_from_slice(&encode_point(true, id, x, y));
                r[41..45].copy_from_slice(&encode_point(false, 0, 0, 0));
            }
            r
        };

        for bluetooth in [false, true] {
            let mut tracker = TouchpadTracker::new();
            let parse = |touch: Option<(u8, u16, u16)>| {
                if bluetooth {
                    parse_report(Sony::DualShock4, &ds4_bt(touch), true)
                } else {
                    parse_report(Sony::DualShock4, &ds4_usb(touch), false)
                }
            };

            // Touch the right half without clicking, then lift it.
            let right_touch = parse(Some((1, 1500, 450)));
            assert!(!tracker.update(TouchpadMode::Split, &right_touch, false, false, false, t0).click_as_menu);
            let zero_count = parse(None);
            assert!(
                !tracker
                    .update(TouchpadMode::Split, &zero_count, false, false, false, t0 + Duration::from_millis(20))
                    .click_as_menu
            );

            // A click with no finger down is View, not a stale Menu.
            assert!(
                !tracker
                    .update(TouchpadMode::Split, &zero_count, true, false, false, t0 + Duration::from_millis(40))
                    .click_as_menu,
                "bluetooth={bluetooth}: no-touch click after a zero-count lift is View"
            );

            // Let go and click with the right half's finger down: Menu.
            tracker.update(TouchpadMode::Split, &zero_count, false, false, false, t0 + Duration::from_millis(60));
            let right_touch2 = parse(Some((2, 1500, 450)));
            assert!(
                tracker
                    .update(TouchpadMode::Split, &right_touch2, true, false, false, t0 + Duration::from_millis(80))
                    .click_as_menu,
                "bluetooth={bluetooth}: a right-half click is Menu"
            );
        }
    }

    #[test]
    fn gameplay_swipes_emit_dpad_pulses_and_reject_brushes_or_slow_drags() {
        let mut tracker = TouchpadTracker::new();
        let t0 = Instant::now();

        let step = |tracker: &mut TouchpadTracker, p0, now| {
            let packets = parse_report(Sony::DualSense, &ds_usb_report(p0, None), false);
            tracker.update(TouchpadMode::Full, &packets, false, false, false, now)
        };

        // A small accidental brush (10% of the width) does not trigger.
        assert_eq!(step(&mut tracker, Some((1, 200, 500)), t0).pulse_buttons, 0);
        assert_eq!(step(&mut tracker, Some((1, 390, 510)), t0 + Duration::from_millis(50)).pulse_buttons, 0);
        // Lift.
        assert_eq!(step(&mut tracker, None, t0 + Duration::from_millis(60)).pulse_buttons, 0);

        // A crisp swipe right taps Right once, then stays consumed.
        let t1 = t0 + Duration::from_millis(100);
        assert_eq!(step(&mut tracker, Some((2, 300, 500)), t1).pulse_buttons, 0);
        assert_eq!(step(&mut tracker, Some((2, 950, 520)), t1 + Duration::from_millis(60)).pulse_buttons, RIGHT);
        assert_eq!(step(&mut tracker, Some((2, 1600, 520)), t1 + Duration::from_millis(100)).pulse_buttons, 0);
        assert_eq!(step(&mut tracker, None, t1 + Duration::from_millis(120)).pulse_buttons, 0);

        // A crisp swipe up after the cooldown (y falls toward the top: Up).
        let t2 = t1 + Duration::from_millis(400);
        assert_eq!(step(&mut tracker, Some((3, 960, 800)), t2).pulse_buttons, 0);
        assert_eq!(step(&mut tracker, Some((3, 970, 350)), t2 + Duration::from_millis(70)).pulse_buttons, UP);
        assert_eq!(step(&mut tracker, None, t2 + Duration::from_millis(90)).pulse_buttons, 0);

        // A slow drag past the swipe's longest is no tap.
        let t3 = t2 + Duration::from_millis(400);
        assert_eq!(step(&mut tracker, Some((4, 1500, 500)), t3).pulse_buttons, 0);
        assert_eq!(step(&mut tracker, Some((4, 400, 500)), t3 + Duration::from_millis(600)).pulse_buttons, 0);
    }

    #[test]
    fn map_mode_pans_with_one_finger_and_pinch_zooms_with_two() {
        let mut tracker = TouchpadTracker::new();
        let t0 = Instant::now();

        // Enter the map with no fingers down.
        let empty = parse_report(Sony::DualSense, &ds_usb_report(None, None), false);
        tracker.update(TouchpadMode::MapOnly, &empty, false, true, false, t0);

        // One finger past the deadzone pans by the travel.
        let p_start = parse_report(Sony::DualSense, &ds_usb_report(Some((1, 500, 500)), None), false);
        assert_eq!(tracker.update(TouchpadMode::MapOnly, &p_start, false, true, false, t0).map_pan, [0.0, 0.0]);

        let p_move = parse_report(Sony::DualSense, &ds_usb_report(Some((1, 884, 608)), None), false);
        let out1 = tracker.update(TouchpadMode::MapOnly, &p_move, false, true, false, t0);
        assert!(out1.map_pan[0] > 0.19 && out1.map_pan[0] < 0.21);
        assert!(out1.map_pan[1] > 0.09 && out1.map_pan[1] < 0.11);
        assert_eq!(out1.pulse_buttons, 0);

        // Two fingers spreading zoom in, closing zoom out.
        let pinch0 =
            parse_report(Sony::DualSense, &ds_usb_report(Some((1, 800, 540)), Some((2, 1120, 540))), false);
        assert_eq!(tracker.update(TouchpadMode::MapOnly, &pinch0, false, true, false, t0).map_zoom, 0);

        let spread =
            parse_report(Sony::DualSense, &ds_usb_report(Some((1, 400, 540)), Some((2, 1520, 540))), false);
        let out_in = tracker.update(TouchpadMode::MapOnly, &spread, false, true, false, t0);
        assert!(out_in.map_zoom > 300, "spread zooms in, got {}", out_in.map_zoom);

        let close =
            parse_report(Sony::DualSense, &ds_usb_report(Some((1, 700, 540)), Some((2, 1220, 540))), false);
        let out_out = tracker.update(TouchpadMode::MapOnly, &close, false, true, false, t0);
        assert!(out_out.map_zoom < -200, "pinch zooms out, got {}", out_out.map_zoom);

        // Closing the map with fingers still down suppresses a swipe until
        // they lift.
        let drag_after_close =
            parse_report(Sony::DualSense, &ds_usb_report(Some((1, 1600, 540)), None), false);
        let out_close = tracker.update(TouchpadMode::Full, &drag_after_close, false, false, false, t0);
        assert!(out_close.clear_pulse);
        assert_eq!(out_close.pulse_buttons, 0);
    }

    #[test]
    fn split_click_latches_right_half_as_menu_and_left_half_as_view() {
        let mut tracker = TouchpadTracker::new();
        let t0 = Instant::now();

        // A click on the right half is Menu, even if the finger slides left.
        let right = parse_report(Sony::DualSense, &ds_usb_report(Some((1, 1400, 500)), None), false);
        assert!(tracker.update(TouchpadMode::Split, &right, true, false, false, t0).click_as_menu);

        let slid_left = parse_report(Sony::DualSense, &ds_usb_report(Some((1, 200, 500)), None), false);
        assert!(tracker.update(TouchpadMode::Split, &slid_left, true, false, false, t0).click_as_menu);

        // Let go: no more.
        assert!(!tracker.update(TouchpadMode::Split, &slid_left, false, false, false, t0).click_as_menu);

        // The left half stays View.
        assert!(!tracker.update(TouchpadMode::Split, &slid_left, true, false, false, t0).click_as_menu);

        // `on` never turns the click into Menu.
        assert!(!tracker.update(TouchpadMode::Full, &right, true, false, false, t0).click_as_menu);
    }

    #[test]
    fn multitouch_lift_and_settings_menu_suppress_spurious_swipes() {
        let mut tracker = TouchpadTracker::new();
        let t0 = Instant::now();

        // Two fingers down in the world: lifting one and moving it must not
        // fire a swipe until every finger is off.
        let two = parse_report(
            Sony::DualSense,
            &ds_usb_report(Some((1, 400, 500)), Some((2, 1200, 500))),
            false,
        );
        assert_eq!(tracker.update(TouchpadMode::Full, &two, false, false, false, t0).pulse_buttons, 0);

        let one_moved = parse_report(Sony::DualSense, &ds_usb_report(Some((1, 1500, 500)), None), false);
        assert_eq!(
            tracker
                .update(TouchpadMode::Full, &one_moved, false, false, false, t0 + Duration::from_millis(40))
                .pulse_buttons,
            0
        );

        // F10's menu clears a tap and suppresses swipes and the halves.
        let out_menu =
            tracker.update(TouchpadMode::Split, &one_moved, true, false, true, t0 + Duration::from_millis(60));
        assert!(out_menu.clear_pulse);
        assert!(!out_menu.click_as_menu);
        assert_eq!(out_menu.pulse_buttons, 0);
        assert_eq!(out_menu.map_pan, [0.0, 0.0]);
        assert_eq!(out_menu.map_zoom, 0);
    }
}
