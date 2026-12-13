//! `LARP_VISE`: starts VISE (VI Script Extender, letilav0/VISE, MIT) in this
//! process, the way its own `xinput1_4.dll` proxy does (VISE's
//! `adapters/xinput1_4/proxy.cpp`, `bootstrap_core`): load `vise_core.dll`
//! from its folder and call its `vise_core_bootstrap(root)`, which starts
//! VISE's worker thread. VISE then finds the title's image itself, loads the
//! `.asi` plugins of `<root>\plugins` that export `vise_plugin_init`, and
//! writes `<root>\vise.log`. Nothing of VISE's code is here and no file of
//! it is in this repository: the player drops VISE's release into the folder.
//!
//! For native-settings (rdtg, GPL-3.0): the layer's settings inside the
//! game's own Settings screen. With its `.asi` in VISE's plugins folder, the
//! layer writes the `NativeSettings.xml` beside it from this build's options
//! first (`LARP_NS_XML`, [`crate::settings::nsxml`]).
//!
//! Default: VISE starts only when its files are there (`vise\vise_core.dll`
//! beside `larp.exe`, or the folder or file `LARP_VISE` names); no files,
//! nothing happens, as before. `LARP_VISE=0` never starts it. Every failure
//! is logged and the run goes on without VISE.

use std::path::{Path, PathBuf};

/// VISE's core, in its folder.
const CORE: &str = "vise_core.dll";
/// The folder beside `larp.exe` looked in when `LARP_VISE` names none.
const FOLDER: &str = "vise";
/// native-settings' plugin and its XML, in VISE's plugins folder.
const NS_ASI: &str = "NativeSettings.asi";
const NS_XML: &str = "NativeSettings.xml";

/// What `LARP_VISE` asks for.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    /// `0` / `off`: never.
    Off,
    /// Unset, empty, `1`, `on` or `auto`: the folder beside `larp.exe`, when VISE is in it.
    Auto,
    /// VISE's folder, or its `vise_core.dll`.
    At(PathBuf),
}

fn ask(var: Option<&str>) -> Ask {
    let Some(v) = var.map(|v| v.trim().trim_matches('"').trim()) else {
        return Ask::Auto;
    };
    if v == "0" || v.eq_ignore_ascii_case("off") {
        Ask::Off
    } else if v.is_empty() || v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("auto") {
        Ask::Auto
    } else {
        Ask::At(PathBuf::from(v))
    }
}

/// The core's file for a folder or a file named.
fn core_at(p: &Path) -> PathBuf {
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")) { p.to_owned() } else { p.join(CORE) }
}

/// VISE's plugins folder under `root`: `plugins_dir` of its `vise.ini`
/// (`ini`, a plain relative folder only, as VISE takes it), else `plugins`.
fn plugins_dir(root: &Path, ini: Option<&str>) -> PathBuf {
    let named = ini.and_then(|text| {
        text.lines().rev().find_map(|line| {
            let line = line.split([';', '#']).next().unwrap_or("");
            let (key, value) = line.split_once('=')?;
            (key.trim() == "plugins_dir").then(|| value.trim().trim_matches('"').to_owned())
        })
    });
    let plain = |d: &str| {
        let p = Path::new(d);
        !d.is_empty() && p.is_relative() && p.components().all(|c| matches!(c, std::path::Component::Normal(_)))
    };
    root.join(named.filter(|d| plain(d)).unwrap_or_else(|| "plugins".to_owned()))
}

/// What to do with the `NativeSettings.xml` there is (`existing`) for the
/// one this build writes (`ours`).
#[derive(Debug, PartialEq, Eq)]
enum Xml {
    /// None there, or one the layer wrote that differs: write ours.
    Write,
    /// The layer's, as it would write it now.
    Same,
    /// The player's own (or native-settings' own): left alone.
    Theirs,
}

fn xml_step(existing: Option<&str>, ours: &str) -> Xml {
    match existing {
        None => Xml::Write,
        Some(t) if t == ours => Xml::Same,
        Some(t) if t.contains(crate::settings::nsxml::MARK) => Xml::Write,
        Some(_) => Xml::Theirs,
    }
}

/// `LARP_NS_XML` (default on; `0`/`off` = the layer never writes the XML).
fn ns_xml_on() -> bool {
    larp_core::switch_on("LARP_NS_XML")
}

/// native-settings in `plugins`: its XML from this build's options, the
/// edits going to `settings_file` (the layer's settings file).
fn native_settings(plugins: &Path, settings_file: &Path) {
    if !plugins.join(NS_ASI).is_file() {
        return;
    }
    if !ns_xml_on() {
        println!("vise           native-settings found; LARP_NS_XML=0: its {NS_XML} is left as it is");
        return;
    }
    let path = plugins.join(NS_XML);
    let data_dir = settings_file.parent().and_then(Path::parent);
    let ours = crate::settings::nsxml::xml(data_dir);
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            tracing::warn!("vise: {} not read ({e}); left as it is", path.display());
            return;
        }
    };
    match xml_step(existing.as_deref(), &ours) {
        Xml::Same => println!("vise           native-settings: {} is this build's", path.display()),
        Xml::Theirs => tracing::warn!(
            "vise: {} is not the layer's (no {} line): its rows may name options this build does not read. Delete it to have the layer write this build's, or set LARP_NS_XML=0 to silence this",
            path.display(),
            crate::settings::nsxml::MARK
        ),
        Xml::Write => match std::fs::write(&path, &ours) {
            Ok(()) => println!("vise           native-settings: {} written from this build's settings", path.display()),
            Err(e) => tracing::warn!("vise: {} not written ({e})", path.display()),
        },
    }
}

fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// Starts VISE when its files are there (see the module's notes). Call once,
/// after the layer's own hooks are in the title and before the title runs:
/// VISE's plugins then patch a title the layer is done with.
/// `settings_file`: the layer's settings file (for native-settings' XML).
pub fn start(settings_file: &Path) {
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
        LoadLibraryExW,
    };

    let var = std::env::var("LARP_VISE").ok();
    let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_owned));
    let core = match ask(var.as_deref()) {
        Ask::Off => {
            println!("vise           off (LARP_VISE=0)");
            return;
        }
        Ask::Auto => match &exe_dir {
            Some(d) if d.join(FOLDER).join(CORE).is_file() => d.join(FOLDER).join(CORE),
            // No VISE: nothing to say, as before.
            _ => return,
        },
        Ask::At(p) => {
            let core = core_at(&p);
            if !core.is_file() {
                tracing::warn!("vise: LARP_VISE names {}, which has no {CORE}; VISE not started", p.display());
                return;
            }
            core
        }
    };
    // VISE's own proxy beside larp.exe loads VISE by itself: no second copy.
    if let Some(d) = &exe_dir
        && d.join("xinput1_4.dll").is_file()
    {
        tracing::warn!(
            "vise: an xinput1_4.dll is beside larp.exe (VISE's proxy loads VISE itself); the layer does not start a second VISE. Remove it to have the layer start the one in {}",
            core.display()
        );
        return;
    }
    let name = wide(Path::new(CORE));
    // SAFETY: a NUL-terminated name.
    if !unsafe { GetModuleHandleW(name.as_ptr()) }.is_null() {
        println!("vise           already loaded by something else; not started again");
        return;
    }
    let Some(root) = core.parent().map(Path::to_owned) else { return };
    let ini = std::fs::read_to_string(root.join("vise.ini")).ok();
    native_settings(&plugins_dir(&root, ini.as_deref()), settings_file);

    let path = wide(&core);
    // SAFETY: a NUL-terminated path; the search flags keep VISE's own
    // dependencies to its folder and the system's.
    let module = unsafe {
        LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)
    };
    if module.is_null() {
        tracing::warn!("vise: {} not loaded ({}); the run goes on without VISE", core.display(), std::io::Error::last_os_error());
        return;
    }
    // SAFETY: a NUL-terminated export name of the loaded module.
    let Some(bootstrap) = (unsafe { GetProcAddress(module, c"vise_core_bootstrap".as_ptr().cast()) }) else {
        tracing::warn!("vise: {} has no vise_core_bootstrap; not a VISE core this layer knows", core.display());
        return;
    };
    // VISE's `int __cdecl vise_core_bootstrap(const wchar_t* root_dir)`: starts
    // its worker and returns at once (1 started or running, 0 failed).
    type Bootstrap = unsafe extern "C" fn(*const u16) -> i32;
    // SAFETY: the export's C signature (VISE `core/include/vise/core_runtime.h`).
    let bootstrap: Bootstrap = unsafe { std::mem::transmute(bootstrap) };
    let root_w = wide(&root);
    // SAFETY: a NUL-terminated folder, read during the call.
    let started = unsafe { bootstrap(root_w.as_ptr()) };
    if started == 1 {
        println!("vise           started from {} (its log: vise.log there)", root.display());
    } else {
        tracing::warn!("vise: vise_core_bootstrap failed ({started}); see vise.log in {}", root.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_reads_off_auto_or_a_place() {
        assert_eq!(ask(None), Ask::Auto);
        assert_eq!(ask(Some("")), Ask::Auto);
        assert_eq!(ask(Some(" on ")), Ask::Auto);
        assert_eq!(ask(Some("0")), Ask::Off);
        assert_eq!(ask(Some("OFF")), Ask::Off);
        assert_eq!(ask(Some("\"C:\\vise\"")), Ask::At(PathBuf::from("C:\\vise")));
    }

    #[test]
    fn a_folder_or_the_dll_names_the_core() {
        assert_eq!(core_at(Path::new("vise")), Path::new("vise").join(CORE));
        assert_eq!(core_at(Path::new("x/vise_core.DLL")), PathBuf::from("x/vise_core.DLL"));
    }

    #[test]
    fn plugins_take_a_plain_relative_folder_only() {
        let root = Path::new("root");
        assert_eq!(plugins_dir(root, None), root.join("plugins"));
        assert_eq!(plugins_dir(root, Some("[vise]\nplugins_dir = mods ; mine\n")), root.join("mods"));
        assert_eq!(plugins_dir(root, Some("plugins_dir = ../up\n")), root.join("plugins"));
        assert_eq!(plugins_dir(root, Some("plugins_dir =\n")), root.join("plugins"));
    }

    #[test]
    fn only_the_layers_own_xml_is_written_over() {
        let ours = crate::settings::nsxml::xml(None);
        assert_eq!(xml_step(None, &ours), Xml::Write);
        assert_eq!(xml_step(Some(&ours), &ours), Xml::Same);
        let older = ours.replace("Picture", "Older");
        assert_eq!(xml_step(Some(&older), &ours), Xml::Write);
        assert_eq!(xml_step(Some("<native-settings version=\"1\">"), &ours), Xml::Theirs);
    }
}
