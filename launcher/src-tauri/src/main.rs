// Causeway: a launcher for the daily script play\bin\launch.ps1 (or launch-200-fix.ps1).
// A modified version of the VODKA launcher by skuza and contributors
// (https://github.com/skuza-oss/vodka), GPL-3.0-or-later. Modified 2026-12-09. See CREDITS.md.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod model;
mod pcsetup;
mod rig;

use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

use model::Value;
use rig::Paths;

struct App {
    paths: Paths,
    /// one writer of launcher.json at a time
    io: Mutex<()>,
    /// (exe mtime, build name): the hash runs again only when the exe changes
    build: Mutex<(u128, String)>,
    /// summaries of the run logs, read again only when a log changes
    runs: Mutex<rig::RunCache>,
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
            *cache = (stamp, rig::build_name(&self.paths));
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
    def: Value,
    eff: Value,
    overridden: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileView {
    name: String,
    /// switches it changes, and how many of those the daily script does not have now
    count: usize,
    missing: usize,
    series_s: bool,
    intro: bool,
    /// the choices are this profile right now
    active: bool,
    names: Vec<String>,
}

fn profile_views(daily: &model::Daily, state: &model::State) -> Vec<ProfileView> {
    state
        .profiles
        .iter()
        .map(|(name, p)| ProfileView {
            name: name.clone(),
            count: p.overrides.len(),
            missing: p.overrides.keys().filter(|k| !daily.contains(k)).count(),
            series_s: p.series_s,
            intro: p.intro,
            active: state.profile_active(daily, name),
            names: p.overrides.keys().cloned().collect(),
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    paths: Paths,
    /// no play folder found yet: the window shows the first-run screen
    needs_setup: bool,
    error: Option<String>,
    switches: Vec<SwitchView>,
    series_s: bool,
    intro: bool,
    profiles: Vec<ProfileView>,
    frame_rate: String,
    rollbacks: Vec<rig::Rollback>,
    shader_packs: Vec<rig::ShaderPack>,
    src_stamp: String,
    running: bool,
    build: String,
    version: String,
}

fn snapshot(app: &App) -> Snapshot {
    let p = &app.paths;
    let stamp = p.src_stamp();
    let (switches, state, profiles, error) = match p.read_daily() {
        Ok(daily) => {
            let state = p.load_state(&daily);
            let views = daily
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
                        def,
                        eff,
                        overridden: state.overrides.contains_key(&s.name),
                    }
                })
                .collect();
            let profiles = profile_views(&daily, &state);
            (views, state, profiles, None)
        }
        Err(_) if !p.configured => (Vec::new(), model::State::default(), Vec::new(), Some("not set up yet".to_owned())),
        Err(e) => (Vec::new(), model::State::default(), Vec::new(), Some(format!("{e:#}"))),
    };
    Snapshot {
        paths: p.clone(),
        needs_setup: !p.configured,
        error,
        switches,
        series_s: state.series_s,
        intro: state.intro,
        profiles,
        frame_rate: p.frame_rate(),
        rollbacks: rig::rollbacks(p),
        shader_packs: rig::shader_packs(p),
        src_stamp: stamp,
        running: rig::game_running(),
        build: app.build(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

/// Reads the daily script and the choices fresh, changes the choices, saves them.
fn edit(app: &App, change: impl FnOnce(&model::Daily, &mut model::State)) -> Result<Snapshot> {
    {
        let _lock = app.io.lock().unwrap();
        let daily = app.paths.read_daily()?;
        let mut state = app.paths.load_state(&daily);
        change(&daily, &mut state);
        app.paths.save_state(&state)?;
    }
    Ok(snapshot(app))
}

/// First run: is this folder a play folder root? Returns the cleaned root.
#[tauri::command]
fn check_root(path: String) -> Reply<String> {
    reply(rig::check_root(&path).map(|r| r.display().to_string()))
}

/// First run: checks the root, keeps it for the next start, and restarts the launcher on it.
#[tauri::command]
fn set_root(app_handle: tauri::AppHandle, path: String) -> Reply<()> {
    let root = reply(rig::check_root(&path))?;
    reply(rig::save_root(&root))?;
    app_handle.restart()
}

#[tauri::command(async)]
fn load(app: State<'_, App>) -> Snapshot {
    snapshot(&app)
}

#[derive(Deserialize)]
struct Op {
    name: String,
    on: bool,
    val: Option<String>,
}

#[tauri::command(async)]
fn set_switches(app: State<'_, App>, ops: Vec<Op>) -> Reply<Snapshot> {
    reply(edit(&app, |d, s| {
        for op in ops {
            s.set(d, &op.name, op.on, op.val);
        }
    }))
}

#[tauri::command(async)]
fn reset_switch(app: State<'_, App>, name: String) -> Reply<Snapshot> {
    reply(edit(&app, |_, s| {
        s.overrides.remove(&name);
    }))
}

#[tauri::command(async)]
fn reset_all(app: State<'_, App>) -> Reply<Snapshot> {
    reply(edit(&app, |_, s| s.overrides.clear()))
}

#[tauri::command(async)]
fn set_start(app: State<'_, App>, series_s: Option<bool>, intro: Option<bool>) -> Reply<Snapshot> {
    reply(edit(&app, |_, s| {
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
fn back_to_daily(app: State<'_, App>) -> Reply<Snapshot> {
    reply(edit(&app, |_, s| s.back_to_daily()))
}

#[tauri::command(async)]
fn save_profile(app: State<'_, App>, name: String) -> Reply<Snapshot> {
    if model::profile_name(&name).is_none() {
        return Err("give the profile a name".to_owned());
    }
    reply(edit(&app, |_, s| {
        s.save_profile(&name);
    }))
}

#[tauri::command(async)]
fn apply_profile(app: State<'_, App>, name: String) -> Reply<Snapshot> {
    reply(edit(&app, |d, s| {
        s.apply_profile(d, &name);
    }))
}

#[tauri::command(async)]
fn delete_profile(app: State<'_, App>, name: String) -> Reply<Snapshot> {
    reply(edit(&app, |_, s| {
        s.profiles.remove(&name);
    }))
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

#[tauri::command(async)]
fn cache_info(app: State<'_, App>) -> rig::CacheInfo {
    rig::cache_info(&app.paths)
}

#[tauri::command(async)]
fn saves_info(app: State<'_, App>) -> rig::SavesInfo {
    rig::saves_info(&app.paths)
}

#[tauri::command(async)]
fn backup_saves(app: State<'_, App>) -> Reply<String> {
    reply(rig::backup_saves(&app.paths, "manual"))
}

#[tauri::command(async)]
fn pc_checks(app: State<'_, App>) -> Vec<pcsetup::Check> {
    pcsetup::run_checks(&app.paths)
}

#[tauri::command(async)]
fn pc_fix(app: State<'_, App>, id: String) -> Reply<String> {
    reply(pcsetup::apply(&app.paths, &id))
}

#[tauri::command(async)]
fn restore_saves(app: State<'_, App>, name: String) -> Reply<String> {
    reply(rig::restore_saves(&app.paths, &name))
}

#[tauri::command(async)]
fn save_thumb(app: State<'_, App>, mission: String) -> Option<String> {
    rig::save_thumb(&app.paths, &mission)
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
}

#[tauri::command]
fn startup() -> Startup {
    let arg = |key: &str| {
        std::env::args().skip(1).find_map(|a| a.strip_prefix(key).map(|v| v.to_lowercase()))
    };
    Startup { mode: arg("--mode="), tab: arg("--tab="), run: arg("--run=") }
}

#[tauri::command(async)]
fn set_frame_rate(app: State<'_, App>, fps: u32) -> Reply<Snapshot> {
    reply(app.paths.set_frame_rate(fps).map(|_| snapshot(&app)))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    running: bool,
    build: String,
    src_stamp: String,
}

#[tauri::command(async)]
fn status(app: State<'_, App>) -> Status {
    Status { running: rig::game_running(), build: app.build(), src_stamp: app.paths.src_stamp() }
}

#[tauri::command(async)]
fn launch(app: State<'_, App>) -> Reply<()> {
    let _lock = app.io.lock().unwrap();
    reply(rig::launch(&app.paths))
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
    let dir = match which.as_str() {
        "logs" => p.play.join("logs"),
        "play" => p.play.clone(),
        "backups" => rig::backups_dir(p),
        "cache" => match rig::cache_dir(p) {
            // only a folder that is there: opening must not create one
            Some(dir) if dir.is_dir() => dir,
            _ => return Err("the cache folder is not there yet".to_owned()),
        },
        _ => return Err("unknown folder".to_owned()),
    };
    reply(rig::open_folder(&dir))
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
        if !paths.configured {
            anyhow::bail!("no play folder found: set CAUSEWAY_ROOT or run causeway.exe once to set it up");
        }
        let daily = paths.read_daily()?;
        let state = paths.load_state(&daily);
        let changed = paths.write_run(&daily, &state)?;
        let mut out = format!("wrote {}\r\n{} changed lines:\r\n", paths.run.display(), changed.len());
        for l in changed {
            out.push_str(&format!("  {l}\r\n"));
        }
        Ok(out)
    })();
    let (text, code) = match result {
        Ok(t) => (t, 0),
        Err(e) => (format!("dry run failed: {e:#}\r\n"), 1),
    };
    print!("{text}");
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)) {
        let _ = std::fs::write(dir.join("causeway-dryrun.txt"), &text);
    }
    code
}

fn main() {
    if std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("--dry-run")) {
        std::process::exit(dry_run());
    }
    // `causeway.exe --launch`: what the play button does, without the window (end-to-end tests).
    // The result goes to causeway-launch.txt beside the exe.
    if std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("--launch")) {
        let paths = Paths::discover();
        let r = if paths.configured { rig::launch(&paths) } else { Err(anyhow::anyhow!("no play folder found")) };
        let text = match &r {
            Ok(()) => "launched\r\n".to_owned(),
            Err(e) => format!("launch failed: {e:#}\r\n"),
        };
        if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)) {
            let _ = std::fs::write(dir.join("causeway-launch.txt"), &text);
        }
        std::process::exit(if r.is_ok() { 0 } else { 1 });
    }
    tauri::Builder::default()
        .setup(|app| {
            app.manage(App { paths: Paths::discover(), io: Mutex::new(()), build: Mutex::new((0, String::new())), runs: Mutex::new(Default::default()) });
            let window = &app.config().app.windows[0];
            tauri::WebviewWindowBuilder::from_config(app, window)?.build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load,
            check_root,
            set_root,
            set_switches,
            reset_switch,
            reset_all,
            set_start,
            set_frame_rate,
            status,
            launch,
            rollback,
            read_log,
            open_folder,
            back_to_daily,
            save_profile,
            apply_profile,
            delete_profile,
            diff,
            runs,
            read_run,
            startup,
            cache_info,
            saves_info,
            backup_saves,
            close_game,
            save_thumb,
            restore_saves,
            pc_checks,
            pc_fix,
        ])
        .run(tauri::generate_context!())
        .expect("causeway failed to start");
}
