//! The launcher creates two private directories with synthetic inputs,
//! then verifies the returned bytes on the Mac. A standalone guest uses
//! fresh directories in the Win32 temp directory instead.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use larp_core::file_probe::{
    self as protocol, ALIAS, BLOCK, LEN, LOCATIONS, Location, OUTPUT, REQUEST, STAGING,
};
use windows_sys::Win32::Foundation::{ERROR_IO_PENDING, ERROR_SHARING_VIOLATION};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, ReadFile,
};
use windows_sys::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_WRITE, FlushViewOfFile, MapViewOfFile, PAGE_READWRITE,
    UnmapViewOfFile,
};

/// Only the standalone test owns its directory. Never remove unrelated
/// files or use the launcher's data or cache directory as scratch space.
struct Scratch(PathBuf);

impl Scratch {
    fn new(location: Location) -> Result<Self> {
        for attempt in 0..64 {
            let name = format!(
                "{}{:08x}{attempt:02x}",
                protocol::PREFIX,
                std::process::id()
            );
            let path = std::env::temp_dir().join(name);
            larp_core::ensure_outside_repo(&path)?;
            match fs::create_dir(&path) {
                Ok(()) => {
                    let root = Self(path);
                    let mut file = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(root.0.join(REQUEST))?;
                    file.write_all(&location.input())?;
                    file.sync_all()?;
                    return Ok(root);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        bail!("could not allocate a temporary file test directory")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for name in [REQUEST, STAGING, OUTPUT] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

/// Use explicit offsets in reverse order. Keep the buffer and OVERLAPPED
/// alive until the one outstanding request on this handle completes.
fn read_at(file: &File, offset: u32, bytes: &mut [u8]) -> io::Result<()> {
    let mut op = OVERLAPPED::default();
    op.Anonymous.Anonymous.Offset = offset;
    let mut read = 0;
    let handle = file.as_raw_handle();
    // SAFETY: one request per handle, no event or completion routine,
    // no stack reference escapes the blocking GetOverlappedResult.
    unsafe {
        if ReadFile(
            handle,
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            std::ptr::null_mut(),
            &mut op,
        ) == 0
        {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(error);
            }
        }
        if GetOverlappedResult(handle, &op, &mut read, 1) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    if read as usize != bytes.len() {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

fn mapped_update(file: &File) -> io::Result<()> {
    // SAFETY: the exclusive staging file contains exactly LEN bytes.
    // The view starts on a 64 KiB boundary. No references to the mapped
    // bytes survive the update. Release the mapping before the rename.
    unsafe {
        let handle = CreateFileMappingW(
            file.as_raw_handle(),
            std::ptr::null(),
            PAGE_READWRITE,
            0,
            0,
            std::ptr::null(),
        );
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mapping = OwnedHandle::from_raw_handle(handle);
        let view = MapViewOfFile(
            mapping.as_raw_handle(),
            FILE_MAP_WRITE,
            0,
            BLOCK as u32,
            LEN - BLOCK,
        );
        if view.Value.is_null() {
            return Err(io::Error::last_os_error());
        }
        protocol::update(std::slice::from_raw_parts_mut(
            view.Value.cast(),
            LEN - BLOCK,
        ));
        let flush = (FlushViewOfFile(view.Value, LEN - BLOCK) == 0).then(io::Error::last_os_error);
        if UnmapViewOfFile(view) == 0 {
            return Err(io::Error::last_os_error());
        }
        if let Some(error) = flush {
            return Err(error);
        }
    }
    file.sync_all()
}

fn exchange(root: &Path, location: Location) -> Result<()> {
    ensure!(
        root.symlink_metadata()?.is_dir(),
        "invalid file probe directory"
    );
    let request = root.join(REQUEST);
    let source = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OVERLAPPED | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(root.join(ALIAS))
        .context("case-insensitive Unicode lookup")?;
    let metadata = source.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() == LEN as u64,
        "unexpected file probe input"
    );
    let conflict = OpenOptions::new().write(true).open(&request);
    ensure!(
        conflict.err().and_then(|e| e.raw_os_error()) == Some(ERROR_SHARING_VIOLATION as i32),
        "exclusive writer was not denied with a sharing violation"
    );
    let mut bytes = vec![0; LEN];
    let split = BLOCK - 3;
    read_at(&source, split as u32, &mut bytes[split..]).context("overlapped tail read")?;
    read_at(&source, 0, &mut bytes[..split]).context("overlapped initial read")?;
    ensure!(
        bytes == location.input(),
        "file probe input differs from the selected folder"
    );
    drop(source);

    let staging = root.join(STAGING);
    let output = root.join(OUTPUT);
    // Both names are new. The rename replaces only our own placeholder.
    let create = |path: &Path| {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(path)
    };
    {
        let mut file = create(&staging).context("create guest staging file")?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        mapped_update(&file).context("mapped write and flush")?;
    }
    create(&output)?.write_all(b"pending")?;
    fs::rename(&staging, &output).context("replace the guest placeholder")?;
    ensure!(
        !staging.try_exists()?,
        "staging name still present after replacement"
    );
    bytes.clear();
    File::open(&output)?
        .take(LEN as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes == location.expected(), "guest readback did not match");
    Ok(())
}

fn from_host(location: Location) -> Result<PathBuf> {
    let name = std::env::var(location.scope()).context("missing test directory name")?;
    ensure!(protocol::valid_scope(&name), "invalid test directory name");
    let base = PathBuf::from(
        std::env::var_os(location.directory()).context("missing guest data or cache path")?,
    );
    ensure!(base.is_absolute(), "expected an absolute guest location");
    let path = base.join(name);
    larp_core::ensure_outside_repo(&path)?;
    Ok(path)
}

pub(super) fn run() -> Result<()> {
    let host = LOCATIONS
        .iter()
        .any(|location| std::env::var_os(location.scope()).is_some());
    for location in LOCATIONS {
        if host {
            exchange(&from_host(location)?, location)
        } else {
            let scratch = Scratch::new(location)?;
            exchange(&scratch.0, location)
        }
        .with_context(|| format!("{location:?} file probe"))?;
    }
    println!(
        "Files: two Unicode paths, sharing, overlapped reads, mapped writes and replacements matched ({LEN} bytes each, host {host})."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_exchange_requires_the_correct_input_and_fresh_outputs() {
        let temp = Scratch::new(Location::Data).unwrap();
        assert!(exchange(&temp.0, Location::Cache).is_err());
        assert!(!temp.0.join(STAGING).exists());
        exchange(&temp.0, Location::Data).unwrap();
        assert!(exchange(&temp.0, Location::Data).is_err());
        assert_eq!(
            fs::read(temp.0.join(REQUEST)).unwrap(),
            Location::Data.input()
        );
        assert_eq!(
            fs::read(temp.0.join(OUTPUT)).unwrap(),
            Location::Data.expected()
        );
    }
}
