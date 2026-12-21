//! XGameSave: the user's game saves, kept on the host under the title's
//! data directory, next to persistent local storage (`runtime::Title::
//! saves`), never in the cache. A provider is a folder per user and
//! service configuration, a container a folder in it.
//!
//! An update is all or nothing, as documented: each one writes a complete
//! new version of the container (`v<N>.new/`, unchanged blobs hard-linked
//! from the previous version), flushed to disk, and one directory rename
//! commits it (`v<N>`); the highest committed version is the container.
//! A crash leaves the old version or the new one, never a mix; leftovers
//! are removed on sight. Deleting a container renames it away first.
//!
//! Names are exact: a version's `manifest` holds the container's name, its
//! display name and the blob names (blob `i` is the file `i`), so case,
//! characters the host forbids, reserved device names and length never
//! reach a file name. Beside it, `blobs` holds the number of blob names
//! (u32 LE): a manifest that lost its tail can still parse, with fewer
//! names, and the count tells it from a whole one. Versions written before
//! the count have no `blobs` file and are read as before. A container's
//! folder is its name made safe (and shortened) plus a hash of the exact
//! name, so names differing only in case get different folders. Offline there is no cloud copy, so nothing
//! ever needs a sync.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{CString, c_char, c_void};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::xasync::{self, AsyncBlock, E_INVALIDARG};
use super::xgameruntime::{
    Guid, HRESULT, Interface, Methods, Object, S_OK, add_ref, missing, put, text,
};
use super::{storage, xuser};
use crate::runtime;

pub const PROVIDER: Guid = Guid::new(
    0x704c_3f58,
    0xe629,
    0x4cc2,
    [0xb1, 0x97, 0x30, 0x51, 0x1b, 0x99, 0x6f, 0xe2],
);
/// As the title (2026) asks for it; every slot it calls takes
/// the public API's arguments in the same order as under the provider's
/// own id (older titles).
pub const IID_2026: Guid = Guid::new(
    0x1bff_f3af,
    0xf14a,
    0x40a3,
    [0x8e, 0x35, 0x9a, 0xda, 0x90, 0x65, 0x93, 0xf9],
);

pub static OBJECT: Object = Object::new("game save", &VTABLE);
pub const INTERFACES: &[Interface] =
    &[(PROVIDER, PROVIDER, &OBJECT), (PROVIDER, IID_2026, &OBJECT)];

// The public API's error codes.
pub const INVALID_CONTAINER_NAME: HRESULT = 0x8083_0001_u32 as i32;
pub const NO_ACCESS: HRESULT = 0x8083_0002_u32 as i32;
pub const OUT_OF_LOCAL_STORAGE: HRESULT = 0x8083_0003_u32 as i32;
pub const UPDATE_TOO_BIG: HRESULT = 0x8083_0005_u32 as i32;
pub const QUOTA_EXCEEDED: HRESULT = 0x8083_0006_u32 as i32;
pub const BUFFER_TOO_SMALL: HRESULT = 0x8083_0007_u32 as i32;
pub const BLOB_NOT_FOUND: HRESULT = 0x8083_0008_u32 as i32;

/// Per user and title, as documented.
const QUOTA: u64 = 256 << 20;
/// What one update may write in all, as documented.
const MAX_UPDATE: usize = 16 << 20;
const MANIFEST: &str = "manifest";
/// The number of blob names in the version's manifest (u32 LE). Not a
/// number, so no blob file can have this name.
const BLOB_COUNT: &str = "blobs";
/// Readable part of a container's folder name, at most.
const READABLE: usize = 100;

mod writer;

/// Every save operation, so none sees another's half-made version.
static SAVES: Mutex<()> = Mutex::new(());

/// The lock of [`SAVES`] for a read, a listing, a quota query or a deletion.
/// Under `LARP_SAVE_WRITER=1` it is taken once every commit submitted before
/// this call is on disk ([`writer::SaveQueue::wait_issued`]), so the call sees
/// what it sees when commits are made at the call. Unset: the lock alone.
fn saves_lock() -> std::sync::MutexGuard<'static, ()> {
    if let Some(queue) = writer::queue() {
        queue.wait_issued();
    }
    commit_lock()
}

/// The lock of [`SAVES`] alone, for a commit ([`Update::submit`]); on the
/// writer thread it must not wait for the queue it is working off.
fn commit_lock() -> std::sync::MutexGuard<'static, ()> {
    SAVES.lock().unwrap_or_else(|e| e.into_inner())
}

/// `LARP_SAVE_WRITER` (see `xgamesave/writer.rs`, from soggybiscot 14dec,
/// mackarelghost and contributors, GPL-3.0-or-later): under `1` drains the
/// save writer's queue (every commit submitted so far is on disk, or an ERROR
/// line says how many are not), then, under `report` or `1`, the summary
/// line. Nothing when unset, `0` or `off`. Call it on every exit path before
/// the process ends; more than once is fine.
pub fn at_exit() {
    writer::at_exit();
}

/// `name` as a file name: letters, digits, `-` and `_` stay, every other
/// byte becomes `%XX`. The result never contains a dot.
fn file_name(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The name behind a file name from [`file_name`]; `None` for other files.
fn decode(file: &str) -> Option<String> {
    if file.contains('.') {
        return None;
    }
    let mut out = Vec::new();
    let mut bytes = file.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next()?, bytes.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

/// The container's folder: its name made safe, cut short, then `~` and a
/// hash of the exact name (64-bit FNV-1a, stable across builds).
fn container_dir(root: &Path, name: &str) -> PathBuf {
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    let mut readable = file_name(name);
    readable.truncate(READABLE); // ASCII only
    root.join(format!("{readable}~{hash:016x}"))
}

/// Documented: the path part (up to the last `/`) letters, digits, `_` and
/// `/`; the file part letters, digits, `_`, `.` and `-`, not empty, not
/// ending in `.`, no `..`; 256 characters at most.
fn valid_container(name: &str) -> bool {
    let (path, file) = name.rsplit_once('/').unwrap_or(("", name));
    name.len() <= 256
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'/')
        && !file.is_empty()
        && !file.ends_with('.')
        && !file.contains("..")
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// A committed version of a container.
struct Version {
    dir: PathBuf,
    /// Includes occupied newer numbers whose version could not be read.
    highest: u64,
    name: String,
    display: String,
    /// Blob names; blob `i` is the file `i`.
    blobs: Vec<String>,
}

impl Version {
    fn blob(&self, i: usize) -> PathBuf {
        self.dir.join(i.to_string())
    }

    fn sizes(&self) -> Vec<(String, u64)> {
        let size = |i| std::fs::metadata(self.blob(i)).map_or(0, |m| m.len());
        let blobs = self.blobs.iter().enumerate();
        blobs.map(|(i, n)| (n.clone(), size(i))).collect()
    }
}

/// The manifest: length-prefixed strings (u32 LE): container name, display
/// name, then each blob name.
fn manifest(name: &str, display: &str, blobs: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for s in [name, display].into_iter().chain(blobs.iter().copied()) {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }
    out
}

fn parse_manifest(bytes: &[u8]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (len, tail) = rest.split_first_chunk::<4>()?;
        let len = u32::from_le_bytes(*len) as usize;
        out.push(String::from_utf8(tail.get(..len)?.to_vec()).ok()?);
        rest = &tail[len..];
    }
    (out.len() >= 2).then_some(out)
}

fn version_number(name: &str) -> Option<u64> {
    let digits = name.strip_prefix('v')?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// VIctory's recovery rule: establish a readable version before pruning
/// any older one. A broken newer directory keeps its number, not its priority.
fn current(dir: &Path) -> std::io::Result<Option<Version>> {
    let mut committed = Vec::new();
    let mut highest = 0;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let file = entry.file_name();
        let file = file.to_string_lossy();
        if let Some(n) = version_number(&file) {
            highest = highest.max(n);
            if entry.file_type()?.is_dir() { committed.push(n); }
        } else if file.strip_suffix(".new").and_then(version_number).is_some() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    committed.sort_unstable_by(|a, b| b.cmp(a));
    for (i, number) in committed.iter().enumerate() {
        let path = dir.join(format!("v{number}"));
        let manifest = match std::fs::read(path.join(MANIFEST)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let Some(mut names) = parse_manifest(&manifest) else { continue };
        let blobs = names.split_off(2);
        let Ok([name, display]) = <[String; 2]>::try_from(names) else { continue };
        // A manifest cut at a string boundary parses with fewer blob names
        // whose files are here; the count, written before it, tells. None:
        // a version written before the count.
        match std::fs::read(path.join(BLOB_COUNT)) {
            Ok(count) if count == (blobs.len() as u32).to_le_bytes() => {}
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let expected = container_dir(Path::new(""), &name);
        if !dir.file_name().zip(expected.file_name()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)) {
            continue;
        }
        let complete = (0..blobs.len()).try_fold(true, |ok, b| -> std::io::Result<bool> {
            match std::fs::metadata(path.join(b.to_string())) {
                Ok(m) => Ok(ok && m.is_file()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(e),
            }
        })?;
        if !complete { continue; }
        for old in &committed[i + 1..] {
            let _ = std::fs::remove_dir_all(dir.join(format!("v{old}")));
        }
        return Ok(Some(Version { dir: path, highest, name, display, blobs }));
    }
    if highest == 0 { Ok(None) } else {
        Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "no complete committed save version"))
    }
}

/// The version of container `name` in `dir`; none for a missing container
/// or another name that hashes alike.
fn current_named(dir: &Path, name: &str) -> std::io::Result<Option<Version>> {
    match current(dir) {
        Ok(v) => Ok(v.filter(|v| v.name == name)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// A blob of a new version: new data, or the previous version's file.
enum Source<'a> {
    Data(&'a [u8]),
    Kept(PathBuf),
}

/// `LARP_SAVE_COPY_SPACE` (default on): room for the unlinked blob copies is
/// checked before any is written. Source: larpcity 64c7f0d3 (Altroo).
fn copy_space_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_SAVE_COPY_SPACE"))
}

/// Link unchanged blobs first. Only the ones that could not be linked need
/// room for another copy while the previous version is still committed.
fn stage_kept(
    staged: &Path,
    blobs: &[(&str, Source<'_>)],
    manifest_len: usize,
    link: impl Fn(&Path, &Path) -> std::io::Result<()>,
    free: impl FnOnce(&Path) -> Option<u64>,
) -> std::io::Result<()> {
    let mut needed = (manifest_len as u64).saturating_add(size_of::<u32>() as u64);
    let mut copies = Vec::new();
    for (i, (_, source)) in blobs.iter().enumerate() {
        match source {
            Source::Data(data) => needed = needed.saturating_add(data.len() as u64),
            Source::Kept(from) => {
                let to = staged.join(i.to_string());
                if link(from, &to).is_err() {
                    needed = needed.saturating_add(std::fs::metadata(from)?.len());
                    copies.push((from, to));
                }
            }
        }
    }
    if !copies.is_empty() && needed > free(staged).unwrap_or(0) {
        return Err(std::io::ErrorKind::StorageFull.into());
    }
    for (from, to) in copies {
        std::fs::copy(from, to)?;
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn save_copy_fallback_checks_all_unlinked_blobs_before_writing() {
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("larp-save-copy-{}-{unique}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let old = root.join("old");
    std::fs::write(&old, b"keep").unwrap();
    let blobs = [
        ("new", Source::Data(b"123")),
        ("first copy", Source::Kept(old.clone())),
        ("linked", Source::Kept(old.clone())),
        ("second copy", Source::Kept(old.clone())),
    ];
    let manifest_len = manifest("slot", "", &["new", "first copy", "linked", "second copy"]).len();
    let link = |_: &Path, to: &Path| {
        if to.ends_with("2") {
            std::fs::File::create_new(to).map(drop)
        } else {
            Err(std::io::ErrorKind::Unsupported.into())
        }
    };
    // Manifest, four-byte count, three new bytes and two copies need room.
    let needed = manifest_len as u64 + 4 + 3 + 4 + 4;
    let staged = root.join("too-small");
    std::fs::create_dir(&staged).unwrap();
    let error = stage_kept(&staged, &blobs, manifest_len, link, |_| Some(needed - 1)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::StorageFull);
    assert!(!staged.join("1").exists() && !staged.join("3").exists());
    assert_eq!(std::fs::read(&old).unwrap(), b"keep");

    let staged = root.join("fits");
    std::fs::create_dir(&staged).unwrap();
    stage_kept(&staged, &blobs, manifest_len, link, |_| Some(needed)).unwrap();
    for i in [1, 3] {
        assert_eq!(std::fs::read(staged.join(i.to_string())).unwrap(), b"keep");
    }

    let staged = root.join("unknown");
    std::fs::create_dir(&staged).unwrap();
    let error = stage_kept(&staged, &blobs, manifest_len,
        |_, _| Err(std::io::ErrorKind::CrossesDevices.into()), |_| None,
    ).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::StorageFull);
    assert!(std::fs::read_dir(&staged).unwrap().next().is_none());
    std::fs::remove_dir_all(root).unwrap();
}

/// Writes version `number` of the container in `dir` and commits it.
fn commit(
    dir: &Path,
    number: u64,
    name: &str,
    display: &str,
    blobs: &[(&str, Source<'_>)],
) -> std::io::Result<()> {
    let staged = dir.join(format!("v{number}.new"));
    if staged.exists() {
        std::fs::remove_dir_all(&staged)?;
    }
    std::fs::create_dir_all(&staged)?;
    let write = |path: PathBuf, data: &[u8]| -> std::io::Result<()> {
        let mut file = std::fs::File::create(path)?;
        file.write_all(data)?;
        file.sync_all()
    };
    let names: Vec<&str> = blobs.iter().map(|(n, _)| *n).collect();
    let manifest = manifest(name, display, &names);
    if copy_space_check() {
        stage_kept(
            &staged, blobs, manifest.len(),
            |from, to| std::fs::hard_link(from, to), |dir| Some(storage::disk_free(dir)),
        )?;
        for (i, (_, source)) in blobs.iter().enumerate() {
            if let Source::Data(data) = source {
                write(staged.join(i.to_string()), data)?;
            }
        }
    } else {
        for (i, (_, source)) in blobs.iter().enumerate() {
            let path = staged.join(i.to_string());
            match source {
                Source::Data(data) => write(path, data)?,
                // Files are never changed in place, so sharing one is safe.
                Source::Kept(from) => std::fs::hard_link(from, &path)
                    .or_else(|_| std::fs::copy(from, &path).map(drop))?,
            }
        }
    }
    write(staged.join(BLOB_COUNT), &(names.len() as u32).to_le_bytes())?;
    write(staged.join(MANIFEST), &manifest)?;
    std::fs::rename(&staged, dir.join(format!("v{number}")))?;
    Ok(())
}

/// `LARP_SAVE_RETRY` (default on, `0` or `off` restores): a save whose files
/// another process holds is tried again, both reads and commits. Source:
/// ReVIctory 330fd13 (SovietBearz0r, from MiniXS #501), GPL-3.0; read
/// retries from Shiraz 2.6.
fn save_retry_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_SAVE_RETRY"))
}

/// Tries after the first when a save finds its files held.
const SAVE_RETRIES: u32 = 8;
/// Wait between the tries: a virus scanner or the search indexer holds a file
/// for a moment, not for seconds.
const SAVE_RETRY_MS: u64 = 290;

/// Shiraz 2.6: a save file another program holds for a moment (a virus
/// scanner or the search indexer opening it as the game reads, which Windows
/// answers with a sharing or lock violation) is read again a few times, up to
/// about 0.4 s in all, before the call fails. Each retry is in the log.
const READ_RETRY_WAITS_MS: [u64; 4] = [25, 50, 100, 200];

/// Whether `error` is one a save read may be tried again after: Windows
/// holds a file it is scanning with `ERROR_SHARING_VIOLATION` (32),
/// `ERROR_LOCK_VIOLATION` (33) or `ERROR_USER_MAPPED_FILE` (1224), or the
/// read was interrupted or timed out.
fn transient_read(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(32 | 33 | 1224))
        || matches!(error.kind(), std::io::ErrorKind::Interrupted | std::io::ErrorKind::TimedOut)
}

/// Runs `io`, retrying transient read failures up to `waits_ms.len()` times.
fn retry_read_with<T>(
    operation: &str,
    waits_ms: &[u64],
    enabled: bool,
    mut sleep: impl FnMut(u64),
    mut io: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    let mut tries = 0;
    loop {
        match io() {
            Ok(value) => {
                if tries > 0 {
                    tracing::info!(
                        operation,
                        retries = tries,
                        "game save: read after retries (the file was busy)"
                    );
                }
                return Ok(value);
            }
            Err(e) if enabled && transient_read(&e) && tries < waits_ms.len() => {
                let wait = waits_ms[tries];
                tracing::info!(
                    operation,
                    error = %e,
                    attempt = tries + 1,
                    retries = waits_ms.len(),
                    "game save: a save file is busy; trying again"
                );
                sleep(wait);
                tries += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// [`retry_read_with`] with the process's switch and waits.
fn retry_read<T>(operation: &str, io: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    retry_read_with(
        operation,
        &READ_RETRY_WAITS_MS,
        save_retry_on(),
        |ms| std::thread::sleep(std::time::Duration::from_millis(ms)),
        io,
    )
}

/// Whether `error` is one a save commit may be tried again after: Windows
/// holds a file it is scanning with `ERROR_ACCESS_DENIED` (5),
/// `ERROR_SHARING_VIOLATION` (32) or `ERROR_LOCK_VIOLATION` (33). Every other
/// error (a full disk, a quota) is the save's own.
fn transient(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

/// The wait before the next try after `attempt` tries were retried (0 before
/// the first retry); `None` once the retries are used.
fn retry_wait(attempt: u32) -> Option<std::time::Duration> {
    (attempt < SAVE_RETRIES).then(|| std::time::Duration::from_millis(SAVE_RETRY_MS))
}

/// [`commit`] with the retries [`transient`] and [`retry_wait`] allow. `commit`
/// removes its staged folder first, so each try writes the whole version again.
fn commit_retried(
    dir: &Path,
    number: u64,
    name: &str,
    display: &str,
    blobs: &[(&str, Source<'_>)],
) -> std::io::Result<()> {
    let mut attempt = 0;
    loop {
        match commit(dir, number, name, display, blobs) {
            Ok(()) => return Ok(()),
            Err(e) => {
                let Some(wait) = retry_wait(attempt).filter(|_| save_retry_on() && transient(&e)) else {
                    return Err(e);
                };
                attempt += 1;
                tracing::warn!(
                    dir = %dir.display(),
                    error = %e,
                    attempt,
                    retries = SAVE_RETRIES,
                    "game save: a file is held by another process; trying again"
                );
                std::thread::sleep(wait);
            }
        }
    }
}

/// The containers under a provider's root, by exact name; containers in
/// the old one-file-per-blob layout are converted first.
fn containers(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let entries = retry_read("scan_provider", || std::fs::read_dir(root));
    for entry in entries.into_iter().flatten().flatten() {
        let path = entry.path();
        let file = entry.file_name().to_string_lossy().into_owned();
        if !path.is_dir() {
            continue;
        }
        if file.ends_with(".gone") {
            let _ = std::fs::remove_dir_all(&path);
        } else if file.contains('~') {
            if let Ok(Some(v)) = retry_read("scan_provider", || current(&path)) {
                out.push((v.name, path));
            }
        } else if let Some(name) = decode(&file)
            && let Some(dir) = migrate(root, &name, &path)
        {
            out.push((name, dir));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Moves a container of the old layout (blob files named by encoded name,
/// a `.display` file) into a committed version, then removes it.
fn migrate(root: &Path, name: &str, old: &Path) -> Option<PathBuf> {
    let dir = container_dir(root, name);
    let done = current_named(&dir, name).ok()?.is_some(); // a crash after the commit
    if !done {
        // Every blob is read or nothing is moved: a blob left out here would
        // be deleted with the old folder below, now or at a later open. What
        // cannot be read now (another program holds it) stays where it is.
        let refused = |what: &Path, e: std::io::Error| -> Option<PathBuf> {
            tracing::warn!(
                container = name,
                file = %what.display(),
                %e,
                "game save: not moved to the versioned layout yet"
            );
            None
        };
        let display = match std::fs::read_to_string(old.join(".display")) {
            Ok(display) => display,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return refused(&old.join(".display"), e),
        };
        let mut blobs: Vec<(String, Vec<u8>)> = Vec::new();
        for entry in std::fs::read_dir(old).ok()? {
            let entry = match entry {
                Ok(entry) => entry,
                Err(e) => return refused(old, e),
            };
            let Some(blob) = entry.file_name().to_str().and_then(decode) else { continue };
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            match std::fs::read(entry.path()) {
                Ok(data) => blobs.push((blob, data)),
                Err(e) => return refused(&entry.path(), e),
            }
        }
        blobs.sort();
        let sources: Vec<_> = blobs
            .iter()
            .map(|(n, d)| (n.as_str(), Source::Data(d)))
            .collect();
        commit_retried(&dir, 1, name, &display, &sources).ok()?;
    }
    std::fs::remove_dir_all(old).ok()?;
    tracing::debug!(container = name, "game save: moved to the versioned layout");
    Some(dir)
}

fn used_bytes(root: &Path) -> u64 {
    containers(root)
        .iter()
        .filter_map(|(name, dir)| retry_read("scan_provider", || current_named(dir, name)).ok().flatten())
        .map(|v| v.sizes().iter().map(|(_, size)| size).sum::<u64>())
        .sum()
}

struct Provider {
    root: PathBuf,
}
struct Container {
    name: String,
    dir: PathBuf,
}
/// (`Clone`: `LARP_SAVE_WRITER=1` queues a copy, as the title may close or
/// reuse its update once the submit call returns.)
#[derive(Clone)]
struct Update {
    name: String,
    dir: PathBuf,
    display: Option<String>,
    /// Blob writes (`Some`) and deletions (`None`), in order.
    changes: Vec<(String, Option<Vec<u8>>)>,
}

/// A handle we gave out.
fn get<'a, T>(handle: *const T) -> Option<&'a T> {
    // SAFETY: handles are boxes we created and the title has not closed.
    unsafe { handle.as_ref() }
}
fn give<T>(value: T) -> *mut T {
    Box::into_raw(Box::new(value))
}
fn take<T>(handle: *mut T) {
    if !handle.is_null() {
        // SAFETY: as in `get`; closing ends the handle.
        drop(unsafe { Box::from_raw(handle) });
    }
}

impl Provider {
    /// The provider for the only user and `config` (the service
    /// configuration id), under `saves`. An empty id names no
    /// configuration, like none: as a folder name it would be the user's
    /// folder itself, where the other configurations' folders are.
    fn open(saves: &Path, config: Option<&str>) -> Result<Provider, HRESULT> {
        let config = config.filter(|c| !c.is_empty()).unwrap_or("default");
        let root = saves
            .join(format!("{:016X}", xuser::XUID))
            .join(file_name(config));
        std::fs::create_dir_all(&root).map_err(|_| NO_ACCESS)?;
        let _saves = saves_lock();
        containers(&root); // converts old containers now
        Ok(Provider { root })
    }

    fn remaining(&self) -> u64 {
        let _saves = saves_lock();
        remaining(&self.root)
    }

    fn container(&self, name: &str) -> Container {
        Container {
            name: name.to_owned(),
            dir: container_dir(&self.root, name),
        }
    }
}

/// Quota left under a provider's root, or less if the host disk is fuller.
fn remaining(root: &Path) -> u64 {
    QUOTA
        .saturating_sub(used_bytes(root))
        .min(storage::disk_free(root))
}

/// Why an update writing `written` bytes, `replaced` of them over blobs it
/// replaces, does not fit: past the per-user quota (`used` bytes kept), or
/// past the host disk's `free` bytes, which is not the user's quota (the
/// new version is written before the old one goes, so nothing it replaces
/// counts there).
fn no_room(written: u64, replaced: u64, used: u64, free: u64) -> Option<HRESULT> {
    if written > QUOTA.saturating_sub(used) + replaced {
        Some(QUOTA_EXCEEDED)
    } else if written > free {
        Some(OUT_OF_LOCAL_STORAGE)
    } else {
        None
    }
}

fn io_error(dir: &Path, e: &std::io::Error) -> HRESULT {
    tracing::warn!(dir = %dir.display(), %e, "game save: failed");
    if e.kind() == std::io::ErrorKind::StorageFull {
        OUT_OF_LOCAL_STORAGE
    } else {
        NO_ACCESS
    }
}

impl Update {
    /// Bytes of new blob data the update hands in (`LARP_SAVE_WRITER` lines).
    fn bytes(&self) -> u64 {
        self.changes.iter().filter_map(|(_, d)| d.as_ref()).map(|d| d.len() as u64).sum()
    }

    /// Applies the update as one new version of the container.
    fn submit(&self) -> HRESULT {
        // (Not `saves_lock`: on the save writer's thread that would wait for
        // this very commit. Unset, the two are the same lock.)
        let _saves = commit_lock();
        let current = match current(&self.dir) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return io_error(&self.dir, &e),
        };
        if current.as_ref().is_some_and(|v| v.name != self.name) {
            // Another container's name hashes alike: never mix the two.
            return NO_ACCESS;
        }
        // The blobs after the update: name → new data or the kept file.
        let mut blobs: Vec<(&str, Source<'_>)> = current
            .iter()
            .flat_map(|v| {
                let kept = v.blobs.iter().enumerate();
                kept.map(|(i, n)| (n.as_str(), Source::Kept(v.blob(i))))
            })
            .collect();
        for (name, data) in &self.changes {
            blobs.retain(|(n, _)| n != name);
            if let Some(data) = data {
                blobs.push((name, Source::Data(data)));
            }
        }
        blobs.sort_by(|a, b| a.0.cmp(b.0));
        let written: usize = blobs
            .iter()
            .map(|(_, s)| match s {
                Source::Data(d) => d.len(),
                Source::Kept(_) => 0,
            })
            .sum();
        if written > MAX_UPDATE {
            return UPDATE_TOO_BIG;
        }
        let replaced: u64 = current.as_ref().map_or(0, |v| {
            let sizes = v.sizes();
            let changed = sizes.iter().filter(|(n, _)| self.changes.iter().any(|(c, _)| c == n));
            changed.map(|(_, size)| size).sum()
        });
        let root = self.dir.parent().unwrap_or(&self.dir);
        let free = storage::disk_free(root);
        if let Some(hr) = no_room(written as u64, replaced, used_bytes(root), free) {
            return hr;
        }
        let display = self.display.as_deref();
        let display = display.or(current.as_ref().map(|v| v.display.as_str()));
        let Some(number) = current.as_ref().map_or(Some(1), |v| v.highest.checked_add(1)) else { return NO_ACCESS };
        if let Err(e) = commit_retried(&self.dir, number, &self.name, display.unwrap_or(""), &blobs) {
            return io_error(&self.dir, &e);
        }
        // The old version is garbage now; a crash here leaves it for later.
        if let Some(old) = &current {
            let _ = std::fs::remove_dir_all(&old.dir);
        }
        S_OK
    }
}

#[cfg(test)]
#[test]
fn a_bad_newer_version_does_not_displace_the_last_complete_save() {
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("larp-recover-{}-{unique}", std::process::id()));
    let dir = container_dir(&root, "test");
    commit(&dir, 1, "test", "", &[("checkpoint", Source::Data(b"last good"))]).unwrap();
    std::fs::create_dir(dir.join("v2")).unwrap();
    std::fs::write(dir.join("v2/manifest"), b"torn").unwrap();
    std::fs::create_dir(dir.join("v3")).unwrap();
    std::fs::write(dir.join("v3/manifest"), manifest("test", "", &["missing"])).unwrap();
    commit(&dir, 4, "another slot", "", &[("checkpoint", Source::Data(b"wrong slot"))]).unwrap();
    std::fs::create_dir(dir.join("v09")).unwrap();
    let c = Container { dir: dir.clone(), name: "test".into() };
    assert_eq!(read(&c, None).unwrap()[0].1, b"last good");
    let update = Update { dir: dir.clone(), name: "test".into(), display: None,
        changes: vec![("checkpoint".into(), Some(b"next".to_vec()))] };
    assert_eq!(update.submit(), S_OK);
    assert!(dir.join("v5/manifest").is_file());
    assert_eq!(read(&c, None).unwrap()[0].1, b"next");
    assert!(dir.join("v09").is_dir());
    std::fs::remove_dir_all(root).unwrap();
}

/// A newer version whose manifest lost its tail (#5210) does not displace
/// the last complete save. Cut at a string boundary, the manifest still
/// parses, with fewer blob names (or none) whose files the version holds,
/// and before the count it was read as the whole save, pruning the older one.
#[cfg(test)]
#[test]
fn a_newer_version_with_a_torn_manifest_does_not_displace_the_last_complete_save() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!("larp-torn-{}-{unique}", std::process::id()));
    let full = manifest("slot", "Slot", &["a", "b", "c"]);
    let mut displaced = Vec::new();
    for cut in 0..full.len() {
        let root = base.join(cut.to_string());
        let dir = container_dir(&root, "slot");
        let old = [
            ("a", Source::Data(b"old a")),
            ("b", Source::Data(b"old b")),
            ("c", Source::Data(b"old c")),
        ];
        commit(&dir, 1, "slot", "Slot", &old).unwrap();
        let new = [
            ("a", Source::Data(b"new a")),
            ("b", Source::Data(b"new b")),
            ("c", Source::Data(b"new c")),
        ];
        commit(&dir, 2, "slot", "Slot", &new).unwrap();
        std::fs::write(dir.join("v2").join(MANIFEST), &full[..cut]).unwrap();
        let c = Container {
            dir: dir.clone(),
            name: "slot".into(),
        };
        let read = read(&c, None);
        if !dir.join("v1").is_dir()
            || read
                .as_ref()
                .map_or(true, |b| b.len() != 3 || b[0].1 != b"old a")
        {
            displaced.push(cut);
        }
    }
    let _ = std::fs::remove_dir_all(&base);
    assert_eq!(
        displaced,
        [0_usize; 0],
        "cuts of {} bytes that displaced v1",
        full.len()
    );
}

/// The count sits beside the manifest, which keeps its bytes, so a build
/// without the count still reads the saves this one writes. A version from
/// before the count (no `blobs` file) and an empty save still load; a count
/// that does not match, or was itself cut short, is skipped.
#[cfg(test)]
#[test]
fn the_blob_count_keeps_old_and_empty_saves_readable() {
    assert_eq!(
        manifest("s", "", &["ab"]),
        b"\x01\0\0\0s\0\0\0\0\x02\0\0\0ab"
    );
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("larp-count-{}-{unique}", std::process::id()));
    let names = |dir: &Path, name: &str| {
        let c = Container {
            dir: dir.to_owned(),
            name: name.into(),
        };
        read(&c, None)
            .unwrap()
            .into_iter()
            .map(|(n, d)| (n, String::from_utf8(d).unwrap()))
            .collect::<Vec<_>>()
    };

    // Written before the count.
    let dir = container_dir(&root, "old");
    commit(&dir, 1, "old", "", &[("a", Source::Data(b"kept"))]).unwrap();
    assert_eq!(
        std::fs::read(dir.join("v1").join(BLOB_COUNT)).unwrap(),
        1_u32.to_le_bytes()
    );
    std::fs::remove_file(dir.join("v1").join(BLOB_COUNT)).unwrap();
    assert_eq!(names(&dir, "old"), [("a".to_owned(), "kept".to_owned())]);

    // An empty save is a whole one.
    let dir = container_dir(&root, "empty");
    commit(&dir, 1, "empty", "", &[("a", Source::Data(b"first"))]).unwrap();
    commit(&dir, 2, "empty", "", &[]).unwrap();
    assert!(names(&dir, "empty").is_empty());
    assert!(!dir.join("v1").exists());

    // A count that does not match the manifest, or is cut short.
    for count in [&2_u32.to_le_bytes()[..], &[1, 0][..], &[][..]] {
        let dir = container_dir(&root.join(count.len().to_string()), "bad");
        commit(&dir, 1, "bad", "", &[("a", Source::Data(b"good"))]).unwrap();
        commit(&dir, 2, "bad", "", &[("a", Source::Data(b"newer"))]).unwrap();
        std::fs::write(dir.join("v2").join(BLOB_COUNT), count).unwrap();
        assert_eq!(
            names(&dir, "bad"),
            [("a".to_owned(), "good".to_owned())],
            "count {count:?}"
        );
        assert!(dir.join("v1").is_dir());
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// If a crash happens after `migrate` commits `v1` to the new folder and before
/// it removes the old one, `containers` sees both folders on the next scan and
/// must still report the container once (not double-count it in `used_bytes` or
/// emit duplicate entries during enumeration).
#[cfg(test)]
#[test]
fn crash_after_migration_commit_does_not_duplicate_container() {
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("larp-mig-dedup-{}-{unique}", std::process::id()));
    let old = root.join(file_name("slot"));
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join(file_name("a")), b"data").unwrap();
    let dir = container_dir(&root, "slot");
    commit(&dir, 1, "slot", "", &[("a", Source::Data(b"data"))]).unwrap();

    let found = containers(&root);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0], ("slot".to_owned(), dir.clone()));
    assert!(!old.exists(), "old folder should be removed during recovery");

    // Re-create the crash-after-commit state to verify `used_bytes` does not double-count.
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join(file_name("a")), b"data").unwrap();
    let used = used_bytes(&root);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(used, 4);
}

/// Deletes a container: renamed away (one step), then removed.
fn delete(root: &Path, name: &str) -> HRESULT {
    let _saves = saves_lock();
    let dir = container_dir(root, name);
    match current_named(&dir, name) {
        Ok(Some(_)) => {}
        Ok(None) => return S_OK,
        Err(e) => return io_error(&dir, &e),
    }
    let gone = dir.with_extension("gone");
    let _ = std::fs::remove_dir_all(&gone);
    if let Err(e) = std::fs::rename(&dir, &gone) {
        return io_error(&dir, &e);
    }
    let _ = std::fs::remove_dir_all(&gone);
    S_OK
}

/// Reads the named blobs (all of them for `None`) of a container.
fn read(c: &Container, names: Option<Vec<String>>) -> Result<Vec<(String, Vec<u8>)>, HRESULT> {
    let _saves = saves_lock();
    let version = retry_read("load_read_base", || current_named(&c.dir, &c.name))
        .map_err(|e| io_error(&c.dir, &e))?
        .ok_or(BLOB_NOT_FOUND)?;
    let names = names.unwrap_or_else(|| version.blobs.clone());
    names
        .into_iter()
        .map(|name| {
            let i = version.blobs.iter().position(|b| *b == name).ok_or(BLOB_NOT_FOUND)?;
            let data = if blob_size_check() {
                read_blob(&c.dir, &version.blob(i), &name)?
            } else {
                retry_read("read_blob", || std::fs::read(version.blob(i)))
                    .map_err(|e| io_error(&c.dir, &e))?
            };
            Ok((name, data))
        })
        .collect()
}

/// `LARP_SAVE_BLOB_SIZE` (default on): a blob past `u32::MAX` is refused or
/// skipped instead of being reported with a wrapped size. Source: larpcity
/// 3a8ea84f (turnip).
fn blob_size_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_SAVE_BLOB_SIZE"))
}

/// The size the API's `u32` field may carry; larger has no honest size.
fn reportable_size(size: u64) -> Option<u32> {
    u32::try_from(size).ok()
}

/// `LARP_XGAMESAVE_READ_LENGTH` (default on): reject a blob whose length
/// changes between its metadata and the end of the read, instead of handing
/// back torn or overgrown bytes. From larpcity PR 6905 (ExzoTikStyle,
/// GPL-3.0-or-later). `0`/`off` restores the old unbounded read exactly.
fn read_length_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_XGAMESAVE_READ_LENGTH"))
}

/// Reads one blob file, refusing one past `u32::MAX` from its metadata
/// before anything is allocated.
fn read_blob(dir: &Path, path: &Path, name: &str) -> Result<Vec<u8>, HRESULT> {
    if !read_length_check() {
        return read_blob_legacy(dir, path, name);
    }
    let result = retry_read("read_blob", || -> std::io::Result<Result<Vec<u8>, HRESULT>> {
        let mut file = std::fs::File::open(path)?;
        let len = file.metadata()?.len();
        #[cfg(test)]
        read_tests::resize_after_metadata(path)?;
        match read_blob_from_io(&mut file, len, dir, name) {
            Ok(data) => Ok(Ok(data)),
            Err(BlobReadError::Io(e)) => Err(e),
            Err(BlobReadError::Refused(hr)) => Ok(Err(hr)),
        }
    });
    match result {
        Ok(Ok(data)) => Ok(data),
        Ok(Err(hr)) => Err(hr),
        Err(e) => Err(io_error(dir, &e)),
    }
}

/// The pre-fix blob read, verbatim, for `LARP_XGAMESAVE_READ_LENGTH=0`.
fn read_blob_legacy(dir: &Path, file: &Path, name: &str) -> Result<Vec<u8>, HRESULT> {
    let result = retry_read("read_blob", || -> std::io::Result<Result<Vec<u8>, HRESULT>> {
        let mut f = std::fs::File::open(file)?;
        let len = f.metadata()?.len();
        if reportable_size(len).is_none() {
            tracing::warn!(dir = %dir.display(), blob = name, len, "game save: blob too large to read");
            return Ok(Err(NO_ACCESS));
        }
        let mut data = Vec::with_capacity(len as usize);
        std::io::Read::read_to_end(&mut f, &mut data)?;
        Ok(Ok(data))
    });
    match result {
        Ok(Ok(data)) => Ok(data),
        Ok(Err(hr)) => Err(hr),
        Err(e) => Err(io_error(dir, &e)),
    }
}

enum BlobReadError {
    Io(std::io::Error),
    Refused(HRESULT),
}

fn read_blob_from_io<R: std::io::Read>(
    mut reader: R,
    expected_len: u64,
    dir: &Path,
    name: &str,
) -> Result<Vec<u8>, BlobReadError> {
    use std::io::Read as _;
    use std::sync::Once;

    if reportable_size(expected_len).is_none() {
        static TOO_LARGE: Once = Once::new();
        TOO_LARGE.call_once(|| {
            tracing::warn!(
                dir = %dir.display(),
                blob = name,
                bytes = expected_len,
                "game save: blob too large to read (said once)"
            );
        });
        return Err(BlobReadError::Refused(NO_ACCESS));
    }

    // Reserve the probe byte too: appending it to a full buffer in
    // read_to_end could otherwise abort on allocation failure.
    let expected = usize::try_from(expected_len).map_err(|_| BlobReadError::Refused(NO_ACCESS))?;
    let cap = expected.checked_add(1).ok_or(BlobReadError::Refused(NO_ACCESS))?;
    let mut data = Vec::new();
    data.try_reserve_exact(cap).map_err(|e| {
        static NO_MEMORY: Once = Once::new();
        NO_MEMORY.call_once(|| {
            tracing::warn!(
                dir = %dir.display(),
                blob = name,
                bytes = cap,
                %e,
                "game save: could not reserve the blob buffer (said once)"
            );
        });
        BlobReadError::Refused(NO_ACCESS)
    })?;
    std::io::Read::by_ref(&mut reader)
        .take(expected_len.saturating_add(1))
        .read_to_end(&mut data)
        .map_err(BlobReadError::Io)?;
    if data.len() != expected {
        static RESIZED: Once = Once::new();
        RESIZED.call_once(|| {
            tracing::warn!(
                dir = %dir.display(),
                blob = name,
                expected = expected_len,
                actual = data.len(),
                "game save: blob length in bytes changed during read (said once)"
            );
        });
        return Err(BlobReadError::Refused(NO_ACCESS));
    }
    Ok(data)
}

#[cfg(test)]
fn read_blob_from<R: std::io::Read>(
    reader: R,
    expected_len: u64,
    dir: &Path,
    name: &str,
) -> Result<Vec<u8>, HRESULT> {
    read_blob_from_io(reader, expected_len, dir, name).map_err(|e| match e {
        BlobReadError::Io(e) => io_error(dir, &e),
        BlobReadError::Refused(hr) => hr,
    })
}

/// One blob as the public API lays it out: name, size, data.
const BLOB: usize = 24;

/// Blobs laid out as the title reads them: the blob array, then each name
/// (NUL-terminated) and its data, with pointers `base` plus offset.
fn layout(blobs: &[(String, Vec<u8>)], base: usize) -> Result<Vec<u8>, HRESULT> {
    let mut out = vec![0u8; blobs.len() * BLOB];
    for (i, (name, data)) in blobs.iter().enumerate() {
        let name_at = base + out.len();
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        let data_at = base + out.len();
        out.extend_from_slice(data);
        let size = if blob_size_check() {
            reportable_size(data.len() as u64).ok_or(NO_ACCESS)?
        } else {
            data.len() as u32
        };
        let entry = &mut out[i * BLOB..(i + 1) * BLOB];
        entry[..8].copy_from_slice(&name_at.to_le_bytes());
        entry[8..12].copy_from_slice(&size.to_le_bytes());
        entry[16..].copy_from_slice(&data_at.to_le_bytes());
    }
    Ok(out)
}

/// The names a title passes (`count` strings, or all blobs if null).
fn names(names: *const *const c_char, count: u32) -> Option<Vec<String>> {
    if names.is_null() {
        return None;
    }
    // SAFETY: the title passes `count` strings.
    let names = unsafe { std::slice::from_raw_parts(names, count as usize) };
    Some(names.iter().map(|&n| text(n).unwrap_or_default()).collect())
}

type This = *const Object;
type ContainerCallback = extern "system" fn(*const ContainerInfo, *mut c_void) -> bool;
type BlobCallback = extern "system" fn(*const BlobInfo, *mut c_void) -> bool;

#[repr(C)]
pub struct ContainerInfo {
    pub name: *const c_char,
    pub display_name: *const c_char,
    pub blob_count: u32,
    pub total_size: u64,
    pub last_modified: i64,
    pub needs_sync: bool,
}

#[repr(C)]
pub struct BlobInfo {
    pub name: *const c_char,
    pub size: u32,
}

/// Calls `callback` with the information of each container that passes
/// `keep` until it returns false; never under our lock (it may call us).
fn report(root: &Path, keep: impl Fn(&str) -> bool, context: *mut c_void, callback: ContainerCallback) {
    let infos: Vec<(CString, CString, u32, u64, i64)> = {
        let _saves = saves_lock();
        containers(root)
            .into_iter()
            .filter(|(name, _)| keep(name))
            .filter_map(|(name, dir)| retry_read("scan_provider", || current_named(&dir, &name)).ok().flatten())
            .map(|v| {
                let modified = std::fs::metadata(v.dir.join(MANIFEST))
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                let size = v.sizes().iter().map(|(_, s)| s).sum();
                let count = v.blobs.len() as u32;
                (cstring(&v.name), cstring(&v.display), count, size, modified)
            })
            .collect()
    };
    for (name, display, blob_count, total_size, last_modified) in &infos {
        let info = ContainerInfo {
            name: name.as_ptr(),
            display_name: display.as_ptr(),
            blob_count: *blob_count,
            total_size: *total_size,
            last_modified: *last_modified,
            needs_sync: false,
        };
        if !callback(&info, context) {
            break;
        }
    }
}

fn cstring(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

static INIT: u8 = 0;
static QUOTA_CALL: u8 = 0;
static DELETE: u8 = 0;
static READ: u8 = 0;
static SUBMIT: u8 = 0;

extern "system" fn initialize_async(
    _: This,
    _user: *const c_void,
    config: *const c_char,
    _sync_on_demand: bool,
    block: *mut AsyncBlock,
) -> HRESULT {
    let saves = runtime::title().saves();
    let result = if saves.parent().is_none_or(|p| p.as_os_str().is_empty()) {
        Err(NO_ACCESS)
    } else {
        Provider::open(&saves, text(config).as_deref()).map(|p| xasync::bytes(give(p)))
    };
    xasync::finished_with(block, (&raw const INIT).cast(), result)
}
extern "system" fn initialize_result(
    _: This,
    block: *mut AsyncBlock,
    out: *mut *mut Provider,
) -> HRESULT {
    xasync::result(block, (&raw const INIT).cast(), out)
}
extern "system" fn close_provider(_: This, provider: *mut Provider) {
    take(provider);
}

extern "system" fn quota_async(
    _: This,
    provider: *const Provider,
    block: *mut AsyncBlock,
) -> HRESULT {
    let result = get(provider)
        .ok_or(E_INVALIDARG)
        .map(|p| xasync::bytes(p.remaining() as i64));
    xasync::finished_with(block, (&raw const QUOTA_CALL).cast(), result)
}
extern "system" fn quota_result(_: This, block: *mut AsyncBlock, out: *mut i64) -> HRESULT {
    xasync::result(block, (&raw const QUOTA_CALL).cast(), out)
}

extern "system" fn delete_async(
    _: This,
    provider: *const Provider,
    name: *const c_char,
    block: *mut AsyncBlock,
) -> HRESULT {
    let hr = match (get(provider), text(name)) {
        (Some(p), Some(name)) if valid_container(&name) => delete(&p.root, &name),
        (Some(_), Some(_)) => INVALID_CONTAINER_NAME,
        _ => E_INVALIDARG,
    };
    xasync::finished(block, (&raw const DELETE).cast(), hr)
}
extern "system" fn delete_result(_: This, block: *mut AsyncBlock) -> HRESULT {
    let none = std::ptr::null_mut();
    xasync::XAsyncGetResult(block, (&raw const DELETE).cast(), 0, none, none.cast())
}

/// Reports the container if it exists; a missing one is no error, the
/// callback just does not run.
extern "system" fn container_info(
    _: This,
    provider: *const Provider,
    name: *const c_char,
    context: *mut c_void,
    callback: Option<ContainerCallback>,
) -> HRESULT {
    let (Some(p), Some(name), Some(callback)) = (get(provider), text(name), callback) else {
        return E_INVALIDARG;
    };
    if !valid_container(&name) {
        return INVALID_CONTAINER_NAME;
    }
    report(&p.root, |n| n == name, context, callback);
    S_OK
}

extern "system" fn enumerate_containers(
    _: This,
    provider: *const Provider,
    context: *mut c_void,
    callback: Option<ContainerCallback>,
) -> HRESULT {
    let (Some(p), Some(callback)) = (get(provider), callback) else {
        return E_INVALIDARG;
    };
    report(&p.root, |_| true, context, callback);
    S_OK
}

/// The container exists once an update to it is submitted.
extern "system" fn create_container(
    _: This,
    provider: *const Provider,
    name: *const c_char,
    out: *mut *mut Container,
) -> HRESULT {
    let (Some(p), Some(name)) = (get(provider), text(name)) else {
        return E_INVALIDARG;
    };
    if !valid_container(&name) {
        return INVALID_CONTAINER_NAME;
    }
    put(out, give(p.container(&name)))
}
extern "system" fn close_container(_: This, container: *mut Container) {
    take(container);
}

extern "system" fn enumerate_blobs(
    _: This,
    container: *const Container,
    prefix: *const c_char,
    context: *mut c_void,
    callback: Option<BlobCallback>,
) -> HRESULT {
    let (Some(c), Some(callback)) = (get(container), callback) else {
        return E_INVALIDARG;
    };
    let prefix = text(prefix).unwrap_or_default();
    let blobs = {
        let _saves = saves_lock();
        let version = retry_read("enumerate_blobs", || current_named(&c.dir, &c.name)).ok().flatten();
        version.map(|v| v.sizes()).unwrap_or_default()
    };
    for (name, size) in blobs.into_iter().filter(|(n, _)| n.starts_with(&prefix)) {
        let size = if blob_size_check() {
            let Some(size) = reportable_size(size) else {
                tracing::warn!(container = &c.name, blob = &name, size, "game save: blob too large to report, skipped");
                continue;
            };
            size
        } else {
            size as u32
        };
        let name = cstring(&name);
        let info = BlobInfo {
            name: name.as_ptr(),
            size,
        };
        if !callback(&info, context) {
            break;
        }
    }
    S_OK
}

extern "system" fn read_blobs(
    _: This,
    container: *const Container,
    blob_names: *const *const c_char,
    count: *mut u32,
    size: usize,
    out: *mut u8,
) -> HRESULT {
    let Some(c) = get(container) else {
        return E_INVALIDARG;
    };
    // SAFETY: the title passes its count.
    let wanted = unsafe { count.as_ref() }.copied().unwrap_or(0);
    let blobs = match read(c, names(blob_names, wanted)) {
        Ok(blobs) => blobs,
        Err(hr) => return hr,
    };
    let bytes = match layout(&blobs, out as usize) {
        Ok(bytes) => bytes,
        Err(hr) => return hr,
    };
    if out.is_null() || size < bytes.len() {
        return BUFFER_TOO_SMALL;
    }
    // SAFETY: the buffer holds `size` bytes, checked above.
    unsafe { out.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
    put(count, blobs.len() as u32)
}

/// Read at once; the result holds the layout with pointers relative to the
/// title's buffer, fixed up when the title takes it.
extern "system" fn read_async(
    _: This,
    container: *const Container,
    blob_names: *const *const c_char,
    count: u32,
    block: *mut AsyncBlock,
) -> HRESULT {
    let result = match get(container) {
        Some(c) => read(c, names(blob_names, count)).and_then(|blobs| layout(&blobs, 0)),
        None => Err(E_INVALIDARG),
    };
    xasync::finished_with(block, (&raw const READ).cast(), result)
}
extern "system" fn read_result(
    _: This,
    block: *mut AsyncBlock,
    size: usize,
    out: *mut u8,
    count: *mut u32,
) -> HRESULT {
    let mut used = 0;
    let hr = xasync::XAsyncGetResult(block, (&raw const READ).cast(), size, out.cast(), &mut used);
    // The documented error for a small buffer; the result stays for a
    // retry with a larger one.
    if hr == xasync::E_NOT_SUFFICIENT_BUFFER {
        return BUFFER_TOO_SMALL;
    }
    if hr < 0 {
        return hr;
    }
    // The first name follows the blob array, so its offset gives the count.
    let blobs = if used == 0 {
        0
    } else {
        // SAFETY: the result holds at least one blob entry.
        unsafe { out.cast::<usize>().read_unaligned() / BLOB }
    };
    for i in 0..blobs {
        for field in [0, 16] {
            // SAFETY: within the blob array just written.
            unsafe {
                let p = out.add(i * BLOB + field).cast::<usize>();
                p.write_unaligned(p.read_unaligned() + out as usize);
            }
        }
    }
    put(count, blobs as u32)
}

extern "system" fn create_update(
    _: This,
    container: *const Container,
    display: *const c_char,
    out: *mut *mut Update,
) -> HRESULT {
    let Some(c) = get(container) else {
        return E_INVALIDARG;
    };
    put(
        out,
        give(Update {
            name: c.name.clone(),
            dir: c.dir.clone(),
            display: text(display),
            changes: Vec::new(),
        }),
    )
}
extern "system" fn close_update(_: This, update: *mut Update) {
    take(update);
}

extern "system" fn write_blob(
    _: This,
    update: *mut Update,
    name: *const c_char,
    data: *const u8,
    size: usize,
) -> HRESULT {
    // SAFETY: a handle we gave out; the title does not use it concurrently.
    let (Some(update), Some(name)) = (unsafe { update.as_mut() }, text(name)) else {
        return E_INVALIDARG;
    };
    if name.is_empty() || (data.is_null() && size > 0) {
        return E_INVALIDARG;
    }
    if size > MAX_UPDATE {
        return UPDATE_TOO_BIG;
    }
    let data = if size == 0 {
        Vec::new()
    } else {
        // SAFETY: the title passes `size` bytes.
        unsafe { std::slice::from_raw_parts(data, size) }.to_vec()
    };
    update.changes.push((name, Some(data)));
    S_OK
}

extern "system" fn delete_blob(_: This, update: *mut Update, name: *const c_char) -> HRESULT {
    // SAFETY: as in `write_blob`.
    match (unsafe { update.as_mut() }, text(name)) {
        (Some(update), Some(name)) if !name.is_empty() => {
            update.changes.push((name, None));
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

extern "system" fn submit_async(_: This, update: *const Update, block: *mut AsyncBlock) -> HRESULT {
    match writer::mode() {
        // Unset, 0 or off: as before, inline on the calling title thread.
        writer::Mode::Off => {
            let hr = get(update).map_or(E_INVALIDARG, Update::submit);
            xasync::finished(block, (&raw const SUBMIT).cast(), hr)
        }
        // As before, timed.
        writer::Mode::Report => {
            let started = std::time::Instant::now();
            let update = get(update);
            let hr = update.map_or(E_INVALIDARG, Update::submit);
            if let Some(update) = update {
                let took = started.elapsed();
                writer::note_commit(took, hr, "title thread");
                writer::note_call(took, update.bytes());
            }
            xasync::finished(block, (&raw const SUBMIT).cast(), hr)
        }
        writer::Mode::On => submit_queued(update, block),
    }
}

/// `LARP_SAVE_WRITER=1`: a copy of the update is committed by the save
/// writer, after every commit submitted before it; the call stays pending
/// until its files are on disk and then completes with the commit's own
/// result, as an inline commit would. A full or closed queue, or no writer
/// thread: committed here, in its turn, and completed at once as before.
fn submit_queued(update: *const Update, block: *mut AsyncBlock) -> HRESULT {
    let identity: *const c_void = (&raw const SUBMIT).cast();
    let started = std::time::Instant::now();
    let Some(update) = get(update) else {
        return xasync::finished(block, identity, E_INVALIDARG);
    };
    let bytes = update.bytes();
    let Some(queue) = writer::queue() else {
        let hr = update.submit();
        writer::note_commit(started.elapsed(), hr, "title thread (no writer)");
        writer::note_call(started.elapsed(), bytes);
        return xasync::finished(block, identity, hr);
    };
    let update = update.clone();
    let (send, take) = std::sync::mpsc::channel::<HRESULT>();
    let pushed = queue.push(
        Box::new(move || update.submit()),
        Box::new(move |hr| {
            // The call may be gone (its begin refused): nothing to tell.
            let _ = send.send(hr);
        }),
    );
    match pushed {
        writer::Pushed::Queued(ticket) => {
            writer::note_call(started.elapsed(), bytes);
            // `finished`'s mapping: an error is the call's result, else S_OK
            // with no data.
            xasync::pending_with(block, identity, move || {
                // Its turn done, by the writer or, if the writer thread is
                // gone, made here in order.
                queue.wait_ticket(ticket);
                match take.recv_timeout(writer::ANSWER_LIMIT) {
                    Ok(hr) if hr < 0 => Err(hr),
                    Ok(_) => Ok(Vec::new()),
                    // Unanswered: only a commit lost with a killed writer
                    // (counted as turn_failures there).
                    Err(_) => {
                        tracing::error!("saves (LARP_SAVE_WRITER=1): a queued commit was not answered; the title gets NO_ACCESS");
                        Err(NO_ACCESS)
                    }
                }
            })
        }
        writer::Pushed::Inline(ticket, job) => {
            let hr = queue.run_inline(ticket, job);
            writer::note_call(started.elapsed(), bytes);
            xasync::finished(block, identity, hr)
        }
    }
}
extern "system" fn submit_result(_: This, block: *mut AsyncBlock) -> HRESULT {
    let none = std::ptr::null_mut();
    xasync::XAsyncGetResult(block, (&raw const SUBMIT).cast(), 0, none, none.cast())
}

static VTABLE: Methods<30> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),         // 0x18 initialize (blocking)
    initialize_async as *const (),     // 0x20
    initialize_result as *const (),    // 0x28
    close_provider as *const (),       // 0x30
    missing::<7> as *const (),         // 0x38 remaining quota (blocking)
    quota_async as *const (),          // 0x40
    quota_result as *const (),         // 0x48
    missing::<10> as *const (),        // 0x50 delete (blocking)
    delete_async as *const (),         // 0x58
    delete_result as *const (),        // 0x60
    container_info as *const (),       // 0x68
    enumerate_containers as *const (), // 0x70
    missing::<15> as *const (),        // 0x78 by name prefix
    create_container as *const (),     // 0x80
    close_container as *const (),      // 0x88
    missing::<18> as *const (),        // 0x90 all blob info
    enumerate_blobs as *const (),      // 0x98 by name prefix
    read_blobs as *const (),           // 0xa0
    read_async as *const (),           // 0xa8
    read_result as *const (),          // 0xb0
    create_update as *const (),        // 0xb8
    close_update as *const (),         // 0xc0
    write_blob as *const (),           // 0xc8
    delete_blob as *const (),          // 0xd0
    missing::<27> as *const (),        // 0xd8 submit (blocking)
    submit_async as *const (),         // 0xe0
    submit_result as *const (),        // 0xe8
]);

#[cfg(test)]
mod read_tests {
    use std::io::Read;
    use std::ptr::{null, null_mut};

    use super::*;

    struct Counted<'a> {
        bytes: &'a [u8],
        consumed: usize,
    }

    impl Read for Counted<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.bytes.read(buf)?;
            self.consumed += n;
            Ok(n)
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-save-readlen-{name}-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn exact_lengths_including_empty_succeed() {
        let dir = Path::new(".");
        assert_eq!(read_blob_from(&b""[..], 0, dir, "a"), Ok(vec![]));
        assert_eq!(read_blob_from(&b"abc"[..], 3, dir, "a"), Ok(b"abc".to_vec()));
    }

    #[test]
    fn truncated_blob_fails() {
        assert_eq!(read_blob_from(&b"ab"[..], 3, Path::new("."), "a"), Err(NO_ACCESS));
    }

    #[test]
    fn grown_blob_fails() {
        assert_eq!(read_blob_from(&b"a"[..], 0, Path::new("."), "a"), Err(NO_ACCESS));
        assert_eq!(read_blob_from(&b"abcd"[..], 3, Path::new("."), "a"), Err(NO_ACCESS));
    }

    #[test]
    fn growth_reads_only_one_extra_byte() {
        let mut reader = Counted { bytes: &[7; 3 + 4096], consumed: 0 };
        let result = read_blob_from(&mut reader, 3, Path::new("."), "a");
        assert_eq!(reader.consumed, 4);
        assert_eq!(result, Err(NO_ACCESS));
    }

    #[test]
    fn unreportable_size_fails_before_reading() {
        let mut reader = Counted { bytes: b"abc", consumed: 0 };
        let result = read_blob_from(&mut reader, u64::from(u32::MAX) + 1, Path::new("."), "a");
        assert_eq!(result, Err(NO_ACCESS));
        assert_eq!(reader.consumed, 0);
    }

    // Change the open file through a second handle at a deterministic point.
    // Both entry points perform the read on the calling thread.
    thread_local! {
        static RESIZE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    }

    pub(super) fn resize_after_metadata(path: &Path) -> std::io::Result<()> {
        if let Some(len) = RESIZE.take() {
            std::fs::OpenOptions::new().write(true).open(path)?.set_len(len)?;
        }
        Ok(())
    }

    #[test]
    fn legacy_read_returns_the_whole_file_regardless_of_metadata() {
        let root = scratch("legacy");
        let path = root.join("0");
        std::fs::write(&path, b"abcd").unwrap();
        assert_eq!(read_blob_legacy(&root, &path, "a"), Ok(b"abcd".to_vec()));
        std::fs::remove_dir_all(root).unwrap();
    }

    fn check_reads(case: &str, read: impl Fn(&Container, &mut u32, &mut [u8]) -> HRESULT) {
        let root = scratch(case);
        let c = Provider { root: root.clone() }.container("Slot");
        commit(&c.dir, 1, "Slot", "", &[("a", Source::Data(b"abc"))]).unwrap();
        let path = c.dir.join("v1/0");
        let mut count = 0;
        let mut out = [0; 64];
        assert_eq!(read(&c, &mut count, &mut out), S_OK);
        assert_eq!(count, 1);
        assert_eq!(&out[BLOB..BLOB + 5], b"a\0abc");

        for len in [2, 4] {
            std::fs::write(&path, b"abc").unwrap();
            RESIZE.set(Some(len));
            count = u32::MAX;
            out.fill(0xcc);
            let hr = read(&c, &mut count, &mut out);
            assert_eq!(std::fs::metadata(&path).unwrap().len(), len);
            assert_eq!(hr, NO_ACCESS, "file resized to {len} bytes");
            assert_eq!(count, u32::MAX);
            assert_eq!(out, [0xcc; 64]);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sync_read_rejects_resized_file() {
        check_reads("sync-read", |c, count, out| {
            read_blobs(null(), c, null(), count, out.len(), out.as_mut_ptr())
        });
    }

    #[test]
    fn async_result_rejects_resized_file() {
        check_reads("async-read", |c, count, out| {
            let mut block = AsyncBlock {
                queue: null(),
                context: null_mut(),
                callback: None,
                internal: [0; 4],
            };
            let name = c"a".as_ptr();
            assert_eq!(read_async(null(), c, &name, 1, &mut block), S_OK);
            read_result(null(), &mut block, out.len(), out.as_mut_ptr(), count)
        });
    }
}

#[cfg(test)]
#[test]
fn oversized_blob_is_refused_not_wrapped() {
    assert_eq!(reportable_size(4_294_967_297), None);
    assert_eq!(reportable_size(u32::MAX as u64), Some(u32::MAX));
    let out = layout(&[("a".to_string(), vec![7; 5])], 0).unwrap();
    assert_eq!(&out[8..12], &5u32.to_le_bytes());
}

#[cfg(test)]
#[test]
fn oversized_blob_read_is_refused_before_allocating() {
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("larp-bigblob-{}-{unique}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let big = dir.join("0");
    let f = std::fs::File::create(&big).unwrap();
    f.set_len(u64::from(u32::MAX) + 2).unwrap();
    drop(f);
    let small = dir.join("1");
    std::fs::write(&small, b"abc").unwrap();
    let refused = read_blob(&dir, &big, "big");
    let kept = read_blob(&dir, &small, "small");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(refused, Err(NO_ACCESS));
    assert_eq!(kept, Ok(b"abc".to_vec()));
}

#[cfg(test)]
#[test]
fn only_a_file_that_is_held_is_tried_again() {
    for code in [5, 32, 33] {
        assert!(transient(&std::io::Error::from_raw_os_error(code)), "error {code}");
    }
    // File not found, invalid parameter, disk full, handle disk full.
    for code in [2, 87, 39, 112] {
        assert!(!transient(&std::io::Error::from_raw_os_error(code)), "error {code}");
    }
    assert!(!transient(&std::io::Error::from(std::io::ErrorKind::TimedOut)));
}

#[cfg(test)]
#[test]
fn a_held_save_is_retried_eight_times_290_ms_apart() {
    for attempt in 0..SAVE_RETRIES {
        assert_eq!(retry_wait(attempt), Some(std::time::Duration::from_millis(290)), "try {attempt}");
    }
    assert_eq!(retry_wait(SAVE_RETRIES), None);
}

#[cfg(test)]
#[test]
fn a_busy_save_read_is_retried_four_times_25_50_100_200_ms_apart() {
    assert_eq!(READ_RETRY_WAITS_MS, [25, 50, 100, 200]);
    for code in [32, 33, 1224] {
        assert!(transient_read(&std::io::Error::from_raw_os_error(code)), "error {code}");
    }
    for code in [2, 5, 39, 87, 112] {
        assert!(!transient_read(&std::io::Error::from_raw_os_error(code)), "error {code}");
    }
    for kind in [std::io::ErrorKind::Interrupted, std::io::ErrorKind::TimedOut] {
        assert!(transient_read(&std::io::Error::from(kind)), "{kind:?}");
    }
    assert!(!transient_read(&std::io::Error::from(std::io::ErrorKind::NotFound)));

    let sharing = || std::io::Error::from_raw_os_error(32);
    // A file held twice, then readable: three calls, two waits.
    let mut waits = Vec::new();
    let mut calls = 0;
    let got = retry_read_with("test", &READ_RETRY_WAITS_MS, true, |ms| waits.push(ms), || {
        calls += 1;
        if calls < 3 { Err(sharing()) } else { Ok(7) }
    });
    assert_eq!(got.unwrap(), 7);
    assert_eq!(calls, 3);
    assert_eq!(waits, [25, 50]);

    // A missing file is not retried.
    let mut calls = 0;
    let got: std::io::Result<()> = retry_read_with("test", &READ_RETRY_WAITS_MS, true, |_| unreachable!(), || {
        calls += 1;
        Err(std::io::Error::from(std::io::ErrorKind::NotFound))
    });
    assert!(got.is_err());
    assert_eq!(calls, 1);

    // Still held after every retry: 1 + 4 calls, all four waits.
    let mut waits = Vec::new();
    let mut calls = 0;
    let got: std::io::Result<()> = retry_read_with("test", &READ_RETRY_WAITS_MS, true, |ms| waits.push(ms), || {
        calls += 1;
        Err(sharing())
    });
    assert!(got.is_err());
    assert_eq!(calls, 1 + READ_RETRY_WAITS_MS.len());
    assert_eq!(waits, READ_RETRY_WAITS_MS);

    // `LARP_SAVE_RETRY=0`: one try, no wait.
    let mut calls = 0;
    let got: std::io::Result<()> = retry_read_with("test", &READ_RETRY_WAITS_MS, false, |_| unreachable!(), || {
        calls += 1;
        Err(sharing())
    });
    assert!(got.is_err());
    assert_eq!(calls, 1);
}

/// `LARP_SAVE_WRITER=1` on real files (from soggybiscot 14dec): a queue of
/// its own per test, in a scratch folder under the system's temp folder.
/// `read` and `delete` here wait on the process's queue, which is off in
/// tests, so each test calls its queue's `wait_issued` where `saves_lock`
/// would.
#[cfg(test)]
mod save_writer_tests {
    use super::*;
    use std::sync::mpsc;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("larp-save-writer-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn queue(cap: u64) -> &'static writer::SaveQueue {
        let q: &'static writer::SaveQueue = Box::leak(Box::new(writer::SaveQueue::new(cap)));
        assert!(q.start());
        q
    }

    fn update(root: &Path, changes: &[(&str, &[u8])]) -> Update {
        Update {
            name: "slot".into(),
            dir: container_dir(root, "slot"),
            display: Some("Slot".into()),
            changes: changes.iter().map(|(n, d)| ((*n).to_owned(), Some(d.to_vec()))).collect(),
        }
    }

    fn slot(root: &Path) -> Container {
        Container { name: "slot".into(), dir: container_dir(root, "slot") }
    }

    fn version(c: &Container) -> u64 {
        let v = current_named(&c.dir, &c.name).unwrap().unwrap();
        let dir = v.dir.file_name().unwrap().to_string_lossy().into_owned();
        dir.strip_prefix('v').unwrap().parse().unwrap()
    }

    /// Ten queued updates commit in order; a read after the wait returns the
    /// last one's bytes, and the version is the tenth.
    #[test]
    fn queued_updates_commit_in_order_and_a_read_sees_the_last() {
        let root = scratch("order");
        let q = queue(64);
        let (send, results) = mpsc::channel();
        for i in 0..10u8 {
            let own = format!("b{i}");
            let u = update(&root, &[("data", &[i; 1000][..]), (own.as_str(), &[i][..])]);
            let send = send.clone();
            let pushed = q.push(Box::new(move || u.submit()), Box::new(move |hr: HRESULT| { let _ = send.send(hr); }));
            assert!(matches!(pushed, writer::Pushed::Queued(_)));
        }
        q.wait_issued();
        for _ in 0..10 {
            assert_eq!(results.recv().unwrap(), S_OK);
        }
        let c = slot(&root);
        let blobs = read(&c, Some(vec!["data".into()])).unwrap();
        assert_eq!(blobs, vec![("data".to_owned(), vec![9u8; 1000])]);
        let all = read(&c, None).unwrap();
        assert_eq!(all.len(), 11, "every update's own blob is kept, in order");
        assert_eq!(version(&c), 10);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Cap 1 with the writer held: the second update comes back and is
    /// committed by the caller after the first; the third is queued again.
    #[test]
    fn a_full_queue_commits_at_the_call_in_order() {
        let root = scratch("full");
        let q = queue(1);
        let (gate, opened) = mpsc::channel::<()>();
        let first = update(&root, &[("data", &b"first"[..])]);
        let pushed = q.push(
            Box::new(move || {
                opened.recv().unwrap();
                first.submit()
            }),
            Box::new(|_: HRESULT| {}),
        );
        assert!(matches!(pushed, writer::Pushed::Queued(_)));
        let second = update(&root, &[("data", &b"second"[..])]);
        let writer::Pushed::Inline(ticket, job) = q.push(Box::new(move || second.submit()), Box::new(|_: HRESULT| {})) else {
            panic!("a full queue must give the commit back");
        };
        gate.send(()).unwrap();
        assert_eq!(q.run_inline(ticket, job), S_OK);
        let third = update(&root, &[("data", &b"third"[..])]);
        assert!(matches!(q.push(Box::new(move || third.submit()), Box::new(|_: HRESULT| {})), writer::Pushed::Queued(_)));
        q.wait_issued();
        let c = slot(&root);
        assert_eq!(read(&c, None).unwrap(), vec![("data".to_owned(), b"third".to_vec())]);
        assert_eq!(version(&c), 3);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The exit's drain leaves every queued update on disk; a delete after
    /// it removes the container.
    #[test]
    fn the_drain_leaves_every_update_on_disk() {
        let root = scratch("drain");
        let q = queue(8);
        for i in 0..5u8 {
            let u = update(&root, &[("data", &[i; 64 << 10][..])]);
            assert!(matches!(q.push(Box::new(move || u.submit()), Box::new(|_: HRESULT| {})), writer::Pushed::Queued(_)));
        }
        assert_eq!(q.drain(std::time::Duration::from_secs(30)), 0);
        let c = slot(&root);
        assert_eq!(read(&c, None).unwrap(), vec![("data".to_owned(), vec![4u8; 64 << 10])]);
        assert_eq!(version(&c), 5);
        // After the drain a commit comes back and is made at the call.
        let u = update(&root, &[("data", &b"late"[..])]);
        let writer::Pushed::Inline(ticket, job) = q.push(Box::new(move || u.submit()), Box::new(|_: HRESULT| {})) else {
            panic!("a drained queue must give the commit back");
        };
        assert_eq!(q.run_inline(ticket, job), S_OK);
        assert_eq!(read(&c, None).unwrap(), vec![("data".to_owned(), b"late".to_vec())]);
        assert_eq!(delete(&root, "slot"), S_OK);
        assert_eq!(read(&c, None), Err(BLOB_NOT_FOUND));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A failed commit's result reaches the caller unchanged (here a name
    /// that hashes to another container's folder: NO_ACCESS, as inline).
    #[test]
    fn a_failed_commit_reaches_the_caller() {
        let root = scratch("fail");
        let q = queue(8);
        let ok = update(&root, &[("data", &b"x"[..])]);
        let mut other = update(&root, &[("data", &b"y"[..])]);
        other.name = "another".into(); // same folder, another name
        let (send, results) = mpsc::channel();
        for u in [ok, other] {
            let send = send.clone();
            assert!(matches!(
                q.push(Box::new(move || u.submit()), Box::new(move |hr: HRESULT| { let _ = send.send(hr); })),
                writer::Pushed::Queued(_)
            ));
        }
        assert_eq!(results.recv().unwrap(), S_OK);
        assert_eq!(results.recv().unwrap(), NO_ACCESS);
        q.wait_issued();
        assert_eq!(read(&slot(&root), None).unwrap(), vec![("data".to_owned(), b"x".to_vec())]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A queued commit owns a clone of the update: the title's handle may be
    /// closed (its box dropped and overwritten) before the writer starts, and
    /// the commit still writes the same bytes.
    #[test]
    fn a_queued_commit_owns_its_copy_after_the_title_closes_the_update() {
        let root = scratch("own");
        let q = queue(8);
        let mut handle = Box::new(update(&root, &[("checkpoint", &b"before close"[..])]));
        let copy = handle.clone();
        // Unlike the inline path, nothing behind the title's pointer is used.
        drop(std::mem::replace(&mut *handle, update(&root, &[("checkpoint", &b"not this"[..])])));
        drop(handle);
        let (send, results) = mpsc::channel();
        assert!(matches!(
            q.push(Box::new(move || copy.submit()), Box::new(move |hr: HRESULT| { let _ = send.send(hr); })),
            writer::Pushed::Queued(_)
        ));
        q.wait_issued();
        assert_eq!(results.recv().unwrap(), S_OK);
        assert_eq!(
            read(&slot(&root), None).unwrap(),
            vec![("checkpoint".to_owned(), b"before close".to_vec())]
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
