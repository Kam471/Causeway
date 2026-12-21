//! prepare shaders: runs `larp-200-fix.exe precompile --progress [--if-needed] [--used-only | --translate-only] <game files>`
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
use std::time::{Duration, Instant};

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
/// When cancel() last ran: a cancel up to EARLY_CANCEL before run() starts still counts (the
/// page's run and cancel calls may arrive in either order). Set and read with CANCELLED under its lock.
static CANCEL_AT: Mutex<Option<Instant>> = Mutex::new(None);
const EARLY_CANCEL: Duration = Duration::from_secs(3);

/// The daily script's environment variables of co-op. The prepare copy clears them, so nothing in
/// it (or the precompile) can start or join a co-op game.
const COOP_VARS: &[&str] = &["LARP_COOP", "LARP_COOP_MODE", "LARP_COOP_INVITE", "LARP_COOP_SERVER_LOG", "LARP_COOP_STATUS_FILE", "LARP_COOP_READY"];

/// A precompile runs now (its larp-200-fix.exe also counts as "the game" for game_running).
pub fn active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

fn quote_ps(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The arguments after `precompile`, in order.
pub fn args(progress: bool, if_needed: bool, used_only: bool, translate_only: bool, files: &[PathBuf]) -> Vec<String> {
    let mut a = Vec::new();
    if progress {
        a.push("--progress".to_owned());
    }
    if if_needed {
        a.push("--if-needed".to_owned());
    }
    if translate_only {
        // translate-only makes no pipelines, so --used-only has nothing to restrict: ignore it
        a.push("--translate-only".to_owned());
    } else if used_only {
        a.push("--used-only".to_owned());
    }
    // Start-Process joins the list with spaces: paths are quoted for the exe's own parser
    a.extend(files.iter().map(|f| format!("\"{}\"", f.display())));
    a
}

/// The run copy's lines cut before MARKER, with the precompile tail; None when MARKER is missing.
/// `exe` is the game exe's file name in bin (larp.exe or larp-200-fix.exe, from rig::LAYOUTS).
pub fn script_lines(run_lines: &[String], args: &[String], exe: &str) -> Option<Vec<String>> {
    let cut = run_lines.iter().position(|l| l.trim_start().starts_with(MARKER))?;
    // the co-op server (bin\multiplayer.ps1) is never started by prepare, wherever the script puts it
    let mut out: Vec<String> = without_coop_step(&run_lines[..cut]);
    let clear = COOP_VARS.iter().map(|v| format!("Env:{v}")).collect::<Vec<_>>().join(", ");
    let list = std::iter::once("'precompile'".to_owned()).chain(args.iter().map(|a| quote_ps(a))).collect::<Vec<_>>().join(", ");
    out.extend([
        "# causeway: prepare shaders. the switches above are the game's; the game is not started.".to_owned(),
        format!("Remove-Item {clear} -ErrorAction SilentlyContinue"),
        "if ($env:LARP_CACHE_DIR) { New-Item -ItemType Directory -Force $env:LARP_CACHE_DIR | Out-Null }".to_owned(),
        format!("$p = Start-Process -FilePath (Join-Path $bin {}) -ArgumentList @({list}) -WorkingDirectory $bin -NoNewWindow -Wait -PassThru", quote_ps(exe)),
        "exit $p.ExitCode".to_owned(),
    ]);
    Some(out)
}

/// The lines before MARKER without the co-op step: the whole block between the two markers when
/// the script has them (the block may span lines), else every line that runs multiplayer.ps1.
pub(crate) fn without_coop_step(lines: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_block = false;
    for l in lines {
        let t = l.trim();
        if t == "# causeway: multiplayer-start" {
            in_block = true;
            continue;
        }
        if t == "# causeway: multiplayer-end" {
            in_block = false;
            continue;
        }
        if in_block || starts_coop(l) {
            continue;
        }
        out.push(l.clone());
    }
    out
}

/// A line of the daily script that runs bin\multiplayer.ps1 (the co-op server); comments are not.
fn starts_coop(line: &str) -> bool {
    let t = line.trim_start();
    !t.starts_with('#') && t.to_ascii_lowercase().contains("multiplayer.ps1")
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
pub enum Start {
    Regular(Option<String>),
    Once(crate::profiles::Trial),
}

impl Start {
    pub(crate) fn script(&self, paths: &Paths) -> Result<Vec<String>> {
        let (daily, state) = match self {
            Self::Once(trial) => {
                let (daily, state, _) = trial.resolve(paths)?;
                (daily, state)
            }
            Self::Regular(mode) => {
                let daily = paths.read_daily()?;
                let mut state = paths.load_state(&daily);
                rig::start_tweaks(mode.as_deref(), &daily, &mut state);
                (daily, state)
            }
        };
        let mut lines = crate::f10::prepare_choices(&daily, &state);
        crate::mfg_unlocker::inject_launch_env(&paths.play, &mut lines);
        Ok(lines)
    }
}

/// Block until done or cancelled. Both passes use the same start selection.
pub fn run(paths: &Paths, if_needed: bool, used_only: bool, translate_only: bool, mode: Start, line: impl Fn(&str) + Send + Sync + 'static) -> Result<Done> {
    if rig::game_running() {
        bail!("Close the game first");
    }
    if ACTIVE.swap(true, Ordering::SeqCst) {
        bail!("The shaders are already being prepared");
    }
    {
        // a cancel that came just before this run counts; an older one does not
        let mut at = CANCEL_AT.lock().unwrap();
        let early = at.take().is_some_and(|t| t.elapsed() < EARLY_CANCEL);
        CANCELLED.store(early, Ordering::SeqCst);
    }
    let line: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(line);
    let mut result = run_once(paths, true, if_needed, used_only, translate_only, &mode, line.clone());
    // a larp from before --progress: the same run without it (the bar then comes on stderr)
    let retry = matches!(&result, Ok((done, old)) if *old && done.code != Some(0) && !done.cancelled);
    if retry {
        result = run_once(paths, false, if_needed, used_only, translate_only, &mode, line);
    }
    *PID.lock().unwrap() = None;
    *CANCEL_AT.lock().unwrap() = None;
    ACTIVE.store(false, Ordering::SeqCst);
    result.map(|(d, _)| d)
}

/// One run; the bool is true when larp did not know --progress.
fn run_once(paths: &Paths, progress: bool, if_needed: bool, used_only: bool, translate_only: bool, mode: &Start, line: Arc<dyn Fn(&str) + Send + Sync>) -> Result<(Done, bool)> {
    if CANCELLED.load(Ordering::SeqCst) {
        return Ok((cancelled_before_start(paths), false));
    }
    let lines = mode.script(paths)?;
    let game = crate::gamefiles::game_dir(paths);
    let files: Vec<PathBuf> = game.iter().flat_map(|g| GAME_FILES.iter().map(move |f| g.join(f))).filter(|p| p.is_file()).collect();
    let Some(lines) = script_lines(&lines, &args(progress, if_needed, used_only, translate_only, &files), &paths.exe_name()) else {
        bail!("The daily script changed where it starts the game, so prepare shaders can not find its switches. The rig needs a -Precompile switch in {}", paths.script_name())
    };
    let script = script_path(paths);
    let head = format!("# generated by causeway from {} to prepare shaders. edit that one, not this.", paths.script_name());
    std::fs::write(&script, model::encode_run(&head, &lines)).with_context(|| format!("Writing {}", script.display()))?;
    if CANCELLED.load(Ordering::SeqCst) {
        return Ok((cancelled_before_start(paths), false));
    }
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
    // a cancel between the check above and the PID being known did not find it to stop: stop it here
    if CANCELLED.load(Ordering::SeqCst) {
        let _ = kill_tree(child.id());
    }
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

/// The result of a run cancelled before its powershell started: nothing ran, the log is untouched.
fn cancelled_before_start(paths: &Paths) -> Done {
    Done { code: None, cancelled: true, summary: String::new(), log: log_path(paths).display().to_string() }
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
/// A cancel before the powershell starts is kept: run() checks it before it spawns anything.
pub fn cancel() -> Result<()> {
    {
        let mut at = CANCEL_AT.lock().unwrap();
        *at = Some(Instant::now());
        CANCELLED.store(true, Ordering::SeqCst);
    }
    let pid = *PID.lock().unwrap();
    match pid {
        Some(pid) => kill_tree(pid),
        None => Ok(()),
    }
}

fn kill_tree(pid: u32) -> Result<()> {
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
        let a = args(true, true, false, false, &[PathBuf::from(r"D:\game's\shaders.rpf")]);
        let out = script_lines(&run, &a, "larp-200-fix.exe").unwrap();
        assert!(out.iter().any(|l| l.contains("(Join-Path $bin 'larp-200-fix.exe')")), "{out:?}");
        // the release layout: the same tail with its own exe
        let new = script_lines(&run, &a, "larp.exe").unwrap();
        assert!(new.iter().any(|l| l.contains("(Join-Path $bin 'larp.exe')")), "{new:?}");
        assert_eq!(out[1], "$env:LARP_X = \"1\"");
        assert!(!out.iter().any(|l| l.contains("Start-Process game")));
        assert!(out.iter().any(|l| l.contains(r#"@('precompile', '--progress', '--if-needed', '"D:\game''s\shaders.rpf"')"#)), "{out:?}");
        assert!(script_lines(&run[..3], &a, "larp.exe").is_none());
    }

    #[test]
    fn translate_only_is_passed_and_replaces_used_only() {
        let a = args(true, true, false, true, &[PathBuf::from(r"D:\game\shaders.rpf")]);
        assert_eq!(a, ["--progress", "--if-needed", "--translate-only", "\"D:\\game\\shaders.rpf\""]);
        // translate-only makes no pipelines: a stray usedOnly is ignored
        assert_eq!(args(false, false, true, true, &[]), ["--translate-only"]);
        assert_eq!(args(false, false, true, false, &[]), ["--used-only"]);
    }

    #[test]
    fn prepare_never_starts_coop() {
        let run: Vec<String> = [
            "$env:LARP_COOP = \"host\"",
            "# if (Test-Path (Join-Path $bin 'multiplayer.ps1')) { comment }",
            "if (Test-Path (Join-Path $bin 'multiplayer.ps1')) { $coopServer = & (Join-Path $bin 'Multiplayer.ps1') -Bin $bin -Title $title }",
            "$logs = Join-Path $here 'logs'",
            "if (Test-Path (Join-Path $bin 'multiplayer.ps1')) { $coopServer = & (Join-Path $bin 'multiplayer.ps1') -Bin $bin -Title $title }",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let out = script_lines(&run, &args(true, false, false, false, &[]), "larp-200-fix.exe").unwrap();
        // the switch line stays as the game has it; the server start goes, before and after the cut
        assert_eq!(out[0], "$env:LARP_COOP = \"host\"");
        assert_eq!(out[1], "# if (Test-Path (Join-Path $bin 'multiplayer.ps1')) { comment }");
        assert!(!out.iter().any(|l| l.contains("$coopServer")), "{out:?}");
        // the co-op variables are cleared before larp-200-fix.exe starts
        let clear = out.iter().position(|l| l.starts_with("Remove-Item Env:LARP_COOP, Env:LARP_COOP_MODE,")).expect("no clear line");
        let start = out.iter().position(|l| l.contains("larp-200-fix.exe")).unwrap();
        assert!(clear < start);
        assert!(out[clear].ends_with("-ErrorAction SilentlyContinue"));
    }

    #[test]
    fn prepare_strips_a_multi_line_coop_block() {
        let run: Vec<String> = [
            "$env:LARP_COOP = \"host\"",
            "$coopServer = $null",
            "# causeway: multiplayer-start",
            "if (Test-Path (Join-Path $bin 'multiplayer.ps1')) {",
            "    try { $coopServer = & (Join-Path $bin 'multiplayer.ps1') -Bin $bin -Title $title }",
            "    catch { Write-Warning 'x'; $env:LARP_NATIVE_MODS = '0' }",
            "}",
            "# causeway: multiplayer-end",
            "$logs = Join-Path $here 'logs'",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let out = script_lines(&run, &args(true, false, false, false, &[]), "larp-200-fix.exe").unwrap();
        assert_eq!(out[0], "$env:LARP_COOP = \"host\"");
        assert!(out.iter().any(|l| l == "$coopServer = $null"), "{out:?}");
        assert!(!out.iter().any(|l| l.contains("multiplayer") || l.contains("catch") || l.contains("Write-Warning") || l.contains("multiplayer-end") || l.contains("multiplayer-start")), "{out:?}");
        // the marker line itself is where the copy is cut, so it is not in the output either
        assert!(!out.iter().any(|l| l.contains("$logs")), "{out:?}");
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
