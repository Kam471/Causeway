//! VI-Ultrawide shares a filename with other DXGI tools. No record or
//! filename is proof of ownership. Only move the exact published bytes,
//! and never replace a destination that appeared during a download.
use super::{Dep, Status};
use crate::{net, rig};
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::Path;

pub(super) const ID: &str = "vi-ultrawide";
const ACTIVE: &str = "dxgi.dll";
const DISABLED: &str = "dxgi.dll.vi-ultrawide-v0.1.11.disabled";

fn present(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn matches(path: &Path, dep: &Dep) -> Result<bool> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.file_type().is_file() || meta.len() != dep.size {
        return Ok(false);
    }
    let sha = net::sha256_file(path, |_| {}, &|| false)?;
    Ok(sha.eq_ignore_ascii_case(&dep.sha256))
}

fn inspect(bin: &Path, dep: &Dep) -> Result<Status> {
    if !fs::symlink_metadata(bin)?.file_type().is_dir() {
        return Ok(Status::Unverified);
    }
    let on = bin.join(ACTIVE);
    let off = bin.join(DISABLED);
    // The loader installation is managed by its own config and uses a
    // different filename. Don't start a second copy beside the layer.
    if present(&bin.join("DLL_Loader/dlls/VI-Ultrawide.dll"))? {
        return Ok(Status::DxgiInUse);
    }
    Ok(match (present(&on)?, present(&off)?) {
        (false, false) => Status::Missing,
        (true, false) if matches(&on, dep)? => Status::Installed,
        (false, true) if matches(&off, dep)? => Status::Disabled,
        _ => Status::DxgiInUse,
    })
}

pub(super) fn status(bin: &Path, dep: &Dep) -> Status {
    inspect(bin, dep).unwrap_or(Status::Unverified)
}

#[cfg(windows)]
pub(super) fn move_new(src: &Path, dst: &Path) -> Result<()> {
    use windows::Win32::Storage::FileSystem::MoveFileW;
    use windows::core::HSTRING;
    let from = HSTRING::from(src.as_os_str());
    let to = HSTRING::from(dst.as_os_str());
    // SAFETY: the strings live through the call. MoveFileW refuses to
    // replace an existing file. Both paths are on the same volume.
    unsafe { MoveFileW(&from, &to)? };
    Ok(())
}

#[cfg(not(windows))]
pub(super) fn move_new(src: &Path, dst: &Path) -> Result<()> {
    if src.is_dir() {
        if dst.try_exists()? { anyhow::bail!("The destination exists") }
        return Ok(fs::rename(src, dst)?);
    }
    fs::hard_link(src, dst)?;
    fs::remove_file(src)?;
    Ok(())
}

fn move_verified(src: &Path, dst: &Path, dep: &Dep) -> Result<()> {
    if !matches(src, dep)? {
        bail!("The file does not match the verified VI-Ultrawide release");
    }
    if rig::game_running() {
        bail!("Close the game first");
    }
    move_new(src, dst).context(
        "The DXGI file could not be moved. Close the game and check for other graphics tools",
    )
}

pub(super) fn toggle(bin: &Path, dep: &Dep, enable: bool) -> Result<String> {
    let (from, to, label) = match (enable, inspect(bin, dep)?) {
        (true, Status::Disabled) => (DISABLED, ACTIVE, "enabled"),
        (false, Status::Installed) => (ACTIVE, DISABLED, "disabled"),
        _ => bail!("VI-Ultrawide changed or another DXGI tool is present. Refresh Add-ons."),
    };
    move_verified(&bin.join(from), &bin.join(to), dep)?;
    Ok(format!(
        "VI-Ultrawide {label}. Your uw-options.ini is unchanged."
    ))
}

pub(super) fn install(bin: &Path, dep: &Dep, download: &Path) -> Result<()> {
    if inspect(bin, dep)? != Status::Missing {
        bail!("Another DXGI file or loader is present. Causeway left it in place.");
    }
    let part = bin.join(format!("{}.{}.part", ID, std::process::id()));
    let mut src = fs::File::open(download)?;
    let mut file = fs::File::create_new(&part)?;
    let result = (|| {
        std::io::copy(&mut src, &mut file)?;
        file.sync_all()?;
        drop(file);
        move_verified(&part, &bin.join(ACTIVE), dep)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saveshare::{sha256_hex, temp_dir};

    fn sample() -> Dep {
        let mut dep = super::super::manifest()
            .into_iter()
            .find(|item| item.id == ID)
            .unwrap();
        assert!(!super::super::needed(&dep, true, true, true));
        assert!(dep.uninstall.is_empty());
        assert_eq!(dep.size, 433152);
        assert_eq!(
            dep.sha256,
            "51cd1d4b0b2140ff4dd130c1549ba71dad56b3d608a26dc05ec3deebcd61d289"
        );
        dep.size = 4;
        dep.sha256 = sha256_hex(b"test");
        dep
    }

    #[test]
    fn optional_download_and_offline_toggle_keep_the_settings() {
        let bin = temp_dir("ultrawide");
        fs::create_dir(&bin).unwrap();
        let dep = sample();
        let ini = bin.join("uw-options.ini");
        let download = bin.join("download");
        fs::write(&ini, b"settings").unwrap();
        fs::write(&download, b"fail").unwrap();
        assert_eq!(status(&bin, &dep), Status::Missing);
        assert!(install(&bin, &dep, &download).is_err());
        assert!(!bin.join(ACTIVE).exists());
        fs::write(&download, b"test").unwrap();
        install(&bin, &dep, &download).unwrap();
        assert_eq!(status(&bin, &dep), Status::Installed);
        toggle(&bin, &dep, false).unwrap();
        assert_eq!(status(&bin, &dep), Status::Disabled);
        assert!(!bin.join(ACTIVE).exists());
        toggle(&bin, &dep, true).unwrap();
        assert_eq!(fs::read(bin.join(ACTIVE)).unwrap(), b"test");
        assert_eq!(fs::read(&ini).unwrap(), b"settings");
        let _ = fs::remove_dir_all(bin);
    }

    #[test]
    fn other_proxies_duplicate_copies_and_loader_installs_stay_untouched() {
        let bin = temp_dir("ultrawide-collision");
        fs::create_dir(&bin).unwrap();
        let dep = sample();
        let active = bin.join(ACTIVE);
        let off = bin.join(DISABLED);
        let download = bin.join("download");
        fs::write(&download, b"test").unwrap();
        // Same size as the pinned fixture. Only the digest distinguishes it.
        fs::write(&active, b"user").unwrap();
        assert_eq!(status(&bin, &dep), Status::DxgiInUse);
        assert!(toggle(&bin, &dep, false).is_err());
        assert!(install(&bin, &dep, &download).is_err());
        assert!(move_new(&download, &active).is_err());
        assert_eq!(fs::read(&active).unwrap(), b"user");
        fs::write(&active, b"test").unwrap();
        fs::write(&off, b"test").unwrap();
        assert_eq!(status(&bin, &dep), Status::DxgiInUse);
        assert!(toggle(&bin, &dep, true).is_err());
        assert!(toggle(&bin, &dep, false).is_err());
        fs::remove_file(&active).unwrap();
        fs::write(&off, b"edit").unwrap();
        assert!(toggle(&bin, &dep, true).is_err());
        assert_eq!(fs::read(&off).unwrap(), b"edit");
        fs::remove_file(&off).unwrap();
        let dlls = bin.join("DLL_Loader/dlls");
        fs::create_dir_all(&dlls).unwrap();
        fs::write(dlls.join("VI-Ultrawide.dll"), b"test").unwrap();
        assert_eq!(status(&bin, &dep), Status::DxgiInUse);
        assert!(install(&bin, &dep, &download).is_err());
        assert!(!active.exists());
        let _ = fs::remove_dir_all(bin);
    }
}
