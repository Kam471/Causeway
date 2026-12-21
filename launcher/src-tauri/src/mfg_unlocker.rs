//! External MFG Unlocker DLL management for `play\bin\mfg`.
//!
//! Ported from larp-more-better v0.8.1 `launcher/apps/larp-launcher/src/mfg_unlocker.rs`
//! (GPL-3.0-or-later, 82a3657), adapted to Causeway's `play\bin` layout and without
//! LMB's settings model. The launcher only fetches, verifies, installs and removes a
//! user-chosen DLL or ZIP; the layer's `mfg_unlocker` setting still decides whether
//! the external DLL (or the built-in unlocker on another build) is allowed.

use crate::net::get_bytes;
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Cursor, ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const DIR: &str = "bin/mfg";
const NAMES: [&str; 2] = ["MFGUnlocker.dll", "winmm.dll"];
const MAX_DLL: u64 = 64 << 20;
const PICK_DLL: &str = "Choose a 64-bit winmm.dll or MFGUnlocker.dll, or a ZIP containing one";

pub const RELEASE: MfgRelease<'static> = MfgRelease {
    url: "https://github.com/dashdogy/MFG-Unlocker/releases/download/v1.7.3/MFGUnlocker-v1.7.3.zip",
    archive_sha256: "004a22747fd00aa0ea906b5d9a6f2f7ef35578631b7f3849da73cba811cd1222",
    dll_sha256: "ae31d1d40ad47c017e7a61c94b40ee828475ebc544bf4a84711c70b7fa46db7c",
};
pub const DOWNLOAD_LABEL: &str = "Download MFG-Unlocker 1.7.3";

pub trait HttpClient {
    fn get_bytes(&self, url: &str, cap: usize) -> Result<Vec<u8>>;
}

pub struct NetClient;

impl HttpClient for NetClient {
    fn get_bytes(&self, url: &str, cap: usize) -> Result<Vec<u8>> {
        get_bytes(url, cap)
    }
}

#[derive(Clone, Copy)]
pub struct MfgRelease<'a> {
    pub url: &'a str,
    pub archive_sha256: &'a str,
    pub dll_sha256: &'a str,
}

#[derive(Debug)]
pub struct DownloadedUnlocker(Vec<u8>);

impl MfgRelease<'_> {
    pub fn download(self, http: &impl HttpClient) -> Result<DownloadedUnlocker> {
        let zip = http
            .get_bytes(self.url, MAX_DLL as usize)
            .context("Could not download the MFG Unlocker. You can also locate a DLL or ZIP")?;
        ensure!(
            zip.len() as u64 <= MAX_DLL,
            "Download exceeds the 64 MiB limit"
        );
        verify_sha256(&zip, self.archive_sha256, "MFG Unlocker ZIP")?;
        let (index, data) = zip_dll(Cursor::new(zip))?;
        ensure!(index == 0, "The MFG Unlocker ZIP must contain {}", NAMES[0]);
        verify_sha256(&data, self.dll_sha256, NAMES[0])?;
        validate_dll(&data)?;
        Ok(DownloadedUnlocker(data))
    }
}

impl DownloadedUnlocker {
    /// Installs into `play\bin\mfg`; returns the canonical managed filename.
    pub fn install(self, play: &Path) -> Result<&'static str> {
        install_dll(play, 0, &self.0, None)
    }
}

fn verify_sha256(bytes: &[u8], expected: &str, label: &str) -> Result<()> {
    ensure!(
        format!("{:x}", Sha256::digest(bytes)) == expected,
        "{label} failed SHA-256 verification"
    );
    Ok(())
}

fn proxy_index(name: &str) -> Option<usize> {
    NAMES.iter().position(|dll| dll.eq_ignore_ascii_case(name))
}

fn open_picked(picked: &Path) -> Result<File> {
    let file = File::open(picked).context("Could not open the selected file")?;
    ensure!(
        file.metadata()?.is_file(),
        "Choose a regular DLL or ZIP file"
    );
    Ok(file)
}

fn read_dll(reader: impl Read, size: u64) -> Result<Vec<u8>> {
    ensure!(
        (1..=MAX_DLL).contains(&size),
        "The unlocker DLL must be between 1 byte and 64 MiB"
    );
    let mut data = Vec::new();
    reader.take(size + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 == size,
        "The unlocker DLL size differs from its declared size"
    );
    Ok(data)
}

// Minimal PE validation: DOS MZ, PE signature, machine and DLL flag. Copied
// from LMB's mods/pe.rs (v0.8.1) with the pe_off >= 0x40 header guard.
fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT, including junctions
    }
    #[cfg(not(windows))]
    {
        m.file_type().is_symlink()
    }
}

fn no_link(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(m) => ensure!(!m.file_type().is_symlink() && !linked(&m), "A link or junction is in the way"),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

fn inside_play(play: &Path, relative: &Path) -> Result<PathBuf> {
    let base = play.canonicalize().context("Could not read the play folder")?;
    let mut p = base.clone();
    for part in relative.components() {
        let Component::Normal(name) = part else {
            bail!("Invalid MFG Unlocker path");
        };
        p.push(name);
        no_link(&p)?;
    }
    if p.try_exists()? {
        ensure!(
            p.canonicalize()?.starts_with(&base),
            "MFG Unlocker path is outside the play folder"
        );
    }
    Ok(p)
}

fn validate_dll(data: &[u8]) -> Result<()> {
    ensure!(
        data.len() >= 0x40,
        "File is too small to be a Windows PE binary"
    );
    ensure!(
        &data[0..2] == b"MZ",
        "Missing DOS MZ header (not a valid Windows DLL)"
    );
    let pe_off = u32::from_le_bytes(data[0x3C..0x40].try_into().unwrap()) as usize;
    ensure!(
        pe_off >= 0x40 && pe_off.checked_add(24).is_some_and(|end| end <= data.len()),
        "Corrupt or truncated PE header offset"
    );
    ensure!(
        &data[pe_off..pe_off + 4] == b"PE\0\0",
        "Missing PE signature (not a valid Windows DLL)"
    );
    let machine = u16::from_le_bytes(data[pe_off + 4..pe_off + 6].try_into().unwrap());
    let characteristics = u16::from_le_bytes(data[pe_off + 22..pe_off + 24].try_into().unwrap());
    ensure!(
        machine != 0x014C,
        "32-bit x86 DLLs cannot load in 64-bit Causeway (need 64-bit x64 build)"
    );
    ensure!(
        machine == 0x8664,
        "Unsupported PE architecture 0x{machine:04X} (expected 64-bit x64)"
    );
    ensure!(
        characteristics & 0x2000 != 0,
        "File is a Windows executable, not a DLL/plugin"
    );
    Ok(())
}

// ZipArchive indexes entries by filename and can hide repeated identical paths.
// Count the central headers without opening their compressed data.
fn check_zip_entry_count(mut file: impl Read + Seek, mut offset: u64, count: usize) -> Result<()> {
    const CENTRAL_HEADER: &[u8; 4] = b"PK\x01\x02";
    for _ in 0..count {
        file.seek(SeekFrom::Start(offset))?;
        let mut header = [0; 46];
        file.read_exact(&mut header)?;
        ensure!(&header[..4] == CENTRAL_HEADER, "Invalid ZIP directory");
        let field_len = |at| u64::from(u16::from_le_bytes([header[at], header[at + 1]]));
        offset = offset
            .checked_add(46 + field_len(28) + field_len(30) + field_len(32))
            .context("Invalid ZIP directory")?;
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut signature = [0; 4];
    file.read_exact(&mut signature)?;
    ensure!(
        &signature != CENTRAL_HEADER,
        "Ambiguous ZIP archive: it contains duplicate entry paths"
    );
    Ok(())
}

fn zip_dll(reader: impl Read + Seek) -> Result<(usize, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(reader).context("Could not open the ZIP archive")?;
    let mut candidates = [Vec::new(), Vec::new()];
    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i)?;
        let name = entry.name();
        let mut parts = name.rsplit(['/', '\\']);
        let leaf = parts.next().unwrap_or_default();
        ensure!(
            entry.enclosed_name().is_some()
                && !name.starts_with(['/', '\\'])
                && !name.contains(':')
                && leaf != ".."
                && !parts.any(|part| part == ".."),
            "Unsafe ZIP entry path {name:?}"
        );
        ensure!(
            entry.size() <= MAX_DLL,
            "ZIP entry {name:?} exceeds the 64 MiB uncompressed limit"
        );
        if !entry.is_dir()
            && let Some(index) = proxy_index(leaf)
        {
            ensure!(!entry.is_symlink(), "ZIP entry {name:?} is a symbolic link");
            candidates[index].push(i);
        }
    }

    // Prefer the dedicated unlocker when both supported names are present.
    let Some((index, entries)) = candidates.iter().enumerate().find(|(_, v)| !v.is_empty()) else {
        bail!("{PICK_DLL}");
    };
    ensure!(
        entries.len() == 1,
        "Ambiguous ZIP archive: it contains more than one {}",
        NAMES[index]
    );
    let entry = archive.by_index(entries[0])?;
    let size = entry.size();
    let data = read_dll(entry, size)?;
    let (offset, count) = (archive.central_directory_start(), archive.len());
    check_zip_entry_count(archive.into_inner(), offset, count)?;
    Ok((index, data))
}

fn local_paths(play: &Path) -> Result<[PathBuf; 2]> {
    let dir = inside_play(play, Path::new(DIR)).context("Could not access bin\\mfg")?;
    let paths = NAMES.map(|name| dir.join(name));
    for path in &paths {
        no_link(path).with_context(|| format!("Could not access {}", path.display()))?;
        ensure!(
            !path.try_exists()? || path.is_file(),
            "{} must be a regular DLL file",
            path.display()
        );
    }
    Ok(paths)
}

/// Managed DLL names present in `play\bin\mfg`, in canonical order.
pub fn installed_mfg_unlockers(play: &Path) -> impl Iterator<Item = &'static str> {
    NAMES.into_iter().filter(|name| {
        inside_play(play, &Path::new(DIR).join(name)).is_ok_and(|path| path.is_file())
    })
}

/// The DLL path the run copy tells the layer to load, when one is installed.
pub fn active_mfg_unlocker(play: &Path) -> Option<&'static str> {
    installed_mfg_unlockers(play).next()
}

/// Install a user-supplied DLL or ZIP and return its canonical filename under `play\bin\mfg`.
pub fn install_mfg_unlocker(play: &Path, picked: &Path) -> Result<&'static str> {
    let is_zip = picked
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
    let (index, data) = if is_zip {
        zip_dll(open_picked(picked)?)?
    } else {
        let index = picked
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(proxy_index)
            .context(PICK_DLL)?;
        let file = open_picked(picked)?;
        let size = file.metadata()?.len();
        (index, read_dll(file, size)?)
    };

    validate_dll(&data)?;
    install_dll(play, index, &data, (!is_zip).then_some(picked))
}

fn unique_sibling(path: &Path, tag: &str) -> Result<PathBuf> {
    let dir = path.parent().context("Invalid MFG Unlocker folder")?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("mfg");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for i in 0..64 {
        let candidate = dir.join(format!(
            ".{name}.causeway-{tag}-{}-{nonce}-{i}",
            std::process::id()
        ));
        if !candidate.try_exists()? {
            return Ok(candidate);
        }
    }
    bail!("Could not reserve a temporary MFG Unlocker file name")
}

fn write_temp(dir: &Path, data: &[u8]) -> Result<PathBuf> {
    for _ in 0..64 {
        let path = unique_sibling(&dir.join("MFGUnlocker.dll"), "new")?;
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let result = (|| -> Result<()> {
                    file.write_all(data)?;
                    file.sync_all()?;
                    Ok(())
                })();
                if let Err(error) = result {
                    let _ = fs::remove_file(&path);
                    return Err(error.into());
                }
                return Ok(path);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    bail!("Could not stage the MFG Unlocker DLL")
}

fn install_dll(
    play: &Path,
    index: usize,
    data: &[u8],
    source: Option<&Path>,
) -> Result<&'static str> {
    let paths = local_paths(play)?;
    let dest = &paths[index];
    let dir = dest.parent().context("Invalid MFG Unlocker folder")?;
    if !dir.try_exists()? {
        fs::create_dir_all(dir).context("Could not create bin\\mfg")?;
    }
    // Revalidate after creating the directory so a raced link is refused.
    let paths = local_paths(play)?;
    let dest = &paths[index];
    let alternate = &paths[1 - index];
    let dir = dest.parent().context("Invalid MFG Unlocker folder")?;
    let same_path = match source {
        Some(path) if dest.is_file() => path.canonicalize()? == dest.canonicalize()?,
        _ => false,
    };
    let replacement = if same_path {
        None
    } else {
        Some(write_temp(dir, data)?)
    };

    let result = (|| -> Result<()> {
        mark_menu_seen(play).context("Could not update RTX40MFG-UI.ini")?;

        // Set the alternate aside before publishing so there is only one active proxy.
        let previous = if alternate.is_file() && replacement.is_some() {
            let backup = unique_sibling(alternate, "old")?;
            fs::rename(alternate, &backup)
                .with_context(|| format!("Could not remove the previous {}", NAMES[1 - index]))?;
            Some(backup)
        } else {
            None
        };

        if let Some(temp) = &replacement {
            if let Err(error) = fs::rename(temp, dest) {
                if let Some(backup) = &previous
                    && let Err(restore) = fs::rename(backup, alternate)
                {
                    // Keep the backup instead of losing the only copy.
                    let kept = backup.to_path_buf();
                    bail!(
                        "Could not install {} ({error}); restore the previous DLL from {} ({restore})",
                        NAMES[index],
                        kept.display()
                    );
                }
                return Err(error)
                    .with_context(|| format!("Could not install {}", NAMES[index]));
            }
        }
        if let Some(backup) = previous {
            let _ = fs::remove_file(backup);
        }
        if replacement.is_none() {
            delete_if_present(alternate)?;
        }
        Ok(())
    })();

    if result.is_err()
        && let Some(temp) = &replacement
    {
        let _ = fs::remove_file(temp);
    }
    result?;
    Ok(NAMES[index])
}

/* ---- RTX40MFG-UI.ini marker, preserving the file's encoding and line endings ---- */

#[derive(Clone, Copy, PartialEq, Eq)]
enum IniEnc {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Ansi,
}

fn decode_ini(bytes: &[u8]) -> Result<(String, IniEnc)> {
    if bytes.is_empty() {
        return Ok((String::new(), IniEnc::Utf8));
    }
    if bytes.starts_with(&[0xff, 0xfe]) {
        let body = &bytes[2..];
        ensure!(body.len() % 2 == 0, "Unsupported INI encoding");
        let units: Vec<u16> = body
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let text = String::from_utf16(&units).context("Unsupported INI encoding")?;
        ensure!(!text.contains('\0'), "Unsupported INI encoding");
        return Ok((text, IniEnc::Utf16Le));
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        let body = &bytes[2..];
        ensure!(body.len() % 2 == 0, "Unsupported INI encoding");
        let units: Vec<u16> = body
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        let text = String::from_utf16(&units).context("Unsupported INI encoding")?;
        ensure!(!text.contains('\0'), "Unsupported INI encoding");
        return Ok((text, IniEnc::Utf16Be));
    }
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        let text = std::str::from_utf8(&bytes[3..])
            .context("Unsupported INI encoding")?
            .to_owned();
        ensure!(!text.contains('\0'), "Unsupported INI encoding");
        return Ok((text, IniEnc::Utf8Bom));
    }
    ensure!(!bytes.contains(&0), "Unsupported INI encoding");
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok((text.to_owned(), IniEnc::Utf8)),
        Err(_) => Ok((
            bytes.iter().copied().map(char::from).collect(),
            IniEnc::Ansi,
        )),
    }
}

fn encode_ini(text: &str, enc: IniEnc) -> Result<Vec<u8>> {
    Ok(match enc {
        IniEnc::Utf8 => text.as_bytes().to_vec(),
        IniEnc::Utf8Bom => {
            let mut out = vec![0xef, 0xbb, 0xbf];
            out.extend_from_slice(text.as_bytes());
            out
        }
        IniEnc::Utf16Le => {
            let mut out = vec![0xff, 0xfe];
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }
            out
        }
        IniEnc::Utf16Be => {
            let mut out = vec![0xfe, 0xff];
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_be_bytes());
            }
            out
        }
        IniEnc::Ansi => {
            let mut out = Vec::with_capacity(text.len());
            for ch in text.chars() {
                ensure!(u32::from(ch) <= 0xff, "Unsupported INI encoding");
                out.push(ch as u8);
            }
            out
        }
    })
}

fn split_line_parts(text: &str) -> Vec<(String, String)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' || bytes[i] == b'\n' {
            let body_end = i;
            let end = if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                i + 2
            } else {
                i + 1
            };
            out.push((text[start..body_end].to_owned(), text[i..end].to_owned()));
            start = end;
            i = end;
        } else {
            i += 1;
        }
    }
    if start < text.len() {
        out.push((text[start..].to_owned(), String::new()));
    }
    out
}

fn set_overlay_marker(text: &str) -> Result<String> {
    let default = "[Overlay]\r\nFirstLaunchMenuShown=1\r\n";
    if text.is_empty() {
        return Ok(default.to_owned());
    }
    let mut lines = split_line_parts(text);
    let mut section = String::new();
    let mut overlay_header = None;
    for (i, (body, _)) in lines.iter().enumerate() {
        let trimmed = body.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed[1..trimmed.len() - 1].trim().to_ascii_lowercase();
            if section == "overlay" && overlay_header.is_none() {
                overlay_header = Some(i);
            }
            continue;
        }
        if section == "overlay"
            && let Some(eq) = body.find('=')
            && body[..eq].trim().eq_ignore_ascii_case("FirstLaunchMenuShown")
        {
            let after = &body[eq + 1..];
            let lead_len = after.len() - after.trim_start().len();
            let lead = &after[..lead_len];
            let rest = &after[lead_len..];
            let token_len = rest
                .find(|c: char| c.is_whitespace() || c == ';' || c == '#')
                .unwrap_or(rest.len());
            let suffix = &rest[token_len..];
            lines[i].0 = format!("{}{}1{}", &body[..=eq], lead, suffix);
            return Ok(lines.into_iter().map(|(b, e)| b + &e).collect());
        }
    }
    let Some(header) = overlay_header else {
        let nl = if text.contains("\r\n") { "\r\n" } else { "\r\n" };
        let mut out = text.to_owned();
        if !out.ends_with(['\r', '\n']) {
            out.push_str(nl);
        }
        out.push_str("[Overlay]");
        out.push_str(nl);
        out.push_str("FirstLaunchMenuShown=1");
        out.push_str(nl);
        return Ok(out);
    };
    let header_ending = lines[header].1.clone();
    if header_ending.is_empty() {
        let nl = if text.contains("\r\n") { "\r\n" } else { "\r\n" };
        lines[header].1 = nl.to_owned();
        lines.insert(header + 1, ("FirstLaunchMenuShown=1".to_owned(), String::new()));
    } else {
        lines.insert(
            header + 1,
            ("FirstLaunchMenuShown=1".to_owned(), header_ending),
        );
    }
    Ok(lines.into_iter().map(|(b, e)| b + &e).collect())
}

fn read_bounded(path: &Path, max: u64) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(meta.is_file(), "Not a regular file");
    let mut data = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= max, "The file is too large");
    Ok(data)
}

fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    no_link(path)?;
    let candidate = unique_sibling(path, "tmp")?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&candidate)?;
    let result = (|| -> Result<()> {
        file.write_all(data)?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    if let Err(error) = result {
        let _ = fs::remove_file(&candidate);
        return Err(error);
    }
    if fs::read(&candidate)? != data {
        let _ = fs::remove_file(&candidate);
        bail!("The staged file did not match. The file is unchanged.");
    }
    if let Err(error) = fs::rename(&candidate, path) {
        let _ = fs::remove_file(&candidate);
        return Err(error.into());
    }
    Ok(())
}

fn mark_menu_seen(play: &Path) -> Result<()> {
    let path = inside_play(play, Path::new("RTX40MFG-UI.ini"))?;
    if !path.try_exists()? {
        return atomic_write(&path, b"[Overlay]\r\nFirstLaunchMenuShown=1\r\n");
    }
    let original = read_bounded(&path, 4 << 20)?;
    if original.is_empty() {
        return atomic_write(&path, b"[Overlay]\r\nFirstLaunchMenuShown=1\r\n");
    }
    let (text, enc) = decode_ini(&original)?;
    let updated = encode_ini(&set_overlay_marker(&text)?, enc)?;
    if updated != original {
        atomic_write(&path, &updated)?;
    }
    Ok(())
}

fn delete_if_present(path: &Path) -> Result<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("Could not remove {}", path.display())),
    }
}

/// Remove the managed DLL filenames and return the names that were present.
pub fn remove_mfg_unlocker(play: &Path) -> Result<Vec<&'static str>> {
    let mut removed = Vec::new();
    for (name, path) in NAMES.into_iter().zip(local_paths(play)?) {
        if delete_if_present(&path)? {
            removed.push(name);
        }
    }
    Ok(removed)
}

/// The env assignment that tells the layer where the installed external DLL is.
/// `$bin` is defined by launch.ps1 as `play\bin`, so the path is fixed and safe.
pub fn launch_env_line(play: &Path) -> Option<String> {
    let name = active_mfg_unlocker(play)?;
    Some(format!(
        "$env:LARP_MFG_UNLOCKER = Join-Path $bin 'mfg\\{name}'  # added by Causeway (MFG Unlocker DLL)"
    ))
}

fn active_env_assignment(line: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with('#') {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    let needle = "$env:larp_mfg_unlocker";
    let Some(pos) = lower.find(needle) else {
        return false;
    };
    t[pos + needle.len()..].trim_start().starts_with('=')
}

/// Adds the external DLL path to a generated run copy (Play or shader prepare).
/// An active user-script assignment is respected and not overridden.
pub fn inject_launch_env(play: &Path, lines: &mut Vec<String>) {
    if lines.iter().any(|line| active_env_assignment(line)) {
        return;
    }
    let Some(line) = launch_env_line(play) else {
        return;
    };
    let active = |l: &String| !l.trim_start().starts_with('#');
    let at = lines
        .iter()
        .position(|l| active(l) && l.to_ascii_lowercase().contains("get-childitem env:larp_*"))
        .map(|i| i + 1)
        .or_else(|| lines.iter().position(|l| active(l) && l.trim_start().starts_with("$logs = Join-Path")))
        .or_else(|| lines.iter().position(|l| active(l) && l.trim_start().starts_with("New-Item -ItemType Directory")))
        .or_else(|| lines.iter().position(|l| active(l) && l.trim_start().starts_with("$p = Start-Process")))
        .unwrap_or(lines.len());
    lines.insert(at, line);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "causeway-mfg-{tag}-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn synthetic_pe(machine: u16, is_dll: bool, payload: &[u8]) -> Vec<u8> {
        let mut buf = vec![0u8; 0x80 + 24 + payload.len()];
        buf[0..2].copy_from_slice(b"MZ");
        buf[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        buf[0x80..0x84].copy_from_slice(b"PE\0\0");
        buf[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
        let chars: u16 = if is_dll { 0x2000 } else { 0x0002 };
        buf[0x80 + 22..0x80 + 24].copy_from_slice(&chars.to_le_bytes());
        buf[0x80 + 24..].copy_from_slice(payload);
        buf
    }

    fn archive(entries: &[(&str, &[u8])]) -> Result<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())?;
            zip.write_all(bytes)?;
        }
        Ok(zip.finish()?.into_inner())
    }

    #[test]
    fn direct_install_replaces_and_removes_only_managed_dlls() -> Result<()> {
        let d = TempDir::new("direct");
        let root = d.path();
        let src = root.join("WiNmM.DlL");
        let dst = root.join(DIR).join("winmm.dll");
        let dedicated = root.join("mfgUNLOCKER.DLL");
        let other = root.join(DIR).join("MFGUnlocker.dll");
        let first = synthetic_pe(0x8664, true, b"first");
        let second = synthetic_pe(0x8664, true, b"second");
        assert!(remove_mfg_unlocker(root)?.is_empty());
        fs::write(&src, &first)?;
        assert_eq!(install_mfg_unlocker(root, &src)?, "winmm.dll");
        assert_eq!(fs::read(&dst)?, first);
        let alias = root.join(DIR).join("same-file");
        fs::hard_link(&dst, &alias)?;
        assert_eq!(install_mfg_unlocker(root, &dst)?, "winmm.dll");
        assert_eq!(fs::read(&dst)?, first);
        fs::write(&alias, &second)?;
        assert_eq!(
            fs::read(&dst)?,
            second,
            "same path must preserve file identity"
        );
        fs::remove_file(alias)?;

        fs::write(&src, &first)?;
        install_mfg_unlocker(root, &src)?;
        assert_eq!(fs::read(&dst)?, first);
        fs::write(&dedicated, &second)?;
        assert_eq!(install_mfg_unlocker(root, &dedicated)?, "MFGUnlocker.dll");
        assert!(!dst.exists());
        assert_eq!(fs::read(&other)?, second);
        install_mfg_unlocker(root, &src)?;
        assert!(!other.exists());
        fs::write(&other, &second)?;
        fs::write(root.join("bin/winmm.dll"), b"unmanaged")?;
        fs::write(root.join(DIR).join("notes.txt"), b"unmanaged")?;
        assert_eq!(remove_mfg_unlocker(root)?, ["MFGUnlocker.dll", "winmm.dll"]);
        assert!(remove_mfg_unlocker(root)?.is_empty());
        assert!(!dst.exists() && !other.exists());
        assert_eq!(fs::read(root.join("bin/winmm.dll"))?, b"unmanaged");
        assert_eq!(fs::read(root.join(DIR).join("notes.txt"))?, b"unmanaged");
        assert_eq!(fs::read(src)?, first);
        assert_eq!(fs::read(dedicated)?, second);
        Ok(())
    }

    #[test]
    fn zip_supports_nested_names_and_prefers_the_dedicated_dll() -> Result<()> {
        let d = TempDir::new("zip");
        let path = d.path().join("release.ZIP");
        let winmm = synthetic_pe(0x8664, true, b"winmm");
        let unlocker = synthetic_pe(0x8664, true, b"unlocker");
        fs::write(&path, archive(&[("package/bin/WINMM.DLL", &winmm)])?)?;
        assert_eq!(install_mfg_unlocker(d.path(), &path)?, "winmm.dll");
        fs::write(
            &path,
            archive(&[
                ("package/bin/WINMM.DLL", &winmm),
                (r"amd64\mfgunlocker.dll", &unlocker),
            ])?,
        )?;
        assert_eq!(install_mfg_unlocker(d.path(), &path)?, "MFGUnlocker.dll");
        assert_eq!(
            fs::read(d.path().join(DIR).join("MFGUnlocker.dll"))?,
            unlocker
        );
        assert!(!d.path().join(DIR).join("winmm.dll").exists());
        Ok(())
    }

    #[test]
    fn zip_rejects_ambiguous_names_unsafe_paths_and_oversized_entries() -> Result<()> {
        let dll = synthetic_pe(0x8664, true, b"");
        let ambiguous = archive(&[
            ("a/MFGUnlocker.dll", &dll),
            ("b/mfgunlocker.DLL", &dll),
            ("winmm.dll", &dll),
        ])?;
        assert!(
            zip_dll(Cursor::new(ambiguous))
                .unwrap_err()
                .to_string()
                .contains("more than one MFGUnlocker.dll")
        );

        let mut duplicate = archive(&[("winmm.dll", &dll), ("zinmm.dll", &dll)])?;
        while let Some(at) = duplicate
            .windows(9)
            .position(|chunk| chunk == b"zinmm.dll")
        {
            duplicate[at] = b'w';
        }
        assert!(
            zip_dll(Cursor::new(duplicate))
                .unwrap_err()
                .to_string()
                .contains("duplicate entry paths")
        );

        for path in [
            "../README",
            r"dir\..\README",
            r"\README",
            "C:/README",
            "/README",
        ] {
            let bytes = archive(&[("winmm.dll", &dll), (path, b"")])?;
            assert!(
                zip_dll(Cursor::new(bytes))
                    .unwrap_err()
                    .to_string()
                    .contains("Unsafe ZIP entry"),
                "{path}"
            );
        }

        let mut oversized = archive(&[("winmm.dll", &dll)])?;
        let central = oversized
            .windows(4)
            .position(|b| b == b"PK\x01\x02")
            .unwrap();
        oversized[central + 24..central + 28]
            .copy_from_slice(&((MAX_DLL + 1) as u32).to_le_bytes());
        assert!(
            zip_dll(Cursor::new(oversized))
                .unwrap_err()
                .to_string()
                .contains("64 MiB uncompressed")
        );
        Ok(())
    }

    #[test]
    fn direct_rejects_bad_pe_and_file_sizes_without_touching_existing_proxy() -> Result<()> {
        let d = TempDir::new("badpe");
        let root = d.path();
        let path = root.join("winmm.dll");
        let good = synthetic_pe(0x8664, true, b"old");
        fs::write(&path, &good)?;
        install_mfg_unlocker(root, &path)?;
        let mut bad_offset = good.clone();
        bad_offset[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        let mut bad_magic = good.clone();
        bad_magic[0] = b'X';
        let mut too_early = good.clone();
        too_early[0x3c..0x40].copy_from_slice(&0x20u32.to_le_bytes());
        too_early[0x20..0x24].copy_from_slice(b"PE\0\0");
        too_early[0x20 + 4..0x20 + 6].copy_from_slice(&0x8664u16.to_le_bytes());
        too_early[0x20 + 22..0x20 + 24].copy_from_slice(&0x2000u16.to_le_bytes());
        for (bytes, reason) in [
            (vec![], "between 1 byte and 64 MiB"),
            (bad_magic, "Missing DOS MZ"),
            (bad_offset, "header offset"),
            (too_early, "header offset"),
            (synthetic_pe(0x014c, true, b""), "32-bit x86"),
            (synthetic_pe(0x8664, false, b""), "not a DLL"),
        ] {
            fs::write(&path, bytes)?;
            let err = install_mfg_unlocker(root, &path).unwrap_err();
            assert!(format!("{err:#}").contains(reason), "{err:#}");
        }
        let wrong = install_mfg_unlocker(root, &root.join("dxgi.dll")).unwrap_err();
        assert!(wrong.to_string().contains("winmm.dll or MFGUnlocker.dll"));
        File::create(&path)?.set_len(MAX_DLL + 1)?;
        let err = install_mfg_unlocker(root, &path).unwrap_err();
        assert!(err.to_string().contains("64 MiB"));
        assert_eq!(fs::read(root.join(DIR).join("winmm.dll"))?, good);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn linked_proxy_directory_cannot_redirect_removal_or_install() -> Result<()> {
        let d = TempDir::new("links");
        let root = d.path().join("release");
        let outside = d.path().join("outside");
        fs::create_dir_all(root.join("bin"))?;
        fs::create_dir(&outside)?;
        fs::write(outside.join("winmm.dll"), b"outside")?;
        std::os::unix::fs::symlink(&outside, root.join(DIR))?;
        let picked = d.path().join("MFGUnlocker.dll");
        fs::write(&picked, synthetic_pe(0x8664, true, b""))?;
        assert!(install_mfg_unlocker(&root, &picked).is_err());
        assert!(remove_mfg_unlocker(&root).is_err());
        assert_eq!(fs::read(outside.join("winmm.dll"))?, b"outside");
        assert!(!outside.join("MFGUnlocker.dll").exists());
        Ok(())
    }

    #[test]
    fn marker_preserves_ansi_and_utf16_settings_at_the_play_folder() -> Result<()> {
        let d = TempDir::new("marker");
        let root = d.path();
        let ini = root.join("RTX40MFG-UI.ini");
        let ansi = b"; caf\xe9\r\n[Overlay]\r\nFirstLaunchMenuShown=0\r\nOpacity=0.75\r\n[Other]\r\nKeep=1\r\n";
        let mut expected = ansi.to_vec();
        expected[ansi.windows(4).position(|b| b == b"=0\r\n").unwrap() + 1] = b'1';
        fs::write(&ini, ansi)?;
        mark_menu_seen(root)?;
        assert_eq!(fs::read(&ini)?, expected);
        let utf16 = |enabled: u8| {
            std::iter::once(0xfeff)
                .chain(
                    format!("; 日本語\r\n[Overlay]\r\nFirstLaunchMenuShown={enabled}\r\n")
                        .encode_utf16(),
                )
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        };
        fs::write(&ini, utf16(0))?;
        mark_menu_seen(root)?;
        assert_eq!(fs::read(&ini)?, utf16(1));
        Ok(())
    }

    #[test]
    fn launch_env_uses_installed_dll_and_respects_an_explicit_script_line() -> Result<()> {
        let d = TempDir::new("launch");
        let root = d.path();
        fs::create_dir_all(root.join("bin"))?;
        let mut lines = vec![
            "$bin = $PSScriptRoot".to_owned(),
            "Get-ChildItem env:LARP_* | ForEach-Object { Remove-Item \"env:$($_.Name)\" }".to_owned(),
            "$logs = Join-Path $here 'logs'".to_owned(),
        ];
        inject_launch_env(root, &mut lines);
        assert_eq!(lines.len(), 3, "nothing installed: no line");
        assert!(launch_env_line(root).is_none());

        let picked = root.join("MFGUnlocker.dll");
        fs::write(&picked, synthetic_pe(0x8664, true, b"dll"))?;
        install_mfg_unlocker(root, &picked)?;
        assert_eq!(
            installed_mfg_unlockers(root).collect::<Vec<_>>(),
            ["MFGUnlocker.dll"]
        );
        inject_launch_env(root, &mut lines);
        assert_eq!(lines.len(), 4);
        assert_eq!(
            lines[2],
            "$env:LARP_MFG_UNLOCKER = Join-Path $bin 'mfg\\MFGUnlocker.dll'  # added by Causeway (MFG Unlocker DLL)"
        );
        assert!(lines.iter().all(|l| !l.contains("LARP_MFG_UNLOCKER_SETTING")));
        inject_launch_env(root, &mut lines);
        assert_eq!(lines.len(), 4, "injection is idempotent");

        let mut explicit = vec![
            "Get-ChildItem env:LARP_* | ForEach-Object { Remove-Item \"env:$($_.Name)\" }".to_owned(),
            "$env:LARP_MFG_UNLOCKER = \"C:\\custom\\unlocker.dll\"".to_owned(),
        ];
        inject_launch_env(root, &mut explicit);
        assert_eq!(explicit.len(), 2);
        assert_eq!(explicit[1], "$env:LARP_MFG_UNLOCKER = \"C:\\custom\\unlocker.dll\"");
        Ok(())
    }

    #[test]
    fn download_rejects_either_bad_pin_or_an_invalid_dll() -> Result<()> {
        struct Mock {
            archive: Vec<u8>,
            url: String,
        }
        impl HttpClient for Mock {
            fn get_bytes(&self, url: &str, cap: usize) -> Result<Vec<u8>> {
                assert_eq!(url, self.url);
                assert_eq!(cap as u64, MAX_DLL);
                Ok(self.archive.clone())
            }
        }
        let dll = synthetic_pe(0x8664, false, b"wrong format");
        let archive = archive(&[(NAMES[0], &dll)])?;
        let mock = Mock {
            archive: archive.clone(),
            url: RELEASE.url.to_owned(),
        };
        let archive_sha256 = format!("{:x}", Sha256::digest(&mock.archive));
        let dll_sha256 = format!("{:x}", Sha256::digest(&dll));
        let sample = MfgRelease {
            url: RELEASE.url,
            archive_sha256: &archive_sha256,
            dll_sha256: &dll_sha256,
        };
        for (release, reason) in [
            (
                MfgRelease {
                    archive_sha256: "bad",
                    ..sample
                },
                "MFG Unlocker ZIP failed SHA-256",
            ),
            (
                MfgRelease {
                    dll_sha256: "bad",
                    ..sample
                },
                "MFGUnlocker.dll failed SHA-256",
            ),
            (sample, "not a DLL"),
        ] {
            let err = release.download(&mock).unwrap_err();
            assert!(format!("{err:#}").contains(reason), "{err:#}");
        }
        Ok(())
    }
}
