//! `larp ziplogs`: bundles `play.log`, the other logs and the settings
//! files into a single `.zip` with the Windows username stripped out, for
//! bug reports. Saves are never included.
//!
//! Ported from gamingwithhomie/larp (`apps/larp/src/ziplogs.rs`,
//! GPL-3.0-or-later, main at 459db13), with the paths of the GIMZZY package
//! (`%APPDATA%\GimzzyLarp`).

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

fn sanitize_text(input: &str) -> String {
    let mut out = input.to_owned();
    if let Ok(user) = std::env::var("USERNAME") {
        if user.len() >= 2 {
            out = out.replace(&format!("C:\\Users\\{user}"), "C:\\Users\\<user>");
            out = out.replace(&format!("c:\\users\\{user}"), "c:\\users\\<user>");
            out = out.replace(&format!("C:/Users/{user}"), "C:/Users/<user>");
        }
    }
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Writes a standard uncompressed (Store) ZIP file containing `(name, bytes)` entries.
/// The text of a log or settings file whatever its encoding: UTF-16 by its
/// byte order mark (LE or BE), UTF-8 without its mark, and anything else as
/// UTF-8 with the bytes that are not UTF-8 replaced, so no file is left out of
/// the zip for its encoding. A UTF-16 file cut off after an odd byte ends in
/// U+FFFD. Source larpcity e374938e and e159c3a7, Kal0s-design.
fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], word: fn([u8; 2]) -> u16| {
        let words = rest.chunks_exact(2).map(|c| word([c[0], c[1]]));
        let mut text: String = char::decode_utf16(words).map(|c| c.unwrap_or('\u{FFFD}')).collect();
        if !rest.len().is_multiple_of(2) {
            text.push('\u{FFFD}');
        }
        text
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Adds the file at `path`, decoded and redacted, to `entries` as `zip_name`;
/// a file that cannot be read is left out. `LARP_ZIPLOGS_DECODE=0` restores
/// the old UTF-8-only read (a file that is not UTF-8 is left out).
fn add_text_file(entries: &mut Vec<(String, Vec<u8>)>, zip_name: String, path: &Path) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let text = if *ON.get_or_init(|| larp_core::switch_on("LARP_ZIPLOGS_DECODE")) {
        fs::read(path).ok().map(|bytes| decode_text(&bytes))
    } else {
        fs::read_to_string(path).ok()
    };
    if let Some(text) = text {
        entries.push((zip_name, sanitize_text(&text).into_bytes()));
    }
}

/// `LARP_ZIPLOGS_EXTRA` (on unless `0` or `off`): `*.txt` beside the logs,
/// BUILD.txt and the pipeline notes go into the zip too.
fn extra_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_ZIPLOGS_EXTRA"))
}

/// Whether a file in a logs folder goes into the zip: the logs, and with
/// `extra` the text files diagnostics leave there (`*.txt`).
fn is_log_text(path: &Path, extra: bool) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("log") || (extra && e.eq_ignore_ascii_case("txt")))
}

/// The text files the layer keeps beside its compiled pipelines (the lists
/// of pipelines drawn or compiled again), which a report needs and which are
/// in no logs folder.
const PIPELINE_NOTES: [&str; 3] = ["static-samplers.txt", "quad-pipelines.txt", "drawn-pipelines.txt"];
/// The largest of them taken: they are lists of names.
const PIPELINE_NOTE_MAX: u64 = 8 << 20;

/// The pipelines folders to look in, the one in use first.
fn pipeline_dirs(explicit: Option<&str>, cache: Option<&Path>, root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let explicit = explicit.map(str::trim).filter(|p| !p.is_empty()).map(PathBuf::from);
    for dir in explicit.into_iter().chain(cache.map(|c| c.join("pipelines"))).chain([root.join("cache").join("pipelines")]) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// Adds each of [`PIPELINE_NOTES`] from the first of `dirs` that has it, as
/// `cache/pipelines/<name>`.
fn add_pipeline_notes(entries: &mut Vec<(String, Vec<u8>)>, dirs: &[PathBuf]) {
    for name in PIPELINE_NOTES {
        let found = dirs.iter().map(|dir| dir.join(name)).find(|p| p.is_file());
        if let Some(path) = found
            && fs::metadata(&path).is_ok_and(|m| m.len() <= PIPELINE_NOTE_MAX)
        {
            add_text_file(entries, format!("cache/pipelines/{name}"), &path);
        }
    }
}

fn write_zip(dest: &Path, entries: &[(String, Vec<u8>)]) -> Result<()> {
    let mut f = File::create(dest).with_context(|| format!("creating {}", dest.display()))?;
    let mut central = Vec::new();
    let mut offset = 0u32;

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32(data);
        let size = data.len() as u32;

        // Local file header
        let mut local = Vec::with_capacity(30 + name_bytes.len());
        local.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        local.extend_from_slice(&20u16.to_le_bytes()); // version needed
        local.extend_from_slice(&0u16.to_le_bytes()); // flags
        local.extend_from_slice(&0u16.to_le_bytes()); // method = Store
        local.extend_from_slice(&0u16.to_le_bytes()); // mod time
        local.extend_from_slice(&0u16.to_le_bytes()); // mod date
        local.extend_from_slice(&crc.to_le_bytes());
        local.extend_from_slice(&size.to_le_bytes());
        local.extend_from_slice(&size.to_le_bytes());
        local.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes()); // extra len
        local.extend_from_slice(name_bytes);

        f.write_all(&local)?;
        f.write_all(data)?;

        // Central directory header
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes()); // flags
        central.extend_from_slice(&0u16.to_le_bytes()); // method = Store
        central.extend_from_slice(&0u16.to_le_bytes()); // mod time
        central.extend_from_slice(&0u16.to_le_bytes()); // mod date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);

        offset = offset.wrapping_add((local.len() + data.len()) as u32);
    }

    let cd_offset = offset;
    let cd_size = central.len() as u32;
    f.write_all(&central)?;

    // End of central directory record
    let count = entries.len() as u16;
    f.write_all(&0x0605_4B50u32.to_le_bytes())?;
    f.write_all(&0u16.to_le_bytes())?;
    f.write_all(&0u16.to_le_bytes())?;
    f.write_all(&count.to_le_bytes())?;
    f.write_all(&count.to_le_bytes())?;
    f.write_all(&cd_size.to_le_bytes())?;
    f.write_all(&cd_offset.to_le_bytes())?;
    f.write_all(&0u16.to_le_bytes())?;
    Ok(())
}

/// The folder holding `logs\` and `data\`: beside `LARP_DATA_DIR` when the
/// launcher set it, else `%APPDATA%\GimzzyLarp`.
fn home_dir() -> Option<PathBuf> {
    if let Some(d) = larp_core::config::env_path("LARP_DATA_DIR") {
        return Path::new(&d).parent().map(Path::to_path_buf);
    }
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("GimzzyLarp"))
}

/// The folders under the data folder (one per title).
fn titled_dirs(data: &Path) -> Vec<PathBuf> {
    fs::read_dir(data)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default()
}

/// The controls file the explicit variable names, else the first of the title
/// folders' `controls.ini` that is a file.
fn extra_controls(explicit: Option<PathBuf>, title_dirs: Vec<PathBuf>) -> Option<PathBuf> {
    explicit
        .into_iter()
        .chain(title_dirs.into_iter().map(|d| d.join("controls.ini")))
        .find(|p| p.is_file())
}

pub fn run() -> Result<()> {
    let exe = std::env::current_exe().context("locating larp.exe")?;
    let bin_dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let root = bin_dir.parent().unwrap_or(bin_dir);
    let home = home_dir().unwrap_or_else(|| root.to_path_buf());

    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut add_file = |zip_name: String, path: &Path| add_text_file(&mut entries, zip_name, path);

    // 1. logs\*.log (play.log among them)
    let mut seen = std::collections::HashSet::new();
    let log_dirs = [home.join("logs"), root.join("logs"), bin_dir.join("logs")];
    for dir in &log_dirs {
        if let Ok(rd) = fs::read_dir(dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_file() && is_log_text(&p, extra_on()) {
                    if let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned()) {
                        let zip_name = format!("logs/{name}");
                        if seen.insert(zip_name.clone()) {
                            add_file(zip_name, &p);
                        }
                    }
                }
            }
        }
    }

    // 1b. `LARP_ZIPLOGS_EXTRA`: the package's BUILD.txt and the pipeline notes
    // beside the compiled pipelines (larpcity 024ad179, gamingwithhomie).
    if extra_on() {
        let build = root.join("BUILD.txt");
        if build.is_file() {
            add_file("BUILD.txt".to_owned(), &build);
        }
    }

    // 2. options.ini, controls.ini and bindings.ini
    for (dir, name) in [(root, "options.ini"), (root, "controls.ini"), (bin_dir, "bindings.ini"), (bin_dir, "controls.ini")] {
        let p = dir.join(name);
        if p.is_file() {
            add_file(name.to_owned(), &p);
        }
    }

    // 2b. The controls file larp reads (`LARP_CONTROLS_INI`, else the data
    // folder's `<title>\controls.ini`) when it is not one of the above
    // (larpcity fe9cba6, BeegSchmooze). `LARP_ZIPLOGS_CONTROLS=0` skips it.
    if larp_core::switch_on("LARP_ZIPLOGS_CONTROLS") {
        let data = larp_core::config::env_path("LARP_DATA_DIR").unwrap_or_else(|| home.join("data"));
        let (explicit, title_dirs) = (larp_core::config::env_path("LARP_CONTROLS_INI"), titled_dirs(&data));
        if !(root.join("controls.ini").is_file() || bin_dir.join("controls.ini").is_file())
            && let Some(p) = extra_controls(explicit, title_dirs)
        {
            add_file("controls.ini".to_owned(), &p);
        }
    }

    // 3. data\<title>\crashes.log and settings.ini only (never the saves)
    let data_dir = larp_core::config::env_path("LARP_DATA_DIR").unwrap_or_else(|| home.join("data"));
    if let Ok(rd) = fs::read_dir(&data_dir) {
        for ent in rd.flatten() {
            let sub = ent.path();
            if sub.is_dir() {
                let title_id = sub.file_name().unwrap_or_default().to_string_lossy();
                for fname in ["crashes.log", "settings.ini"] {
                    let p = sub.join(fname);
                    if p.is_file() {
                        add_file(format!("data/{title_id}/{fname}"), &p);
                    }
                }
            }
        }
    }

    // 4. the text files beside the compiled pipelines (`LARP_ZIPLOGS_EXTRA`)
    if extra_on() {
        let cache = larp_core::Config::load().ok().map(|c| c.cache_dir);
        let explicit = std::env::var("LARP_PIPELINE_CACHE_DIR").ok();
        add_pipeline_notes(&mut entries, &pipeline_dirs(explicit.as_deref(), cache.as_deref(), root));
    }

    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let out_dir = if home.join("logs").is_dir() { home.join("logs") } else { home.clone() };
    fs::create_dir_all(&out_dir).ok();
    let zip_path = out_dir.join(format!("larp-logs-{stamp}.zip"));
    write_zip(&zip_path, &entries)?;

    for (name, _) in &entries {
        println!("in the zip: {name}");
    }
    if entries.is_empty() {
        println!("No log files found yet.");
    }
    let kb = fs::metadata(&zip_path).map_or(0, |m| m.len()).div_ceil(1024);
    println!("Logs zipped ({kb} KB, Windows username stripped): {}", zip_path.display());
    Ok(())
}

#[cfg(test)]
mod controls_tests {
    use super::extra_controls;

    #[test]
    fn the_named_controls_file_comes_first_then_a_title_folder_s() {
        let root = std::env::temp_dir().join(format!("larp-zip-controls-{}", std::process::id()));
        let title = root.join("T1");
        std::fs::create_dir_all(&title).unwrap();
        assert_eq!(extra_controls(None, vec![title.clone()]), None);
        std::fs::write(title.join("controls.ini"), "a").unwrap();
        assert_eq!(extra_controls(None, vec![title.clone()]), Some(title.join("controls.ini")));
        let named = root.join("mine.ini");
        std::fs::write(&named, "b").unwrap();
        assert_eq!(extra_controls(Some(named.clone()), vec![title]), Some(named));
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod extra_tests {
    use super::{is_log_text, pipeline_dirs};
    use std::path::{Path, PathBuf};

    #[test]
    fn text_files_beside_the_logs_go_in_only_with_the_switch() {
        assert!(is_log_text(Path::new("play.log"), false));
        assert!(!is_log_text(Path::new("stacks.TXT"), false));
        assert!(is_log_text(Path::new("stacks.TXT"), true));
        assert!(!is_log_text(Path::new("larp-logs-1.zip"), true));
    }

    #[test]
    fn the_pipelines_folder_in_use_is_looked_in_first() {
        let root = Path::new("root");
        assert_eq!(
            pipeline_dirs(Some(" elsewhere "), Some(Path::new("cache")), root),
            [PathBuf::from("elsewhere"), Path::new("cache").join("pipelines"), root.join("cache").join("pipelines")]
        );
        assert_eq!(pipeline_dirs(None, None, root), [root.join("cache").join("pipelines")]);
    }
}

#[cfg(test)]
mod encoding_tests {
    use super::decode_text;

    #[test]
    fn every_encoding_decodes() {
        let be: Vec<u8> =
            [0xFE, 0xFF].into_iter().chain("\u{e9} ok".encode_utf16().flat_map(u16::to_be_bytes)).collect();
        assert_eq!(decode_text(&be), "\u{e9} ok", "UTF-16 BE");
        assert_eq!(decode_text(&[0xFF, 0xFE, b'o', 0, b'k', 0, b'!']), "ok\u{FFFD}");
        assert_eq!(decode_text(&[0xFF, 0xFE, 0x00, 0xD8, b'a', 0]), "\u{FFFD}a");
        assert_eq!(decode_text(b"\xEF\xBB\xBFkey = 1"), "key = 1");
        assert_eq!(decode_text("plain".as_bytes()), "plain");
        assert_eq!(decode_text(b"caf\xE9 crash"), "caf\u{FFFD} crash");
    }
}
