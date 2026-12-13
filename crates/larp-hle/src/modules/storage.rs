//! Persistent local storage: a host folder of the title's own
//! (`runtime::Title::storage`, under the data directory, never the cache)
//! with the quota its manifest declares, seen by the title as a drive
//! (`files`).
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::io;
use std::path::{Path, PathBuf};

use super::xasync::{self, AsyncBlock, E_ABORT};
use super::xgameruntime::{
    Guid, HRESULT, Interface, Methods, NOT_SUPPORTED, Object, S_OK, add_ref, missing, put,
    put_string,
};
use crate::runtime;

pub const PROVIDER: Guid = Guid::new(
    0xf4fa_f4d4,
    0x2d04,
    0x4fce,
    [0xb3, 0xe0, 0x47, 0x4a, 0x71, 0x3a, 0x3e, 0x84],
);
pub const IID: Guid = Guid::new(
    0xd294_11df,
    0x0794,
    0x4553,
    [0x8b, 0x27, 0x95, 0xfc, 0x02, 0xd0, 0xf7, 0x5d],
);

/// As the title (2026) asks for it; it calls 0x20 (path) and 0x28
/// (space) with the same arguments.
pub const IID_2026: Guid = Guid::new(
    0x41a4_e10c,
    0x5a7e,
    0x41d9,
    [0x8c, 0x37, 0x37, 0xbd, 0xe6, 0x2a, 0x07, 0xd6],
);

pub static OBJECT: Object = Object::new("persistent local storage", &VTABLE);
pub const INTERFACES: &[Interface] = &[(PROVIDER, IID, &OBJECT), (PROVIDER, IID_2026, &OBJECT)];

const E_FAIL: HRESULT = 0x8000_4005_u32 as i32;

type This = *const Object;

/// The path titles get: the root of a virtual drive over the folder. On the
/// console storage is a drive of its own, and titles rely on it: Minecraft
/// keeps only what precedes the path's last `:\` and mounts that as a
/// drive, so a host folder such as `C:\Users\..` would make it write to the
/// root of `C:`. None (the path calls fail) before the title is set.
fn folder() -> Option<String> {
    let storage = runtime::title().storage;
    if storage.as_os_str().is_empty() {
        return None;
    }
    super::files::mount(&storage).map(|letter| format!("{letter}:\\"))
}

extern "system" fn path_size(_: This, out: *mut usize) -> HRESULT {
    match folder() {
        Some(path) => put(out, path.len() + 1),
        None => NOT_SUPPORTED,
    }
}

/// A buffer too small for the path fails with `E_FAIL`, the documented
/// Xbox result (a PC gets `ERROR_INSUFFICIENT_BUFFER`).
extern "system" fn path(_: This, size: usize, buffer: *mut u8, used: *mut usize) -> HRESULT {
    match folder() {
        Some(path) if size <= path.len() => E_FAIL,
        Some(path) => put_string(&path, size, buffer, used),
        None => NOT_SUPPORTED,
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpaceInfo {
    /// Writable now.
    pub available_free: u64,
    /// Left in the quota.
    pub total_free: u64,
    pub used: u64,
    /// The quota.
    pub total: u64,
}

/// `LARP_STORAGE_USAGE_ERR` (default on): a usage that cannot be read fails
/// the space query and prompt instead of counting as zero. Source: larpcity
/// 944f5b59 (liam-mcelhaney122). `LARP_STORAGE_PROMPT_WRITABLE` (default on):
/// the prompt grants only what is writable now. Source: larpcity b86ec277.
fn usage_err() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_STORAGE_USAGE_ERR"))
}

fn prompt_writable() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_STORAGE_PROMPT_WRITABLE"))
}

/// Bytes under `dir`, or the first path that could not be read: an
/// unreadable entry must not shrink the usage and overstate the quota left.
/// An entry below `dir` that is gone when it is read counts as none.
fn used_bytes_strict(dir: &Path) -> Result<u64, (PathBuf, io::Error)> {
    let at_dir = |error| (dir.to_owned(), error);
    let gone = |error: &io::Error| error.kind() == io::ErrorKind::NotFound;
    let mut used = 0u64;
    for entry in std::fs::read_dir(dir).map_err(at_dir)? {
        let entry = entry.map_err(at_dir)?;
        let path = entry.path();
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(error) if gone(&error) => continue,
            Err(error) => return Err((path, error)),
        };
        let size = if metadata.is_dir() {
            match used_bytes_strict(&path) {
                Ok(size) => size,
                Err((failed, error)) if failed == path && gone(&error) => 0,
                Err(failed) => return Err(failed),
            }
        } else {
            metadata.len()
        };
        used = used.saturating_add(size);
    }
    Ok(used)
}

fn used_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => used_bytes(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// What the host disk under `dir` has free (unlimited if unknown).
pub(crate) fn disk_free(dir: &Path) -> u64 {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    let null = std::ptr::null_mut();
    // SAFETY: a NUL-terminated path and a valid output.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            null,
            null,
        )
    };
    if ok != 0 {
        return free;
    }
    u64::MAX
}

fn space() -> Result<SpaceInfo, HRESULT> {
    let title = runtime::title();
    let used = if usage_err() {
        used_bytes_strict(&title.storage).map_err(|(path, error)| {
            tracing::warn!(path = %path.display(), %error, "could not read persistent storage usage");
            E_FAIL
        })?
    } else {
        used_bytes(&title.storage)
    };
    let free = title.storage_bytes.saturating_sub(used);
    Ok(SpaceInfo {
        // Writable now: the quota's rest, as far as the host disk allows.
        available_free: free.min(disk_free(&title.storage)),
        total_free: free,
        used,
        total: title.storage_bytes,
    })
}

extern "system" fn space_info(_: This, out: *mut SpaceInfo) -> HRESULT {
    if !usage_err() {
        return match space() {
            Ok(info) => put(out, info),
            Err(hr) => hr,
        };
    }
    if out.is_null() {
        return xasync::E_INVALIDARG;
    }
    match space() {
        Ok(info) => put(out, info),
        Err(hr) => hr,
    }
}

/// Tells our prompts apart from other calls on the same block.
static PROMPT: u8 = 0;

/// There is nobody to ask: granted when the quota has room, else declined.
extern "system" fn prompt_for_space(_: This, bytes: u64, block: *mut AsyncBlock) -> HRESULT {
    xasync::finished(block, (&raw const PROMPT).cast(), answer(bytes, space()))
}

/// A usage that could not be read fails the prompt rather than granting it;
/// only bytes writable now are granted.
fn answer(bytes: u64, space: Result<SpaceInfo, HRESULT>) -> HRESULT {
    match space {
        Ok(info) => {
            let room = if prompt_writable() { info.available_free } else { info.total_free };
            if bytes <= room { S_OK } else { E_ABORT }
        }
        Err(hr) => hr,
    }
}

extern "system" fn prompt_result(_: This, block: *mut AsyncBlock) -> HRESULT {
    let none = std::ptr::null_mut();
    xasync::XAsyncGetResult(block, (&raw const PROMPT).cast(), 0, none, none.cast())
}

static VTABLE: Methods<8> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    path_size as *const (),        // 0x18
    path as *const (),             // 0x20
    space_info as *const (),       // 0x28
    prompt_for_space as *const (), // 0x30
    prompt_result as *const (),    // 0x38
]);

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("larp-storage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn strict_usage_sums_nested_and_reports_a_missing_root() {
        let dir = scratch("nested");
        let nested = dir.join("saves").join("slot");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(dir.join("index"), b"abc").unwrap();
        std::fs::write(nested.join("data"), b"12345").unwrap();
        assert_eq!(used_bytes_strict(&dir).unwrap(), 8);
        let missing = dir.join("missing");
        let (path, error) = used_bytes_strict(&missing).unwrap_err();
        assert_eq!(path, missing);
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_space_prompt_requires_writable_bytes_and_unreadable_usage_fails() {
        let info = SpaceInfo { available_free: 10, total_free: 100, used: 20, total: 120 };
        assert_eq!(answer(10, Ok(info)), S_OK);
        assert_eq!(answer(11, Ok(info)), E_ABORT);
        assert_eq!(answer(0, Err(E_FAIL)), E_FAIL);
    }
}
