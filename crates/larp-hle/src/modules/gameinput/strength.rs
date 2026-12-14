//! KEY PRESS STRENGTH (`LARP_KEY_STRENGTH`): how hard the keys and mouse
//! buttons bound to the triggers press them, as a percentage. LT and RT are
//! pressed at that percent (1 to 100; 100, the default, is a full press as
//! before), so a 60 percent press holds the trigger at 0.6.
//!
//! Ported from Darner's `gameinput/strength.rs` (commits 7ddf6d7 and
//! de4dd7a, merged in b60715f; trustno1-coder, GPL-3.0-or-later), reduced to
//! Causeway's switch: one `LARP_KEY_STRENGTH` for both triggers, with no F1
//! row, controls.ini keys or step hotkeys. Unset, empty, `0`, `off`, `false`,
//! `no`, or a value that is not a number keeps the old full press. A number
//! from 1 to 100 is clamped to 1..=100 (tenths work as in Darner's file, for
//! example `62.5`).
//!
//! Only what keys and mouse buttons press is scaled: real pads, the menu and
//! map mouse's wheel triggers and the map wheel's zoom are not. In Causeway's
//! `LARP_KEYBOARD_DRIVING` at the wheel, MoveUp (W) presses RT (gas) and
//! MoveDown (S) presses LT (brake / reverse); in `LARP_FLIGHT_KEYS` throttle
//! up (W) presses RT and throttle down (S) presses LT. The same keys on foot,
//! and the LT / RT bindings themselves, are scaled too.

use std::sync::OnceLock;

/// A full press: the old behaviour and the default.
pub(crate) const FULL: f32 = 100.0;
/// The least a strength can be: a key that presses nothing would be unbound.
pub(crate) const LEAST: f32 = 1.0;
/// The environment switch.
pub(crate) const ENV: &str = "LARP_KEY_STRENGTH";

/// A percentage as written (`60`, `60%`, ` 62.5 % `), clamped to
/// [`LEAST`]..=[`FULL`] and rounded to a tenth of a percent so steps do not
/// drift. `None` for unset, empty, `0` or an off word (`off`, `false`,
/// `no`), for negative numbers, and for text that is not a number.
pub(crate) fn parse_setting(text: Option<&str>) -> Option<f32> {
    let text = text?.trim();
    if text.is_empty() {
        return None;
    }
    let number = text.trim_end_matches('%').trim();
    match number.to_ascii_lowercase().as_str() {
        "off" | "false" | "no" => return None,
        "on" | "true" | "yes" => return Some(FULL),
        _ => {}
    }
    let n = number.parse::<f32>().ok().filter(|n| n.is_finite())?;
    // 0 turns the scaling off (the old full press); so does a negative number.
    if n <= 0.0 {
        return None;
    }
    Some(round(n.clamp(LEAST, FULL)))
}

/// To a tenth of a percent, so steps of 12.5 do not drift (Darner's file
/// format; the launcher offers whole percents in steps of 5).
fn round(n: f32) -> f32 {
    (n * 10.0).round() / 10.0
}

/// A percentage as text: `60`, `62.5`.
pub(crate) fn text(n: f32) -> String {
    let n = round(n);
    if n.fract() == 0.0 { format!("{n:.0}") } else { format!("{n}") }
}

fn is_off(raw: &str) -> bool {
    let t = raw.trim().to_ascii_lowercase();
    let number = t.trim_end_matches('%').trim();
    matches!(number, "" | "off" | "false" | "no") || number.parse::<f32>().is_ok_and(|n| n <= 0.0)
}

/// The strength now (percent): `LARP_KEY_STRENGTH` read once, [`FULL`] when
/// unset, off or not a number.
pub(crate) fn current() -> f32 {
    static NOW: OnceLock<f32> = OnceLock::new();
    *NOW.get_or_init(|| {
        let raw = std::env::var(ENV).ok();
        match parse_setting(raw.as_deref()) {
            Some(percent) => {
                if percent < FULL {
                    tracing::info!(
                        strength = %text(percent),
                        "{ENV}: keys and mouse buttons press LT and RT at this percent"
                    );
                }
                percent
            }
            None => {
                if let Some(bad) = raw.as_deref().map(str::trim).filter(|r| !r.is_empty() && !is_off(r)) {
                    tracing::warn!("{ENV}={bad}: not 1 to 100 percent; keys press the triggers fully");
                }
                FULL
            }
        }
    })
}

/// A trigger's value from keys (0 to 1) at `percent`. A full strength leaves
/// it alone; less scales it (1.0 at 60 becomes 0.6), so a digital press is an
/// analog press at that percent.
pub(crate) fn scaled(value: f32, percent: f32) -> f32 {
    if percent >= FULL { value } else { value * (percent / FULL) }
}

/// Both triggers' values from keys at `percent`: LT (aim / brake) and RT
/// (shoot / gas).
pub(crate) fn both(left_trigger: f32, right_trigger: f32, percent: f32) -> (f32, f32) {
    (scaled(left_trigger, percent), scaled(right_trigger, percent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strengths_parse_with_or_without_the_sign_and_are_clamped() {
        assert_eq!(parse_setting(Some("60")), Some(60.0));
        assert_eq!(parse_setting(Some(" 75% ")), Some(75.0));
        assert_eq!(parse_setting(Some("62.5 %")), Some(62.5));
        assert_eq!(parse_setting(Some("0.5")), Some(LEAST));
        assert_eq!(parse_setting(Some("250")), Some(FULL));
        assert_eq!(parse_setting(Some("100")), Some(FULL));
        assert_eq!(parse_setting(Some("1")), Some(LEAST));
        assert_eq!(parse_setting(Some("hard")), None);
        assert_eq!(parse_setting(Some("NaN")), None);
        assert_eq!(parse_setting(Some("inf")), None);
        assert_eq!(parse_setting(Some("")), None);
        assert_eq!(parse_setting(None), None);
    }

    #[test]
    fn unset_zero_and_off_words_restore_the_full_press() {
        for raw in ["0", "0.0", " 0 ", "off", " OFF ", "false", "no", "-5", "hard", "NaN"] {
            assert_eq!(parse_setting(Some(raw)), None, "{raw:?}");
            assert_eq!(parse_setting(Some(raw)).unwrap_or(FULL), FULL, "{raw:?}");
        }
        for raw in ["on", "true", "YES", "100", "150"] {
            assert_eq!(parse_setting(Some(raw)), Some(FULL), "{raw:?}");
        }
        assert!(is_off("0") && is_off("off") && is_off(" -2 ") && !is_off("60") && !is_off("hard"));
    }

    #[test]
    fn percentages_are_written_without_needless_decimals() {
        assert_eq!(text(60.0), "60");
        assert_eq!(text(62.5), "62.5");
        assert_eq!(text(87.500_01), "87.5");
        assert_eq!(text(100.0), "100");
    }

    #[test]
    fn a_full_strength_leaves_the_trigger_alone_and_less_scales_it() {
        assert_eq!(scaled(1.0, FULL), 1.0);
        assert_eq!(scaled(0.0, 60.0), 0.0);
        assert!((scaled(1.0, 60.0) - 0.6).abs() < 1e-6);
        assert!((scaled(1.0, 12.5) - 0.125).abs() < 1e-6);
        // Both triggers scale alike: a 60% key press is 0.6 on LT and RT.
        let (lt, rt) = both(1.0, 1.0, 60.0);
        assert!((lt - 0.6).abs() < 1e-6 && (rt - 0.6).abs() < 1e-6);
        // An unpressed trigger stays off.
        assert_eq!(both(0.0, 1.0, 60.0).0, 0.0);
        // Full strength: both untouched, bit for bit.
        assert_eq!(both(0.37, 1.0, FULL), (0.37, 1.0));
    }
}
