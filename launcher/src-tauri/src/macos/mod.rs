//! Mac desktop entry point and the native operations available to macos.html.
mod config;
mod session;
#[cfg(test)]
mod tests;

use std::process::Command;
use std::sync::Mutex;

use anyhow::{Context, Result};
use larp_core::{config::MacDirs, ensure_outside_repo, i18n};
use serde::{Deserialize, Serialize};
use tauri::{
    Emitter, Manager, State,
    menu::{Menu, MenuItem},
};
use tauri_plugin_dialog::DialogExt;

use config::{Action, Location, Options, Profile, Selection};
use session::{Session, Status};

struct Desktop {
    dirs: MacDirs,
    session: Mutex<Session>,
}

type Rpc<T> = Result<T, String>;

fn message(error: anyhow::Error) -> String {
    format!("{error:#}")
}

#[derive(Serialize)]
struct Overview {
    version: &'static str,
    architecture: &'static str,
    languages: Vec<(&'static str, &'static str)>,
    locations: Vec<Location>,
    options: Options,
}

impl Desktop {
    fn busy(&self) -> bool {
        self.session.lock().unwrap().active().unwrap_or(true)
    }

    fn overview(&self) -> Result<Overview> {
        let profile = Profile::load(&self.dirs)?;
        Ok(Overview {
            version: env!("CARGO_PKG_VERSION"),
            architecture: std::env::consts::ARCH,
            languages: i18n::languages().collect(),
            locations: profile.locations(),
            options: profile.options,
        })
    }

    fn edit(&self, change: impl FnOnce(&mut Profile)) -> Result<Overview> {
        let _lock = self.session.lock().unwrap();
        let mut profile = Profile::load(&self.dirs)?;
        change(&mut profile);
        profile.save(&self.dirs)?;
        self.overview()
    }
}

#[tauri::command]
async fn mac_overview(desktop: State<'_, Desktop>) -> Rpc<Overview> {
    desktop.overview().map_err(message)
}

#[tauri::command]
async fn mac_choose(
    window: tauri::WebviewWindow,
    desktop: State<'_, Desktop>,
    selection: Selection,
) -> Rpc<Overview> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let picker = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title(selection.prompt());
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
    desktop
        .edit(|p| p.choose(selection, Some(path)))
        .map_err(message)
}

#[tauri::command]
async fn mac_forget(desktop: State<'_, Desktop>, selection: Selection) -> Rpc<Overview> {
    desktop.edit(|p| p.choose(selection, None)).map_err(message)
}

#[tauri::command]
async fn mac_options(desktop: State<'_, Desktop>, options: Options) -> Rpc<Overview> {
    desktop.edit(|p| p.options = options).map_err(message)
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Folder {
    Settings,
    Data,
    Logs,
    Cache,
}

#[tauri::command]
async fn mac_finder(desktop: State<'_, Desktop>, folder: Folder) -> Rpc<()> {
    let path = match folder {
        Folder::Settings => &desktop.dirs.support,
        Folder::Data => &desktop.dirs.data,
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
async fn mac_start(desktop: State<'_, Desktop>, action: Action) -> Rpc<Status> {
    let mut session = desktop.session.lock().unwrap();
    let profile = Profile::load(&desktop.dirs).map_err(message)?;
    session
        .start(&desktop.dirs, &profile, action)
        .map_err(message)?;
    session.status().map_err(message)
}

#[tauri::command]
async fn mac_status(desktop: State<'_, Desktop>) -> Rpc<Status> {
    desktop.session.lock().unwrap().status().map_err(message)
}

#[derive(Serialize)]
struct MetalResult {
    device: String,
    summary: String,
}

fn check_metal() -> Result<MetalResult> {
    // Keep pipeline setup and the separate, untimed draw out of the
    // transfer samples. Neither check opens a drawable or starts Wine.
    let report = larp_gpu::metal::check(8, 120)?;
    let device = larp_gpu::metal::check_draw().context("Offscreen Metal draw failed")?;
    Ok(MetalResult {
        summary: format!(
            "{report}\n\nOffscreen draw on {device}. Both passes matched the CPU reference."
        ),
        device: report.device,
    })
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
    ] {
        if let Some(submenu) = items.get(index).and_then(|item| item.as_submenu()) {
            let item = MenuItem::with_id(app, id, label, true, Some(key))?;
            submenu.insert(&item, position)?;
        }
    }
    Ok(menu)
}

pub fn run() -> Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a| a == "--metal-check") {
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
            mac_choose,
            mac_forget,
            mac_options,
            mac_finder,
            mac_start,
            mac_status,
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
