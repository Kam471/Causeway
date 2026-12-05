//! The logs for a report in one zip (`larp zip-logs`, F6 in game; `LARP_BUG_REPORT`).
//!
//! A report needs the play log, the settings and the crash logs, and finding
//! three files in three folders is where reports go wrong. Plain logs are
//! also large (tens of MB for a long run), while deflate at level 9 packs one
//! to about a tenth. So this writes `<logs>\larp-logs-<date>-<time>.zip` with
//! whatever of these exists:
//!
//! - the play log: `LARP_LOG_FILE` when it names one this run writes, else
//!   the newest `play*.log` or `larp-*.log` in the logs folder (the
//!   launcher's `logs\play.log`, and each earlier run's copy);
//! - the layer's settings file (`larp-settings.txt`, beside the saves);
//! - per title folder `<data>\<title id>`: `crashes.log`, and the newest
//!   `*.crash.log` in its `temp`.
//!
//! Nothing else: no saves, shaders, game files or dumps. A file over [`MOST`]
//! is cut to its last [`TAIL`] bytes (the end holds the crash) and
//! `README.txt` in the zip says so. In the zipped copies the user folder in
//! paths (`%USERPROFILE%`) is written as `%USERPROFILE%` (README.txt says so).
//! That is all: 8.3 short paths (`NAME~1`) and the user name outside a path
//! stay as they are, so look through a log before posting it.
//!
//! Ported from Darner (`crates/darner-gpu/src/log_zip.rs` and `zip.rs`,
//! GPL-3.0), which took the idea from the crash reports of its own PC. The
//! paths are larp's: the launcher writes `logs\play.log` beside the package,
//! and `larp zip-logs` can be run without the game.

use std::io;
use std::path::{Path, PathBuf};

use crate::zip;

/// The largest log put in the zip whole; a bigger one gets only its last [`TAIL`] bytes.
pub const MOST: u64 = 200 << 20;
/// The cap in the game, where the zip is built in the game's own memory: a log over this
/// gets its last [`TAIL`] bytes.
pub const MOST_IN_GAME: u64 = 64 << 20;
/// How much of the end of a log over [`MOST`] goes in the zip (the crash is at the end).
pub const TAIL: u64 = 64 << 20;
/// Deflate's strongest level: logs are text, packed once and read once.
const LEVEL: i32 = 9;

/// `%LOCALAPPDATA%\larp`, or the folder `LARP_HOME` names.
pub fn home() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    set("LARP_HOME").or_else(|| set("LOCALAPPDATA").map(|base| base.join("larp")))
}

/// The log this run writes (`LARP_LOG_FILE`), if any.
pub fn current_log() -> Option<PathBuf> {
    std::env::var_os("LARP_LOG_FILE").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The title folders in `data`: `<data>\<title id>`, the id as eight hex digits.
pub fn titles_in(data: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(data) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.len() == 8 && name.bytes().all(|b| b.is_ascii_hexdigit()) && e.path().is_dir()
        })
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

/// The newest file in `dir` whose name `wanted` takes.
fn newest(dir: &Path, wanted: impl Fn(&str) -> bool) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && wanted(&e.file_name().to_string_lossy()))
        .filter_map(|e| Some((e.metadata().and_then(|m| m.modified()).ok()?, e.path())))
        .max()
        .map(|(_, path)| path)
}

/// Whether a file name is a play log this layer or its launcher writes.
fn is_play_log(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".log") && (lower.starts_with("play") || lower.starts_with("larp-"))
}

/// What goes into the zip: `(name in the zip, file)`. `current`: this run's log;
/// `settings`: the layer's settings file.
pub fn pick(
    logs: &Path,
    titles: &[PathBuf],
    settings: Option<&Path>,
    current: Option<&Path>,
) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let play = current
        .filter(|p| p.is_file() && name_of(p).to_ascii_lowercase().ends_with(".log"))
        .map(Path::to_path_buf)
        .or_else(|| newest(logs, is_play_log));
    if let Some(play) = play {
        out.push((name_of(&play), play));
    }
    if let Some(settings) = settings {
        let name = name_of(settings);
        let lower = name.to_ascii_lowercase();
        if settings.is_file() && (lower.ends_with(".ini") || lower.ends_with(".txt")) {
            out.push((name, settings.to_path_buf()));
        }
    }
    for title in titles {
        let id = name_of(title);
        let crashes = title.join("crashes.log");
        if crashes.is_file() {
            out.push((format!("{id}/crashes.log"), crashes));
        }
        if let Some(crash) = newest(&title.join("temp"), |n| n.ends_with(".crash.log")) {
            out.push((format!("{id}/temp/{}", name_of(&crash)), crash));
        }
    }
    out
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// The zip's file name at the local time `(year, month, day, hour, minute, second)`.
fn zip_name((y, mo, d, h, mi, s): (u16, u16, u16, u16, u16, u16)) -> String {
    format!("larp-logs-{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}.zip")
}

/// The local time now, and its MS-DOS date and time for the zip's entries.
fn now() -> ((u16, u16, u16, u16, u16, u16), (u16, u16)) {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut t = SYSTEMTIME::default();
    // SAFETY: the call fills a structure of ours.
    unsafe { GetLocalTime(&mut t) };
    let fields = (t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    let time = (t.wHour << 11) | (t.wMinute << 5) | (t.wSecond / 2);
    let date = (t.wYear.saturating_sub(1980) << 9) | (t.wMonth << 5) | t.wDay;
    (fields, (time, date))
}

/// What [`hide_profile`] writes for the user's folder in a path, and for the name in `Users\<name>`.
const PROFILE: &[u8] = b"%USERPROFILE%";
const NAME: &[u8] = b"%USERNAME%";

/// `text` with the user's folder `profile` (`C:\Users\<name>`, as `\`, `/` or `\\`, any case)
/// written as `%USERPROFILE%`, and `Users\<name>` without the drive as `Users\%USERNAME%`:
/// the user folder stays out of the paths in a report posted in public (not 8.3 short paths,
/// not the name elsewhere in the text). Only a whole name is taken
/// (`<name>2` is another user's). `None`: nothing to hide.
fn hide_profile(text: &[u8], profile: &str) -> Option<Vec<u8>> {
    let profile = profile.trim_end_matches(['\\', '/']);
    let name = profile.rsplit(['\\', '/']).next().filter(|n| !n.is_empty() && *n != profile)?;
    let mut finds: Vec<(Vec<u8>, &[u8], usize)> = Vec::new();
    for sep in ["\\", "/", "\\\\"] {
        let full = profile.replace(['\\', '/'], sep);
        // (Kept: the `Users\` before the name; the name alone is replaced.)
        let users = format!("Users{sep}{name}");
        finds.push((full.into_bytes(), PROFILE, 0));
        finds.push((users.into_bytes(), NAME, 5 + sep.len()));
    }
    let firsts: Vec<u8> = finds.iter().map(|(f, ..)| f[0].to_ascii_lowercase()).collect();
    let part_of_name = |b: u8| b.is_ascii_alphanumeric() || b"_.-".contains(&b);
    let (mut out, mut from, mut at, mut any) = (Vec::new(), 0, 0, false);
    while at < text.len() {
        let first = text[at].to_ascii_lowercase();
        let hit = firsts.contains(&first).then(|| {
            finds.iter().find(|(find, ..)| {
                text.get(at..at + find.len()).is_some_and(|s| s.eq_ignore_ascii_case(find))
                    && !text.get(at + find.len()).is_some_and(|&b| part_of_name(b))
            })
        });
        match hit.flatten() {
            Some((find, with, keep)) => {
                out.extend_from_slice(&text[from..at + keep]);
                out.extend_from_slice(with);
                at += find.len();
                from = at;
                any = true;
            }
            None => at += 1,
        }
    }
    any.then(|| {
        out.extend_from_slice(&text[from..]);
        out
    })
}

/// Writes `files` (from [`pick`]) into a new zip in `reports`, named `name`, the user's
/// folder `profile` hidden in the copies ([`hide_profile`]; the files on disk stay as they
/// are). A file over `most` bytes goes in as its last `tail` bytes, from the next line on,
/// and `README.txt` says so. The zip and the names of the logs in it.
fn write(
    files: &[(String, PathBuf)],
    reports: &Path,
    name: &str,
    when: (u16, u16),
    profile: Option<&str>,
    most: u64,
    tail: u64,
) -> io::Result<(PathBuf, Vec<String>)> {
    if files.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no logs found"));
    }
    let (mut entries, mut notes, mut hidden) = (Vec::new(), String::new(), false);
    for (inside, path) in files {
        let size = std::fs::metadata(path)?.len();
        let mut data = if size > most {
            use std::io::{Read, Seek, SeekFrom};
            let mut file = std::fs::File::open(path)?;
            file.seek(SeekFrom::Start(size.saturating_sub(tail)))?;
            let mut cut = Vec::new();
            file.take(tail).read_to_end(&mut cut)?;
            // Start on a whole line.
            let from = cut.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1);
            cut.drain(..from);
            notes.push_str(&format!("{inside}: {} MB, over the {} MB a report zip takes whole; only its last {} MB is here, from a whole line when it has one\r\n", size >> 20, most >> 20, tail >> 20));
            cut
        } else {
            std::fs::read(path)?
        };
        if let Some(less) = profile.and_then(|p| hide_profile(&data, p)) {
            data = less;
            hidden = true;
        }
        entries.push((inside.clone(), data));
    }
    if hidden {
        notes.push_str("The user folder in paths is written as %USERPROFILE% (and Users\\<name> as Users\\%USERNAME%) in these copies; the logs on the PC are unchanged. Short 8.3 paths (NAME~1) and the user name outside a path are not replaced: look through the logs before you post them.\r\n");
    }
    if !notes.is_empty() {
        entries.push(("README.txt".to_owned(), notes.into_bytes()));
    }
    let written: Vec<String> = entries.iter().map(|(n, _)| n.clone()).filter(|n| n != "README.txt").collect();
    let bytes = zip::write_packed(&entries, when, LEVEL)?;
    std::fs::create_dir_all(reports)?;
    let to = reports.join(name);
    // Written whole under another name first: a zip is never seen half written.
    let part = reports.join(format!("{name}.part"));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, &to).inspect_err(|_| drop(std::fs::remove_file(&part)))?;
    Ok((to, written))
}

/// Zips the logs for a report into `logs` (see the module's notes). The zip and
/// what is in it, by name.
pub fn make(
    logs: &Path,
    titles: &[PathBuf],
    settings: Option<&Path>,
    current: Option<&Path>,
) -> io::Result<(PathBuf, Vec<String>)> {
    make_capped(logs, titles, settings, current, MOST, TAIL)
}

/// [`make`] with the cap `most` and the tail `tail` of a log over it.
pub fn make_capped(
    logs: &Path,
    titles: &[PathBuf],
    settings: Option<&Path>,
    current: Option<&Path>,
    most: u64,
    tail: u64,
) -> io::Result<(PathBuf, Vec<String>)> {
    let files = pick(logs, titles, settings, current);
    let (fields, when) = now();
    let name = zip_name(fields);
    let profile = std::env::var("USERPROFILE").ok();
    write(&files, logs, &name, when, profile.as_deref(), most, tail)
}

/// Opens File Explorer on the folder of `zip`, with it picked.
pub fn show(zip: &Path) {
    use std::os::windows::process::CommandExt;
    // Explorer reads `/select,` and the path as one argument, quoted as a whole path.
    if let Err(e) = std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", zip.display()))
        .spawn()
    {
        tracing::warn!(error = %e, zip = %zip.display(), "logs zip: File Explorer did not open");
    }
}

/// The folders the in-game key zips from, set once at the start.
struct Sources {
    logs: PathBuf,
    titles: Vec<PathBuf>,
    settings: Option<PathBuf>,
}

static SOURCES: std::sync::Mutex<Option<Sources>> = std::sync::Mutex::new(None);

/// Tells the in-game key where the logs, the title folders and the settings
/// are. Called at the start, before the title runs.
pub fn configure(logs: PathBuf, titles: Vec<PathBuf>, settings: Option<PathBuf>) {
    let mut sources = SOURCES.lock().unwrap_or_else(|e| e.into_inner());
    *sources = Some(Sources { logs, titles, settings });
}

/// Whether the in-game key is on: `LARP_BUG_REPORT` is not `0` (unset: on, as
/// the menu entry is in Darner).
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_BUG_REPORT").map_or(true, |v| v.trim() != "0")
    })
}

/// F6 was pressed: zips the logs on a thread of its own (level-9 deflate of a
/// long log takes a while, and the title keeps drawing meanwhile).
pub fn at_key() {
    let Some((logs, titles, settings)) = ({
        let sources = SOURCES.lock().unwrap_or_else(|e| e.into_inner());
        sources.as_ref().map(|s| (s.logs.clone(), s.titles.clone(), s.settings.clone()))
    }) else {
        tracing::warn!("bug report: no logs folder was registered at the start");
        return;
    };
    let zipping = move || {
        match make_capped(&logs, &titles, settings.as_deref(), current_log().as_deref(), MOST_IN_GAME, TAIL) {
            Ok((zip, names)) => {
                tracing::info!(zip = %zip.display(), files = names.len(), "bug report: the logs are zipped");
                if names.is_empty() {
                    tracing::warn!("bug report: no log file was found");
                }
                show(&zip);
            }
            Err(e) => tracing::warn!(error = %e, "bug report: the logs were not zipped"),
        }
    };
    if let Err(e) = std::thread::Builder::new().name("larp-log-zip".into()).spawn(zipping) {
        tracing::warn!(error = %e, "bug report: no thread to zip the logs");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("larp-log-zip-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(path: &Path, text: &[u8], age_s: u64) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        let when = std::time::SystemTime::now() - std::time::Duration::from_secs(age_s);
        std::fs::File::options().write(true).open(path).unwrap().set_modified(when).unwrap();
    }

    #[test]
    fn a_log_comes_back_whole_from_the_zip_and_packs_small() {
        let dir = folder("round");
        let log: Vec<u8> = (0..20_000).flat_map(|i| format!("2026-12-02T10:00:{:02} INFO larp_gpu::host: frame {i} took 33 ms\n", i % 60).into_bytes()).collect();
        put(&dir.join("logs/play.log"), &log, 0);
        let (zip, names) = make(&dir.join("logs"), &[], None, None).unwrap();
        assert_eq!(names, ["play.log"]);
        let bytes = std::fs::read(&zip).unwrap();
        assert!(bytes.len() * 10 < log.len(), "{} of {}", bytes.len(), log.len());
        let back = zip::read(&bytes).unwrap();
        assert_eq!(back, vec![("play.log".to_owned(), log)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_newest_play_and_crash_logs_and_the_settings_are_picked_and_nothing_else() {
        let dir = folder("newest");
        let logs = dir.join("logs");
        let title = dir.join("data").join("0123ABCD");
        put(&logs.join("play-20261202-100000.log"), b"old", 100);
        put(&logs.join("play.log"), b"new", 10);
        put(&logs.join("other-newest.log"), b"not a play log", 0);
        put(&title.join("crashes.log"), b"crashes", 50);
        put(&title.join("temp/larp-a.crash.log"), b"older crash", 60);
        put(&title.join("temp/larp-b.crash.log"), b"newer crash", 20);
        put(&title.join("temp/scratch.bin"), b"title's file", 0);
        put(&title.join("saves/slot"), b"a save", 0);
        put(&dir.join("larp-settings.txt"), b"QUALITY = high\r\n", 0);
        std::fs::create_dir_all(dir.join("data/not-a-title")).unwrap();
        let titles = titles_in(&dir.join("data"));
        assert_eq!(titles, std::slice::from_ref(&title));
        let settings = dir.join("larp-settings.txt");
        let names: Vec<String> = pick(&logs, &titles, Some(&settings), None).into_iter().map(|(n, _)| n).collect();
        assert_eq!(
            names,
            [
                "play.log",
                "larp-settings.txt",
                "0123ABCD/crashes.log",
                "0123ABCD/temp/larp-b.crash.log"
            ]
        );
        // This run's own log wins over a newer one in the folder.
        let current = logs.join("play-20261202-100000.log");
        assert_eq!(pick(&logs, &titles, None, Some(&current))[0].0, "play-20261202-100000.log");
        // A named file that is not a log is never taken, and the zip holds logs alone.
        let not_a_log = title.join("saves/slot");
        assert_eq!(pick(&logs, &titles, None, Some(&not_a_log))[0].0, "play.log");
        let (zip, _) = make(&logs, &titles, None, Some(&not_a_log)).unwrap();
        let back = zip::read(&std::fs::read(zip).unwrap()).unwrap();
        assert_eq!(back.len(), 3);
        assert!(back.iter().all(|(n, _)| n.ends_with(".log") || n == "README.txt"), "{back:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_log_over_the_cap_comes_as_its_tail_and_no_logs_is_an_error() {
        let dir = folder("cap");
        assert_eq!(make(&dir.join("logs"), &[], None, None).unwrap_err().kind(), io::ErrorKind::NotFound);
        let log: Vec<u8> = (0..400).flat_map(|i| format!("line {i:04}\n").into_bytes()).collect();
        let big = dir.join("logs/play-big.log");
        put(&big, &log, 0);
        let files = pick(&dir.join("logs"), &[], None, None);
        let (zip, names) = write(&files, &dir.join("reports"), "t.zip", (0, 0), None, 1000, 100).unwrap();
        assert_eq!(names, ["play-big.log"]);
        let back = zip::read(&std::fs::read(zip).unwrap()).unwrap();
        assert_eq!(back.len(), 2);
        let (name, data) = &back[0];
        assert_eq!(name, "play-big.log");
        // The end of the log, from a whole line, at most the tail.
        assert!(log.ends_with(data) && data.len() <= 100 && data.starts_with(b"line "), "{}", String::from_utf8_lossy(data));
        assert!(data.ends_with(b"line 0399\n"));
        assert_eq!(back[1].0, "README.txt");
        assert!(String::from_utf8_lossy(&back[1].1).starts_with("play-big.log: "));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_in_game_cap_is_lower_than_the_commands() {
        const { assert!(MOST_IN_GAME < MOST && MOST_IN_GAME >= TAIL) };
        let dir = folder("ingame");
        let log: Vec<u8> = (0..400).flat_map(|i| format!("line {i:04}\n").into_bytes()).collect();
        put(&dir.join("logs/play.log"), &log, 0);
        let (zip, _) = make_capped(&dir.join("logs"), &[], None, None, 1000, 100).unwrap();
        let back = zip::read(&std::fs::read(zip).unwrap()).unwrap();
        assert!(back[0].1.len() <= 100 && back[1].0 == "README.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_user_folder_and_name_are_hidden_in_the_copies_only() {
        let profile = r"C:\Users\Sam";
        let hidden = |text: &str| hide_profile(text.as_bytes(), profile).map(|v| String::from_utf8(v).unwrap());
        assert_eq!(hidden(r"log C:\Users\Sam\AppData\Local\larp\logs x").as_deref(), Some(r"log %USERPROFILE%\AppData\Local\larp\logs x"));
        assert_eq!(hidden("at c:/users/SAM/game and C:\\\\Users\\\\Sam\\\\x").as_deref(), Some("at %USERPROFILE%/game and %USERPROFILE%\\\\x"));
        assert_eq!(hidden(r"\\?\D:\Users\Sam\x /mnt/c/Users/Sam").as_deref(), Some(r"\\?\D:\Users\%USERNAME%\x /mnt/c/Users/%USERNAME%"));
        // Another user whose name starts the same, and text with no folder in it, are left.
        assert_eq!(hidden(r"C:\Users\Sammy\x Sam said"), None);
        assert_eq!(hide_profile(b"anything", "C:"), None);

        // Every log in the zip, play and crash logs alike; the files on disk stay as they were.
        let dir = folder("profile");
        let logs = dir.join("logs");
        let title = dir.join("data").join("0123ABCD");
        let text = format!("start {profile}\\larp\\larp.exe\n");
        let files_on_disk = [logs.join("play.log"), title.join("crashes.log"), title.join("temp/larp-1.crash.log")];
        for log in &files_on_disk {
            put(log, text.as_bytes(), 0);
        }
        let files = pick(&logs, std::slice::from_ref(&title), None, None);
        assert_eq!(files.len(), 3);
        let (zip, _) = write(&files, &dir.join("reports"), "t.zip", (0, 0), Some(profile), MOST, TAIL).unwrap();
        let back = zip::read(&std::fs::read(zip).unwrap()).unwrap();
        assert_eq!(back.len(), 4);
        for (name, data) in &back[..3] {
            assert_eq!(data, b"start %USERPROFILE%\\larp\\larp.exe\n", "{name}");
        }
        assert_eq!(back[3].0, "README.txt");
        assert!(String::from_utf8_lossy(&back[3].1).contains("%USERPROFILE%"));
        for log in &files_on_disk {
            assert_eq!(std::fs::read_to_string(log).unwrap(), text);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_zips_name_has_no_word_an_issue_tracker_takes_for_a_tool() {
        let toolish = ["fix", "patch", "diag", "check", "tool", "helper", "unlock", "crack", "loader", "setup", "install", "launcher", "repair", "cleaner"];
        let name = zip_name((2026, 12, 2, 23, 59, 58));
        assert_eq!(name, "larp-logs-20261202-235958.zip");
        for word in toolish {
            assert!(!name.to_ascii_lowercase().contains(word), "{name} has {word}");
        }
    }
}
