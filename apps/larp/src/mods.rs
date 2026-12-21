//! Native mods folder: the groundwork for multiplayer mods (`LARP_NATIVE_MODS`).
//!
//! Off unless `LARP_NATIVE_MODS=1`; off, nothing here runs and the layer starts the title as
//! before. On, every `*.dll` in the mods folder is loaded into the process once, after the
//! layer's own hooks and before the title's first thread runs, in name order. Nothing else:
//! no table of functions is handed over and no export is called. A mod that needs a mod API
//! brings its own host (a self-hosting DLL that finds the title and hooks it from its
//! `DllMain` thread), which is what the "larp-derived DLL loader" contract of the
//! community's multiplayer mods asks of a runner.
//!
//! A DLL that exports `larp_mod_main` is a mod for a mod API host, which this layer is not: it
//! is left for its host to load (from a copy, so the mod's updater can write over the file),
//! unless its name ends in `_host` (a host that is a mod too, like sixm's `sixm_host.dll`).
//!
//! The folder is `LARP_MODS`, else `LARP_MODS_DIR`, else `mods` beside `larp.exe`. Names
//! starting with `_` or `.` are skipped, so a mod is parked by renaming it. Loaded modules are
//! never unloaded: a mod's threads and hooks live as long as the process.
//!
//! Multiplayer itself (netcode, player sync, servers) is the mod's, not the layer's.

use std::path::{Path, PathBuf};

/// The switch: on only when asked for with `1` (trimmed).
pub(crate) fn asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// Whether the first-person/F8 log lines at the end of load are
/// shown: only for the multiplayer mods (LARP_NATIVE_MODS), not for
/// a LARP_MODS_ONLY folder load, which has no F8 browser.
pub(crate) fn f8_log_shown(native_mods: Option<&str>) -> bool {
    asked(native_mods)
}

/// The mods folder: `LARP_MODS`, else `LARP_MODS_DIR`, else `mods` beside the layer's exe.
/// Empty values count as unset.
pub(crate) fn folder(mods: Option<&str>, mods_dir: Option<&str>, exe_dir: &Path) -> PathBuf {
    let given = |v: Option<&str>| v.map(str::trim).filter(|v| !v.is_empty()).map(PathBuf::from);
    given(mods).or_else(|| given(mods_dir)).unwrap_or_else(|| exe_dir.join("mods"))
}

/// The files to load out of a folder's names: `*.dll` (any case), not starting with `_` or
/// `.`, in name order ignoring case, each once.
pub(crate) fn pick<I, S>(names: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut picked: Vec<String> = names
        .into_iter()
        .map(Into::into)
        .filter(|n| {
            let lower = n.to_ascii_lowercase();
            lower.len() > 4 && lower.ends_with(".dll") && !n.starts_with('_') && !n.starts_with('.')
        })
        .collect();
    picked.sort_by_key(|n| n.to_ascii_lowercase());
    picked.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    picked
}

/// Whether the layer loads a DLL itself: yes unless it is a mod for a mod API host (exports
/// `larp_mod_main`) whose name does not end in `_host`.
pub(crate) fn loads(name: &str, exports_mod_main: bool) -> bool {
    let stem = name.get(..name.len().saturating_sub(4)).unwrap_or(name);
    !exports_mod_main || stem.to_ascii_lowercase().ends_with("_host")
}

/// Whether the DLL at `path` exports `larp_mod_main`; `None` when it is not a readable image.
fn exports_mod_main(path: &Path) -> Option<bool> {
    let data = std::fs::read(path).ok()?;
    let info = larp_pe::ImageInfo::parse(&data).ok()?;
    Some(info.exports.iter().any(|e| e.name.as_deref() == Some("larp_mod_main")))
}

/// Loads the mods folder when `LARP_NATIVE_MODS=1` (multiplayer) or `LARP_MODS_ONLY=1` (the same
/// folder loading for single-player mods, such as the launcher's variable weather: nothing else
/// reads it, so the in-game menu, first-person key and multiplayer.ps1 stay as with mods off).
/// Call once, after the layer's hooks and before the title's first thread. Every failure is a
/// log line; the title starts regardless.
pub(crate) fn load() {
    if !asked(std::env::var("LARP_NATIVE_MODS").ok().as_deref())
        && !asked(std::env::var("LARP_MODS_ONLY").ok().as_deref())
    {
        return;
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = folder(
        std::env::var("LARP_MODS").ok().as_deref(),
        std::env::var("LARP_MODS_DIR").ok().as_deref(),
        &exe_dir,
    );
    let names = match std::fs::read_dir(&dir) {
        Ok(entries) => pick(
            entries
                .filter_map(Result::ok)
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| e.file_name().to_string_lossy().into_owned()),
        ),
        Err(e) => {
            println!("mods           folder {} not read: {e}", dir.display());
            return;
        }
    };
    if names.is_empty() {
        println!("mods           none in {}", dir.display());
        return;
    }
    for name in &names {
        let path = dir.join(name);
        match exports_mod_main(&path) {
            None => {
                println!("mods           {name} not loaded (not a readable DLL)");
                continue;
            }
            Some(api) if !loads(name, api) => {
                println!("mods           {name} left to its host (a mod API mod)");
                continue;
            }
            Some(_) => {}
        }
        match load_one(&path) {
            Ok(()) => println!("mods           loaded {name}"),
            Err(code) => println!("mods           {name} not loaded (error {code})"),
        }
    }
    // The multiplayer mod opens its server browser on F8: with mods on, an unset first person
    // key is F12 (`larp_hle` gameinput); one set to F8 by hand stays and clashes.
    // Only under LARP_NATIVE_MODS: a LARP_MODS_ONLY load (weather etc.) has
    // no F8 browser, so these lines stay out of that run.
    if f8_log_shown(std::env::var("LARP_NATIVE_MODS").ok().as_deref()) {
        match std::env::var("LARP_FIRST_PERSON_KEY").ok() {
            None => println!("mods           first person key moved to F12 (mods use F8)"),
            Some(k) if k.trim().eq_ignore_ascii_case("F8") => {
                println!("mods           first person is on F8 by LARP_FIRST_PERSON_KEY: a mod's F8 clashes");
            }
            Some(_) => {}
        }
    }
}

/// Windows found no file for the DLL or for one it needs.
#[cfg(windows)]
const ERROR_MOD_NOT_FOUND: u32 = 126;

/// Loads a mod's DLL. What it needs is looked for in its own folder first: a
/// mod brings its libraries along, and the plain search never looks there.
/// A DLL that does not load so for want of a file gets the plain search,
/// which looks in the current folder and on `PATH` too. Adapted from Legend
/// `9d4645d6` (GPL-3.0-or-later).
#[cfg(windows)]
fn load_library(path: &Path) -> Result<(), u32> {
    load_with(path, load_flagged)
}

#[cfg(windows)]
fn load_with(path: &Path, mut load: impl FnMut(&Path, u32) -> Result<(), u32>) -> Result<(), u32> {
    use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR};

    // Windows takes the DLL's own folder only from a full path.
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    match load(&path, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) {
        Err(ERROR_MOD_NOT_FOUND) => load(&path, 0),
        done => done,
    }
}

/// `LoadLibraryExW`; with no `flags` it is `LoadLibraryW`.
#[cfg(windows)]
fn load_flagged(path: &Path, flags: u32) -> Result<(), u32> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryExW;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: NUL-terminated UTF-16 path.
    let handle = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), flags) };
    if handle.is_null() {
        // SAFETY: the calling thread's own error.
        Err(unsafe { GetLastError() })
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn load_library(_path: &Path) -> Result<(), u32> {
    Err(0)
}

/// The Kerosene distribution's forwarding DLL logs its ViceHook bootstrap under this name.
/// Match both UTF-16 literals so unrelated XInput proxies keep their startup behavior.
#[cfg(any(windows, test))]
fn is_vicehook_xinput_proxy(bytes: &[u8]) -> bool {
    ["ViceHookLoader.log", "ViceHook.dll"].into_iter().all(|text| {
        let marker: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        bytes.windows(marker.len()).any(|window| window == marker)
    })
}

/// Select XInput while it is still delay-loaded (from larp-more-better v0.4.1). The
/// Kerosene proxy only forwards controller calls and launches ViceHook early; this tree has
/// no native ViceHook loader (its mods folder loader is `LARP_NATIVE_MODS`), so a ViceHook
/// XInput proxy beside `larp.exe` is replaced by the system's XInput instead of being loaded.
/// No proxy beside the exe: nothing happens. Another proxy: loaded here, best effort.
#[cfg(windows)]
pub(crate) fn load_xinput() -> anyhow::Result<()> {
    use anyhow::Context;
    use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};

    let exe = std::env::current_exe()?;
    let Some(bin) = exe.parent() else { return Ok(()) };
    let proxy = bin.join("xinput1_4.dll");
    if !proxy.is_file() {
        return Ok(());
    }
    let bytes = match std::fs::read(&proxy) {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!(path = %proxy.display(), error = %e, "XInput proxy could not be read; continuing without it");
            return Ok(());
        }
    };
    if is_vicehook_xinput_proxy(&bytes) {
        let name: Vec<u16> = "xinput1_4.dll\0".encode_utf16().collect();
        // SAFETY: NUL-terminated name; System32 is the only directory searched.
        let handle = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error())
                .context("loading system XInput instead of the xinput1_4.dll proxy beside larp.exe");
        }
        tracing::info!(
            path = %proxy.display(),
            "using system XInput instead of the xinput1_4.dll proxy beside larp.exe (this tree has no native ViceHook loader; the proxy is not loaded)"
        );
    } else {
        // This tree does not statically import XInput, so loading an unrelated proxy here only runs
        // its DllMain early without affecting controller calls. Leave it to the normal loader.
        tracing::warn!(path = %proxy.display(), "ignoring a non-ViceHook xinput1_4.dll proxy beside larp.exe");
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn load_xinput() -> anyhow::Result<()> {
    Ok(())
}

/// Loads one DLL by full path; its own dependencies resolve from its folder first.
#[cfg(windows)]
fn load_one(path: &Path) -> Result<(), u32> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a NUL-terminated full path. Loading runs the mod's DllMain: the mod is code the
    // player chose to put in the folder, as with any DLL mod.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if module.is_null() {
        // SAFETY: no other call in between.
        return Err(unsafe { GetLastError() });
    }
    // Never freed: the mod lives as long as the process.
    Ok(())
}

#[cfg(not(windows))]
fn load_one(_path: &Path) -> Result<(), u32> {
    Err(0)
}

#[cfg(all(test, windows))]
mod load_library_tests {
    use super::{ERROR_MOD_NOT_FOUND, load_flagged, load_library, load_with};
    use std::path::{Path, PathBuf};

    /// A DLL of one section and no code that exports `it` and, if `needs` is given, imports `it`
    /// from that DLL.
    fn dll(needs: Option<&str>) -> Vec<u8> {
        const SECTION: usize = 0x200;
        let mut b = vec![0u8; SECTION + 0x200];
        let mut put = |at: usize, bytes: &[u8]| b[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, b"MZ");
        put(0x3C, &0x40u32.to_le_bytes());
        put(0x40, b"PE\0\0");
        put(0x44, &0x8664u16.to_le_bytes()); // x64
        put(0x46, &1u16.to_le_bytes()); // sections
        put(0x54, &240u16.to_le_bytes()); // the optional header's size
        put(0x56, &0x2022u16.to_le_bytes()); // executable, large addresses, a DLL
        const OPTIONAL: usize = 0x58;
        put(OPTIONAL, &0x20Bu16.to_le_bytes());
        put(OPTIONAL + 24, &0x1_8000_0000u64.to_le_bytes()); // image base
        put(OPTIONAL + 32, &0x1000u32.to_le_bytes()); // alignment in memory
        put(OPTIONAL + 36, &0x200u32.to_le_bytes()); // and in the file
        put(OPTIONAL + 40, &6u16.to_le_bytes()); // the system's version
        put(OPTIONAL + 48, &6u16.to_le_bytes()); // the subsystem's
        put(OPTIONAL + 56, &0x2000u32.to_le_bytes()); // the image's size
        put(OPTIONAL + 60, &(SECTION as u32).to_le_bytes()); // the headers'
        put(OPTIONAL + 68, &2u16.to_le_bytes()); // windows
        put(OPTIONAL + 70, &0x160u16.to_le_bytes()); // any address, no execution of data
        put(OPTIONAL + 108, &16u32.to_le_bytes()); // directories
        const HEADER: usize = OPTIONAL + 240;
        put(HEADER, b".rdata");
        put(HEADER + 8, &0x200u32.to_le_bytes());
        put(HEADER + 12, &0x1000u32.to_le_bytes());
        put(HEADER + 16, &0x200u32.to_le_bytes());
        put(HEADER + 20, &(SECTION as u32).to_le_bytes());
        put(HEADER + 36, &0xC000_0040u32.to_le_bytes()); // data, read and written
        // The section's parts: at 0 the exports, at 0x80 the imports, at 0x100 the names.
        let mut words = |at: usize, words: &[u32]| {
            for (i, w) in words.iter().enumerate() {
                put(SECTION + at + i * 4, &w.to_le_bytes());
            }
        };
        words(0, &[0, 0, 0, 0x1102, 1, 1, 1, 0x1028, 0x102C, 0x1030, 0x1102, 0x1102, 0]);
        if needs.is_some() {
            words(0x80, &[0x10C0, 0, 0, 0x1140, 0x10D0]);
            words(0xC0, &[0x1100, 0, 0, 0, 0x1100]);
        }
        put(SECTION + 0x102, b"it\0"); // (after the hint of an import, two zeros)
        put(OPTIONAL + 112, &0x1000u32.to_le_bytes()); // exports
        put(OPTIONAL + 116, &0x80u32.to_le_bytes());
        if let Some(name) = needs {
            assert!(name.len() < 0x80);
            put(SECTION + 0x140, name.as_bytes());
            put(OPTIONAL + 120, &0x1080u32.to_le_bytes()); // imports
            put(OPTIONAL + 124, &40u32.to_le_bytes());
        }
        b
    }

    /// A folder with a mod DLL that needs a DLL of its own; `with` whether that is beside it.
    fn mod_folder(tag: &str, with: bool) -> (PathBuf, PathBuf) {
        let id = format!("{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(format!("larp-mod-{id}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let library = format!("larp-library-{id}.dll");
        let path = dir.join(format!("larp-mod-{id}.dll"));
        std::fs::write(&path, dll(Some(&library))).unwrap();
        if with {
            std::fs::write(dir.join(library), dll(None)).unwrap();
        }
        (dir, path)
    }

    fn unload(path: &Path) {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::FreeLibrary;
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a terminated path; the module this test loaded, which has no code.
        unsafe {
            let module = GetModuleHandleW(wide.as_ptr());
            assert!(!module.is_null(), "not loaded: {}", path.display());
            FreeLibrary(module);
        }
    }

    #[test]
    fn a_mod_finds_the_library_beside_it() {
        let (dir, path) = mod_folder("beside", true);
        // What went wrong: the plain search does not look in the mod's folder.
        assert_eq!(load_flagged(&path, 0), Err(ERROR_MOD_NOT_FOUND));
        assert_eq!(load_library(&path), Ok(()));
        unload(&path);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_library_that_is_nowhere_is_still_said() {
        let (dir, path) = mod_folder("missing", false);
        assert_eq!(load_library(&path), Err(ERROR_MOD_NOT_FOUND));
        std::fs::remove_dir_all(&dir).unwrap();
        // A path that is not a full one is made one: Windows refuses it with these flags (87).
        assert_eq!(load_library(Path::new("larp-no-such-mod.dll")), Err(ERROR_MOD_NOT_FOUND));
    }

    #[test]
    fn the_plain_search_comes_second_and_only_for_a_missing_file() {
        for (first, searches) in [(Ok(()), 1), (Err(ERROR_MOD_NOT_FOUND), 2), (Err(193), 1), (Err(1114), 1)] {
            let mut flags = Vec::new();
            let done = load_with(Path::new("a.dll"), |path, f| {
                assert!(path.is_absolute());
                flags.push(f);
                if flags.len() == 1 { first } else { Ok(()) }
            });
            assert_eq!(flags.len(), searches, "{first:?}");
            assert_ne!(flags[0], 0);
            assert!(flags[1..].iter().all(|&f| f == 0));
            assert_eq!(done, if searches == 2 { Ok(()) } else { first });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_one() {
        assert!(!asked(None));
        for v in ["", "0", "off", "on", "true", "2"] {
            assert!(!asked(Some(v)), "{v:?}");
        }
        assert!(asked(Some("1")));
        assert!(asked(Some(" 1\r\n")));
    }

    #[test]
    fn the_f8_log_lines_are_only_for_native_mods() {
        assert!(!f8_log_shown(None));
        assert!(!f8_log_shown(Some("0")));
        assert!(!f8_log_shown(Some("on")));
        assert!(f8_log_shown(Some("1")));
    }

    #[test]
    fn folder_order() {
        let exe = Path::new("play").join("bin");
        assert_eq!(folder(None, None, &exe), exe.join("mods"));
        assert_eq!(folder(Some("  "), None, &exe), exe.join("mods"));
        assert_eq!(folder(None, Some("b"), &exe), PathBuf::from("b"));
        assert_eq!(folder(Some(" a "), Some("b"), &exe), PathBuf::from("a"));
    }

    #[test]
    fn mod_api_mods_are_left_to_their_host() {
        assert!(loads("plain.dll", false));
        assert!(!loads("sixm.dll", true));
        assert!(loads("sixm_host.dll", true));
        assert!(loads("SIXM_HOST.DLL", true));
        assert!(!loads("host.dll", true));
        assert!(!loads("my_hostage.dll", true));
    }

    #[test]
    fn only_the_vicehook_xinput_proxy_is_recognised() {
        let marker = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        let mut vicehook = marker("ViceHookLoader.log");
        vicehook.extend_from_slice(&marker("ViceHook.dll"));
        assert!(is_vicehook_xinput_proxy(&vicehook));
        assert!(is_vicehook_xinput_proxy(&[vec![0u8; 7], vicehook.clone()].concat()));
        assert!(!is_vicehook_xinput_proxy(&marker("ViceHookLoader.log")));
        assert!(!is_vicehook_xinput_proxy(&marker("ViceHook.dll")));
        assert!(!is_vicehook_xinput_proxy(b"plain xinput proxy"));
        assert!(!is_vicehook_xinput_proxy(b""));
    }

    #[test]
    fn picks_dlls_in_name_order() {
        let names = ["zeta.DLL", "readme.txt", "_parked.dll", ".hidden.dll", "Alpha.dll", "x.dll.bak", ".dll", "beta.dll", "ALPHA.DLL"];
        assert_eq!(pick(names), ["Alpha.dll", "beta.dll", "zeta.DLL"]);
        assert!(pick(Vec::<String>::new()).is_empty());
    }
}
