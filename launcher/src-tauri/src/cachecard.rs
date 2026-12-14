//! The shader cache card in settings: old caches of other builds, the last prepare's numbers and
//! the graphics driver's own shader cache. The ideas follow clancy-larp's launcher (cachesize.rs:
//! old cache folders and the driver caches) and vodka 0.7.1's shader stats; written anew here.
//!
//! Everything only reads, except the two clear actions, which the page runs after a confirm and
//! which refuse while the game runs.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Result, bail};
use regex::Regex;
use serde::Serialize;

use crate::rig::{self, Paths};

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Size {
    pub files: u64,
    pub bytes: u64,
}

fn measure(dir: &Path) -> Size {
    let mut size = Size::default();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(entries) = fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                todo.push(e.path());
            } else if kind.is_file() {
                size.files += 1;
                size.bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    size
}

/* ---- caches of other builds ---- */

#[derive(Clone, Debug, Serialize)]
pub struct OldCache {
    pub name: String,
    pub bytes: u64,
}

/// The folder names beside the current cache that are caches of another build: `cache-<build>`
/// (or `cache`), not the current one, and not named by any script in play\bin (another launch
/// script may still use it).
pub fn old_cache_names(names: &[String], current: &str, named_in_scripts: &str) -> Vec<String> {
    let scripts = named_in_scripts.to_ascii_lowercase();
    let mut out: Vec<String> = names
        .iter()
        .filter(|n| {
            let low = n.to_ascii_lowercase();
            (low == "cache" || low.starts_with("cache-"))
                && !low.eq_ignore_ascii_case(current)
                && !low.ends_with(".partial")
                && !named(&scripts, &low)
        })
        .cloned()
        .collect();
    out.sort();
    out
}

/// `name` stands as a whole word in `text` (not inside larp_cache_dir or cache-1209x).
fn named(text: &str, name: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    text.match_indices(name).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + name.len()..].chars().next();
        !before.is_some_and(part) && !after.is_some_and(part)
    })
}

/// The text of play\bin's scripts, lowercase, for old_cache_names.
fn scripts_text(paths: &Paths) -> String {
    let mut text = String::new();
    for e in fs::read_dir(&paths.bin).into_iter().flatten().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ps1") || x.eq_ignore_ascii_case("cmd") || x.eq_ignore_ascii_case("bat")) {
            if let Ok(b) = fs::read(&p) {
                text.push_str(&crate::model::decode(&b));
                text.push('\n');
            }
        }
    }
    text
}

/// (the folder holding the caches, the current cache's name) when the current cache sits in the
/// rig's own folder; None otherwise (nothing outside it is ever listed or deleted).
fn cache_home(paths: &Paths) -> Option<(PathBuf, String)> {
    let dir = rig::cache_dir(paths)?;
    let parent = dir.parent()?.to_path_buf();
    let name = dir.file_name()?.to_string_lossy().into_owned();
    (parent.starts_with(&paths.root)).then_some((parent, name))
}

fn old_dirs(paths: &Paths) -> Vec<PathBuf> {
    let Some((home, current)) = cache_home(paths) else { return Vec::new() };
    let names: Vec<String> = fs::read_dir(&home)
        .into_iter()
        .flatten()
        .flatten()
        // real folders only: never a link that points somewhere else
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    old_cache_names(&names, &current, &scripts_text(paths)).into_iter().map(|n| home.join(n)).collect()
}

pub fn old_caches(paths: &Paths) -> Vec<OldCache> {
    old_dirs(paths)
        .into_iter()
        .map(|d| OldCache { name: d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), bytes: measure(&d).bytes })
        .collect()
}

/// Deletes the caches of other builds. Listed again here: the page names no folder.
pub fn clear_old(paths: &Paths) -> Result<u64> {
    if rig::game_running() {
        bail!("Close the game first");
    }
    let mut freed = 0;
    for d in old_dirs(paths) {
        let bytes = measure(&d).bytes;
        if fs::remove_dir_all(&d).is_ok() {
            freed += bytes;
        }
    }
    Ok(freed)
}

/* ---- the last prepare ---- */

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct PrepStats {
    pub pipelines: u64,
    pub compiled: u64,
    pub cached: u64,
    pub seconds: u64,
}

/// The last summary line of logs\precompile.log:
/// `precompile: 10738 pipelines in 51 s (212/s): 1 compiled, 10734 already cached`.
pub fn parse_prep_stats(text: &str) -> Option<PrepStats> {
    static RX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"precompile: (\d+) pipelines in (\d+) s\b[^:]*: (\d+) compiled, (\d+) already cached").unwrap()
    });
    text.lines().rev().find_map(|l| {
        let m = RX.captures(l)?;
        let n = |i: usize| m[i].parse::<u64>().ok();
        Some(PrepStats { pipelines: n(1)?, seconds: n(2)?, compiled: n(3)?, cached: n(4)? })
    })
}

#[derive(Clone, Debug, Serialize)]
pub struct LastPrep {
    #[serde(flatten)]
    pub stats: PrepStats,
    /// when the log was last written, local "2026-12-13 21:58"
    pub when: String,
}

fn last_prep(paths: &Paths) -> Option<LastPrep> {
    let file = paths.logs.join("precompile.log");
    let meta = fs::metadata(&file).ok()?;
    // the summary is near the end; a huge log is never read whole
    let bytes = fs::read(&file).ok()?;
    let tail = &bytes[bytes.len().saturating_sub(2 * 1024 * 1024)..];
    let stats = parse_prep_stats(&crate::model::decode(tail))?;
    let when = meta.modified().ok().map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
    Some(LastPrep { stats, when })
}

/* ---- the graphics driver's own shader cache ---- */

/// The folders each graphics vendor keeps its compiled shaders in under %LOCALAPPDATA%, plus
/// D3DSCache (shared by every Direct3D app). The Intel name is a best guess; an absent folder is
/// simply skipped, and nothing here is created.
const DRIVER_CACHE_DIRS: &[(&str, &[&str])] = &[
    ("NVIDIA", &["DXCache", "GLCache"]),
    ("AMD", &["DxCache", "DxcCache"]),
    ("Intel", &["ShaderCache"]),
];

/// Every driver cache path under `local` (whether or not the folder exists).
fn driver_cache_paths(local: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for (vendor, names) in DRIVER_CACHE_DIRS {
        for name in *names {
            out.push(local.join(vendor).join(name));
        }
    }
    out.push(local.join("D3DSCache"));
    out
}

/// A real folder, never a link/junction that points somewhere else.
fn real_dir(p: &Path) -> bool {
    p.is_dir() && !p.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink())
}

/// The graphics driver shader cache folders that exist on this PC (NVIDIA, AMD, Intel and the
/// shared D3DSCache). The driver rebuilds them; clearing helps after a driver update leaves
/// stale entries or when they grow. No link is followed and nothing outside them is touched.
pub fn driver_cache_dirs() -> Vec<PathBuf> {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p| p.is_absolute()) else { return Vec::new() };
    driver_cache_paths(&local).into_iter().filter(|d| real_dir(d)).collect()
}

/// Deletes what is inside each folder, never the folders. A file the driver holds open stays.
/// Returns (bytes freed, entries left).
pub fn clear_inside(dirs: &[PathBuf]) -> (u64, u64) {
    let (mut freed, mut left) = (0, 0);
    for dir in dirs {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let p = e.path();
            if kind.is_dir() && !kind.is_symlink() {
                let bytes = measure(&p).bytes;
                if fs::remove_dir_all(&p).is_ok() {
                    freed += bytes;
                } else {
                    left += 1;
                }
            } else {
                let bytes = e.metadata().map(|m| m.len()).unwrap_or(0);
                if fs::remove_file(&p).is_ok() {
                    freed += bytes;
                } else {
                    left += 1;
                }
            }
        }
    }
    (freed, left)
}

#[derive(Clone, Debug, Serialize)]
pub struct Cleared {
    pub bytes: u64,
    /// entries the driver held open
    pub left: u64,
}

pub fn clear_driver_cache() -> Result<Cleared> {
    if rig::game_running() {
        bail!("Close the game first");
    }
    let dirs = driver_cache_dirs();
    if dirs.is_empty() {
        bail!("There is no driver shader cache on this PC");
    }
    let (bytes, left) = clear_inside(&dirs);
    Ok(Cleared { bytes, left })
}

/* ---- the card ---- */

#[derive(Clone, Debug, Serialize)]
pub struct Card {
    pub old: Vec<OldCache>,
    pub prep: Option<LastPrep>,
    /// None when this pc has no driver shader cache folder
    pub driver: Option<Size>,
}

pub fn card(paths: &Paths) -> Card {
    let dirs = driver_cache_dirs();
    let driver = (!dirs.is_empty()).then(|| {
        dirs.iter().map(|d| measure(d)).fold(Size::default(), |a, b| Size { files: a.files + b.files, bytes: a.bytes + b.bytes })
    });
    Card { old: old_caches(paths), prep: last_prep(paths), driver }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_caches_are_other_builds_only() {
        let names: Vec<String> = ["cache-1209", "cache-200", "cache", "data", "cache-x.partial", "Cache-117", "logs"].iter().map(|s| s.to_string()).collect();
        assert_eq!(old_cache_names(&names, "cache-1209", ""), vec!["Cache-117", "cache", "cache-200"]);
        // a folder another script still names is kept
        assert_eq!(old_cache_names(&names, "cache-1209", "$env:LARP_CACHE_DIR = Join-Path $here 'cache-200'"), vec!["Cache-117", "cache"]);
        assert!(old_cache_names(&names, "CACHE-1209", "cache-117 cache").contains(&"cache-200".to_string()));
    }

    #[test]
    fn the_last_prepare_line_is_read() {
        let log = "precompile: 25753 of them translate\nprecompile: 6891 pipelines in 141 s (49/s): 0 compiled, 6891 already cached\nother\n\x1b[2m2026\x1b[0m precompile: 10738 pipelines in 51 s (212/s): 1 compiled, 10734 already cached\nexit 0\n";
        assert_eq!(parse_prep_stats(log), Some(PrepStats { pipelines: 10738, compiled: 1, cached: 10734, seconds: 51 }));
        assert_eq!(parse_prep_stats("precompile: up to date\n"), None);
        assert_eq!(parse_prep_stats(""), None);
    }

    #[test]
    fn driver_dirs_cover_each_vendor_once() {
        let local = Path::new(r"C:\Users\someone\AppData\Local");
        let got = driver_cache_paths(local);
        assert_eq!(
            got,
            vec![
                local.join("NVIDIA").join("DXCache"),
                local.join("NVIDIA").join("GLCache"),
                local.join("AMD").join("DxCache"),
                local.join("AMD").join("DxcCache"),
                local.join("Intel").join("ShaderCache"),
                local.join("D3DSCache"),
            ]
        );
        assert_eq!(got.len(), 6);
        assert!(got.iter().all(|p| p.starts_with(local)));
        for (i, a) in got.iter().enumerate() {
            assert!(!got[i + 1..].contains(a), "duplicate {}", a.display());
        }
    }

    #[test]
    fn clearing_amd_and_intel_dirs_keeps_folders() {
        let root = crate::saveshare::temp_dir("drvcache-vendors");
        let amd = root.join("AMD").join("DxCache");
        let intel = root.join("Intel").join("ShaderCache");
        fs::create_dir_all(amd.join("sub")).unwrap();
        fs::create_dir_all(&intel).unwrap();
        fs::write(amd.join("one.bin"), b"123456").unwrap();
        fs::write(amd.join("sub").join("two.bin"), b"789").unwrap();
        fs::write(intel.join("shade.bin"), b"abcde").unwrap();
        let (freed, left) = clear_inside(&[amd.clone(), intel.clone()]);
        assert_eq!((freed, left), (14, 0));
        assert!(amd.is_dir() && intel.is_dir());
        assert_eq!(fs::read_dir(&amd).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&intel).unwrap().count(), 0);
        // only a real folder counts: a file is not one (a junction is not followed either)
        let file = root.join("not-a-folder");
        fs::write(&file, b"x").unwrap();
        assert!(!real_dir(&file));
        assert!(real_dir(&intel));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn real_dir_rejects_files() {
        let root = crate::saveshare::temp_dir("drvcache-real");
        let file = root.join("not-a-folder");
        fs::create_dir_all(&root).unwrap();
        fs::write(&file, b"x").unwrap();
        assert!(!real_dir(&file));
        assert!(!real_dir(&root.join("missing")));
        fs::create_dir_all(root.join("Intel").join("ShaderCache")).unwrap();
        assert!(real_dir(&root.join("Intel").join("ShaderCache")));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn clearing_inside_keeps_the_folder() {
        let root = crate::saveshare::temp_dir("drvcache");
        let a = root.join("DXCache");
        fs::create_dir_all(a.join("sub")).unwrap();
        fs::write(a.join("one.bin"), b"12345").unwrap();
        fs::write(a.join("sub").join("two.bin"), b"123").unwrap();
        let (freed, left) = clear_inside(std::slice::from_ref(&a));
        assert_eq!((freed, left), (8, 0));
        assert!(a.is_dir());
        assert_eq!(fs::read_dir(&a).unwrap().count(), 0);
        let _ = fs::remove_dir_all(root);
    }
}
