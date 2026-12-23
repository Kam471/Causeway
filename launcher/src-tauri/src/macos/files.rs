//! A bidirectional test of the actual Wine drive mappings. A successful
//! guest exit is insufficient: verify the request and response in both
//! native folders, through the same directory handles used for setup.
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use larp_core::file_probe::{self as protocol, LEN, Location, OUTPUT, REQUEST, STAGING};
use rustix::fs::{AtFlags, Mode, OFlags, open, openat, statat, unlinkat};
use tempfile::Builder;

pub(super) struct Exchange {
    data: Folder,
    cache: Folder,
}

impl Exchange {
    pub fn prepare(command: &mut Command, data: &Path, cache: &Path) -> Result<Self> {
        Ok(Self {
            data: Folder::prepare(command, data, Location::Data)?,
            cache: Folder::prepare(command, cache, Location::Cache)?,
        })
    }

    pub fn verify(&self) -> Result<()> {
        self.data.verify().context("Data folder exchange failed")?;
        self.cache.verify().context("Cache folder exchange failed")
    }
}

struct Folder {
    dir: File,
    path: PathBuf,
    location: Location,
}

const READ: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK);

impl Folder {
    fn prepare(command: &mut Command, base: &Path, location: Location) -> Result<Self> {
        larp_core::ensure_outside_repo(base)?;
        let temp = Builder::new()
            .prefix(protocol::PREFIX)
            .permissions(std::fs::Permissions::from_mode(0o700))
            .rand_bytes(12)
            .tempdir_in(base)?;
        let dir = File::from(open(temp.path(), READ | OFlags::DIRECTORY, Mode::empty())?);
        let folder = Self {
            dir,
            path: temp.keep(),
            location,
        };
        let name = folder
            .path
            .file_name()
            .and_then(|v| v.to_str())
            .filter(|name| protocol::valid_scope(name))
            .context("Invalid test folder name")?;
        let mut request = File::from(openat(
            &folder.dir,
            REQUEST,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::RUSR | Mode::WUSR,
        )?);
        request.write_all(&location.input())?;
        request.sync_all()?;
        command.env(location.scope(), name);
        Ok(folder)
    }

    fn check_file(&self, name: &str, expected: &[u8]) -> Result<()> {
        let file = File::from(openat(&self.dir, name, READ, Mode::empty())?);
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.len() == LEN as u64 && meta.nlink() == 1,
            "Invalid test file"
        );
        let mut bytes = Vec::with_capacity(LEN);
        file.take(LEN as u64 + 1).read_to_end(&mut bytes)?;
        ensure!(bytes == expected, "Unexpected test file contents");
        Ok(())
    }

    fn same_folder(&self) -> Result<()> {
        let original = self.dir.metadata()?;
        let current = self.path.symlink_metadata()?;
        ensure!(
            current.is_dir() && original.dev() == current.dev() && original.ino() == current.ino(),
            "Test folder changed during the exchange"
        );
        Ok(())
    }

    fn verify(&self) -> Result<()> {
        self.same_folder()?;
        ensure!(
            matches!(
                statat(&self.dir, STAGING, AtFlags::SYMLINK_NOFOLLOW),
                Err(rustix::io::Errno::NOENT)
            ),
            "Guest did not finish replacing the output file"
        );
        self.check_file(REQUEST, &self.location.input())?;
        self.check_file(OUTPUT, &self.location.expected())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Never recursively delete the contents of a path that a file
        // manager or sync tool could have replaced during the test.
        for name in [REQUEST, OUTPUT, STAGING] {
            let _ = unlinkat(&self.dir, name, AtFlags::empty());
        }
        if self.same_folder().is_ok() {
            let _ = std::fs::remove_dir(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn cleanup_preserves_replacement_folders_and_unrelated_files() {
        let home = tempfile::tempdir().unwrap();
        let mut command = Command::new("unused");
        let exchange = Exchange::prepare(&mut command, home.path(), home.path()).unwrap();
        let moved = home.path().join("moved");
        let data = exchange.data.path.clone();
        let cache = exchange.cache.path.clone();
        fs::rename(&data, &moved).unwrap();
        fs::create_dir(&data).unwrap();
        fs::write(data.join(REQUEST), b"preserve").unwrap();
        fs::write(cache.join("unrelated"), b"preserve").unwrap();
        assert!(exchange.data.same_folder().is_err());
        drop(exchange);
        assert!(fs::read_dir(moved).unwrap().next().is_none());
        assert_eq!(fs::read(data.join(REQUEST)).unwrap(), b"preserve");
        assert_eq!(fs::read(cache.join("unrelated")).unwrap(), b"preserve");
    }

    #[test]
    fn verifies_both_native_locations_and_removes_only_scratch_folders() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path().join("profile data");
        let cache = home.path().join("cache");
        fs::create_dir(&data).unwrap();
        fs::create_dir(&cache).unwrap();
        fs::write(data.join(OUTPUT), b"untouched").unwrap();
        let mut command = Command::new("unused");
        let exchange = Exchange::prepare(&mut command, &data, &cache).unwrap();
        let output = exchange.data.path.join(OUTPUT);
        let response = exchange.cache.path.join(OUTPUT);
        for (key, value) in command.get_envs() {
            assert!(
                protocol::LOCATIONS
                    .iter()
                    .any(|location| key == location.scope())
            );
            assert!(protocol::valid_scope(value.unwrap().to_str().unwrap()));
        }
        assert!(exchange.verify().is_err());
        fs::write(&output, Location::Data.expected()).unwrap();
        fs::write(&response, Location::Data.expected()).unwrap();
        assert!(exchange.verify().is_err());
        fs::write(&response, Location::Cache.expected()).unwrap();
        exchange.verify().unwrap();
        let staging = exchange.cache.path.join(STAGING);
        symlink("missing", &staging).unwrap();
        assert!(exchange.verify().is_err());
        fs::remove_file(staging).unwrap();
        let external = home.path().join("external");
        fs::rename(&response, &external).unwrap();
        symlink(&external, &response).unwrap();
        assert!(exchange.verify().is_err());
        fs::remove_file(&response).unwrap();
        fs::hard_link(&external, &response).unwrap();
        assert!(exchange.verify().is_err());
        fs::remove_file(&response).unwrap();
        fs::rename(&external, &response).unwrap();
        exchange.verify().unwrap();
        fs::write(exchange.data.path.join(REQUEST), b"changed").unwrap();
        assert!(exchange.verify().is_err());
        drop(exchange);
        assert_eq!(fs::read_dir(cache).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&data).unwrap().count(), 1);
        assert_eq!(fs::read(data.join(OUTPUT)).unwrap(), b"untouched");
    }
}
