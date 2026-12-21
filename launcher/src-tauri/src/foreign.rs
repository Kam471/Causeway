//! Foreign game-folder files: tools that hook or replace game files beside
//! `larp.exe` (OptiScaler, ReShade, MFG Unlocker, Special K, or other
//! loaders). Adapted in behaviour from Ryuki V1.3.2's launcher check
//! (`play-ryuki-v1.ps1`: names by file name and PE version info, offers to
//! move them aside, remembers keeping them for the same set). Causeway scans
//! its own `play\bin` layout, leaves stock runtime DLLs and known mods alone,
//! and moves flagged files to `play\mods-off\<time>\...` (reversible).
//!
//! Checks only read. Moves happen only after the owner chooses Move aside
//! (or clicks the PC setup fix), and never while the game is running.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::rig::{Paths, game_running};

/// A foreign file or folder under `play`, relative to `play`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ForeignFile {
    /// Relative to the Causeway `play` folder, e.g. `bin\dxgi.dll`.
    pub path: String,
    /// OptiScaler, ReShade, MFG Unlocker, Special K or Other.
    pub kind: String,
}

/// Files found in one scan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    pub files: Vec<ForeignFile>,
}

impl Scan {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn optiscaler(&self) -> bool {
        self.files.iter().any(|f| f.kind == "OptiScaler")
    }

    /// Identifies this exact set and its kinds; keeping files remembers it.
    pub fn signature(&self) -> String {
        let mut keys: Vec<String> = self.files.iter().map(|f| format!("{}\t{}", f.kind, f.path)).collect();
        keys.sort();
        keys.join("|")
    }
}

/// What the launch prompt needs, when files are present and not kept already.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Prompt {
    pub files: Vec<ForeignFile>,
    pub optiscaler: bool,
}

/// Names beside `larp.exe` that Causeway ships (or Windows/runtime DLLs the
/// game folder always has). They are never foreign by themselves.
const STOCK_DLLS: &[&str] = &["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll", "sdl3.dll"];

fn lower_name(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// The tool a name/version-info pair identifies, if any.
///
/// `version` holds the strings from the PE version resource (ProductName,
/// FileDescription, InternalName, OriginalFilename). `optiscaler_ini` and
/// `reshade_ini` note sibling configuration files. Unknown files are not
/// classified by this function; the scanner decides whether an unknown file
/// is worth reporting (unknown `.dll`/`.asi` beside the game, never a stock
/// DLL and never a plain `dxgi.dll` proxy such as VI-Ultrawide).
pub fn classify(name: &str, version: &[String], optiscaler_ini: bool, reshade_ini: bool) -> Option<&'static str> {
    let n = lower_name(name);
    if n.contains("optiscaler") {
        return Some("OptiScaler");
    }
    if n.contains("reshade") {
        return Some("ReShade");
    }
    let text = version.join(" ").to_ascii_lowercase();
    if text.contains("optiscaler") || optiscaler_ini {
        return Some("OptiScaler");
    }
    if text.contains("reshade") || reshade_ini {
        return Some("ReShade");
    }
    if text.contains("mfg") || text.contains("unlocker") {
        return Some("MFG Unlocker");
    }
    if text.contains("special k") || text.contains("specialk") {
        return Some("Special K");
    }
    None
}

/// Product/description strings from a PE version resource, empty when the
/// file has none or cannot be read.
#[cfg(windows)]
fn version_strings(path: &Path) -> Vec<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    use windows::core::PCWSTR;

    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
    let file: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut out = Vec::new();
    // SAFETY: all pointers point at live buffers of the lengths Windows is told.
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(file.as_ptr()), None);
        if size == 0 {
            return out;
        }
        let mut block = vec![0u8; size as usize];
        if GetFileVersionInfoW(PCWSTR(file.as_ptr()), None, size, block.as_mut_ptr().cast()).is_err() {
            return out;
        }
        let mut translations: Vec<(u16, u16)> = Vec::new();
        let sub = wide(r"\VarFileInfo\Translation");
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        if VerQueryValueW(block.as_ptr().cast(), PCWSTR(sub.as_ptr()), &mut ptr, &mut len).as_bool()
            && !ptr.is_null()
            && len >= 4
        {
            let words = std::slice::from_raw_parts(ptr as *const u16, (len as usize) / 2);
            for pair in words.as_chunks::<2>().0 {
                translations.push((pair[0], pair[1]));
            }
        }
        if translations.is_empty() {
            translations.push((0x0409, 0x04b0));
        }
        for (lang, code) in translations {
            for field in ["ProductName", "FileDescription", "InternalName", "OriginalFilename"] {
                let sub = wide(&format!(r"\StringFileInfo\{lang:04x}{code:04x}\{field}"));
                let mut ptr = std::ptr::null_mut();
                let mut len = 0u32;
                if VerQueryValueW(block.as_ptr().cast(), PCWSTR(sub.as_ptr()), &mut ptr, &mut len).as_bool()
                    && !ptr.is_null()
                    && len > 0
                {
                    let chars = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                    let text = String::from_utf16_lossy(chars);
                    let text = text.trim_end_matches('\0').trim();
                    if !text.is_empty() && !out.iter().any(|s: &String| s == text) {
                        out.push(text.to_owned());
                    }
                }
            }
        }
    }
    out
}

#[cfg(not(windows))]
fn version_strings(_path: &Path) -> Vec<String> {
    Vec::new()
}

/// Scans `play\bin` (and tool-named entries in its mods folder) for foreign
/// loaders. Read-only and tolerant of missing folders or unreadable files.
pub fn scan(play: &Path) -> Scan {
    let bin = play.join("bin");
    let mut found: Vec<ForeignFile> = Vec::new();
    let Ok(entries) = fs::read_dir(&bin) else { return Scan::default() };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let lower = lower_name(&name);
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        let is_dir = meta.is_dir();
        let version = if is_dir { Vec::new() } else { version_strings(&path) };
        let has = |file: &str| entry.path().with_file_name(file).is_file();
        let named = lower.contains("optiscaler") || lower.contains("reshade");
        if is_dir {
            if named {
                found.push(ForeignFile { path: format!("bin\\{name}"), kind: classify(&name, &version, false, false).unwrap().to_owned() });
            } else if lower == "mods" {
                scan_mods(&path, &mut found);
            }
            continue;
        }
        if !named && !matches!(lower.rsplit('.').next(), Some("dll" | "asi")) {
            continue;
        }
        if STOCK_DLLS.contains(&lower.as_str()) {
            continue;
        }
        let kind = classify(&name, &version, has("OptiScaler.ini"), has("ReShade.ini"));
        if let Some(kind) = kind {
            found.push(ForeignFile { path: format!("bin\\{name}"), kind: kind.to_owned() });
        } else if lower == "dxgi.dll" {
            // A plain dxgi.dll beside larp.exe is the documented VI-Ultrawide
            // proxy. Tools renamed to it are caught above by name, sibling
            // OptiScaler.ini/ReShade.ini or PE version info; an unknown plain
            // proxy stays the existing proxy-libraries note, not a foreign file.
        } else {
            found.push(ForeignFile { path: format!("bin\\{name}"), kind: "Other".into() });
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Scan { files: found }
}

/// Tool-named or PE-identified files inside `play\bin\mods`; ordinary native
/// mods are expected there and left alone.
fn scan_mods(dir: &Path, out: &mut Vec<ForeignFile>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        let is_dir = meta.is_dir();
        let version = if is_dir { Vec::new() } else { version_strings(&path) };
        let has = |file: &str| path.with_file_name(file).is_file();
        let kind = classify(&name, &version, has("OptiScaler.ini"), has("ReShade.ini"));
        if is_dir {
            if let Some(kind @ ("OptiScaler" | "ReShade")) = kind {
                out.push(ForeignFile { path: format!("bin\\mods\\{name}"), kind: kind.to_owned() });
            }
        } else if let Some(kind) = kind {
            // Ordinary native mods have no tool name/version and stay unknown
            // here (None): only named or version-identified tools are flagged.
            out.push(ForeignFile { path: format!("bin\\mods\\{name}"), kind: kind.to_owned() });
        }
    }
}

fn grouped(files: &[ForeignFile]) -> String {
    let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for file in files {
        groups.entry(file.kind.as_str()).or_default().push(file.path.as_str());
    }
    groups
        .into_iter()
        .map(|(kind, paths)| {
            let label = if kind == "Other" { "Other loaders" } else { kind };
            format!("{label}: {}", paths.join(", "))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// One-line PC setup detail naming what was found and why it matters.
pub fn describe(scan: &Scan) -> String {
    let found = grouped(&scan.files);
    let tool = if scan.optiscaler() {
        "OptiScaler can replace or hook game files and has caused graphics hangs on some cards. "
    } else {
        "Files beside the game that hook or replace game files can cause crashes or graphics hangs. "
    };
    format!("{tool}Found: {found}. Move them aside to play\\mods-off (reversible) or keep them.")
}

/// The choice file remembers "keep them" for one exact set of files. It sits
/// beside launcher.json so a portable launcher keeps its own choice.
fn choice_file(paths: &Paths) -> PathBuf {
    paths.state.with_file_name("foreign-files-choice.txt")
}

fn kept_signature(paths: &Paths) -> Option<String> {
    let text = fs::read_to_string(choice_file(paths)).ok()?;
    let mut lines = text.lines();
    if lines.next()?.trim() != "keep" {
        return None;
    }
    Some(lines.next()?.to_owned())
}

/// The prompt to show before launching, or `None` when there is nothing to
/// ask (no foreign files, or the owner chose to keep this exact set).
pub fn prompt(paths: &Paths) -> Option<Prompt> {
    let scan = scan(&paths.play);
    if scan.is_empty() || kept_signature(paths) == Some(scan.signature()) {
        return None;
    }
    let optiscaler = scan.optiscaler();
    Some(Prompt { files: scan.files, optiscaler })
}

/// Remember "keep them" for the current file set.
pub fn keep(paths: &Paths) -> Result<String> {
    let scan = scan(&paths.play);
    if scan.is_empty() {
        return Ok("No foreign files are in the game folder now.".into());
    }
    let file = choice_file(paths);
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).with_context(|| format!("Making {}", dir.display()))?;
    }
    fs::write(&file, format!("keep\n{}\n", scan.signature())).with_context(|| format!("Writing {}", file.display()))?;
    Ok(format!(
        "Kept {} ({}). Causeway will not ask again for these exact files.",
        if scan.files.len() == 1 { "1 file" } else { "these files" },
        grouped(&scan.files)
    ))
}

/// Validate and split a path relative to `play` into components under `bin`.
fn relative_parts(path: &str) -> Result<Vec<String>> {
    let normalized = path.replace('/', "\\");
    let parts: Vec<String> = normalized.split('\\').filter(|p| !p.is_empty()).map(str::to_owned).collect();
    if parts.len() < 2 || parts[0] != "bin" || parts.iter().any(|p| p == "." || p == ".." || p.contains(':')) {
        bail!("Unsafe relative path: {path}");
    }
    if Path::new(path).components().any(|c| !matches!(c, Component::Normal(_))) {
        bail!("Unsafe relative path: {path}");
    }
    Ok(parts)
}

/// Moves every currently flagged file/folder into
/// `play\mods-off\<timestamp>\<relative path>`, keeping the layout. Existing
/// destinations get a numeric suffix instead of being overwritten.
pub fn move_aside(paths: &Paths) -> Result<String> {
    if game_running() {
        bail!("Close the game first");
    }
    let scan = scan(&paths.play);
    if scan.is_empty() {
        return Ok("No foreign files are in the game folder now.".into());
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H%M%S").to_string();
    let mut dest_root = paths.play.join("mods-off").join(&stamp);
    let mut n = 1u32;
    while dest_root.exists() {
        dest_root = paths.play.join("mods-off").join(format!("{stamp}-{n}"));
        n += 1;
    }
    let mut moved = 0usize;
    for file in &scan.files {
        let parts = relative_parts(&file.path)?;
        let from = paths.play.join(file.path.replace('/', "\\"));
        let mut to = dest_root.clone();
        for part in &parts {
            to.push(part);
        }
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).with_context(|| format!("Making {}", parent.display()))?;
        }
        if to.exists() {
            let mut k = 1u32;
            let base = to.clone();
            loop {
                let mut candidate = base.clone();
                let name = base.file_name().unwrap_or_default().to_string_lossy().into_owned();
                candidate.set_file_name(format!("{name}.{k}"));
                if !candidate.exists() {
                    to = candidate;
                    break;
                }
                k += 1;
            }
        }
        fs::rename(&from, &to).with_context(|| format!("Moving {}", from.display()))?;
        moved += 1;
    }
    // A previously remembered "keep" no longer describes the folder.
    let _ = fs::remove_file(choice_file(paths));
    let where_to = dest_root.strip_prefix(&paths.play).unwrap_or(&dest_root).display().to_string();
    Ok(format!(
        "Moved {moved} {} to play\\{where_to}. You can move them back from there.",
        if moved == 1 { "file" } else { "files" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn names_and_version_info_classify_tools() {
        assert_eq!(classify("OptiScaler.dll", &[], false, false), Some("OptiScaler"));
        assert_eq!(classify("dxgi.dll", &v(&["OptiScaler"]), false, false), Some("OptiScaler"));
        assert_eq!(classify("version.dll", &v(&["ReShade 6.0"]), false, false), Some("ReShade"));
        assert_eq!(classify("ReShade64.dll", &[], false, false), Some("ReShade"));
        assert_eq!(classify("winmm.dll", &v(&["MFG Unlocker"]), false, false), Some("MFG Unlocker"));
        assert_eq!(classify("dinput8.dll", &v(&["Special K"]), false, false), Some("Special K"));
        assert_eq!(classify("dxgi.dll", &v(&["VI-Ultrawide"]), false, false), None);
        assert_eq!(classify("version.dll", &[], false, false), None);
        // A sibling configuration file names the tool even when version info is absent or generic.
        assert_eq!(classify("version.dll", &[], true, false), Some("OptiScaler"));
        assert_eq!(classify("d3d12.dll", &[], false, true), Some("ReShade"));
    }

    /// A throwaway Causeway root with `play\bin\mods`; returns (root, play).
    fn temp_play(tag: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("causeway-foreign-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let play = root.join("play");
        fs::create_dir_all(play.join("bin").join("mods")).unwrap();
        (root, play)
    }

    #[test]
    fn scan_finds_tools_and_leaves_stock_and_mods_alone() {
        let (root, play) = temp_play("scan");
        let bin = play.join("bin");
        for name in ["SDL3.dll", "vcruntime140.dll", "larp.exe", "launch.ps1"] {
            fs::write(bin.join(name), b"x").unwrap();
        }
        fs::write(bin.join("dxgi.dll"), b"x").unwrap();
        fs::write(bin.join("OptiScaler.dll"), b"x").unwrap();
        fs::write(bin.join("winmm.dll"), b"x").unwrap();
        fs::write(bin.join("version.dll"), b"x").unwrap();
        fs::write(bin.join("ReShade64.dll"), b"x").unwrap();
        fs::create_dir_all(bin.join("reshade-shaders")).unwrap();
        fs::write(bin.join("mods").join("sixm.dll"), b"x").unwrap();
        fs::write(bin.join("mods").join("OptiScaler.dll"), b"x").unwrap();
        let scan = scan(&play);
        let paths: Vec<&str> = scan.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "bin\\OptiScaler.dll",
                "bin\\ReShade64.dll",
                "bin\\mods\\OptiScaler.dll",
                "bin\\reshade-shaders",
                "bin\\version.dll",
                "bin\\winmm.dll",
            ]
        );
        assert!(scan.optiscaler());
        assert_eq!(
            scan.files.iter().find(|f| f.path.ends_with("winmm.dll")).map(|f| f.kind.as_str()),
            Some("Other")
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn move_aside_is_reversible_keeps_layout_and_remembers_nothing() {
        let (root, play) = temp_play("move");
        let bin = play.join("bin");
        fs::write(bin.join("OptiScaler.dll"), b"tool").unwrap();
        fs::write(bin.join("OptiScaler.ini"), b"cfg").unwrap();
        fs::write(bin.join("mods").join("ReShade64.dll"), b"tool").unwrap();
        let paths = Paths::at(root.clone());
        let before = scan(&play);
        assert_eq!(before.files.len(), 3);
        let text = move_aside(&paths).unwrap();
        assert!(text.contains("Moved 3 files"), "{text}");
        assert!(scan(&play).is_empty());
        let off = play.join("mods-off");
        let stamp = fs::read_dir(&off).unwrap().next().unwrap().unwrap().path();
        assert_eq!(fs::read(stamp.join("bin").join("OptiScaler.dll")).unwrap(), b"tool");
        assert_eq!(fs::read(stamp.join("bin").join("OptiScaler.ini")).unwrap(), b"cfg");
        assert_eq!(fs::read(stamp.join("bin").join("mods").join("ReShade64.dll")).unwrap(), b"tool");
        assert!(!choice_file(&paths).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn keeping_the_same_set_suppresses_the_prompt_until_the_set_changes() {
        let (root, play) = temp_play("keep");
        let bin = play.join("bin");
        fs::write(bin.join("OptiScaler.dll"), b"tool").unwrap();
        fs::create_dir_all(root.join("launcher")).unwrap();
        let paths = Paths::at(root.clone());
        let first = prompt(&paths).expect("first prompt");
        assert!(first.optiscaler);
        keep(&paths).unwrap();
        assert!(prompt(&paths).is_none());
        // Another tool changes the set and asks again.
        fs::write(bin.join("version.dll"), b"x").unwrap();
        assert!(prompt(&paths).is_some());
        // Changing the kind of an existing file also changes the signature.
        let _ = fs::remove_file(bin.join("version.dll"));
        fs::rename(bin.join("OptiScaler.dll"), bin.join("winmm.dll")).unwrap();
        assert!(prompt(&paths).is_some());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn relative_paths_cannot_escape_bin() {
        assert!(relative_parts("bin\\dxgi.dll").is_ok());
        assert!(relative_parts("bin\\mods\\x.dll").is_ok());
        assert!(relative_parts("bin\\..\\x.dll").is_err());
        assert!(relative_parts("bin/../x.dll").is_err());
        assert!(relative_parts("C:\\x.dll").is_err());
        assert!(relative_parts("dxgi.dll").is_err());
        assert!(relative_parts("\\bin\\x.dll").is_err());
        assert!(relative_parts("bin\\.\\x.dll").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn pe_version_info_reads_windows_file() {
        let strings = version_strings(Path::new(r"C:\Windows\System32\version.dll"));
        assert!(!strings.is_empty(), "no PE version strings read from version.dll");
        assert!(strings.iter().any(|s| s.to_ascii_lowercase().contains("windows")), "{strings:?}");
        assert!(version_strings(Path::new(r"C:\Windows\System32\definitely-not-a-file-xyz.dll")).is_empty());
    }
}
