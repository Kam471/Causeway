//! Small, explicit graphics files. A file cannot contain a script line,
//! a profile name, a path, an account, a plug-in or a command. A recipient
//! saves a new profile over a copy of their own choices. Applying that
//! profile is a separate, reviewable operation.
use super::{Paths, State, available_name, checked, model, read_options};
use anyhow::{Context, Result, bail, ensure};
use model::Daily;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const FORMAT: &str = "causeway-graphics-1";
const GEN: &str = "LARP_FRAME_GENERATOR";
const DIR: &str = "LARP_STREAMLINE_DIR";
const STOCK: &str = "Join-Path $bin 'streamline'";
const DIRECT: &str = "Join-Path $bin 'no-streamline'";
const MAX_BYTES: usize = 16 * 1024;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Graphics {
    format: String,
    frame_rate: Option<u32>,
    choices: Vec<Choice>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Choice {
    name: String,
    value: String,
}

#[derive(Serialize)]
pub struct Review {
    graphics: Graphics,
    skipped: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    name: String,
    revision: String,
}

// Only these discrete values or bounded decimals cross machines. Empty
// means the line is unset. A mode name stands for a *pair* of generator
// and local runtime lines. Never copy or infer a folder from file text.
const OPTIONS: &[(&str, &[&str])] = &[
    ("LARP_UPSCALER", &["off", "fsr", "dlss", "dlss-rr"]),
    ("LARP_UPSCALER_SCALE", &[]),
    ("LARP_DLSS_PRESET", &["K", "M"]),
    ("LARP_DLSS_RR_PRESET", &["D", "E", "F"]),
    ("LARP_RR_SPEC_ALBEDO", &["envbrdf", "f0"]),
    ("LARP_FSR_VERSION", &["3", "3.1", "4.0.2"]),
    ("LARP_FSR_AUTO_EXPOSURE", &["0"]),
    ("LARP_FSR_PRE_EXPOSURE", &[]),
    ("LARP_RAY_TRACING", &["off", "reduced"]),
    ("LARP_RT_PRESET", &["fast"]),
    (GEN, &["streamline", "ngx", "fsr", "mvfg"]),
    ("LARP_FRAME_GENERATION", &["0", "2", "3", "4"]),
    ("LARP_SL_BUFFERS", &["2", "3", "4"]),
    ("LARP_NGX_PACING", &["0", "1"]),
    ("LARP_NGX_HANDOFF", &["0", "1"]),
];

fn valid(name: &str, v: &str) -> bool {
    let Some((_, allowed)) = OPTIONS.iter().find(|(k, _)| *k == name) else {
        return false;
    };
    if v.is_empty() {
        return name != GEN;
    }
    if !allowed.is_empty() {
        return allowed.contains(&v);
    }
    if v.len() > 12 || !v.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        return false;
    }
    let range = if name == "LARP_UPSCALER_SCALE" {
        0.33..=1.0
    } else {
        0.05..=4.0
    };
    v.parse::<f64>().is_ok_and(|n| range.contains(&n))
}

fn available(d: &Daily, k: &str) -> bool {
    d.contains(k) || model::optional_switches().any(|s| s.name == k && s.visible(d.layer, false))
}

fn plain(state: &State, d: &Daily, k: &str) -> Option<String> {
    let v = state.effective(d, k)?;
    if !v.on {
        return Some(String::new());
    }
    Some(v.val.strip_prefix('"')?.strip_suffix('"')?.to_owned())
}

fn local_dir(state: &State, d: &Daily) -> Option<bool> {
    let folder = state.effective(d, DIR)?;
    if !folder.on {
        return None;
    }
    if folder.val.eq_ignore_ascii_case(STOCK) {
        return Some(true);
    }
    if folder.val.eq_ignore_ascii_case(DIRECT) {
        return Some(false);
    }
    None
}

fn portable(d: &Daily, state: &State, frame_rate: Option<u32>) -> Result<Graphics> {
    let mut choices = Vec::new();
    for &(k, _) in OPTIONS {
        if !available(d, k) {
            continue;
        }
        let Some(mut v) = plain(state, d, k) else {
            continue;
        };
        if k == GEN {
            match (local_dir(state, d), v.as_str()) {
                (Some(true), "streamline") | (Some(false), "fsr" | "mvfg") => {}
                (Some(false), "" | "dlss") => v = "ngx".to_owned(),
                _ => continue,
            }
        }
        if valid(k, &v) {
            choices.push(Choice {
                name: k.to_owned(),
                value: v,
            });
        }
    }
    ensure!(
        !choices.is_empty(),
        "No portable graphics choices are available."
    );
    Ok(Graphics {
        format: FORMAT.into(),
        frame_rate: frame_rate.filter(|n| matches!(n, 30 | 40 | 60)),
        choices,
    })
}

pub fn export(
    paths: &Paths,
    expected: &str,
    source: Option<Source>,
    expected_cap: &str,
) -> Result<Graphics> {
    if let Some(Source { name, revision }) = source {
        let (d, state) = checked(paths, &name, expected, &revision)?;
        let (choices, _) = state
            .profile_choices(&d, &name)
            .context("Review this profile before sharing.")?;
        portable(&d, &choices, state.profiles[&name].frame_rate)
    } else {
        let d = paths.read_daily()?;
        let state = paths.load_state_for_edit(&d)?;
        state
            .check_review(&d, expected)
            .map_err(anyhow::Error::msg)?;
        let cap = model::frame_rate(&read_options(&paths.options)?.unwrap_or_default());
        ensure!(
            cap == expected_cap,
            "Frame cap changed. Review the current settings."
        );
        portable(&d, &state, cap.parse().ok())
    }
}

fn plan(
    d: &Daily,
    current: &State,
    text: &str,
    has_streamline: bool,
) -> Result<(Review, model::Profile)> {
    ensure!(text.len() <= MAX_BYTES, "That graphics file is too large.");
    let mut doc: Graphics = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|_| anyhow::anyhow!("Choose a graphics file exported by Causeway."))?;
    ensure!(doc.format == FORMAT, "Unsupported graphics file version.");
    ensure!(
        matches!(doc.frame_rate, None | Some(30 | 40 | 60)),
        "Unsupported frame cap."
    );
    ensure!(
        (1..=OPTIONS.len()).contains(&doc.choices.len()),
        "Invalid graphics list."
    );
    let mut seen = BTreeSet::new();
    let mut accepted = Vec::new();
    let mut skipped = 0;
    let mut next = State {
        overrides: current.overrides.clone(),
        ..State::default()
    };
    for choice in doc.choices {
        let k = choice.name.as_str();
        let value = choice.value.as_str();
        ensure!(
            seen.insert(k.to_owned()) && valid(k, value),
            "The graphics file contains an invalid or duplicate choice."
        );
        if !available(d, k) {
            skipped += 1;
            continue;
        }
        let ok = if k == GEN {
            let stock = value == "streamline";
            if local_dir(current, d).is_none()
                || (stock
                    && (!has_streamline
                        || !d.get(DIR).is_some_and(|s| {
                            s.lines.iter().any(|l| l.val.eq_ignore_ascii_case(STOCK))
                        })))
            {
                skipped += 1;
                continue;
            }
            let folder = if stock { STOCK } else { DIRECT };
            next.set(d, DIR, true, Some(folder.into()))
                && next.set(d, GEN, value != "ngx", Some(format!("\"{value}\"")))
        } else {
            next.set(d, k, !value.is_empty(), Some(format!("\"{value}\"")))
        };
        ensure!(ok, "A graphics choice is unavailable on this installation.");
        accepted.push(choice);
    }
    ensure!(
        !accepted.is_empty(),
        "No compatible graphics choices in this file."
    );
    doc.choices = accepted;
    let profile = model::Profile {
        overrides: next.overrides,
        series_s: current.series_s,
        intro: current.intro,
        frame_rate: doc.frame_rate,
    };
    Ok((
        Review {
            graphics: doc,
            skipped,
        },
        profile,
    ))
}

pub fn import(paths: &Paths, expected: &str, text: &str, new_name: Option<&str>) -> Result<Review> {
    let d = paths.read_daily()?;
    let mut state = paths.load_state_for_edit(&d)?;
    state
        .check_review(&d, expected)
        .map_err(anyhow::Error::msg)?;
    let (review, profile) = plan(&d, &state, text, crate::streamline_files(&paths.bin))?;
    if let Some(name) = new_name {
        if review.skipped != 0 {
            bail!("Available choices changed. Open the graphics file again.");
        }
        let name = available_name(&state, name)?;
        state.profiles.insert(name.clone(), profile);
        ensure!(
            state.profile_choices(&d, &name).is_some(),
            "Review your local settings first."
        );
        paths.save_state(&state)?;
    }
    Ok(review)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCRIPT: &str = concat!(
        "$env:LARP_FRAME_GENERATOR = \"streamline\"\n",
        "$env:LARP_STREAMLINE_DIR = Join-Path $bin 'streamline'\n",
        "$env:LARP_UPSCALER_SCALE = \"0.5\"\n",
        "$env:LARP_FRAME_GENERATION = \"4\"\n",
        "$env:LARP_HDR = \"1\"\n",
        "$env:LARP_COOP_NAME = \"private\"\n",
        "$env:LARP_WINDOW = \"1920x1080\"\n",
    );

    #[test]
    fn round_trip_uses_local_runtime_and_no_local_data() {
        let daily = Daily::parse(SCRIPT);
        let mut s = State::default();
        assert!(s.set(&daily, GEN, false, None));
        assert!(s.set(&daily, DIR, true, Some(DIRECT.into())));
        assert!(s.set(&daily, "LARP_FRAME_GENERATION", true, Some("\"3\"".into())));
        let data = portable(&daily, &s, Some(40)).unwrap();
        let json = serde_json::to_string(&data).unwrap();
        assert!(json.contains("\"ngx\""));
        for private in [
            "private",
            "1920",
            "streamline",
            "Join-Path",
            "LARP_HDR",
            "LARP_COOP",
            "LARP_WINDOW",
            DIR,
        ] {
            assert!(!json.contains(private));
        }
        let mut local = State {
            intro: true,
            ..State::default()
        };
        assert!(local.set(&daily, "LARP_WINDOW", true, Some("\"2560x1080\"".into())));
        let (review, p) = plan(&daily, &local, &json, false).unwrap();
        assert_eq!(review.graphics, data);
        assert_eq!(review.skipped, 0);
        assert_eq!(p.frame_rate, Some(40));
        assert!(p.intro);
        assert_eq!(p.overrides["LARP_WINDOW"].val, "\"2560x1080\"");
        assert_eq!(p.overrides[DIR].val, DIRECT);
        assert!(!p.overrides[GEN].on);
        assert!(!local.overrides.contains_key(DIR));
    }

    #[test]
    fn never_imports_arbitrary_switches_paths_commands_or_duplicate_keys() {
        let d = Daily::parse(SCRIPT);
        let s = State::default();
        let mut data = portable(&d, &s, None).unwrap();
        assert!(plan(&d, &s, &"x".repeat(MAX_BYTES + 1), false).is_err());
        for (key, value) in [
            ("LARP_COOP_NAME", ""),
            ("LARP_HDR", "1"),
            (DIR, STOCK),
            ("LARP_UPSCALER", "other"),
            ("LARP_SL_BUFFERS", "500000"),
            ("LARP_FRAME_GENERATION", "3\"; Write-Output"),
            ("LARP_UPSCALER_SCALE", "0.329"),
            ("LARP_UPSCALER_SCALE", "1e0"),
            ("LARP_UPSCALER_SCALE", "NaN"),
            ("LARP_UPSCALER_SCALE", "0.50"),
            (GEN, "Join-Path"),
            (GEN, "ngx"),
        ] {
            data.choices.push(Choice {
                name: key.into(),
                value: value.into(),
            });
            assert!(
                plan(&d, &s, &serde_json::to_string(&data).unwrap(), true).is_err(),
                "{key}={value}"
            );
            data.choices.pop();
        }
        data.frame_rate = Some(0);
        assert!(plan(&d, &s, &serde_json::to_string(&data).unwrap(), true).is_err());
        data.frame_rate = None;
        data.format = "other".into();
        assert!(plan(&d, &s, &serde_json::to_string(&data).unwrap(), true).is_err());
    }

    #[test]
    fn keeps_a_custom_directory_and_reports_missing_components_instead_of_switching() {
        let d = Daily::parse(SCRIPT);
        let mut local = State::default();
        let json = serde_json::to_string(&portable(&d, &local, Some(30)).unwrap()).unwrap();
        let (review, p) = plan(&d, &local, &json, false).unwrap();
        assert_eq!(review.skipped, 1);
        assert!(review.graphics.choices.iter().all(|c| c.name != GEN));
        assert!(p.overrides.is_empty());
        local.overrides.insert(
            DIR.into(),
            model::Value {
                on: true,
                val: "\"custom\"".into(),
            },
        );
        let (review, p) = plan(&d, &local, &json, true).unwrap();
        assert_eq!(review.skipped, 1);
        assert_eq!(p.overrides[DIR], local.overrides[DIR]);
        assert!(!p.overrides.contains_key(GEN));
        let exported = portable(&d, &local, Some(45)).unwrap();
        assert_eq!(exported.frame_rate, None);
        assert!(exported.choices.iter().all(|c| c.name != GEN));
    }

    #[test]
    fn inspecting_never_writes_and_import_only_creates_a_new_profile() {
        let dir = std::env::temp_dir().join(format!(
            "causeway-graphics-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let paths = Paths::at(dir.clone());
        std::fs::create_dir_all(&paths.bin).unwrap();
        std::fs::write(&paths.src, SCRIPT).unwrap();
        std::fs::write(&paths.options, "frame_rate = 30\r\n").unwrap();
        let d = paths.read_daily().unwrap();
        let mut state = State::default();
        state.extra.insert("test".into(), "retained".into());
        paths.save_state(&state).unwrap();
        let saved = paths.load_state_for_edit(&d).unwrap();
        let key = saved.review_key(&d);
        let mut graphics = export(&paths, &key, None, "30").unwrap();
        assert_eq!(graphics.frame_rate, Some(30));
        graphics.frame_rate = Some(40);
        graphics
            .choices
            .iter_mut()
            .find(|x| x.name == "LARP_UPSCALER_SCALE")
            .unwrap()
            .value = "0.4".into();
        let text = serde_json::to_string(&graphics).unwrap();
        assert!(import(&paths, "stale", &text, None).is_err());
        let review = import(&paths, &key, &text, None).unwrap();
        assert_eq!(paths.load_state_for_edit(&d).unwrap(), saved);
        assert!(import(&paths, &key, &text, Some("new")).is_err());
        let accepted = serde_json::to_string(&review.graphics).unwrap();
        import(&paths, &key, &accepted, Some("new")).unwrap();
        assert!(import(&paths, &key, &accepted, Some("NeW")).is_err());
        let mut after = paths.load_state_for_edit(&d).unwrap();
        let p = after.profiles.remove("new").unwrap();
        assert_eq!(p.frame_rate, Some(40));
        assert_eq!(p.overrides["LARP_UPSCALER_SCALE"].val, "\"0.4\"");
        assert_eq!(after, saved);
        let source = |rev: String| {
            Some(Source {
                name: "new".into(),
                revision: rev,
            })
        };
        assert!(export(&paths, &key, source("old".into()), "30").is_err());
        let again = export(&paths, &key, source(p.revision()), "30").unwrap();
        assert_eq!(again.frame_rate, Some(40));
        assert_eq!(
            std::fs::read_to_string(paths.options).unwrap(),
            "frame_rate = 30\r\n"
        );
        assert_eq!(std::fs::read_to_string(paths.src).unwrap(), SCRIPT);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
