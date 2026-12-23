//! Review and edit the supported F10 picture and input choices while
//! the game is closed. The launcher owns all paths and option lists.
use crate::ini_line;
#[cfg(all(test, windows))]
use crate::rig;
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

struct OptionSet {
    key: &'static str,
    label: &'static str,
    variable: Option<&'static str>,
    default_val: Option<&'static str>,
    values: &'static [(&'static str, f64)],
}
include!(concat!(env!("OUT_DIR"), "/f10_choices.rs"));

#[cfg(windows)]
mod launch;
#[cfg(windows)]
pub use launch::{launcher_wins, prepare_choices, supported, upgrade_run};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    key: String,
    value: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    key: &'static str,
    label: &'static str,
    pub(crate) variable: Option<&'static str>,
    default_val: Option<&'static str>,
    choices: Vec<&'static str>,
    selected: Option<&'static str>,
    repeated: bool,
}

impl OptionSet {
    fn choice(&self, raw: &str) -> Option<&'static str> {
        let v = raw.trim();
        if v.eq_ignore_ascii_case("default") {
            return Some("default");
        }
        if let Some(&(token, _)) = self.values.iter().find(|(s, _)| s.eq_ignore_ascii_case(v)) {
            return Some(token);
        }
        // Match settings::parse's numeric aliases, after its named choices.
        let n = v.parse::<f64>().ok()?;
        self.values
            .iter()
            .find(|(_, number)| (number - n).abs() < 1e-4)
            .map(|p| p.0)
    }

    fn accepts(&self, token: &str) -> bool {
        token == "default" || self.values.iter().any(|&(s, _)| s == token)
    }
}

// A quoted token followed by extra text is not a valid assignment. If
// we kept the suffix, the game would reject the newly saved value.
fn valid_value(line: &str, row: &ini_line::RowAssign<'_>) -> bool {
    let rest = line[row.value_end..].trim_start();
    if !rest.is_empty() && !rest.starts_with(['#', ';']) {
        return false;
    }
    let raw = row.raw_value;
    if let Some(q @ (b'"' | b'\'')) = raw.as_bytes().first() {
        return raw.len() >= 2 && raw.as_bytes().last() == Some(q) && !raw.contains([';', '#']);
    }
    true
}

pub fn rows(text: &str) -> Vec<Row> {
    let mut current = BTreeMap::new();
    for line in text.split(['\n', '\r']) {
        let Some(a) = ini_line::parse_row_assignment(line) else {
            continue;
        };
        let name = a.key.to_ascii_lowercase();
        // The game and the startup script both skip blanks. A malformed
        // assignment still needs a visible warning before it can be edited.
        let valid = valid_value(line, &a);
        let value = ini_line::unquote_trim(a.raw_value);
        if valid && value.is_empty() {
            continue;
        }
        let count = current.entry(name).or_insert((0usize, String::new()));
        count.0 += 1;
        count.1 = if valid { value } else { String::new() };
    }
    MENU.iter()
        .map(|def| {
            let active = current.get(def.key);
            let selected = match active {
                Some((_, value)) => def.choice(value),
                None => Some("default"),
            };
            Row {
                key: def.key,
                label: def.label,
                variable: def.variable,
                default_val: def.default_val,
                choices: def
                    .values
                    .iter()
                    .map(|p| p.0)
                    .filter(|s| *s != "default")
                    .collect(),
                selected,
                repeated: active.is_some_and(|(n, _)| *n > 1),
            }
        })
        .collect()
}

/// Visit each line once. The positions are measured in bytes of the
/// original file. They include the BOM and every CR in a CRLF pair.
fn lines(text: &str, mut visit: impl FnMut(usize, &str)) {
    let mut start = 0;
    while start < text.len() {
        let remaining = &text[start..];
        let len = remaining.find(['\r', '\n']).unwrap_or(remaining.len());
        visit(start, &remaining[..len]);
        start += len;
        if start < text.len() {
            start += if text[start..].starts_with("\r\n") {
                2
            } else {
                1
            };
        }
    }
}

pub fn update(text: &str, changes: &[Change]) -> Result<String> {
    ensure!(
        !changes.is_empty() && changes.len() <= MENU.len(),
        "Choose one or more F10 settings."
    );
    let mut edits = BTreeMap::new();
    for edit in changes {
        let Some(entry) = MENU.iter().find(|s| s.key == edit.key) else {
            bail!("Unknown F10 setting.")
        };
        ensure!(
            entry.accepts(&edit.value),
            "Choose a listed value for {}.",
            entry.label
        );
        ensure!(
            edits
                .insert(entry.key, (edit.value.as_str(), None))
                .is_none(),
            "A setting was selected twice."
        );
    }
    let mut picture = None;
    let mut inside = false;
    lines(text, |start, line| {
        let trimmed = line.trim_start_matches('\u{feff}').trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if inside {
                picture = Some(start);
            }
            inside = trimmed.eq_ignore_ascii_case("[picture]");
            if inside {
                picture = Some(text.len());
            }
            return;
        }
        if let Some(a) = ini_line::parse_row_assignment(line)
            && let Some((_, pos)) = edits.get_mut(a.key.to_ascii_lowercase().as_str())
        {
            *pos = Some((
                start + a.value_start,
                start + a.value_end,
                valid_value(line, &a),
            ));
        }
    });
    let eol = if text.contains("\r\n") {
        "\r\n"
    } else if !text.contains('\n') && text.contains('\r') {
        "\r"
    } else {
        "\n"
    };
    let mut extra = Vec::new();
    let mut replacements = Vec::new();
    for (key, (choice, position)) in edits {
        if let Some((a, b, valid)) = position {
            ensure!(
                valid,
                "Check the quotes or extra text on {key} before editing."
            );
            let raw = &text[a..b];
            let replacement = match raw.as_bytes().first() {
                Some(quote @ (b'"' | b'\'')) => {
                    let q = *quote as char;
                    format!("{q}{choice}{q}")
                }
                _ => choice.to_owned(),
            };
            replacements.push((a, b, replacement));
        } else if choice != "default" {
            extra.push(format!("{key} = {choice}"));
        }
    }
    if !extra.is_empty() {
        let pos = picture.unwrap_or(text.len());
        if picture.is_none() {
            extra.insert(0, "[picture]".to_owned());
        }
        let leading = !text[..pos].trim_start_matches('\u{feff}').is_empty()
            && !text[..pos].ends_with(['\n', '\r']);
        let trailing = pos < text.len() || text.ends_with(['\n', '\r']);
        replacements.push((
            pos,
            pos,
            format!(
                "{}{}{}",
                if leading { eol } else { "" },
                extra.join(eol),
                if trailing { eol } else { "" }
            ),
        ));
    }
    replacements.sort_by_key(|&(start, end, _)| (start, end));
    let mut next = String::with_capacity(text.len());
    let mut cursor = 0;
    for (start, end, value) in replacements {
        next.push_str(&text[cursor..start]);
        next.push_str(&value);
        cursor = end;
    }
    next.push_str(&text[cursor..]);
    ensure!(
        next.len() <= 512 * 1024,
        "The updated settings file would be too large."
    );
    let written = rows(&next);
    for edit in changes {
        ensure!(
            written
                .iter()
                .any(|item| item.key == edit.key && item.selected == Some(edit.value.as_str())),
            "Check the formatting in settings.ini. No changes were applied."
        );
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pick(key: &str, value: &str) -> Change {
        Change {
            key: key.into(),
            value: value.into(),
        }
    }

    #[test]
    fn only_picture_and_input_choices_exposed_by_the_layer() {
        assert_eq!(MENU.len(), 38);
        let mut keys = std::collections::BTreeSet::new();
        for def in MENU {
            assert!(keys.insert(def.key));
            assert_ne!(def.key, "frame_warp");
            #[cfg(windows)]
            {
                assert!(rig::KNOWN_PICTURE.contains(&def.key));
                let mapping = rig::ROW_VARS
                    .iter()
                    .find(|(key, _)| *key == def.key)
                    .map(|(_, name)| *name);
                assert_eq!(mapping, def.variable, "{}", def.key);
            }
            for &(token, _) in def.values {
                assert!(
                    token.is_ascii() && !token.contains(['\n', '\r', ';', '#', '=', '"', '\''])
                );
                let next = update("[picture]\r\n", &[pick(def.key, token)]).unwrap();
                let rows = rows(&next);
                assert_eq!(
                    rows.iter().find(|r| r.key == def.key).unwrap().selected,
                    Some(token)
                );
            }
        }
        #[cfg(windows)]
        for &(mapped, _) in rig::ROW_VARS {
            assert!(keys.contains(mapped));
        }
    }

    #[test]
    fn editing_the_last_copy_keeps_other_rows_layout_and_order() {
        let source = "\u{feff}FrAme_RATE = 30\r\n[picture]\r\nframe_rate  = '40'  ; à\r\n\r\n[mods]\ncustom = café\n";
        let cap = rows(source)
            .into_iter()
            .find(|r| r.key == "frame_rate")
            .unwrap();
        assert_eq!(cap.selected, Some("40"));
        assert!(cap.repeated);
        let next = update(
            source,
            &[pick("frame_rate", "default"), pick("mouse_speed", "150%")],
        )
        .unwrap();
        assert_eq!(
            next,
            source
                .replace("'40'", "'default'")
                .replace("[mods]", "mouse_speed = 150%\r\n[mods]")
        );
        #[cfg(windows)]
        assert!(rig::ini_shadows_in(&next).is_empty());
        assert_eq!(
            update("a=1", &[pick("ds_lightbar", "amber")]).unwrap(),
            "a=1\n[picture]\nds_lightbar = amber"
        );
        assert_eq!(
            update("\u{feff}", &[pick("reflex", "boost")]).unwrap(),
            "\u{feff}[picture]\nreflex = boost"
        );
        assert_eq!(
            update(
                "frame_rate=30",
                &[pick("frame_rate", "60"), pick("motion_blur", "off")]
            )
            .unwrap(),
            "frame_rate=60\n[picture]\nmotion_blur = off"
        );
        assert_eq!(
            update("a=1\n", &[pick("reflex", "default")]).unwrap(),
            "a=1\n"
        );
    }

    #[test]
    fn a_blank_row_never_clears_an_earlier_choice() {
        for blank in ["", "  ; left blank", "\"\" # note", "'  '", "\t"] {
            let read = |text: &str| {
                rows(text)
                    .into_iter()
                    .find(|r| r.key == "frame_rate")
                    .unwrap()
                    .selected
            };
            let only = format!("FRAME_RATE = {blank}");
            let both = format!("Frame_Rate = 40\r\n{only}");
            assert_eq!(read(&only), Some("default"));
            assert_eq!(read(&both), Some("40"));
            let changed = update(&both, &[pick("frame_rate", "60")]).unwrap();
            assert!(changed.starts_with("Frame_Rate = 40\r\n"));
            assert_eq!(read(&changed), Some("60"));
            let default = update(&changed, &[pick("frame_rate", "default")]).unwrap();
            assert_eq!(read(&default), Some("default"));
        }
    }

    #[test]
    fn invalid_values_are_visible_and_left_untouched_until_explicit_replacement() {
        let source = "upscaler_mode=0.5\nframe_rate = 666\nDS_HAPTICS=\"ON\"\n";
        let read = rows(source);
        let lookup = |key: &str| read.iter().find(|r| r.key == key).unwrap().selected;
        assert_eq!(lookup("frame_rate"), None);
        assert_eq!(lookup("ds_haptics"), Some("on"));
        assert_eq!(lookup("upscaler_mode"), Some("performance"));
        assert_eq!(
            update(source, &[pick("ds_haptics", "off")]).unwrap(),
            source.replace("ON", "off")
        );
        for edits in [
            vec![],
            vec![pick("frame_rate", "666")],
            vec![pick("frame_rate", "40\nother=1")],
            vec![pick("untested", "default")],
            vec![pick("frame_warp", "on")],
            vec![pick("frame_rate", "40"), pick("frame_rate", "60")],
            vec![pick("exit_game", "yes")],
        ] {
            assert!(update(source, &edits).is_err());
        }
        assert!(update("frame_rate='30 ; important", &[pick("frame_rate", "40")]).is_err());
        for line in [
            "frame_rate='30'x",
            "frame_rate=\"60\" '40'",
            "frame_rate='60",
            "frame_rate='60; note'",
        ] {
            assert_eq!(
                rows(line)
                    .into_iter()
                    .find(|r| r.key == "frame_rate")
                    .unwrap()
                    .selected,
                None
            );
            assert!(update(line, &[pick("frame_rate", "40")]).is_err());
            assert!(
                update(
                    &format!("{line}\nframe_rate=30"),
                    &[pick("frame_rate", "40")]
                )
                .is_ok()
            );
        }
        assert_eq!(
            update(
                "frame_rate=",
                &[pick("frame_rate", "60"), pick("motion_blur", "off")]
            )
            .unwrap(),
            "frame_rate=60\n[picture]\nmotion_blur = off"
        );
        assert!(
            update(
                "frame_rate=60\n;".repeat(40000).as_str(),
                &[pick("frame_rate", "40")]
            )
            .is_err()
        );
    }
}
