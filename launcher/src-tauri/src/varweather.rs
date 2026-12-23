//! "Variable weather": VarIable Weather Everywhere by Adstar123 (GPL-3.0-or-later,
//! https://github.com/Adstar123/VarIable-Weather-Everywhere), one DLL plus its ini in
//! `play\mods-weather`, installed as an add-on (deps.rs).
//!
//! The layer loads one mods folder. Numbered Causeway builds support
//! `LARP_MODS_ONLY=1`, so solo weather leaves multiplayer controls alone.
//! Older builds can require the original `LARP_NATIVE_MODS=1` path.
//! The play script runs `multiplayer.ps1` first. It treats that legacy flag as multiplayer and
//! would fetch sixm into the very folder `LARP_MODS` names. So the run copy never touches the
//! switches above the multiplayer step. One line right after it, only when that step left
//! multiplayer off, points `LARP_MODS` at `play\mods-weather`, sets the appropriate load flag (the
//! layer loads only the weather DLL), keeps first person on F8, and turns the layer's own weather
//! progression off (`LARP_WEATHER_FIX=0`), which the mod's readme says fights it. For that run
//! only: launcher.json and the daily script are not changed.
//!
//! In co-op the sixm server sets everyone's weather, so the mod never loads then: the line is
//! not written when the launcher's switches ask for multiplayer, and the line itself does nothing
//! when the game's own Settings screen turned multiplayer on.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::model::{Daily, State};
use crate::rig::Paths;

pub const FOLDER: &str = "mods-weather";
pub const DLL: &str = "VarIableWeather.dll";
pub const INI: &str = "VarIableWeather.ini";
/// the add-on's id in deps.rs
#[cfg(test)]
pub const ADDON: &str = "variable-weather";
/// the choice, a top-level key of launcher.json (kept by `State::extra`)
const KEY: &str = "variableWeather";
/// the run copy's line ends with this, so it can be found again
const MARK: &str = "# causeway: variable weather (solo only), this run only";

pub fn dir(paths: &Paths) -> PathBuf {
    paths.play.join(FOLDER)
}

pub fn installed(paths: &Paths) -> bool {
    dir(paths).join(DLL).is_file()
}

/// The choice as launcher.json keeps it; anything but `true` is off.
pub fn chosen(state: &State) -> bool {
    state.extra.get(KEY).and_then(serde_json::Value::as_bool) == Some(true)
}

/// Only a reset to daily changes this choice alongside regular switches.
/// Restore the flag as part of that same write. Never fetch an add-on.
#[derive(serde::Deserialize)]
pub struct Restore {
    expected: bool,
    on: bool,
}

impl Restore {
    pub fn apply(self, state: &mut State, installed: bool) -> anyhow::Result<()> {
        if chosen(state) != self.expected {
            anyhow::bail!("Settings changed on disk. Check Variable weather and try again.");
        }
        if self.on && !installed {
            anyhow::bail!("Restore the Variable weather add-on before undoing this reset.");
        }
        set_chosen(state, self.on);
        Ok(())
    }
}

pub fn set_chosen(state: &mut State, on: bool) {
    if on {
        state.extra.insert(KEY.to_owned(), serde_json::Value::Bool(true));
    } else {
        state.extra.remove(KEY);
    }
}

/// Multiplayer or co-op by the launcher's switches: `LARP_NATIVE_MODS` trimmed == "1", or
/// `LARP_COOP` set to host or an invite code (not empty, `0` or `off`, as multiplayer.ps1 reads it).
pub fn multiplayer_on(daily: &Daily, state: &State) -> bool {
    let set = |name: &str| state.effective(daily, name).filter(|v| v.on).map(|v| v.val.trim().trim_matches(['"', '\'']).trim().to_ascii_lowercase());
    let mods = set("LARP_NATIVE_MODS").is_some_and(|v| v == "1");
    let coop = set("LARP_COOP").is_some_and(|v| !v.is_empty() && v != "0" && v != "off");
    mods || coop
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// chosen, solo, installed: the run copy loads it
    On,
    /// not chosen
    Off,
    /// multiplayer or co-op: never loaded, whatever the choice
    Coop,
    /// chosen, but the add-on is not installed: the run plays without it
    Missing,
}

pub fn mode(daily: &Daily, state: &State, is_installed: bool) -> Mode {
    if multiplayer_on(daily, state) {
        Mode::Coop
    } else if !chosen(state) {
        Mode::Off
    } else if !is_installed {
        Mode::Missing
    } else {
        Mode::On
    }
}

/// The one line the run copy gets after the multiplayer step. `folder` goes in single quotes, so
/// an apostrophe is doubled for the single-quoted PowerShell string; empty/control refused.
pub fn run_line(folder: &Path, mods_only: bool) -> Result<String> {
    let raw = folder.display().to_string();
    if raw.is_empty() || raw.chars().any(|c| c.is_control()) {
        bail!("The play folder's path can't go in the script, so variable weather can't load");
    }
    let f = raw.replace('\'', "''");
    if mods_only {
        // a layer with LARP_MODS_ONLY loads the folder without meaning "multiplayer on"
        return Ok(format!(
            "if (\"$env:LARP_NATIVE_MODS\".Trim() -ne '1') {{ $env:LARP_MODS = '{f}'; $env:LARP_MODS_ONLY = '1'; $env:LARP_WEATHER_FIX = '0'; \
Write-Host 'variable weather: on, the weather fix is off this run' }}  {MARK}"
        ));
    }
    Ok(format!(
        "if (\"$env:LARP_NATIVE_MODS\".Trim() -ne '1') {{ $env:LARP_MODS = '{f}'; $env:LARP_NATIVE_MODS = '1'; $env:LARP_WEATHER_FIX = '0'; \
if (-not $env:LARP_FIRST_PERSON_KEY) {{ $env:LARP_FIRST_PERSON_KEY = 'F8' }}; Write-Host 'variable weather: on, the weather fix is off this run' }}  {MARK}"
    ))
}

/// Best effort for older, unnumbered builds. Switch names may sit in the exe as plain text, but
/// a longer identifier containing the name does not count). exe_knows reads the exe fresh on
/// each call and is only needed for unknown or older builds.
fn has_token(b: &[u8], n: &[u8]) -> bool {
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    !n.is_empty()
        && b.windows(n.len()).enumerate().any(|(i, w)| {
            w == n
                && b.get(i.wrapping_sub(1)).map_or(true, |&c| !word(c))
                && b.get(i + n.len()).map_or(true, |&c| !word(c))
        })
}

pub fn exe_knows(exe: &Path, name: &[u8]) -> bool {
    fs::read(exe).map(|b| has_token(&b, name)).unwrap_or(false)
}

// Support predates the first numbered layer marker (v29). Optimized Rust
// binaries can place adjacent strings together with no NUL between them.
// A token scan then misses a real capability. Prefer the same version check
// used for other controls and avoid reading a known executable a second time.
fn supports_solo_mods(layer: u32, exe: &Path) -> bool {
    layer >= 29 || exe_knows(exe, b"LARP_MODS_ONLY")
}

/// Where the line goes: right after the script's multiplayer step. A script that marks the step
/// with `# causeway: multiplayer-start` / `# causeway: multiplayer-end` gets the line after the
/// end marker (the step may span several lines); an older one-line step gets it after that line.
/// None: the script has no such step.
pub fn anchor(lines: &[String]) -> Option<usize> {
    if let Some(at) = lines.iter().rposition(|l| l.trim() == "# causeway: multiplayer-end") {
        return Some(at);
    }
    lines.iter().position(|l| {
        let t = l.trim_start();
        !t.starts_with('#') && t.to_ascii_lowercase().contains("multiplayer.ps1")
    })
}

/// The run copy's lines with the weather line put in after the multiplayer step.
pub fn insert(lines: &mut Vec<String>, line: String) -> Result<()> {
    let Some(at) = anchor(lines) else {
        bail!("This play script has no multiplayer step, so variable weather can't load on its own. Turn it off to play");
    };
    lines.insert(at + 1, line);
    Ok(())
}

/// For `Paths::write_run`: the line it added, when this run loads the weather add-on.
pub fn apply(paths: &Paths, daily: &Daily, state: &State, lines: &mut Vec<String>) -> Result<Option<String>> {
    if mode(daily, state, installed(paths)) != Mode::On {
        return Ok(None);
    }
    let folder = dir(paths);
    if folder.display().to_string().len() > 400 {
        return Ok(None);
    }
    let line = run_line(&folder, supports_solo_mods(daily.layer, &paths.exe))?;
    insert(lines, line.clone())?;
    Ok(Some(line))
}

// ---- VarIableWeather.ini: three keys of [weather], edited in place ----

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// percent of the time in fair spells (the game's own weather)
    pub fair_share: u32,
    /// low, medium, high or extreme
    pub variance: String,
    pub hurricanes: bool,
}

pub const VARIANCES: [&str; 4] = ["low", "medium", "high", "extreme"];

/// The value of `key` in [weather], as written.
fn value_of(text: &str, key: &str) -> Option<String> {
    let mut section = String::new();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            section = t[1..t.len() - 1].trim().to_ascii_lowercase();
            continue;
        }
        if section != "weather" || t.starts_with(';') || t.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            if k.trim().eq_ignore_ascii_case(key) {
                return Some(v.split([';', '#']).next().unwrap_or("").trim().to_owned());
            }
        }
    }
    None
}

/// The three keys, with the mod's own defaults for a missing or odd value.
pub fn read_settings(text: &str) -> Settings {
    let fair_share = value_of(text, "fair_share").and_then(|v| v.parse::<u32>().ok()).filter(|v| *v <= 100).unwrap_or(40);
    let variance = value_of(text, "variance")
        .map(|v| v.to_ascii_lowercase())
        .filter(|v| VARIANCES.contains(&v.as_str()))
        .unwrap_or_else(|| "high".to_owned());
    let hurricanes = value_of(text, "hurricanes").map(|v| v != "0").unwrap_or(true);
    Settings { fair_share, variance, hurricanes }
}

/// The value a key may be set to here, normalised; anything else (and every other key, `dev`
/// above all) is refused.
pub fn checked(key: &str, value: &str) -> Result<String> {
    let v = value.trim().to_ascii_lowercase();
    match key {
        "fair_share" => match v.parse::<u32>() {
            Ok(n) if n <= 100 => Ok(n.to_string()),
            _ => bail!("Fair weather is a percent from 0 to 100"),
        },
        "variance" if VARIANCES.contains(&v.as_str()) => Ok(v),
        "variance" => bail!("Variance is low, medium, high or extreme"),
        "hurricanes" => match v.as_str() {
            "1" | "on" | "true" => Ok("1".to_owned()),
            "0" | "off" | "false" => Ok("0".to_owned()),
            _ => bail!("Hurricanes are on or off"),
        },
        _ => bail!("Only fair_share, variance and hurricanes are set here"),
    }
}

/// The ini with `key = value` in [weather]: the line's value replaced (the rest of the file byte
/// for byte, line ends kept), or the line added at the end of [weather] (a [weather] section is
/// added at the top when there is none).
pub fn with_setting(text: &str, key: &str, value: &str) -> Result<String> {
    let value = checked(key, value)?;
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    // the lines with their own ends
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut section = String::new();
    let mut weather_end: Option<usize> = None;
    let mut weather_seen = false;
    for (i, line) in lines.iter().enumerate() {
        let body = line.trim_end_matches(['\r', '\n']);
        let t = body.trim();
        if t.starts_with('[') && t.ends_with(']') {
            section = t[1..t.len() - 1].trim().to_ascii_lowercase();
            if section == "weather" {
                weather_seen = true;
                weather_end = Some(i + 1);
            }
            continue;
        }
        if section != "weather" {
            continue;
        }
        if !t.is_empty() && !t.starts_with(';') && !t.starts_with('#') {
            weather_end = Some(i + 1);
        }
        if t.starts_with(';') || t.starts_with('#') {
            continue;
        }
        let Some(eq) = body.find('=') else { continue };
        if !body[..eq].trim().eq_ignore_ascii_case(key) {
            continue;
        }
        // keep what is around the value: the spaces after `=` and anything after the value
        let after = &body[eq + 1..];
        let lead = after.len() - after.trim_start().len();
        let rest = after.trim_start();
        let vlen = rest.find([';', '#']).map(|n| rest[..n].trim_end().len()).unwrap_or(rest.trim_end().len());
        let new_body = format!("{}{}{}{}", &body[..eq + 1], &after[..lead], value, &rest[vlen..]);
        let end = &line[body.len()..];
        let mut out = String::with_capacity(text.len() + 8);
        for (j, l) in lines.iter().enumerate() {
            if j == i {
                out.push_str(&new_body);
                out.push_str(end);
            } else {
                out.push_str(l);
            }
        }
        return Ok(out);
    }
    let mut out = String::with_capacity(text.len() + 32);
    if weather_seen {
        let at = weather_end.unwrap_or(lines.len());
        for (j, l) in lines.iter().enumerate() {
            out.push_str(l);
            if j + 1 == at {
                if !l.ends_with('\n') {
                    out.push_str(nl);
                }
                out.push_str(&format!("{key} = {value}{nl}"));
            }
        }
    } else {
        let (bom, body) = match text.strip_prefix('\u{feff}') {
            Some(b) => ("\u{feff}", b),
            None => ("", text),
        };
        out.push_str(bom);
        out.push_str(&format!("[weather]{nl}{key} = {value}{nl}"));
        if !body.is_empty() {
            out.push_str(nl);
            out.push_str(body);
        }
    }
    Ok(out)
}

pub fn ini_path(paths: &Paths) -> PathBuf {
    dir(paths).join(INI)
}

pub fn settings(paths: &Paths) -> Option<Settings> {
    let text = fs::read_to_string(ini_path(paths)).ok()?;
    Some(read_settings(&text))
}

/// Read, change one line, write .tmp, rename. Only when the add-on is installed.
pub fn set_setting(paths: &Paths, key: &str, value: &str) -> Result<Settings> {
    let ini = ini_path(paths);
    if !ini.is_file() {
        bail!("Install the weather add-on first");
    }
    let text = fs::read_to_string(&ini).with_context(|| format!("Reading {}", ini.display()))?;
    let new = with_setting(&text, key, value)?;
    if new != text {
        let tmp = ini.with_extension("ini.tmp");
        fs::write(&tmp, new.as_bytes()).with_context(|| format!("Writing {}", tmp.display()))?;
        fs::rename(&tmp, &ini).with_context(|| format!("Writing {}", ini.display()))?;
    }
    Ok(read_settings(&new))
}

/// What the home's row shows.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub mode: Mode,
    pub chosen: bool,
    pub installed: bool,
    pub settings: Option<Settings>,
}

pub fn view(paths: &Paths) -> View {
    let daily = paths.read_daily().ok();
    let state = daily.as_ref().map(|d| paths.load_state(d)).unwrap_or_default();
    let is_installed = installed(paths);
    let mode = match &daily {
        Some(d) => mode(d, &state, is_installed),
        None if chosen(&state) => Mode::Missing,
        None => Mode::Off,
    };
    View { mode, chosen: chosen(&state), installed: is_installed, settings: settings(paths) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_weather_requires_the_same_choice_and_never_installs_a_plugin() {
        let mut state = State::default();
        let restore = || Restore { expected: false, on: true };
        assert!(restore().apply(&mut state, false).is_err());
        assert!(!chosen(&state));
        restore().apply(&mut state, true).unwrap();
        assert!(chosen(&state));
        assert!(restore().apply(&mut state, true).is_err());
        assert!(chosen(&state));
        Restore { expected: true, on: false }.apply(&mut state, false).unwrap();
        assert!(!chosen(&state));
    }
    use crate::model::Value;

    /// the parts of the daily script that matter here, as launch-200-fix.ps1 has them
    const SCRIPT: &str = "$env:LARP_WEATHER_FIX = \"1\"  # weather and seasons move again\r\n\
$env:LARP_RAIN_FIX = \"1\"  # rain\r\n\
# $env:LARP_NATIVE_MODS = \"1\"  # OFF (experimental multiplayer): loads bin\\mods\\*.dll\r\n\
# $env:LARP_COOP = \"host\"  # OFF (experimental multiplayer): host, or join with an invite code\r\n\
$coopServer = $null\r\n\
if (Test-Path (Join-Path $bin 'multiplayer.ps1')) { $coopServer = & (Join-Path $bin 'multiplayer.ps1') -Bin $bin -Title $title }  # does nothing unless asked\r\n\
$p = Start-Process -FilePath (Join-Path $bin 'larp-200-fix.exe') -ArgumentList $args_ -NoNewWindow -PassThru\r\n";

    fn rig(tag: &str, install: bool) -> (Paths, PathBuf) {
        let root = std::env::temp_dir().join(format!("causeway-vw-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::at(root.clone());
        if install {
            fs::create_dir_all(dir(&paths)).unwrap();
            fs::write(dir(&paths).join(DLL), b"dll").unwrap();
        }
        (paths, root)
    }

    fn run_copy(paths: &Paths, state: &State) -> (Vec<String>, Option<String>) {
        let daily = Daily::parse(SCRIPT);
        let (mut lines, _) = crate::model::rewrite(&daily, state);
        let added = apply(paths, &daily, state, &mut lines).unwrap();
        (lines, added)
    }

    #[test]
    fn solo_on_loads_only_the_weather_folder_after_the_multiplayer_step() {
        let (paths, root) = rig("on", true);
        let mut state = State::default();
        set_chosen(&mut state, true);
        let (lines, added) = run_copy(&paths, &state);
        let line = added.expect("the weather line");
        let at = lines.iter().position(|l| l == &line).unwrap();
        let mp = lines.iter().position(|l| l.contains("multiplayer.ps1") && !l.starts_with('#')).unwrap();
        let start = lines.iter().position(|l| l.contains("Start-Process")).unwrap();
        assert!(mp < at && at < start, "after the multiplayer step, before the game starts");
        let folder = format!("$env:LARP_MODS = '{}'", dir(&paths).display());
        assert!(line.contains(&folder), "{line}");
        assert!(line.contains("$env:LARP_NATIVE_MODS = '1'"));
        assert!(line.contains("$env:LARP_WEATHER_FIX = '0'"));
        // only when the multiplayer step left multiplayer off
        assert!(line.starts_with("if (\"$env:LARP_NATIVE_MODS\".Trim() -ne '1') {"));
        // the switches above the multiplayer step are as the daily script has them
        assert_eq!(lines[0], "$env:LARP_WEATHER_FIX = \"1\"  # weather and seasons move again");
        assert!(lines[2].starts_with("# $env:LARP_NATIVE_MODS"));
        assert!(!line.contains("bin\\mods"));
        assert_eq!(lines.len(), Daily::parse(SCRIPT).lines.len() + 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn solo_off_leaves_the_run_copy_as_the_daily_script() {
        let (paths, root) = rig("off", true);
        let state = State::default();
        let (lines, added) = run_copy(&paths, &state);
        assert!(added.is_none());
        assert_eq!(lines, Daily::parse(SCRIPT).lines);
        assert!(!lines.iter().any(|l| l.contains(MARK)));
        // chosen but not installed: plays without it
        let (paths, root2) = rig("missing", false);
        let mut state = State::default();
        set_chosen(&mut state, true);
        let (lines, added) = run_copy(&paths, &state);
        assert!(added.is_none() && !lines.iter().any(|l| l.contains(MARK)));
        assert_eq!(mode(&Daily::parse(SCRIPT), &state, false), Mode::Missing);
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&root2);
    }

    #[test]
    fn coop_never_loads_it() {
        let (paths, root) = rig("coop", true);
        let daily = Daily::parse(SCRIPT);
        for (name, val) in [("LARP_COOP", "\"host\""), ("LARP_COOP", "\"sixm-abcd-efgh-jkmn\""), ("LARP_NATIVE_MODS", "\"1\"")] {
            let mut state = State::default();
            set_chosen(&mut state, true);
            assert!(state.set(&daily, name, true, Some(val.to_owned())));
            assert_eq!(mode(&daily, &state, true), Mode::Coop, "{name}={val}");
            let (lines, added) = run_copy(&paths, &state);
            assert!(added.is_none(), "{name}={val}");
            assert!(!lines.iter().any(|l| l.contains(MARK) || l.contains("mods-weather")));
        }
        // co-op turned off by its own words is solo again
        let mut state = State::default();
        set_chosen(&mut state, true);
        state.overrides.insert("LARP_COOP".into(), Value { on: true, val: "\"off\"".into() });
        assert_eq!(mode(&daily, &state, true), Mode::On);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn weather_line_goes_after_a_multi_line_multiplayer_block() {
        let mut lines: Vec<String> = [
            "$coopServer = $null",
            "# causeway: multiplayer-start",
            "if (Test-Path (Join-Path $bin 'multiplayer.ps1')) {",
            "    try { $coopServer = & (Join-Path $bin 'multiplayer.ps1') -Bin $bin -Title $title }",
            "    catch { $coopServer = $null }",
            "}",
            "# causeway: multiplayer-end",
            "$p = Start-Process x",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        insert(&mut lines, "W".into()).unwrap();
        let end = lines.iter().position(|l| l == "# causeway: multiplayer-end").unwrap();
        assert_eq!(lines[end + 1], "W");
        assert_eq!(lines[end + 2], "$p = Start-Process x");
    }

    #[test]
    fn a_script_without_a_multiplayer_step_is_refused_and_an_odd_path_is_quoted() {
        let mut lines = vec!["# multiplayer.ps1 is not run here".to_owned(), "$p = Start-Process x".to_owned()];
        assert!(insert(&mut lines, "x".into()).is_err());
        assert_eq!(lines.len(), 2);
        assert!(run_line(Path::new("C:\\it's\\mods-weather"), false).unwrap().contains("it''s"));
        assert!(run_line(Path::new("C:\\a`b"), true).is_ok());
        assert!(run_line(Path::new(""), false).is_err());
        assert!(run_line(Path::new("C:\\a\u{7}b"), false).is_err());
        assert!(run_line(Path::new("C:\\GTA6\\play\\mods-weather"), false).is_ok());
    }

    #[test]
    fn numbered_builds_use_the_solo_flag_even_when_literals_are_adjacent() {
        let dir = std::env::temp_dir().join(format!("causeway-solo-capability-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("fixture.bin");
        std::fs::write(&exe, b"Hook.dllLARP_MODS_ONLYLARP_MODS").unwrap();
        assert!(!has_token(b"EXT_LARP_MODS_ONLY_EXTRA", b"LARP_MODS_ONLY"));
        assert!(!exe_knows(&exe, b"LARP_MODS_ONLY"));
        for layer in [29, 51, 52] {
            let line = run_line(&dir, supports_solo_mods(layer, &exe)).unwrap();
            assert!(line.contains("LARP_MODS_ONLY = '1'"));
            assert!(!line.contains("LARP_NATIVE_MODS = '1'"));
            assert!(!line.contains("LARP_FIRST_PERSON_KEY"));
        }
        assert!(!supports_solo_mods(0, &exe));
        std::fs::write(&exe, b"\0LARP_MODS_ONLY\0").unwrap();
        assert!(supports_solo_mods(0, &exe));
        std::fs::remove_file(exe).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn a_layer_with_mods_only_never_turns_multiplayer_on() {
        let line = run_line(Path::new("C:\\GTA6\\play\\mods-weather"), true).unwrap();
        assert!(line.contains("$env:LARP_MODS_ONLY = '1'"));
        assert!(line.contains("$env:LARP_WEATHER_FIX = '0'"));
        assert!(!line.contains("$env:LARP_NATIVE_MODS = '1'"));
        let old = run_line(Path::new("C:\\GTA6\\play\\mods-weather"), false).unwrap();
        assert!(old.contains("$env:LARP_NATIVE_MODS = '1'"));
        let dir = std::env::temp_dir().join("causeway-vw-exe");
        let _ = std::fs::create_dir_all(&dir);
        let exe = dir.join("larp.exe");
        std::fs::write(&exe, b"MZ....LARP_MODS_ONLY....").unwrap();
        assert!(exe_knows(&exe, b"LARP_MODS_ONLY"));
        std::fs::write(&exe, b"MZ....LARP_NATIVE_MODS....").unwrap();
        assert!(!exe_knows(&exe, b"LARP_MODS_ONLY"));
        assert!(!exe_knows(&dir.join("missing.exe"), b"LARP_MODS_ONLY"));
    }

    #[test]
    fn the_choice_lives_in_launcher_json() {
        let mut state = State::from_json("{\"overrides\":{},\"seriesS\":false,\"intro\":false}");
        assert!(!chosen(&state));
        set_chosen(&mut state, true);
        let again = State::from_json(&state.to_json());
        assert!(chosen(&again));
        set_chosen(&mut state, false);
        assert!(!state.to_json().contains(KEY));
    }

    const INI_TEXT: &str = "; VarIable Weather Everywhere\r\n\r\n[weather]\r\n; 1 = on\r\nenabled = 1\r\n\r\n; Percent of the time in fair spells.\r\nfair_share = 40\r\n\r\nvariance = high\r\n\r\n; 1 = a rare hurricane\r\nhurricanes = 1\r\n\r\nforce = none\r\n\r\n[dev]\r\ndev = 0\r\nfast = 1\r\n";

    #[test]
    fn ini_edits_round_trip_and_keep_every_other_line() {
        assert_eq!(read_settings(INI_TEXT), Settings { fair_share: 40, variance: "high".into(), hurricanes: true });
        let a = with_setting(INI_TEXT, "fair_share", "70").unwrap();
        let b = with_setting(&a, "variance", "Extreme").unwrap();
        let c = with_setting(&b, "hurricanes", "0").unwrap();
        assert_eq!(read_settings(&c), Settings { fair_share: 70, variance: "extreme".into(), hurricanes: false });
        // only those three lines differ, line ends kept
        let diff: Vec<_> = INI_TEXT.split("\r\n").zip(c.split("\r\n")).filter(|(x, y)| x != y).collect();
        assert_eq!(diff, [("fair_share = 40", "fair_share = 70"), ("variance = high", "variance = extreme"), ("hurricanes = 1", "hurricanes = 0")]);
        assert_eq!(INI_TEXT.len() + 3, c.len());
        // and back again, byte for byte
        let back = with_setting(&with_setting(&with_setting(&c, "fair_share", "40").unwrap(), "variance", "high").unwrap(), "hurricanes", "1").unwrap();
        assert_eq!(back, INI_TEXT);
        // the same value: no change at all
        assert_eq!(with_setting(INI_TEXT, "variance", "high").unwrap(), INI_TEXT);
    }

    #[test]
    fn ini_edits_never_touch_dev_and_refuse_odd_values() {
        for (k, v) in [("dev", "1"), ("fast", "0"), ("force", "Hurricane"), ("fair_share", "101"), ("fair_share", "-1"), ("variance", "wild"), ("hurricanes", "maybe")] {
            assert!(with_setting(INI_TEXT, k, v).is_err(), "{k}={v}");
        }
        // a [dev] key of the same name is never the one changed
        let odd = "[dev]\nhurricanes = 1\n[weather]\nhurricanes = 1\n";
        assert_eq!(with_setting(odd, "hurricanes", "0").unwrap(), "[dev]\nhurricanes = 1\n[weather]\nhurricanes = 0\n");
        let c = with_setting(INI_TEXT, "hurricanes", "0").unwrap();
        assert!(c.contains("[dev]\r\ndev = 0\r\n"));
    }

    #[test]
    fn a_missing_key_or_section_is_added_in_weather() {
        let no_key = "[weather]\nenabled = 1\n\n[dev]\ndev = 0\n";
        let out = with_setting(no_key, "variance", "low").unwrap();
        assert_eq!(out, "[weather]\nenabled = 1\nvariance = low\n\n[dev]\ndev = 0\n");
        assert_eq!(read_settings(&out).variance, "low");
        let no_section = "[dev]\r\ndev = 0\r\n";
        let out = with_setting(no_section, "fair_share", "25").unwrap();
        assert_eq!(out, "[weather]\r\nfair_share = 25\r\n\r\n[dev]\r\ndev = 0\r\n");
        assert_eq!(read_settings(&out).fair_share, 25);
        // odd values read as the mod's defaults
        assert_eq!(read_settings("[weather]\nfair_share = lots\nvariance = wild\n"), Settings { fair_share: 40, variance: "high".into(), hurricanes: true });
    }

    #[test]
    fn set_setting_writes_the_file_in_place() {
        let (paths, root) = rig("ini", true);
        assert!(set_setting(&paths, "fair_share", "10").is_err(), "no ini yet");
        fs::write(ini_path(&paths), INI_TEXT).unwrap();
        let s = set_setting(&paths, "fair_share", "10").unwrap();
        assert_eq!(s.fair_share, 10);
        let text = fs::read_to_string(ini_path(&paths)).unwrap();
        assert!(text.contains("fair_share = 10\r\n") && text.contains("dev = 0"));
        assert!(!dir(&paths).join("VarIableWeather.ini.tmp").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
