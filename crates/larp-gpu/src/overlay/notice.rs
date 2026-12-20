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
        let _ = std::thread::Builder::new().name("larp notice".into()).spawn(move || {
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
pub fn status(name: &'static str, lines: &[&str]) {
    if !on() || lines.is_empty() {
        return;
    }
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    if shown.is_some_and(|(other, _)| other != name) {
        return;
    }
    *shown = Some((name, NUMBER.fetch_add(1, Ordering::Relaxed) + 1));
    super::show_at_bottom(panel(lines));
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
}
