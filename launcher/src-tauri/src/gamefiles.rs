//! Are the player's game files the build causeway supports? A manifest of every file of the Xbox
//! package (path, size, sha256: hashes only, no game content) is compiled in. The quick check on
//! each start compares every size and hashes a few small key files; the full check hashes all of
//! them, in the background, and can be stopped. Read only: game files are never changed.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::net;
use crate::rig::Paths;

/// game/xbox-1.0.2.1.json from the Leonardo repository, as is.
pub const MANIFEST: &str = include_str!("game-files.json");

/// Hashed on every quick check: small files that change with every build (all under 7 MB).
const KEY_FILES: &[&str] = &[
    "MicrosoftGame.Config",
    "appxmanifest.xml",
    "microsoft_gameconfig.bin",
    "Catalog000.bin",
    "appdata0.rpf",
    "resources.pri",
    "script.rpf",
    "common.rpf",
];

#[derive(Clone, Debug, Deserialize)]
pub struct Entry {
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub files: BTreeMap<String, Entry>,
    #[serde(default)]
    pub expected_exe: Option<String>,
}

pub fn parse_manifest(text: &str) -> Result<Manifest> {
    let m: Manifest = serde_json::from_str(text).context("The game file list is damaged")?;
    if m.files.is_empty() {
        bail!("The game file list is empty");
    }
    for (path, e) in &m.files {
        if path.contains("..") || path.starts_with(['/', '\\']) || path.contains(':') {
            bail!("The game file list has an unsafe path");
        }
        if e.sha256.len() != 64 || !e.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("The game file list has a bad hash for {path}");
        }
    }
    Ok(m)
}

pub fn manifest() -> Manifest {
    parse_manifest(MANIFEST).expect("the built-in game file list parses")
}

pub fn build_name(m: &Manifest) -> String {
    format!("xbox-{}", m.version)
}

/// The game folder: the first line of play\game-dir.txt, as the daily script reads it.
pub fn game_dir(paths: &Paths) -> Option<PathBuf> {
    let text = fs::read_to_string(paths.play.join("game-dir.txt")).ok()?;
    let line = text.trim_start_matches('\u{feff}').lines().next()?.trim();
    (!line.is_empty()).then(|| PathBuf::from(line))
}

/// A folder that holds the game: absolute, and MicrosoftGame.Config is in it. Which version it
/// is, is the game check's job afterwards.
pub fn looks_like_game(dir: &Path) -> bool {
    let text = dir.to_string_lossy();
    dir.is_absolute() && !text.contains(['\r', '\n']) && dir.join("MicrosoftGame.Config").is_file()
}

/// Writes play\game-dir.txt as the daily script reads it: the folder on the first line. Only
/// for a folder that `looks_like_game`.
pub fn write_game_dir(play: &Path, dir: &Path) -> Result<()> {
    if !looks_like_game(dir) {
        anyhow::bail!("That folder does not hold the game (no MicrosoftGame.Config in it)");
    }
    let file = play.join("game-dir.txt");
    let tmp = play.join("game-dir.txt.tmp");
    fs::write(&tmp, format!("{}\r\n", dir.display())).with_context(|| format!("Writing {}", tmp.display()))?;
    fs::rename(&tmp, &file).with_context(|| format!("Writing {}", file.display()))
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub path: String,
    /// "missing", "size" or "content"
    pub why: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub build: String,
    pub game_dir: String,
    pub full: bool,
    pub checked: usize,
    pub ok: bool,
    pub differ: Vec<Diff>,
    /// one plain line for the ui
    pub message: String,
}

fn report(m: &Manifest, dir: &Path, full: bool, checked: usize, differ: Vec<Diff>) -> Report {
    let ok = differ.is_empty();
    let message = if ok {
        format!("Game files match {}", build_name(m))
    } else {
        format!("Game version not supported: {} files differ", differ.len())
    };
    Report { build: build_name(m), game_dir: dir.display().to_string(), full, checked, ok, differ, message }
}

fn on_disk(dir: &Path, rel: &str) -> PathBuf {
    dir.join(rel.replace('/', "\\"))
}

/// Every size, and the sha256 of the key files.
pub fn quick(m: &Manifest, dir: &Path) -> Report {
    let mut differ = Vec::new();
    for (rel, e) in &m.files {
        match fs::metadata(on_disk(dir, rel)) {
            Ok(md) if md.is_file() && md.len() == e.size => {}
            Ok(md) if md.is_file() => differ.push(Diff { path: rel.clone(), why: "size".into() }),
            _ => differ.push(Diff { path: rel.clone(), why: "missing".into() }),
        }
    }
    if let Some(exe) = &m.expected_exe {
        if !on_disk(dir, exe).is_file() {
            differ.push(Diff { path: exe.clone(), why: "missing".into() });
        }
    }
    for key in KEY_FILES {
        let Some(e) = m.files.get(*key) else { continue };
        if differ.iter().any(|d| d.path == *key) {
            continue;
        }
        match net::sha256_file(&on_disk(dir, key), |_| {}, &|| false) {
            Ok(sum) if sum.eq_ignore_ascii_case(&e.sha256) => {}
            Ok(_) => differ.push(Diff { path: (*key).into(), why: "content".into() }),
            Err(_) => differ.push(Diff { path: (*key).into(), why: "missing".into() }),
        }
    }
    report(m, dir, false, m.files.len(), differ)
}

static CANCEL: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn cancel_full() {
    CANCEL.store(true, Ordering::SeqCst);
}

/// Size and sha256 of every file. `progress(done_bytes, total_bytes, file)`.
pub fn full(m: &Manifest, dir: &Path, mut progress: impl FnMut(u64, u64, &str)) -> Result<Report> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        bail!("A check is already running");
    }
    CANCEL.store(false, Ordering::SeqCst);
    let result = (|| -> Result<Report> {
        let total: u64 = m.files.values().map(|e| e.size).sum();
        let mut done = 0u64;
        let mut differ = Vec::new();
        for (rel, e) in &m.files {
            if CANCEL.load(Ordering::SeqCst) {
                bail!("Stopped");
            }
            progress(done, total, rel);
            let path = on_disk(dir, rel);
            match fs::metadata(&path) {
                Ok(md) if md.is_file() && md.len() == e.size => {
                    let mut seen = 0u64;
                    let mut last = 0u64;
                    let sum = net::sha256_file(
                        &path,
                        |n| {
                            seen += n;
                            if seen - last >= 64 << 20 {
                                last = seen;
                                progress(done + seen, total, rel);
                            }
                        },
                        &|| CANCEL.load(Ordering::SeqCst),
                    );
                    match sum {
                        Ok(s) if s.eq_ignore_ascii_case(&e.sha256) => {}
                        Ok(_) => differ.push(Diff { path: rel.clone(), why: "content".into() }),
                        Err(_) if CANCEL.load(Ordering::SeqCst) => bail!("Stopped"),
                        Err(_) => differ.push(Diff { path: rel.clone(), why: "missing".into() }),
                    }
                }
                Ok(md) if md.is_file() => differ.push(Diff { path: rel.clone(), why: "size".into() }),
                _ => differ.push(Diff { path: rel.clone(), why: "missing".into() }),
            }
            done += e.size;
        }
        progress(total, total, "");
        Ok(report(m, dir, true, m.files.len(), differ))
    })();
    RUNNING.store(false, Ordering::SeqCst);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_manifest_parses() {
        let m = manifest();
        assert_eq!(build_name(&m), "xbox-1.0.2.1");
        assert!(m.files.len() > 100);
        assert_eq!(m.expected_exe.as_deref(), Some("game_scarlett_master.exe"));
        for k in KEY_FILES {
            let e = m.files.get(*k).unwrap_or_else(|| panic!("{k} is in the list"));
            assert!(e.size < 50 << 20, "{k} is small");
        }
        assert!(parse_manifest(r#"{"version":"1","files":{"../x":{"size":1,"sha256":"aa"}}}"#).is_err());
        assert!(parse_manifest(r#"{"version":"1","files":{}}"#).is_err());
    }

    #[test]
    fn game_dir_is_written_only_for_a_game_folder() {
        let root = std::env::temp_dir().join(format!("causeway-gamedir-{}", std::process::id()));
        let play = root.join("play");
        let game = root.join("game");
        fs::create_dir_all(&play).unwrap();
        fs::create_dir_all(&game).unwrap();
        assert!(write_game_dir(&play, &game).is_err(), "no MicrosoftGame.Config yet");
        assert!(!play.join("game-dir.txt").exists());
        assert!(!looks_like_game(std::path::Path::new("relative")));
        fs::write(game.join("MicrosoftGame.Config"), "<Game/>").unwrap();
        write_game_dir(&play, &game).unwrap();
        // read back the way the launcher and the daily script read it: the first line
        assert_eq!(game_dir(&Paths::at(root.clone())), Some(game.clone()));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_temp_folder_reports_what_differs() {
        let dir = std::env::temp_dir().join(format!("causeway-gamefiles-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        // sha256("abc") and sha256("")
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let text = format!(
            r#"{{"version":"9.9","expected_exe":"game.exe","files":{{
              "MicrosoftGame.Config":{{"size":3,"sha256":"{abc}"}},
              "sub/a.bin":{{"size":3,"sha256":"{abc}"}},
              "b.bin":{{"size":5,"sha256":"{abc}"}},
              "gone.bin":{{"size":1,"sha256":"{abc}"}}}}}}"#
        );
        let m = parse_manifest(&text).unwrap();
        fs::write(dir.join("MicrosoftGame.Config"), "abd").unwrap();
        fs::write(dir.join("sub").join("a.bin"), "abc").unwrap();
        fs::write(dir.join("b.bin"), "abc").unwrap();
        fs::write(dir.join("game.exe"), "").unwrap();
        let q = quick(&m, &dir);
        assert!(!q.ok);
        assert_eq!(q.message, "Game version not supported: 3 files differ");
        let why = |r: &Report, p: &str| r.differ.iter().find(|d| d.path == p).map(|d| d.why.clone());
        assert_eq!(why(&q, "b.bin").as_deref(), Some("size"));
        assert_eq!(why(&q, "gone.bin").as_deref(), Some("missing"));
        assert_eq!(why(&q, "MicrosoftGame.Config").as_deref(), Some("content"));
        assert_eq!(why(&q, "sub/a.bin"), None);
        let f = full(&m, &dir, |_, _, _| {}).unwrap();
        assert_eq!(f.differ.len(), 3);
        // the files were only read
        assert_eq!(fs::read_to_string(dir.join("b.bin")).unwrap(), "abc");
        fs::write(dir.join("MicrosoftGame.Config"), "abc").unwrap();
        fs::write(dir.join("b.bin"), "abc12").unwrap();
        fs::write(dir.join("gone.bin"), "x").unwrap();
        let q = quick(&m, &dir);
        // b.bin and gone.bin now have the right size; only full hashing finds their content
        assert!(q.ok, "{:?}", q.differ);
        let f = full(&m, &dir, |_, _, _| {}).unwrap();
        assert_eq!(f.differ.len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }
}
