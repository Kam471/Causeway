//! The native shell. Keep platform APIs out of the portable launch path.
use super::{
    Desktop, Overview, cache, checks,
    config::{Action, Options, Profile, Selection},
    gamepads, prefix, profiles, rosetta, saves,
    session::Status,
};
use std::process::Command;
use std::sync::Mutex;

use anyhow::{Context, Result};
use larp_core::{config::MacDirs, ensure_outside_repo};
use serde::{Deserialize, Serialize};
use tauri::{
    Emitter, Manager, State,
    menu::{Menu, MenuItem},
};
use tauri_plugin_dialog::DialogExt;

type Rpc<T> = Result<T, String>;

fn message(error: anyhow::Error) -> String {
    format!("{error:#}")
}

#[tauri::command]
async fn mac_overview(desktop: State<'_, Desktop>) -> Rpc<Overview> {
    desktop.overview().map_err(message)
}

#[tauri::command]
async fn mac_screen(window: tauri::WebviewWindow) -> Option<super::display::Screen> {
    let monitor = window.current_monitor().ok()??;
    let size = monitor.size();
    super::display::Screen::new(size.width, size.height, monitor.scale_factor())
}

#[tauri::command]
async fn mac_choose(
    window: tauri::WebviewWindow,
    desktop: State<'_, Desktop>,
    selection: Selection,
) -> Rpc<Overview> {
    let bottles = if selection == Selection::Prefix
        && Profile::load(&desktop.dirs).map_err(message)?.crossover()
    {
        super::crossover::bottles(&desktop.dirs)
    } else {
        None
    };
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let mut picker = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title(selection.prompt());
        if let Some(folder) = bottles.filter(|p| p.is_dir()) {
            picker = picker
                .set_directory(folder)
                .set_title("Choose a dedicated CrossOver bottle");
        }
        if selection == Selection::Wine {
            picker.blocking_pick_file()
        } else {
            picker.blocking_pick_folder()
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(file) = picked else {
        return desktop.overview().map_err(message);
    };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let path = if selection == Selection::Wine {
        prefix::picked_wine(path).map_err(message)?
    } else {
        path
    };
    desktop
        .edit(|p| p.choose(selection, Some(path)))
        .map_err(message)
}

#[tauri::command]
async fn mac_gamepads(
    window: tauri::WebviewWindow,
    desktop: State<'_, Desktop>,
) -> Rpc<Option<[Option<gamepads::viewer::Sample>; larp_core::apple_pad::SLOTS]>> {
    if !window.is_focused().map_err(|e| e.to_string())? || desktop.busy() {
        return Ok(None);
    }
    Ok(Some(gamepads::viewer::preview()))
}

#[tauri::command]
fn mac_gamepads_end() {
    gamepads::viewer::close();
}

#[tauri::command]
async fn mac_test_vibration(window: tauri::WebviewWindow, slot: usize, revision: u32) -> Rpc<bool> {
    tauri::async_runtime::spawn_blocking(move || {
        gamepads::viewer::pulse(slot, revision, || {
            window.is_focused().unwrap_or(false) && !window.state::<Desktop>().busy()
        })
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn mac_new_prefix(app: tauri::AppHandle, wine: std::path::PathBuf) -> Rpc<Overview> {
    tauri::async_runtime::spawn_blocking(move || {
        let desktop = app.state::<Desktop>();
        desktop.new_prefix(Some(&wine))?;
        desktop.overview()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(message)
}

#[tauri::command]
async fn mac_forget(desktop: State<'_, Desktop>, selection: Selection) -> Rpc<Overview> {
    desktop.edit(|p| p.choose(selection, None)).map_err(message)
}

#[tauri::command]
async fn mac_options(
    desktop: State<'_, Desktop>,
    expected_package: Option<std::path::PathBuf>,
    previous: Options,
    options: Options,
) -> Rpc<Overview> {
    desktop
        .options(expected_package.as_deref(), previous, options)
        .map_err(message)
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Folder {
    Settings,
    Data,
    Backups,
    Logs,
    Cache,
}

#[tauri::command]
async fn mac_finder(desktop: State<'_, Desktop>, folder: Folder) -> Rpc<()> {
    let backups;
    let path = match folder {
        Folder::Settings => &desktop.dirs.support,
        Folder::Data => &desktop.dirs.data,
        Folder::Backups => {
            backups = saves::prepare_folder(&desktop.dirs).map_err(message)?;
            &backups
        }
        Folder::Logs => &desktop.dirs.logs,
        Folder::Cache => &desktop.dirs.cache,
    };
    ensure_outside_repo(path).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(path).map_err(|e| e.to_string())?;
    let result = Command::new("/usr/bin/open")
        .arg(path)
        .status()
        .map_err(|e| e.to_string())?;
    if !result.success() {
        return Err("Finder could not open this folder.".into());
    }
    Ok(())
}

#[tauri::command]
async fn mac_saves(app: tauri::AppHandle, request: saves::Request) -> Rpc<saves::Catalog> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Desktop>().saves(request))
        .await
        .map_err(|e| e.to_string())?
        .map_err(message)
}

#[tauri::command]
async fn mac_profiles(app: tauri::AppHandle, request: profiles::Request) -> Rpc<profiles::Catalog> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Desktop>().profiles(request))
        .await
        .map_err(|e| e.to_string())?
        .map_err(message)
}

#[tauri::command]
async fn mac_profiles_export(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
) -> Rpc<profiles::Exported> {
    tauri::async_runtime::spawn_blocking(move || {
        let (data, count) = app.state::<Desktop>().export_profiles()?;
        let picked = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Export Causeway profiles")
            .set_file_name(profiles::export_file_name())
            .add_filter("Causeway profile export", &["json"])
            .blocking_save_file();
        let Some(file) = picked else {
            return Ok(profiles::Exported {
                saved: false,
                count,
            });
        };
        let path = file
            .into_path()
            .map_err(|_| anyhow::anyhow!("Choose a JSON filename."))?;
        std::fs::write(&path, data).context("Could not save the profile export.")?;
        Ok(profiles::Exported {
            saved: true,
            count,
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(message)
}

#[tauri::command]
async fn mac_profiles_import(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    expected: String,
) -> Rpc<Option<profiles::Imported>> {
    tauri::async_runtime::spawn_blocking(move || {
        let picked = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Import Causeway profiles")
            .add_filter("Causeway profile export", &["json"])
            .blocking_pick_file();
        let Some(file) = picked else {
            return Ok(None);
        };
        let path = file
            .into_path()
            .map_err(|_| anyhow::anyhow!("Choose a profile export file."))?;
        let bytes = profiles::read_export(&path)?;
        app.state::<Desktop>()
            .import_profiles(&expected, &bytes)
            .map(Some)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(message)
}

#[tauri::command]
async fn mac_cache_info(app: tauri::AppHandle) -> Rpc<cache::Info> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Desktop>().cache_info())
        .await
        .map_err(|e| e.to_string())?
        .map_err(message)
}

#[tauri::command]
async fn mac_cache_clear(app: tauri::AppHandle) -> Rpc<cache::Cleared> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Desktop>().cache_clear())
        .await
        .map_err(|e| e.to_string())?
        .map_err(message)
}

#[tauri::command]
async fn mac_support_report(app: tauri::AppHandle) -> Rpc<String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::support::report(&app.state::<Desktop>())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(message)
}

#[tauri::command]
async fn mac_support_save(window: tauri::WebviewWindow, app: tauri::AppHandle) -> Rpc<bool> {
    tauri::async_runtime::spawn_blocking(move || {
        let report = super::support::report(&app.state::<Desktop>())?;
        let picked = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Save Causeway support report")
            .set_file_name(super::support::file_name())
            .add_filter("Text report", &["txt"])
            .blocking_save_file();
        let Some(file) = picked else {
            return Ok(false);
        };
        let path = file
            .into_path()
            .map_err(|_| anyhow::anyhow!("Choose a report filename."))?;
        std::fs::write(&path, report).context("Could not save the support report.")?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(message)
}

#[tauri::command]
async fn mac_f10(
    app: tauri::AppHandle,
    request: saves::settings::Request,
) -> Rpc<saves::settings::Reply> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Desktop>().f10(request))
        .await
        .map_err(|e| e.to_string())?
        .map_err(message)
}

#[tauri::command]
async fn mac_start(
    app: tauri::AppHandle,
    action: Action,
    confirmed: Option<Vec<String>>,
    expected: Option<String>,
    trial: Option<profiles::Trial>,
) -> Rpc<Status> {
    // An optional backup can involve many files. Keep both the window
    // event loop and the async command dispatcher free throughout.
    tauri::async_runtime::spawn_blocking(move || {
        let desktop = app.state::<Desktop>();
        let mut session = desktop
            .session
            .try_lock()
            .map_err(|_| "Wait for the current operation to finish.".to_owned())?;
        session
            .start_reviewed(
                &desktop.dirs,
                action,
                confirmed.as_deref(),
                expected.as_deref(),
                trial,
            )
            .map_err(message)?;
        session.status().map_err(message)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn mac_status(desktop: State<'_, Desktop>) -> Rpc<Status> {
    desktop
        .session
        .try_lock()
        .map_err(|_| "The current operation is still running.")?
        .status()
        .map_err(message)
}

#[tauri::command]
async fn mac_stop_test(desktop: State<'_, Desktop>, id: u32) -> Rpc<Status> {
    desktop
        .session
        .try_lock()
        .map_err(|_| "The current operation is still running.")?
        .stop_test(id)
        .map_err(message)
}

#[tauri::command]
async fn mac_run_checks(
    app: tauri::AppHandle,
    options: checks::Options,
    expected: String,
) -> Rpc<checks::View> {
    tauri::async_runtime::spawn_blocking(move || {
        let desktop = app.state::<Desktop>();
        app.state::<checks::Controller>()
            .run(&desktop, options, Some(&expected))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(message)
}

#[tauri::command]
fn mac_check_status(state: State<'_, checks::Controller>) -> checks::View {
    state.status()
}

#[tauri::command]
fn mac_cancel_checks(state: State<'_, checks::Controller>, id: u32) -> Rpc<checks::View> {
    state.stop(id).map_err(message)
}

// The webview can request this session's current summary by id. Every
// other selection needs a fresh native picker. No supplied path or log.
#[tauri::command]
async fn mac_read_summary(
    window: tauri::WebviewWindow,
    state: State<'_, checks::Controller>,
    current: Option<u32>,
) -> Rpc<Option<String>> {
    const ERROR: &str = "Choose a valid summary.json from the Mac app or test kit.";
    let latest = current
        .map(|id| state.report(id))
        .transpose()
        .map_err(|_| ERROR)?;
    tauri::async_runtime::spawn_blocking(move || {
        let path = if let Some(path) = latest {
            path
        } else {
            let selected = window
                .dialog()
                .file()
                .set_parent(&window)
                .set_title("Choose a Causeway summary")
                .add_filter("JSON summary", &["json"])
                .blocking_pick_file();
            let Some(file) = selected else {
                return Ok(None);
            };
            file.into_path().map_err(|_| ERROR)?
        };
        checks::summary::read(&path)
            .map(Some)
            .map_err(|_| ERROR.to_owned())
    })
    .await
    .map_err(|_| ERROR)?
}

#[tauri::command]
async fn mac_reveal_report(
    state: State<'_, checks::Controller>,
    id: u32,
    step: Option<usize>,
) -> Rpc<()> {
    let report = state.file(id, step).map_err(message)?;
    let result = Command::new("/usr/bin/open")
        .arg("-R")
        .arg(report)
        .status()
        .map_err(|e| e.to_string())?;
    if !result.success() {
        return Err("Finder could not show the file.".into());
    }
    Ok(())
}

#[derive(Serialize)]
struct MetalResult {
    device: String,
    summary: String,
}

fn check_metal() -> Result<MetalResult> {
    // Keep the separate, untimed tests out of the transfer samples.
    // A failure in one test should not hide the results of the others.
    let mut device = String::new();
    let mut passed = true;
    let summary = checks::METAL
        .into_iter()
        .map(|step| (step.label(), checks::metal_stage(step, &mut device)))
        .map(|(label, result)| match result {
            Ok(report) => format!("{label}\n{report}"),
            Err(e) => {
                passed = false;
                format!("{label} failed\n{e:#}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    anyhow::ensure!(passed, "{summary}");
    Ok(MetalResult { device, summary })
}

#[tauri::command]
async fn mac_rosetta() -> Rpc<rosetta::Outcome> {
    tauri::async_runtime::spawn_blocking(rosetta::run)
        .await
        .map_err(|e| e.to_string())?
        .map_err(message)
}

#[tauri::command]
async fn mac_metal() -> Rpc<MetalResult> {
    tauri::async_runtime::spawn_blocking(check_metal)
        .await
        .map_err(|e| e.to_string())?
        .map_err(message)
}

// Keep the standard About, Services, Edit and Window commands.
fn menu(app: &tauri::AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;
    let items = menu.items()?;
    if let Some(application) = items.first().and_then(|item| item.as_submenu()) {
        // Tauri's default application menu ends with AppKit's terminate:
        // action. It skips Tauri's exit-request callback. Route Command-Q
        // through app.exit() so both ways to close can protect a running child.
        if let Some(quit) = application
            .items()?
            .last()
            .and_then(|item| item.as_predefined_menuitem())
        {
            let guarded = MenuItem::with_id(app, "quit", quit.text()?, true, Some("Cmd+Q"))?;
            application.remove(quit)?;
            application.append(&guarded)?;
        }
    }
    for (index, id, label, key, position) in [
        (0, "settings", "Settings…", "Cmd+Comma", 2),
        (1, "game", "Choose Game Folder…", "Cmd+O", 0),
        (1, "refresh", "Check Paths Again", "Cmd+R", 1),
        (1, "console", "Show Console", "Cmd+L", 2),
        (1, "search", "Search Causeway…", "Cmd+K", 3),
    ] {
        if id == "search" && !larp_core::switch_on("LARP_APPLE_HOME") {
            continue;
        }
        if let Some(submenu) = items.get(index).and_then(|item| item.as_submenu()) {
            let item = MenuItem::with_id(app, id, label, true, Some(key))?;
            submenu.insert(&item, position)?;
        }
    }
    Ok(menu)
}

pub fn run() -> Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() == 1 && args[0] == "--test-rosetta" {
        let outcome = rosetta::run()?;
        println!("{}", outcome.summary);
        if !outcome.passed {
            std::process::exit(2);
        }
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--metal-info" {
        println!("{}", super::hardware::hardware().report);
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--metal-check" {
        println!("{}", check_metal()?.summary);
        return Ok(());
    }
    let home = std::env::home_dir()
        .filter(|p| p.is_absolute())
        .context("Cannot find your home folder")?;
    let desktop = Desktop {
        dirs: MacDirs::new(&home),
        session: Mutex::default(),
    };
    if args.first().is_some_and(|a| a == "--checks") {
        return checks::Controller::default().cli(&desktop, checks::Options::parse(&args[1..])?);
    }
    if args.first().is_some_and(|a| a == "--create-prefix") {
        anyhow::ensure!(
            args.len() == 1,
            "--create-prefix uses the saved Wine selection and takes no arguments."
        );
        desktop.new_prefix(None)?;
        println!("Selected a new 64-bit Wine prefix.");
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "--test-layer") {
        let action = super::probe::parse(&args[1..])?;
        super::probe::run(&desktop.dirs, action, std::time::Duration::from_secs(150))?;
        println!("Guest test passed.");
        return Ok(());
    }
    if args.iter().any(|a| a == "--dry-run") {
        let overview = desktop.overview()?;
        println!("Causeway {} ({})", overview.version, overview.architecture);
        let profile = Profile::load(&desktop.dirs)?;
        for (action, name) in [(Action::Check, "Test layer"), (Action::Play, "Play")] {
            match profile.command(&desktop.dirs, action) {
                Ok(_) => println!("{name} paths are valid."),
                Err(e) => println!("{name} unavailable. {e:#}"),
            }
        }
        return Ok(());
    }
    tauri::Builder::default()
        .manage(desktop)
        .manage(checks::Controller::default())
        .plugin(tauri_plugin_dialog::init())
        .menu(menu)
        .on_menu_event(|app, event| {
            if event.id().as_ref() == "quit" {
                app.exit(0);
            } else {
                let _ = app.emit("mac-action", event.id().as_ref());
            }
        })
        .on_window_event(|window, event| {
            if matches!(
                event,
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::ScaleFactorChanged { .. }
            ) {
                let _ = window.emit("mac-action", "screen");
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<Desktop>();
                if state.busy() {
                    api.prevent_close();
                    let _ = window.emit("mac-action", "busy");
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            mac_overview,
            mac_screen,
            mac_run_checks,
            mac_check_status,
            mac_cancel_checks,
            mac_reveal_report,
            mac_read_summary,
            mac_choose,
            mac_new_prefix,
            mac_gamepads,
            mac_gamepads_end,
            mac_test_vibration,
            mac_forget,
            mac_options,
            mac_finder,
            mac_cache_info,
            mac_cache_clear,
            mac_support_report,
            mac_support_save,
            mac_saves,
            mac_f10,
            mac_profiles,
            mac_profiles_export,
            mac_profiles_import,
            mac_rosetta,
            mac_start,
            mac_status,
            mac_stop_test,
            mac_metal
        ])
        .build(tauri::generate_context!())?
        .run(|app, event| {
            // Command-Q can skip WindowEvent::CloseRequested. Do not drop
            // the session lock while the child is still using the profile.
            if let tauri::RunEvent::ExitRequested { api, .. } = event
                && app.state::<Desktop>().busy()
            {
                api.prevent_exit();
                let _ = app.emit("mac-action", "busy");
            }
        });
    Ok(())
}
