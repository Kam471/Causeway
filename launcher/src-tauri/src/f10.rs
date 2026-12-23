//! Review and edit the supported F10 picture and input choices while
//! the game is closed. The launcher owns all paths and option lists.
use crate::model::{Daily, State};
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

fn value(daily: &Daily, state: &State, key: &str) -> Option<String> {
    state
        .effective(daily, key)
        .filter(|s| s.on)
        .map(|v| v.val.trim().trim_matches(['\'', '"']).trim().to_owned())
}

fn enabled(daily: &Daily, state: &State) -> bool {
    daily.layer >= 56
        && !value(daily, state, "LARP_F10_ORDER")
            .is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off"))
}

pub fn launcher_wins(daily: &Daily, state: &State) -> bool {
    enabled(daily, state) && value(daily, state, "LARP_LAUNCHER_WINS").as_deref() == Some("1")
}

pub fn supported(daily: &Daily, state: &State) -> bool {
    if !enabled(daily, state) || launcher_wins(daily, state) {
        return false;
    }
    // Don't offer an editor for the local folder when a script targets
    // a different folder. The catalog never receives a caller-supplied path.
    if let Some(data) = state.effective(daily, "LARP_DATA_DIR")
        && (!data.on
            || !data
                .val
                .trim()
                .eq_ignore_ascii_case("Join-Path $here 'data'"))
    {
        return false;
    }
    template_at(&daily.lines, reader()).is_some() || legacy(&daily.lines).is_some()
}

// Two earlier Causeway templates share the row table but differ in
// how they pick a file and release overrides. Match the entire block.
// Leave user-written readers alone. Only change the transient run copy.
const HEADER: &str = r###"if ($env:LARP_LAUNCHER_WINS -ne '1') {
  $rowVars = @{ resolution='LARP_RESOLUTION'; frame_rate='LARP_FRAME_RATE'; upscaler='LARP_UPSCALER'; upscaler_mode='LARP_UPSCALER_SCALE';
    upscaler_sharpening='LARP_SHARPENING'; frame_generation='LARP_FRAME_GENERATION'; frame_generator='LARP_FRAME_GENERATOR'; fullscreen='LARP_FULLSCREEN';
    mfg_unlocker='LARP_MFG_UNLOCKER_SETTING'; keyboard_prompts='LARP_KEY_PROMPTS'; ds_haptics='LARP_DS_HAPTICS'; haptics_gain='LARP_HAPTICS_GAIN_DB';
    ds_trigger_rumble='LARP_DS_TRIGGER_RUMBLE'; pad_rumble='LARP_RUMBLE'; vehicle_camera='LARP_VEHICLE_AUTO_CENTER'; ray_tracing='LARP_RAY_TRACING';
    graphics='LARP_GRAPHICS'; reflex='LARP_REFLEX'; texture_detail='LARP_TEXTURE_DETAIL'; first_person='LARP_FIRST_PERSON';
    first_person_fov='LARP_FIRST_PERSON_FOV'; ultrawide_hud='LARP_ULTRAWIDE_HUD'; exit_game='LARP_EXIT_GAME'; pad_hides_cursor='LARP_PAD_HIDES_CURSOR' }
  $dataDir = if ($env:LARP_DATA_DIR) { $env:LARP_DATA_DIR } else { Join-Path $env:LOCALAPPDATA 'larp\data' }"###;
const EARLY: &str = r###"  $ini = Get-ChildItem -LiteralPath $dataDir -Filter settings.ini -Recurse -Depth 1 -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($ini) {
    foreach ($line in Get-Content -LiteralPath $ini.FullName) {
      if ($line -match '^\s*([a-z0-9_]+)\s*=\s*(.+?)\s*$' -and $rowVars.ContainsKey($Matches[1]) -and $Matches[2] -ne 'default') {
        $v = $rowVars[$Matches[1]]
        if (Test-Path "env:$v") { Remove-Item "env:$v"; Write-Host "in-game choice $($Matches[1]) = $($Matches[2]) wins over $v" }
      }
    }
  }
}"###;
const RECENT: &str = r###"  $ini = Get-ChildItem -LiteralPath $dataDir -Filter settings.ini -Recurse -Depth 1 -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if ($ini) {
    foreach ($line in Get-Content -LiteralPath $ini.FullName -Encoding UTF8) {
      if ($line -match '^\s*([a-z0-9_]+)\s*=\s*(.+?)\s*$') {
        $row = $Matches[1]; $raw = $Matches[2]
        # mirror the launcher's parser: strip a trailing comment, surrounding quotes and spaces before comparing to default
        $val = ($raw -replace '\s*[;#].*$', '').Trim().Trim('"', "'").Trim()
        if ($rowVars.ContainsKey($row) -and $val -ne '' -and $val -ne 'default') {
          $v = $rowVars[$row]
          if (Test-Path "env:$v") { Remove-Item "env:$v"; Write-Host "in-game choice $row = $raw wins over $v" }
        }
      }
    }
  }
}"###;
const PACKAGED: &str = include_str!("../../../package/play/bin/launch.ps1");

fn reader() -> &'static str {
    PACKAGED
        .split_once("# causeway: f10-begin")
        .expect("F10 reader starts")
        .1
        .split_once("# causeway: f10-end")
        .expect("F10 reader ends")
        .0
        .trim()
}

fn template_at(lines: &[String], block: &str) -> Option<usize> {
    let expected: Vec<_> = block.lines().collect();
    lines
        .windows(expected.len())
        .position(|w| w.iter().zip(&expected).all(|(l, r)| l.trim() == r.trim()))
}

fn legacy(lines: &[String]) -> Option<(usize, usize)> {
    let start = template_at(lines, HEADER)?;
    let tail = start + HEADER.lines().count();
    for old in [EARLY, RECENT] {
        if template_at(&lines[tail..], old) == Some(0) {
            return Some((start, tail + old.lines().count()));
        }
    }
    None
}

pub fn upgrade_run(lines: &mut Vec<String>, daily: &Daily, state: &State) {
    if supported(daily, state)
        && let Some((from, to)) = legacy(lines)
    {
        lines.splice(from..to, reader().lines().map(str::to_owned));
    }
}

/// Prepare cuts off before the normal Play reader. Run the same trusted
/// selection here, without copying a single line from the startup tail.
pub fn prepare_choices(daily: &Daily, state: &State) -> Vec<String> {
    let mut lines = crate::model::rewrite(daily, state).0;
    if !supported(daily, state) {
        return lines;
    }
    let Some(cut) = lines
        .iter()
        .position(|l| l.trim_start().starts_with(crate::precompile::MARKER))
    else {
        return lines;
    };
    if legacy(&lines[..cut]).is_some() {
        upgrade_run(&mut lines, daily, state);
    } else if template_at(&lines[..cut], reader()).is_none() {
        lines.splice(cut..cut, reader().lines().map(str::to_owned));
    }
    lines
}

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
    variable: Option<&'static str>,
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
fn valid_value(line: &str, row: &rig::RowAssign<'_>) -> bool {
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
        let Some(a) = rig::parse_row_assignment(line) else {
            continue;
        };
        let name = a.key.to_ascii_lowercase();
        // The game and the startup script both skip blanks. A malformed
        // assignment still needs a visible warning before it can be edited.
        let valid = valid_value(line, &a);
        let value = rig::unquote_trim(a.raw_value);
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
        if let Some(a) = rig::parse_row_assignment(line)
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
        assert_eq!(MENU.len(), 37);
        let mut keys = std::collections::BTreeSet::new();
        for def in MENU {
            assert!(keys.insert(def.key));
            assert!(rig::KNOWN_PICTURE.contains(&def.key));
            assert_ne!(def.key, "frame_warp");
            let mapping = rig::ROW_VARS
                .iter()
                .find(|(key, _)| *key == def.key)
                .map(|(_, name)| *name);
            assert_eq!(mapping, def.variable, "{}", def.key);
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
        for &(mapped, _) in rig::ROW_VARS {
            assert!(keys.contains(mapped));
        }
    }

    // Checkout uses CRLF for the package and LF for Rust. Run copies
    // and preparation scripts below are assembled from logical lines.
    fn reader_lines() -> String {
        reader().lines().collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn packaged_and_recognised_earlier_readers_share_order_without_editing_the_daily_script() {
        let state = State::default();
        let mut shipped = Daily::parse(PACKAGED);
        shipped.layer = 56;
        assert!(supported(&shipped, &state));
        for old in [EARLY, RECENT] {
            let script =
                format!("head\n$env:LARP_DATA_DIR = Join-Path $here 'data'\n{HEADER}\n{old}\ntail");
            let mut daily = Daily::parse(&script);
            daily.layer = 56;
            assert!(supported(&daily, &state));
            let mut copy = daily.lines.clone();
            upgrade_run(&mut copy, &daily, &state);
            assert_eq!(
                copy.join("\n"),
                script.replace(&format!("{HEADER}\n{old}"), &reader_lines())
            );
            assert_eq!(daily.lines.join("\n"), script);
            assert!(copy.iter().any(|s| s.contains("LastWriteTimeUtc")));
            daily.layer = 55;
            assert!(!supported(&daily, &state));
            let mut other = Daily::parse(&script.replace("Get-Content", "Read-UserData"));
            other.layer = 56;
            assert!(!supported(&other, &state));
            let mut foreign =
                Daily::parse(&script.replace("Join-Path $here 'data'", "\"different-folder\""));
            foreign.layer = 56;
            assert!(!supported(&foreign, &state));
        }
        assert!(RECENT.contains("-Encoding UTF8"));
        assert!(EARLY.contains("$Matches[2] -ne 'default'"));
    }

    #[test]
    fn shader_preparation_keeps_the_same_choices_without_running_the_startup_tail() {
        let marker = crate::precompile::MARKER;
        let state = State::default();
        let legacy = format!("{HEADER}\n{RECENT}");
        for block in [legacy.as_str(), reader()] {
            for early in [true, false] {
                let body = if early {
                    format!("{block}\n{marker}")
                } else {
                    format!("{marker}\n{block}")
                };
                let mut daily = Daily::parse(&format!(
                    "$env:LARP_FRAME_RATE = \"30\"\n& multiplayer.ps1\n{body}\nWrite-Host tail-only"
                ));
                daily.layer = 56;
                let get = |daily: &Daily| {
                    let lines = prepare_choices(daily, &state);
                    crate::precompile::script_lines(&lines, &[], "larp.exe")
                        .unwrap()
                        .join("\n")
                };
                let prepared = get(&daily);
                assert_eq!(prepared.matches(&reader_lines()).count(), 1);
                assert!(prepared.contains("$env:LARP_FRAME_RATE"));
                assert!(!prepared.contains("multiplayer.ps1"));
                assert!(!prepared.contains("tail-only"));
                assert_eq!(prepared.matches("Start-Process").count(), 1);
                assert!(prepared.contains("'precompile'"));
                if !early {
                    daily.layer = 55;
                    assert!(!get(&daily).contains("LastWriteTimeUtc"));
                }
            }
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
