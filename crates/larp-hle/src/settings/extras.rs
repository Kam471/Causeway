//! The rows of the game's Settings screen (native-settings, [`super::nsxml`])
//! that are not options of this layer's menu: what the launcher acts on at
//! the next start (`multiplayer`, `coop`, `next_start`) and what this layer
//! does at once (`perf_panel`, `support_zip`, `copy_invite`), so that a pad
//! reaches them from the pause menu.
//!
//! native-settings only writes `settings.ini`. With `LARP_NS_LIVE` (on; `0`
//! or `off` = nothing here runs, as before) a thread looks at the file's
//! time once a second, and when it changed reads these keys: a new
//! `perf_panel` value sets the performance panel's size; mouse scales are
//! applied through the same targets as F10; `support_zip = now`
//! makes a support zip and `copy_invite = now` copies the co-op invite code,
//! each then written back as `default` so that the row can be used again.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Keys of `settings.ini` that are not options of the layer's menu: not an
/// unknown key in the log.
pub(crate) const KEYS: [&str; 6] = ["multiplayer", "coop", "next_start", "perf_panel", "support_zip", "copy_invite"];

/// How often the file's time is looked at.
const EVERY: Duration = Duration::from_secs(1);

/// The value of `key` in `text` (`key = value` lines), lowercase; the last
/// line wins, as when the file is read.
pub(crate) fn value(text: &str, key: &str) -> Option<String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.starts_with([';', '#']) {
                return None;
            }
            let (k, v) = line.split_once('=')?;
            (k.trim() == key).then(|| v.split(['#', ';']).next().unwrap_or_default().trim().to_ascii_lowercase())
        })
        .next_back()
}

/// `text` with each `key = ...` line set to `key = value`, line ends kept.
pub(crate) fn with_value(text: &str, key: &str, value: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let end = &line[body.len()..];
        let is_key = body.split_once('=').is_some_and(|(k, _)| k.trim() == key) && !body.trim_start().starts_with([';', '#']);
        if is_key {
            out.push_str(&format!("{key} = {value}"));
            out.push_str(end);
        } else {
            out.push_str(line);
        }
    }
    out
}

/// What a read of the file asks for, against the `perf_panel` value seen
/// before.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Asked {
    pub perf: Option<larp_gpu::overlay::perf::Size>,
    pub zip: bool,
    pub copy: bool,
}

pub(crate) fn asked(text: &str, perf_before: &mut Option<String>) -> Asked {
    use larp_gpu::overlay::perf::Size;
    let perf_now = value(text, "perf_panel");
    let perf = if perf_now != *perf_before {
        *perf_before = perf_now.clone();
        match perf_now.as_deref() {
            Some("off") => Some(Size::Off),
            Some("small") => Some(Size::Small),
            Some("monitor") => Some(Size::Monitor),
            Some("full") => Some(Size::Medium),
            _ => None,
        }
    } else {
        None
    };
    Asked {
        perf,
        zip: value(text, "support_zip").as_deref() == Some("now"),
        copy: value(text, "copy_invite").as_deref() == Some("now"),
    }
}

/// Only the two relative mouse scales can be applied here. In particular,
/// importing a settings file must not change a title setting mid-frame.
fn mouse_edit(def: &larp_game::settings::Setting, text: &str) -> Option<super::Pick> {
    if !matches!(def.target, larp_game::settings::Target::MouseSpeed { .. }) {
        return None;
    }
    // Missing or partial lines are not resets. The Default choice is.
    super::parse(def, &value(text, def.key)?)
}

fn sync_mouse(path: &Path, text: &str, stamp: SystemTime) {
    if !crate::modules::gameinput::tuning::enabled() {
        return;
    }
    let mut state = super::state();
    let Some(s) = state.as_mut().filter(|s| s.path == path) else { return };
    // A concurrent F10 save may have finished between the read and this lock.
    if std::fs::metadata(path).and_then(|m| m.modified()).ok() != Some(stamp) {
        return;
    }
    for opt in &mut s.opts {
        if let Some(pick) = mouse_edit(opt.def, text)
            && opt.wanted != pick
        {
            opt.wanted = pick;
            opt.running = pick;
            super::ours(opt.def, opt.written());
            s.file.set(opt.def.key, pick.map_or("default", |i| opt.def.choices[i].text), opt.def.page);
        }
    }
}

/// Starts the watch of `path` (`LARP_NS_LIVE`).
pub(super) fn start(path: PathBuf) {
    if !larp_core::switch_on("LARP_NS_LIVE") {
        return;
    }
    let _ = std::thread::Builder::new().name("larp settings rows".into()).spawn(move || {
        // A perf_panel row already set at the start does not override
        // LARP_PERF_OVERLAY; one changed later does.
        let mut perf = std::fs::read_to_string(&path).ok().and_then(|t| value(&t, "perf_panel"));
        if std::env::var_os("LARP_PERF_OVERLAY").is_none() {
            perf = None;
        }
        let mut seen: Option<SystemTime> = None;
        loop {
            let time = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            if let Some(stamp) = time
                && time != seen
                && let Ok(text) = std::fs::read_to_string(&path)
                && std::fs::metadata(&path).and_then(|m| m.modified()).ok() == time
            {
                // Remember only what we read. A write during a slow action
                // must be noticed on the next poll. Retry transient failures.
                seen = time;
                sync_mouse(&path, &text, stamp);
                act(&path, &text, asked(&text, &mut perf));
            }
            std::thread::sleep(EVERY);
        }
    });
}

/// The fresh settings text with the still-now resets applied, or
/// None when neither asked key is still now (nothing to write back,
/// so a concurrent Settings change is left untouched instead of
/// being overwritten with a snapshot).
fn reset_keys(fresh: &str, zip: bool, copy: bool) -> Option<String> {
    let mut text = fresh.to_owned();
    let mut changed = false;
    if zip && value(&text, "support_zip").as_deref() == Some("now") {
        text = with_value(&text, "support_zip", "default");
        changed = true;
    }
    if copy && value(&text, "copy_invite").as_deref() == Some("now") {
        text = with_value(&text, "copy_invite", "default");
        changed = true;
    }
    changed.then_some(text)
}

fn act(path: &Path, _text: &str, asked: Asked) {
    if let Some(size) = asked.perf {
        larp_gpu::overlay::perf::set_size(size);
    }
    if asked.zip {
        match support_zip(path) {
            Ok(zip) => larp_gpu::overlay::notice::show(
                "support zip",
                &["Support zip saved", &zip.display().to_string()],
                Some(Duration::from_secs(8)),
            ),
            Err(e) => larp_gpu::overlay::notice::show(
                "support zip",
                &["Support zip not made", &e],
                Some(Duration::from_secs(8)),
            ),
        }
    }
    if asked.copy {
        let (head, line) = match copy_invite() {
            Ok(code) => ("Invite code copied", code),
            Err(e) => ("Invite code not copied", e),
        };
        larp_gpu::overlay::notice::show("invite", &[head, &line], Some(Duration::from_secs(6)));
    }
    if asked.zip || asked.copy {
        // Re-read immediately before saving: the zip/copy work above
        // can take seconds, and a Settings change written meanwhile
        // must not be overwritten by the snapshot this call started
        // from. Only resets still now in the fresh text are applied.
        match std::fs::read_to_string(path) {
            Ok(fresh) => {
                if let Some(fresh) = reset_keys(&fresh, asked.zip, asked.copy)
                    && let Err(e) = super::save(path, &fresh)
                {
                    tracing::warn!("settings rows: {} not written back ({e})", path.display());
                }
            }
            Err(e) => tracing::warn!("settings rows: {} not re-read before write-back ({e})", path.display()),
        }
    }
}

/// A command with no window of its own.
fn quiet(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut c = std::process::Command::new(program);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// The co-op invite code (`LARP_COOP_INVITE`, set by the launch script when
/// it hosts) on the clipboard, through Windows' `clip`.
fn copy_invite() -> Result<String, String> {
    use std::io::Write;
    let code = std::env::var("LARP_COOP_INVITE").ok().filter(|c| !c.trim().is_empty()).ok_or("not hosting co-op this run")?;
    let mut clip = quiet("clip.exe").stdin(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    clip.stdin.take().ok_or("no input")?.write_all(code.trim().as_bytes()).map_err(|e| e.to_string())?;
    clip.wait().map_err(|e| e.to_string())?;
    Ok(code.trim().to_owned())
}

/// What goes into a support zip: the settings folder's small text files
/// (settings, achievements; never the saves), the launch logs
/// (`play\logs`), sixm's logs and the co-op server's.
fn support_files(settings: &Path, play: Option<&Path>) -> Vec<PathBuf> {
    let listed = |dir: &Path, keep: &dyn Fn(&str) -> bool| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.file_name().and_then(|n| n.to_str()).is_some_and(keep))
            .collect()
    };
    let mut files = Vec::new();
    if let Some(dir) = settings.parent() {
        files.extend(listed(dir, &|n| n.ends_with(".ini") || n.ends_with(".txt")));
    }
    if let Some(play) = play {
        files.extend(listed(&play.join("logs"), &|n| n.ends_with(".log") || n.ends_with(".txt")));
        files.extend(listed(&play.join("coop-server"), &|n| n.ends_with(".log")));
        files.extend(listed(play, &|n| n.starts_with("coop-") && n.ends_with(".txt")));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        files.extend(listed(&Path::new(&local).join(r"larp\mods-data\sixm"), &|n| n.ends_with(".log")));
    }
    files
}

/// Zips [`support_files`] into `play\support` with PowerShell's
/// `Compress-Archive`; the zip's path.
fn support_zip(settings: &Path) -> Result<PathBuf, String> {
    let play = std::env::current_exe().ok().and_then(|e| e.parent().and_then(Path::parent).map(Path::to_path_buf));
    let files = support_files(settings, play.as_deref());
    if files.is_empty() {
        return Err("no logs found".into());
    }
    let dir = play.clone().unwrap_or_else(|| settings.parent().map(Path::to_path_buf).unwrap_or_default()).join("support");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let zip = dir.join(format!("causeway-support-{stamp}.zip"));
    let status = quiet("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", "& { Compress-Archive -LiteralPath $args[0..($args.Count - 2)] -DestinationPath $args[-1] -Force }"])
        .args(&files)
        .arg(&zip)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() || !zip.is_file() {
        return Err(format!("Compress-Archive failed ({status})"));
    }
    tracing::info!(zip = %zip.display(), files = files.len(), "settings rows: support zip made");
    Ok(zip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_gpu::overlay::perf::Size;

    #[test]
    fn live_mouse_edits_accept_the_last_complete_value_and_an_explicit_reset() {
        let def = |key| larp_game::settings::SETTINGS.iter().find(|d| d.key == key).unwrap();
        let speed = def("mouse_speed");
        let text = "mouse_speed = 50%\r\nmouse_speed = 95% ; fine\r\nmouse_aim_speed = default\n";
        let Some(Some(index)) = mouse_edit(speed, text) else { panic!("valid scale missing") };
        assert_eq!(speed.choices[index].value, 0.95);
        assert_eq!(mouse_edit(def("mouse_aim_speed"), text), Some(None));
        for incomplete in ["", "mouse_speed = ", "# mouse_speed = default", "mouse_speed = nan"] {
            assert_eq!(mouse_edit(speed, incomplete), None);
        }
        assert_eq!(mouse_edit(def("frame_rate"), "frame_rate = 60"), None);
    }

    #[test]
    fn values_are_read_as_the_file_is() {
        let text = "; c\r\nperf_panel = Full  # x\r\nsupport_zip=now\r\n# copy_invite = now\r\n";
        assert_eq!(value(text, "perf_panel").as_deref(), Some("full"));
        assert_eq!(value(text, "support_zip").as_deref(), Some("now"));
        assert_eq!(value(text, "copy_invite"), None);
    }

    #[test]
    fn a_value_is_written_back_with_its_line_end() {
        let text = "a = 1\r\nsupport_zip = now\r\n# support_zip = now\r\nb = 2";
        assert_eq!(with_value(text, "support_zip", "default"), "a = 1\r\nsupport_zip = default\r\n# support_zip = now\r\nb = 2");
    }

    #[test]
    fn the_perf_row_acts_on_a_change_only() {
        let mut before = Some("off".to_owned());
        assert_eq!(asked("perf_panel = off", &mut before).perf, None);
        assert_eq!(asked("perf_panel = small", &mut before).perf, Some(Size::Small));
        assert_eq!(asked("perf_panel = small", &mut before).perf, None);
        assert_eq!(asked("perf_panel = monitor", &mut before).perf, Some(Size::Monitor));
        assert_eq!(asked("perf_panel = full\nsupport_zip = now", &mut before), Asked { perf: Some(Size::Medium), zip: true, copy: false });
        assert_eq!(asked("perf_panel = default", &mut before).perf, None);
    }

    #[test]
    fn every_key_is_a_launch_or_live_key_not_an_option() {
        for key in KEYS {
            assert!(!larp_game::settings::SETTINGS.iter().any(|s| s.key == key), "{key}");
        }
    }

    #[test]
    fn a_reset_reapplied_to_fresh_text_keeps_other_changes() {
        // A Settings change that landed while the zip was being made
        // (coop = host) survives; only the still-now rows reset.
        let fresh = "coop = host\nsupport_zip = now\ncopy_invite = now\n";
        assert_eq!(
            reset_keys(fresh, true, true).as_deref(),
            Some("coop = host\nsupport_zip = default\ncopy_invite = default\n")
        );
        // The player turned the row off meanwhile: nothing to write.
        assert_eq!(reset_keys("support_zip = off\n", true, false), None);
        // Not asked for: untouched even if still now.
        assert_eq!(reset_keys(fresh, false, false), None);
        assert_eq!(reset_keys(fresh, true, false).as_deref(), Some("coop = host\nsupport_zip = default\ncopy_invite = now\n"));
    }
}
