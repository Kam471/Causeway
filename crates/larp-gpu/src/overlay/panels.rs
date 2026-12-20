//! How the performance panels look, from the settings menu (live) or the
//! start (`LARP_PANEL_*`, set by `larp run` from the menu's file): the corner
//! the small and medium panels sit in, how dark the shade behind the panels
//! is, and which of their parts show.

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

/// A part of the panels that can be hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The frame time and the 1 % low after the rate (small).
    SmallDetail = 0,
}

/// Each part's start variable and key in the menu's file.
pub const PARTS: [(Part, &str); 1] = [(Part::SmallDetail, "panel_small_detail")];

const UNREAD: u32 = u32::MAX;
/// The hidden parts, a bit each ([`UNREAD`] until the start was read).
static HIDDEN: AtomicU32 = AtomicU32::new(UNREAD);
/// Position in the free portion of the display, in percent.
static POSITION: AtomicU32 = AtomicU32::new(UNREAD);
/// The shade's strength in percent (`u8::MAX` unread).
static OPACITY: AtomicU8 = AtomicU8::new(u8::MAX);
/// The background's colour, an index into [`COLOURS`] (`u8::MAX` unread).
static COLOUR: AtomicU8 = AtomicU8::new(u8::MAX);

/// The background's colours by their keys in the menu's file, black first (the default); each at
/// its corners (top left, top right, bottom left, bottom right): a little lighter at the top right.
pub const COLOURS: [(&str, [[f32; 3]; 4]); 10] = [
    ("black", [[0.0, 0.0, 0.0], [22.0, 22.0, 26.0], [0.0, 0.0, 0.0], [8.0, 8.0, 10.0]]),
    ("plum", [[90.0, 46.0, 99.0], [146.0, 77.0, 138.0], [69.0, 36.0, 86.0], [91.0, 37.0, 101.0]]),
    ("graphite", [[38.0, 40.0, 44.0], [62.0, 65.0, 70.0], [30.0, 32.0, 35.0], [44.0, 46.0, 50.0]]),
    ("navy", [[14.0, 24.0, 58.0], [32.0, 52.0, 104.0], [10.0, 18.0, 44.0], [18.0, 30.0, 70.0]]),
    ("petrol", [[8.0, 50.0, 60.0], [18.0, 88.0, 100.0], [6.0, 38.0, 46.0], [10.0, 58.0, 68.0]]),
    ("forest", [[16.0, 52.0, 30.0], [34.0, 90.0, 52.0], [12.0, 40.0, 22.0], [20.0, 58.0, 34.0]]),
    ("wine", [[76.0, 14.0, 30.0], [124.0, 30.0, 52.0], [58.0, 10.0, 22.0], [86.0, 18.0, 34.0]]),
    ("violet", [[52.0, 26.0, 96.0], [90.0, 52.0, 150.0], [40.0, 18.0, 76.0], [60.0, 30.0, 106.0]]),
    ("brown", [[64.0, 40.0, 22.0], [104.0, 70.0, 42.0], [50.0, 30.0, 16.0], [72.0, 46.0, 26.0]]),
    ("midnight", [[10.0, 12.0, 30.0], [26.0, 30.0, 64.0], [6.0, 8.0, 22.0], [14.0, 16.0, 38.0]]),
];

/// The background's colour at its corners.
pub fn background() -> [[f32; 3]; 4] {
    let mut i = COLOUR.load(Ordering::Relaxed);
    if i == u8::MAX {
        let wanted = var("panel_color").unwrap_or_default();
        i = COLOURS.iter().position(|c| c.0 == wanted.trim()).unwrap_or(0) as u8;
        COLOUR.store(i, Ordering::Relaxed);
    }
    COLOURS[usize::from(i).min(COLOURS.len() - 1)].1
}

fn var(key: &str) -> Option<String> {
    std::env::var(format!("LARP_{}", key.to_ascii_uppercase())).ok().filter(|v| !v.trim().is_empty())
}

fn opacity_of(value: &str) -> u8 {
    value.trim().parse::<u32>().map_or(50, |p| p.min(100) as u8)
}

fn off(value: &str) -> bool {
    matches!(value.trim(), "0" | "off" | "false")
}

fn hidden() -> u32 {
    let h = HIDDEN.load(Ordering::Acquire);
    if h != UNREAD {
        return h;
    }
    let read = PARTS.iter().fold(0, |acc, (part, key)| match var(key) {
        Some(v) if off(&v) => acc | 1 << *part as u32,
        _ => acc,
    });
    let _ = HIDDEN.compare_exchange(UNREAD, read, Ordering::AcqRel, Ordering::Acquire);
    HIDDEN.load(Ordering::Acquire)
}

/// Whether `part` shows.
pub fn shows(part: Part) -> bool {
    hidden() & 1 << part as u32 == 0
}

// Percent of the space left after the panel and its margins. One atomic
// keeps the two axes together if the menu changes them while drawing.
fn position_of(value: &str) -> u32 {
    fn percentage(raw: &str) -> Option<u32> {
        raw.parse::<u32>().ok().filter(|n| *n <= 100)
    }
    let (x, y) = match value.trim() {
        "top-right" | "right" => (100, 0),
        "bottom-left" => (0, 100),
        "bottom-right" => (100, 100),
        value => value.split_once('x')
            .and_then(|(x, y)| Some((percentage(x)?, percentage(y)?)))
            .unwrap_or((0, 0)),
    };
    x | (y << 8)
}

fn position() -> u32 {
    let stored = POSITION.load(Ordering::Acquire);
    if stored != UNREAD {
        return stored;
    }
    let parsed = position_of(&var("panel_corner").unwrap_or_default());
    // A live selection made during startup takes precedence.
    POSITION.compare_exchange(UNREAD, parsed, Ordering::AcqRel, Ordering::Acquire)
        .map_or_else(|actual| actual, |_| parsed)
}

/// Keep the nearest-corner reading for callers interested only in the side.
pub fn sides() -> (bool, bool) {
    let p = position();
    (p & 0xff >= 50, p >> 8 >= 50)
}

fn axis(room: u32, margin: u32, percent: u32) -> u32 {
    // Preserve earlier corner behaviour even if there is barely room.
    match percent {
        0 => margin.min(room),
        100 => room.saturating_sub(margin),
        _ => {
            let pad = margin.min(room / 2);
            pad + ((u64::from(room - 2 * pad) * u64::from(percent) + 50) / 100) as u32
        }
    }
}

/// The shade's strength behind the panels, 0 to 1.
pub fn opacity() -> f32 {
    let mut p = OPACITY.load(Ordering::Relaxed);
    if p == u8::MAX {
        p = var("panel_opacity").map_or(50, |v| opacity_of(&v));
        OPACITY.store(p, Ordering::Relaxed);
    }
    f32::from(p) / 100.0
}

/// The panels' size and their letters' size, in percent (`u8::MAX` unread).
static SCALE: AtomicU8 = AtomicU8::new(u8::MAX);

fn percent(at: &AtomicU8, key: &str) -> f32 {
    let mut p = at.load(Ordering::Relaxed);
    if p == u8::MAX {
        p = var(key).and_then(|v| v.trim().parse::<u32>().ok()).map_or(100, |v| v.clamp(50, 200) as u8);
        at.store(p, Ordering::Relaxed);
    }
    f32::from(p) / 100.0
}

/// How much larger (or smaller) the panels are drawn than their own size.
pub fn scale() -> f32 {
    percent(&SCALE, "panel_scale")
}

/// Sets an option of the panels by its key in the menu's file, at once.
/// False if the key is not one of theirs.
pub fn set(key: &str, value: &str) -> bool {
    match key {
        "panel_corner" => POSITION.store(position_of(value), Ordering::Release),
        "panel_opacity" => OPACITY.store(opacity_of(value), Ordering::Relaxed),
        "panel_scale" => SCALE.store(value.trim().parse::<u32>().map_or(100, |v| v.clamp(50, 200)) as u8, Ordering::Relaxed),
        "panel_color" => COLOUR.store(COLOURS.iter().position(|c| c.0 == value.trim()).unwrap_or(0) as u8, Ordering::Relaxed),
        _ => {
            let Some(&(part, _)) = PARTS.iter().find(|(_, k)| *k == key) else { return false };
            let bit = 1 << part as u32;
            let now = hidden();
            let _ = HIDDEN.compare_exchange(now, if off(value) { now | bit } else { now & !bit }, Ordering::AcqRel, Ordering::Acquire);
        }
    }
    true
}

/// Position a panel within the available part of the render surface.
pub(crate) fn place((w, h): (u32, u32), (width, height): (u32, u32), margin: u32) -> (u32, u32) {
    let p = position();
    (axis(width.saturating_sub(w), margin, p & 0xff),
     axis(height.saturating_sub(h), margin, p >> 8))
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn older_corner_names_keep_their_pixel_positions() {
        for (key, pct, old) in [
            ("", "0x0", (10, 10)), ("top-left", "0x0", (10, 10)),
            ("right", "100x0", (690, 10)), ("top-right", "100x0", (690, 10)),
            ("bottom-left", "0x100", (10, 390)), ("bottom-right", "100x100", (690, 390)),
            ("50x50", "50x50", (350, 200)), ("25x75", "25x75", (180, 295)),
        ] {
            let p = position_of(key);
            assert_eq!(p, position_of(pct), "{key}");
            assert_eq!((axis(700, 10, p & 255), axis(400, 10, p >> 8)), old);
        }
    }

    #[test]
    fn free_placement_stays_visible_at_different_sizes() {
        for bad in ["bad", "-1x2", "1x2x3", "5x101", "999999999999x99", "50x"] {
            assert_eq!(position_of(bad), 0);
        }
        for room in [0, 1, 4, 17, 22, 195, 3440, 7680, u32::MAX] {
            for pct in 0..=100 {
                let offset = axis(room, 12, pct);
                assert!(offset <= room);
                if room >= 24 { assert!((12..=room - 12).contains(&offset)); }
            }
        }
    }
}
