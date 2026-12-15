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
//!
//! VISE 0.6.0: unless `LARP_VISE_STATUS_DEFAULT` is 0/off/false/no, the
//! layer defaults `VISE_STATUS_TOGGLE_VK=0` before loading the core when the
//! user has not set it at all, so the bundled menu's diagnostic overlay (and
//! its stuck centre cursor) starts hidden; a user value, even empty, stands.
//! Unless `LARP_VISE_WAIT_ATTACH` is 0/off/false/no, a core exporting
//! `vise_core_get_status` is polled (15 s, 25 ms apart, holding no lock so
//! VISE's thread-freeze hooking cannot deadlock on us) until it leaves its
//! waiting state or the budget runs out. VISE 0.3.2 already exports that
//! status with the same ABI; only a core without the export is not waited on.
//! Both from VIctory-xmem f89a5870 and 2ef0455b (Tim-van-Oudheusden,
//! GPL-3.0), adapted to this loader.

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

/// The VISE pair's switch reading, default on: unset, empty, 1/on/true/yes
/// (and any other unlisted value, as `switch_on` reads) are on;
/// 0/off/false/no are off.
fn vise_switch_on(var: Option<&str>) -> bool {
    !matches!(
        var.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

/// `LARP_VISE_WAIT_ATTACH` (default on; see `vise_switch_on`).
fn wait_attach_on() -> bool {
    vise_switch_on(std::env::var("LARP_VISE_WAIT_ATTACH").ok().as_deref())
}

/// `LARP_VISE_STATUS_DEFAULT` (default on; see `vise_switch_on`).
fn status_default_on() -> bool {
    vise_switch_on(std::env::var("LARP_VISE_STATUS_DEFAULT").ok().as_deref())
}

/// Should `VISE_STATUS_TOGGLE_VK` be defaulted? Only when it is unset at
/// all. A value the user set, even an empty one, is theirs and stands.
fn should_default_status_vk(existing: Option<&std::ffi::OsStr>) -> bool {
    existing.is_none()
}

/// Defaults `VISE_STATUS_TOGGLE_VK` to `0` when unset (see
/// `should_default_status_vk`), unless `LARP_VISE_STATUS_DEFAULT` is off.
/// Call once, before `vise_core.dll` is loaded, on the startup path:
/// `run.rs` calls `start` after the layer's hooks and before the title's
/// first thread spawns, and no VISE worker exists yet, so no other thread is
/// starting a title hook or reading this variable on VISE's behalf.
fn ensure_status_default() {
    if status_default_on() && should_default_status_vk(std::env::var_os("VISE_STATUS_TOGGLE_VK").as_deref()) {
        // SAFETY: edition 2024 makes `set_var` unsafe; the call order above
        // holds (main startup thread, before title/preload threads and
        // before the VISE core or its worker is loaded).
        unsafe { std::env::set_var("VISE_STATUS_TOGGLE_VK", "0") };
    }
}

/// `vise_core_status_info_t` of VISE 0.6.0 (its `core_runtime.h`), the
/// lock-free snapshot `vise_core_get_status` fills. `size` is the caller's
/// buffer size in (the V1 minimum is 24); the callee may update it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct CoreStatus {
    size: u32,
    state: i32,
    loaded_plugins: u32,
    failed_plugins: u32,
    matched_image_base: u64,
    tick_count: u64,
    luau_watch_active: u32,
    reserved: u32,
}

const _: () = assert!(std::mem::size_of::<CoreStatus>() == 40);

/// Its states.
const STOPPED: i32 = 0;
const WAITING_FOR_IMAGE: i32 = 1;
const ACTIVE: i32 = 2;
const FAILED: i32 = 3;

/// The attach wait: poll budget and interval.
const ATTACH_BUDGET_MS: u64 = 15_000;
const ATTACH_POLL_MS: u64 = 25;

/// Attach is finished once the state is anything but waiting for the image:
/// active, stopped, failed, or a state this build does not know.
fn attach_finished(state: i32) -> bool {
    state != WAITING_FOR_IMAGE
}

/// One poll's decision: `rc` is `vise_core_get_status`'s return (1 ok,
/// 0 invalid), `elapsed_ms` the wait so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AttachStep {
    /// Stop waiting: bad return, or attach finished.
    Done,
    /// Still waiting, budget left: sleep one interval and poll again.
    Wait,
    /// Still waiting, budget spent.
    TimedOut,
}

fn attach_step(rc: i32, state: i32, elapsed_ms: u64, budget_ms: u64) -> AttachStep {
    if rc == 0 || attach_finished(state) {
        AttachStep::Done
    } else if elapsed_ms >= budget_ms {
        AttachStep::TimedOut
    } else {
        AttachStep::Wait
    }
}

/// Polls `next` ((return, snapshot) each time) until a step stops it, at
/// most `budget_ms`, sleeping `interval_ms` between polls. Holds nothing
/// while sleeping; `next` is the caller's lock-free status call.
fn poll_attach<F: FnMut() -> (i32, CoreStatus)>(
    mut next: F,
    budget_ms: u64,
    interval_ms: u64,
) -> (AttachStep, i32, CoreStatus) {
    let started = std::time::Instant::now();
    loop {
        let (rc, status) = next();
        let step = attach_step(rc, status.state, started.elapsed().as_millis() as u64, budget_ms);
        if step != AttachStep::Wait {
            return (step, rc, status);
        }
        std::thread::sleep(std::time::Duration::from_millis(interval_ms));
    }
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
    // Before the core (and its bundled menu plugin's worker) loads: see
    // `ensure_status_default`.
    ensure_status_default();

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
    // VISE's attach status, when the core has it and the wait is on.
    // VISE 0.3.2 and 0.6.0 export it; a core without it is not waited on.
    type GetStatus = unsafe extern "C" fn(*mut CoreStatus) -> i32;
    let get_status: Option<GetStatus> = if wait_attach_on() {
        // SAFETY: a NUL-terminated export name of the loaded module.
        let addr = unsafe { GetProcAddress(module, c"vise_core_get_status".as_ptr().cast()) };
        addr.map(|a| unsafe { std::mem::transmute::<_, GetStatus>(a) })
    } else {
        None
    };
    let root_w = wide(&root);
    // SAFETY: a NUL-terminated folder, read during the call.
    let started = unsafe { bootstrap(root_w.as_ptr()) };
    if started == 1 {
        println!("vise           started from {} (its log: vise.log there)", root.display());
    } else {
        tracing::warn!("vise: vise_core_bootstrap failed ({started}); see vise.log in {}", root.display());
        return;
    }
    // The worker pattern-scans and hooks while this thread would otherwise
    // start the title: wait, holding no lock or heap allocation (VISE
    // freezes other threads to hook), until it leaves its waiting state,
    // the status call refuses, or the budget runs out. Never forever.
    if let Some(poll) = get_status {
        let wait_started = std::time::Instant::now();
        let mut status = CoreStatus { size: std::mem::size_of::<CoreStatus>() as u32, state: WAITING_FOR_IMAGE, ..CoreStatus::default() };
        let (step, rc, done) = poll_attach(
            || {
                // Reset each poll: the callee may have updated `size`.
                status.size = std::mem::size_of::<CoreStatus>() as u32;
                // SAFETY: a valid, writable 40-byte snapshot buffer.
                let rc = unsafe { poll(&mut status) };
                (rc, status)
            },
            ATTACH_BUDGET_MS,
            ATTACH_POLL_MS,
        );
        let elapsed_ms = wait_started.elapsed().as_millis() as u64;
        let (state, loaded, failed) = (done.state, done.loaded_plugins, done.failed_plugins);
        if rc == 0 {
            tracing::warn!("vise: vise_core_get_status returned 0 after {elapsed_ms} ms (state {state}, loaded_plugins {loaded}, failed_plugins {failed}); not waiting further");
        } else if step == AttachStep::TimedOut {
            tracing::warn!("vise: still attaching after {elapsed_ms} ms (state {state}, loaded_plugins {loaded}, failed_plugins {failed}); starting the title anyway");
        } else if state == ACTIVE {
            println!("vise           active after {elapsed_ms} ms (state {state}, loaded_plugins {loaded}, failed_plugins {failed})");
        } else if state == STOPPED {
            tracing::warn!("vise: attach stopped after {elapsed_ms} ms (state {state}, loaded_plugins {loaded}, failed_plugins {failed}); starting the title anyway");
        } else if state == FAILED {
            tracing::warn!("vise: attach failed after {elapsed_ms} ms (state {state}, loaded_plugins {loaded}, failed_plugins {failed}); see vise.log in {}", root.display());
        } else {
            tracing::warn!("vise: attach ended in state {state} after {elapsed_ms} ms (loaded_plugins {loaded}, failed_plugins {failed}); starting the title anyway");
        }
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
    fn the_vise_pair_reads_default_on_unless_an_off_word() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("ON"), Some("true"), Some("True"), Some("yes"), Some("YES"), Some("junk")] {
            // Junk follows switch_on: only the off words below turn it off.
            assert!(vise_switch_on(on), "{on:?} should be on");
        }
        for off in [Some("0"), Some(" 0 "), Some("off"), Some("OFF"), Some("false"), Some("FALSE"), Some("no"), Some("No") ] {
            assert!(!vise_switch_on(off), "{off:?} should be off");
        }
    }

    #[test]
    fn the_status_vk_is_defaulted_only_when_unset() {
        use std::ffi::OsStr;
        assert!(should_default_status_vk(None));
        assert!(!should_default_status_vk(Some(OsStr::new("HOME"))));
        assert!(!should_default_status_vk(Some(OsStr::new("0"))));
        assert!(!should_default_status_vk(Some(OsStr::new(""))));
    }

    #[test]
    fn attach_steps_wait_finish_fail_and_time_out() {
        assert_eq!(ATTACH_BUDGET_MS, 15_000);
        assert_eq!(ATTACH_POLL_MS, 25);
        assert_eq!(std::mem::size_of::<CoreStatus>(), 40);
        // Waiting, budget left: wait. At or past the budget: timed out.
        assert_eq!(attach_step(1, WAITING_FOR_IMAGE, 0, ATTACH_BUDGET_MS), AttachStep::Wait);
        assert_eq!(attach_step(1, WAITING_FOR_IMAGE, ATTACH_BUDGET_MS - 1, ATTACH_BUDGET_MS), AttachStep::Wait);
        assert_eq!(attach_step(1, WAITING_FOR_IMAGE, ATTACH_BUDGET_MS, ATTACH_BUDGET_MS), AttachStep::TimedOut);
        assert_eq!(attach_step(1, WAITING_FOR_IMAGE, ATTACH_BUDGET_MS + 1, ATTACH_BUDGET_MS), AttachStep::TimedOut);
        // Any state but waiting finishes, at any elapsed time.
        for state in [STOPPED, ACTIVE, FAILED, 99] {
            assert!(attach_finished(state));
            assert_eq!(attach_step(1, state, 0, ATTACH_BUDGET_MS), AttachStep::Done);
            assert_eq!(attach_step(1, state, ATTACH_BUDGET_MS + 1, ATTACH_BUDGET_MS), AttachStep::Done);
        }
        assert!(!attach_finished(WAITING_FOR_IMAGE));
        // A refused status call finishes the wait whatever the state.
        assert_eq!(attach_step(0, WAITING_FOR_IMAGE, 0, ATTACH_BUDGET_MS), AttachStep::Done);
        assert_eq!(attach_step(0, ACTIVE, 0, ATTACH_BUDGET_MS), AttachStep::Done);
    }

    #[test]
    fn attach_polling_stops_on_finish_refusal_and_budget() {
        let snap = |state: i32| CoreStatus { state, ..CoreStatus::default() };
        // Waiting, waiting, active: three polls, done, last snapshot kept.
        let seq = [(1, snap(WAITING_FOR_IMAGE)), (1, snap(WAITING_FOR_IMAGE)), (1, snap(ACTIVE))];
        let mut i = 0;
        let (step, rc, status) = poll_attach(|| { let p = seq[i]; i += 1; p }, 15_000, 1);
        assert_eq!((step, rc, status.state), (AttachStep::Done, 1, ACTIVE));
        assert_eq!(i, 3);
        // Refusal on the first poll: done at once, never a second poll.
        let mut n = 0;
        let (step, rc, _) = poll_attach(|| { n += 1; (0, snap(WAITING_FOR_IMAGE)) }, 15_000, 1);
        assert_eq!((step, rc, n), (AttachStep::Done, 0, 1));
        // A zero budget times out on the first still-waiting poll.
        let (step, rc, status) = poll_attach(|| (1, snap(WAITING_FOR_IMAGE)), 0, 1);
        assert_eq!((step, rc, status.state), (AttachStep::TimedOut, 1, WAITING_FOR_IMAGE));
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
