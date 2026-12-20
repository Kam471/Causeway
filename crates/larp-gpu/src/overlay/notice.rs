//! Short notices in the middle of the output's bottom, as a console shows
//! them: "controller disconnected", "Sam joined", "support zip saved". One
//! shows at a time; a new one takes the place of the one shown. Each has a
//! name, so its owner can take it away ([`clear`]) without taking away a
//! newer one of someone else's, and either stays until cleared or goes
//! after a time ([`show`]).
//!
//! `LARP_NOTICES` (on; `0` or `off` = no notice is ever shown, as before).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::{Band, Panel, Row, Span, Tone};

/// The notice shown: its name and its number (one more at each show).
static SHOWN: Mutex<Option<(&'static str, u64)>> = Mutex::new(None);
static NUMBER: AtomicU64 = AtomicU64::new(0);

/// Whether notices are on (`LARP_NOTICES`), read once.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_NOTICES"))
}

/// The panel for `lines`: the first as a heading, the rest as text.
pub(crate) fn panel(lines: &[&str]) -> Panel {
    let rows = lines
        .iter()
        .enumerate()
        .map(|(i, line)| Row {
            band: Band::Plain,
            spans: vec![Span {
                column: 0,
                text: (*line).to_owned(),
                tone: if i == 0 { Tone::Heading } else { Tone::Text },
            }],
        })
        .collect();
    Panel { columns: 1, rows }.fit(1)
}

/// Shows the notice `name` with `lines` from the next present on, in place
/// of the one shown; for `time`, or until [`clear`] when `None`.
pub fn show(name: &'static str, lines: &[&str], time: Option<Duration>) {
    if !on() || lines.is_empty() {
        return;
    }
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    {
        let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
        *shown = Some((name, number));
        super::show_at_bottom(panel(lines));
    }
    tracing::info!("notice: {}", lines.join(" / "));
    if let Some(time) = time {
        let _ = std::thread::Builder::new()
            .name("larp notice".into())
            .spawn(move || {
                std::thread::sleep(time);
                take_away(|shown| shown == Some((name, number)));
            });
    }
}

/// Takes away the notice `name` if it is the one shown.
pub fn clear(name: &'static str) {
    take_away(|shown| shown.is_some_and(|(n, _)| n == name));
}

/// A held input can update ten times a second. It owns its lifetime, so
/// don't spawn a timer thread or write a log line per step. Keep other
/// notices (for instance a disconnected controller) in front.
pub fn triggers(name: &'static str, held: [bool; 2], right: bool, levels: [u8; 2]) {
    if !on() || !held.contains(&true) {
        return;
    }
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    if shown.is_some_and(|(other, _)| other != name) {
        return;
    }
    *shown = Some((name, NUMBER.fetch_add(1, Ordering::Relaxed) + 1));
    super::show_at_bottom(trigger_panel(held, right, levels));
}

fn trigger_panel(held: [bool; 2], right: bool, levels: [u8; 2]) -> Panel {
    const ACTIVE: [u8; 3] = [255, 156, 123];
    const DOWN: [u8; 3] = [104, 231, 204];
    const IDLE: [u8; 3] = [151, 166, 191];
    let side = usize::from(right);
    let labels = ["Z  LT", "X  RT"];
    let mut spans = Vec::with_capacity(2);
    let mut parts = Vec::with_capacity(5);
    for i in 0..2 {
        let colour = if i == side {
            ACTIVE
        } else if held[i] {
            DOWN
        } else {
            IDLE
        };
        let pct = levels[i].min(100);
        spans.push(Span {
            column: (i * 14) as u16,
            text: format!(
                "{}{} {:>3}%",
                if side == i { ">" } else { " " },
                labels[i],
                pct
            ),
            tone: Tone::Rgb(colour),
        });
        if i > 0 {
            parts.push((5535, super::BACKGROUND));
        }
        let extent = u16::from(pct) * 300;
        parts.push((extent, colour));
        parts.push((30000 - extent, super::BORDER));
    }
    Panel {
        columns: 26,
        rows: vec![
            Row {
                band: Band::Plain,
                spans,
            },
            Row {
                band: Band::Meter {
                    parts,
                    mark: None,
                    thick: 5,
                },
                spans: vec![],
            },
            Row {
                band: Band::Plain,
                spans: vec![Span {
                    column: 3,
                    text: format!("- / +   Adjust {}", if right { "RT" } else { "LT" }),
                    tone: Tone::Text,
                }],
            },
        ],
    }
}

pub(super) fn position((w, h): (u32, u32), (ow, oh): (u32, u32), inset: u32) -> (u32, u32) {
    ((ow - w) / 2, (oh - h).saturating_sub(inset.max(oh / 12)))
}

/// Use the existing bitmap font, including when there is no native font
/// service. Paint once per change, with no extra thread or GDI surface.
pub(super) fn fitted(
    panel: &Panel,
    grid: (u32, u32),
    output: (u32, u32),
) -> Option<super::Picture> {
    let (gw, gh) = grid;
    let mut look = super::Look::corner(1.0);
    let (w, h) = super::size(panel, &look);
    let scale = (gh as f32 / 900.).clamp(0.8, 2.5);
    look.scale = scale
        .min(gw as f32 * 0.94 / w as f32)
        .min(gh as f32 * 0.3 / h as f32);
    if look.scale < 0.5 {
        return None;
    }
    let p = super::raster(panel, look);
    let rgba = p
        .pixels
        .into_iter()
        .map(|c| {
            let [r, g, b] = c;
            [r, g, b, if c == super::BACKGROUND { 228 } else { 255 }]
        })
        .collect();
    super::fitted_picture(
        (p.width, p.height),
        rgba,
        grid,
        output,
        super::direct_paint(),
    )
}

fn take_away(this: impl FnOnce(Option<(&'static str, u64)>) -> bool) {
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    if this(*shown) {
        *shown = None;
        super::hide_bottom();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_is_a_heading_and_lines_of_text() {
        let p = panel(&["Controller disconnected", "Reconnect it to keep playing"]);
        assert_eq!(p.rows.len(), 2);
        assert_eq!(p.rows[0].spans[0].tone, Tone::Heading);
        assert_eq!(p.rows[1].spans[0].tone, Tone::Text);
        assert!(p.columns as usize >= "Reconnect it to keep playing".len());
    }

    #[test]
    fn trigger_levels_and_active_side_fit_the_client_and_stay_above_subtitles() {
        let p = trigger_panel([true, true], true, [45, 55]);
        assert!(p.rows[0].spans[1].text.starts_with(">X"));
        let Band::Meter { ref parts, .. } = p.rows[1].band else {
            panic!()
        };
        assert_eq!(
            parts.iter().map(|p| p.0).collect::<Vec<_>>(),
            [13500, 16500, 5535, 16500, 13500]
        );
        for (screen, client) in [
            ((5120, 1440), [1024, 768]),
            ((1280, 720), [1280, 720]),
            ((1920, 1080), [3840, 1080]),
            ((5120, 1440), [5120, 1440]),
        ] {
            let grid = super::super::paint_grid(screen, client).unwrap_or(screen);
            let draw = fitted(&p, grid, screen).unwrap();
            let start = position((draw.width, draw.height), screen, 0);
            assert!(start.1 > screen.1 / 2);
            assert_eq!(start.1 + draw.height, screen.1 - screen.1 / 12);
            let visible_w = draw.width * client[0] / screen.0;
            let visible_h = draw.height * client[1] / screen.1;
            assert!(visible_w >= 229 && visible_w <= client[0]);
            assert!(visible_h >= 54 && visible_h < client[1] / 4);
        }
    }
}
