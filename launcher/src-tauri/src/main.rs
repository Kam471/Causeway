// Causeway: a launcher for play\bin\launch-200-fix.ps1.
// A modified version of the VODKA launcher by skuza and contributors
// (https://github.com/skuza-oss/vodka), GPL-3.0-or-later. Modified 2026-12-09. See CREDITS.md.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod achicons;
mod autoset;
mod gpu_apps;
mod cachecard;
mod coop_recap;
mod deps;
mod discord;
mod gamefiles;
mod ini_edit;
mod foreign;
mod f10;
mod mfg_unlocker;
mod model;
mod net;
mod online;
mod payload;
mod pcsetup;
mod precompile;
mod presets;
mod profiles;
mod local_edit;
mod recap;
mod session_perf;
mod rig;
mod saveimport;
mod saveshare;
mod shortcut;
mod update;
mod varweather;
mod window_state;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, State};
use tauri_plugin_notification::NotificationExt;

use model::Value;
use rig::Paths;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PendingLayer {
    version: Option<u32>,
    build: Option<String>,
    rebuild: bool,
}

struct App {
    paths: Paths,
    /// one writer of launcher.json at a time
    io: Mutex<()>,
    /// (exe mtime, build name): the hash runs again only when the exe changes
    build: Mutex<(u128, String)>,
    /// summaries of the run logs, read again only when a log changes
    runs: Mutex<rig::RunCache>,
    history: Mutex<recap::HistoryCache>,
    in_game: Mutex<ini_edit::History>,
    /// previous launcher choices and settings.ini bytes for one-step preset restore
    preset_undo: Mutex<Option<presets::Undo>>,
    /// the last quick check of the game files, for build_id
    game_check: Mutex<Option<gamefiles::Report>>,
    /// one line when the bundled game files were installed or updated this session
    payload_note: Mutex<Option<String>>,
    /// the bundled payload was checked against this play folder already
    payload_checked: Mutex<bool>,
    /// installed/updated/current/payload-older/deferred-game-running of the last check
    payload_status: Mutex<Option<String>>,
    /// a bundled layer update waiting for the player: pipelines need a rebuild, or auto layer updates are off
    payload_pending: Mutex<Option<PendingLayer>>,
}

type Reply<T> = std::result::Result<T, String>;

fn reply<T>(result: Result<T>) -> Reply<T> {
    result.map_err(|e| format!("{e:#}"))
}

impl App {
    fn build(&self) -> String {
        let stamp = rig::exe_stamp(&self.paths);
        let mut cache = self.build.lock().unwrap();
        if cache.0 != stamp || cache.1.is_empty() {
            *cache = (stamp, rig::build_name_cached(&self.paths));
        }
        cache.1.clone()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SwitchView {
    name: String,
    note: String,
    section: String,
    lines: Vec<model::Line>,
    shader_auto: bool,
    def: Value,
    eff: Value,
    overridden: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileView {
    name: String,
    frame_rate: Option<u32>,
    revision: String,
    /// switches it changes, and how many of those the daily script does not have now
    count: usize,
    missing: usize,
    series_s: bool,
    intro: bool,
    /// the choices are this profile right now
    active: bool,
    names: Vec<String>,
}

fn profile_views(daily: &model::Daily, state: &model::State, fps: &str) -> Vec<ProfileView> {
    state
        .profiles
        .iter()
        .map(|(name, p)| ProfileView {
            name: name.clone(),
            frame_rate: p.frame_rate,
            revision: p.revision(),
            count: p.overrides.len(),
            missing: p.overrides.keys().filter(|k| !daily.contains(k) && !model::is_optional_switch(k)).count(),
            series_s: p.series_s,
            intro: p.intro,
            active: state.profile_active(daily, name)
                && p.frame_rate.is_none_or(|cap| cap.to_string() == fps),
            names: p.overrides.keys().cloned().collect(),
        })
        .collect()
}

/// Same places the layer looks for NVIDIA's Reflex 2 runtime: explicit env paths, play\bin\dlss
/// and play\bin\streamline, then NVIDIA's NGX latewarp folder. The DLL is never bundled.
fn find_latewarp_in(dir: &Path, name: &str, depth: usize) -> bool {
    if depth == 0 || !dir.is_dir() {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)) {
            return true;
        }
        if p.is_dir() && find_latewarp_in(&p, name, depth - 1) {
            return true;
        }
    }
    false
}

fn latewarp_dll_present(paths: &Paths) -> bool {
    const DLL: &str = "nvngx_latewarp.dll";
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(v) = std::env::var("LARP_FRAME_WARP_DLL") {
        let p = PathBuf::from(v.trim());
        if p.is_file() {
            return true;
        }
        if !v.trim().is_empty() {
            dirs.push(p);
        }
    }
    for var in ["LARP_LATEWARP_PATH", "LARP_DLSS_PATH", "LARP_STREAMLINE_DIR"] {
        if let Ok(v) = std::env::var(var) {
            if !v.trim().is_empty() {
                dirs.push(PathBuf::from(v.trim()));
            }
        }
    }
    dirs.push(paths.bin.join("dlss"));
    dirs.push(paths.bin.join("streamline"));
    for dir in dirs {
        let dll = if dir.is_file() { dir } else { dir.join(DLL) };
        if dll.is_file() {
            return true;
        }
    }
    find_latewarp_in(Path::new(r"C:\ProgramData\NVIDIA\NGX\models\latewarp"), DLL, 4)
}

// Only the standard folder is checked. The layer authenticates and
// loads these libraries at launch. The launcher never loads them.
fn streamline_files(bin: &Path) -> bool {
    let dir = bin.join("streamline");
    ["sl.interposer.dll", "sl.common.dll", "sl.dlss_g.dll", "sl.reflex.dll", "sl.pcl.dll", "nvngx_dlssg.dll"]
        .iter()
        .all(|name| dir.join(name).is_file())
}

#[test]
fn streamline_for_frame_generation_requires_the_plugins_and_model() {
    let bin = std::env::temp_dir().join(format!("causeway-sl-{}-{}", std::process::id(),
        std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos()));
    let dir = bin.join("streamline");
    assert!(!streamline_files(&bin));
    std::fs::create_dir_all(&dir).unwrap();
    let names = ["sl.interposer.dll", "sl.common.dll", "sl.dlss_g.dll", "sl.reflex.dll", "sl.pcl.dll", "nvngx_dlssg.dll"];
    for name in names {
        assert!(!streamline_files(&bin));
        std::fs::write(dir.join(name), []).unwrap();
    }
    assert!(streamline_files(&bin));
    for name in names {
        std::fs::remove_file(dir.join(name)).unwrap();
        assert!(!streamline_files(&bin));
    }
    std::fs::remove_dir(dir).unwrap();
    std::fs::remove_dir(bin).unwrap();
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    paths: Paths,
    error: Option<String>,
    /// one line when launcher.json was damaged and a fallback copy (or no choices) was used
    state_note: Option<String>,
    review_key: String,
    weather_on: bool,
    switches: Vec<SwitchView>,
    series_s: bool,
    intro: bool,
    profiles: Vec<ProfileView>,
    hardware_presets: Vec<presets::PresetView>,
    preset_restore: Option<String>,
    frame_rate: String,
    rollbacks: Vec<rig::Rollback>,
    shader_packs: Vec<rig::ShaderPack>,
    src_stamp: String,
    running: bool,
    build: String,
    version: String,
    /// settings.ini rows that override the launcher's switches (detector for the Play banner)
    ini_shadows: rig::IniShadows,
    /// nvngx_latewarp.dll found for Reflex 2 Frame Warp (never bundled)
    latewarp_dll: bool,
    streamline_files: bool,
    /// one line when the bundled game files were just installed or updated
    payload_note: Option<String>,
    /// installed/updated/current/payload-older/deferred-game-running, when known
    payload_status: Option<String>,
    /// a bundled layer update waiting for a Yes/No choice (pipelines) or a manual click
    layer_pending: Option<PendingLayer>,
    /// A custom script and executable are managed outside the release zip.
    manual_layer: bool,
    mfg_unlocker: MfgUnlockerView,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MfgUnlockerView {
    installed: Vec<&'static str>,
    download_label: &'static str,
}

fn snapshot(app: &App) -> Snapshot {
    let p = &app.paths;
    let frame_rate = p.frame_rate();
    let stamp = p.src_stamp();
    let build = app.build();
    let (switches, state, profiles, ini_shadows, error, state_note, review_key, hardware_presets, preset_restore) = match p.read_daily() {
        Ok(daily) => {
            let (state, state_note) = p.load_state_noted(&daily);
            let mut views: Vec<SwitchView> = daily
                .switches
                .iter()
                .map(|s| {
                    let def = daily.default_of(&s.name).unwrap();
                    let eff = state.effective(&daily, &s.name).unwrap();
                    SwitchView {
                        name: s.name.clone(),
                        note: s.note.clone(),
                        section: s.section.clone(),
                        lines: s.lines.clone(),
                        shader_auto: daily.automatic_shaders(s),
                        def,
                        eff,
                        overridden: state.overrides.contains_key(&s.name),
                    }
                })
                .collect();
            // Optional switches may have no line in a customized daily script. Show
            // them anyway so the launcher can opt in without editing the user's launch script;
            // their choices are written into the generated run copy only.
            let layer = daily.layer;
            for opt in model::optional_switches() {
                if !opt.visible(layer, state.overrides.contains_key(opt.name)) {
                    continue;
                }
                if !views.iter().any(|v| v.name == opt.name) {
                    let def = model::optional_default(opt.name).unwrap_or_else(|| Value { on: false, val: String::new() });
                    let eff = state.effective(&daily, opt.name).unwrap_or_else(|| def.clone());
                    views.push(SwitchView {
                        name: opt.name.to_owned(),
                        note: opt.note.to_owned(),
                        section: opt.section.to_owned(),
                        shader_auto: false,
                        lines: vec![model::Line { index: 0, off: opt.line_off, val: opt.line_val.to_owned(), note: String::new() }],
                        def,
                        eff,
                        overridden: state.overrides.contains_key(opt.name),
                    });
                }
            }
            let profiles = profile_views(&daily, &state, &frame_rate);
            let mut ini_shadows = rig::ini_shadows(p, &daily, &state);
            ini_shadows.can_undo = app.in_game.lock().unwrap_or_else(|e| e.into_inner()).can_undo(&ini_shadows.stamp);
            let review_key = state.review_key(&daily);
            let hardware_presets = presets::views(p, &daily, &state);
            let preset_restore = {
                let undo = app.preset_undo.lock().unwrap_or_else(|e| e.into_inner());
                if presets::can_restore(undo.as_ref(), &state, &daily, &frame_rate, &ini_shadows.stamp) {
                    undo.as_ref().map(|u| u.label.to_owned())
                } else {
                    None
                }
            };
            (views, state, profiles, ini_shadows, None, state_note, review_key, hardware_presets, preset_restore)
        }
        Err(e) => (Vec::new(), model::State::default(), Vec::new(), rig::IniShadows::default(), Some(format!("{e:#}")), None, String::new(), Vec::new(), None),
    };
    Snapshot {
        paths: p.clone(),
        error,
        state_note,
        review_key,
        weather_on: varweather::chosen(&state),
        switches,
        series_s: state.series_s,
        intro: state.intro,
        profiles,
        hardware_presets,
        preset_restore,
        frame_rate,
        rollbacks: rig::rollbacks(p),
        shader_packs: rig::shader_packs(p),
        src_stamp: stamp,
        running: game_up(),
        build,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        ini_shadows,
        latewarp_dll: latewarp_dll_present(p),
        streamline_files: streamline_files(&p.bin),
        payload_note: app.payload_note.lock().unwrap().clone(),
        payload_status: app.payload_status.lock().unwrap().clone(),
        layer_pending: app.payload_pending.lock().unwrap().clone(),
        manual_layer: !update::layer_updates_supported(p),
        mfg_unlocker: MfgUnlockerView {
            installed: mfg_unlocker::installed_mfg_unlockers(&p.play).collect(),
            download_label: mfg_unlocker::DOWNLOAD_LABEL,
        },
    }
}

/// Reads the daily script and the choices fresh, changes the choices, saves them.
fn edit(
    app: &App, expected: Option<String>, weather: Option<bool>,
    change: impl FnOnce(&model::Daily, &mut model::State),
) -> Result<Snapshot> {
    {
        let _lock = app.io.lock().unwrap();
        let daily = app.paths.read_daily()?;
        let mut state = app.paths.load_state_for_edit(&daily)?;
        if let Some(key) = expected {
            state.check_review(&daily, &key).map_err(anyhow::Error::msg)?;
        }
        if weather.is_some_and(|on| on != varweather::chosen(&state)) {
            anyhow::bail!("Settings changed on disk. Check Variable weather and try again.");
        }
        change(&daily, &mut state);
        app.paths.save_state(&state)?;
    }
    Ok(snapshot(app))
}

/// Re-run the bundled payload reconcile on demand (repair/update game files).
#[tauri::command(async)]
fn payload_repair(app: State<'_, App>, allow_rebuild: Option<bool>) -> Result<String, String> {
    if crate::rig::game_running() || crate::precompile::active() {
        return Err("Close the game first, then repair the game files.".to_owned());
    }
    let _lock = app.io.lock().unwrap();
    match payload::repair(&app.paths, allow_rebuild.unwrap_or(false)) {
        Ok(report) if report.status == "deferred-rebuild" => {
            Err("Pipelines have to be rebuilt before updating the layer".to_owned())
        }
        Ok(report) if report.status == "deferred-game-running" => {
            Err("Close the game first, then repair the game files.".to_owned())
        }
        Ok(report) => {
            let line = report.line().unwrap_or_else(|| "Game files are up to date.".to_owned());
            *app.payload_status.lock().unwrap() = Some(report.status.clone());
            *app.payload_note.lock().unwrap() = Some(line.clone());
            *app.payload_pending.lock().unwrap() = None;
            *app.payload_checked.lock().unwrap() = true;
            Ok(line)
        }
        Err(e) => Err(format!("{e:#}")),
    }
}
/// Once per session: put the bundled game files in place when the layer is missing
/// or this build is newer than the marker on disk (auto-repair; a zip or manual rig
/// with its layer already there is left alone). The outcome is the snapshot's note.
fn payload_check(app: &App) {
    if *app.payload_checked.lock().unwrap() {
        return;
    }
    if !app.paths.found {
        *app.payload_checked.lock().unwrap() = true;
        return;
    }
    match payload::ensure_payload(&app.paths) {
        Ok(report) => {
            // deferred (the game is running) is not done: the next load retries it
            let deferred_game = report.as_ref().is_some_and(|r| r.status == "deferred-game-running");
            let pending = report.as_ref().filter(|r| r.status == "deferred-rebuild" || r.status == "deferred-manual").map(|r| PendingLayer {
                version: r.pending_version,
                build: r.pending_build.clone(),
                rebuild: r.rebuild_required || r.status == "deferred-rebuild",
            });
            *app.payload_status.lock().unwrap() = report.as_ref().map(|r| r.status.clone());
            *app.payload_note.lock().unwrap() = report.as_ref().and_then(|r| r.line());
            if !deferred_game {
                *app.payload_pending.lock().unwrap() = pending;
                *app.payload_checked.lock().unwrap() = true;
            }
        }
        Err(e) => {
            let line: String = format!("{e:#}").lines().next().unwrap_or("game files could not be installed").chars().take(180).collect();
            *app.payload_note.lock().unwrap() = Some(format!("Game files could not be installed: {line}"));
        }
    }
}

#[tauri::command(async)]
fn load(app: State<'_, App>) -> Snapshot {
    payload_check(&app);
    snapshot(&app)
}

#[derive(Deserialize)]
struct Op {
    name: String,
    on: bool,
    val: Option<String>,
}

#[tauri::command(async)]
fn set_switches(
    app: State<'_, App>,
    ops: Vec<Op>,
    expected: Option<String>,
    frame_cap: Option<profiles::CapChange>,
) -> Reply<Snapshot> {
    // Read and validate against the same script we edit. Until every op
    // has succeeded, the only copy we change is this local state.
    {
        let _lock = app.io.lock().unwrap();
        let daily = reply(app.paths.read_daily())?;
        let mut state = reply(app.paths.load_state_for_edit(&daily))?;
        if frame_cap.is_some() && expected.is_none() {
            return Err("Review the current switches before changing the frame cap.".into());
        }
        if let Some(key) = expected {
            if rig::game_running() {
                return Err("Close the game before changing these settings.".into());
            }
            state.check_review(&daily, &key)?;
        }
        for op in ops {
            if (op.on && op.val.as_deref().is_some_and(|v| !model::safe_value(&daily, &op.name, v)))
                || !state.set(&daily, &op.name, op.on, op.val)
            {
                return Err(format!("That value can't go in the script: {}", op.name));
            }
        }
        reply(profiles::save_pair(&app.paths, &state, frame_cap))?;
    }
    Ok(snapshot(&app))
}

#[derive(Deserialize)]
struct CodeSwitch {
    on: bool,
    #[serde(default)]
    val: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppliedSettings {
    snapshot: Snapshot,
    kept: usize,
    skipped: usize,
}

// Undo restores pinned values, including any explicit defaults. A normal
// settings import must never have file changes attached to it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RestoreEdit {
    cap: Option<profiles::CapChange>,
    weather: Option<varweather::Restore>,
}

#[tauri::command(async)]
fn apply_settings_code(
    app: State<'_, App>,
    expected: String,
    switches: std::collections::BTreeMap<String, CodeSwitch>,
    series_s: Option<bool>,
    intro: Option<bool>,
    restore: Option<RestoreEdit>,
) -> Reply<AppliedSettings> {
    let map: std::collections::BTreeMap<String, model::Value> = switches
        .into_iter()
        .map(|(k, v)| (k, model::Value { on: v.on, val: v.val }))
        .collect();
    let result = (|| -> Result<AppliedSettings> {
        let _lock = app.io.lock().unwrap();
        let daily = app.paths.read_daily()?;
        let mut state = app.paths.load_state_for_edit(&daily)?;
        state.check_review(&daily, &expected).map_err(anyhow::Error::msg)?;
        let skipped = match state.apply_code(&daily, &map, series_s, intro) {
            Ok(n) => n,
            Err(e) => anyhow::bail!("{e}"),
        };
        let cap = if let Some(edit) = restore {
            if skipped != 0 {
                anyhow::bail!("Some choices are no longer available. Review the current settings.");
            }
            if rig::game_running() {
                anyhow::bail!("Close the game first to restore the previous settings.");
            }
            if let Some(change) = edit.weather {
                change.apply(&mut state, varweather::installed(&app.paths))?;
            }
            for (name, value) in &map {
                state.retain_pin(&daily, name, value);
            }
            edit.cap
        } else {
            None
        };
        let kept = state.overrides.len();
        profiles::save_pair(&app.paths, &state, cap)?;
        Ok(AppliedSettings { snapshot: snapshot(&app), kept, skipped })
    })();
    reply(result)
}

#[tauri::command(async)]
fn reset_switch(app: State<'_, App>, name: String, expected: Option<String>) -> Reply<Snapshot> {
    reply(edit(&app, expected, None, |_, s| {
        s.overrides.remove(&name);
    }))
}

#[tauri::command(async)]
fn reset_all(app: State<'_, App>, expected: Option<String>) -> Reply<Snapshot> {
    reply(edit(&app, expected, None, |_, s| s.overrides.clear()))
}

#[tauri::command(async)]
fn set_start(app: State<'_, App>, series_s: Option<bool>, intro: Option<bool>, expected: Option<String>) -> Reply<Snapshot> {
    reply(edit(&app, expected, None, |_, s| {
        if let Some(v) = series_s {
            s.series_s = v;
        }
        if let Some(v) = intro {
            s.intro = v;
        }
    }))
}

/// "something broke? go back to daily": no switch choice, no series s, no intro. Profiles stay.
#[tauri::command(async)]
fn back_to_daily(app: State<'_, App>, expected: Option<String>, expected_weather: Option<bool>) -> Reply<Snapshot> {
    reply(edit(&app, expected, expected_weather, |_, s| {
        s.back_to_daily();
        // variable weather is a choice too: the daily launcher has none
        varweather::set_chosen(s, false);
    }))
}

#[tauri::command(async)]
fn export_graphics_file(app: State<'_, App>, expected: String, source: Option<profiles::portable::Source>, expected_frame_rate: String) -> Reply<profiles::portable::Graphics> {
    let _lock = app.io.lock().unwrap();
    reply(profiles::portable::export(&app.paths, &expected, source, &expected_frame_rate))
}

#[tauri::command(async)]
fn review_graphics_file(app: State<'_, App>, expected: String, text: String) -> Reply<profiles::portable::Review> {
    let _lock = app.io.lock().unwrap();
    reply(profiles::portable::import(&app.paths, &expected, &text, None))
}

#[tauri::command(async)]
fn import_graphics_file(app: State<'_, App>, expected: String, text: String, name: String) -> Reply<Snapshot> {
    {
        let _lock = app.io.lock().unwrap();
        reply(profiles::portable::import(&app.paths, &expected, &text, Some(&name)))?;
    }
    Ok(snapshot(&app))
}

#[tauri::command(async)]
fn save_profile(app: State<'_, App>, name: String, expected: String, revision: Option<String>, frame_rate: Option<String>) -> Reply<Snapshot> {
    {
        let _lock = app.io.lock().unwrap();
        reply(profiles::save(&app.paths, &name, &expected, revision.as_deref(), frame_rate.as_deref()))?;
    }
    Ok(snapshot(&app))
}

#[tauri::command(async)]
fn apply_profile(app: State<'_, App>, name: String, expected: String, revision: String, expected_frame_rate: String) -> Reply<Snapshot> {
    {
        let _lock = app.io.lock().unwrap();
        if rig::game_running() || precompile::active() {
            return Err("Close the game or finish shader preparation first.".into());
        }
        reply(profiles::apply(&app.paths, &name, &expected, &revision, &expected_frame_rate))?;
    }
    Ok(snapshot(&app))
}

#[tauri::command(async)]
fn profile_preview(app: State<'_, App>, name: String, expected: String, revision: String, expected_frame_rate: String) -> Reply<profiles::Preview> {
    let _lock = app.io.lock().unwrap();
    reply(profiles::preview(&app.paths, &name, &expected, &revision, &expected_frame_rate))
}

#[tauri::command(async)]
fn manage_profile(app: State<'_, App>, name: String, expected: String, revision: String, action: profiles::Edit) -> Reply<Snapshot> {
    {
        let _lock = app.io.lock().unwrap();
        reply(profiles::manage(&app.paths, &name, &expected, &revision, action))?;
    }
    Ok(snapshot(&app))
}

/// Preview what a hardware preset changes in launcher.json and settings.ini.
#[tauri::command(async)]
fn hardware_preset_preview(
    app: State<'_, App>,
    id: String,
    expected: String,
    expected_frame_rate: String,
    expected_ini_stamp: String,
) -> Reply<presets::Preview> {
    let _lock = app.io.lock().unwrap();
    reply(presets::preview(
        &app.paths,
        &id,
        &expected,
        &expected_frame_rate,
        &expected_ini_stamp,
    ))
}

/// Apply one hardware preset and remember how to put the previous files back.
#[tauri::command(async)]
fn apply_hardware_preset(
    app: State<'_, App>,
    id: String,
    expected: String,
    expected_frame_rate: String,
    expected_ini_stamp: String,
) -> Reply<Snapshot> {
    {
        let _lock = app.io.lock().unwrap();
        if let Some(undo) = reply(presets::apply(
            &app.paths,
            &id,
            &expected,
            &expected_frame_rate,
            &expected_ini_stamp,
        ))? {
            *app.preset_undo.lock().unwrap_or_else(|e| e.into_inner()) = Some(undo);
        }
    }
    Ok(snapshot(&app))
}

/// Put back the launcher choices and settings.ini from before the last preset.
#[tauri::command(async)]
fn restore_hardware_preset(
    app: State<'_, App>,
    expected: String,
    expected_frame_rate: String,
    expected_ini_stamp: String,
) -> Reply<Snapshot> {
    {
        let _lock = app.io.lock().unwrap();
        let Some(undo) = app
            .preset_undo
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        else {
            return Err("There is no applied preset to restore.".into());
        };
        if let Err(e) = presets::restore(
            &app.paths,
            &undo,
            &expected,
            &expected_frame_rate,
            &expected_ini_stamp,
        ) {
            *app.preset_undo.lock().unwrap_or_else(|e| e.into_inner()) = Some(undo);
            return Err(format!("{e:#}"));
        }
    }
    Ok(snapshot(&app))
}

/// "your launch vs the daily script": the lines the run copy would have differently. Reads both
/// fresh and writes nothing.
#[tauri::command(async)]
fn diff(app: State<'_, App>) -> Reply<Vec<model::DiffLine>> {
    reply((|| {
        let daily = app.paths.read_daily()?;
        let state = app.paths.load_state(&daily);
        Ok(model::diff(&daily, &state))
    })())
}

#[tauri::command(async)]
fn runs(app: State<'_, App>) -> Vec<rig::Run> {
    let mut cache = app.runs.lock().unwrap();
    rig::runs(&app.paths, &mut cache)
}

#[tauri::command(async)]
fn read_run(app: State<'_, App>, name: String) -> Reply<Vec<String>> {
    reply(rig::read_run(&app.paths, &name))
}

/// One redacted export zip in play\logs (README, support report, the chosen run log,
/// settings.ini, pc.txt). The texts arrive already redacted by the frontend; the Rust side
/// scrubs again and owns the file writes. Returns the zip's file name only.
#[tauri::command(async)]
fn export_logs(
    app: State<'_, App>,
    run_name: String,
    support_text: String,
    pc_text: String,
    log_text: String,
    secrets: Vec<String>,
) -> Reply<String> {
    let input = rig::ExportLogInput { run_name, support_text, pc_text, log_text, secrets };
    reply(rig::export_logs_zip(&app.paths, &input).map(|p| {
        p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }))
}

/// the last session's recap for the Play page card: read-only over the newest play log
#[tauri::command(async)]
fn last_session(app: State<'_, App>, request: u32) -> recap::SessionRecap {
    app.history.lock().unwrap_or_else(|e| e.into_inner()).latest(&app.paths, request)
}

/// recent sessions for the Play page history card: read-only over the newest play logs,
/// bounded (see recap::HistoryCache); a missing logs folder is an empty history
#[tauri::command(async)]
fn session_history(app: State<'_, App>, request: Option<u32>) -> recap::SessionHistory {
    app.history.lock().unwrap_or_else(|e| e.into_inner()).read(&app.paths, request)
}

#[tauri::command(async)]
fn cache_info(app: State<'_, App>) -> rig::CacheInfo {
    rig::cache_info(&app.paths)
}

#[tauri::command(async)]
fn clear_cache(app: State<'_, App>) -> Reply<u64> {
    if precompile::active() {
        return Err("The shaders are being prepared: wait for it first".to_owned());
    }
    reply(rig::clear_cache(&app.paths))
}

/// the shader cache card in settings: old caches, the last prepare, the driver's cache
#[tauri::command(async)]
fn cache_card(app: State<'_, App>) -> cachecard::Card {
    cachecard::card(&app.paths)
}

#[tauri::command(async)]
fn cache_clear_old(app: State<'_, App>) -> Reply<u64> {
    if precompile::active() {
        return Err("The shaders are being prepared: wait for it first".to_owned());
    }
    reply(cachecard::clear_old(&app.paths))
}

#[tauri::command(async)]
fn driver_cache_clear() -> Reply<cachecard::Cleared> {
    if precompile::active() {
        return Err("The shaders are being prepared: wait for it first".to_owned());
    }
    reply(cachecard::clear_driver_cache())
}

/// opens one of the pages pcsetup::PAGES names (a driver download page) in the browser
#[tauri::command(async)]
fn open_page(key: String) -> Reply<()> {
    reply(pcsetup::open_page(&key))
}

/// the story slots in a folder of another install, read only
#[tauri::command(async)]
fn save_import_scan(app: State<'_, App>, dir: String) -> Reply<Vec<saveimport::Found>> {
    reply(saveimport::scan(&app.paths, std::path::Path::new(&dir)))
}

/// one slot of another install into play\data, after a backup
#[tauri::command(async)]
fn save_import(app: State<'_, App>, dir: String, selection: String) -> Reply<saveshare::Installed> {
    // the same lock as launch and restore, so play\data has one writer at a time
    let _lock = app.io.lock().unwrap();
    reply(saveimport::import(&app.paths, std::path::Path::new(&dir), &selection))
}

#[tauri::command(async)]
fn saves_info(app: State<'_, App>) -> rig::SavesInfo {
    rig::saves_info(&app.paths)
}

#[tauri::command(async)]
fn backup_saves(app: State<'_, App>) -> Reply<String> {
    // the same lock as launch and restore: a backup never runs while either is half done
    let _lock = app.io.lock().unwrap();
    if rig::game_running() {
        return Err("Close the game first: a backup while it saves could be torn".to_owned());
    }
    reply(rig::backup_saves(&app.paths, "manual"))
}

/// how many automatic save backups are kept (0 = keep all)
#[tauri::command(async)]
fn set_backup_keep(app: State<'_, App>, keep: u64) -> Reply<u64> {
    let _lock = app.io.lock().unwrap();
    if keep > 1000 {
        return Err("That is too many".into());
    }
    let daily = reply(app.paths.read_daily())?;
    let mut state = reply(app.paths.load_state_for_edit(&daily))?;
    state.backup_keep = Some(keep);
    reply(app.paths.save_state(&state))?;
    Ok(keep)
}

/// deletes the oldest automatic save backups beyond the keep count; never manual or before-*
#[tauri::command(async)]
fn prune_backups(app: State<'_, App>) -> Reply<rig::PruneReport> {
    let _lock = app.io.lock().unwrap();
    if rig::game_running() {
        return Err("Close the game first".into());
    }
    let keep = app.paths.read_state_file().0.backup_keep_auto();
    reply(rig::prune_backups(&app.paths, keep))
}

/// deletes one finished backup folder (two-click confirm on the page)
#[tauri::command(async)]
fn delete_backup(app: State<'_, App>, name: String) -> Reply<u64> {
    let _lock = app.io.lock().unwrap();
    if rig::game_running() {
        return Err("Close the game first".into());
    }
    reply(rig::delete_backup(&app.paths, &name))
}

/// "copy a backup to...": the newest backup folder, copied into a folder the player picked
#[tauri::command(async)]
fn copy_backup_to(app: State<'_, App>, dest: String) -> Reply<String> {
    let _lock = app.io.lock().unwrap();
    reply(rig::copy_newest_backup_to(&app.paths, std::path::Path::new(&dest)))
}

#[tauri::command(async)]
fn pc_checks(app: State<'_, App>) -> Vec<pcsetup::Check> {
    pcsetup::run_checks(&app.paths)
}

/// Live DualSense status written by the layer into `<data_dir>/pad-status.json`.
/// Returns `None` cleanly when absent, unreadable, or older than 15 seconds.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PadStatus {
    connection: String,
    #[serde(default, alias = "battery_pct")]
    battery_pct: Option<u8>,
    #[serde(default)]
    charging: bool,
    #[serde(default, alias = "bt_rate_hz")]
    bt_rate_hz: Option<u32>,
    #[serde(default, alias = "bt_haptics_active")]
    bt_haptics_active: bool,
    #[serde(default, alias = "updated_at")]
    updated_at: Option<u64>,
    #[serde(default, alias = "device_name")]
    device_name: Option<String>,
}

fn read_pad_status_file(path: &Path, max_age_secs: u64) -> Option<PadStatus> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let age = std::time::SystemTime::now().duration_since(modified).ok()?;
    if age.as_secs() > max_age_secs {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 16 * 1024 {
        return None;
    }
    serde_json::from_slice::<PadStatus>(&bytes).ok()
}

#[tauri::command(async)]
fn pad_status(app: State<'_, App>) -> Option<PadStatus> {
    read_pad_status_file(&rig::saves_dir(&app.paths).join("pad-status.json"), 15)
}

#[tauri::command(async)]
fn pc_fix(app: State<'_, App>, id: String) -> Reply<String> {
    reply(pcsetup::apply(&app.paths, &id))
}

/// Foreign loaders beside the game: ask before launching unless none are
/// present or the owner chose to keep this exact set.
#[tauri::command(async)]
fn foreign_check(app: State<'_, App>) -> Option<foreign::Prompt> {
    foreign::prompt(&app.paths)
}

/// Move the flagged foreign files aside (reversible, under play\mods-off).
#[tauri::command(async)]
fn foreign_move(app: State<'_, App>) -> Reply<String> {
    reply(foreign::move_aside(&app.paths))
}

/// Keep them and play: remember this exact set so the launch prompt stays off.
#[tauri::command(async)]
fn foreign_keep(app: State<'_, App>) -> Reply<String> {
    reply(foreign::keep(&app.paths))
}

#[tauri::command(async)]
fn restore_saves(app: State<'_, App>, name: String) -> Reply<String> {
    let _lock = app.io.lock().unwrap();
    reply(rig::restore_saves(&app.paths, &name))
}

#[tauri::command(async)]
fn save_thumb(app: State<'_, App>, mission: String) -> Option<String> {
    rig::save_thumb(&app.paths, &mission)
}

#[tauri::command(async)]
fn achievements(app: State<'_, App>) -> Vec<rig::AchievementSeen> {
    rig::achievements(&app.paths)
}

/// the achievement pictures by game id (data: urls); `download` lets it fetch the missing ones
#[tauri::command(async)]
fn achievement_icons(app: State<'_, App>, download: bool) -> std::collections::HashMap<u32, String> {
    achicons::icons(&app.paths, download)
}

#[tauri::command(async)]
fn close_game() -> Reply<()> {
    reply(rig::close_game())
}

/// `causeway.exe --mode=advanced --tab=console`: where the window opens (for shortcuts and tests).
#[derive(Serialize)]
struct Startup {
    mode: Option<String>,
    tab: Option<String>,
    /// a run log to open in the console, as `--run=play-20261207-190744.log`
    run: Option<String>,
    /// a causeway:// link the launcher was started with
    link: Option<String>,
}

#[tauri::command]
fn startup() -> Startup {
    let arg = |key: &str| {
        std::env::args().skip(1).find_map(|a| a.strip_prefix(key).map(|v| v.to_lowercase()))
    };
    Startup { mode: arg("--mode="), tab: arg("--tab="), run: arg("--run="), link: link_arg(std::env::args().skip(1)) }
}

#[tauri::command(async)]
fn set_frame_rate(app: State<'_, App>, fps: u32, expected: Option<String>) -> Reply<Snapshot> {
    {
        let _lock = app.io.lock().unwrap();
        if rig::game_running() {
            return Err("Close the game first: it writes options.ini when it exits".to_owned());
        }
        reply(app.paths.set_reviewed_frame_rate(fps, expected.as_deref()))?;
    }
    Ok(snapshot(&app))
}

/// Read the catalog only when the editor opens. A later write checks
/// these same three revisions again before making the backup.
#[tauri::command(async)]
fn f10_rows(
    app: State<'_, App>,
    stamp: String,
    expected: String,
    expected_frame_rate: String,
) -> Reply<Vec<f10::Row>> {
    let _lock = app.io.lock().unwrap();
    if rig::game_running() || precompile::active() {
        return Err(
            "Close the game or finish shader preparation before editing F10 settings.".into(),
        );
    }
    let daily = reply(app.paths.read_daily())?;
    let state = reply(app.paths.load_state_for_edit(&daily))?;
    state.check_review(&daily, &expected)?;
    let doc = reply(ini_edit::current(&app.paths))?;
    if doc.stamp != stamp || app.paths.frame_rate() != expected_frame_rate {
        return Err("These settings changed. Refresh and review the current choices.".into());
    }
    if !f10::supported(&daily, &state) {
        return Err("F10 editing requires a compatible local launch script.".into());
    }
    Ok(f10::rows(&doc.text))
}

/// Update selected F10 settings or restore the last exact file.
#[tauri::command(async)]
fn reset_ini_rows(
    app: State<'_, App>,
    stamp: String,
    expected: String,
    expected_frame_rate: String,
    change: ini_edit::Change,
) -> Reply<Snapshot> {
    {
        let _lock = app.io.lock().unwrap();
        let daily = reply(app.paths.read_daily())?;
        let state = reply(app.paths.load_state_for_edit(&daily))?;
        state.check_review(&daily, &expected)?;
        if app.paths.frame_rate() != expected_frame_rate {
            return Err("The frame cap changed. Refresh and review the settings again.".into());
        }
        if matches!(&change, ini_edit::Change::Set { .. }) && !f10::supported(&daily, &state) {
            return Err("F10 editing requires a compatible local launch script.".into());
        }
        let mut edits = app.in_game.lock().unwrap_or_else(|e| e.into_inner());
        reply(edits.edit(&app.paths, &stamp, change))?;
    }
    Ok(snapshot(&app))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    running: bool,
    streamline_files: Option<bool>,
    build: String,
    src_stamp: String,
    /// prepare shaders runs (its larp-200-fix.exe is not the game)
    preparing: bool,
}

/// The game runs: a larp process that is not the precompile causeway started.
fn game_up() -> bool {
    rig::game_running() && !precompile::active()
}

#[tauri::command(async)]
fn status(app: State<'_, App>) -> Status {
    let running = game_up();
    Status {
        running,
        streamline_files: (!running).then(|| streamline_files(&app.paths.bin)),
        build: app.build(),
        src_stamp: app.paths.src_stamp(),
        preparing: precompile::active(),
    }
}

/// safe start: series s, no frame generation, fast ray tracing, for this run only
#[tauri::command(async)]
fn launch_safe(app: State<'_, App>) -> Reply<()> {
    let _files = reply(deps::exclusive())?;
    update::yield_to_play();
    let _lock = app.io.lock().unwrap();
    reply((|| {
        payload::ensure_payload(&app.paths)?;
        rig::launch_safe(&app.paths)
    })())
}

#[tauri::command(async)]
fn launch_solo(app: State<'_, App>) -> Reply<()> {
    let _files = reply(deps::exclusive())?;
    update::yield_to_play();
    let _lock = app.io.lock().unwrap();
    reply(payload::ensure_payload(&app.paths).and_then(|_| rig::launch_solo(&app.paths)))
}

/// what the game's causeway tab asked for the next start: "safe", "tested" or null
#[tauri::command(async)]
fn next_start(app: State<'_, App>) -> Option<String> {
    rig::next_start(&app.paths)
}

#[tauri::command(async)]
fn coop_crash(app: State<'_, App>) -> Option<rig::CoopCrash> {
    rig::coop_crash(&app.paths)
}

/// The last co-op session's recap (coop_recap.rs): mode, outcome, crash/rejoin window,
/// readiness booleans and server-log counts from play\\coop-*.txt and the server log.
/// The snapshot's effective LARP_MODS value (mods_dir: "" = the default folder, null =
/// no snapshot line) picks the mods folder to hash, and sixm_ui carries Raw sixm.
/// Read-only and bounded; codes, player names and paths never leave the backend.
#[tauri::command(async)]
fn coop_recap(app: State<'_, App>, mods_dir: Option<String>, sixm_ui: Option<bool>) -> coop_recap::CoopRecap {
    coop_recap::recap_for_mods(&app.paths, mods_dir.as_deref(), sixm_ui.unwrap_or(false))
}

#[tauri::command(async)]
fn launch_rejoin(app: State<'_, App>) -> Reply<()> {
    let _files = reply(deps::exclusive())?;
    update::yield_to_play();
    let _lock = app.io.lock().unwrap();
    reply((|| {
        payload::ensure_payload(&app.paths)?;
        rig::launch_rejoin(&app.paths)
    })())
}

#[tauri::command(async)]
fn pc_fix_all(app: State<'_, App>, ids: Vec<String>) -> Reply<Vec<pcsetup::FixResult>> {
    reply(pcsetup::apply_all(&app.paths, &ids))
}

#[derive(Clone, Serialize)]
struct PrepLine {
    line: String,
}

/// prepare shaders: blocks until the precompile ends; its lines come as "precompile-line" events
#[tauri::command(async)]
fn precompile_run(
    app: State<'_, App>, handle: tauri::AppHandle, if_needed: bool, used_only: bool,
    translate_only: bool, start: Option<String>, trial: Option<profiles::Trial>,
) -> Reply<precompile::Done> {
    let _files = reply(deps::exclusive())?;
    update::yield_to_play();
    let start = start.filter(|m| m == "safe" || m == "tested" || m == "solo");
    let start = match trial {
        Some(q) if start.is_none() => precompile::Start::Once(q),
        Some(_) => return Err("Choose one start mode.".into()),
        None => precompile::Start::Regular(start),
    };
    reply(precompile::run(&app.paths, if_needed, used_only, translate_only, start, move |line| {
        let _ = handle.emit("precompile-line", PrepLine { line: line.to_owned() });
    }))
}

#[tauri::command(async)]
fn precompile_cancel() -> Reply<()> {
    reply(precompile::cancel())
}

/// a windows notification (friends): title and body are short plain text from the page
#[tauri::command]
fn notify(handle: tauri::AppHandle, title: String, body: String) -> Reply<()> {
    let title: String = title.chars().filter(|c| !c.is_control()).take(80).collect();
    let body: String = body.chars().filter(|c| !c.is_control()).take(200).collect();
    handle.notification().builder().title(title).body(body).show().map_err(|e| e.to_string())
}

/// while the game runs: the window goes to the tray (show / quit there)
#[tauri::command]
fn to_tray(handle: tauri::AppHandle) -> Reply<()> {
    if let Some(tray) = handle.tray_by_id(TRAY) {
        tray.set_visible(true).map_err(|e| e.to_string())?;
    }
    if let Some(w) = handle.get_webview_window("main") {
        w.hide().map_err(|e| e.to_string())?;
    }
    // the window comes back when the game ends (a hidden page's timers run slowly, so not from there)
    static WATCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !WATCHING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        let handle = handle.clone();
        std::thread::spawn(move || {
            let mut seen = false;
            let mut waited = 0u32;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(2));
                waited += 2;
                if game_up() {
                    seen = true;
                } else if seen || waited >= 180 {
                    break;
                }
            }
            WATCHING.store(false, std::sync::atomic::Ordering::SeqCst);
            show_main(&handle);
        });
    }
    Ok(())
}

#[tauri::command]
fn from_tray(handle: tauri::AppHandle) -> Reply<()> {
    show_main(&handle);
    Ok(())
}

const TRAY: &str = "causeway";

fn show_main(handle: &tauri::AppHandle) {
    if let Some(w) = handle.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
    if let Some(tray) = handle.tray_by_id(TRAY) {
        let _ = tray.set_visible(false);
    }
}

/// `causeway.exe causeway://add/ABCD-EFGH`: the link, when an argument is one (the page checks
/// what it holds). Windows passes it as the first argument when a link is clicked.
fn link_arg<I: IntoIterator<Item = String>>(args: I) -> Option<String> {
    args.into_iter().find(|a| a.len() <= 300 && a.get(..11).is_some_and(|p| p.eq_ignore_ascii_case("causeway://")))
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::TrayIconBuilder;
    let show = MenuItem::with_id(app, "show", "show", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let mut tray = TrayIconBuilder::with_id(TRAY).tooltip("Causeway").menu(&menu).on_menu_event(|app, event| match event.id.as_ref() {
        "show" => show_main(app),
        "quit" => app.exit(0),
        _ => {}
    });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    let tray = tray.build(app)?;
    tray.set_visible(false)?;
    Ok(())
}

#[tauri::command]
fn set_show_console(on: bool) {
    rig::SHOW_CONSOLE.store(on, std::sync::atomic::Ordering::Relaxed);
}

#[tauri::command(async)]
fn launch_profile(app: State<'_, App>, trial: profiles::Trial) -> Reply<()> {
    let _files = reply(deps::exclusive())?;
    update::yield_to_play();
    let _lock = app.io.lock().unwrap();
    reply(payload::ensure_payload(&app.paths).and_then(|_| rig::launch_profile(&app.paths, &trial)))
}

#[tauri::command(async)]
fn launch(app: State<'_, App>) -> Reply<()> {
    let _files = reply(deps::exclusive())?;
    update::yield_to_play();
    let _lock = app.io.lock().unwrap();
    reply((|| {
        // a missing layer is repaired from the bundled payload instead of failing the start
        payload::ensure_payload(&app.paths)?;
        rig::launch(&app.paths)
    })())
}

/// The first-start picker's check of what the player picked so far.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InstallProbe {
    /// the folder holds play\bin with a daily script
    root_ok: bool,
    /// the game folder: the one picked, else the one the Causeway folder already names
    game_dir: Option<String>,
    game_ok: bool,
}

#[tauri::command(async)]
fn install_probe(root: String, game: Option<String>) -> InstallProbe {
    let r = PathBuf::from(root.trim());
    let root_ok = rig::is_root(&r) || payload::can_provision(&r);
    let known = if root_ok { gamefiles::game_dir(&Paths::at(r.clone())) } else { None };
    let game = game.map(|g| g.trim().to_owned()).filter(|g| !g.is_empty()).map(PathBuf::from).or(known);
    InstallProbe {
        root_ok,
        game_ok: game.as_deref().is_some_and(gamefiles::looks_like_game),
        game_dir: game.map(|g| g.display().to_string()),
    }
}

/// The first-start picker: the Causeway folder (the one holding play\) and the game folder.
/// Both are checked before either is written; then root.txt and play\game-dir.txt are written
/// and the launcher starts again on the picked folder.
#[tauri::command(async)]
fn set_install(handle: tauri::AppHandle, root: String, game: Option<String>) -> Reply<()> {
    let r = PathBuf::from(root.trim());
    if !rig::is_root(&r) && !payload::can_provision(&r) {
        return Err("That folder is not a Causeway folder: pick the one that holds play, or a new empty folder for the play files".to_owned());
    }
    let paths = Paths::at(r.clone());
    // an empty folder (or an existing one missing its layer) gets the bundled game files;
    // a zip folder keeps working when this build carries no payload
    if !rig::is_root(&r) {
        match payload::locate_payload_from(std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_owned)).as_deref()) {
            Some(dir) => {
                reply(payload::install_payload_from(&dir, &paths, env!("CARGO_PKG_VERSION")))?;
            }
            None => return Err("That folder is not a Causeway folder: pick the one that holds play".to_owned()),
        }
    } else {
        // an existing folder keeps its pending layer choice: the same guard as every start
        reply(payload::ensure_payload(&paths).map(|_| ()))?;
    }
    let known = gamefiles::game_dir(&paths);
    let game = match game.map(|g| g.trim().to_owned()).filter(|g| !g.is_empty()) {
        Some(g) => PathBuf::from(g),
        None => known.clone().ok_or_else(|| "Pick the game folder too".to_owned())?,
    };
    if !gamefiles::looks_like_game(&game) {
        return Err("That folder does not hold the game (no MicrosoftGame.Config in it)".to_owned());
    }
    let file = rig::root_file().ok_or_else(|| "Windows gave no local app data folder".to_owned())?;
    if known.as_deref() != Some(game.as_path()) {
        reply(gamefiles::write_game_dir(&paths.play, &game))?;
    }
    reply(rig::write_root_file(&file, &r))?;
    handle.restart()
}

#[tauri::command(async)]
fn rollback(app: State<'_, App>, path: PathBuf) -> Reply<()> {
    reply(rig::run_rollback(&app.paths, &path))
}

#[tauri::command(async)]
fn read_log(app: State<'_, App>, offset: Option<u64>, stamp: Option<String>) -> rig::LogChunk {
    rig::read_log(&app.paths, offset, stamp)
}

#[tauri::command(async)]
fn open_folder(app: State<'_, App>, which: String) -> Reply<()> {
    let p = &app.paths;
    if let Some(id) = which.strip_prefix("addon-") {
        let folder = reply(deps::addon_folder(&p.play, id))?;
        return reply(rig::show_folder(&folder));
    }
    let dir = match which.as_str() {
        "logs" => p.play.join("logs"),
        "play" => p.play.clone(),
        "vise" if p.bin.join("vise").is_dir() => p.bin.join("vise"),
        "backups" => rig::backups_dir(p),
        "cache" => match rig::cache_dir(p) {
            // only a folder that is there: opening must not create one
            Some(dir) if dir.is_dir() => dir,
            _ => return Err("The cache folder is not there yet".to_owned()),
        },
        _ => return Err("Unknown folder".to_owned()),
    };
    reply(rig::open_folder(&dir))
}

/// The invite code the co-op host start wrote to play\coop-invite.txt, trimmed. Read only.
/// None when the file is not there, not text, empty, over 200 characters or more than one line.
#[tauri::command(async)]
fn coop_invite(app: State<'_, App>) -> Option<String> {
    coop_code(&app.paths.play.join("coop-invite.txt"))
}

/// The saved friend code in play\coop-friend.txt, trimmed. Read only, same bounds as
/// coop_invite. The frontend keeps it only to add it to the report/export secret list
/// (reportSecrets), never to show it; the regex-shaped patterns back this up.
#[tauri::command(async)]
fn coop_friend(app: State<'_, App>) -> Option<String> {
    coop_code(&app.paths.play.join("coop-friend.txt"))
}

/// The co-op note the game wrote to play\coop-status.txt, trimmed: an "update first" line when a
/// friend runs another build. Read only. None when the file is not there, not text, empty, over
/// 300 characters or more than one line.
#[tauri::command(async)]
fn coop_status(app: State<'_, App>) -> Option<String> {
    coop_line(&app.paths.play.join("coop-status.txt"), 300)
}

/// The ready check the start script wrote to play\coop-ready.txt (name=value lines: build tag,
/// sixm, SDL3.dll, firewall), joined with newlines. Read only. None when the file is not there,
/// not text, over 4 KB, or has lines over 300 characters; at most 12 lines are kept.
#[tauri::command(async)]
fn coop_ready(app: State<'_, App>) -> Option<String> {
    coop_lines(&app.paths.play.join("coop-ready.txt"))
}

/// The short lines of a small text file, or None (see coop_ready for the bounds).
fn coop_lines(path: &std::path::Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > 4096 {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let lines: Vec<&str> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(12)
        .collect();
    if lines.is_empty() || lines.iter().any(|l| l.chars().count() > 300 || l.chars().any(char::is_control)) {
        return None;
    }
    Some(lines.join("\n"))
}

fn coop_code(path: &std::path::Path) -> Option<String> {
    coop_line(path, 200)
}

/// One short line of a small text file, or None.
fn coop_line(path: &std::path::Path, max: usize) -> Option<String> {
    // the line is short: a big file is not one, and is never read whole
    if std::fs::metadata(path).ok()?.len() > 4096 {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let line = text.trim_start_matches('\u{feff}').trim();
    if line.is_empty() || line.chars().count() > max || line.chars().any(char::is_control) {
        return None;
    }
    Some(line.to_owned())
}

// ---- self-update (update.rs), add-ons (deps.rs) and the game file check (gamefiles.rs) ----

/// `tests`: the test channel (also pre-releases)
#[tauri::command(async)]
fn update_check(app: State<'_, App>, tests: Option<bool>) -> Reply<update::UpdateInfo> {
    let mut info = reply(update::check_for(
        env!("CARGO_PKG_VERSION"),
        &app.build(),
        update::layer_rebuild_required(&app.paths),
        tests.unwrap_or(false),
    ))?;
    if !update::layer_updates_supported(&app.paths) {
        info.layer.available = false;
        info.layer.note = Some("This play folder uses the older launch script; update its layer by hand".to_owned());
    }
    Ok(info)
}

#[tauri::command(async)]
fn update_prefs() -> update::AutoPrefs {
    update::prefs()
}

#[tauri::command(async)]
fn set_update_prefs(prefs: update::AutoPrefs) -> Reply<update::AutoPrefs> {
    reply(update::save_prefs(&prefs))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LayerUpdated {
    build: String,
    line: String,
    status: String,
}

/// Updates the game layer from the latest release zip. `allow_rebuild`: the player chose Yes in
/// the pipelines prompt (a prepared pipeline cache would otherwise be left stale).
#[tauri::command(async)]
fn layer_update(app: State<'_, App>, handle: tauri::AppHandle, tests: Option<bool>, allow_rebuild: bool) -> Reply<LayerUpdated> {
    if !update::layer_updates_supported(&app.paths) {
        return Err("This play folder uses the older launch script; update its layer by hand".to_owned());
    }
    let info = reply(update::check_for(
        env!("CARGO_PKG_VERSION"),
        &app.build(),
        update::layer_rebuild_required(&app.paths),
        tests.unwrap_or(false),
    ))?;
    if !info.layer.available {
        return Err(info.layer.note.unwrap_or_else(|| "The game layer is up to date".to_owned()));
    }
    let report = {
        // one writer of the play folder (same lock as Play and Repair)
        let _lock = app.io.lock().unwrap();
        reply(update::install_layer(&app.paths, &info, allow_rebuild, |done, total| {
            let _ = handle.emit("update-progress", Progress { id: "layer".into(), done, total });
        }))?
    };
    let line = report.line().unwrap_or_else(|| "Game layer updated.".to_owned());
    *app.payload_status.lock().unwrap() = Some(report.status.clone());
    *app.payload_note.lock().unwrap() = Some(line.clone());
    *app.payload_pending.lock().unwrap() = None;
    *app.payload_checked.lock().unwrap() = true;
    Ok(LayerUpdated { build: app.build(), line, status: report.status })
}

#[derive(Serialize)]
struct UpdateHistory {
    history: Vec<update::Installed>,
    /// the version reinstall previous would put back
    previous: Option<String>,
}

#[tauri::command(async)]
fn update_history() -> UpdateHistory {
    let history = update::read_history();
    let previous = update::previous(&history, env!("CARGO_PKG_VERSION"));
    UpdateHistory { history, previous }
}

/// The release update_download fetches: the newest (test channel or not), or `version`, which must
/// be the previous version of the history.
fn update_target(app: &App, tests: bool, version: Option<String>) -> Reply<update::UpdateInfo> {
    let current = env!("CARGO_PKG_VERSION");
    match version {
        None => reply(update::check_for(current, &app.build(), update::layer_rebuild_required(&app.paths), tests)),
        Some(v) => {
            if update::previous(&update::read_history(), current).as_deref() != Some(v.as_str()) {
                return Err("Only the version before this one can be put back".to_owned());
            }
            reply(update::check_version(current, &v))
        }
    }
}

#[derive(Clone, Serialize)]
struct Progress {
    id: String,
    done: u64,
    total: u64,
}

/// Downloads and verifies the release. Automatic updates are ZIP only.
#[tauri::command(async)]
fn update_download(
    app: State<'_, App>,
    handle: tauri::AppHandle,
    tests: Option<bool>,
    version: Option<String>,
    expected: Option<String>,
) -> Reply<String> {
    let cancelled = update::transfer(expected.is_some());
    if rig::game_running() || precompile::active() {
        return Err("Close the game first: Causeway never updates while it runs".to_owned());
    }
    let info = update_target(&app, tests.unwrap_or(false), version)?;
    if let Some(expected) = expected
        && (info.latest.as_ref() != Some(&expected) || info.zip_name.is_empty() || info.zip_url.is_empty())
    {
        return Err("The release changed during the check. Check again in Updates.".to_owned());
    }
    let path = reply(update::download(&info, cancelled, |done, total| {
        let _ = handle.emit("update-progress", Progress { id: "causeway".into(), done, total });
    }))?;
    Ok(path.display().to_string())
}

#[tauri::command]
fn update_on_close(path: Option<PathBuf>, version: Option<String>) -> Reply<()> {
    reply(update::queue_on_close(path.as_deref(), version.as_deref()))
}

/// Applies the verified update archive (in place or staged per-user) and closes causeway; the
/// restart helper starts the new launcher again. A play folder found beside the exe is remembered
/// in root.txt first, so the per-user copy finds it after a staged handoff.
#[tauri::command(async)]
fn update_install(app: State<'_, App>, handle: tauri::AppHandle, path: PathBuf) -> Reply<()> {
    let _lock = app.io.lock().unwrap();
    if app.paths.found
        && let Some(file) = rig::root_file()
        && !file.is_file()
    {
        let _ = rig::write_root_file(&file, &app.paths.root);
    }
    reply(update::install(&path))?;
    drop(_lock);
    handle.exit(0);
    Ok(())
}

#[tauri::command(async)]
fn addons_list(app: State<'_, App>) -> Vec<deps::DepView> {
    deps::list(&app.paths)
}

#[tauri::command(async)]
fn ultrawide_read(app: State<'_, App>) -> Reply<deps::uw_options::View> {
    reply(deps::uw_options::read(&app.paths))
}

#[tauri::command(async)]
fn ultrawide_edit(app: State<'_, App>, change: deps::uw_options::Change) -> Reply<deps::uw_options::View> {
    reply(deps::uw_options::edit(&app.paths, change))
}

#[tauri::command(async)]
fn vise_mods(app: State<'_, App>) -> Reply<deps::vise::Shelf> {
    reply(deps::vise::scan(&app.paths))
}

#[tauri::command(async)]
fn vise_toggle(app: State<'_, App>, kind: deps::vise::Kind, name: String, enabled: bool) -> Reply<deps::vise::Shelf> {
    reply(deps::vise::toggle(&app.paths, kind, &name, enabled))
}

#[tauri::command(async)]
fn addon_install(app: State<'_, App>, handle: tauri::AppHandle, id: String) -> Reply<String> {
    let pid = id.clone();
    reply(deps::install(&app.paths, &id, |done, total| {
        let _ = handle.emit("addon-progress", Progress { id: pid.clone(), done, total });
    }))
}

/// Deletes an add-on's own files (the ones its manifest entry lists).
#[tauri::command(async)]
fn addon_remove(app: State<'_, App>, id: String, clear_settings: Option<bool>) -> Reply<String> {
    reply(deps::remove(&app.paths, &id, clear_settings.unwrap_or(false)))
}

/// The home's "Variable weather" row.
#[tauri::command(async)]
fn weather_state(app: State<'_, App>) -> varweather::View {
    varweather::view(&app.paths)
}

/// Turns the choice on or off (launcher.json). On needs the add-on installed.
#[tauri::command(async)]
fn weather_set(app: State<'_, App>, on: bool) -> Reply<varweather::View> {
    if on && !varweather::installed(&app.paths) {
        return Err("Install the weather add-on first".to_owned());
    }
    reply(edit(&app, None, None, |_, s| varweather::set_chosen(s, on)))?;
    Ok(varweather::view(&app.paths))
}

/// One key of VarIableWeather.ini: fair_share, variance or hurricanes.
#[tauri::command(async)]
fn weather_setting(app: State<'_, App>, key: String, value: String) -> Reply<varweather::View> {
    reply(varweather::set_setting(&app.paths, &key, &value))?;
    Ok(varweather::view(&app.paths))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MfgResult {
    snapshot: Snapshot,
    message: String,
}

fn mfg_busy() -> bool {
    rig::game_running() || precompile::active()
}

/// Downloads the pinned MFG Unlocker release in memory, checks both SHA-256 pins,
/// validates the x64 DLL and installs it into play\bin\mfg. Only runs when clicked.
#[tauri::command(async)]
fn mfg_download(app: State<'_, App>) -> Reply<MfgResult> {
    if mfg_busy() {
        return Err("Close the game or finish shader preparation before installing MFG Unlocker.".into());
    }
    let dll = reply(mfg_unlocker::RELEASE.download(&mfg_unlocker::NetClient))?;
    let _lock = app.io.lock().unwrap();
    if mfg_busy() {
        return Err("Close the game or finish shader preparation before installing MFG Unlocker.".into());
    }
    let name = reply(dll.install(&app.paths.play))?;
    let message = format!(
        "Installed MFG Unlocker: bin\\mfg\\{name}. The F10 MFG Unlocker setting still controls whether the layer allows it."
    );
    Ok(MfgResult { snapshot: snapshot(&app), message })
}

/// Installs a user-picked MFGUnlocker.dll, winmm.dll or ZIP after the same validation.
#[tauri::command(async)]
fn mfg_install(app: State<'_, App>, path: String) -> Reply<MfgResult> {
    let _lock = app.io.lock().unwrap();
    if mfg_busy() {
        return Err("Close the game or finish shader preparation before installing MFG Unlocker.".into());
    }
    let name = reply(mfg_unlocker::install_mfg_unlocker(&app.paths.play, &PathBuf::from(path)))?;
    let message = format!(
        "Installed MFG Unlocker: bin\\mfg\\{name}. The F10 MFG Unlocker setting still controls whether the layer allows it."
    );
    Ok(MfgResult { snapshot: snapshot(&app), message })
}

/// Removes only the managed DLL names (MFGUnlocker.dll and winmm.dll) from play\bin\mfg.
#[tauri::command(async)]
fn mfg_remove(app: State<'_, App>) -> Reply<MfgResult> {
    let _lock = app.io.lock().unwrap();
    if mfg_busy() {
        return Err("Close the game or finish shader preparation before removing MFG Unlocker.".into());
    }
    let removed = reply(mfg_unlocker::remove_mfg_unlocker(&app.paths.play))?;
    let message = if removed.is_empty() {
        "No MFG Unlocker DLL found in bin\\mfg.".to_owned()
    } else {
        format!("Removed {} from bin\\mfg.", removed.join(" and "))
    };
    Ok(MfgResult { snapshot: snapshot(&app), message })
}

fn game_dir_of(app: &App) -> Reply<PathBuf> {
    gamefiles::game_dir(&app.paths).ok_or_else(|| "No game folder: play\\game-dir.txt is missing".to_owned())
}

#[tauri::command(async)]
fn game_check_quick(app: State<'_, App>) -> Reply<gamefiles::Report> {
    let dir = game_dir_of(&app)?;
    let r = gamefiles::quick(&gamefiles::manifest(), &dir);
    *app.game_check.lock().unwrap() = Some(r.clone());
    Ok(r)
}

#[derive(Clone, Serialize)]
struct CheckProgress {
    done: u64,
    total: u64,
    file: String,
}

#[tauri::command(async)]
fn game_check_full(app: State<'_, App>, handle: tauri::AppHandle) -> Reply<gamefiles::Report> {
    let dir = game_dir_of(&app)?;
    reply(gamefiles::full(&gamefiles::manifest(), &dir, |done, total, file| {
        let _ = handle.emit("game-check-progress", CheckProgress { done, total, file: file.to_owned() });
    }))
}

#[tauri::command(async)]
fn sixm_options() -> deps::SixmOptions {
    deps::sixm_options_at(&deps::sixm_dir())
}

/// which: "keep-updated" or "rejoin"
#[tauri::command(async)]
fn set_sixm_option(which: String, on: bool) -> Reply<deps::SixmOptions> {
    reply(deps::set_sixm_option_at(&deps::sixm_dir(), &which, on))
}

#[tauri::command]
fn game_check_cancel() {
    gamefiles::cancel_full();
}

#[derive(Serialize)]
struct BuildId {
    causeway_build: String,
    game_build: String,
}

/// For the co-op invite: which causeway build and which game build this pc runs.
#[tauri::command(async)]
fn build_id(app: State<'_, App>) -> BuildId {
    let cached = app.game_check.lock().unwrap().clone();
    let report = cached.or_else(|| {
        let dir = gamefiles::game_dir(&app.paths)?;
        let r = gamefiles::quick(&gamefiles::manifest(), &dir);
        *app.game_check.lock().unwrap() = Some(r.clone());
        Some(r)
    });
    let game_build = match report {
        Some(r) if r.ok => r.build,
        _ => "unknown".to_owned(),
    };
    BuildId { causeway_build: app.build(), game_build }
}

/// Shared by `--launch` and `--play`: starts the game without a window and records the result
/// in causeway-launch.txt beside the exe. Returns whether the start succeeded.
fn launch_without_window() -> bool {
    let paths = Paths::discover();
    let r = payload::ensure_payload(&paths).and_then(|_| rig::launch(&paths));
    let text = match &r {
        Ok(()) => "launched\r\n".to_owned(),
        Err(e) => format!("Launch failed: {e:#}\r\n"),
    };
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)) {
        let _ = std::fs::write(dir.join("causeway-launch.txt"), &text);
    }
    r.is_ok()
}

/// `causeway.exe --play`: the desktop Quick Play shortcut. On success the game starts and this
/// process exits 0 with no window. If the start fails, the result is in causeway-launch.txt and
/// the normal launcher opens (spawned with no arguments, so it cannot loop back here) to show
/// the error; this process still exits 0.
fn quick_play() -> i32 {
    if !launch_without_window() {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).spawn();
        }
    }
    0
}

/// `causeway.exe --dry-run`: writes the run copy from launcher.json and prints the changed lines
/// (to the console it was started from, and to causeway-dryrun.txt beside the exe).
fn dry_run() -> i32 {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
    let paths = Paths::discover();
    let result = (|| -> Result<String> {
        let daily = paths.read_daily()?;
        let state = paths.load_state(&daily);
        let changed = paths.write_run(&daily, &state)?;
        let mut out = format!("Wrote {}\r\n{} changed lines:\r\n", paths.run.display(), changed.len());
        for l in changed {
            out.push_str(&format!("  {l}\r\n"));
        }
        Ok(out)
    })();
    let (text, code) = match result {
        Ok(t) => (t, 0),
        Err(e) => (format!("Dry run failed: {e:#}\r\n"), 1),
    };
    print!("{text}");
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)) {
        let _ = std::fs::write(dir.join("causeway-dryrun.txt"), &text);
    }
    code
}

fn main() {
    // Keep game-side proxies out of late system loads too. This setting
    // belongs to this process and does not change child DLL searches.
    #[cfg(all(windows, feature = "system-dlls"))]
    {
        use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
        // SAFETY: the call takes only a documented flag. No paths or handles.
        if let Err(e) = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } {
            eprintln!("Could not isolate launcher library loading: {e}");
        }
    }
    // a launcher staged under %LOCALAPPDATA%\Causeway\app by an earlier no-UAC update takes over
    update::handoff_if_newer();
    update::cleanup_old_exes();
    if std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("--dry-run")) {
        std::process::exit(dry_run());
    }
    // `causeway.exe --launch`: what the play button does, without the window (end-to-end tests).
    // The result goes to causeway-launch.txt beside the exe; exit 1 on failure as before.
    if std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("--launch")) {
        std::process::exit(if launch_without_window() { 0 } else { 1 });
    }
    // `causeway.exe --play`: the desktop Quick Play shortcut: start the game with no window, and
    // open the normal launcher only when the start fails so the user sees the error.
    if std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("--play")) {
        std::process::exit(quick_play());
    }
    tauri::Builder::default()
        // first: a second causeway.exe (a clicked causeway:// link) hands its arguments to this one
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            show_main(app);
            if let Some(link) = link_arg(argv.into_iter().skip(1)) {
                let _ = app.emit("deep-link", link);
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // an installed causeway has the scheme from its setup; a dev build registers itself
            #[cfg(debug_assertions)]
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                let _ = app.deep_link().register("causeway");
            }
            build_tray(app)?;
            // the update history: the running version goes on top when it is new (local file only)
            std::thread::spawn(|| {
                update::note_running(env!("CARGO_PKG_VERSION"));
            });
            // the bounded hardware probe runs in the background from the start, so the
            // launch-time system log and the PC setup rows read a cache, never a wait
            pcsetup::warm_system_probe();
            app.manage(App { paths: Paths::discover(), io: Mutex::new(()), build: Mutex::new((0, String::new())), runs: Mutex::new(Default::default()), history: Mutex::new(Default::default()), in_game: Mutex::new(Default::default()), preset_undo: Mutex::new(None), game_check: Mutex::new(None), payload_note: Mutex::new(None), payload_checked: Mutex::new(false), payload_status: Mutex::new(None), payload_pending: Mutex::new(None) });
            let window = &app.config().app.windows[0];
            let built = tauri::WebviewWindowBuilder::from_config(app, window)?.build()?;
            #[cfg(windows)]
            {
                let _ = built.set_background_color(Some(tauri::window::Color(0x0c, 0x12, 0x20, 0xff)));
                if !window.decorations {
                    window_state::install(&built);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            set_show_console,
            load,
            set_switches,
            reset_switch,
            reset_all,
            set_start,
            set_frame_rate,
            reset_ini_rows,
            f10_rows,
            install_probe,
            set_install,
            status,
            launch,
            launch_profile,
            rollback,
            read_log,
            open_folder,
            shortcut::create_desktop_shortcut,
            shortcut::remove_desktop_shortcut,
            coop_invite,
            coop_friend,
            coop_status,
            coop_ready,
            back_to_daily,
            save_profile,
            apply_profile,
            export_graphics_file,
            review_graphics_file,
            import_graphics_file,
            apply_settings_code,
            profile_preview,
            manage_profile,
            hardware_preset_preview,
            apply_hardware_preset,
            restore_hardware_preset,
            diff,
            runs,
            read_run,
            export_logs,
            last_session,
            session_history,
            startup,
            cache_info,
            cache_card,
            cache_clear_old,
            driver_cache_clear,
            open_page,
            save_import_scan,
            save_import,
            update_history,
            saves_info,
            backup_saves,
            set_backup_keep,
            prune_backups,
            delete_backup,
            copy_backup_to,
            close_game,
            achievements,
            achievement_icons,
            save_thumb,
            restore_saves,
            pc_checks,
            pad_status,
            gpu_apps::gpu_apps,
            pc_fix,
            pc_fix_all,
            foreign_check,
            foreign_move,
            foreign_keep,
            clear_cache,
            launch_safe,
            launch_solo,
            next_start,
            coop_crash,
            coop_recap,
            launch_rejoin,
            precompile_run,
            precompile_cancel,
            notify,
            to_tray,
            from_tray,
            update_check,
            update_prefs,
            set_update_prefs,
            layer_update,
            payload_repair,
            update_download,
            update_on_close,
            update_install,
            addons_list,
            ultrawide_read,
            ultrawide_edit,
            vise_mods,
            vise_toggle,
            addon_install,
            addon_remove,
            mfg_download,
            mfg_install,
            mfg_remove,
            weather_state,
            weather_set,
            weather_setting,
            game_check_quick,
            game_check_full,
            game_check_cancel,
            build_id,
            sixm_options,
            set_sixm_option,
            autoset::autoset_detect,
            autoset::primary_screen,
            // friends (src/online.rs)
            online::online_state,
            online::online_enable,
            online::online_disable,
            online::online_set_nick,
            online::online_heartbeat,
            online::online_friends,
            online::online_friend,
            online::online_story,
            discord::discord_available,
            discord::discord_status,
            discord::game_presence,
            online::online_save_preview,
            online::online_save_send,
            online::online_save_inbox,
            online::online_save_delete,
            online::online_save_use,
        ])
        .build(tauri::generate_context!())
        .expect("causeway failed to start")
        .run(|handle, event| {
            // Normal exits include the window close button and tray Quit.
            // Never wait for Play, Repair or a download to finish.
            if let tauri::RunEvent::Exit = event {
                if let Some(app) = handle.try_state::<App>()
                    && let Ok(_writer) = app.io.try_lock()
                    && let Err(error) = update::finish_on_close(&app.paths)
                {
                    eprintln!("Automatic launcher update deferred: {error:#}");
                }
                let _ = precompile::cancel();
            }
        });
}
