//! Compiled shader caches live under one folder per backend. Measuring is
//! read-only and never follows links. Clearing is idle-only, checks the whole
//! selected tree first and keeps the root folder in place for the next run.
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::unix::ffi::OsStringExt;

use anyhow::{Context, Result, ensure};
use larp_core::config::MacDirs;
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, open, openat, statat, unlinkat};
use rustix::io::Errno;
use serde::Serialize;

use super::config::Profile;

#[derive(Serialize)]
pub(super) struct Info {
    pub label: &'static str,
    pub bytes: u64,
    pub files: u64,
    pub special: u64,
}

#[derive(Serialize)]
pub(super) struct Cleared {
    pub info: Info,
    pub message: &'static str,
}

fn read_flags() -> OFlags {
    OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK
}

fn label(profile: &Profile) -> &'static str {
    if profile.options.d3d_metal {
        "D3DMetal"
    } else {
        "Wine"
    }
}

fn names(parent: &File) -> Result<Vec<OsString>> {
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

/// The Wine profile owns the cache root while D3DMetal uses the `d3dmetal`
/// child folder. Each backend must ignore the other's folder in both counts
/// and clears so switching profiles never wipes the other cache.
fn names_at(parent: &File, depth: usize, skip_sibling: bool) -> Result<Vec<OsString>> {
    let mut names = names(parent)?;
    if depth == 0 && skip_sibling {
        names.retain(|name| name.as_os_str() != OsStr::new("d3dmetal"));
    }
    Ok(names)
}

fn directory(parent: &File, name: &OsStr) -> Result<Option<File>> {
    match openat(
        parent,
        name,
        read_flags() | OFlags::DIRECTORY,
        Mode::empty(),
    ) {
        Err(Errno::NOENT) => Ok(None),
        result => Ok(Some(
            result
                .context("Expected a real folder without links")?
                .into(),
        )),
    }
}

fn open_selected(dirs: &MacDirs, profile: &Profile) -> Result<Option<File>> {
    let base = match open(&dirs.cache, read_flags() | OFlags::DIRECTORY, Mode::empty()) {
        Ok(file) => File::from(file),
        Err(Errno::NOENT) => return Ok(None),
        Err(error) => return Err(error).context("Cannot open the shader cache folder"),
    };
    if profile.options.d3d_metal {
        directory(&base, OsStr::new("d3dmetal"))
    } else {
        Ok(Some(base))
    }
}

fn measure(folder: &File, info: &mut Info, depth: usize, skip_sibling: bool) -> Result<usize> {
    ensure!(depth <= 64, "Shader cache folders are nested too deeply.");
    let mut entries = 0;
    for name in names_at(folder, depth, skip_sibling)? {
        entries += 1;
        let entry = kind(folder, &name)?;
        if entry.is_dir() {
            let child = directory(folder, &name)?.context("Shader cache folder disappeared")?;
            entries += measure(&child, info, depth + 1, skip_sibling)?;
        } else if entry.is_file() {
            let stat = statat(folder, name.as_os_str(), AtFlags::SYMLINK_NOFOLLOW)?;
            info.files += 1;
            info.bytes += u64::try_from(stat.st_size).unwrap_or(0);
        } else {
            info.special += 1;
        }
    }
    Ok(entries)
}

fn empty(label: &'static str) -> Info {
    Info {
        label,
        bytes: 0,
        files: 0,
        special: 0,
    }
}

pub(super) fn info(dirs: &MacDirs, profile: &Profile) -> Result<Info> {
    let name = label(profile);
    let mut result = empty(name);
    let cache_dir = profile.cache_dir(dirs);
    larp_core::ensure_outside_repo(&cache_dir)?;
    let Some(folder) = open_selected(dirs, profile)? else {
        return Ok(result);
    };
    let skip_sibling = !profile.options.d3d_metal;
    let _ = measure(&folder, &mut result, 0, skip_sibling)?;
    Ok(result)
}

fn clear_contents(folder: &File, depth: usize, skip_sibling: bool) -> Result<()> {
    ensure!(depth <= 64, "Shader cache folders are nested too deeply.");
    for name in names_at(folder, depth, skip_sibling)? {
        let entry = kind(folder, &name)?;
        if entry.is_dir() {
            let child = directory(folder, &name)?.context("Shader cache folder disappeared")?;
            clear_contents(&child, depth + 1, skip_sibling)?;
            drop(child);
            unlinkat(folder, name.as_os_str(), AtFlags::REMOVEDIR)?;
        } else {
            unlinkat(folder, name.as_os_str(), AtFlags::empty())?;
        }
    }
    folder.sync_all()?;
    Ok(())
}

pub(super) fn clear(dirs: &MacDirs, profile: &Profile) -> Result<Cleared> {
    let name = label(profile);
    let cache_dir = profile.cache_dir(dirs);
    larp_core::ensure_outside_repo(&cache_dir)?;
    let Some(folder) = open_selected(dirs, profile)? else {
        return Ok(Cleared {
            info: empty(name),
            message: "The shader cache is already empty.",
        });
    };
    let skip_sibling = !profile.options.d3d_metal;
    let mut current = empty(name);
    let entries = measure(&folder, &mut current, 0, skip_sibling)?;
    ensure!(
        current.special == 0,
        "Shader cache contains a link or special file. Remove it in Finder instead."
    );
    if entries == 0 {
        return Ok(Cleared {
            info: current,
            message: "The shader cache is already empty.",
        });
    }
    clear_contents(&folder, 0, skip_sibling)?;
    Ok(Cleared {
        info: empty(name),
        message: "Cleared the shader cache. The next run compiles shaders again.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;
    use tempfile::TempDir;

    fn put(root: &std::path::Path, name: &str, bytes: &[u8]) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn cache_size_and_clear_apply_only_to_the_selected_backend() {
        let home = TempDir::new().unwrap();
        let dirs = MacDirs::new(home.path());
        let wine = Profile::default();
        let mut metal = Profile::default();
        metal.options.d3d_metal = true;
        put(&dirs.cache, "wine/pipeline.bin", b"123456");
        put(&dirs.cache, "d3dmetal/library.bin", b"1234");
        let measured = info(&dirs, &wine).unwrap();
        assert_eq!(
            (measured.label, measured.files, measured.bytes),
            ("Wine", 1, 6)
        );
        let measured = info(&dirs, &metal).unwrap();
        assert_eq!(
            (measured.label, measured.files, measured.bytes),
            ("D3DMetal", 1, 4)
        );
        let cleared = clear(&dirs, &wine).unwrap();
        assert_eq!(cleared.info.files, 0);
        assert!(cleared.message.contains("Cleared"));
        assert!(!dirs.cache.join("wine").exists());
        assert_eq!(
            fs::read(dirs.cache.join("d3dmetal/library.bin")).unwrap(),
            b"1234"
        );
        let second = clear(&dirs, &wine).unwrap();
        assert!(second.message.contains("already empty"));
        assert_eq!(info(&dirs, &wine).unwrap().files, 0);
        clear(&dirs, &metal).unwrap();
        assert!(dirs.cache.exists());
        let metal_root = dirs.cache.join("d3dmetal");
        assert!(metal_root.is_dir());
        assert_eq!(fs::read_dir(&metal_root).unwrap().count(), 0);
    }

    #[test]
    fn cache_clear_refuses_links_without_touching_real_files() {
        let home = TempDir::new().unwrap();
        let dirs = MacDirs::new(home.path());
        let profile = Profile::default();
        put(&dirs.cache, "keep.bin", b"123");
        let outside = home.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("safe"), b"data").unwrap();
        symlink(&outside, dirs.cache.join("linked")).unwrap();
        let measured = info(&dirs, &profile).unwrap();
        assert_eq!((measured.files, measured.special), (1, 1));
        assert!(clear(&dirs, &profile).is_err());
        assert_eq!(fs::read(dirs.cache.join("keep.bin")).unwrap(), b"123");
        assert_eq!(fs::read(outside.join("safe")).unwrap(), b"data");
        assert!(
            fs::symlink_metadata(dirs.cache.join("linked"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        fs::remove_file(dirs.cache.join("linked")).unwrap();
        clear(&dirs, &profile).unwrap();
        assert_eq!(fs::read(outside.join("safe")).unwrap(), b"data");
        assert!(dirs.cache.metadata().unwrap().is_dir());
    }

    #[test]
    fn a_linked_cache_root_is_refused() {
        let home = TempDir::new().unwrap();
        let dirs = MacDirs::new(home.path());
        let profile = Profile::default();
        let real = home.path().join("real-cache");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("file"), b"keep").unwrap();
        fs::create_dir_all(dirs.cache.parent().unwrap()).unwrap();
        symlink(&real, &dirs.cache).unwrap();
        assert!(info(&dirs, &profile).is_err());
        assert!(clear(&dirs, &profile).is_err());
        assert_eq!(fs::read(real.join("file")).unwrap(), b"keep");
    }
}
