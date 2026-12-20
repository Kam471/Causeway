//! A profile may pair a frame cap in options.ini with switches in launcher.json.
//! The caller holds App.io. Only an explicit save remembers a cap. Older
//! profiles never acquire a cap just from being read or used.
use crate::{
    model::{self, State},
    rig::Paths,
};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::{fs, io::ErrorKind, path::Path};

pub mod portable;

#[derive(Debug, Deserialize)]
pub struct CapChange {
    pub expected: String,
    pub fps: u32,
}

fn read_options(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context("Could not read options.ini. The frame cap was left alone."),
    }
}

fn reviewed_cap(old: Option<&str>, expected: &str) -> Result<u32> {
    let content = old.unwrap_or_default();
    let fps = model::frame_rate(content);
    if fps != expected {
        bail!("Settings changed on disk. Review the current frame cap and try again.");
    }
    match fps.as_str() {
        "30" => Ok(30),
        "40" => Ok(40),
        "60" => Ok(60),
        _ => bail!("Keep the custom frame cap by using a profile without a frame cap."),
    }
}

/// The ordinary frame cap picker uses the same writer as profile changes.
pub fn set_cap(paths: &Paths, fps: u32, expected: Option<&str>) -> Result<()> {
    let old = read_options(&paths.options)?;
    let text = old.as_deref().unwrap_or_default();
    if expected.is_some_and(|value| value != model::frame_rate(text)) {
        bail!("Settings changed on disk. Review the current frame cap and try again.");
    }
    let next = model::with_frame_rate(text, fps).map_err(anyhow::Error::msg)?;
    replace(&paths.options, old.as_deref(), Some(&next))
}

/// Stage the exact bytes next to the file. Do not undo another writer's
/// changes if an editor or the exiting game saved in the meantime.
fn replace(path: &Path, expected: Option<&str>, next: Option<&str>) -> Result<()> {
    let verify = || -> Result<()> {
        if read_options(path)?.as_deref() != expected {
            bail!("Settings changed on disk. Check options.ini before trying again.");
        }
        Ok(())
    };
    let Some(text) = next else {
        verify()?;
        return Ok(fs::remove_file(path)?);
    };
    crate::local_edit::publish(path, text, verify)
}

pub fn save_pair(paths: &Paths, state: &State, change: Option<CapChange>) -> Result<()> {
    let Some(change) = change else {
        return paths.save_state(state);
    };
    let old = read_options(&paths.options)?;
    let before = reviewed_cap(old.as_deref(), &change.expected)?;
    if before == change.fps {
        return paths.save_state(state);
    }
    let next = model::with_frame_rate(old.as_deref().unwrap_or_default(), change.fps)
        .map_err(anyhow::Error::msg)?;
    replace(&paths.options, old.as_deref(), Some(&next))?;
    if let Err(e) = paths.save_state(state) {
        if let Err(rollback) = replace(&paths.options, Some(&next), old.as_deref()) {
            bail!(
                "Saving the switches failed. Check the frame cap in options.ini because it could not be restored. {rollback:#}. {e:#}"
            );
        }
        return Err(
            e.context("The switches could not be saved. The previous frame cap was restored.")
        );
    }
    Ok(())
}

pub fn save(
    paths: &Paths,
    raw: &str,
    expected: &str,
    revision: Option<&str>,
    cap: Option<&str>,
) -> Result<()> {
    let name = model::profile_name(raw).context("Give the profile a name.")?;
    let daily = paths.read_daily()?;
    let mut state = paths.load_state_for_edit(&daily)?;
    state
        .check_review(&daily, expected)
        .map_err(anyhow::Error::msg)?;
    let old = state.profiles.iter().find(|(n, _)| model::ieq(n, &name));
    match (old, revision) {
        (None, None) => {}
        (Some(_), None) => bail!("That profile already exists. Use Update to replace its choices."),
        (Some((n, p)), Some(key)) if *n == name && p.revision() == key => {}
        _ => bail!("Settings changed on disk. Review the profile again."),
    }
    let frame_rate = match cap {
        Some(fps) => Some(reviewed_cap(read_options(&paths.options)?.as_deref(), fps)?),
        None => None,
    };
    state
        .save_profile(&name)
        .context("Give the profile a name.")?;
    state
        .profiles
        .get_mut(&name)
        .context("Missing profile")?
        .frame_rate = frame_rate;
    paths.save_state(&state)
}

fn checked(
    paths: &Paths,
    name: &str,
    expected: &str,
    revision: &str,
) -> Result<(model::Daily, State)> {
    let daily = paths.read_daily()?;
    let state = paths.load_state_for_edit(&daily)?;
    state
        .check_review(&daily, expected)
        .map_err(anyhow::Error::msg)?;
    state
        .profiles
        .get(name)
        .filter(|p| p.revision() == revision)
        .context("Settings changed on disk. Review the profile again.")?;
    Ok((daily, state))
}

/// A distinct action is required. A missing name must never mean delete.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edit {
    Rename(String),
    Duplicate(String),
    Delete,
}

/// Change only the saved copy. An incompatible profile can still be managed
/// and a duplicate keeps its exact cap, including the absence of a cap.
pub fn manage(
    paths: &Paths,
    name: &str,
    expected: &str,
    revision: &str,
    action: Edit,
) -> Result<()> {
    let (_, mut state) = checked(paths, name, expected, revision)?;
    match action {
        Edit::Delete => {
            state.profiles.remove(name);
        }
        Edit::Rename(raw) => {
            let old = state.profiles.remove(name).context("Missing profile")?;
            let new_name = available_name(&state, &raw)?;
            state.profiles.insert(new_name, old);
        }
        Edit::Duplicate(raw) => {
            let new_name = available_name(&state, &raw)?;
            state
                .profiles
                .insert(new_name, state.profiles[name].clone());
        }
    }
    paths.save_state(&state)
}

fn available_name(state: &State, raw: &str) -> Result<String> {
    let normalized = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() > 32 {
        bail!("Keep the name to 32 characters or fewer.");
    }
    let name = model::profile_name(&normalized).context("Give the profile a name.")?;
    if state.profiles.keys().any(|n| model::ieq(n, &name)) {
        bail!("A profile already has this name. Choose a different name.");
    }
    Ok(name)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    name: String,
    before: Option<model::Value>,
    after: Option<model::Value>,
    pinned: bool,
    pin_only: bool,
    inactive: bool,
}

#[derive(serde::Serialize)]
pub struct Preview {
    changes: Vec<Change>,
    skipped: usize,
}

// No network details, paths or arbitrary text from another saved profile cross
// the bridge. Unknown custom switches can still be counted and changed.
fn display(name: &str, option: Option<model::Value>) -> Option<model::Value> {
    let key = name.strip_prefix("LARP_")?;
    if !key
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    {
        return None;
    }
    if key.split('_').any(|s| {
        matches!(
            s,
            "COOP"
                | "PATH"
                | "DIR"
                | "DLL"
                | "USER"
                | "NAME"
                | "HOST"
                | "ADDR"
                | "SERVER"
                | "SESSION"
                | "TOKEN"
                | "SECRET"
                | "IP"
                | "PASSWORD"
                | "ROOM"
        )
    }) {
        return None;
    }
    option.filter(|o| {
        let v = o
            .val
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or(&o.val);
        let mode = model::is_optional_switch(name)
            || matches!(
                key,
                "ALIAS_OWN"
                    | "CONTROLS"
                    | "COPY_SLABS"
                    | "DS_TOUCHPAD"
                    | "DS_TRIGGER_RUMBLE"
                    | "FIRST_PERSON_KEY"
                    | "FRAME_GENERATOR"
                    | "FULLSCREEN"
                    | "LOG"
                    | "MAP_MOUSE"
                    | "PROMPTS"
                    | "RAY_TRACING"
                    | "RECORD_SIDE_PARTS"
                    | "RR_SPEC_ALBEDO"
                    | "RT_PRESET"
                    | "RUMBLE"
                    | "UPSCALER"
                    | "WARM"
            );
        v.len() <= 32
            && (mode || v.parse::<f64>().is_ok_and(f64::is_finite))
            && v.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"+-._".contains(&c))
            && v.bytes().filter(|&c| c == b'.').count() <= 1
    })
}

pub fn preview(
    paths: &Paths,
    name: &str,
    expected: &str,
    revision: &str,
    expected_cap: &str,
) -> Result<Preview> {
    use std::collections::BTreeSet;
    let (daily, state) = checked(paths, name, expected, revision)?;
    if state.profiles[name].frame_rate.is_some() {
        reviewed_cap(read_options(&paths.options)?.as_deref(), expected_cap)?;
    }
    let (next, skipped) = state.profile_choices(&daily, name)
        .context("This profile has invalid values or no supported switches. Your current settings are unchanged.")?;
    let changes = state
        .overrides
        .keys()
        .chain(next.overrides.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|&k| state.overrides.get(k) != next.overrides.get(k))
        .map(|k| {
            let before = state.effective(&daily, k);
            let after = next.effective(&daily, k);
            Change {
                name: k.clone(),
                pin_only: before == after,
                pinned: next.overrides.contains_key(k),
                inactive: !daily.contains(k)
                    && model::optional_switches()
                        .find(|s| s.name == k)
                        .is_some_and(|s| !s.visible(daily.layer, false)),
                before: display(k, before),
                after: display(k, after),
            }
        })
        .collect();
    Ok(Preview { changes, skipped })
}

pub fn apply(
    paths: &Paths,
    name: &str,
    expected: &str,
    revision: &str,
    expected_cap: &str,
) -> Result<()> {
    let (daily, mut state) = checked(paths, name, expected, revision)?;
    let change = state.profiles[name].frame_rate.map(|fps| CapChange {
        expected: expected_cap.to_owned(),
        fps,
    });
    state
        .apply_profile(&daily, name)
        .context("This profile has invalid values or no supported switches. Your current settings are unchanged.")?;
    save_pair(paths, &state, change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fixture() -> Paths {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("causeway-profile-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let p = Paths::at(dir);
        fs::create_dir_all(&p.bin).unwrap();
        fs::write(&p.src, "$env:LARP_TEST = \"1\"\r\n").unwrap();
        fs::write(&p.options, "frame_rate = 30\r\nother = 6\r\n").unwrap();
        p.save_state(&State::default()).unwrap();
        p
    }

    fn key(p: &Paths) -> String {
        let d = p.read_daily().unwrap();
        p.load_state(&d).review_key(&d)
    }

    fn revision(p: &Paths, name: &str) -> String {
        p.load_state(&p.read_daily().unwrap()).profiles[name].revision()
    }

    #[test]
    fn preview_matches_apply_and_never_writes_or_exposes_private_values() {
        let p = fixture();
        fs::write(
            &p.src,
            concat!(
                "$env:LARP_TEST = \"1\"\r\n",
                "$env:LARP_UPSCALER = \"dlss_rr\"\r\n",
                "$env:LARP_COOP_NAME = \"oldPlayer\"\r\n",
                "$env:LARP_DATA_DIR = \"oldDirectory\"\r\n",
                "$env:LARP_PRIVATE = \"customText\"\r\n",
            ),
        )
        .unwrap();
        let daily = p.read_daily().unwrap();
        let mut state = p.load_state(&daily);
        for (name, v) in [
            ("LARP_UPSCALER", "dlss"),
            ("LARP_COOP_NAME", "newPlayer"),
            ("LARP_DATA_DIR", "newDirectory"),
            ("LARP_PRIVATE", "hiddenText"),
        ] {
            assert!(state.set(&daily, name, true, Some(format!("\"{v}\""))));
        }
        state.intro = true;
        state.save_profile("Fast").unwrap();
        let profile = state.profiles.get_mut("Fast").unwrap();
        profile.frame_rate = Some(40);
        profile.overrides.insert(
            "LARP_OBSOLETE".into(),
            model::Value {
                on: true,
                val: "\"1\"".into(),
            },
        );
        state.back_to_daily();
        assert!(state.set(&daily, "LARP_TEST", true, Some("\"8\"".into())));
        p.save_state(&state).unwrap();
        let (k, rev) = (key(&p), revision(&p, "Fast"));
        let before = (fs::read(&p.state).unwrap(), fs::read(&p.options).unwrap());
        let read = preview(&p, "Fast", &k, &rev, "30").unwrap();
        assert!(preview(&p, "Fast", &k, &rev, "60").is_err());
        assert!(preview(&p, "Fast", "stale", &rev, "30").is_err());
        assert!(preview(&p, "Fast", &k, "stale", "30").is_err());
        assert_eq!(read.skipped, 1);
        assert_eq!(read.changes.len(), 5);
        let text = serde_json::to_string(&read).unwrap();
        for private in ["Player", "Directory", "customText", "hiddenText"] {
            assert!(!text.contains(private));
        }
        assert_eq!(
            (fs::read(&p.state).unwrap(), fs::read(&p.options).unwrap()),
            before
        );
        apply(&p, "Fast", &k, &rev, "30").unwrap();
        let applied = p.load_state(&daily);
        assert!(applied.intro);
        for c in read.changes {
            assert_eq!(applied.overrides.contains_key(&c.name), c.pinned);
            if c.name == "LARP_TEST" || c.name == "LARP_UPSCALER" {
                assert_eq!(c.before, state.effective(&daily, &c.name));
                assert_eq!(c.after, applied.effective(&daily, &c.name));
            } else {
                assert_eq!((c.before, c.after), (None, None));
            }
        }
        assert!(
            preview(&p, "Fast", &key(&p), &rev, "40")
                .unwrap()
                .changes
                .is_empty()
        );
        fs::remove_dir_all(&p.root).unwrap();
    }

    #[test]
    fn preview_distinguishes_unpinning_from_an_inactive_rollback_choice() {
        let p = fixture();
        let d = p.read_daily().unwrap();
        let mut state = p.load_state(&d);
        assert!(state.set(&d, "LARP_PANEL_CORNER", true, Some("\"74x31\"".into())));
        state.save_profile("Overlay").unwrap();
        state.back_to_daily();
        state
            .overrides
            .insert("LARP_TEST".into(), d.default_of("LARP_TEST").unwrap());
        p.save_state(&state).unwrap();
        let view = preview(&p, "Overlay", &key(&p), &revision(&p, "Overlay"), "30").unwrap();
        assert_eq!(view.changes.len(), 2);
        assert!(
            view.changes
                .iter()
                .any(|c| c.name == "LARP_TEST" && c.pin_only && !c.pinned)
        );
        assert!(
            view.changes
                .iter()
                .any(|c| c.name == "LARP_PANEL_CORNER" && c.pinned && c.inactive)
        );
        fs::remove_dir_all(&p.root).unwrap();
    }

    #[test]
    fn profile_edits_cannot_replace_collisions_or_delete_a_newer_revision() {
        let p = fixture();
        let d = p.read_daily().unwrap();
        let k = key(&p);
        let options = fs::read(&p.options).unwrap();
        save(&p, "Fast", &k, None, Some("30")).unwrap();
        let rev = revision(&p, "Fast");
        let edit = |name: &str, action| manage(&p, name, &k, &rev, action);
        assert!(edit("Fast", Edit::Duplicate("FAST".into())).is_err());
        assert!(edit("Fast", Edit::Rename(" ".into())).is_err());
        assert!(edit("Fast", Edit::Rename("a".repeat(33))).is_err());
        edit("Fast", Edit::Rename("FAST".into())).unwrap();
        edit("FAST", Edit::Duplicate("  New    one ".into())).unwrap();
        assert_eq!(revision(&p, "New one"), rev);
        assert!(edit("New one", Edit::Rename("Fast".into())).is_err());
        assert!(manage(&p, "New one", "stale", &rev, Edit::Delete).is_err());
        save(&p, "New one", &k, Some(&rev), None).unwrap();
        let before = fs::read(&p.state).unwrap();
        assert!(edit("New one", Edit::Delete).is_err());
        assert!(edit("New one", Edit::Rename("Other".into())).is_err());
        assert_eq!(before, fs::read(&p.state).unwrap());
        edit("FAST", Edit::Delete).unwrap();
        let latest = p.load_state(&d);
        assert_eq!(latest.profiles.len(), 1);
        assert_eq!(latest.profiles["New one"].frame_rate, None);
        assert_eq!(key(&p), k);
        assert_eq!(fs::read(&p.options).unwrap(), options);
        assert!(serde_json::from_str::<Edit>("null").is_err());
        assert!(matches!(
            serde_json::from_str::<Edit>(r#"{"duplicate":"D"}"#),
            Ok(Edit::Duplicate(_))
        ));
        fs::remove_dir_all(&p.root).unwrap();
    }

    #[test]
    fn a_newer_layer_and_a_legacy_script_can_share_a_profile_without_editing_the_script() {
        use sha2::{Digest, Sha256};
        let p = fixture();
        let source = "$env:LARP_TEST = \"1\"\r\n$logs = Join-Path $here 'logs'\r\n";
        fs::write(&p.src, source).unwrap();
        let set_layer = |version, bytes: &[u8]| {
            fs::write(&p.exe, bytes).unwrap();
            let build = format!("v{version} {:x}", Sha256::digest(bytes));
            fs::write(p.exe.with_extension("build"), &build[..20]).unwrap();
        };
        set_layer(52, b"example layer");
        let daily = p.read_daily().unwrap();
        assert_eq!(daily.layer, 52);
        let mut state = p.load_state(&daily);
        assert!(state.set(&daily, "LARP_PANEL_CORNER", true, Some("\"74x31\"".into())));
        p.save_state(&state).unwrap();
        save(&p, "Graph", &key(&p), None, Some("30")).unwrap();
        let mut state = p.load_state(&daily);
        assert!(state.set(&daily, "LARP_PANEL_CORNER", false, None));
        p.save_state(&state).unwrap();
        assert!(
            p.write_run(&daily, &p.load_state(&daily))
                .unwrap()
                .is_empty()
        );
        apply(&p, "Graph", &key(&p), &revision(&p, "Graph"), "30").unwrap();
        let before = fs::read(&p.state).unwrap();
        p.write_run(&daily, &p.load_state(&daily)).unwrap();
        let run = model::decode(&fs::read(&p.run).unwrap());
        assert!(run.find("LARP_PANEL_CORNER = \"74x31\"").unwrap() < run.find("$logs =").unwrap());

        set_layer(51, b"older");
        let older = p.read_daily().unwrap();
        assert_eq!(older.layer, 51);
        assert!(
            p.write_run(&older, &p.load_state(&older))
                .unwrap()
                .is_empty()
        );
        assert!(!model::decode(&fs::read(&p.run).unwrap()).contains("LARP_PANEL_CORNER"));
        assert_eq!(fs::read(&p.state).unwrap(), before);
        assert_eq!(fs::read_to_string(&p.src).unwrap(), source);
        fs::remove_dir_all(p.root).unwrap();
    }

    #[test]
    fn a_saved_cap_is_optional_and_revision_checked() {
        let p = fixture();
        let d = p.read_daily().unwrap();
        save(&p, "A", &key(&p), None, Some("30")).unwrap();
        save(&p, "B", &key(&p), None, None).unwrap();
        let a = revision(&p, "A");
        let b = revision(&p, "B");
        assert_ne!(a, b);
        assert!(save(&p, " a ", &key(&p), None, Some("30")).is_err());
        assert!(save(&p, "A", &key(&p), Some(&a), Some("40")).is_err());
        assert!(save(&p, "A", &key(&p), Some(&b), None).is_err());
        assert!(apply(&p, "A", "stale", &a, "30").is_err());
        assert!(apply(&p, "A", &key(&p), &b, "30").is_err());
        let mut previous = p.load_state(&d);
        previous.series_s = true;
        p.save_state(&previous).unwrap();
        p.set_reviewed_frame_rate(40, Some("30")).unwrap();
        assert!(apply(&p, "A", &key(&p), &a, "30").is_err());
        assert!(p.load_state(&d).series_s);
        assert_eq!(p.frame_rate(), "40");
        apply(&p, "A", &key(&p), &a, "40").unwrap();
        assert!(!p.load_state(&d).series_s);
        assert_eq!(p.frame_rate(), "30");
        save_pair(
            &p,
            &previous,
            Some(CapChange {
                expected: "30".into(),
                fps: 40,
            }),
        )
        .unwrap();
        assert!(p.load_state(&d).series_s);
        assert_eq!(p.frame_rate(), "40");
        apply(&p, "B", &key(&p), &b, "30").unwrap();
        assert_eq!(p.frame_rate(), "40");
        assert!(!p.load_state(&d).series_s);
        save(&p, "A", &key(&p), Some(&a), None).unwrap();
        assert!(!fs::read_to_string(&p.state).unwrap().contains("frameRate"));
        fs::remove_dir_all(&p.root).unwrap();
    }

    #[test]
    fn preserve_comments_spacing_bom_line_endings_and_custom_caps() {
        let s = "\u{feff}  frame_rate\t=  30  ; daily\r\nother = 7\n";
        assert_eq!(
            model::with_frame_rate(s, 40).unwrap(),
            s.replacen("30", "40", 1)
        );
        assert_eq!(
            model::with_frame_rate("other = 1\n", 60).unwrap(),
            "other = 1\nframe_rate = 60\n"
        );
        assert!(model::with_frame_rate("frame_rate=30\nframe_rate=30", 40).is_err());
        assert!(model::with_frame_rate("Frame_Rate=30", 40).is_err());
        assert!(model::with_frame_rate("frame_rate=30x", 60).is_err());
        assert!(model::with_frame_rate("frame_rate=30", 99).is_err());
        assert!(reviewed_cap(Some("frame_rate=120"), "120").is_err());
        for invalid in ["null", "true", "\"40\"", "0", "50", "4000000000", "-1"] {
            let parsed = State::from_json(&format!(
                "{{\"profiles\":{{\"A\":{{\"frameRate\":{invalid}}}}}}}"
            ));
            assert_eq!(parsed.profiles["A"].frame_rate, None);
        }
    }

    #[test]
    fn second_write_failure_restores_exact_options_even_if_absent() {
        let p = fixture();
        fs::create_dir(p.state.with_file_name("launcher.json.tmp")).unwrap();
        let change = |expected: &str| {
            Some(CapChange {
                expected: expected.into(),
                fps: 40,
            })
        };
        let old = "\u{feff}other = true\n  frame_rate    = 30 ; note";
        fs::write(&p.options, old).unwrap();
        assert!(save_pair(&p, &State::default(), change("30")).is_err());
        assert_eq!(fs::read_to_string(&p.options).unwrap(), old);
        fs::remove_file(&p.options).unwrap();
        assert!(save_pair(&p, &State::default(), change("60")).is_err());
        assert!(!p.options.exists());
        fs::write(&p.options, "x=1").unwrap();
        assert!(replace(&p.options, Some("x=2"), Some("x=3")).is_err());
        assert!(replace(&p.options, Some("x=2"), None).is_err());
        assert_eq!(fs::read_to_string(&p.options).unwrap(), "x=1");
        fs::remove_dir_all(&p.root).unwrap();
    }
}
