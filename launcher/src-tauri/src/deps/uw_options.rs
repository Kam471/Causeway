//! Only the presentation controls for a verified VI-Ultrawide installation.
//! Resolution, the provider and all other INI options stay with their owner.
//! The webview sees parsed numbers and a revision, never the original file.
use super::{deploy::plain, edit_guard, manifest, ultrawide, Dep, Paths, Status};
use crate::{local_edit, saveshare::sha256_hex};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Read, path::PathBuf, sync::Mutex};

const FILE: &str = "uw-options.ini";
const LIMIT: u64 = 64 * 1024;
type Fields = BTreeMap<String, String>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    revision: String,
    fields: Fields,
    can_undo: bool,
    resolution: Resolution,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub enum Change {
    Apply { revision: String, edits: Fields },
    Undo { revision: String },
}

// One exact undo until the launcher closes. Never restore a file over a
// different installation, external edit or update to the add-on.
struct Previous {
    path: PathBuf,
    revision: String,
    before: String,
}

static PREVIOUS: Mutex<Option<Previous>> = Mutex::new(None);

fn pin() -> Result<Dep> {
    manifest()
        .into_iter()
        .find(|d| d.id == ultrawide::ID)
        .context("Missing VI-Ultrawide version.")
}

fn current(paths: &Paths, dep: &Dep) -> Result<String> {
    let path = paths.bin.join(FILE);
    let meta = plain(&paths.play, &path)?
        .context("Run the game once with VI-Ultrawide enabled to create uw-options.ini.")?;
    if !meta.is_file() || meta.len() > LIMIT {
        bail!("Expected a small uw-options.ini file in the layer folder.");
    }
    if !matches!(
        ultrawide::status(&paths.bin, dep),
        Status::Installed | Status::Disabled
    ) {
        bail!("VI-Ultrawide changed or a different DXGI file is present. Refresh Add-ons.");
    }
    let mut s = String::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut s)
        .context("Could not read uw-options.ini as UTF-8.")?;
    if s.len() > LIMIT as usize || s.contains('\0') {
        bail!("Unrecognized uw-options.ini file. No changes made.");
    }
    Ok(s)
}

fn allowed(key: &str, value: &str) -> bool {
    let limits = match key {
        "safezone_min_x" | "safezone_min_y" => 0.1..=0.93,
        "fov_scale" => 0.5..=2.0,
        "hud_scale" => 0.8..=2.0,
        "loading_art" => return matches!(value, "" | "fit" | "fill"),
        _ => return false,
    };
    value.is_empty()
        || (value.len() <= 24
            && value.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && value.parse::<f64>().is_ok_and(|n| limits.contains(&n)))
}

/// A read-only hint about VI-Ultrawide's resolution choice. The game can
/// override this at launch. Keep the original fields out of the edit API.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
enum Resolution {
    Automatic,
    Manual { width: u32, height: u32 },
    Layer,
    Unknown,
}

fn display_plan(text: &str) -> Resolution {
    let mut x = None;
    let mut y = None;
    let mut auto = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.split("//").next().unwrap_or_default();
        let line = line.split(['#', ';']).next().unwrap_or_default();
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let slot = if name.eq_ignore_ascii_case("res_x") {
            &mut x
        } else if name.eq_ignore_ascii_case("res_y") {
            &mut y
        } else if name.eq_ignore_ascii_case("auto_res") {
            &mut auto
        } else {
            continue;
        };
        let value = value.trim();
        if !value.is_empty() && slot.replace(value).is_some() {
            return Resolution::Unknown;
        }
    }
    if x.is_some() || y.is_some() {
        return match (
            x.and_then(|v| v.parse().ok()),
            y.and_then(|v| v.parse().ok()),
        ) {
            (Some(width @ 640..=7680), Some(height @ 360..=4320)) => {
                Resolution::Manual { width, height }
            }
            _ => Resolution::Unknown,
        };
    }
    match auto.map(str::to_ascii_lowercase).as_deref() {
        Some("on" | "true" | "yes" | "1") => Resolution::Automatic,
        Some("off" | "false" | "no" | "0") => Resolution::Layer,
        _ => Resolution::Unknown,
    }
}

fn parse(text: &str) -> Result<Fields> {
    rewrite(text, Fields::new()).map(|(_, old)| old)
}

/// Apply only the requested keys. Preserve indentation, capitalization,
/// line endings (even mixed ones), comments, unknown fields and a BOM.
fn rewrite(text: &str, mut edits: Fields) -> Result<(String, Fields)> {
    if edits.iter().any(|(k, v)| !allowed(k, v)) {
        bail!("Choose a supported ultrawide value.");
    }
    let mut original = Fields::new();
    let mut out = String::with_capacity(text.len());
    let content = text.trim_start_matches('\u{feff}');
    out.push_str(&text[..text.len() - content.len()]);
    for line in content.split_inclusive('\n') {
        let pair = line
            .split("//")
            .next()
            .unwrap_or("")
            .split([';', '#'])
            .next()
            .unwrap_or("");
        let Some((k, raw)) = pair.split_once('=') else {
            out.push_str(line);
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        if !allowed(&key, "") {
            out.push_str(line);
            continue;
        }
        let value = raw.trim().to_ascii_lowercase();
        if !allowed(&key, &value) {
            bail!("Check the value of {key} in uw-options.ini before editing.");
        }
        if original.insert(key.clone(), value).is_some() {
            bail!("Two entries for {key} found in uw-options.ini. Keep one and try again.");
        }
        let Some(next) = edits.remove(&key) else {
            out.push_str(line);
            continue;
        };
        let left = k.len() + 1 + raw.len() - raw.trim_start_matches([' ', '\t']).len();
        let end = left + raw.trim().len();
        if line.get(left..end) != Some(raw.trim()) {
            bail!("Unexpected whitespace in uw-options.ini.")
        }
        out.push_str(&line[..left]);
        out.push_str(&next);
        if !next.is_empty() && line[end..].starts_with([';', '#', '/']) {
            out.push(' ');
        }
        out.push_str(&line[end..]);
    }
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    for (key, value) in edits {
        if value.is_empty() {
            continue;
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(eol);
        }
        out.push_str(&format!("{key} = {value}{eol}"));
    }
    if out.len() > LIMIT as usize {
        bail!("uw-options.ini would be too large.");
    }
    Ok((out, original))
}

fn view(paths: &Paths, text: &str, previous: Option<&Previous>) -> Result<View> {
    let fields = parse(text)?;
    let revision = sha256_hex(text.as_bytes());
    let can_undo =
        previous.is_some_and(|p| p.path == paths.bin.join(FILE) && p.revision == revision);
    Ok(View {
        revision,
        fields,
        can_undo,
        resolution: display_plan(text),
    })
}

pub fn read(paths: &Paths) -> Result<View> {
    let previous = PREVIOUS.lock().unwrap_or_else(|e| e.into_inner());
    view(paths, &current(paths, &pin()?)?, previous.as_ref())
}

pub fn edit(paths: &Paths, change: Change) -> Result<View> {
    let _guard = edit_guard()?;
    let mut previous = PREVIOUS.lock().unwrap_or_else(|e| e.into_inner());
    save(paths, &pin()?, change, &mut previous)
}

fn save(paths: &Paths, dep: &Dep, change: Change, previous: &mut Option<Previous>) -> Result<View> {
    let path = paths.bin.join(FILE);
    let before = current(paths, dep)?;
    let revision = match &change {
        Change::Apply { revision, .. } | Change::Undo { revision } => revision,
    };
    if *revision != sha256_hex(before.as_bytes()) {
        bail!("uw-options.ini changed on disk. Reload before saving.");
    }
    let undo = matches!(&change, Change::Undo { .. });
    let next = match change {
        Change::Apply { edits, .. } => rewrite(&before, edits)?.0,
        Change::Undo { revision } => previous
            .as_ref()
            .filter(|p| p.path == path && p.revision == revision)
            .context("Your last change is no longer available.")?
            .before
            .clone(),
    };
    if next == before {
        return view(paths, &before, previous.as_ref());
    }
    let keep = (!undo).then(|| Previous {
        path: path.clone(),
        revision: sha256_hex(next.as_bytes()),
        before: before.clone(),
    });
    let result = view(paths, &next, keep.as_ref())?;
    local_edit::publish(&path, &next, || {
        if current(paths, dep)? != before {
            bail!("uw-options.ini changed. Reload before saving.");
        }
        Ok(())
    })?;
    *previous = keep;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saveshare::temp_dir;

    fn field(k: &str, v: &str) -> Fields {
        [(k.to_owned(), v.to_owned())].into_iter().collect()
    }

    #[test]
    fn output_plan_is_read_only_and_never_guesses_on_partial_dimensions() {
        assert_eq!(
            display_plan("\u{feff}Auto_Res = TRUE // use monitor\nres_y=\n"),
            Resolution::Automatic
        );
        assert_eq!(
            display_plan("auto_res=0\nres_x = ; unset\nres_y= # same"),
            Resolution::Layer
        );
        assert_eq!(
            display_plan("AUTO_RES=yes\r\nRes_X=3440\r\nres_Y = 1440 ; display"),
            Resolution::Manual {
                width: 3440,
                height: 1440
            }
        );
        for text in [
            "",
            "auto_res=off\nauto_res=on",
            "res_x=1920\n",
            "res_x=20000\nres_y=1080",
            "res_x=5120\nres_y=bad",
        ] {
            assert_eq!(display_plan(text), Resolution::Unknown);
        }
        for k in ["auto_res", "res_x", "res_y"] {
            assert!(rewrite("auto_res=1\n", field(k, "1")).is_err());
        }
    }

    #[test]
    fn presentation_edits_leave_resolution_comments_and_line_endings_alone() {
        let text = "\u{feff}auto_res = false\r\n// hud_scale = 1.5\n  SafeZone_Min_X  = 0.5   // 32:9\r\nfov_scale =  ; note\r\nother = 🍋";
        let mut edits = field("safezone_min_x", "0.73");
        edits.insert("safezone_min_y".into(), "0.85".into());
        edits.insert("fov_scale".into(), "1.3".into());
        let (out, old) = rewrite(text, edits).unwrap();
        assert_eq!(old["safezone_min_x"], "0.5");
        assert_eq!(old["fov_scale"], "");
        assert_eq!(
            out,
            "\u{feff}auto_res = false\r\n// hud_scale = 1.5\n  SafeZone_Min_X  = 0.73   // 32:9\r\nfov_scale =  1.3 ; note\r\nother = 🍋\r\nsafezone_min_y = 0.85\r\n"
        );
        assert_eq!(parse(&out).unwrap()["safezone_min_y"], "0.85");
        assert_eq!(
            rewrite("fov_scale = 1.4# ok\n", field("fov_scale", ""))
                .unwrap()
                .0,
            "fov_scale = # ok\n"
        );
        assert_eq!(rewrite("x=1", field("hud_scale", "")).unwrap().0, "x=1");
    }

    #[test]
    fn ranges_are_independent_and_other_settings_are_out_of_scope() {
        for (k, v) in [
            ("safezone_min_x", "0.1"),
            ("safezone_min_y", "0.93"),
            ("safezone_min_y", "0.5725"),
            ("fov_scale", "0.5"),
            ("hud_scale", "2"),
            ("loading_art", "fill"),
            ("loading_art", ""),
        ] {
            assert!(allowed(k, v));
        }
        for (k, v) in [
            ("safezone_min_y", ".94"),
            ("hud_scale", ".7"),
            ("fov_scale", "NaN"),
            ("loading_art", "fit\nx=1"),
            ("auto_res", ""),
            ("ignore_gamever", "true"),
            ("res_x", "640"),
            ("fov_scale", "2.1"),
            ("hud_scale", "1//2"),
        ] {
            assert!(rewrite("x=1\n", field(k, v)).is_err());
        }
        assert!(parse("HUD_Scale=1.2\nhud_scale=1.5").is_err());
        assert!(parse("hud_scale=4").is_err());
        assert!(serde_json::from_str::<Change>(
            r#"{"op":"undo","revision":"x","path":"anything"}"#
        )
        .is_err());
    }

    #[test]
    #[ignore = "requires a local folder with the pinned VI-Ultrawide release and a sample INI"]
    fn offline_settings_roundtrip_in_an_isolated_copy() {
        let src = PathBuf::from(std::env::var_os("CAUSEWAY_TEST_UW_BIN").unwrap());
        let root = temp_dir("uw-real");
        let paths = Paths::at(root.clone());
        fs::create_dir_all(&paths.bin).unwrap();
        for name in [FILE, "dxgi.dll"] {
            fs::copy(src.join(name), paths.bin.join(name)).unwrap();
        }
        let dep = pin().unwrap();
        let before = current(&paths, &dep).unwrap();
        let old = read(&paths).unwrap();
        let y = if old
            .fields
            .get("safezone_min_y")
            .is_some_and(|s| s == "0.81")
        {
            "0.83"
        } else {
            "0.81"
        };
        let mut slot = None;
        let test = save(
            &paths,
            &dep,
            Change::Apply {
                revision: old.revision,
                edits: field("safezone_min_y", y),
            },
            &mut slot,
        )
        .unwrap();
        assert_eq!(test.fields["safezone_min_y"], y);
        for (key, v) in old.fields {
            if key != "safezone_min_y" {
                assert_eq!(test.fields[&key], v);
            }
        }
        save(
            &paths,
            &dep,
            Change::Undo {
                revision: test.revision,
            },
            &mut slot,
        )
        .unwrap();
        assert_eq!(current(&paths, &dep).unwrap(), before);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restore_exact_bytes_if_the_ini_and_add_on_still_match() {
        let root = temp_dir("uw-edit");
        let paths = Paths::at(root.clone());
        fs::create_dir_all(&paths.bin).unwrap();
        let path = paths.bin.join(FILE);
        let dll = paths.bin.join("dxgi.dll");
        let text = "// old\r\nauto_res=false\r\nsafezone_min_x=0.50";
        let mut dep = pin().unwrap();
        dep.size = 4;
        dep.sha256 = sha256_hex(b"test");
        fs::write(&dll, b"test").unwrap();
        assert!(current(&paths, &dep).is_err());
        fs::write(&path, text).unwrap();
        let apply = || Change::Apply {
            revision: sha256_hex(text.as_bytes()),
            edits: field("safezone_min_y", "0.62"),
        };
        let mut slot = None;
        let saved = save(&paths, &dep, apply(), &mut slot).unwrap();
        let now = fs::read(&path).unwrap();
        assert!(saved.can_undo);
        assert_eq!(saved.fields["safezone_min_y"], "0.62");
        assert!(save(&paths, &dep, apply(), &mut slot).is_err());
        let undo = || Change::Undo {
            revision: saved.revision.clone(),
        };
        fs::write(&path, "auto_res=true").unwrap();
        assert!(save(&paths, &dep, undo(), &mut slot).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "auto_res=true");
        fs::write(&path, &now).unwrap();
        fs::write(&dll, b"user").unwrap();
        assert!(save(&paths, &dep, undo(), &mut slot).is_err());
        assert_eq!(fs::read(&path).unwrap(), now);
        fs::write(&dll, b"test").unwrap();
        assert!(!save(&paths, &dep, undo(), &mut slot).unwrap().can_undo);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        assert_eq!(fs::read_dir(&paths.bin).unwrap().count(), 2);
        fs::write(&path, vec![b' '; LIMIT as usize + 1]).unwrap();
        assert!(current(&paths, &dep).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
