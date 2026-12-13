//! prepare shaders: runs `larp-200-fix.exe precompile --progress [--if-needed] [--used-only] <game files>`
//! with the game closed, so the game finds its shaders and pipelines in the cache and does not stall.
//! The protocol (command line, progress lines, exit codes, cancel, log) follows the rig's notes on
//! DILIH 1.4.1's launcher (Prepare.cs, Shell.cs); this code is written anew for causeway.
//!
//! The environment must be exactly the game's LARP_* set, or the cache the precompile fills is one
//! the game never reads. The daily script has no precompile mode, so causeway writes
//! bin\_launcher-precompile.ps1: the run copy (the daily script plus the choices, as play writes
//! it; the script itself clears every inherited LARP_* first) cut before the line where the daily
//! script starts the game, and a tail that starts the precompile instead. When that line is not
//! found, nothing runs and the error says what the rig needs (a -Precompile switch).

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::Serialize;

use crate::model;
use crate::rig::{self, Paths};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The daily script's first line after the switches, where it starts making the log folder and
/// the game: the precompile copy ends just before it.
pub const MARKER: &str = "$logs = Join-Path $here 'logs'";

/// The game's own files whose shaders are translated, in the game folder; only those there are passed.
const GAME_FILES: &[&str] = &["shaders.rpf", "game_scarlett_master.exe", "XboxBvhBuilder.dll", "amd_fidelityfx_upscaler_xbox.dll"];

static ACTIVE: AtomicBool = AtomicBool::new(false);
static CANCELLED: AtomicBool = AtomicBool::new(false);
static PID: Mutex<Option<u32>> = Mutex::new(None);

/// A precompile runs now (its larp-200-fix.exe also counts as "the game" for game_running).
pub fn active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

fn quote_ps(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The arguments after `precompile`, in order.
pub fn args(progress: bool, if_needed: bool, used_only: bool, files: &[PathBuf]) -> Vec<String> {
    let mut a = Vec::new();
    if progress {
        a.push("--progress".to_owned());
    }
    if if_needed {
        a.push("--if-needed".to_owned());
    }
    if used_only {
        a.push("--used-only".to_owned());
    }
    // Start-Process joins the list with spaces: paths are quoted for the exe's own parser
    a.extend(files.iter().map(|f| format!("\"{}\"", f.display())));
    a
}

/// The run copy's lines cut before MARKER, with the precompile tail; None when MARKER is missing.
pub fn script_lines(run_lines: &[String], args: &[String]) -> Option<Vec<String>> {
    let cut = run_lines.iter().position(|l| l.trim_start().starts_with(MARKER))?;
    let mut out = run_lines[..cut].to_vec();
    let list = std::iter::once("'precompile'".to_owned()).chain(args.iter().map(|a| quote_ps(a))).collect::<Vec<_>>().join(", ");
    out.extend([
        "# causeway: prepare shaders. the switches above are the game's; the game is not started.".to_owned(),
        "if ($env:LARP_CACHE_DIR) { New-Item -ItemType Directory -Force $env:LARP_CACHE_DIR | Out-Null }".to_owned(),
        format!("$p = Start-Process -FilePath (Join-Path $bin 'larp-200-fix.exe') -ArgumentList @({list}) -WorkingDirectory $bin -NoNewWindow -Wait -PassThru"),
        "exit $p.ExitCode".to_owned(),
    ]);
    Some(out)
}

fn script_path(paths: &Paths) -> PathBuf {
    paths.bin.join("_launcher-precompile.ps1")
}

/// play\logs\precompile.log, written anew at each run
pub fn log_path(paths: &Paths) -> PathBuf {
    paths.logs.join("precompile.log")
}

/// C:\Users\<name>\ becomes C:\Users\<user>\ in a line for the log
pub fn scrub(line: &str) -> String {
    static RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)([a-z]:[\\/]+users[\\/]+)[^\\/\s"'<>|:*?]+"#).unwrap());
    RX.replace_all(line, "${1}<user>").into_owned()
}

#[derive(Debug, Serialize)]
pub struct Done {
    pub code: Option<i32>,
    pub cancelled: bool,
    /// the last "precompile: ..." line
    pub summary: String,
    pub log: String,
}

/// Writes the precompile copy and runs it hidden. Each line of its output goes to `line`.
/// Blocks until it ends or is cancelled. `mode` ("safe", "tested") gives it that start's switches.
pub fn run(paths: &Paths, if_needed: bool, used_only: bool, mode: Option<String>, line: impl Fn(&str) + Send + Sync + 'static) -> Result<Done> {
    if rig::game_running() {
        bail!("Close the game first");
    }
    if ACTIVE.swap(true, Ordering::SeqCst) {
        bail!("The shaders are already being prepared");
    }
    CANCELLED.store(false, Ordering::SeqCst);
    let line: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(line);
    let mut result = run_once(paths, true, if_needed, used_only, mode.as_deref(), line.clone());
    // a larp from before --progress: the same run without it (the bar then comes on stderr)
    let retry = matches!(&result, Ok((done, old)) if *old && done.code != Some(0) && !done.cancelled);
    if retry {
        result = run_once(paths, false, if_needed, used_only, mode.as_deref(), line);
    }
    *PID.lock().unwrap() = None;
    ACTIVE.store(false, Ordering::SeqCst);
    result.map(|(d, _)| d)
}

/// One run; the bool is true when larp did not know --progress.
fn run_once(paths: &Paths, progress: bool, if_needed: bool, used_only: bool, mode: Option<&str>, line: Arc<dyn Fn(&str) + Send + Sync>) -> Result<(Done, bool)> {
    let daily = paths.read_daily()?;
    let mut state = paths.load_state(&daily);
    rig::start_tweaks(mode, &daily, &mut state);
    let (lines, _) = model::rewrite(&daily, &state);
    let game = crate::gamefiles::game_dir(paths);
    let files: Vec<PathBuf> = game.iter().flat_map(|g| GAME_FILES.iter().map(move |f| g.join(f))).filter(|p| p.is_file()).collect();
    let Some(lines) = script_lines(&lines, &args(progress, if_needed, used_only, &files)) else {
        bail!("The daily script changed where it starts the game, so prepare shaders can not find its switches. The rig needs a -Precompile switch in launch-200-fix.ps1")
    };
    let script = script_path(paths);
    let head = "# generated by causeway from launch-200-fix.ps1 to prepare shaders. edit that one, not this.";
    std::fs::write(&script, model::encode_run(head, &lines)).with_context(|| format!("Writing {}", script.display()))?;
    let log_file = log_path(paths);
    let _ = std::fs::create_dir_all(&paths.logs);
    let log = Arc::new(Mutex::new(std::fs::File::create(&log_file).ok()));
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .current_dir(&paths.bin)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .context("Starting PowerShell")?;
    *PID.lock().unwrap() = Some(child.id());
    let summary = Arc::new(Mutex::new(String::new()));
    let old = Arc::new(AtomicBool::new(false));
    let streams: [Option<Box<dyn Read + Send>>; 2] =
        [child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)];
    let mut readers = Vec::new();
    for stream in streams.into_iter().flatten() {
        let (line, summary, log, old) = (line.clone(), summary.clone(), log.clone(), old.clone());
        readers.push(std::thread::spawn(move || {
            pump(stream, |text| {
                if text.starts_with("precompile:") {
                    *summary.lock().unwrap() = text.to_owned();
                }
                if text.contains("--progress") && (text.contains("unexpected") || text.contains("unrecognized")) {
                    old.store(true, Ordering::SeqCst);
                }
                // progress lines are many: they go to the page, not the log
                if !text.starts_with("progress ") {
                    if let Some(f) = log.lock().unwrap().as_mut() {
                        let _ = writeln!(f, "{}", scrub(text));
                    }
                }
                (*line)(text);
            })
        }));
    }
    let status = child.wait().context("Waiting for the precompile")?;
    for r in readers {
        let _ = r.join();
    }
    let summary = summary.lock().unwrap().clone();
    let code = status.code();
    if let Some(f) = log.lock().unwrap().as_mut() {
        let _ = writeln!(f, "exit {}", code.map_or("none".to_owned(), |c| c.to_string()));
    }
    let done = Done { code, cancelled: CANCELLED.load(Ordering::SeqCst), summary, log: log_file.display().to_string() };
    Ok((done, old.load(Ordering::SeqCst)))
}

/// Reads `stream` and hands on each piece between \r or \n, trimmed, when not empty.
fn pump(mut stream: Box<dyn Read + Send>, mut out: impl FnMut(&str)) {
    let mut buf = [0u8; 4096];
    let mut pending: Vec<u8> = Vec::new();
    loop {
        let n = match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        for &b in &buf[..n] {
            if b == b'\r' || b == b'\n' {
                emit(&mut pending, &mut out);
            } else if pending.len() < 4096 {
                pending.push(b);
            }
        }
    }
    emit(&mut pending, &mut out);
}

fn emit(pending: &mut Vec<u8>, out: &mut impl FnMut(&str)) {
    let text = String::from_utf8_lossy(pending).into_owned();
    let text = model::strip_ansi(text.trim()).into_owned();
    pending.clear();
    if !text.is_empty() {
        out(&text);
    }
}

/// Stops a running precompile and its larp-200-fix.exe (the whole process tree). Safe: every cache
/// entry is written whole or not at all, and the next run goes on where this one stopped.
pub fn cancel() -> Result<()> {
    let Some(pid) = *PID.lock().unwrap() else { return Ok(()) };
    CANCELLED.store(true, Ordering::SeqCst);
    Command::new("taskkill.exe")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .context("Stopping the precompile")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_ends_before_the_game_starts() {
        let run: Vec<String> = ["param([switch]$Intro, [switch]$SeriesS)", "$env:LARP_X = \"1\"", "", "$logs = Join-Path $here 'logs'", "Start-Process game"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let a = args(true, true, false, &[PathBuf::from(r"D:\game's\shaders.rpf")]);
        let out = script_lines(&run, &a).unwrap();
        assert_eq!(out[1], "$env:LARP_X = \"1\"");
        assert!(!out.iter().any(|l| l.contains("Start-Process game")));
        assert!(out.iter().any(|l| l.contains(r#"@('precompile', '--progress', '--if-needed', '"D:\game''s\shaders.rpf"')"#)), "{out:?}");
        assert!(script_lines(&run[..3], &a).is_none());
    }

    #[test]
    fn output_splits_on_carriage_returns() {
        let data = b"precompile: translation key k\npipelines [#..] 1/3\rpipelines [##.] 2/3\r\n".to_vec();
        let mut got = Vec::new();
        pump(Box::new(std::io::Cursor::new(data)), |t| got.push(t.to_owned()));
        assert_eq!(got, ["precompile: translation key k", "pipelines [#..] 1/3", "pipelines [##.] 2/3"]);
    }

    #[test]
    fn the_log_has_no_user_name() {
        assert_eq!(scrub(r"blobs into C:\Users\alex\AppData\x"), r"blobs into C:\Users\<user>\AppData\x");
        assert_eq!(scrub("no path"), "no path");
    }
}
