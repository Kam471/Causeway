//! The play folder on disk: the folders, the run copy, the game check, the build name, the
//! optional rollbacks and the log.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::model::{self, Daily, State};

const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, Serialize)]
pub struct Paths {
    pub root: PathBuf,
    pub play: PathBuf,
    pub bin: PathBuf,
    pub src: PathBuf,
    pub run: PathBuf,
    pub options: PathBuf,
    pub state: PathBuf,
    pub exe: PathBuf,
    pub log: PathBuf,
    pub logs: PathBuf,
    /// false: no play folder was found yet (first run); every other path is then relative and unused
    pub configured: bool,
}

/// The root the user typed on the first-run screen: %APPDATA%\Causeway\root.txt.
fn settings_file() -> Option<PathBuf> {
    std::env::var_os("APPDATA").filter(|a| !a.is_empty()).map(|a| PathBuf::from(a).join("Causeway").join("root.txt"))
}

fn saved_root() -> Option<PathBuf> {
    let text = fs::read_to_string(settings_file()?).ok()?;
    let line = text.trim_start_matches('\u{feff}').lines().next()?.trim();
    (!line.is_empty()).then(|| PathBuf::from(line))
}

/// Checks a play folder root the user gave (quotes and a trailing slash are forgiven);
/// returns the cleaned root.
pub fn check_root(input: &str) -> Result<PathBuf> {
    let clean = input.trim().trim_matches('"').trim();
    if clean.is_empty() {
        bail!("type the folder that holds your play folder");
    }
    let root = PathBuf::from(clean.trim_end_matches(['\\', '/']));
    if !model::is_play_root(&root) {
        bail!("{} has no play\\bin\\launch.ps1 (or launch-200-fix.ps1) in it", root.display());
    }
    Ok(root)
}

/// Remembers the root for the next start.
pub fn save_root(root: &Path) -> Result<()> {
    let file = settings_file().context("no %APPDATA% folder to keep the setting in")?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&file, root.to_string_lossy().as_bytes()).with_context(|| format!("writing {}", file.display()))
}

impl Paths {
    /// The root, in this order: the exe's parent's parent (the exe lives in <root>\launcher), the
    /// CAUSEWAY_ROOT variable, the root saved on the first-run screen. None of them: not set up.
    pub fn discover() -> Paths {
        let from_exe = std::env::current_exe().ok().and_then(|e| e.parent().and_then(Path::parent).map(Path::to_owned));
        let from_env = std::env::var_os("CAUSEWAY_ROOT").filter(|s| !s.is_empty()).map(PathBuf::from);
        let found = model::choose_root(from_exe.into_iter().chain(from_env).chain(saved_root()));
        let mut paths = match found {
            Some(root) => Paths::at(root),
            None => Paths { configured: false, ..Paths::at(PathBuf::new()) },
        };
        // for trying things out: another choices file, so the real launcher.json is not touched
        if let Some(state) = std::env::var_os("CAUSEWAY_STATE").filter(|s| !s.is_empty()) {
            paths.state = PathBuf::from(state);
        }
        paths
    }

    pub fn at(root: PathBuf) -> Paths {
        let play = root.join("play");
        let bin = play.join("bin");
        let src = model::find_script(&bin).unwrap_or_else(|| bin.join("launch.ps1"));
        let text = fs::read(&src).map(|b| model::decode(&b)).unwrap_or_default();
        Paths {
            exe: model::pick_exe(&bin, &text, &src),
            src,
            run: bin.join("_launcher-run.ps1"),
            options: play.join("options.ini"),
            state: root.join("launcher").join("launcher.json"),
            configured: true,
            log: play.join("logs").join("play.log"),
            logs: play.join("logs"),
            bin,
            play,
            root,
        }
    }

    /// File name of the daily script ("launch.ps1" or "launch-200-fix.ps1").
    pub fn script_name(&self) -> String {
        self.src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// File name of the layer exe.
    pub fn exe_name(&self) -> String {
        self.exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// The daily script, read fresh every time: another session edits it at any time.
    pub fn read_daily(&self) -> Result<Daily> {
        let bytes = fs::read(&self.src).with_context(|| format!("reading {}", self.src.display()))?;
        Ok(Daily::parse(&model::decode(&bytes)))
    }

    pub fn load_state(&self, daily: &Daily) -> State {
        let mut s = fs::read_to_string(&self.state).map(|t| State::from_json(&t)).unwrap_or_default();
        s.prune(daily);
        s
    }

    pub fn save_state(&self, state: &State) -> Result<()> {
        if let Some(dir) = self.state.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(&self.state, state.to_json()).with_context(|| format!("writing {}", self.state.display()))
    }

    pub fn frame_rate(&self) -> String {
        model::frame_rate(&fs::read_to_string(&self.options).unwrap_or_default())
    }

    pub fn set_frame_rate(&self, fps: u32) -> Result<()> {
        if ![30, 40, 60].contains(&fps) {
            bail!("frame cap is 30, 40 or 60");
        }
        let old = fs::read_to_string(&self.options).unwrap_or_default();
        fs::write(&self.options, model::with_frame_rate(&old, fps))
            .with_context(|| format!("writing {}", self.options.display()))
    }

    /// Writes the run copy from the daily script and the choices; returns the changed lines.
    pub fn write_run(&self, daily: &Daily, state: &State) -> Result<Vec<String>> {
        let (lines, changed) = model::rewrite(daily, state);
        let head = format!(
            "# generated by causeway ({}) at {} from {}. edit that one, not this.",
            self.root.join("launcher").display(),
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            self.script_name()
        );
        fs::write(&self.run, model::encode_run(&head, &lines))
            .with_context(|| format!("writing {}", self.run.display()))?;
        Ok(changed)
    }

    /// The source's mtime and size: the window reloads the switches when it changes.
    pub fn src_stamp(&self) -> String {
        match fs::metadata(&self.src) {
            Ok(m) => format!("{}:{}", nanos(m.modified().ok()), m.len()),
            Err(_) => "missing".to_owned(),
        }
    }
}

fn nanos(t: Option<SystemTime>) -> u128 {
    t.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0)
}

fn cmd_exe() -> PathBuf {
    std::env::var_os("ComSpec")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32\cmd.exe"))
}

/// The game is up: any process named larp* or game_scarlett*.
#[cfg(windows)]
pub fn game_running() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
                if name.starts_with("larp") || name.starts_with("game_scarlett") {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

pub fn launch(paths: &Paths) -> Result<()> {
    if game_running() {
        bail!("the game is already running");
    }
    let daily = paths.read_daily()?;
    let state = paths.load_state(&daily);
    paths.write_run(&daily, &state)?;
    // a copy of the saves before every start; no copy, no start
    backup_saves(paths, "auto").context("backing up the saves before the start")?;
    let mut args = format!("-NoProfile -ExecutionPolicy Bypass -File \"{}\"", paths.run.display());
    if state.intro {
        args.push_str(" -Intro");
    }
    if state.series_s {
        args.push_str(" -SeriesS");
    }
    Command::new(cmd_exe())
        .raw_arg(format!("/c title causeway & powershell {args} & echo. & pause"))
        .current_dir(&paths.play)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .context("starting the launch console")?;
    Ok(())
}

#[derive(Clone, Debug, Serialize)]
pub struct Rollback {
    pub name: String,
    pub path: PathBuf,
    pub tip: String,
}

/// play\Rollback-To-*.cmd, newest first; the tooltip is its first `rem` line.
pub fn rollbacks(paths: &Paths) -> Vec<Rollback> {
    let mut found: Vec<(SystemTime, Rollback)> = Vec::new();
    let Ok(dir) = fs::read_dir(&paths.play) else { return Vec::new() };
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let lower = name.to_lowercase();
        if !(lower.starts_with("rollback-to-") && lower.ends_with(".cmd")) {
            continue;
        }
        let stem = &name[..name.len() - 4];
        let tip = fs::read(e.path())
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default()
            .lines()
            .find(|l| l.get(..4).is_some_and(|h| h.eq_ignore_ascii_case("rem ")))
            .map(|l| l[4..].trim().to_owned())
            .unwrap_or_default();
        let when = e.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        found.push((when, Rollback { name: model::build_label(stem, "Rollback-To-"), path: e.path(), tip }));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, r)| r).collect()
}

pub fn run_rollback(paths: &Paths, path: &Path) -> Result<()> {
    if game_running() {
        bail!("close the game first");
    }
    let known = rollbacks(paths).into_iter().any(|r| r.path == path);
    if !known {
        bail!("not a rollback of this play folder: {}", path.display());
    }
    Command::new(cmd_exe())
        .raw_arg(format!("/c \"{}\"", path.display()))
        .current_dir(&paths.play)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .context("starting the rollback")?;
    Ok(())
}

fn sha256(path: &Path) -> Result<Vec<u8>> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().to_vec())
}

/// Which build the layer exe is: the name in bin\<exe name>.build if its hash is this exe's,
/// else the bin\<exe name>-*.exe with the same SHA-256, else "latest (MM-dd HH:mm)".
pub fn build_name(paths: &Paths) -> String {
    let Ok(meta) = fs::metadata(&paths.exe) else { return "no exe".to_owned() };
    let Ok(hash) = sha256(&paths.exe) else { return "exe not readable".to_owned() };
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    if let Some(name) = fs::read_to_string(paths.exe.with_extension("build"))
        .ok()
        .and_then(|t| model::build_file_name(&t, &hex))
    {
        return name;
    }
    let prefix = format!("{}-", paths.exe.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default());
    let mut names: Vec<(String, PathBuf)> = fs::read_dir(&paths.bin)
        .map(|d| {
            d.flatten()
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
                .filter(|(n, _)| {
                    let l = n.to_lowercase();
                    l.starts_with(&prefix) && l.ends_with(".exe")
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    for (name, path) in names {
        let same_len = fs::metadata(&path).map(|m| m.len() == meta.len()).unwrap_or(false);
        if same_len && sha256(&path).ok().as_deref() == Some(hash.as_slice()) {
            return model::build_label(&name[..name.len() - 4], &prefix);
        }
    }
    match meta.modified() {
        Ok(t) => format!("latest ({})", chrono::DateTime::<chrono::Local>::from(t).format("%m-%d %H:%M")),
        Err(_) => "latest".to_owned(),
    }
}

pub fn exe_stamp(paths: &Paths) -> u128 {
    nanos(fs::metadata(&paths.exe).and_then(|m| m.modified()).ok())
}

pub fn open_folder(path: &Path) -> Result<()> {
    fs::create_dir_all(path).ok();
    let explorer = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("explorer.exe");
    Command::new(explorer).arg(path).creation_flags(CREATE_NO_WINDOW).spawn().context("opening the folder")?;
    Ok(())
}

/* ---- save backups: causeway only ever reads play\data ---- */

pub fn saves_dir(paths: &Paths) -> PathBuf {
    paths.play.join("data")
}

pub fn backups_dir(paths: &Paths) -> PathBuf {
    paths.root.join("backups").join("causeway-saves")
}

fn copy_tree(from: &Path, to: &Path) -> Result<u64> {
    fs::create_dir_all(to).with_context(|| format!("making {}", to.display()))?;
    let mut bytes = 0;
    for entry in fs::read_dir(from).with_context(|| format!("reading {}", from.display()))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let dest = to.join(entry.file_name());
        if kind.is_dir() {
            bytes += copy_tree(&entry.path(), &dest)?;
        } else if kind.is_file() {
            bytes += fs::copy(entry.path(), &dest).with_context(|| format!("copying {}", entry.path().display()))?;
        }
    }
    Ok(bytes)
}

/// Copies play\data to backups\causeway-saves\<tag>-<time>. `tag` is "auto" (before each start) or "manual".
pub fn backup_saves(paths: &Paths, tag: &str) -> Result<String> {
    let from = saves_dir(paths);
    if !from.is_dir() {
        bail!("{} is not there", from.display());
    }
    let root = backups_dir(paths);
    let base = format!("{tag}-{}", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let mut name = base.clone();
    let mut n = 1;
    while root.join(&name).exists() {
        n += 1;
        name = format!("{base}-{n}");
    }
    // copied under a .partial name first: a half copy must never look like a good backup
    let partial = root.join(format!("{name}.partial"));
    copy_tree(&from, &partial)?;
    fs::rename(&partial, root.join(&name)).context("naming the finished backup")?;
    Ok(name)
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct SavesInfo {
    pub path: String,
    pub count: usize,
    pub bytes: u64,
    pub newest: Option<String>,
    /// the newest copies first, at most 12
    pub list: Vec<String>,
    /// what each copy in `list` holds, same order
    pub slots: Vec<Vec<SaveSlot>>,
    /// what play\data holds now
    pub current: Vec<SaveSlot>,
}

/// One story save, read from the small header file "1" of its slot: only read, never written.
/// The format (xbox save header version 6: progress word at 26, UTF-16 title at 36) is the one the
/// Ignition launcher reads (zro-zro-zro-zro/Ignition, MIT; save format notes by ZeroNuxi).
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct SaveSlot {
    pub slot: String,
    pub mission: String,
    pub percent: u32,
    pub autosave: bool,
}

pub fn parse_save_header(buf: &[u8]) -> Option<(String, u32)> {
    if buf.len() < 40 || buf[..4] != [6, 0, 0, 0] {
        return None;
    }
    let word = u16::from_le_bytes([buf[26], buf[27]]) as f64;
    let pct = ((word / 65535.0 * 100.0).round() as u32).min(100);
    let units: Vec<u16> = buf[36..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    let title = String::from_utf16_lossy(&units).trim().to_owned();
    (!title.is_empty()).then_some((title, pct))
}

/// Mission pictures for save previews: the names and pictures are from the Ignition launcher
/// (zro-zro-zro-zro/Ignition, MIT; pictures by ZeroNuxi). Fetched from its github once (allowed on 2026-12-10), then kept in launcher\thumbs so they show offline.
const THUMB_RULES: &[(&str, &str)] = &[
    ("clean up after donnie", "clean-up-donnie.jpg"),
    ("the end of the road", "end-of-the-road.jpg"),
    ("unwanted attention", "unwanted-attention.jpg"),
    ("discharge time", "discharge-time.jpg"),
    ("home sweet home", "home-sweet-home.jpg"),
    ("just a scratch", "just-a-scratch.jpg"),
    ("island dreams", "island-dreams.jpg"),
    ("recalibration", "recalibration.jpg"),
    ("down to earth", "down-to-earth.jpg"),
    ("company cars", "company-cars.jpg"),
    ("operation savage glory", "operation-savage-glory.jpg"),
    ("protective custody", "protective-custody.jpg"),
    ("unfinished business", "unfinished-business.jpg"),
    ("taking liberties", "taking-liberties.jpg"),
    ("bird in the hand", "bird-in-the-hand.jpg"),
    ("pay abe's fee", "pay-abes-fee.jpg"),
    ("pay abes fee", "pay-abes-fee.jpg"),
    ("honest abe", "honest-abe.jpg"),
    ("doggie bag", "doggie-bag.jpg"),
    ("vc baby", "vc-baby.jpg"),
    ("modded starter", "modded-starter.jpg"),
    ("chapter 3", "chapter3-start.jpg"),
    ("chapter 2", "chapter2-progress.jpg"),
    ("chapter 1", "pipework.jpg"),
];

pub fn thumb_file(mission: &str) -> Option<&'static str> {
    let low = mission.to_lowercase();
    THUMB_RULES.iter().find(|(m, _)| low.contains(m)).map(|(_, f)| *f)
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// The mission picture as a data url, from the cache or fetched once; None when there is none or offline.
pub fn save_thumb(paths: &Paths, mission: &str) -> Option<String> {
    let file = thumb_file(mission)?;
    let dir = paths.root.join("launcher").join("thumbs");
    let path = dir.join(file);
    if !path.is_file() {
        fs::create_dir_all(&dir).ok()?;
        let tmp = dir.join(format!("{file}.new"));
        let url = format!("https://raw.githubusercontent.com/zro-zro-zro-zro/Ignition/main/art/thumbs/{file}");
        let ok = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!("Invoke-WebRequest -UseBasicParsing -TimeoutSec 8 -Uri '{url}' -OutFile '{}'", tmp.display()),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        let bytes = fs::read(&tmp).unwrap_or_default();
        // only a real jpeg is kept
        if !ok || bytes.len() < 1000 || !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            return None;
        }
        fs::rename(&tmp, &path).ok()?;
    }
    let bytes = fs::read(&path).ok()?;
    Some(format!("data:image/jpeg;base64,{}", base64(&bytes)))
}

/// Story slots (SARC*) under a data folder (play\data or a backup of it), newest version of each.
pub fn save_slots(data: &Path) -> Vec<SaveSlot> {
    let mut out = Vec::new();
    let saves = data.join("7952987A").join("saves");
    for user in fs::read_dir(&saves).into_iter().flatten().flatten() {
        for title in fs::read_dir(user.path()).into_iter().flatten().flatten() {
            for slot in fs::read_dir(title.path()).into_iter().flatten().flatten() {
                let name = slot.file_name().to_string_lossy().into_owned();
                if !name.to_ascii_uppercase().starts_with("SARC") {
                    continue;
                }
                // the newest vN folder holds the slot as it is now
                let newest = fs::read_dir(slot.path())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(|v| Some((v.metadata().ok()?.modified().ok()?, v.path())))
                    .max();
                let Some((_, dir)) = newest else { continue };
                let mut head = [0u8; 512];
                let got = fs::File::open(dir.join("1")).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
                if let Some((mission, percent)) = parse_save_header(&head[..got]) {
                    let autosave = mission.to_ascii_lowercase().contains("autosave");
                    let mission = mission.replace("(Autosave)", "").trim().to_owned();
                    let slot = name.split('~').next().unwrap_or(&name).to_owned();
                    out.push(SaveSlot { slot, mission, percent, autosave });
                }
            }
        }
    }
    out.sort_by(|a, b| a.slot.cmp(&b.slot));
    out
}

pub fn saves_info(paths: &Paths) -> SavesInfo {
    let root = backups_dir(paths);
    let mut names: Vec<(SystemTime, String)> = fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.file_name().into_string().ok()?)))
        .filter(|(_, n)| !n.ends_with(".partial"))
        .collect();
    names.sort();
    let bytes = names.iter().map(|(_, n)| tree_bytes(&root.join(n))).sum();
    let list: Vec<String> = names.iter().rev().take(12).map(|(_, n)| n.clone()).collect();
    let slots = list.iter().map(|n| save_slots(&root.join(n))).collect();
    let current = save_slots(&saves_dir(paths));
    SavesInfo { path: root.display().to_string(), count: names.len(), bytes, newest: names.pop().map(|(_, n)| n), list, slots, current }
}

/// Puts a backup back. Nothing is deleted: the saves there now are first moved into the backups as
/// before-restore-<time>, then the backup is copied in. Refused while the game runs.
pub fn restore_saves(paths: &Paths, name: &str) -> Result<String> {
    if game_running() {
        bail!("close the game first");
    }
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') || name.ends_with(".partial") {
        bail!("that is not a backup name");
    }
    let root = backups_dir(paths);
    let from = root.join(name);
    if !from.is_dir() {
        bail!("{name} is not in the backups");
    }
    let data = saves_dir(paths);
    let keep = format!("before-restore-{}", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    if data.exists() {
        fs::rename(&data, root.join(&keep)).context("moving the current saves into the backups")?;
    }
    let partial = paths.play.join("data.restoring");
    let copied = copy_tree(&from, &partial).and_then(|_| fs::rename(&partial, &data).context("naming the restored saves"));
    if let Err(e) = copied {
        // put the saves that were there back where they were
        if !data.exists() {
            let _ = fs::rename(root.join(&keep), &data);
        }
        return Err(e);
    }
    Ok(keep)
}

fn tree_bytes(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => tree_bytes(&e.path()),
            _ => e.metadata().map(|m| m.len()).unwrap_or(0),
        })
        .sum()
}

/// Asks the game to close, the same as its window's close button: it suspends and saves cleanly.
pub fn close_game() -> Result<()> {
    if !game_running() {
        bail!("the game is not running");
    }
    let status = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-Process | Where-Object { $_.ProcessName -like 'larp*' -and $_.MainWindowHandle -ne 0 } | ForEach-Object { [void]$_.CloseMainWindow() }",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .context("asking the game to close")?;
    if !status.success() {
        bail!("powershell could not ask the game to close");
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize)]
pub struct LogChunk {
    /// The log was started anew (or this is the first read): drop what is shown.
    pub reset: bool,
    pub offset: u64,
    pub stamp: String,
    pub exists: bool,
    pub lines: Vec<String>,
}

const FIRST_READ: u64 = 512 * 1024;
const MAX_READ: u64 = 4 * 1024 * 1024;

/// New whole lines of play\logs\play.log since `offset`. The file is opened for shared read and
/// is rewritten at each launch: a different creation time or a shorter file starts over.
pub fn read_log(paths: &Paths, offset: Option<u64>, stamp: Option<String>) -> LogChunk {
    let empty = |exists| LogChunk { reset: offset.is_some(), offset: 0, stamp: String::new(), exists, lines: Vec::new() };
    // While the game runs the layer's own lines go to play.log.err (the daily script joins it to
    // play.log when the game ends), so that is the live file whenever it is there.
    let err = err_log(paths);
    let live = if fs::metadata(&err).map(|m| m.len() > 0).unwrap_or(false) { err } else { paths.log.clone() };
    let Ok(mut f) = fs::File::open(&live) else { return empty(false) };
    let Ok(meta) = f.metadata() else { return empty(true) };
    let len = meta.len();
    let which = if live == paths.log { "log" } else { "err" };
    let now_stamp = format!("{which}:{}", nanos(meta.created().ok()));
    let mut reset = offset.is_none() || stamp.as_deref() != Some(now_stamp.as_str());
    let mut start = offset.unwrap_or(0);
    if !reset && start > len {
        reset = true;
    }
    let mut skip_partial = false;
    if reset {
        start = len.saturating_sub(FIRST_READ);
        skip_partial = start > 0;
    } else if len - start > MAX_READ {
        start = len - MAX_READ;
        skip_partial = true;
    }
    let mut buf = Vec::with_capacity((len - start) as usize);
    if f.seek(SeekFrom::Start(start)).is_err() || (&mut f).take(len - start).read_to_end(&mut buf).is_err() {
        return LogChunk { reset, offset: start, stamp: now_stamp, exists: true, lines: Vec::new() };
    }
    let mut begin = 0;
    if skip_partial {
        begin = buf.iter().position(|&b| b == b'\n').map(|p| p + 1).unwrap_or(buf.len());
    }
    // keep a partial last line for the next read
    let end = buf.iter().rposition(|&b| b == b'\n').map(|p| p + 1).unwrap_or(begin).max(begin);
    let text = String::from_utf8_lossy(&buf[begin..end]);
    let lines = text
        .lines()
        .map(|l| model::strip_ansi(l.trim_end_matches('\r')).into_owned())
        .filter(|l| !l.trim().is_empty())
        .collect();
    LogChunk { reset, offset: start + end as u64, stamp: now_stamp, exists: true, lines }
}

fn err_log(paths: &Paths) -> PathBuf {
    let mut name = paths.log.clone().into_os_string();
    name.push(".err");
    PathBuf::from(name)
}

/// One run's log in play\logs: play.log (the latest run) or play-YYYYMMDD-HHMMSS.log (the daily
/// script keeps each older run under the time it ended).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub name: String,
    /// "latest" or "12-09 18:11"
    pub label: String,
    pub latest: bool,
    pub bytes: u64,
    pub summary: model::RunSummary,
}

/// (len, mtime) -> summary, per file name: a log is read again only when it changed.
pub type RunCache = std::collections::HashMap<String, (u64, u128, model::RunSummary)>;

static RUN_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^play-(\d{4})(\d\d)(\d\d)-(\d\d)(\d\d)(\d\d)\.log$").unwrap());

const MAX_RUNS: usize = 40;
const SUMMARY_READ: u64 = 48 * 1024 * 1024;
const RUN_READ: u64 = 16 * 1024 * 1024;

fn read_tail(path: &Path, max: u64) -> Vec<u8> {
    let Ok(mut f) = fs::File::open(path) else { return Vec::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(max);
    let mut buf = Vec::new();
    if f.seek(SeekFrom::Start(start)).is_ok() {
        let _ = f.read_to_end(&mut buf);
    }
    if start > 0 {
        // drop the cut first line
        let cut = buf.iter().position(|&b| b == b'\n').map(|p| p + 1).unwrap_or(buf.len());
        buf.drain(..cut);
    }
    buf
}

/// The files of a run, in reading order: the latest run's lines are split over play.log and
/// play.log.err until the daily script joins them.
fn run_files(paths: &Paths, name: &str) -> Option<Vec<PathBuf>> {
    if name.eq_ignore_ascii_case("play.log") {
        let mut files = vec![paths.log.clone()];
        let err = err_log(paths);
        if err.is_file() {
            files.push(err);
        }
        Some(files)
    } else if RUN_RX.is_match(name) {
        Some(vec![paths.logs.join(name)])
    } else {
        None
    }
}

fn stamp_of(files: &[PathBuf]) -> (u64, u128) {
    let mut len = 0;
    let mut newest = 0;
    for f in files {
        if let Ok(m) = fs::metadata(f) {
            len += m.len();
            newest = newest.max(nanos(m.modified().ok()));
        }
    }
    (len, newest)
}

/// The runs in play\logs, newest first, each with what its log says about it.
pub fn runs(paths: &Paths, cache: &mut RunCache) -> Vec<Run> {
    let mut names: Vec<String> = fs::read_dir(&paths.logs)
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| RUN_RX.is_match(n)).collect())
        .unwrap_or_default();
    names.sort();
    names.reverse();
    names.truncate(MAX_RUNS);
    if paths.log.is_file() {
        names.insert(0, "play.log".to_owned());
    }
    cache.retain(|k, _| names.contains(k));
    names
        .into_iter()
        .filter_map(|name| {
            let files = run_files(paths, &name)?;
            let (bytes, mtime) = stamp_of(&files);
            let summary = match cache.get(&name) {
                Some((l, m, s)) if *l == bytes && *m == mtime => s.clone(),
                _ => {
                    let mut text = String::new();
                    for f in &files {
                        text.push_str(&String::from_utf8_lossy(&read_tail(f, SUMMARY_READ)));
                        text.push('\n');
                    }
                    let s = model::summarize_log(&text);
                    cache.insert(name.clone(), (bytes, mtime, s.clone()));
                    s
                }
            };
            let latest = name == "play.log";
            let label = match RUN_RX.captures(&name) {
                Some(m) => format!("{}-{} {}:{}", &m[2], &m[3], &m[4], &m[5]),
                None => "latest".to_owned(),
            };
            Some(Run { name, label, latest, bytes, summary })
        })
        .collect()
}

/// The lines of one run's log (its last 16 MB), colour codes dropped. Only names `runs` gives.
pub fn read_run(paths: &Paths, name: &str) -> Result<Vec<String>> {
    let Some(files) = run_files(paths, name) else { bail!("not a run log: {name}") };
    let mut lines = Vec::new();
    for f in files {
        let buf = read_tail(&f, RUN_READ);
        lines.extend(
            String::from_utf8_lossy(&buf)
                .lines()
                .map(|l| model::strip_ansi(l.trim_end_matches('\r')).into_owned())
                .filter(|l| !l.trim().is_empty()),
        );
    }
    Ok(lines)
}

/// A shader pack folder under play\shader-packs that the picker offers although the daily script
/// has no line for it: `safe-guess` and the `grp-<group>` test packs. Read only.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ShaderPack {
    pub dir: String,
    /// the script value that selects it
    pub val: String,
    /// shaders it adds to the default set, when shader-packs\GROUPS.md says ("" otherwise)
    pub about: String,
}

/// Scanned at every snapshot, so a folder that appears is offered after a refresh. Files and
/// other folders (forks-src, ...) are skipped.
pub fn shader_packs(paths: &Paths) -> Vec<ShaderPack> {
    let root = paths.play.join("shader-packs");
    let Ok(entries) = fs::read_dir(&root) else { return Vec::new() };
    let counts = fs::read(root.join("GROUPS.md")).map(|b| model::pack_counts(&model::decode(&b))).unwrap_or_default();
    let mut out: Vec<ShaderPack> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|k| k.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|dir| model::is_offered_pack(dir))
        .map(|dir| {
            let group = dir.to_lowercase();
            let about = counts
                .get(group.strip_prefix("grp-").unwrap_or(&group))
                .map(|n| format!("the default set + {n} rewritten shaders"))
                .unwrap_or_default();
            ShaderPack { val: model::pack_value(&dir), about, dir }
        })
        .collect();
    // safe-guess first, then the groups by name
    out.sort_by_key(|p| (!p.dir.eq_ignore_ascii_case("safe-guess"), p.dir.to_lowercase()));
    out
}

/// The shader cache folder the launch would use (LARP_CACHE_DIR, with the user's choice), and
/// how much is in it. Read only: causeway never writes or deletes there.
#[derive(Clone, Debug, Default, Serialize)]
pub struct CacheInfo {
    pub path: String,
    pub exists: bool,
    pub files: u64,
    pub bytes: u64,
}

pub fn cache_dir(paths: &Paths) -> Option<PathBuf> {
    let daily = paths.read_daily().ok()?;
    let state = paths.load_state(&daily);
    let eff = state.effective(&daily, "LARP_CACHE_DIR")?;
    if !eff.on {
        return None;
    }
    model::resolve_dir(&eff.val, &paths.play, &paths.bin)
}

pub fn cache_info(paths: &Paths) -> CacheInfo {
    let Some(dir) = cache_dir(paths) else { return CacheInfo::default() };
    let mut info = CacheInfo { path: dir.display().to_string(), exists: dir.is_dir(), files: 0, bytes: 0 };
    let mut todo = vec![dir];
    while let Some(d) = todo.pop() {
        let Ok(entries) = fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                todo.push(e.path());
            } else if kind.is_file() {
                info.files += 1;
                info.bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mission_pictures_match_and_encode() {
        assert_eq!(thumb_file("(Autosave) Chapter 2: Island Dreams"), Some("island-dreams.jpg"));
        assert_eq!(thumb_file("Car Service"), None);
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
    }

    #[test]
    fn save_headers_give_mission_and_progress() {
        let mut b = vec![0u8; 296];
        b[..4].copy_from_slice(&[6, 0, 0, 0]);
        b[26..28].copy_from_slice(&(32767u16).to_le_bytes());
        for (i, u) in "(Autosave) Car Service".encode_utf16().enumerate() {
            b[36 + i * 2..38 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        assert_eq!(parse_save_header(&b), Some(("(Autosave) Car Service".to_owned(), 50)));
        b[0] = 7;
        assert_eq!(parse_save_header(&b), None);
    }

    #[test]
    fn save_backups_copy_the_saves_and_leave_them_alone() {
        // a fresh scratch folder per run, under the temp folder
        let root = std::env::temp_dir().join(format!("causeway-test-saves-{}-{}", std::process::id(), nanos(Some(SystemTime::now()))));
        let paths = Paths::at(root);
        fs::create_dir_all(saves_dir(&paths).join("slot")).unwrap();
        fs::write(saves_dir(&paths).join("slot").join("save.bin"), b"abc").unwrap();
        let manual = backup_saves(&paths, "manual").unwrap();
        assert_eq!(fs::read(backups_dir(&paths).join(&manual).join("slot").join("save.bin")).unwrap(), b"abc");
        let auto = backup_saves(&paths, "auto").unwrap();
        assert!(auto.starts_with("auto-") && auto != manual);
        let info = saves_info(&paths);
        assert_eq!((info.count, info.bytes), (2, 6));
        assert_eq!(fs::read(saves_dir(&paths).join("slot").join("save.bin")).unwrap(), b"abc");
        // restore: the saves there now are kept as before-restore-*, the backup comes back
        fs::write(saves_dir(&paths).join("slot").join("save.bin"), b"new").unwrap();
        let kept = restore_saves(&paths, &manual).unwrap();
        assert_eq!(fs::read(saves_dir(&paths).join("slot").join("save.bin")).unwrap(), b"abc");
        assert_eq!(fs::read(backups_dir(&paths).join(&kept).join("slot").join("save.bin")).unwrap(), b"new");
        assert!(restore_saves(&paths, "..\\data").is_err());
    }

    #[test]
    fn shader_packs_lists_only_the_test_folders() {
        let root = std::env::temp_dir().join(format!("causeway-test-packs-{}", std::process::id()));
        let packs = root.join("play").join("shader-packs");
        for dir in ["grp-post", "forks", "forks-src", "safe-guess", "grp-gi-lighting", "grp-it's"] {
            fs::create_dir_all(packs.join(dir)).unwrap();
        }
        fs::write(packs.join("grp-file"), b"a file, not a folder").unwrap();
        fs::write(packs.join("GROUPS.md"), "# groups\n## gi-lighting (23)\n## Test\n").unwrap();
        let got = shader_packs(&Paths::at(root.clone()));
        let _ = fs::remove_dir_all(&root);
        let dirs: Vec<&str> = got.iter().map(|p| p.dir.as_str()).collect();
        assert_eq!(dirs, ["safe-guess", "forks", "grp-gi-lighting", "grp-post"]);
        assert_eq!(got[2].val, r"Join-Path $here 'shader-packs\grp-gi-lighting'");
        assert_eq!(got[2].about, "the default set + 23 rewritten shaders");
        assert_eq!(got[3].about, "");
        // no folder at all is no packs, not an error
        assert!(shader_packs(&Paths::at(root)).is_empty());
    }
}
