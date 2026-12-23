//! Descriptor-relative traversal keeps copied files under the selected save
//! root. Do not follow links, open device nodes or block on a named pipe.
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, mkdirat, open, openat, statat, unlinkat};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

fn read_flags() -> OFlags {
    OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK
}

pub(super) fn root(path: &Path) -> Result<File> {
    Ok(open(path, read_flags() | OFlags::DIRECTORY, Mode::empty())?.into())
}

pub(super) fn directory(parent: &File, name: &OsStr) -> Result<Option<File>> {
    match openat(
        parent,
        name,
        read_flags() | OFlags::DIRECTORY,
        Mode::empty(),
    ) {
        Err(Errno::NOENT) => Ok(None),
        result => Ok(Some(
            result
                .context("Expected a real save folder without links")?
                .into(),
        )),
    }
}

pub(super) fn require(parent: &File, name: &str) -> Result<File> {
    directory(parent, name.as_ref())?.context("Save folder is missing. Refresh the list.")
}

pub(super) fn create(parent: &File, name: &OsStr) -> Result<File> {
    mkdirat(parent, name, Mode::RWXU)?;
    directory(parent, name)?.context("New save folder disappeared")
}

pub(super) fn names(parent: &File) -> Result<Vec<OsString>> {
    let mut names = Vec::new();
    for entry in Dir::read_from(parent)? {
        let entry = entry?;
        let bytes = entry.file_name().to_bytes();
        if !matches!(bytes, b"." | b"..") {
            names.push(OsString::from_vec(bytes.to_vec()));
        }
    }
    names.sort_unstable();
    Ok(names)
}

fn kind(parent: &File, name: &OsStr) -> Result<FileType> {
    let stat = statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
    Ok(FileType::from_raw_mode(stat.st_mode))
}

/// Delete one backup tree without following links or removing sockets,
/// pipes or device nodes. A partly deleted tree stays in place for Finder.
pub(super) fn remove_all(parent: &File, name: &OsStr) -> Result<()> {
    // Check the whole tree before unlinking anything so an unsupported entry
    // leaves the backup intact for Finder.
    fn inspect(folder: &File, depth: usize) -> Result<()> {
        ensure!(depth <= 64, "Backup folders are nested too deeply.");
        for name in names(folder)? {
            let entry = kind(folder, &name)?;
            if entry.is_dir() {
                let child = directory(folder, &name)?.context("Backup folder disappeared")?;
                inspect(&child, depth + 1)?;
            } else if !entry.is_file() {
                anyhow::bail!("Backup contains a link or special file. Remove it in Finder instead.");
            }
        }
        Ok(())
    }
    fn clear(folder: &File, depth: usize) -> Result<()> {
        ensure!(depth <= 64, "Backup folders are nested too deeply.");
        for name in names(folder)? {
            let entry = kind(folder, &name)?;
            if entry.is_dir() {
                let child = directory(folder, &name)?.context("Backup folder disappeared")?;
                clear(&child, depth + 1)?;
                drop(child);
                unlinkat(folder, name.as_os_str(), AtFlags::REMOVEDIR)?;
            } else {
                unlinkat(folder, name.as_os_str(), AtFlags::empty())?;
            }
        }
        Ok(())
    }
    ensure!(
        kind(parent, name)?.is_dir(),
        "Expected a real backup folder without links."
    );
    let folder = directory(parent, name)?.context("Backup folder disappeared. Refresh the list.")?;
    inspect(&folder, 0)?;
    clear(&folder, 0)?;
    folder.sync_all()?;
    drop(folder);
    unlinkat(parent, name, AtFlags::REMOVEDIR)?;
    parent.sync_all()?;
    Ok(())
}

pub(super) fn read_file(parent: &File, name: &OsStr) -> Result<File> {
    ensure!(
        kind(parent, name)?.is_file(),
        "Save contains a link or special file."
    );
    let file = File::from(openat(parent, name, read_flags(), Mode::empty())?);
    ensure!(
        file.metadata()?.is_file(),
        "Save file changed during the copy."
    );
    Ok(file)
}

pub(super) fn new_file(parent: &File, name: &OsStr) -> Result<File> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    Ok(openat(parent, name, flags, Mode::RUSR | Mode::WUSR)?.into())
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Contents {
    pub files: u64,
    pub bytes: u64,
    sha256: String,
}

#[derive(Default)]
struct Walk {
    hash: Sha256,
    files: u64,
    bytes: u64,
    // The guest can hard-link unchanged blobs between save versions.
    // Allow links only if every name is accounted for inside this save.
    links: HashMap<(u64, u64), (u64, u64)>,
    buffer: Vec<u8>,
}

impl Walk {
    fn visit(&mut self, from: &File, to: Option<&File>, depth: usize) -> Result<()> {
        ensure!(depth <= 64, "Save folders are nested too deeply.");
        let entries = names(from)?;
        for name in entries {
            let entry = kind(from, &name)?;
            // Finder can add a view preference after a successful backup.
            if name == ".DS_Store" && entry.is_file() {
                continue;
            }
            self.hash.update((name.len() as u64).to_le_bytes());
            self.hash.update(name.as_bytes());
            if entry.is_dir() {
                self.hash.update(b"d");
                let folder = directory(from, &name)?.context("Save folder disappeared")?;
                let target = to.map(|parent| create(parent, &name)).transpose()?;
                self.visit(&folder, target.as_ref(), depth + 1)?;
            } else {
                self.hash.update(b"f");
                let mut input = read_file(from, &name)?;
                let meta = input.metadata()?;
                if meta.nlink() != 1 {
                    let links = self
                        .links
                        .entry((meta.dev(), meta.ino()))
                        .or_insert((0, meta.nlink()));
                    links.0 += 1;
                }
                self.hash.update(meta.len().to_le_bytes());
                let mut output = to.map(|parent| new_file(parent, &name)).transpose()?;
                let mut remaining = meta.len();
                while remaining > 0 {
                    let take = remaining.min(self.buffer.len() as u64) as usize;
                    let chunk = &mut self.buffer[..take];
                    input.read_exact(chunk)?;
                    self.hash.update(&*chunk);
                    if let Some(file) = output.as_mut() {
                        file.write_all(chunk)?;
                    }
                    remaining -= take as u64;
                }
                ensure!(input.read(&mut [0])? == 0, "A save changed while reading.");
                if let Some(file) = output {
                    file.sync_all()?;
                }
                self.bytes += meta.len();
                self.files += 1;
            }
        }
        self.hash.update(0u64.to_le_bytes()); // End of this directory.
        if let Some(folder) = to {
            folder.sync_all()?;
        }
        Ok(())
    }
}

pub(super) fn scan(from: &File, to: Option<&File>, slot: &str) -> Result<Contents> {
    let mut walk = Walk {
        buffer: vec![0; 65536],
        ..Walk::default()
    };
    walk.hash.update(slot.as_bytes());
    walk.visit(from, to, 0)?;
    ensure!(
        walk.links.values().all(|(found, total)| found == total),
        "A save file has links outside this folder."
    );
    Ok(Contents {
        files: walk.files,
        bytes: walk.bytes,
        sha256: format!("{:x}", walk.hash.finalize()),
    })
}
