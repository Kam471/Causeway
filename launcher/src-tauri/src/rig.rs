//! The rig on disk: the folders, the run copy, the game check, the build name, the rollbacks
//! and the log. Paths follow gimzzy-launcher.ps1.

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::model::{self, Daily, State};

const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, Serialize)]
pub struct Paths {
    pub root: PathBuf,
    pub play: PathBuf,
    pub bin: PathBuf,
    pub src: PathBuf,
    pub run: PathBuf,
    pub options: PathBuf,
    pub state: PathBuf,
    pub exe: PathBuf,
    pub log: PathBuf,
    pub logs: PathBuf,
    /// a Causeway folder was found (play\bin holds a daily script). False: the page asks for it
    pub found: bool,
}

/// The two layouts of play\bin: (daily script, game exe). The release zip ships launch.ps1 and
/// larp.exe; a rig that predates it has launch-200-fix.ps1 and larp-200-fix.exe. The first one
/// whose script is there wins.
pub const LAYOUTS: [(&str, &str); 2] = [("launch.ps1", "larp.exe"), ("launch-200-fix.ps1", "larp-200-fix.exe")];

/// The layout of a bin folder: the first pair whose script is there.
pub fn layout_of(bin: &Path) -> Option<(&'static str, &'static str)> {
    LAYOUTS.iter().copied().find(|(script, _)| bin.join(script).is_file())
}

/// A Causeway folder: it holds play\bin with a daily script of either layout.
pub fn is_root(root: &Path) -> bool {
    root.is_absolute() && layout_of(&root.join("play").join("bin")).is_some()
}

/// Where the folder picked on the first start is kept: %LOCALAPPDATA%\Causeway\root.txt (an
/// installed launcher can not write beside its own exe).
pub fn root_file() -> Option<PathBuf> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?);
    local.is_absolute().then(|| local.join("Causeway").join("root.txt"))
}

/// The first line of root.txt, when it names a Causeway folder.
pub fn root_from_file(text: &str) -> Option<PathBuf> {
    let line = text.trim_start_matches('\u{feff}').lines().next()?.trim();
    let root = PathBuf::from(line);
    (!line.is_empty() && is_root(&root)).then_some(root)
}

/// Keeps the folder picked on the first start in `file` (see `root_file`). Only a Causeway folder.
pub fn write_root_file(file: &Path, root: &Path) -> Result<()> {
    if !is_root(root) || root.to_string_lossy().contains(['\r', '\n']) {
        bail!("That folder is not a Causeway folder: it needs play\\bin with launch.ps1 in it");
    }
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).with_context(|| format!("Making {}", dir.display()))?;
    }
    let tmp = state_sibling(file, ".tmp");
    fs::write(&tmp, format!("{}\r\n", root.display())).with_context(|| format!("Writing {}", tmp.display()))?;
    fs::rename(&tmp, file).with_context(|| format!("Writing {}", file.display()))
}

/// The Causeway folder, in order: beside the exe (<root>\launcher\causeway.exe, or the exe in
/// <root> itself), the folder picked on the first start (root.txt), then C:\GTA6 when it holds
/// one. Each one only when it really is a Causeway folder; none of them: `found` is false.
pub fn find_root(exe: Option<&Path>, root_txt: Option<&str>) -> Option<PathBuf> {
    let dir = exe.and_then(Path::parent);
    let beside = [dir.and_then(Path::parent), dir].into_iter().flatten().map(Path::to_owned).find(|r| is_root(r));
    beside
        .or_else(|| root_txt.and_then(root_from_file))
        .or_else(|| Some(PathBuf::from(r"C:\GTA6")).filter(|r| is_root(r)))
}

impl Paths {
    /// See `find_root`. Nothing found: the paths of the first candidate, with `found` false, so
    /// nothing is read or written until the player picks the folder.
    pub fn discover() -> Paths {
        let exe = std::env::current_exe().ok();
        let root_txt = root_file().and_then(|f| fs::read_to_string(f).ok());
        let root = find_root(exe.as_deref(), root_txt.as_deref());
        let found = root.is_some();
        let fallback = exe.as_deref().and_then(Path::parent).and_then(Path::parent).map(Path::to_owned).unwrap_or_else(|| PathBuf::from(r"C:\GTA6"));
        let mut paths = Paths::at(root.unwrap_or(fallback));
        paths.found = found;
        // for trying things out: another choices file, so the real launcher.json is not touched
        if let Some(state) = std::env::var_os("CAUSEWAY_STATE").filter(|s| !s.is_empty()) {
            paths.state = PathBuf::from(state);
        }
        paths
    }

    pub fn at(root: PathBuf) -> Paths {
        let play = root.join("play");
        let bin = play.join("bin");
        let (script, exe) = layout_of(&bin).unwrap_or(LAYOUTS[1]);
        Paths {
            found: layout_of(&bin).is_some(),
            src: bin.join(script),
            run: bin.join("_launcher-run.ps1"),
            options: play.join("options.ini"),
            state: root.join("launcher").join("launcher.json"),
            exe: bin.join(exe),
            log: play.join("logs").join("play.log"),
            logs: play.join("logs"),
            bin,
            play,
            root,
        }
    }

    /// The daily script, read fresh every time: another session edits it at any time.
    pub fn read_daily(&self) -> Result<Daily> {
        let bytes = fs::read(&self.src).with_context(|| format!("Reading {}", self.src.display()))?;
        let mut daily = Daily::parse(&model::decode(&bytes));
        // A custom play folder can have a newer layer than its script.
        // The same build check guards the preview, a save and the run copy.
        daily.layer = crate::update::layer_version_of(&build_name_cached(self)).unwrap_or(0);
        Ok(daily)
    }

    pub fn load_state(&self, daily: &Daily) -> State {
        self.load_state_noted(daily).0
    }

    /// The choices to change and save: refused when launcher.json is there but can not be read
    /// right now (antivirus, a sync client), so a save never replaces it with one change and no
    /// profiles.
    pub fn load_state_for_edit(&self, daily: &Daily) -> Result<State> {
        match fs::read(&self.state) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                bail!("launcher.json can't be read right now, so nothing was changed. Try again in a moment")
            }
            _ => Ok(self.load_state(daily)),
        }
    }

    /// The choices, and a one-line note when launcher.json was damaged and a fallback was used.
    pub fn load_state_noted(&self, daily: &Daily) -> (State, Option<String>) {
        let (mut s, note) = self.read_state_file();
        s.prune(daily);
        (s, note)
    }

    /// launcher.json as it is on disk. A damaged file falls back to launcher.json.bak (the copy
    /// before the last save), then to no choices; either way the note says so. A missing file is
    /// a first start: no choices, no note. Nothing is written here.
    pub fn read_state_file(&self) -> (State, Option<String>) {
        let text = match fs::read(&self.state) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (State::default(), None),
            Err(_) => return (State::default(), Some("Could not read launcher.json. Your choices are back to daily for now.".to_owned())),
        };
        if let Some(s) = State::parse_json(&text) {
            return (s, None);
        }
        let bak = fs::read_to_string(state_sibling(&self.state, ".bak")).ok().and_then(|t| State::parse_json(&t));
        match bak {
            Some(s) => (s, Some("launcher.json was damaged. The copy from before the last save is back.".to_owned())),
            None => (State::default(), Some("launcher.json was damaged and had no good copy. Your choices are back to daily.".to_owned())),
        }
    }

    /// Writes launcher.json safely: the new text goes to launcher.json.tmp first and is renamed
    /// over the old file, so a crash mid-write never leaves half a file. The old file, when it
    /// still reads as JSON, is kept as launcher.json.bak (one copy). Unreadable bytes are
    /// preserved first as launcher.json.unreadable[.N] so a save never loses the user's data.
    pub fn save_state(&self, state: &State) -> Result<()> {
        if let Some(dir) = self.state.parent() {
            fs::create_dir_all(dir)?;
        }
        let existing = read_existing_state(&self.state)?;
        if let Some(bytes) = &existing {
            let parseable = std::str::from_utf8(bytes).ok().and_then(State::parse_json).is_some();
            if !parseable {
                backup_unreadable_state(&self.state, bytes)?;
            }
        }
        let tmp = state_sibling(&self.state, ".tmp");
        let bak = state_sibling(&self.state, ".bak");
        {
            use std::io::Write;
            let mut f = fs::File::create(&tmp).with_context(|| format!("Writing {}", tmp.display()))?;
            f.write_all(state.to_json().as_bytes()).with_context(|| format!("Writing {}", tmp.display()))?;
            f.sync_all().with_context(|| format!("Writing {}", tmp.display()))?;
        }
        // a damaged launcher.json is not kept: it would push out the last good copy
        if let Some(bytes) = &existing
            && std::str::from_utf8(bytes).ok().and_then(State::parse_json).is_some()
        {
            let _ = fs::copy(&self.state, &bak);
        }
        fs::rename(&tmp, &self.state).with_context(|| format!("Writing {}", self.state.display()))
    }

    pub fn frame_rate(&self) -> String {
        model::frame_rate(&fs::read_to_string(&self.options).unwrap_or_default())
    }

    pub fn set_reviewed_frame_rate(&self, fps: u32, expected: Option<&str>) -> Result<()> {
        crate::profiles::set_cap(self, fps, expected)
    }

    /// The daily script's file name: launch.ps1 or launch-200-fix.ps1.
    pub fn script_name(&self) -> String {
        self.src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// The game exe's file name: larp.exe or larp-200-fix.exe.
    pub fn exe_name(&self) -> String {
        self.exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// The exe's name without .exe: larp or larp-200-fix. Kept builds are `<stem>-<build>.exe`.
    pub fn exe_stem(&self) -> String {
        self.exe.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// Writes the run copy from the daily script and the choices; returns the changed lines.
    pub fn write_run(&self, daily: &Daily, state: &State) -> Result<Vec<String>> {
        self.write_start(daily, state, false)
    }

    fn write_start(&self, daily: &Daily, state: &State, solo: bool) -> Result<Vec<String>> {
        let (mut lines, mut changed) = model::rewrite(daily, state);
        crate::f10::upgrade_run(&mut lines, daily, state);
        if !solo {
            crate::mfg_unlocker::inject_launch_env(&self.play, &mut lines);
        }
        // variable weather (solo only): one line after the multiplayer step, this run only
        if !solo && let Some(line) = crate::varweather::apply(self, daily, state, &mut lines)? {
            changed.push(line);
        }
        if self.script_name() == "launch-200-fix.ps1"
            && let Ok(helper) = fs::read_to_string(self.bin.join("multiplayer.ps1"))
        {
            finish_legacy_invites(&mut lines, &helper);
        }
        if solo {
            lines = solo_script(&lines)?;
        }
        let head = format!(
            "# generated by causeway ({}) at {} from {}. edit that one, not this.",
            self.root.join("launcher").display(),
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            self.script_name()
        );
        fs::write(&self.run, model::encode_run(&head, &lines))
            .with_context(|| format!("Writing {}", self.run.display()))?;
        Ok(changed)
    }

    /// The source's mtime and size: the window reloads the switches when it changes.
    pub fn src_stamp(&self) -> String {
        match fs::metadata(&self.src) {
            Ok(m) => format!("{}:{}", nanos(m.modified().ok()), m.len()),
            Err(_) => "missing".to_owned(),
        }
    }
}

/// A custom source survives a launcher update. Wrap only its known two-line
/// process launch and wait, and only when the installed helper accepts EndJoin.
/// New scripts already do this. Unrecognized scripts still get next-start
/// recovery in the helper. Never edit the user's launch script.
fn finish_legacy_invites(lines: &mut Vec<String>, helper: &str) {
    if !helper.lines().any(|line| line.starts_with("param(") && line.contains("[switch]$EndJoin"))
        || lines.iter().any(|line| line.contains("-EndJoin"))
        || !lines.iter().any(|line| line.contains("$coopServer = & (Join-Path $bin 'multiplayer.ps1') -Bin $bin -Title $title"))
    {
        return;
    }
    let mut spans = lines.windows(5).enumerate().filter(|(_, w)| {
        w[0] == "$p = Start-Process -FilePath (Join-Path $bin 'larp-200-fix.exe') -ArgumentList $args_ -NoNewWindow -PassThru `"
            && w[1].trim() == r#"-RedirectStandardOutput $log -RedirectStandardError "$log.err""#
            && w[2] == "$null = $p.Handle"
            && w[3] == "$p.WaitForExit()"
            && w[4].starts_with("if ($coopServer) { Stop-Process -Id $coopServer.Id -Force -ErrorAction SilentlyContinue }")
    });
    let Some((start, _)) = spans.next() else { return };
    if spans.next().is_some() {
        return;
    }
    lines.insert(start + 5, "    if ($env:LARP_COOP_MODE) { try { & (Join-Path $bin 'multiplayer.ps1') -Bin $bin -EndJoin } catch { Write-Warning 'Co-op preferences will be restored on the next start.' } }".into());
    lines.insert(start + 6, "}".into());
    lines.insert(start + 4, "} finally {".into());
    lines.insert(start, "try {".into());
}

/// launcher.json -> launcher.json.tmp or launcher.json.bak, next to it
fn state_sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

fn nanos(t: Option<SystemTime>) -> u128 {
    t.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0)
}

fn cmd_exe() -> PathBuf {
    std::env::var_os("ComSpec")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32\cmd.exe"))
}

/// The game is up: any process named larp* or game_scarlett*.
#[cfg(windows)]
pub fn game_running() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
                // exact game exe names: test binaries such as larp_gpu-*.exe and
                // helper tools must not read as "the game runs" and block updates
                if name == "larp.exe" || name == "larp-200-fix.exe" || name.starts_with("game_scarlett") {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

/// Play. The in-game causeway tab can ask for the next start (`next_start = safe` or `tested` in
/// the game's settings.ini): safe gets the safe start's switches, tested the daily script with no
/// choices, for this run only. The line is set back to `default` when the game starts.
pub fn launch(paths: &Paths) -> Result<()> {
    let mode = next_start(paths);
    launch_with(paths, |d, s| start_tweaks(mode.as_deref(), d, s))?;
    if mode.is_some() {
        let _ = set_next_start(paths, "default");
    }
    Ok(())
}

/// Safe start from the launcher's menu: the same `next_start = safe` line the game's tab writes,
/// then play. Without a settings.ini the tweaks go straight into the run copy.
pub fn launch_safe(paths: &Paths) -> Result<()> {
    if set_next_start(paths, "safe").is_ok() && next_start(paths).as_deref() == Some("safe") {
        return launch(paths);
    }
    launch_with(paths, safe_tweaks)
}

/// The run copy's choices for a start mode: "safe", "tested" or none (the choices as they are).
pub fn start_tweaks(mode: Option<&str>, daily: &Daily, state: &mut State) {
    match mode {
        Some("safe") => safe_tweaks(daily, state),
        Some("solo") => solo_tweaks(daily, state),
        Some("tested") => state.overrides.clear(),
        _ => {}
    }
}

fn solo_tweaks(daily: &Daily, state: &mut State) {
    for (key, value) in [("LARP_NATIVE_MODS", "0"), ("LARP_COOP", "off"), ("LARP_VISE", "0"), ("LARP_MODS_ONLY", "0")] {
        if daily.contains(key) {
            state.set(daily, key, true, Some(format!("\"{value}\"")));
        }
    }
    crate::varweather::set_chosen(state, false);
}

/// Omit the co-op helper (including settings.ini fallbacks) and block both
/// loaders immediately before spawn, including on older scripts without a
/// VISE switch. This leaves GPU add-ons such as VI-Ultrawide untouched.
fn solo_script(lines: &[String]) -> Result<Vec<String>> {
    let cut = lines.iter().position(|l| l.trim_start().starts_with("$p = Start-Process -FilePath (Join-Path $bin 'larp"))
        .context("This custom script has no recognized game start. No changes were made.")?;
    let prefix = &lines[..cut];
    let markers = prefix.iter().filter_map(|s| match s.trim() {
        "# causeway: multiplayer-start" => Some(true),
        "# causeway: multiplayer-end" => Some(false),
        _ => None,
    }).collect::<Vec<_>>();
    if !markers.is_empty() && markers != [true, false] {
        bail!("This script has an incomplete multiplayer section. No changes were made.");
    }
    let mut out = crate::precompile::without_coop_step(prefix);
    out.extend([
        "# Causeway solo start for this run only".into(),
        "$env:LARP_NATIVE_MODS = '0'".into(),
        "$env:LARP_MODS_ONLY = '0'".into(),
        "$env:LARP_COOP = 'off'".into(),
        "$env:LARP_VISE = '0'".into(),
        "Remove-Item -Path 'env:LARP_COOP_MODE', 'env:LARP_COOP_INVITE', 'env:LARP_COOP_SERVER_LOG', 'env:LARP_MODS' -ErrorAction SilentlyContinue".into(),
    ]);
    out.extend_from_slice(&lines[cut..]);
    Ok(out)
}

/// The game's settings.ini: the newest play\data\<title>\settings.ini.
pub fn game_settings_ini(paths: &Paths) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let data = paths.play.join("data");
    if !crate::ini_edit::plain(&data)?.is_dir() { return None; }
    for e in fs::read_dir(data).ok()?.flatten() {
        if !crate::ini_edit::plain(&e.path()).is_some_and(|m| m.is_dir()) { continue; }
        let ini = e.path().join("settings.ini");
        let Some(meta) = crate::ini_edit::plain(&ini).filter(|m| m.is_file()) else { continue };
        let Ok(t) = meta.modified() else { continue };
        if best.as_ref().is_none_or(|(b, other)| t > *b ||
            t == *b && ini.as_os_str().to_string_lossy().to_lowercase() < other.as_os_str().to_string_lossy().to_lowercase()) {
            best = Some((t, ini));
        }
    }
    best.map(|(_, p)| p)
}

static NEXT_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?mi)^([ \t]*next_start[ \t]*=[ \t]*)([A-Za-z]*)").unwrap());

/// "safe" or "tested" when settings.ini asks for it; None for default, other words or no file.
pub fn next_start_in(text: &str) -> Option<String> {
    let v = NEXT_RX.captures(text)?.get(2)?.as_str().to_ascii_lowercase();
    matches!(v.as_str(), "safe" | "tested").then_some(v)
}

/// settings.ini with the next_start line's word replaced (the rest byte for byte), or the line
/// added at the end when there is none.
pub fn with_next_start(text: &str, word: &str) -> String {
    if let Some(m) = NEXT_RX.captures(text).and_then(|c| c.get(2)) {
        return format!("{}{}{}", &text[..m.start()], word, &text[m.end()..]);
    }
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let sep = if text.is_empty() || text.ends_with('\n') { "" } else { nl };
    format!("{text}{sep}next_start = {word}{nl}")
}

/// The game's settings.ini rows that drop a launch script variable (launch.ps1 `$rowVars`),
/// kept verbatim and in the same order as the script's table.
pub const ROW_VARS: &[(&str, &str)] = &[
    ("resolution", "LARP_RESOLUTION"),
    ("frame_rate", "LARP_FRAME_RATE"),
    ("upscaler", "LARP_UPSCALER"),
    ("upscaler_mode", "LARP_UPSCALER_SCALE"),
    ("upscaler_sharpening", "LARP_SHARPENING"),
    ("frame_generation", "LARP_FRAME_GENERATION"),
    ("frame_generator", "LARP_FRAME_GENERATOR"),
    ("fullscreen", "LARP_FULLSCREEN"),
    ("mfg_unlocker", "LARP_MFG_UNLOCKER_SETTING"),
    ("keyboard_prompts", "LARP_KEY_PROMPTS"),
    ("ds_haptics", "LARP_DS_HAPTICS"),
    ("ds_bt_buffer", "LARP_DS_BT_BUFFER_MS"),
    ("haptics_gain", "LARP_HAPTICS_GAIN_DB"),
    ("ds_trigger_rumble", "LARP_DS_TRIGGER_RUMBLE"),
    ("pad_rumble", "LARP_RUMBLE"),
    ("vehicle_camera", "LARP_VEHICLE_AUTO_CENTER"),
    ("ray_tracing", "LARP_RAY_TRACING"),
    ("graphics", "LARP_GRAPHICS"),
    ("reflex", "LARP_REFLEX"),
    ("texture_detail", "LARP_TEXTURE_DETAIL"),
    ("first_person", "LARP_FIRST_PERSON"),
    ("first_person_fov", "LARP_FIRST_PERSON_FOV"),
    ("ultrawide_hud", "LARP_ULTRAWIDE_HUD"),
    ("exit_game", "LARP_EXIT_GAME"),
    ("pad_hides_cursor", "LARP_PAD_HIDES_CURSOR"),
    ("display_mode", "LARP_WINDOW_MODE"),
    ("panel_key", "LARP_PANEL_KEY"),
];

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IniShadow {
    /// the row name as launch.ps1's table has it (lowercase)
    pub row: String,
    /// the launch script environment variable the row drops
    pub var: String,
    /// the value in settings.ini, without surrounding quotes or a trailing comment
    pub ini_value: String,
    /// what the launcher's choices give this run; None: the launcher sets nothing (line off or unknown)
    pub launcher_val: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IniShadows {
    /// the settings.ini file name only ("" when there is none)
    pub path: String,
    /// A revision covering the selected file and all of its contents.
    pub stamp: String,
    pub rows: Vec<IniShadow>,
    pub can_undo: bool,
    pub editable: bool,
    /// keys this launcher does not know (read-only audit, see IniAudit)
    pub unknown_keys: Vec<String>,
    /// non-default risky [untested] texture/VRAM keys, canonical (new) spelling
    pub risky_untested: Vec<String>,
    /// recognised non-Picture keys set to a non-default value
    pub untested_count: usize,
}

/// Picture-page keys of crates/larp-game/src/settings.rs (Page::Picture), pinned by
/// known_keys_mirror_settings_rs. Duplicated here because the launcher workspace has no
/// larp-game dependency; the drift test is the honest keeper, like row_vars_mirror_launch_ps1.
pub const KNOWN_PICTURE: &[&str] = &[
    "resolution", "frame_rate", "upscaler", "upscaler_mode", "upscaler_sharpening", "frame_generation",
    "frame_generator", "frame_warp", "fullscreen", "mfg_unlocker", "keyboard_prompts", "ds_lightbar",
    "ds_haptics", "ds_bt_buffer", "haptics_gain", "ds_trigger_rumble", "pad_rumble", "mouse_speed", "mouse_aim_speed",
    "vehicle_camera", "ray_tracing",
    "graphics", "reflex", "texture_detail", "first_person", "first_person_fov", "exposure",
    "ultrawide_hud", "exit_game", "pad_hides_cursor", "scaling_mode", "taa", "motion_blur",
    "motion_blur_limit", "motion_blur_scale", "gamma", "sync_interval", "display_mode", "panel_key",
];

/// Untested-page keys of the same file (its untested("...") calls), pinned by the drift test.
/// Causeway spellings are the old names: this build has no RENAMED_KEYS of its own.
pub const KNOWN_UNTESTED: &[&str] = &[
    "desired_fps", "directional_shadow_quality", "global_illumination_quality", "graphics_quality_preset",
    "lighting_quality", "local_shadow_quality", "mirror_quality", "particle_quality", "reflection_quality",
    "subsurface_scatter_quality", "tessellation", "texture_quality", "volumetrics_quality", "water_quality",
    "async_compute_enabled", "alpha_transmission", "bvh_quality", "damage_models_enabled", "decal_quality",
    "decoration_resolution_shift", "deepsurface_quality", "directional_screen_space_shadow_quality",
    "fur_display_quality", "grass_lod", "hair_gpu_memory_budget", "hair_simulation_quality", "lod_scale",
    "tex_lod_scale_global", "tex_lod_scale_mat_high", "tex_lod_scale_mat_med", "tex_lod_scale_mat_low",
    "tex_lod_scale_buildings", "tex_lod_scale_objects", "tex_lod_scale_hd", "tex_lod_scale_orphan_hd",
    "tex_lod_scale_lod", "tex_lod_scale_slod1", "tex_lod_scale_slod2", "tex_lod_scale_slod3",
    "tex_lod_scale_slod4", "small_cull_threshold", "max_tex_upgrades_per_frame", "texture_streaming_quality",
    "lens_flares_screen_res_div_exponent", "ped_max_texture_quality", "ped_prop_max_texture_quality",
    "pom_quality", "rt_directional_shadows", "rt_local_shadows", "rt_lod_light_shadows", "rt_dynamic_shadows",
    "shadow_alpha_shadow_quality", "shadow_alpha_tinted_shadows", "shadow_grass_shadows", "shadow_long_shadows",
    "shadow_particle_shadows", "shadow_soft_shadows", "sharpen_intensity", "ssro_sample_count",
    "transfer_queues_enabled", "tree_quality", "tree_tessellation_enabled", "imposter_quality",
    "vehicle_lod_bias", "vehicle_max_texture_quality", "vehicle_hd_count", "volumetrics_lighting_quality",
    "volumetrics_raymarch_resolution_unclamped", "water_lighting_quality", "water_reflection_res_x",
    "water_reflection_res_y", "water_reflection_ssr", "water_simulation_quality", "water_surface_wave_sim_quality",
    "water_tessellation_quality", "weapon_max_texture_quality", "world_height_shadow_quality", "map_msaa",
    "vrs_enabled", "timecycle_quality", "manual_mip_bias",
];

/// Legend's renamed keys (old, current), translated onto Causeway spellings: a key is recognised
/// on either side and its canonical form is the current (new) spelling (from Legend cce8ac1
/// settings guard). Pinned by the drift test: every old side is a Causeway untested key.
pub const RENAMED_OLD_TO_NEW: &[(&str, &str)] = &[
    ("lod_scale", "object_detail_distance"),
    ("tex_lod_scale_global", "texture_distance_all"),
    ("tex_lod_scale_mat_high", "texture_distance_high_mat"),
    ("tex_lod_scale_mat_med", "texture_distance_medium_mat"),
    ("tex_lod_scale_mat_low", "texture_distance_low_mat"),
    ("tex_lod_scale_buildings", "texture_distance_buildings"),
    ("tex_lod_scale_objects", "texture_distance_objects"),
    ("tex_lod_scale_hd", "texture_distance_hd_models"),
    ("tex_lod_scale_orphan_hd", "texture_distance_lone_hd"),
    ("tex_lod_scale_lod", "texture_distance_distant"),
    ("tex_lod_scale_slod1", "texture_distance_far_1"),
    ("tex_lod_scale_slod2", "texture_distance_far_2"),
    ("tex_lod_scale_slod3", "texture_distance_far_3"),
    ("tex_lod_scale_slod4", "texture_distance_far_4"),
    ("max_tex_upgrades_per_frame", "texture_upgrades_a_frame"),
    ("decoration_resolution_shift", "decoration_texture_shift"),
    ("manual_mip_bias", "texture_level_bias"),
    ("ped_max_texture_quality", "people_texture_limit"),
    ("ped_prop_max_texture_quality", "people_props_texture_limit"),
    ("vehicle_max_texture_quality", "vehicle_texture_limit"),
    ("weapon_max_texture_quality", "weapon_texture_limit"),
];

/// Keys the layer or launcher owns in settings.ini: recognised everywhere, never counted and
/// never flagged. The six extras of crates/larp-hle/src/settings/extras.rs, Legend's [layer]
/// keys (allowlisting only suppresses a notice; this launcher never writes them), and the
/// title-owned words language and volume (each its own entry so deleting one is a one-line
/// change). The stream and card budgets are deliberately absent: the layer reads them from
/// play/options.ini through launch.ps1, never from settings.ini, where they would be dead.
pub const LAUNCHER_OWNED: &[&str] = &[
    "multiplayer", "coop", "next_start", "perf_panel", "support_zip", "copy_invite",
    "pipeline_cache_dir", "keep_graphics_pipelines", "audio_buffer", "audio_reverb",
    "language", "volume",
];

/// Canonical (new) spellings of the risky [untested] keys (from Legend cce8ac1 settings guard):
/// texture/VRAM overrides that can destabilise an 8 GB card. The texture_distance_* prefix is
/// the other half of the rule (see ini_audit_in).
pub const RISKY_UNTESTED_CANONICAL: &[&str] = &[
    "people_texture_limit", "people_props_texture_limit", "vehicle_texture_limit", "weapon_texture_limit",
    "texture_quality", "texture_streaming_quality", "texture_level_bias", "texture_upgrades_a_frame",
    "decoration_texture_shift", "deepsurface_quality", "hair_gpu_memory_budget", "bvh_quality",
    "rt_dynamic_shadows", "rt_local_shadows", "rt_directional_shadows", "rt_lod_light_shadows",
    "vehicle_hd_count",
];

/// Read-only audit of settings.ini against the known-key tables: what this launcher does not
/// know, and which risky [untested] overrides ride along. Pure: it writes nothing, ever.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IniAudit {
    pub unknown_keys: Vec<String>,
    /// non-default risky keys, canonical (new) spelling
    pub risky_untested: Vec<String>,
    /// all recognised non-Picture keys set to a non-default value
    pub untested_count: usize,
}

impl IniAudit {
    /// Unknown keys on any card, risky overrides only where the caller says the card is small
    /// (the VRAM gate lives in the frontend, never in a snapshot), or a bulk dump of overrides.
    #[allow(dead_code)] // the snapshot carries the fields; the frontend applies this gate with its cached VRAM reading
    pub fn needs_attention(&self, low_vram: bool) -> bool {
        !self.unknown_keys.is_empty() || (low_vram && !self.risky_untested.is_empty()) || self.untested_count >= 10
    }
}

/// The canonical (new) spelling of a key, lowercased: an old renamed key maps to its new name.
fn canonical_key(lower_key: &str) -> String {
    RENAMED_OLD_TO_NEW
        .iter()
        .find(|(old, _)| *old == lower_key)
        .map(|(_, new)| (*new).to_owned())
        .unwrap_or_else(|| lower_key.to_owned())
}

/// Whether a canonical key is one of the risky texture/VRAM overrides.
fn is_risky_canonical(canonical: &str) -> bool {
    canonical.starts_with("texture_distance_") || RISKY_UNTESTED_CANONICAL.contains(&canonical)
}

/// Pure, section-blind scan (same parsing as ini_shadows_in): case-insensitive keys, last
/// occurrence wins (a trailing "default" clears a flag), quotes and trailing comments forgiven.
/// Picture-page and launcher-owned keys never count; a key is recognised on either side of
/// RENAMED_OLD_TO_NEW.
pub fn ini_audit_in(text: &str) -> IniAudit {
    // canonical lowercased key -> (as written, non-default?)
    let mut seen: Vec<(String, String, bool)> = Vec::new();
    for line in model::split_lines(text) {
        let Some(a) = parse_row_assignment(&line) else { continue };
        let lower = a.key.to_ascii_lowercase();
        let canonical = canonical_key(&lower);
        let val = unquote_trim(a.raw_value);
        let non_default = !val.is_empty() && !val.eq_ignore_ascii_case("default");
        match seen.iter_mut().find(|(c, _, _)| *c == canonical) {
            Some(slot) => {
                slot.1 = a.key.to_owned();
                slot.2 = non_default;
            }
            None => seen.push((canonical, a.key.to_owned(), non_default)),
        }
    }
    let mut audit = IniAudit::default();
    for (canonical, written, non_default) in &seen {
        if LAUNCHER_OWNED.contains(&canonical.as_str()) {
            continue;
        }
        let is_untested = KNOWN_UNTESTED.contains(&canonical.as_str())
            || RENAMED_OLD_TO_NEW.iter().any(|(old, new)| new == canonical && KNOWN_UNTESTED.contains(old));
        let is_picture = KNOWN_PICTURE.contains(&canonical.as_str());
        if !is_untested && !is_picture {
            audit.unknown_keys.push(written.to_owned());
            continue;
        }
        if is_picture || !non_default {
            continue;
        }
        audit.untested_count += 1;
        if is_risky_canonical(canonical) {
            audit.risky_untested.push(canonical.to_owned());
        }
    }
    audit
}

/// One `key = value` assignment of a settings.ini line: the key as written and the byte span of
/// its value (quotes included, trailing whitespace and ; / # comment left out).
pub(crate) struct RowAssign<'a> {
    pub(crate) key: &'a str,
    pub(crate) raw_value: &'a str,
    pub(crate) value_start: usize,
    pub(crate) value_end: usize,
}

pub(crate) fn parse_row_assignment(line: &str) -> Option<RowAssign<'_>> {
    let b = line.as_bytes();
    let mut i = 0;
    // a BOM may sit before the first key (rig.rs coop_crash strips it the same way)
    if line.starts_with('\u{feff}') {
        i = '\u{feff}'.len_utf8();
    }
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    let key_start = i;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
        i += 1;
    }
    if i == key_start {
        return None;
    }
    let key = &line[key_start..i];
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if i >= b.len() || b[i] != b'=' {
        return None;
    }
    i += 1;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    let value_start = i;
    let value_end;
    if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
        let quote = b[i];
        i += 1;
        while i < b.len() && b[i] != quote {
            i += 1;
        }
        if i < b.len() {
            i += 1;
        }
        value_end = i;
    } else {
        while i < b.len() && b[i] != b';' && b[i] != b'#' {
            i += 1;
        }
        let mut end = i;
        while end > value_start && (b[end - 1] == b' ' || b[end - 1] == b'\t') {
            end -= 1;
        }
        value_end = end;
    }
    Some(RowAssign { key, raw_value: &line[value_start..value_end], value_start, value_end })
}

pub(crate) fn unquote_trim(raw: &str) -> String {
    let t = raw.trim();
    let t = t
        .strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .or_else(|| t.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')))
        .unwrap_or(t);
    t.trim().to_owned()
}

/// The settings.ini rows that differ from "default", in file order, duplicates last-wins:
/// (row name as ROW_VARS has it, value without quotes or trailing comment). Rows that are not
/// in ROW_VARS, and "default" (any case, quoted or not), are left out.
#[cfg(test)]
pub fn ini_shadows_in(text: &str) -> Vec<(String, String)> {
    ini_shadows_with(text, true)
}

pub(crate) fn ini_shadows_with(text: &str, last: bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in model::split_lines(text) {
        let Some(a) = parse_row_assignment(&line) else { continue };
        let Some(&(row, _)) = ROW_VARS.iter().find(|(r, _)| r.eq_ignore_ascii_case(a.key)) else { continue };
        let val = unquote_trim(a.raw_value);
        if val.is_empty() || val.eq_ignore_ascii_case("default") {
            if last && !val.is_empty() {
                out.retain(|(key, _)| key != row);
            }
            continue;
        }
        match out.iter_mut().find(|(r, _)| r == row) {
            Some(slot) => slot.1 = val,
            None => out.push((row.to_owned(), val)),
        }
    }
    out
}

/// settings.ini with the value of EVERY occurrence of the given rows set to "default": the key,
/// quotes, spacing, trailing comment, BOM and line endings elsewhere are kept byte for byte.
pub fn with_rows_default(text: &str, rows: &[&str]) -> String {
    let low: Vec<String> = rows.iter().map(|r| r.to_ascii_lowercase()).collect();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find(['\r', '\n']).unwrap_or(rest.len());
        let line = &rest[..end];
        let eol_len = if rest[end..].starts_with("\r\n") {
            2
        } else if end < rest.len() {
            1
        } else {
            0
        };
        match parse_row_assignment(line) {
            Some(a) if low.iter().any(|r| r.eq_ignore_ascii_case(a.key)) => {
                out.push_str(&line[..a.value_start]);
                out.push_str("default");
                out.push_str(&line[a.value_end..]);
            }
            _ => out.push_str(line),
        }
        out.push_str(&rest[end..end + eol_len]);
        rest = &rest[end + eol_len..];
    }
    out
}

fn ini_stamp(meta: &fs::Metadata) -> String {
    format!("{}:{}", nanos(meta.modified().ok()), meta.len())
}

/// The newest settings.ini's rows that override the launcher's switches, with what the launcher
/// would set for each. No file or unreadable: empty rows, no banner.
pub fn ini_shadows(paths: &Paths, daily: &Daily, state: &State) -> IniShadows {
    let Ok(doc) = crate::ini_edit::current(paths) else { return IniShadows::default() };
    let path = "settings.ini".to_owned();
    let stamp = doc.stamp;
    let text = doc.text;
    let audit = ini_audit_in(&text);
    let editable = crate::f10::supported(daily, state);
    let launcher_wins = crate::f10::launcher_wins(daily, state);
    let rows = ini_shadows_with(&text, editable)
        .into_iter()
        .filter_map(|(row, ini_value)| {
            let var = ROW_VARS.iter().find(|(r, _)| *r == row).map(|(_, v)| (*v).to_owned())?;
            let launcher_val = state.effective(daily, &var).filter(|v| v.on).map(|v| v.val);
            if launcher_wins && launcher_val.is_some() { return None; }
            Some(IniShadow { row, var, ini_value, launcher_val })
        })
        .collect();
    IniShadows {
        path,
        stamp,
        rows,
        can_undo: false,
        editable,
        unknown_keys: audit.unknown_keys,
        risky_untested: audit.risky_untested,
        untested_count: audit.untested_count,
    }
}


pub fn next_start(paths: &Paths) -> Option<String> {
    let ini = game_settings_ini(paths)?;
    next_start_in(&fs::read_to_string(ini).ok()?)
}

/// Writes the word into settings.ini: read, replace that one line, write .tmp, rename.
pub fn set_next_start(paths: &Paths, word: &str) -> Result<()> {
    let Some(ini) = game_settings_ini(paths) else { bail!("No settings.ini of the game yet") };
    let text = fs::read_to_string(&ini).with_context(|| format!("Reading {}", ini.display()))?;
    // the stamp of the file as read: re-checked just before the rename (no stamp arrives with the word)
    let stamp = ini_stamp(&fs::metadata(&ini).with_context(|| format!("Reading {}", ini.display()))?);
    let new = with_next_start(&text, word);
    if new == text {
        return Ok(());
    }
    let tmp = state_sibling(&ini, ".tmp");
    {
        use std::io::Write;
        let mut f = fs::File::create(&tmp).with_context(|| format!("Writing {}", tmp.display()))?;
        f.write_all(new.as_bytes()).with_context(|| format!("Writing {}", tmp.display()))?;
        f.sync_all().with_context(|| format!("Writing {}", tmp.display()))?;
    }
    let prepared = fs::read_to_string(&tmp).with_context(|| format!("Reading {}", tmp.display()))?;
    if prepared != new {
        let _ = fs::remove_file(&tmp);
        bail!("Writing {} did not match what was prepared, so it was not changed", ini.display());
    }
    let meta = fs::metadata(&ini).with_context(|| format!("Reading {}", ini.display()))?;
    if ini_stamp(&meta) != stamp {
        let _ = fs::remove_file(&tmp);
        bail!("settings.ini changed since this was shown. Open the page again and check the rows");
    }
    fs::rename(&tmp, &ini).with_context(|| format!("Writing {}", ini.display()))
}

#[derive(Debug, Serialize)]
pub struct CoopCrash {
    pub minutes: u64,
    pub line: String,
}

/// play\coop-crash.txt when a co-op game ended with an error less than 15 minutes ago.
pub fn coop_crash(paths: &Paths) -> Option<CoopCrash> {
    let path = paths.play.join("coop-crash.txt");
    let meta = fs::metadata(&path).ok()?;
    if meta.len() > 4096 {
        return None;
    }
    let age = meta.modified().ok()?.elapsed().ok()?.as_secs();
    if age > 15 * 60 {
        return None;
    }
    let text = fs::read_to_string(&path).unwrap_or_default();
    let line = text.trim_start_matches('\u{feff}').lines().next().unwrap_or("").trim().chars().take(120).collect();
    Some(CoopCrash { minutes: age / 60, line })
}

/// "rejoin": the same co-op choice, the crash note renamed so it is not offered again.
pub fn launch_rejoin(paths: &Paths) -> Result<()> {
    let path = paths.play.join("coop-crash.txt");
    if path.is_file() {
        let _ = fs::rename(&path, paths.play.join("coop-crash.used.txt"));
    }
    launch(paths)
}

pub fn safe_tweaks(daily: &Daily, state: &mut State) {
    state.series_s = true;
    state.set(daily, "LARP_FRAME_GENERATION", false, None);
    // Copy slabs and one maker are the extras pack's must-be-zero experiments (the layer
    // default is off for both; launch.ps1 turns them on). A crash whose first error is one
    // of their counters must be A/B-able by the safe start the advice button offers.
    if daily.contains("LARP_COPY_SLABS") {
        state.set(daily, "LARP_COPY_SLABS", false, None);
    }
    if daily.contains("LARP_ONE_MAKER") {
        state.set(daily, "LARP_ONE_MAKER", false, None);
    }
    if let Some(sw) = daily.get("LARP_STREAMLINE_DIR") {
        // frame generation is streamline: its "no-streamline" line (or the value the release
        // shape's guarded line takes, substituted inside the guard) turns it off entirely
        let none = sw
            .lines
            .iter()
            .find(|l| l.val.trim_end_matches(['\'', '"']).to_lowercase().ends_with("no-streamline"))
            .map(|l| l.val.clone())
            .unwrap_or_else(|| "Join-Path $bin 'no-streamline'".into());
        state.set(daily, "LARP_FRAME_GENERATOR", false, None);
        state.set(daily, "LARP_STREAMLINE_DIR", true, Some(none));
    }
    if daily.contains("LARP_RT_PRESET") {
        state.set(daily, "LARP_RT_PRESET", true, Some("\"fast\"".to_owned()));
    }
}

/* ---- redacted per-launch system log (play\logs\system-YYYYMMDD-HHMMSS.log) ---- */

/// Newest system logs kept; older ones are pruned at the next launch.
pub const SYSTEM_LOG_KEEP: usize = 20;
/// Hard cap on one system log file, in bytes.
pub const SYSTEM_LOG_MAX_BYTES: usize = 8192;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemLogInfo {
    pub stamp: String,
    pub os_build: String,
    pub gpu_name: String,
    pub gpu_driver: String,
    pub gpu_driver_date: String,
    pub cpu_name: String,
    pub cores: u32,
    pub logical: u32,
    pub ram_gb: u64,
    pub ram_configured_mts: u32,
    pub ram_rated_mts: u32,
    pub launcher_version: String,
    pub layer_build: String,
    pub console: String,
    pub show_console: bool,
    pub options: Vec<(String, String)>,
}

/// One value, safe for the log: single line, no path-like or invite-like token, bounded.
/// The builder only ever feeds hardware names, versions and curated option words here;
/// this is the second wall, so a stray path or code token becomes <hidden>.
fn clean_system_value(value: &str) -> String {
    let mut out = String::new();
    for tok in value.split_whitespace() {
        if out.len() >= 96 { break; }
        let tok = tok.trim_matches('"').trim_matches('\u{27}');
        if tok.is_empty() { continue; }
        let lower = tok.to_lowercase();
        let hidden = tok.contains('\\') || tok.contains('/') || lower.starts_with("sixm-") || lower.contains("invite");
        if !out.is_empty() { out.push(' '); }
        out.push_str(if hidden { "<hidden>" } else { tok });
    }
    out.chars().take(96).collect()
}

fn system_value(value: &str) -> String {
    let cleaned = clean_system_value(value);
    if cleaned.is_empty() { "unknown".to_owned() } else { cleaned }
}

/// The redacted system log text. Pure: fixed lines, every value cleaned and bounded.
pub fn format_system_log(info: &SystemLogInfo) -> String {
    let mut lines: Vec<String> = vec![
        "Causeway system log (hardware and launch choices only; no names, paths or codes)".to_owned(),
        format!("stamp: {}", system_value(&info.stamp)),
        format!("os build: {}", system_value(&info.os_build)),
    ];
    let mut gpu_driver = system_value(&info.gpu_driver);
    let date = clean_system_value(&info.gpu_driver_date);
    if !date.is_empty() && !info.gpu_driver.trim().is_empty() { gpu_driver = format!("{gpu_driver}, {date}"); }
    lines.push(format!("gpu: {}", system_value(&info.gpu_name)));
    lines.push(format!("gpu driver: {gpu_driver}"));
    let mut cpu = system_value(&info.cpu_name);
    if info.cores > 0 || info.logical > 0 {
        let parts: Vec<String> = [
            (info.cores > 0).then(|| format!("{} cores", info.cores)),
            (info.logical > 0).then(|| format!("{} logical processors", info.logical)),
        ].into_iter().flatten().collect();
        cpu = format!("{cpu} ({})", parts.join(", "));
    }
    lines.push(format!("cpu: {cpu}"));
    let mut ram = if info.ram_gb > 0 { format!("{} GB", info.ram_gb) } else { "unknown".to_owned() };
    if info.ram_configured_mts > 0 { ram = format!("{ram}, configured {} MT/s", info.ram_configured_mts); }
    if info.ram_rated_mts > 0 { ram = format!("{ram}, rated {} MT/s", info.ram_rated_mts); }
    lines.push(format!("ram: {ram}"));
    lines.push(format!("launcher version: {}", system_value(&info.launcher_version)));
    lines.push(format!("layer build: {}", system_value(&info.layer_build)));
    lines.push(format!("console: {}", system_value(&info.console)));
    lines.push(format!("launch console window: {}", if info.show_console { "shown" } else { "hidden" }));
    lines.push("effective options:".to_owned());
    if info.options.is_empty() {
        lines.push("  (none read)".to_owned());
    } else {
        for (key, val) in &info.options {
            lines.push(format!("  {}: {}", clean_system_value(key), system_value(val)));
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    while out.len() > SYSTEM_LOG_MAX_BYTES { out.pop(); }
    out
}

/// The key launch options as they effective for this run (after the start tweak).
pub fn system_log_options(daily: &Daily, state: &State) -> Vec<(String, String)> {
    let val = |name: &str| {
        state.effective(daily, name).map(|v| {
            if !v.on { return "off".to_owned(); }
            let t = v.val.trim().trim_matches('"').trim_matches('\u{27}').trim().to_owned();
            if t.is_empty() { "on".to_owned() } else { t }
        })
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for (label, name) in [
        ("resolution", "LARP_RESOLUTION"),
        ("upscaler", "LARP_UPSCALER"),
        ("frame generation", "LARP_FRAME_GENERATION"),
        ("frame generator", "LARP_FRAME_GENERATOR"),
        ("ray tracing", "LARP_RAY_TRACING"),
        ("ray tracing preset", "LARP_RT_PRESET"),
    ] {
        if let Some(v) = val(name) { out.push((label.to_owned(), v)); }
    }
    out
}

fn prune_system_logs(logs: &Path) {
    let Ok(dir) = fs::read_dir(logs) else { return };
    let mut names: Vec<String> = dir
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("system-") && n.ends_with(".log"))
        .collect();
    names.sort();
    if names.len() > SYSTEM_LOG_KEEP {
        for name in &names[..names.len() - SYSTEM_LOG_KEEP] {
            let _ = fs::remove_file(logs.join(name));
        }
    }
}

/// Writes this launch's system log. Never fails the launch: every error is ignored,
/// and the hardware probe is only the cached background result (never a wait here).
fn write_system_log(paths: &Paths, daily: &Daily, state: &State, trial_cap: Option<u32>) {
    crate::pcsetup::warm_system_probe();
    let probe = crate::pcsetup::cached_system_probe();
    let gpu = probe.as_ref().and_then(|p| crate::pcsetup::primary_gpu(p).cloned());
    let (gpu_name, gpu_driver, gpu_driver_date) = match &gpu {
        Some(g) => (g.name.clone(), g.driver_version.clone(), g.driver_date.clone()),
        None => (String::new(), crate::pcsetup::log_gpu(paths).map(|(_, d)| d).unwrap_or_default(), String::new()),
    };
    let mem = probe.as_ref().and_then(|p| crate::pcsetup::memory_speed(&p.dimms));
    let ram_bytes = probe.as_ref().map(|p| p.ram_bytes).filter(|b| *b > 0).unwrap_or_else(|| mem.map(|m| m.total_bytes).unwrap_or(0));
    let (cpu_name, cores, logical) = match &probe {
        Some(p) => (p.cpu_name.clone(), p.cores, p.logical),
        None => (String::new(), 0, std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(0)),
    };
    let cap = trial_cap.map(|v| v.to_string()).unwrap_or_else(|| paths.frame_rate());
    let mut options = vec![("frame cap".to_owned(), cap)];
    options.extend(system_log_options(daily, state));
    let now = chrono::Local::now();
    let info = SystemLogInfo {
        stamp: now.format("%Y-%m-%d %H:%M:%S").to_string(),
        os_build: probe.as_ref().map(|p| p.os_build.clone()).unwrap_or_default(),
        gpu_name,
        gpu_driver,
        gpu_driver_date,
        cpu_name,
        cores,
        logical,
        ram_gb: (ram_bytes + (1u64 << 29)) >> 30,
        ram_configured_mts: mem.map(|m| m.configured).unwrap_or(0),
        ram_rated_mts: mem.map(|m| m.rated).unwrap_or(0),
        launcher_version: env!("CARGO_PKG_VERSION").to_owned(),
        layer_build: build_name_cached(paths),
        console: if state.series_s { "Series S".to_owned() } else { "Series X".to_owned() },
        show_console: SHOW_CONSOLE.load(std::sync::atomic::Ordering::Relaxed),
        options,
    };
    let _ = (|| -> Result<()> {
        fs::create_dir_all(&paths.logs)?;
        let stem = format!("system-{}", now.format("%Y%m%d-%H%M%S"));
        let mut dest = paths.logs.join(format!("{stem}.log"));
        let mut n = 1;
        while dest.exists() { n += 1; dest = paths.logs.join(format!("{stem}-{n}.log")); }
        fs::write(&dest, format_system_log(&info))?;
        Ok(())
    })();
    prune_system_logs(&paths.logs);
}

/// Starts the game from a run copy made of the daily script and the choices, with `tweak`
/// applied to a copy of the choices first (never saved).
pub fn launch_with(paths: &Paths, tweak: impl FnOnce(&Daily, &mut State)) -> Result<()> {
    launch_for(paths, false, tweak)
}

pub fn launch_solo(paths: &Paths) -> Result<()> {
    launch_for(paths, true, solo_tweaks)
}

fn launch_for(paths: &Paths, solo: bool, tweak: impl FnOnce(&Daily, &mut State)) -> Result<()> {
    launch_configured(paths, solo, || {
        let daily = paths.read_daily()?;
        let mut state = paths.load_state(&daily);
        tweak(&daily, &mut state);
        Ok((daily, state, None))
    })
}

pub fn launch_profile(paths: &Paths, trial: &crate::profiles::Trial) -> Result<()> {
    launch_configured(paths, false, || trial.resolve(paths))
}

fn launch_configured(
    paths: &Paths,
    solo: bool,
    choices: impl FnOnce() -> Result<(Daily, State, Option<u32>)>,
) -> Result<()> {
    if game_running() {
        bail!("The game is already running");
    }
    if crate::precompile::active() {
        bail!("The shaders are being prepared. Wait for it or stop it first");
    }
    let (daily, state, trial_cap) = choices()?;
    paths.write_start(&daily, &state, solo)?;
    // a fresh install has no saves yet: the first start makes the folder (nothing to back up then)
    let data = saves_dir(paths);
    if !data.exists() {
        fs::create_dir_all(&data).with_context(|| format!("Making {}", data.display()))?;
    }
    // a copy of the saves before every start; no copy, no start
    backup_saves(paths, "auto").context("Backing up the saves before the start")?;
    // housekeeping never blocks a start: keep only the newest automatic copies
    let _ = prune_backups(paths, state.backup_keep_auto());
    // redacted hardware/options log for this launch; failures and a pending probe never block play
    write_system_log(paths, &daily, &state, trial_cap);
    let mut args = format!("-NoProfile -ExecutionPolicy Bypass -File \"{}\"", paths.run.display());
    if state.intro {
        args.push_str(" -Intro");
    }
    if state.series_s {
        args.push_str(" -SeriesS");
    }
    if SHOW_CONSOLE.load(std::sync::atomic::Ordering::Relaxed) {
        Command::new(cmd_exe())
            .raw_arg(format!("/c title causeway & powershell {args} & echo. & pause"))
            .current_dir(&paths.play)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .context("Starting the launch console")?;
    } else {
        // no window: the script already writes the game's output to logs\play.log
        Command::new("powershell")
            .raw_arg(format!("-WindowStyle Hidden {args}"))
            .current_dir(&paths.play)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("Starting the game")?;
    }
    Ok(())
}

/// settings > "show the game console": the old visible console with its pause at the end
pub static SHOW_CONSOLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Clone, Debug, Serialize)]
pub struct Rollback {
    pub name: String,
    pub path: PathBuf,
    pub tip: String,
    /// when the rollback file was made, "12-10 14:05"
    pub when: String,
}

/// play\Rollback-To-*.cmd, newest first; the tooltip is its first `rem` line.
pub fn rollbacks(paths: &Paths) -> Vec<Rollback> {
    let mut found: Vec<(SystemTime, Rollback)> = Vec::new();
    let Ok(dir) = fs::read_dir(&paths.play) else { return Vec::new() };
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let lower = name.to_lowercase();
        if !(lower.starts_with("rollback-to-") && lower.ends_with(".cmd")) {
            continue;
        }
        let stem = &name[..name.len() - 4];
        let tip = fs::read(e.path())
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default()
            .lines()
            .find(|l| l.get(..4).is_some_and(|h| h.eq_ignore_ascii_case("rem ")))
            .map(|l| l[4..].trim().to_owned())
            .unwrap_or_default();
        let when = e.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        let stamp = chrono::DateTime::<chrono::Local>::from(when).format("%m-%d %H:%M").to_string();
        found.push((when, Rollback { name: model::build_label(stem, "Rollback-To-"), path: e.path(), tip, when: stamp }));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, r)| r).collect()
}

pub fn run_rollback(paths: &Paths, path: &Path) -> Result<()> {
    if game_running() {
        bail!("Close the game first");
    }
    let known = rollbacks(paths).into_iter().any(|r| r.path == path);
    if !known {
        bail!("Not a rollback of this rig: {}", path.display());
    }
    Command::new(cmd_exe())
        .raw_arg(format!("/c \"{}\"", path.display()))
        .current_dir(&paths.play)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .context("Starting the rollback")?;
    Ok(())
}

fn sha256(path: &Path) -> Result<Vec<u8>> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().to_vec())
}

pub fn build_file_name(text: &str, hash: &[u8]) -> Option<String> {
    let mut it = text.split_whitespace();
    let (name, sha) = (it.next()?, it.next()?);
    let hex: String = hash.iter().take(8).map(|b| format!("{b:02x}")).collect();
    (sha.eq_ignore_ascii_case(&hex) && name.len() <= 40).then(|| name.to_owned())
}

/// Which build the game exe (larp.exe or larp-200-fix.exe) is: the bin\<stem>-*.exe with the
/// same SHA-256, else "latest (MM-dd HH:mm)".
pub fn build_name(paths: &Paths) -> String {
    let Ok(meta) = fs::metadata(&paths.exe) else { return "no exe".to_owned() };
    let Ok(hash) = sha256(&paths.exe) else { return "exe not readable".to_owned() };
    let stem = paths.exe_stem();
    let prefix = format!("{}-", stem.to_lowercase());
    // the other layout's daily exe (larp-200-fix.exe beside larp.exe) is not a kept build
    let daily_exes: Vec<String> = LAYOUTS.iter().map(|(_, e)| e.to_lowercase()).collect();
    // bin\<stem>.build: "<name> <first 16 hex of the exe's sha-256>", rewritten by every install.
    // trusted only while the hash still matches the exe
    if let Ok(text) = fs::read_to_string(paths.bin.join(format!("{stem}.build"))) {
        if let Some(name) = build_file_name(&text, &hash) {
            return name;
        }
    }
    let mut names: Vec<(String, PathBuf)> = fs::read_dir(&paths.bin)
        .map(|d| {
            d.flatten()
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
                .filter(|(n, _)| {
                    let l = n.to_lowercase();
                    // larp- would also take the older layout's larp-200-fix-<build>.exe: those are not this exe's builds
                    l.starts_with(&prefix) && l.ends_with(".exe") && !daily_exes.contains(&l) && (prefix != "larp-" || !l.starts_with("larp-200-fix-"))
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    for (name, path) in names {
        let same_len = fs::metadata(&path).map(|m| m.len() == meta.len()).unwrap_or(false);
        if same_len && sha256(&path).ok().as_deref() == Some(hash.as_slice()) {
            return model::build_label(&name[..name.len() - 4], &prefix);
        }
    }
    match meta.modified() {
        Ok(t) => format!("latest ({})", chrono::DateTime::<chrono::Local>::from(t).format("%m-%d %H:%M")),
        Err(_) => "latest".to_owned(),
    }
}

/// `build_name`, kept in launcher\build-name.txt with the exe's time and size: the full hash
/// (the exe is big, and on a miss every kept build of the same size is hashed too) runs only
/// when the exe changed, not on every start of the launcher.
pub fn build_name_cached(paths: &Paths) -> String {
    let file = paths.root.join("launcher").join("build-name.txt");
    let key = match fs::metadata(&paths.exe) {
        Ok(m) => format!("{} {} {}", paths.exe_name(), nanos(m.modified().ok()), m.len()),
        Err(_) => return build_name(paths),
    };
    if let Ok(text) = fs::read_to_string(&file) {
        if let Some((k, name)) = text.split_once('\n') {
            if k.trim_end() == key && !name.trim().is_empty() {
                return name.trim().to_owned();
            }
        }
    }
    let name = build_name(paths);
    // "latest (time)" and the read errors are not worth keeping: they are cheap or may pass
    if !name.starts_with("latest") && !name.starts_with("exe ") && name != "no exe" {
        if let Some(dir) = file.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(&file, format!("{key}\n{name}\n"));
    }
    name
}

pub fn exe_stamp(paths: &Paths) -> u128 {
    nanos(fs::metadata(&paths.exe).and_then(|m| m.modified()).ok())
}

pub fn open_folder(path: &Path) -> Result<()> {
    fs::create_dir_all(path).ok();
    show_folder(path)
}

pub fn show_folder(path: &Path) -> Result<()> {
    let explorer = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("explorer.exe");
    Command::new(explorer).arg(path).creation_flags(CREATE_NO_WINDOW).spawn().context("Opening the folder")?;
    Ok(())
}

/* ---- save backups: causeway only ever reads play\data ---- */

pub fn saves_dir(paths: &Paths) -> PathBuf {
    paths.play.join("data")
}

pub fn backups_dir(paths: &Paths) -> PathBuf {
    paths.root.join("backups").join("causeway-saves")
}

/// Byte-for-byte equality of two files: a length precheck, then 64 KiB blocks. A missing or
/// unreadable file is an error, not a mismatch (pattern adapted from Legend's importer).
fn same_bytes(a: &Path, b: &Path) -> Result<bool> {
    use std::io::BufRead;
    if fs::metadata(a).with_context(|| format!("Reading {}", a.display()))?.len()
        != fs::metadata(b).with_context(|| format!("Reading {}", b.display()))?.len()
    {
        return Ok(false);
    }
    let mut ra = std::io::BufReader::with_capacity(64 * 1024, fs::File::open(a).with_context(|| format!("Reading {}", a.display()))?);
    let mut rb = std::io::BufReader::with_capacity(64 * 1024, fs::File::open(b).with_context(|| format!("Reading {}", b.display()))?);
    loop {
        let (ca, cb) = (ra.fill_buf()?, rb.fill_buf()?);
        if ca.is_empty() || cb.is_empty() {
            return Ok(ca.is_empty() && cb.is_empty());
        }
        if ca != cb {
            return Ok(false);
        }
        let n = ca.len().min(cb.len());
        ra.consume(n);
        rb.consume(n);
    }
}

/// Err unless `copy` holds exactly the bytes of `original` (the message names the original only).
#[cfg(test)]
fn verify_copy(original: &Path, copy: &Path) -> Result<()> {
    if !same_bytes(original, copy)? {
        bail!("{} does not match its copy", original.display());
    }
    Ok(())
}

/// Copy one file, sync it, then byte-verify the copy before it is relied on. On a verify
/// failure the unverified copy is deleted (best-effort) and an error returned. A copy that
/// cannot be made at all (for example the destination is a folder) leaves the destination alone.
#[cfg(test)]
fn copy_verified(src: &Path, dst: &Path) -> Result<()> {
    fs::copy(src, dst).with_context(|| format!("Saving a copy of {}", src.display()))?;
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dst)
        .and_then(|f| f.sync_all())
        .with_context(|| format!("Saving a copy of {}", src.display()))?;
    if let Err(e) = verify_copy(src, dst) {
        let _ = fs::remove_file(dst);
        return Err(e);
    }
    Ok(())
}

/// Relative paths of every regular file under `root`, sorted; dirs recurse, anything else skips
/// (the same semantics as `copy_tree`).
fn tree_files(root: &Path) -> Result<Vec<PathBuf>> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
        for entry in fs::read_dir(dir).with_context(|| format!("Reading {}", dir.display()))? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                walk(&path, base, out)?;
            } else if entry.file_type()?.is_file() {
                out.push(path.strip_prefix(base).unwrap_or(&path).to_path_buf());
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    out.sort();
    Ok(out)
}

/// Err unless `copy` holds every file of `original` byte-for-byte and no extra files. The
/// mismatch message carries the relative path only, never file contents.
fn verify_tree(original: &Path, copy: &Path) -> Result<()> {
    let want = tree_files(original)?;
    let got = tree_files(copy)?;
    for rel in &want {
        if !got.contains(rel) {
            bail!("{} is missing from the copy", rel.display());
        }
        if !same_bytes(&original.join(rel), &copy.join(rel))? {
            bail!("{} does not match the original", rel.display());
        }
    }
    for rel in &got {
        if !want.contains(rel) {
            bail!("{} is not in the original", rel.display());
        }
    }
    Ok(())
}

pub(crate) fn copy_tree(from: &Path, to: &Path) -> Result<u64> {
    fs::create_dir_all(to).with_context(|| format!("Making {}", to.display()))?;
    let mut bytes = 0;
    for entry in fs::read_dir(from).with_context(|| format!("Reading {}", from.display()))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let dest = to.join(entry.file_name());
        if kind.is_dir() {
            bytes += copy_tree(&entry.path(), &dest)?;
        } else if kind.is_file() {
            bytes += fs::copy(entry.path(), &dest).with_context(|| format!("Copying {}", entry.path().display()))?;
        }
    }
    Ok(bytes)
}

pub(crate) fn version_time(dir: &Path, modified: SystemTime) -> Result<()> {
    #[cfg(windows)]
    let handle = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES};
        fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(dir)?
    };
    #[cfg(not(windows))]
    let handle = fs::File::open(dir)?;
    handle.set_modified(modified)?;
    Ok(())
}

/// Windows directory enumeration may report a stale modification time
/// immediately after a write. Query each version at its own path.
fn versions(slot: &Path) -> Result<Vec<(SystemTime, std::ffi::OsString)>> {
    let mut out = Vec::new();
    for item in fs::read_dir(slot)? {
        let item = item?;
        if item.file_type()?.is_dir() {
            out.push((fs::symlink_metadata(item.path())?.modified()?, item.file_name()));
        }
    }
    Ok(out)
}

/// A slot can have several versions. The reader picks the newest by
/// directory timestamp, which a plain recursive copy would replace with
/// the enumeration order. Both import stages must preserve that choice.
pub(crate) fn copy_slot(from: &Path, to: &Path) -> Result<()> {
    copy_tree(from, to)?;
    verify_tree(from, to)?;
    let source = versions(from)?;
    // Even single-version imports need their original date for the
    // comparison with the next save brought in from a different PC.
    if !source.is_empty() {
        for (modified, name) in &source {
            version_time(&to.join(name), *modified)?;
        }
        // A destination filesystem may round two timestamps together.
        let copied = versions(to)?;
        if source.iter().max().map(|v| &v.1) != copied.iter().max().map(|v| &v.1) {
            bail!("Could not preserve the latest save version on this drive");
        }
    }
    Ok(())
}

/// Copies play\data to backups\causeway-saves\<tag>-<time>. `tag` is "auto" (before each start) or "manual".
pub fn backup_saves(paths: &Paths, tag: &str) -> Result<String> {
    let from = saves_dir(paths);
    if !from.is_dir() {
        bail!("{} is not there", from.display());
    }
    let root = backups_dir(paths);
    let base = format!("{tag}-{}", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let mut name = base.clone();
    let mut n = 1;
    while root.join(&name).exists() {
        n += 1;
        name = format!("{base}-{n}");
    }
    // copied under a .partial name first: a half copy must never look like a good backup
    let partial = root.join(format!("{name}.partial"));
    let done = copy_tree(&from, &partial)
        .and_then(|_| verify_tree(&from, &partial))
        .and_then(|_| fs::rename(&partial, root.join(&name)).context("Naming the finished backup"));
    if let Err(e) = done {
        // a half copy is never kept: it would only take space, unseen
        let _ = fs::remove_dir_all(&partial);
        return Err(e);
    }
    Ok(name)
}

/// Automatic save backups kept when launcher.json names no count. Manual and before-* copies
/// are never counted or removed by automatic pruning.
pub const DEFAULT_KEEP_AUTO: usize = 10;

/// The tag a backup folder name starts with: before-friend-save, before-restore, before-import,
/// manual or auto (longest prefix first); anything else is "other".
pub fn backup_tag(name: &str) -> &str {
    for t in ["before-friend-save", "before-restore", "before-import", "manual", "auto"] {
        if name.starts_with(t) && name[t.len()..].starts_with('-') {
            return t;
        }
    }
    "other"
}

/// Finished backup folders, oldest first by (modified, name); .partial copies are never listed.
fn list_backups(paths: &Paths) -> Vec<(SystemTime, String)> {
    let root = backups_dir(paths);
    let mut names: Vec<(SystemTime, String)> = fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.file_name().into_string().ok()?)))
        .filter(|(_, n)| !n.ends_with(".partial") && !n.contains(".deleting-"))
        .collect();
    names.sort();
    names
}

/// The automatic backups an oldest-first list says to delete when the newest `keep` stay.
/// Manual and before-* copies, unknown names and .partial folders are never candidates.
/// keep 0 or usize::MAX means keep all (the saved 0 sentinel).
pub fn prune_candidates(sorted: &[(SystemTime, String)], keep: usize) -> Vec<String> {
    if keep == 0 || keep == usize::MAX {
        return Vec::new();
    }
    let autos: Vec<&(SystemTime, String)> = sorted.iter().filter(|(_, n)| backup_tag(n) == "auto").collect();
    let drop = autos.len().saturating_sub(keep);
    autos.iter().take(drop).map(|(_, n)| n.clone()).collect()
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PruneReport {
    pub deleted: Vec<String>,
    pub freed: u64,
    /// automatic backups still kept after the prune
    pub kept_auto: usize,
}

/// Deletes one finished backup folder: refused while the game runs, for a name that is not a
/// plain backup name, and for anything that resolves outside the backups folder. The folder is
/// renamed to <name>.deleting-<pid> before its files go, so a half-deleted copy never keeps a
/// valid-looking name. Returns the bytes freed.
pub fn delete_backup(paths: &Paths, name: &str) -> Result<u64> {
    if game_running() {
        bail!("Close the game first");
    }
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') || name.ends_with(".partial") {
        bail!("That is not a backup name");
    }
    let root = backups_dir(paths);
    let dir = root.join(name);
    if !dir.is_dir() {
        bail!("{name} is not in the backups");
    }
    let (Ok(root_c), Ok(dir_c)) = (root.canonicalize(), dir.canonicalize()) else {
        bail!("{name} is not in the backups");
    };
    if !dir_c.starts_with(&root_c) || dir_c == root_c {
        bail!("That is not a backup name");
    }
    let freed = tree_bytes(&dir);
    let mut hidden = root.join(format!("{name}.deleting-{}", std::process::id()));
    let mut n = 1;
    while hidden.exists() {
        n += 1;
        hidden = root.join(format!("{name}.deleting-{}-{n}", std::process::id()));
    }
    fs::rename(&dir, &hidden).with_context(|| format!("Removing {}", dir.display()))?;
    if let Err(e) = fs::remove_dir_all(&hidden) {
        // leave the half-deleted folder under its .deleting name: renaming it back would make it look
        // like a valid backup again. Listing ignores .deleting folders; a later cleanup can remove it.
        return Err(anyhow::Error::new(e).context(format!("Removing {} (partly deleted; it is hidden from the backup list)", dir.display())));
    }
    Ok(freed)
}

/// Deletes the oldest automatic backups beyond the newest `keep` (0 or usize::MAX = keep all).
/// Manual and before-restore/import/friend-save copies, .partial folders and unknown names are
/// never candidates. Fails on the first delete that fails; what was already deleted stays gone.
pub fn prune_backups(paths: &Paths, keep: usize) -> Result<PruneReport> {
    let sorted = list_backups(paths);
    let total_auto = sorted.iter().filter(|(_, n)| backup_tag(n) == "auto").count();
    let mut report = PruneReport { deleted: Vec::new(), freed: 0, kept_auto: total_auto };
    for name in prune_candidates(&sorted, keep) {
        let freed = delete_backup(paths, &name).with_context(|| format!("Deleting {name}"))?;
        report.freed += freed;
        report.deleted.push(name);
    }
    report.kept_auto = total_auto.saturating_sub(report.deleted.len());
    Ok(report)
}

/// Copies the newest finished backup folder into `dest` (a folder the player picked), as `dest\<name>`.
/// Reads only the backups; play\data and the backups stay as they are. Returns the folder name.
pub fn copy_newest_backup_to(paths: &Paths, dest: &Path) -> Result<String> {
    if !dest.is_dir() {
        bail!("{} is not a folder", dest.display());
    }
    let root = backups_dir(paths);
    let (_, name) = list_backups(paths)
        .pop()
        .ok_or_else(|| anyhow::anyhow!("There is no backup yet. Back up now first"))?;
    // never into the saves or the backups themselves
    let inside = |dir: &Path| match (dest.canonicalize(), dir.canonicalize()) {
        (Ok(d), Ok(r)) => d.starts_with(r),
        _ => false,
    };
    if inside(&saves_dir(paths)) || inside(&root) {
        bail!("Pick a folder outside the saves and the backups");
    }
    let mut target = name.clone();
    let mut n = 1;
    while dest.join(&target).exists() {
        n += 1;
        target = format!("{name}-{n}");
    }
    let partial = dest.join(format!("{target}.partial"));
    let done = copy_tree(&root.join(&name), &partial)
        .and_then(|_| verify_tree(&root.join(&name), &partial))
        .and_then(|_| fs::rename(&partial, dest.join(&target)).context("Naming the finished copy"));
    if let Err(e) = done {
        let _ = fs::remove_dir_all(&partial);
        return Err(e);
    }
    Ok(target)
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct SavesInfo {
    pub path: String,
    pub count: usize,
    pub bytes: u64,
    pub newest: Option<String>,
    /// the newest copies first, at most 12
    pub list: Vec<String>,
    /// what each copy in `list` holds, same order
    pub slots: Vec<Vec<SaveSlot>>,
    /// what play\data holds now
    pub current: Vec<SaveSlot>,
    /// automatic (before-a-start) copies: how many and their size
    pub auto_count: usize,
    pub auto_bytes: u64,
    /// automatic copies older than the keep count: what "clean old automatic backups" deletes
    pub pruneable_count: usize,
    pub pruneable_bytes: u64,
    /// automatic copies kept: 0 = keep all
    pub keep_auto: usize,
}

/// One story save, read from the small header file "1" of its slot: only read, never written.
/// The format (xbox save header version 6: progress word at 26, UTF-16 title at 36) is the one the
/// Ignition launcher reads (zro-zro-zro-zro/Ignition, MIT; save format notes by ZeroNuxi).
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct SaveSlot {
    pub slot: String,
    pub mission: String,
    pub percent: u32,
    pub autosave: bool,
}

pub fn parse_save_header(buf: &[u8]) -> Option<(String, u32)> {
    if buf.len() < 40 || buf[..4] != [6, 0, 0, 0] {
        return None;
    }
    let word = u16::from_le_bytes([buf[26], buf[27]]) as f64;
    let pct = ((word / 65535.0 * 100.0).round() as u32).min(100);
    let units: Vec<u16> = buf[36..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    let title = String::from_utf16_lossy(&units).trim().to_owned();
    (!title.is_empty()).then_some((title, pct))
}

/// Mission pictures for save previews: the names and pictures are from the Ignition launcher
/// (zro-zro-zro-zro/Ignition, MIT; pictures by ZeroNuxi). Fetched from its github once (the owner allowed
/// this on 2026-12-10), then kept in launcher\thumbs so they show offline.
const THUMB_RULES: &[(&str, &str)] = &[
    ("clean up after donnie", "clean-up-donnie.jpg"),
    ("the end of the road", "end-of-the-road.jpg"),
    ("unwanted attention", "unwanted-attention.jpg"),
    ("discharge time", "discharge-time.jpg"),
    ("home sweet home", "home-sweet-home.jpg"),
    ("just a scratch", "just-a-scratch.jpg"),
    ("island dreams", "island-dreams.jpg"),
    ("recalibration", "recalibration.jpg"),
    ("down to earth", "down-to-earth.jpg"),
    ("company cars", "company-cars.jpg"),
    ("operation savage glory", "operation-savage-glory.jpg"),
    ("protective custody", "protective-custody.jpg"),
    ("unfinished business", "unfinished-business.jpg"),
    ("taking liberties", "taking-liberties.jpg"),
    ("bird in the hand", "bird-in-the-hand.jpg"),
    ("pay abe's fee", "pay-abes-fee.jpg"),
    ("pay abes fee", "pay-abes-fee.jpg"),
    ("honest abe", "honest-abe.jpg"),
    ("doggie bag", "doggie-bag.jpg"),
    ("vc baby", "vc-baby.jpg"),
    ("modded starter", "modded-starter.jpg"),
    ("chapter 3", "chapter3-start.jpg"),
    ("chapter 2", "chapter2-progress.jpg"),
    ("chapter 1", "pipework.jpg"),
];

pub fn thumb_file(mission: &str) -> Option<&'static str> {
    let low = mission.to_lowercase();
    THUMB_RULES.iter().find(|(m, _)| low.contains(m)).map(|(_, f)| *f)
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// The mission picture as a data url, from the cache or fetched once; None when there is none or offline.
pub fn save_thumb(paths: &Paths, mission: &str) -> Option<String> {
    let file = thumb_file(mission)?;
    let dir = paths.root.join("launcher").join("thumbs");
    let path = dir.join(file);
    if !path.is_file() {
        fs::create_dir_all(&dir).ok()?;
        let tmp = dir.join(format!("{file}.new"));
        let url = format!("https://raw.githubusercontent.com/zro-zro-zro-zro/Ignition/main/art/thumbs/{file}");
        // the same https GET as before, without a PowerShell command line built from the
        // launcher's folder (a quote in the path broke it); a failed fetch leaves nothing behind
        let ok = crate::net::download(&url, &tmp, 4 << 20, |_, _| {}, || false).is_ok();
        let bytes = fs::read(&tmp).unwrap_or_default();
        // only a real jpeg is kept
        if !ok || bytes.len() < 1000 || !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            let _ = fs::remove_file(&tmp);
            return None;
        }
        if fs::rename(&tmp, &path).is_err() {
            let _ = fs::remove_file(&tmp);
            return None;
        }
    }
    let bytes = fs::read(&path).ok()?;
    Some(format!("data:image/jpeg;base64,{}", base64(&bytes)))
}

/// Achievement records the game layer writes, read only: data\7952987A\achievements.txt ("<id> <percent>"
/// lines, # comments) and play.log lines "achievement unlocked id=<n>" or "achievement: progress reported
/// id=<n> percent=<p>" (the formats VIceStation reads; Nicknrss, GPL-3.0). Empty until the layer logs any.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct AchievementSeen {
    pub id: u32,
    pub percent: u32,
    pub at: String,
}

pub fn parse_achievements(file: &str, log: &str) -> Vec<AchievementSeen> {
    static FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(\d{1,10})\s+(\d{1,3})\s*$").unwrap());
    static AT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(\d{4}-\d\d-\d\dT[\d:]+)").unwrap());
    static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bid=(\d{1,10})\b").unwrap());
    static PCT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bpercent=(\d{1,3})\b").unwrap());
    let mut best: std::collections::BTreeMap<u32, AchievementSeen> = Default::default();
    let mut note = |id: u32, percent: u32, at: &str| {
        let e = best.entry(id).or_insert(AchievementSeen { id, percent: 0, at: String::new() });
        if percent >= e.percent {
            e.percent = percent.min(100);
            if !at.is_empty() {
                e.at = at.to_owned();
            }
        }
    };
    for line in file.lines().filter(|l| !l.trim_start().starts_with('#')) {
        if let Some(m) = FILE.captures(line) {
            if let (Ok(id), Ok(p)) = (m[1].parse(), m[2].parse()) {
                note(id, p, "");
            }
        }
    }
    for line in log.lines() {
        let unlocked = line.contains("achievement unlocked");
        if !unlocked && !line.contains("achievement: progress reported") && !line.contains("achievement progress id=") {
            continue;
        }
        let Some(id) = ID.captures(line).and_then(|m| m[1].parse().ok()) else { continue };
        let pct = if unlocked { 100 } else { PCT.captures(line).and_then(|m| m[1].parse().ok()).unwrap_or(0) };
        let at = AT.captures(line).map(|m| m[1].to_owned()).unwrap_or_default();
        note(id, pct, &at);
    }
    best.into_values().collect()
}

/// The achievement lines of play.log seen so far, and where reading stopped: the page asks every
/// 10 s while the game runs, so only what the log gained since is read.
#[derive(Default)]
struct AchLog {
    path: PathBuf,
    created: u128,
    offset: u64,
    lines: Vec<String>,
}

static ACH_LOG: LazyLock<std::sync::Mutex<AchLog>> = LazyLock::new(Default::default);

fn achievement_line(line: &str) -> bool {
    line.contains("achievement unlocked") || line.contains("achievement: progress reported") || line.contains("achievement progress id=")
}

/// The log's achievement lines, reading only the bytes added since the last call. A log that
/// was made anew (another created time, or shorter than before) is read from the start.
fn achievement_log_lines(path: &Path) -> String {
    let mut st = ACH_LOG.lock().unwrap();
    let Ok(mut f) = fs::File::open(path) else {
        *st = AchLog::default();
        return String::new();
    };
    let meta = f.metadata().ok();
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let created = nanos(meta.as_ref().and_then(|m| m.created().ok()));
    if st.path != path || st.created != created || len < st.offset {
        *st = AchLog { path: path.to_owned(), created, offset: 0, lines: Vec::new() };
    }
    if len > st.offset && f.seek(SeekFrom::Start(st.offset)).is_ok() {
        let mut buf = Vec::new();
        let _ = (&mut f).take(len - st.offset).read_to_end(&mut buf);
        // only whole lines: a line still being written is read next time
        let end = buf.iter().rposition(|&b| b == b'\n').map(|p| p + 1).unwrap_or(0);
        let text = String::from_utf8_lossy(&buf[..end]);
        let new: Vec<String> = text.lines().filter(|l| achievement_line(l)).map(str::to_owned).collect();
        st.lines.extend(new);
        st.offset += end as u64;
    }
    st.lines.join("\n")
}

pub fn achievements(paths: &Paths) -> Vec<AchievementSeen> {
    let file = fs::read_to_string(saves_dir(paths).join("7952987A").join("achievements.txt")).unwrap_or_default();
    // only the achievement lines of the log matter, and only the new part of it is read
    parse_achievements(&file, &achievement_log_lines(&paths.log))
}

/// One story slot folder (SARC*~<id>) as it is on disk, with what its header says.
#[derive(Clone, Debug)]
pub struct SlotDir {
    /// <data>\7952987A\saves\<user>\<title>\<folder>
    pub dir: PathBuf,
    pub user: String,
    pub title: String,
    /// the whole folder name, "SARC0015~f3ad35e1a05a7da0"
    pub folder: String,
    pub slot: SaveSlot,
    /// The version folder that supplied the displayed header.
    pub version: std::ffi::OsString,
    /// when its newest vN folder changed
    pub modified: SystemTime,
}

/// Story slot folders under a data folder (play\data or a backup of it), read from the newest vN of each.
pub fn slot_dirs(data: &Path) -> Vec<SlotDir> {
    let mut out = Vec::new();
    let saves = data.join("7952987A").join("saves");
    for user in fs::read_dir(&saves).into_iter().flatten().flatten() {
        for title in fs::read_dir(user.path()).into_iter().flatten().flatten() {
            for slot in fs::read_dir(title.path()).into_iter().flatten().flatten() {
                let name = slot.file_name().to_string_lossy().into_owned();
                if !name.to_ascii_uppercase().starts_with("SARC") {
                    continue;
                }
                // the newest vN folder holds the slot as it is now
                let Ok(list) = versions(&slot.path()) else { continue };
                let Some((modified, version)) = list.into_iter().max() else { continue };
                let dir = slot.path().join(&version);
                let mut head = [0u8; 512];
                let got = fs::File::open(dir.join("1")).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
                if let Some((mission, percent)) = parse_save_header(&head[..got]) {
                    let autosave = mission.to_ascii_lowercase().contains("autosave");
                    let mission = mission.replace("(Autosave)", "").trim().to_owned();
                    let short = name.split('~').next().unwrap_or(&name).to_owned();
                    out.push(SlotDir {
                        dir: slot.path(),
                        user: user.file_name().to_string_lossy().into_owned(),
                        title: title.file_name().to_string_lossy().into_owned(),
                        folder: name,
                        slot: SaveSlot { slot: short, mission, percent, autosave },
                        version,
                        modified,
                    });
                }
            }
        }
    }
    out
}

/// Story slots (SARC*) under a data folder (play\data or a backup of it), newest version of each.
pub fn save_slots(data: &Path) -> Vec<SaveSlot> {
    let mut out: Vec<SaveSlot> = slot_dirs(data).into_iter().map(|d| d.slot).collect();
    out.sort_by(|a, b| a.slot.cmp(&b.slot));
    out
}

pub fn saves_info(paths: &Paths) -> SavesInfo {
    let root = backups_dir(paths);
    let names = list_backups(paths);
    // per-name sizes measured once, shared by the total, automatic and pruneable sums
    let sized: Vec<(&str, u64)> = names.iter().map(|(_, n)| (n.as_str(), tree_bytes(&root.join(n)))).collect();
    let bytes = sized.iter().map(|(_, b)| *b).sum();
    let auto_count = sized.iter().filter(|(n, _)| backup_tag(n) == "auto").count();
    let auto_bytes = sized.iter().filter(|(n, _)| backup_tag(n) == "auto").map(|(_, b)| *b).sum();
    let state = paths.read_state_file().0;
    let keep = state.backup_keep_auto();
    let keep_auto = if keep == usize::MAX { 0 } else { keep };
    let candidates = prune_candidates(&names, keep);
    let pruneable_count = candidates.len();
    let pruneable_bytes: u64 = candidates
        .iter()
        .map(|c| sized.iter().find(|(n, _)| *n == c.as_str()).map(|(_, b)| *b).unwrap_or(0))
        .sum();
    let list: Vec<String> = names.iter().rev().take(12).map(|(_, n)| n.clone()).collect();
    let slots = list.iter().map(|n| save_slots(&root.join(n))).collect();
    let current = save_slots(&saves_dir(paths));
    let newest = names.last().map(|(_, n)| n.clone());
    SavesInfo {
        path: root.display().to_string(),
        count: names.len(),
        bytes,
        newest,
        list,
        slots,
        current,
        auto_count,
        auto_bytes,
        pruneable_count,
        pruneable_bytes,
        keep_auto,
    }
}

/// Puts a backup back. Nothing is deleted: the saves there now are first moved into the backups as
/// before-restore-<time>, then the backup is copied in. Refused while the game runs.
pub fn restore_saves(paths: &Paths, name: &str) -> Result<String> {
    if game_running() {
        bail!("Close the game first");
    }
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') || name.ends_with(".partial") {
        bail!("That is not a backup name");
    }
    let root = backups_dir(paths);
    let from = root.join(name);
    if !from.is_dir() {
        bail!("{name} is not in the backups");
    }
    let data = saves_dir(paths);
    let mut keep = format!("before-restore-{}", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let mut n = 1;
    while root.join(&keep).exists() {
        n += 1;
        keep = format!("before-restore-{}-{n}", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    }
    // a copy left by an earlier restore that failed is never merged into this one
    for e in fs::read_dir(&paths.play).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with("data.restoring") && e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            let _ = fs::remove_dir_all(e.path());
        }
    }
    // 1. the backup is copied in beside play\data first: until it is whole, the saves stay put
    let partial = paths.play.join(format!("data.restoring-{}-{}", std::process::id(), nanos(Some(SystemTime::now()))));
    if let Err(e) = copy_tree(&from, &partial) {
        let _ = fs::remove_dir_all(&partial);
        return Err(e);
    }
    // 2. the saves there now go into the backups, 3. the copy takes their place
    if data.exists() {
        if let Err(e) = fs::rename(&data, root.join(&keep)).context("Moving the current saves into the backups") {
            let _ = fs::remove_dir_all(&partial);
            return Err(e);
        }
    }
    if let Err(e) = fs::rename(&partial, &data).context("Naming the restored saves") {
        // put the saves that were there back where they were
        if !data.exists() {
            let _ = fs::rename(root.join(&keep), &data);
        }
        let _ = fs::remove_dir_all(&partial);
        return Err(e);
    }
    Ok(keep)
}

fn tree_bytes(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => tree_bytes(&e.path()),
            _ => e.metadata().map(|m| m.len()).unwrap_or(0),
        })
        .sum()
}

/// Asks the game to close, the same as its window's close button: it suspends and saves cleanly.
pub fn close_game() -> Result<()> {
    if !game_running() {
        bail!("The game is not running");
    }
    let status = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-Process | Where-Object { $_.ProcessName -like 'larp*' -and $_.MainWindowHandle -ne 0 } | ForEach-Object { [void]$_.CloseMainWindow() }",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .context("Asking the game to close")?;
    if !status.success() {
        bail!("PowerShell could not ask the game to close");
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize)]
pub struct LogChunk {
    /// The log was started anew (or this is the first read): drop what is shown.
    pub reset: bool,
    pub offset: u64,
    pub stamp: String,
    pub exists: bool,
    pub lines: Vec<String>,
}

const FIRST_READ: u64 = 512 * 1024;
const MAX_READ: u64 = 4 * 1024 * 1024;

/// New whole lines of play\logs\play.log since `offset`. The file is opened for shared read and
/// is rewritten at each launch: a different creation time or a shorter file starts over.
pub fn read_log(paths: &Paths, offset: Option<u64>, stamp: Option<String>) -> LogChunk {
    let empty = |exists| LogChunk { reset: offset.is_some(), offset: 0, stamp: String::new(), exists, lines: Vec::new() };
    // While the game runs the layer's own lines go to play.log.err (the daily script joins it to
    // play.log when the game ends), so that is the live file whenever it is there.
    let err = err_log(paths);
    let live = if fs::metadata(&err).map(|m| m.len() > 0).unwrap_or(false) { err } else { paths.log.clone() };
    let Ok(mut f) = fs::File::open(&live) else { return empty(false) };
    let Ok(meta) = f.metadata() else { return empty(true) };
    let len = meta.len();
    let which = if live == paths.log { "log" } else { "err" };
    let now_stamp = format!("{which}:{}", nanos(meta.created().ok()));
    let mut reset = offset.is_none() || stamp.as_deref() != Some(now_stamp.as_str());
    let mut start = offset.unwrap_or(0);
    if !reset && start > len {
        reset = true;
    }
    let mut skip_partial = false;
    if reset {
        start = len.saturating_sub(FIRST_READ);
        skip_partial = start > 0;
    } else if len - start > MAX_READ {
        start = len - MAX_READ;
        skip_partial = true;
    }
    let mut buf = Vec::with_capacity((len - start) as usize);
    if f.seek(SeekFrom::Start(start)).is_err() || (&mut f).take(len - start).read_to_end(&mut buf).is_err() {
        return LogChunk { reset, offset: start, stamp: now_stamp, exists: true, lines: Vec::new() };
    }
    let mut begin = 0;
    if skip_partial {
        begin = buf.iter().position(|&b| b == b'\n').map(|p| p + 1).unwrap_or(buf.len());
    }
    // keep a partial last line for the next read
    let end = buf.iter().rposition(|&b| b == b'\n').map(|p| p + 1).unwrap_or(begin).max(begin);
    let text = String::from_utf8_lossy(&buf[begin..end]);
    let lines = text
        .lines()
        .map(|l| model::strip_ansi(l.trim_end_matches('\r')).into_owned())
        .filter(|l| !l.trim().is_empty())
        .collect();
    LogChunk { reset, offset: start + end as u64, stamp: now_stamp, exists: true, lines }
}

fn err_log(paths: &Paths) -> PathBuf {
    let mut name = paths.log.clone().into_os_string();
    name.push(".err");
    PathBuf::from(name)
}

/// One run's log in play\logs: play.log (the latest run) or play-YYYYMMDD-HHMMSS.log (the daily
/// script keeps each older run under the time it ended).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub name: String,
    /// "latest" or "12-09 18:11"
    pub label: String,
    pub latest: bool,
    pub bytes: u64,
    pub summary: model::RunSummary,
}

/// (len, mtime) -> summary, per file name: a log is read again only when it changed.
pub type RunCache = std::collections::HashMap<String, (u64, u128, model::RunSummary)>;

static RUN_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^play-(\d{4})(\d\d)(\d\d)-(\d\d)(\d\d)(\d\d)\.log$").unwrap());

const MAX_RUNS: usize = 40;
const SUMMARY_READ: u64 = 48 * 1024 * 1024;
const RUN_READ: u64 = 16 * 1024 * 1024;

fn read_tail(path: &Path, max: u64) -> Vec<u8> {
    let Ok(mut f) = fs::File::open(path) else { return Vec::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(max);
    let mut buf = Vec::new();
    if f.seek(SeekFrom::Start(start)).is_ok() {
        let _ = f.read_to_end(&mut buf);
    }
    if start > 0 {
        // drop the cut first line
        let cut = buf.iter().position(|&b| b == b'\n').map(|p| p + 1).unwrap_or(buf.len());
        buf.drain(..cut);
    }
    buf
}

/// The files of a run, in reading order: the latest run's lines are split over play.log and
/// play.log.err until the daily script joins them.
fn run_files(paths: &Paths, name: &str) -> Option<Vec<PathBuf>> {
    if name.eq_ignore_ascii_case("play.log") {
        let mut files = vec![paths.log.clone()];
        let err = err_log(paths);
        if err.is_file() {
            files.push(err);
        }
        Some(files)
    } else if RUN_RX.is_match(name) {
        Some(vec![paths.logs.join(name)])
    } else {
        None
    }
}

fn stamp_of(files: &[PathBuf]) -> (u64, u128) {
    let mut len = 0;
    let mut newest = 0;
    for f in files {
        if let Ok(m) = fs::metadata(f) {
            len += m.len();
            newest = newest.max(nanos(m.modified().ok()));
        }
    }
    (len, newest)
}

/// The runs in play\logs, newest first, each with what its log says about it.
pub fn runs(paths: &Paths, cache: &mut RunCache) -> Vec<Run> {
    let mut names: Vec<String> = fs::read_dir(&paths.logs)
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| RUN_RX.is_match(n)).collect())
        .unwrap_or_default();
    names.sort();
    names.reverse();
    names.truncate(MAX_RUNS);
    if paths.log.is_file() {
        names.insert(0, "play.log".to_owned());
    }
    cache.retain(|k, _| names.contains(k));
    names
        .into_iter()
        .filter_map(|name| {
            let files = run_files(paths, &name)?;
            let (bytes, mtime) = stamp_of(&files);
            let summary = match cache.get(&name) {
                Some((l, m, s)) if *l == bytes && *m == mtime => s.clone(),
                _ => {
                    let mut text = String::new();
                    for f in &files {
                        text.push_str(&String::from_utf8_lossy(&read_tail(f, SUMMARY_READ)));
                        text.push('\n');
                    }
                    let s = model::summarize_log(&text);
                    cache.insert(name.clone(), (bytes, mtime, s.clone()));
                    s
                }
            };
            let latest = name == "play.log";
            let label = match RUN_RX.captures(&name) {
                Some(m) => format!("{}-{} {}:{}", &m[2], &m[3], &m[4], &m[5]),
                None => "latest".to_owned(),
            };
            Some(Run { name, label, latest, bytes, summary })
        })
        .collect()
}

/// The lines of one run's log (its last 16 MB), colour codes dropped. Only names `runs` gives.
pub fn read_run(paths: &Paths, name: &str) -> Result<Vec<String>> {
    let Some(files) = run_files(paths, name) else { bail!("Not a run log: {name}") };
    let mut lines = Vec::new();
    for f in files {
        let buf = read_tail(&f, RUN_READ);
        lines.extend(
            String::from_utf8_lossy(&buf)
                .lines()
                .map(|l| model::strip_ansi(l.trim_end_matches('\r')).into_owned())
                .filter(|l| !l.trim().is_empty()),
        );
    }
    Ok(lines)
}

/* ---- one-file redacted logs export (see deep-dive-13 spec, item 3) ---- */

static USER_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)([A-Za-z]:[\\/]+Users[\\/]+)[^\\/\s"'<>|:*?]+"#).unwrap());
static SIXM_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bsixm-[A-Za-z0-9-]+").unwrap());
static CODE_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}\b").unwrap());
static COOP_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)(LARP_COOP\s*=\s*)["']?([^"'\s]+)["']?"#).unwrap());

static COOP_NAME_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)(LARP_COOP_NAME\s*=\s*)("[^"]*"|'[^']*'|[^\s\"',;\]\)}]+)"#).unwrap());
/// Every (case-insensitive) occurrence of needle replaced by replacement.
fn replace_exact_ci(text: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return text.to_owned();
    }
    let hay = text.to_ascii_lowercase();
    let ned = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut pos = 0usize;
    while let Some(rel) = hay[pos..].find(&ned) {
        let at = pos + rel;
        out.push_str(&text[pos..at]);
        out.push_str(replacement);
        pos = at + ned.len();
    }
    out.push_str(&text[pos..]);
    out
}

/// Defence-in-depth scrub for the export zip, applied in Rust to every entry on top of the
/// frontend redact(): the exact profile path becomes %USERPROFILE% (either slash), any
/// Users\<name> path becomes <you> (port of the frontend scrubUser), each secret (length >= 3,
/// longest first) becomes <hidden>, and anything shaped like a friend code, a co-op invite or
/// a non-host LARP_COOP value or a LARP_COOP_NAME value becomes <hidden> (the name
/// assignment shape covers names since changed or switched off). Secrets are never written anywhere else and
/// never appear in an error from the export.
pub fn scrub_for_export_with_profile(text: &str, secrets: &[String], profile: &str) -> String {
    let mut out = text.to_owned();
    if !profile.trim().is_empty() {
        out = replace_exact_ci(&out, profile, "%USERPROFILE%");
        let swapped = profile.replace('\\', "/");
        if swapped != profile {
            out = replace_exact_ci(&out, &swapped, "%USERPROFILE%");
        }
    }
    out = USER_RX.replace_all(&out, "$1<you>").into_owned();
    let mut dedup: Vec<String> = Vec::new();
    for s in secrets.iter().map(|x| x.trim()).filter(|x| x.chars().count() >= 3) {
        if !dedup.iter().any(|d| d == s) {
            dedup.push(s.to_owned());
        }
    }
    dedup.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for s in &dedup {
        // case-insensitive, like the profile path above and wins.ts redact: a secret
        // written in another case in a raw log line must not survive the export
        out = replace_exact_ci(&out, s, "<hidden>");
    }
    out = SIXM_RX.replace_all(&out, "<hidden>").into_owned();
    out = CODE_RX.replace_all(&out, "<hidden>").into_owned();
    out = COOP_RX
        .replace_all(&out, |caps: &regex::Captures| {
            let head = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let val = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            if val.eq_ignore_ascii_case("host") {
                caps[0].to_owned()
            } else {
                format!("{head}<hidden>")
            }
        })
        .into_owned();
    out = COOP_NAME_RX.replace_all(&out, "$1<hidden>").into_owned();
    out
}

/// scrub_for_export_with_profile with this PC's USERPROFILE as the exact profile path.
#[allow(dead_code)] // the export path uses the _with_profile seam directly
pub fn scrub_for_export(text: &str, secrets: &[String]) -> String {
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    scrub_for_export_with_profile(text, secrets, &profile)
}

/// What the frontend hands the export: already-redacted texts plus the secret list. The secrets
/// travel only in this call: they are never written to disk and never echoed in an error.
#[derive(Clone, Debug, Default)]
pub struct ExportLogInput {
    pub run_name: String,
    pub support_text: String,
    pub pc_text: String,
    pub log_text: String,
    pub secrets: Vec<String>,
}

/// The export zip's README entry (static lines; the log entry carries the chosen run's name).
fn export_readme(stamp: &str, log_entry: &str) -> String {
    format!(
        "Causeway export zip\nMade: {stamp}\n\nSend this one file. Its entries:\n\
         README.txt - this note\n\
         support-report.txt - the support report (launcher version, build, checks, last run)\n\
         {log_entry} - the chosen run log, colour codes removed\n\
         settings.ini - the game's settings.ini as it stands (or a note when it could not be read)\n\
         pc.txt - this PC as the launcher reads it, and the layer exe's size and SHA-256 (no exe bytes)\n\n\
         User names, nicknames, friend codes and invite codes are removed. The originals were not changed.\n"
    )
}

/// The pc.txt line Rust appends: the layer exe's name, size, mtime and SHA-256 (hash only,
/// never its bytes), with the settings note when settings.ini could not be read.
fn exe_export_line(paths: &Paths, settings_read: bool) -> String {
    let mut lines: Vec<String> = Vec::new();
    match (fs::metadata(&paths.exe), sha256(&paths.exe)) {
        (Ok(meta), Ok(hash)) => {
            let when = meta
                .modified()
                .map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M:%S").to_string())
                .unwrap_or_else(|_| "unknown".to_owned());
            let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
            lines.push(format!("Layer exe: {} {} bytes, modified {when}, sha256 {hex}", paths.exe_name(), meta.len()));
        }
        _ => lines.push(format!(
            "Layer exe: {} could not be read (size and hash only; no exe bytes are in this zip)",
            paths.exe_name()
        )),
    }
    if !settings_read {
        lines.push("settings.ini: could not be read, so its entry says so instead of holding a copy".to_owned());
    }
    lines.join("\n")
}

const MAX_EXPORT_BYTES: u64 = 48 * 1024 * 1024;

/// export_logs_zip with a fixed stamp and profile (the seam its tests drive). The zip holds
/// exactly five entries (README.txt, support-report.txt, the chosen run log, settings.ini,
/// pc.txt) and is written beside itself as .part, synced, then renamed into play\logs; on any
/// error the .part is removed and no final file appears. An existing zip is never truncated.
fn export_logs_inner(paths: &Paths, input: &ExportLogInput, stamp: &str, profile: &str) -> Result<PathBuf> {
    let Some(files) = run_files(paths, &input.run_name) else {
        bail!("That run log is not there, nothing was made");
    };
    if !files.iter().any(|f| f.is_file()) {
        bail!("That run log is not there, nothing was made");
    }
    let log_entry = if input.run_name.eq_ignore_ascii_case("play.log") {
        "play.log".to_owned()
    } else {
        input.run_name.clone()
    };
    let (settings_raw, settings_read) = match game_settings_ini(paths).and_then(|p| fs::read_to_string(p).ok()) {
        Some(t) => (t, true),
        None => (
            "settings.ini could not be read (none found or unreadable), so there is no copy of it here.\n".to_owned(),
            false,
        ),
    };
    let exe_line = exe_export_line(paths, settings_read);
    let pc_raw = if input.pc_text.is_empty() {
        format!("pc.txt\n{exe_line}\n")
    } else if input.pc_text.ends_with('\n') {
        format!("{}{exe_line}\n", input.pc_text)
    } else {
        format!("{}\n{exe_line}\n", input.pc_text)
    };
    let scrub = |t: &str| scrub_for_export_with_profile(t, &input.secrets, profile);
    let entries: Vec<(String, String)> = vec![
        ("README.txt".to_owned(), export_readme(stamp, &log_entry)),
        ("support-report.txt".to_owned(), scrub(&input.support_text)),
        (log_entry, scrub(&input.log_text)),
        ("settings.ini".to_owned(), scrub(&settings_raw)),
        ("pc.txt".to_owned(), scrub(&pc_raw)),
    ];
    let total: u64 = entries.iter().map(|(_, t)| t.len() as u64).sum();
    if total > MAX_EXPORT_BYTES {
        bail!("That export is over 48 MB, so nothing was made");
    }
    fs::create_dir_all(&paths.logs).context("Making play\\logs")?;
    let base = format!("causeway-export-{stamp}.zip");
    let mut dest = paths.logs.join(&base);
    let mut n = 1;
    while dest.exists() {
        n += 1;
        dest = paths.logs.join(format!("causeway-export-{stamp}-{n}.zip"));
    }
    let part = state_sibling(&dest, ".part");
    let written = (|| -> Result<()> {
        let file = fs::File::create(&part).context("Writing the export zip")?;
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut zw = zip::ZipWriter::new(file);
        for (name, text) in &entries {
            zw.start_file(name.as_str(), opts).with_context(|| format!("Writing the {name} entry"))?;
            zw.write_all(text.as_bytes()).with_context(|| format!("Writing the {name} entry"))?;
        }
        let file = zw.finish().context("Finishing the export zip")?;
        file.sync_all().context("Writing the export zip")?;
        Ok(())
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    fs::rename(&part, &dest).context("Renaming the export zip")?;
    Ok(dest)
}

/// The export zip, stamped now, with this PC's USERPROFILE as the exact profile path.
pub fn export_logs_zip(paths: &Paths, input: &ExportLogInput) -> Result<PathBuf> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    export_logs_inner(paths, input, &stamp, &std::env::var("USERPROFILE").unwrap_or_default())
}

/// export_logs_zip with a fixed stamp (tests; scratch dirs only).
#[allow(dead_code)] // test seam: fixed stamps for the scratch-dir tests
pub fn export_logs_zip_at(paths: &Paths, input: &ExportLogInput, stamp: &str) -> Result<PathBuf> {
    export_logs_inner(paths, input, stamp, &std::env::var("USERPROFILE").unwrap_or_default())
}
/// A shader pack folder under play\shader-packs that the picker offers although the daily script
/// has no line for it: `safe-guess` and the `grp-<group>` test packs. Read only.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ShaderPack {
    pub dir: String,
    /// the script value that selects it
    pub val: String,
    /// shaders it adds to the default set, when shader-packs\GROUPS.md says ("" otherwise)
    pub about: String,
}

/// Scanned at every snapshot, so a folder that appears is offered after a refresh. Files and
/// other folders (forks-src, ...) are skipped.
pub fn shader_packs(paths: &Paths) -> Vec<ShaderPack> {
    let root = paths.play.join("shader-packs");
    let Ok(entries) = fs::read_dir(&root) else { return Vec::new() };
    let counts = fs::read(root.join("GROUPS.md")).map(|b| model::pack_counts(&model::decode(&b))).unwrap_or_default();
    let mut out: Vec<ShaderPack> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|k| k.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|dir| model::is_offered_pack(dir))
        .map(|dir| {
            let group = dir.to_lowercase();
            let about = counts
                .get(group.strip_prefix("grp-").unwrap_or(&group))
                .map(|n| format!("The default set + {n} rewritten shaders"))
                .unwrap_or_default();
            ShaderPack { val: model::pack_value(&dir), about, dir }
        })
        .collect();
    // safe-guess first, then the groups by name
    out.sort_by_key(|p| (!p.dir.eq_ignore_ascii_case("safe-guess"), p.dir.to_lowercase()));
    out
}

/// The shader cache folder the launch would use (LARP_CACHE_DIR, with the owner's choice), and
/// how much is in it. Read only: causeway never writes or deletes there.
#[derive(Clone, Debug, Default, Serialize)]
pub struct CacheInfo {
    pub path: String,
    pub exists: bool,
    pub files: u64,
    pub bytes: u64,
}

pub fn cache_dir(paths: &Paths) -> Option<PathBuf> {
    let daily = paths.read_daily().ok()?;
    let state = paths.load_state(&daily);
    let eff = state.effective(&daily, "LARP_CACHE_DIR")?;
    if !eff.on {
        return None;
    }
    model::resolve_dir(&eff.val, &paths.play, &paths.bin)
}

/// Empties the shader cache folder (the game and prepare shaders make it again). Only a folder
/// inside the rig's own folder, never while the game runs.
pub fn clear_cache(paths: &Paths) -> Result<u64> {
    if game_running() {
        bail!("Close the game first");
    }
    let Some(dir) = cache_dir(paths) else { bail!("The daily script names no cache folder") };
    if !dir.starts_with(&paths.root) || dir == paths.root || dir == paths.play || dir == paths.bin {
        bail!("{} is outside the rig folder: clear it by hand", dir.display());
    }
    if !dir.is_dir() {
        return Ok(0);
    }
    let bytes = tree_bytes(&dir);
    fs::remove_dir_all(&dir).with_context(|| format!("Emptying {}", dir.display()))?;
    fs::create_dir_all(&dir).with_context(|| format!("Making {}", dir.display()))?;
    Ok(bytes)
}

pub fn cache_info(paths: &Paths) -> CacheInfo {
    let Some(dir) = cache_dir(paths) else { return CacheInfo::default() };
    let mut info = CacheInfo { path: dir.display().to_string(), exists: dir.is_dir(), files: 0, bytes: 0 };
    let mut todo = vec![dir];
    while let Some(d) = todo.pop() {
        let Ok(entries) = fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                todo.push(e.path());
            } else if kind.is_file() {
                info.files += 1;
                info.bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    info
}

/// Reads launcher.json bytes, retrying a transient lock from a scanner or sync client.
fn read_existing_state(path: &Path) -> Result<Option<Vec<u8>>> {
    let mut retries = 20;
    loop {
        match fs::read(path) {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied && retries > 0 => {
                retries -= 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(error) => return Err(error).with_context(|| format!("Opening {}", path.display())),
        }
    }
}

/// Preserves unreadable launcher.json bytes in a new numbered sibling before a save.
fn backup_unreadable_state(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    for index in 0u64.. {
        let name = if index == 0 {
            "launcher.json.unreadable".to_owned()
        } else {
            format!("launcher.json.unreadable.{index}")
        };
        let backup = path.with_file_name(name);
        let context = || format!("Preserving unreadable {} as {}", path.display(), backup.display());
        let mut file = match fs::OpenOptions::new().write(true).create_new(true).open(&backup) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error).with_context(context),
        };
        if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(&backup);
            return Err(error).with_context(context);
        }
        eprintln!("Preserved unreadable {} as {}", path.display(), backup.display());
        return Ok(());
    }
    unreachable!("a free backup name always exists")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_invite_cleanup_wraps_only_the_known_wait_with_a_matching_helper() {
        let original: Vec<String> = [
            "$coopServer = & (Join-Path $bin 'multiplayer.ps1') -Bin $bin -Title $title",
            "$p = Start-Process -FilePath (Join-Path $bin 'larp-200-fix.exe') -ArgumentList $args_ -NoNewWindow -PassThru `",
            r#"    -RedirectStandardOutput $log -RedirectStandardError "$log.err""#,
            "$null = $p.Handle",
            "$p.WaitForExit()",
            "if ($coopServer) { Stop-Process -Id $coopServer.Id -Force -ErrorAction SilentlyContinue }",
            "exit $p.ExitCode",
        ].into_iter().map(String::from).collect();
        let mut script = original.clone();
        finish_legacy_invites(&mut script, "param([string]$Title)");
        assert_eq!(script, original);
        let helper = include_str!("../../../package/play/bin/multiplayer.ps1");
        finish_legacy_invites(&mut script, helper);
        assert_eq!(script[1], "try {");
        assert_eq!(script[5], "$p.WaitForExit()");
        assert_eq!(script[6], "} finally {");
        assert_eq!(script[7], original[5]);
        assert!(script[8].contains("if ($env:LARP_COOP_MODE)") && script[8].contains("-EndJoin"));
        assert_eq!(&script[9..], ["}", "exit $p.ExitCode"]);
        let once = script.clone();
        finish_legacy_invites(&mut script, helper);
        assert_eq!(script, once);
        for mut custom in [original.clone(), [original.clone(), original.clone()].concat()] {
            if custom.len() == original.len() {
                custom[4] = "$p.WaitForExit(500)".into();
            }
            let before = custom.clone();
            finish_legacy_invites(&mut custom, helper);
            assert_eq!(custom, before);
        }
    }

    #[test]
    fn next_start_changes_only_its_line() {
        let ini = "[game]\r\nvolume = 3\r\nnext_start = safe\r\nother = x\r\n";
        assert_eq!(next_start_in(ini).as_deref(), Some("safe"));
        let back = with_next_start(ini, "default");
        assert_eq!(back, "[game]\r\nvolume = 3\r\nnext_start = default\r\nother = x\r\n");
        assert_eq!(next_start_in(&back), None);
        assert_eq!(next_start_in("NEXT_START=Tested\n").as_deref(), Some("tested"));
        assert_eq!(with_next_start("a = 1\r\n", "safe"), "a = 1\r\nnext_start = safe\r\n");
        assert_eq!(with_next_start("a = 1", "safe"), "a = 1\nnext_start = safe\n");
    }

    #[test]
    fn solo_start_leaves_graphics_and_preferences_and_removes_all_loaders() {
        let source = include_str!("../../../package/play/bin/launch.ps1");
        let daily = Daily::parse(source);
        let mut saved = State::default();
        saved.set(&daily, "LARP_COOP", true, Some("\"host\"".into()));
        saved.set(&daily, "LARP_NATIVE_MODS", true, Some("\"1\"".into()));
        crate::varweather::set_chosen(&mut saved, true);
        let mut copy = saved.clone();
        start_tweaks(Some("solo"), &daily, &mut copy);
        assert!(crate::varweather::chosen(&saved));
        assert!(crate::varweather::multiplayer_on(&daily, &saved));
        assert!(!crate::varweather::chosen(&copy));
        assert!(!crate::varweather::multiplayer_on(&daily, &copy));
        assert_eq!(saved.effective(&daily, "LARP_FRAME_GENERATION"), copy.effective(&daily, "LARP_FRAME_GENERATION"));
        let (lines, _) = model::rewrite(&daily, &copy);
        let script = solo_script(&lines).unwrap();
        let cut = script.iter().position(|s| s.contains("$p = Start-Process")).unwrap();
        let before = script[..cut].join("\n");
        assert!(!before.contains("multiplayer.ps1"));
        assert!(before.contains("$env:LARP_VISE = '0'") && before.contains("$env:LARP_MODS_ONLY = '0'"));
        let classic = ["if (Test-Path 'multiplayer.ps1') { & 'multiplayer.ps1' }".into(),
            "$p = Start-Process -FilePath (Join-Path $bin 'larp-200-fix.exe')".into()];
        assert!(!solo_script(&classic).unwrap().join("\n").contains("multiplayer.ps1"));
        assert!(solo_script(&classic[..1]).is_err());
    }

    #[test]
    fn safe_start_tweaks_only_the_copy() {
        let daily = Daily::parse(concat!(
            "$env:LARP_FRAME_GENERATION = \"4\"  # fg\r\n",
            "$env:LARP_RT_PRESET = \"fast\"\r\n",
            "# $env:LARP_FRAME_GENERATOR = \"streamline\"\r\n",
            "$env:LARP_STREAMLINE_DIR = Join-Path $bin 'streamline'\r\n",
            "# $env:LARP_STREAMLINE_DIR = Join-Path $bin 'no-streamline'\r\n",
            "$env:LARP_COPY_SLABS = \"verify\"        # author's proven value, with ONE_MAKER\r\n",
            "$env:LARP_ONE_MAKER = \"1\"\r\n",
        ));
        let mut state = State::default();
        safe_tweaks(&daily, &mut state);
        assert!(state.series_s);
        assert!(!state.effective(&daily, "LARP_FRAME_GENERATION").unwrap().on);
        assert!(!state.effective(&daily, "LARP_COPY_SLABS").unwrap().on, "safe start turns the copy slabs experiment off");
        assert!(!state.effective(&daily, "LARP_ONE_MAKER").unwrap().on, "safe start turns the one-maker experiment off");
        assert!(state.effective(&daily, "LARP_STREAMLINE_DIR").unwrap().val.contains("no-streamline"));
        assert_eq!(state.effective(&daily, "LARP_RT_PRESET").unwrap().val, "\"fast\"");
    }

    #[test]
    fn safe_start_disables_streamline_on_release_shape() {
        // release launch.ps1: conditional lines only, no "no-streamline" line of its own
        let daily = Daily::parse(concat!(
            "if (Test-Path (Join-Path $bin 'streamline')) { $env:LARP_STREAMLINE_DIR = Join-Path $bin 'streamline' }  # dir\r\n",
            "if ($env:LARP_STREAMLINE_DIR) { $env:LARP_FRAME_GENERATOR = \"streamline\" }  # fg\r\n",
            "$env:LARP_FRAME_GENERATION = \"4\"  # fg\r\n",
        ));
        let mut state = State::default();
        safe_tweaks(&daily, &mut state);
        assert!(state.series_s);
        assert!(!state.effective(&daily, "LARP_FRAME_GENERATION").unwrap().on);
        assert!(!state.effective(&daily, "LARP_FRAME_GENERATOR").unwrap().on);
        assert!(state.effective(&daily, "LARP_STREAMLINE_DIR").unwrap().val.contains("no-streamline"));
        let (out, changed) = model::rewrite(&daily, &state);
        assert_eq!(
            changed,
            [
                "$env:LARP_STREAMLINE_DIR = Join-Path $bin 'no-streamline'  # dir",
                "# if ($env:LARP_STREAMLINE_DIR) { $env:LARP_FRAME_GENERATOR = \"streamline\" }  # fg",
                "# $env:LARP_FRAME_GENERATION = \"4\"  # fg",
            ],
            "the FG guard line is commented whole"
        );
        assert!(out[1].starts_with("# if (") && !out[1].contains("{# $env"));
    }

    #[test]
    fn build_file_names_the_installed_exe() {
        let hash = [0x79, 0xb6, 0xad, 0xff, 0x4e, 0xe5, 0x27, 0xc3, 0x11];
        assert_eq!(build_file_name("ab-1226 79b6adff4ee527c3\n", &hash).as_deref(), Some("ab-1226"));
        assert_eq!(build_file_name("ab-1225 0000000000000000", &hash), None);
        assert_eq!(build_file_name("", &hash), None);
    }

    #[test]
    fn achievement_records_are_read() {
        let file = "# id percent\n123 40\n456 100\n";
        let log = "2026-12-10T09:00:00Z INFO x: achievement progress id=456 percent=30\n2026-12-10T10:00:00Z INFO x: achievement: progress reported id=123 percent=60\n2026-12-10T11:00:00Z INFO x: achievement unlocked id=789\nnoise id=1\n";
        let got = parse_achievements(file, log);
        assert_eq!(got.iter().map(|a| (a.id, a.percent)).collect::<Vec<_>>(), vec![(123, 60), (456, 100), (789, 100)]);
        assert_eq!(got[2].at, "2026-12-10T11:00:00");
        // the layer's own file: a # header, then id<TAB>percent
        let tabbed = parse_achievements("# achievements (id\tpercent)\n1\t100\n3\t40\n", "");
        assert_eq!(tabbed.iter().map(|a| (a.id, a.percent)).collect::<Vec<_>>(), vec![(1, 100), (3, 40)]);
    }

    #[test]
    fn mission_pictures_match_and_encode() {
        assert_eq!(thumb_file("(Autosave) Chapter 2: Island Dreams"), Some("island-dreams.jpg"));
        assert_eq!(thumb_file("Car Service"), None);
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
    }

    #[test]
    fn save_headers_give_mission_and_progress() {
        let mut b = vec![0u8; 296];
        b[..4].copy_from_slice(&[6, 0, 0, 0]);
        b[26..28].copy_from_slice(&(32767u16).to_le_bytes());
        for (i, u) in "(Autosave) Car Service".encode_utf16().enumerate() {
            b[36 + i * 2..38 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        assert_eq!(parse_save_header(&b), Some(("(Autosave) Car Service".to_owned(), 50)));
        b[0] = 7;
        assert_eq!(parse_save_header(&b), None);
    }

    #[test]
    fn final_default_returns_a_mapped_row_to_the_launcher() {
        let text = "frame_rate=40\r\nupscaler=dlss\r\nFRAME_RATE='Default' # last\r\n";
        assert_eq!(
            ini_shadows_in(text),
            vec![("upscaler".into(), "dlss".into())]
        );
        assert_eq!(ini_shadows_with(text, false).len(), 2);
        assert_eq!(ini_shadows_in(&format!("{text}frame_rate=60"))[1].1, "60");
    }

    #[test]
    fn ini_shadows_names_only_non_default_mapped_rows() {
        let text = "[Game]\r\nupscaler=dlss\r\nray_tracing = off\r\nresolution=default\r\nvolume=3\r\nnext_start=safe\r\n";
        let got = ini_shadows_in(text);
        assert_eq!(
            got,
            vec![("upscaler".to_owned(), "dlss".to_owned()), ("ray_tracing".to_owned(), "off".to_owned())]
        );
        // the struct form carries the variable name and what the launcher would set
        let root = scratch("ini-shadows");
        fs::create_dir_all(root.join("play").join("data").join("Title")).unwrap();
        fs::write(root.join("play").join("data").join("Title").join("settings.ini"), text).unwrap();
        let paths = Paths::at(root.clone());
        let daily = Daily::parse("$env:LARP_UPSCALER = \"dlss\"\r\n$env:LARP_RAY_TRACING = \"reduced\"\r\n");
        let mut state = State::default();
        state.set(&daily, "LARP_UPSCALER", false, None);
        let shown = ini_shadows(&paths, &daily, &state);
        assert_eq!(shown.path, "settings.ini");
        assert!(!shown.stamp.is_empty() && !shown.stamp.ends_with(":0"));
        assert_eq!(shown.rows.len(), 2);
        assert_eq!(shown.rows[0].row, "upscaler");
        assert_eq!(shown.rows[0].var, "LARP_UPSCALER");
        assert_eq!(shown.rows[0].ini_value, "dlss");
        assert_eq!(shown.rows[0].launcher_val, None, "a switched-off launcher line sets nothing");
        assert_eq!(shown.rows[1].var, "LARP_RAY_TRACING");
        assert_eq!(shown.rows[1].launcher_val.as_deref(), Some("\"reduced\""));
        let mut fixed = Daily::parse(
            "$env:LARP_LAUNCHER_WINS = \"1\"\r\n$env:LARP_RAY_TRACING = \"reduced\"\r\n",
        );
        fixed.layer = 56;
        let kept = ini_shadows(&paths, &fixed, &State::default());
        assert!(!kept.editable);
        assert_eq!(kept.rows.len(), 1);
        assert_eq!(kept.rows[0].row, "upscaler");
        fixed.layer = 55;
        assert_eq!(ini_shadows(&paths, &fixed, &State::default()).rows.len(), 2);
        // no settings.ini at all: empty rows, no banner
        let empty = ini_shadows(&Paths::at(scratch("ini-missing")), &daily, &state);
        assert!(empty.rows.is_empty() && empty.stamp.is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn ini_shadow_keys_default_and_quotes_are_forgiving() {
        let text = "Upscaler = \"DLSS\"\r\nREFLEX = Default\r\ngraphics = Full ; hi\r\n";
        let got = ini_shadows_in(text);
        assert_eq!(
            got,
            vec![("upscaler".to_owned(), "DLSS".to_owned()), ("graphics".to_owned(), "Full".to_owned())]
        );
        assert_eq!(ini_shadows_in("frame_generator = off ; note\n"), vec![("frame_generator".to_owned(), "off".to_owned())]);
        assert_eq!(ini_shadows_in("\u{feff}upscaler = 'dlss' # x\n"), vec![("upscaler".to_owned(), "dlss".to_owned())]);
        // duplicates: last wins for display
        let dup = ini_shadows_in("upscaler = dlss\nupscaler = fsr\n");
        assert_eq!(dup, vec![("upscaler".to_owned(), "fsr".to_owned())]);
    }

    #[test]
    fn with_rows_default_rewrites_every_occurrence_and_nothing_else() {
        let text = "\u{feff}[Game]\r\nupscaler = \"dlss\" ; chosen\r\nresolution=default\r\nUpscaler  =  \"fsr\" # both\r\nnext_start = safe\r\nvolume = 3\r\n";
        let once = with_rows_default(text, &["upscaler"]);
        assert_eq!(
            once,
            "\u{feff}[Game]\r\nupscaler = default ; chosen\r\nresolution=default\r\nUpscaler  =  default # both\r\nnext_start = safe\r\nvolume = 3\r\n"
        );
        assert_eq!(with_rows_default(&once, &["upscaler"]), once, "idempotent");
        // unrelated rows and CRLF/LF bytes stay as they were
        let lf = "a = 1\nray_tracing = off ; note\nb = 2";
        assert_eq!(with_rows_default(lf, &["ray_tracing"]), "a = 1\nray_tracing = default ; note\nb = 2");
        assert_eq!(with_rows_default(lf, &[]), lf);
    }

    #[test]
    fn row_vars_mirror_launch_ps1() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../package/play/bin/launch.ps1");
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())).replace('\u{feff}', "");
        let start = text.find("$rowVars = @{").expect("launch.ps1 has the rowVars table");
        let block = &text[start..start + text[start..].find('}').expect("rowVars table ends")];
        let rx = Regex::new(r"([a-z0-9_]+)\s*=\s*'((?:LARP_)[A-Z0-9_]+)'").unwrap();
        let mut from_script: Vec<(String, String)> = rx
            .captures_iter(block)
            .map(|m| (m[1].to_owned(), m[2].to_owned()))
            .collect();
        let mut ours: Vec<(String, String)> = ROW_VARS.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        from_script.sort();
        ours.sort();
        assert_eq!(from_script.len(), 27);
        assert_eq!(from_script, ours, "ROW_VARS mirrors launch.ps1's $rowVars");
    }

    #[test]
    fn ini_audit_clean_file_is_silent() {
        let text = "[picture]\nresolution = 3840x2160\nupscaler = dlss\n[untested]\nwater_quality = default\nnext_start = safe\nvolume = 3\nlanguage = en\n";
        let a = ini_audit_in(text);
        assert_eq!(a, IniAudit::default(), "{a:?}");
        assert!(!a.needs_attention(true) && !a.needs_attention(false));
    }

    #[test]
    fn ini_audit_flags_foreign_and_risky_keys_in_either_spelling() {
        let text = "[picture]\nupscaler = dlss\nweather_fix = on\nfog_mode = 2\n[untested]\nped_max_texture_quality = ultra\ntex_lod_scale_lod = 0\ngrass_lod = 1\n";
        let a = ini_audit_in(text);
        assert_eq!(a.unknown_keys, vec!["weather_fix", "fog_mode"]);
        assert_eq!(a.risky_untested, vec!["people_texture_limit", "texture_distance_distant"]);
        assert_eq!(a.untested_count, 3);
        assert!(a.needs_attention(false), "unknown keys flag on any card");
        let risky_only = ini_audit_in("people_texture_limit = ultra\ntexture_distance_distant = 0\n");
        assert!(risky_only.unknown_keys.is_empty() && risky_only.untested_count == 2);
        assert!(risky_only.needs_attention(true) && !risky_only.needs_attention(false));
    }

    #[test]
    fn ini_audit_last_wins_owned_and_forgiving_forms() {
        // last occurrence wins: back to default clears the flag
        let cleared = ini_audit_in("people_texture_limit = ultra\npeople_texture_limit = default\n");
        assert!(cleared.risky_untested.is_empty() && cleared.untested_count == 0, "{cleared:?}");
        // launcher-owned keys are never flagged, whatever they hold
        let owned = ini_audit_in("coop = host\npipeline_cache_dir = C:\\x\nsupport_zip = default\nmultiplayer = on\naudio_buffer = 100\n");
        assert_eq!(owned, IniAudit::default(), "{owned:?}");
        // the stream/card budgets are read from play/options.ini by launch.ps1, so in settings.ini
        // they are dead keys and must be reported rather than silently allowlisted
        let dead = ini_audit_in("stream_budget = 4000\ncard_budget = high\n");
        assert_eq!(dead.unknown_keys, vec!["stream_budget", "card_budget"], "{dead:?}");
        // BOM, quotes, spacing, trailing comments and case are forgiven
        let forgiving = ini_audit_in("\u{feff}PED_MAX_TEXTURE_QUALITY = \"Ultra\" ; note\nGrass_Lod = 1 # x\n");
        assert_eq!(forgiving.risky_untested, vec!["people_texture_limit"]);
        assert_eq!(forgiving.untested_count, 2);
        assert!(forgiving.unknown_keys.is_empty());
        // duplicates in either spelling share one canonical slot, last wins
        let dup = ini_audit_in("ped_max_texture_quality = ultra\npeople_texture_limit = default\n");
        assert!(dup.risky_untested.is_empty() && dup.untested_count == 0, "{dup:?}");
    }

    #[test]
    fn ini_audit_bulk_untested_flags_on_any_card() {
        let keys = ["grass_lod", "water_quality", "tree_quality", "pom_quality", "decal_quality", "fur_display_quality", "tessellation", "particle_quality", "mirror_quality", "lighting_quality"];
        let text = keys.iter().map(|k| format!("{k} = 1\n")).collect::<String>();
        let a = ini_audit_in(&text);
        assert_eq!(a.untested_count, 10);
        assert!(a.risky_untested.is_empty());
        assert!(a.needs_attention(false), "a bulk dump flags even when the card is big");
    }

    #[test]
    fn known_keys_mirror_settings_rs() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/larp-game/src/settings.rs");
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let pic_rx = Regex::new(r#"key:\s*"([^"]+)",\s*\n\s*page:\s*Page::Picture"#).unwrap();
        let mut picture: Vec<&str> = pic_rx.captures_iter(&text).filter_map(|c| c.get(1)).map(|m| m.as_str()).collect();
        picture.sort();
        picture.dedup();
        let mut ours_pic: Vec<&str> = KNOWN_PICTURE.to_vec();
        ours_pic.sort();
        assert_eq!(picture, ours_pic, "KNOWN_PICTURE mirrors settings.rs Page::Picture keys");
        let unt_rx = Regex::new(r#"untested\("([^"]+)""#).unwrap();
        let mut untested: Vec<&str> = unt_rx.captures_iter(&text).filter_map(|c| c.get(1)).map(|m| m.as_str()).collect();
        untested.sort();
        untested.dedup();
        let mut ours_unt: Vec<&str> = KNOWN_UNTESTED.to_vec();
        ours_unt.sort();
        assert_eq!(untested, ours_unt, "KNOWN_UNTESTED mirrors settings.rs untested keys");
        // Legend's rename pairs: every old side is a Causeway key, every new side is not.
        assert_eq!(RENAMED_OLD_TO_NEW.len(), 21);
        for (old, new) in RENAMED_OLD_TO_NEW {
            assert!(KNOWN_UNTESTED.contains(old), "{old} is a Causeway untested key");
            assert!(!KNOWN_UNTESTED.contains(new) && !KNOWN_PICTURE.contains(new), "{new} is not a Causeway key");
        }
        // Every risky canonical key is a Causeway untested key or the new side of a rename.
        for key in RISKY_UNTESTED_CANONICAL {
            assert!(
                KNOWN_UNTESTED.contains(key) || RENAMED_OLD_TO_NEW.iter().any(|(_, n)| n == key),
                "{key} is risky but unknown to Causeway"
            );
        }
    }

    #[test]
    fn scrub_for_export_hides_secrets_codes_and_profiles() {
        let secrets = vec!["sunny-secret".to_owned(), "ab".to_owned()];
        let text = "cache D:\\Profiles\\alex\\pso and C:\\Users\\alex\\x sixm-7k3q-h9dm K7QM-4RTX sunny-secret ab $env:LARP_COOP = \"zzz999\" $env:LARP_COOP = \"host\"";
        let out = scrub_for_export_with_profile(text, &secrets, r"D:\Profiles\alex");
        assert!(out.contains("%USERPROFILE%"), "{out}");
        assert!(out.contains(r"C:\Users\<you>\x"), "{out}");
        assert!(!out.contains("alex") && !out.contains("sunny-secret") && !out.contains("7k3q") && !out.contains("K7QM") && !out.contains("zzz999"), "{out}");
        assert!(out.contains(r#"$env:LARP_COOP = "host""#), "{out}");
    }

    #[test]
    fn scrub_for_export_hides_coop_name_assignments_with_no_secrets() {
        // the switch off/changed case: no secret list carries the name, so the
        // LARP_COOP_NAME= shape alone has to mask quoted and bare values
        let text = "$env:LARP_COOP_NAME = \"Old Pal\" then LARP_COOP_NAME=Other99 and LARP_COOP_NAME = 'Third Name' end";
        let out = scrub_for_export_with_profile(text, &[], "");
        assert!(!out.contains("Old Pal") && !out.contains("Other99") && !out.contains("Third Name"), "{out}");
        assert!(out.contains("LARP_COOP_NAME = <hidden>"), "{out}");
    }

    #[test]
    fn scrub_for_export_hides_lowercase_and_mixed_case_codes_and_secrets() {
        // parity with the frontend: wins.ts redact matches friend codes and exact
        // secrets case-insensitively, so a raw log line in any case must not survive
        let secrets = vec!["Sunny-Secret".to_owned(), "BuddyPal".to_owned()];
        let text = "lower k7qm-4rtx mixed K7qM-4RtX upper K7QM-4RTX sunny-secret SUNNY-SECRET buddypal BUDDYPAL";
        let out = scrub_for_export_with_profile(text, &secrets, "");
        let low = out.to_ascii_lowercase();
        assert!(!low.contains("k7qm") && !low.contains("4rtx"), "{out}");
        assert!(!low.contains("sunny-secret") && !low.contains("buddypal"), "{out}");
        assert!(out.matches("<hidden>").count() >= 6, "{out}");
    }

    fn export_scratch(tag: &str, with_settings: bool) -> (PathBuf, Paths, ExportLogInput, String) {
        let root = scratch(tag);
        let paths = Paths::at(root.clone());
        fs::create_dir_all(paths.logs.parent().unwrap()).unwrap();
        fs::create_dir_all(&paths.logs).unwrap();
        fs::create_dir_all(paths.bin.parent().unwrap()).unwrap();
        fs::create_dir_all(&paths.bin).unwrap();
        fs::write(&paths.exe, b"fake layer exe bytes").unwrap();
        fs::write(paths.logs.join("play-20261214-101500.log"), b"a log line\n").unwrap();
        if with_settings {
            let title = paths.play.join("data").join("Title");
            fs::create_dir_all(&title).unwrap();
            fs::write(
                title.join("settings.ini"),
                "pipeline_cache_dir = C:\\Users\\alex\\cache\npeople_texture_limit = sixm-7k3q-h9dm\ncoop = sunny-secret\n",
            )
            .unwrap();
        }
        let input = ExportLogInput {
            run_name: "play-20261214-101500.log".to_owned(),
            support_text: "report for sunny-secret\n".to_owned(),
            pc_text: "pc sunny-secret\n".to_owned(),
            log_text: "log sixm-7k3q-h9dm\n".to_owned(),
            secrets: vec!["sunny-secret".to_owned()],
        };
        (root, paths, input, "20261214-101500".to_owned())
    }

    fn zip_entries(path: &Path) -> Vec<(String, String)> {
        let bytes = fs::read(path).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut out = Vec::new();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).unwrap();
            let mut s = String::new();
            f.read_to_string(&mut s).unwrap();
            out.push((f.name().to_owned(), s));
        }
        out
    }

    #[test]
    fn export_zip_has_exactly_five_scrubbed_entries() {
        let (root, paths, input, stamp) = export_scratch("export-zip", true);
        let dest = export_logs_inner(&paths, &input, &stamp, r"C:\Users\alex").unwrap();
        assert!(dest.is_file());
        assert_eq!(dest.file_name().unwrap().to_string_lossy(), format!("causeway-export-{stamp}.zip"));
        let entries = zip_entries(&dest);
        let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["README.txt", "support-report.txt", "play-20261214-101500.log", "settings.ini", "pc.txt"]);
        let settings = &entries[3].1;
        assert!(!settings.contains("alex") && !settings.contains("sunny-secret") && !settings.contains("7k3q"), "{settings}");
        assert!(settings.contains("%USERPROFILE%"), "{settings}");
        let pc = &entries[4].1;
        let hex: String = sha256(&paths.exe).unwrap().iter().map(|b| format!("{b:02x}")).collect();
        assert!(pc.contains(&hex) && pc.contains("bytes"), "{pc}");
        assert!(!pc.contains("fake layer exe bytes") && !pc.contains("sunny-secret"), "{pc}");
        // no .part left behind
        let leftovers: Vec<_> = fs::read_dir(&paths.logs).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".part")).collect();
        assert!(leftovers.is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn export_zip_missing_settings_still_has_five_entries_and_missing_log_makes_nothing() {
        let (root, paths, input, stamp) = export_scratch("export-noni", false);
        let dest = export_logs_inner(&paths, &input, &stamp, "").unwrap();
        let entries = zip_entries(&dest);
        assert_eq!(entries.len(), 5);
        assert!(entries[3].1.contains("could not be read"), "{}", entries[3].1);
        assert!(entries[4].1.contains("settings.ini: could not be read"), "{}", entries[4].1);
        let _ = fs::remove_dir_all(root);

        let (root, paths, mut input, stamp) = export_scratch("export-nolog", true);
        input.run_name = "play-20260101-000000.log".to_owned();
        let err = export_logs_inner(&paths, &input, &stamp, "").unwrap_err();
        assert!(format!("{err:#}").contains("That run log is not there, nothing was made"), "{err:#}");
        assert!(!input.secrets.iter().any(|s| format!("{err:#}").contains(s.as_str())), "errors never echo a secret");
        let made: Vec<_> = fs::read_dir(&paths.logs).unwrap().flatten().filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with("causeway-export-")
        }).collect();
        assert!(made.is_empty(), "no zip or .part after a refusal: {made:?}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn export_zip_never_truncates_an_existing_zip() {
        let (root, paths, input, stamp) = export_scratch("export-collide", true);
        let existing = paths.logs.join(format!("causeway-export-{stamp}.zip"));
        fs::write(&existing, b"keep me").unwrap();
        let dest = export_logs_inner(&paths, &input, &stamp, "").unwrap();
        assert_eq!(fs::read(&existing).unwrap(), b"keep me");
        assert_eq!(dest.file_name().unwrap().to_string_lossy(), format!("causeway-export-{stamp}-2.zip"));
        assert!(dest.is_file() && dest != existing);
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn reset_ini_rows_backs_up_and_refuses_stale_stamp() {
        let root = scratch("ini-reset");
        let title = root.join("play").join("data").join("Title");
        fs::create_dir_all(&title).unwrap();
        let ini = title.join("settings.ini");
        let original = "[Game]\r\n# keep this comment\r\nupscaler = \"dlss\"\r\nresolution = default\r\nray_tracing = off ; note\r\nnext_start = safe\r\n";
        fs::write(&ini, original).unwrap();
        let paths = Paths::at(root.clone());
        let daily = Daily::parse("$env:LARP_UPSCALER = \"dlss\"\r\n$env:LARP_RAY_TRACING = \"reduced\"\r\n");
        let state = State::default();
        let shown = ini_shadows(&paths, &daily, &state);
        assert_eq!(shown.rows.len(), 2);
        let mut edits = crate::ini_edit::History::default();
        let all = || crate::ini_edit::Change::Reset { rows: shown.rows.iter().map(|r| r.row.clone()).collect() };
        let backup = edits.edit(&paths, &shown.stamp, all()).unwrap();
        assert_eq!(fs::read_to_string(&backup).unwrap(), original, "the copy holds the original bytes");
        let name = backup.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("settings.ini.causeway-bak-"), "{name}");
        let now = fs::read_to_string(&ini).unwrap();
        assert_eq!(
            now,
            "[Game]\r\n# keep this comment\r\nupscaler = default\r\nresolution = default\r\nray_tracing = default ; note\r\nnext_start = safe\r\n"
        );
        assert!(ini_shadows(&paths, &daily, &state).rows.is_empty(), "banner clears itself");
        // a stale stamp is refused and the file is left as it is
        let changed = "upscaler = dlss\r\n";
        fs::write(&ini, changed).unwrap();
        let err = edits.edit(&paths, "0:1", all()).unwrap_err();
        assert!(format!("{err:#}").contains("changed since this was shown"));
        assert_eq!(fs::read_to_string(&ini).unwrap(), changed);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn same_bytes_and_verify_copy() {
        let root = scratch("same-bytes");
        fs::create_dir_all(&root).unwrap();
        let a = root.join("a.bin");
        let b = root.join("b.bin");
        fs::write(&a, b"hello world").unwrap();
        fs::write(&b, b"hello world").unwrap();
        assert!(same_bytes(&a, &b).unwrap());
        verify_copy(&a, &b).unwrap();
        fs::write(&b, b"hello worle").unwrap();
        assert!(!same_bytes(&a, &b).unwrap());
        assert!(verify_copy(&a, &b).is_err());
        fs::write(&b, b"short").unwrap();
        assert!(!same_bytes(&a, &b).unwrap());
        assert!(same_bytes(&a, &root.join("missing.bin")).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn verify_tree_catches_flipped_missing_and_extra_files() {
        let root = scratch("verify-tree");
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(src.join("slot")).unwrap();
        fs::write(src.join("slot").join("save.bin"), b"abc").unwrap();
        fs::write(src.join("top.txt"), b"top").unwrap();
        copy_tree(&src, &dst).unwrap();
        verify_tree(&src, &dst).unwrap();
        fs::write(dst.join("slot").join("save.bin"), b"axc").unwrap();
        let err = verify_tree(&src, &dst).unwrap_err();
        assert!(format!("{err:#}").contains("save.bin"), "{err:#}");
        fs::write(dst.join("slot").join("save.bin"), b"abc").unwrap();
        fs::remove_file(dst.join("top.txt")).unwrap();
        let err = verify_tree(&src, &dst).unwrap_err();
        assert!(format!("{err:#}").contains("top.txt"), "{err:#}");
        fs::write(dst.join("top.txt"), b"top").unwrap();
        fs::write(dst.join("extra.txt"), b"x").unwrap();
        let err = verify_tree(&src, &dst).unwrap_err();
        assert!(format!("{err:#}").contains("extra.txt"), "{err:#}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn copy_verified_copies_bytes_and_leaves_a_folder_destination_alone() {
        let root = scratch("copy-verified");
        fs::create_dir_all(&root).unwrap();
        let src = root.join("src.ini");
        fs::write(&src, b"one = 1\r\n").unwrap();
        let dst = root.join("dst.ini");
        copy_verified(&src, &dst).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"one = 1\r\n");
        let folder = root.join("a-folder");
        fs::create_dir_all(&folder).unwrap();
        assert!(copy_verified(&src, &folder).is_err());
        assert!(folder.is_dir() && fs::read_dir(&folder).unwrap().next().is_none(), "the folder was left untouched");
        let _ = fs::remove_dir_all(root);
    }
    fn make_backup(paths: &Paths, name: &str, bytes: usize) {
        let dir = backups_dir(paths).join(name);
        fs::create_dir_all(dir.join("slot")).unwrap();
        fs::write(dir.join("slot").join("save.bin"), vec![b'x'; bytes]).unwrap();
    }

    #[test]
    fn prune_keeps_n_newest_auto_and_all_manual_or_before_tags() {
        let root = scratch("prune-tags");
        let paths = Paths::at(root.clone());
        fs::create_dir_all(backups_dir(&paths)).unwrap();
        for i in 1..=15 {
            make_backup(&paths, &format!("auto-20261201-{i:06}"), 10);
        }
        let keepers = ["manual-20261201-000001", "before-import-20261201-000001", "before-friend-save-20261201-000001", "before-restore-20261201-000001"];
        for n in keepers {
            make_backup(&paths, n, 7);
        }
        make_backup(&paths, "notes", 3);
        make_backup(&paths, "auto-20261201-000016.partial", 5);
        let backups = backups_dir(&paths);
        let report = prune_backups(&paths, 10).unwrap();
        let expect: Vec<String> = (1..=5).map(|i| format!("auto-20261201-{i:06}")).collect();
        assert_eq!(report.deleted, expect);
        assert_eq!(report.freed, 50);
        assert_eq!(report.kept_auto, 10);
        for i in 1..=5 {
            assert!(!backups.join(format!("auto-20261201-{i:06}")).exists());
        }
        for i in 6..=15 {
            assert!(backups.join(format!("auto-20261201-{i:06}")).is_dir());
        }
        for n in keepers {
            assert!(backups.join(n).is_dir(), "{n} is never pruned");
        }
        assert!(backups.join("notes").is_dir());
        assert!(backups.join("auto-20261201-000016.partial").is_dir());
        let info = saves_info(&paths);
        assert_eq!((info.auto_count, info.auto_bytes), (10, 100));
        assert_eq!((info.pruneable_count, info.pruneable_bytes, info.keep_auto), (0, 0, 10));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_keep_all_and_empty_are_noops() {
        let empty = scratch("prune-empty");
        let paths = Paths::at(empty.clone());
        let report = prune_backups(&paths, 10).unwrap();
        assert!(report.deleted.is_empty() && report.freed == 0 && report.kept_auto == 0);
        let root = scratch("prune-keepall");
        let paths = Paths::at(root.clone());
        fs::create_dir_all(backups_dir(&paths)).unwrap();
        for i in 1..=12 {
            make_backup(&paths, &format!("auto-20261201-{i:06}"), 3);
        }
        for keep in [usize::MAX, 0] {
            let report = prune_backups(&paths, keep).unwrap();
            assert!(report.deleted.is_empty(), "keep {keep} deletes nothing");
            assert_eq!(report.kept_auto, 12);
        }
        for i in 1..=12 {
            assert!(backups_dir(&paths).join(format!("auto-20261201-{i:06}")).is_dir());
        }
        // saved as 0 (keep all): the page sees keepAuto 0 and nothing pruneable
        paths.save_state(&State { backup_keep: Some(0), ..State::default() }).unwrap();
        let info = saves_info(&paths);
        assert_eq!((info.pruneable_count, info.keep_auto), (0, 0), "0 is the keep-all sentinel shown to the page");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_never_touches_partial_or_unknown_dirs() {
        let root = scratch("prune-unknown");
        let paths = Paths::at(root.clone());
        fs::create_dir_all(backups_dir(&paths)).unwrap();
        make_backup(&paths, "auto-20261201-000001", 1);
        make_backup(&paths, "auto-20261201-000002", 2);
        make_backup(&paths, "auto-20261201-000003.partial", 3);
        make_backup(&paths, "notes", 4);
        make_backup(&paths, "manual-20261201-000001", 5);
        let report = prune_backups(&paths, 1).unwrap();
        assert_eq!(report.deleted, ["auto-20261201-000001"]);
        assert!(backups_dir(&paths).join("auto-20261201-000002").is_dir());
        assert!(backups_dir(&paths).join("auto-20261201-000003.partial").is_dir());
        assert!(backups_dir(&paths).join("notes").is_dir());
        assert!(backups_dir(&paths).join("manual-20261201-000001").is_dir());
        let info = saves_info(&paths);
        assert_eq!(info.auto_count, 1, "the .partial folder is not counted");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_backup_rejects_traversal_partial_and_outside_names() {
        let root = scratch("delete-bad");
        let paths = Paths::at(root.clone());
        fs::create_dir_all(backups_dir(&paths)).unwrap();
        make_backup(&paths, "manual-20261201-000001", 4);
        let outside = root.join("data");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep.bin"), b"keep").unwrap();
        for bad in ["../data", "..\\data", "auto-x.partial", "C:\\x", "", ".hidden", "missing"] {
            assert!(delete_backup(&paths, bad).is_err(), "{bad:?}");
        }
        assert!(backups_dir(&paths).join("manual-20261201-000001").is_dir());
        assert_eq!(fs::read(outside.join("keep.bin")).unwrap(), b"keep");
        let freed = delete_backup(&paths, "manual-20261201-000001").unwrap();
        assert_eq!(freed, 4);
        assert!(!backups_dir(&paths).join("manual-20261201-000001").exists());
        let leftovers: Vec<_> = fs::read_dir(backups_dir(&paths))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".deleting-"))
            .collect();
        assert!(leftovers.is_empty(), "no half-deleted folder keeps a name");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn auto_backup_then_prune_bounds_the_count() {
        let root = scratch("prune-loop");
        let paths = Paths::at(root.clone());
        fs::create_dir_all(saves_dir(&paths).join("slot")).unwrap();
        fs::write(saves_dir(&paths).join("slot").join("save.bin"), b"abc").unwrap();
        let manual = backup_saves(&paths, "manual").unwrap();
        for _ in 0..12 {
            backup_saves(&paths, "auto").unwrap();
        }
        let info = saves_info(&paths);
        assert_eq!((info.auto_count, info.keep_auto), (12, 10));
        assert_eq!((info.pruneable_count, info.pruneable_bytes), (2, 6));
        let report = prune_backups(&paths, 10).unwrap();
        assert_eq!(report.deleted.len(), 2);
        assert_eq!((report.freed, report.kept_auto), (6, 10));
        let info = saves_info(&paths);
        assert_eq!(info.auto_count, 10);
        assert_eq!(info.pruneable_count, 0);
        assert_eq!(info.count, 11, "10 automatic and the manual copy");
        assert!(backups_dir(&paths).join(&manual).is_dir());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn save_backups_copy_the_saves_and_leave_them_alone() {
        // a fresh scratch folder per run, under the temp folder
        let root = std::env::temp_dir().join(format!("causeway-test-saves-{}-{}", std::process::id(), nanos(Some(SystemTime::now()))));
        let paths = Paths::at(root);
        fs::create_dir_all(saves_dir(&paths).join("slot")).unwrap();
        fs::write(saves_dir(&paths).join("slot").join("save.bin"), b"abc").unwrap();
        let manual = backup_saves(&paths, "manual").unwrap();
        assert_eq!(fs::read(backups_dir(&paths).join(&manual).join("slot").join("save.bin")).unwrap(), b"abc");
        let auto = backup_saves(&paths, "auto").unwrap();
        assert!(auto.starts_with("auto-") && auto != manual);
        let info = saves_info(&paths);
        assert_eq!((info.count, info.bytes), (2, 6));
        assert_eq!(fs::read(saves_dir(&paths).join("slot").join("save.bin")).unwrap(), b"abc");
        // restore: the saves there now are kept as before-restore-*, the backup comes back
        fs::write(saves_dir(&paths).join("slot").join("save.bin"), b"new").unwrap();
        let kept = restore_saves(&paths, &manual).unwrap();
        assert_eq!(fs::read(saves_dir(&paths).join("slot").join("save.bin")).unwrap(), b"abc");
        assert_eq!(fs::read(backups_dir(&paths).join(&kept).join("slot").join("save.bin")).unwrap(), b"new");
        assert!(restore_saves(&paths, "..\\data").is_err());
    }

    fn scratch(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("causeway-test-{tag}-{}-{}", std::process::id(), nanos(Some(SystemTime::now()))))
    }

    #[test]
    fn both_layouts_are_found_and_the_release_one_wins() {
        let old = scratch("layout-old");
        fs::create_dir_all(old.join("play").join("bin")).unwrap();
        fs::write(old.join("play").join("bin").join("launch-200-fix.ps1"), "x").unwrap();
        let p = Paths::at(old.clone());
        assert!(p.found);
        assert_eq!((p.script_name().as_str(), p.exe_name().as_str(), p.exe_stem().as_str()), ("launch-200-fix.ps1", "larp-200-fix.exe", "larp-200-fix"));
        // the release zip's names, beside the old ones: launch.ps1 and larp.exe are used
        fs::write(old.join("play").join("bin").join("launch.ps1"), "x").unwrap();
        let p = Paths::at(old.clone());
        assert_eq!((p.script_name().as_str(), p.exe_name().as_str()), ("launch.ps1", "larp.exe"));
        assert_eq!(p.src, old.join("play").join("bin").join("launch.ps1"));
        // neither: not found, and nothing is guessed
        let none = scratch("layout-none");
        assert!(!Paths::at(none.clone()).found);
        assert!(!is_root(&none));
        assert!(!is_root(Path::new(r"relative\play")));
        let _ = fs::remove_dir_all(&old);
    }

    #[test]
    fn the_root_is_beside_the_exe_or_the_picked_one() {
        let root = scratch("root");
        fs::create_dir_all(root.join("play").join("bin")).unwrap();
        fs::create_dir_all(root.join("launcher")).unwrap();
        fs::write(root.join("play").join("bin").join("launch.ps1"), "x").unwrap();
        let exe = root.join("launcher").join("causeway.exe");
        assert_eq!(find_root(Some(&exe), None), Some(root.clone()));
        // the exe in the root itself
        assert_eq!(find_root(Some(&root.join("causeway.exe")), None), Some(root.clone()));
        // installed elsewhere: the folder from root.txt, only when it is a Causeway folder
        let elsewhere = scratch("installed").join("Causeway").join("causeway.exe");
        let txt = format!("\u{feff}{}\r\n", root.display());
        assert_eq!(find_root(Some(&elsewhere), Some(&txt)), Some(root.clone()));
        let not_root = scratch("not-a-root");
        fs::create_dir_all(&not_root).unwrap();
        let bad = format!("{}\r\n", not_root.display());
        assert_ne!(find_root(Some(&elsewhere), Some(&bad)), Some(not_root.clone()));
        assert_eq!(root_from_file(&bad), None);
        let _ = fs::remove_dir_all(&not_root);
        // root.txt is written only for a Causeway folder
        let file = scratch("rootfile").join("root.txt");
        assert!(write_root_file(&file, &scratch("nothing-here")).is_err());
        assert!(!file.exists());
        write_root_file(&file, &root).unwrap();
        assert_eq!(root_from_file(&fs::read_to_string(&file).unwrap()), Some(root.clone()));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn the_log_is_read_for_achievements_only_where_it_grew() {
        use std::io::Write;
        let dir = scratch("achlog");
        fs::create_dir_all(&dir).unwrap();
        let log = dir.join("play.log");
        fs::write(&log, "2026-12-13T10:00:00 achievement progress id=5 percent=40\nnoise\n").unwrap();
        assert_eq!(achievement_log_lines(&log), "2026-12-13T10:00:00 achievement progress id=5 percent=40");
        // a half-written line waits; once whole it is read, and the old lines are not read twice
        let mut f = fs::OpenOptions::new().append(true).open(&log).unwrap();
        f.write_all(b"2026-12-13T10:05:00 achievement unlocked id=5").unwrap();
        f.flush().unwrap();
        assert_eq!(achievement_log_lines(&log).lines().count(), 1);
        f.write_all(b"\n").unwrap();
        f.flush().unwrap();
        let got = parse_achievements("", &achievement_log_lines(&log));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].percent, 100);
        drop(f);
        // a shorter log is a new one: read from the start
        fs::write(&log, "2026-12-13T11:00:00 achievement progress id=7 percent=10\n").unwrap();
        assert_eq!(achievement_log_lines(&log), "2026-12-13T11:00:00 achievement progress id=7 percent=10");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_restore_leaves_the_saves_and_no_partial_copy() {
        let root = scratch("restore-fail");
        let paths = Paths::at(root.clone());
        fs::create_dir_all(saves_dir(&paths).join("slot")).unwrap();
        fs::write(saves_dir(&paths).join("slot").join("save.bin"), b"abc").unwrap();
        let name = backup_saves(&paths, "manual").unwrap();
        // a copy left by an earlier failed restore, with a file the backup does not have
        let stale = paths.play.join("data.restoring");
        fs::create_dir_all(&stale).unwrap();
        fs::write(stale.join("stray.bin"), b"old").unwrap();
        fs::write(saves_dir(&paths).join("slot").join("save.bin"), b"new").unwrap();
        restore_saves(&paths, &name).unwrap();
        assert_eq!(fs::read(saves_dir(&paths).join("slot").join("save.bin")).unwrap(), b"abc");
        assert!(!saves_dir(&paths).join("stray.bin").exists(), "an old partial copy is never merged in");
        let left: Vec<_> = fs::read_dir(&paths.play).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("data.restoring")).collect();
        assert!(left.is_empty());
        // a backup that can not be read: the saves stay exactly where they are
        let before = fs::read(saves_dir(&paths).join("slot").join("save.bin")).unwrap();
        assert!(restore_saves(&paths, "missing-backup").is_err());
        assert_eq!(fs::read(saves_dir(&paths).join("slot").join("save.bin")).unwrap(), before);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_frame_cap_keeps_the_other_options_and_an_unreadable_state_is_not_saved_over() {
        let root = scratch("options");
        let paths = Paths::at(root.clone());
        fs::create_dir_all(&paths.play).unwrap();
        fs::write(&paths.options, "vsync = 1\r\nframe_rate = 30\r\n").unwrap();
        let before = fs::read(&paths.options).unwrap();
        assert!(paths.set_reviewed_frame_rate(60, Some("stale")).is_err());
        assert_eq!(fs::read(&paths.options).unwrap(), before);
        let current = paths.frame_rate();
        paths.set_reviewed_frame_rate(60, Some(&current)).unwrap();
        let text = fs::read_to_string(&paths.options).unwrap();
        assert!(text.contains("vsync = 1") && text.contains("60"), "{text}");
        assert!(!state_sibling(&paths.options, ".tmp").exists());
        // launcher.json there but unreadable (a folder in its place): edits are refused, not saved over
        fs::create_dir_all(&paths.state).unwrap();
        assert!(paths.load_state_for_edit(&Daily::parse("")).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn newest_backup_copies_to_a_picked_folder_only_outside_the_saves() {
        let root = std::env::temp_dir().join(format!("causeway-test-copyto-{}-{}", std::process::id(), nanos(Some(SystemTime::now()))));
        let paths = Paths::at(root.clone());
        fs::create_dir_all(saves_dir(&paths).join("slot")).unwrap();
        fs::write(saves_dir(&paths).join("slot").join("save.bin"), b"abc").unwrap();
        let dest = root.join("usb");
        fs::create_dir_all(&dest).unwrap();
        assert!(copy_newest_backup_to(&paths, &dest).is_err(), "no backup yet");
        let name = backup_saves(&paths, "manual").unwrap();
        let got = copy_newest_backup_to(&paths, &dest).unwrap();
        assert_eq!(got, name);
        assert_eq!(fs::read(dest.join(&got).join("slot").join("save.bin")).unwrap(), b"abc");
        let again = copy_newest_backup_to(&paths, &dest).unwrap();
        assert_ne!(again, got, "an existing copy is never overwritten");
        assert!(copy_newest_backup_to(&paths, &saves_dir(&paths)).is_err());
        assert!(copy_newest_backup_to(&paths, &backups_dir(&paths)).is_err());
        assert!(copy_newest_backup_to(&paths, &root.join("missing")).is_err());
        assert_eq!(fs::read(saves_dir(&paths).join("slot").join("save.bin")).unwrap(), b"abc");
    }

    #[test]
    fn state_file_is_written_whole_and_falls_back_when_damaged() {
        let root = std::env::temp_dir().join(format!("causeway-test-state-{}-{}", std::process::id(), nanos(Some(SystemTime::now()))));
        let paths = Paths::at(root.clone());
        let bak = state_sibling(&paths.state, ".bak");
        let tmp = state_sibling(&paths.state, ".tmp");
        // no file yet: no choices and no note
        assert_eq!(paths.read_state_file(), (State::default(), None));
        let first = State { series_s: true, ..State::default() };
        let second = State { intro: true, ..State::default() };
        paths.save_state(&first).unwrap();
        assert!(!bak.exists(), "nothing to keep on the first save");
        paths.save_state(&second).unwrap();
        assert!(!tmp.exists(), "the temp file is renamed away");
        assert_eq!(paths.read_state_file(), (second.clone(), None));
        assert_eq!(State::parse_json(&fs::read_to_string(&bak).unwrap()), Some(first.clone()), "one copy of the file before");
        // a cut-off launcher.json: the copy comes back, with a note
        fs::write(&paths.state, "{\"overrides\":{\"LARP_X\":").unwrap();
        let (got, note) = paths.read_state_file();
        assert_eq!(got, first);
        assert!(note.is_some_and(|n| n.contains("damaged")));
        // the next save does not push the good copy out with the damaged file
        paths.save_state(&second).unwrap();
        assert_eq!(State::parse_json(&fs::read_to_string(&bak).unwrap()), Some(first));
        // both damaged: no choices, with a note
        fs::write(&paths.state, b"\xff\xfe not json").unwrap();
        fs::write(&bak, "").unwrap();
        let (got, note) = paths.read_state_file();
        assert_eq!(got, State::default());
        assert!(note.is_some_and(|n| n.contains("back to daily")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn save_preserves_unreadable_config_bytes_before_overwriting() {
        let root = std::env::temp_dir().join(format!("causeway-test-unreadable-{}-{}", std::process::id(), nanos(Some(SystemTime::now()))));
        let paths = Paths::at(root.clone());
        fs::create_dir_all(paths.state.parent().unwrap()).unwrap();
        let corrupt = b"{\"overrides\":{\"LARP_X\":";
        fs::write(&paths.state, corrupt).unwrap();
        let state = State { series_s: true, ..State::default() };
        paths.save_state(&state).unwrap();
        let backup = paths.state.with_file_name("launcher.json.unreadable");
        assert_eq!(fs::read(&backup).unwrap(), corrupt);
        assert_eq!(paths.read_state_file(), (state.clone(), None));
        paths.save_state(&state).unwrap();
        assert!(!paths.state.with_file_name("launcher.json.unreadable.1").exists(), "a parseable save adds no backup");
        fs::write(&paths.state, b"\xff\xfe not json").unwrap();
        paths.save_state(&state).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), corrupt);
        assert_eq!(fs::read(paths.state.with_file_name("launcher.json.unreadable.1")).unwrap(), b"\xff\xfe not json");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn shader_packs_lists_only_the_test_folders() {
        let root = std::env::temp_dir().join(format!("causeway-test-packs-{}", std::process::id()));
        let packs = root.join("play").join("shader-packs");
        for dir in ["grp-post", "forks", "forks-src", "safe-guess", "grp-gi-lighting", "grp-it's"] {
            fs::create_dir_all(packs.join(dir)).unwrap();
        }
        fs::write(packs.join("grp-file"), b"a file, not a folder").unwrap();
        fs::write(packs.join("GROUPS.md"), "# groups\n## gi-lighting (23)\n## Test\n").unwrap();
        let got = shader_packs(&Paths::at(root.clone()));
        let _ = fs::remove_dir_all(&root);
        let dirs: Vec<&str> = got.iter().map(|p| p.dir.as_str()).collect();
        assert_eq!(dirs, ["safe-guess", "forks", "grp-gi-lighting", "grp-post"]);
        assert_eq!(got[2].val, r"Join-Path $here 'shader-packs\grp-gi-lighting'");
        assert_eq!(got[2].about, "The default set + 23 rewritten shaders");
        assert_eq!(got[3].about, "");
        // no folder at all is no packs, not an error
        assert!(shader_packs(&Paths::at(root)).is_empty());
    }

    #[test]
    fn system_log_format_is_redacted_and_bounded() {
        let info = SystemLogInfo {
            stamp: "2026-12-15 10:11:12".into(),
            os_build: "10.0.22631".into(),
            gpu_name: "ACME Pixel 9000 C:\\Users\\alice\\secret".into(),
            gpu_driver: "621.24".into(),
            gpu_driver_date: "2026-01-02".into(),
            cpu_name: "ACME CPU 9000 sixm-abcd-1234".into(),
            cores: 8,
            logical: 16,
            ram_gb: 32,
            ram_configured_mts: 4800,
            ram_rated_mts: 6000,
            launcher_version: "9.9.9".into(),
            layer_build: "ab-0000".into(),
            console: "Series X".into(),
            show_console: false,
            options: vec![("resolution".into(), "2560x1440".into()), ("invite code".into(), "sixm-abcd-1234 C:\\Users\\alice\\pc".into())],
        };
        let out = format_system_log(&info);
        assert!(out.contains("os build: 10.0.22631"), "{out}");
        assert!(out.contains("gpu driver: 621.24, 2026-01-02"), "{out}");
        assert!(out.contains("cpu: ACME CPU 9000 <hidden> (8 cores, 16 logical processors)"), "{out}");
        assert!(out.contains("ram: 32 GB, configured 4800 MT/s, rated 6000 MT/s"), "{out}");
        assert!(out.contains("resolution: 2560x1440"), "{out}");
        // no user name, no path, no invite/code token survives
        assert!(!out.contains("alice") && !out.contains("secret") && !out.contains("sixm-"), "{out}");
        assert!(!out.contains('\\'), "{out}");
        assert!(out.len() <= SYSTEM_LOG_MAX_BYTES, "{}", out.len());
        // empty fields read unknown, never blank secrets
        let bare = format_system_log(&SystemLogInfo::default());
        assert!(bare.contains("os build: unknown") && bare.contains("gpu: unknown"), "{bare}");
    }

    #[test]
    fn system_log_options_are_the_effective_ones() {
        let daily = Daily::parse(concat!(
            "$env:LARP_RESOLUTION = \"1920x1080\"\r\n",
            "$env:LARP_UPSCALER = \"dlss\"\r\n",
            "$env:LARP_FRAME_GENERATION = \"4\"\r\n",
            "$env:LARP_RAY_TRACING = \"reduced\"\r\n",
        ));
        let mut state = State::default();
        state.set(&daily, "LARP_UPSCALER", true, Some("\"fsr\"".into()));
        state.set(&daily, "LARP_FRAME_GENERATION", false, None);
        let opts = system_log_options(&daily, &state);
        assert!(opts.contains(&("resolution".into(), "1920x1080".into())), "{opts:?}");
        assert!(opts.contains(&("upscaler".into(), "fsr".into())), "{opts:?}");
        assert!(opts.contains(&("frame generation".into(), "off".into())), "{opts:?}");
        assert!(opts.contains(&("ray tracing".into(), "reduced".into())), "{opts:?}");
        assert!(!opts.iter().any(|(k, _)| k == "frame generator"), "{opts:?}");
    }

    #[test]
    fn system_log_is_written_to_the_logs_folder() {
        let root = std::env::temp_dir().join(format!("causeway-test-syslog-{}-{}", std::process::id(), nanos(Some(SystemTime::now()))));
        let paths = Paths::at(root.clone());
        let daily = Daily::parse("$env:LARP_RESOLUTION = \"1920x1080\"\r\n");
        write_system_log(&paths, &daily, &State::default(), None);
        let mut names: Vec<String> = fs::read_dir(&paths.logs).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.retain(|n| n.starts_with("system-") && n.ends_with(".log"));
        assert_eq!(names.len(), 1, "{names:?}");
        let text = fs::read_to_string(paths.logs.join(&names[0])).unwrap();
        assert!(text.len() <= SYSTEM_LOG_MAX_BYTES, "{}", text.len());
        assert!(text.contains("launcher version:"), "{text}");
        assert!(text.contains("frame cap: 60"), "{text}");
        assert!(text.contains("resolution: 1920x1080"), "{text}");
        // the temp root path (a user folder) never reaches the file
        assert!(!text.contains(&root.to_string_lossy().into_owned()), "{text}");
        let _ = fs::remove_dir_all(&root);
    }
}
