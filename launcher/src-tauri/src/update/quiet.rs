//! A verified launcher ZIP can wait in this process until a normal exit.
//! Neither an on-disk file nor the webview grants permission to install.
//! If Play wins the race, the next online check may reuse the bytes.

use std::fs;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, bail};

use super::{CURRENT, MAX_ZIP, UPDATE_LOCK, Version, net, prefs};
use crate::rig::Paths;

/// A game launch or an opt-out retires just the in-flight background
/// transfer, even while it is looking up the release metadata. An
/// explicit download is independent. Completed archives can wait.
static TRANSFERS: AtomicU64 = AtomicU64::new(0);

pub fn yield_to_play() {
    TRANSFERS.fetch_add(1, Ordering::Relaxed);
}

pub fn transfer(automatic: bool) -> impl Fn() -> bool {
    watch(&TRANSFERS, automatic)
}

fn watch(epoch: &AtomicU64, automatic: bool) -> impl Fn() -> bool + '_ {
    let before = epoch.load(Ordering::Relaxed);
    move || automatic && before != epoch.load(Ordering::Relaxed)
}

#[derive(Clone)]
pub(super) struct Verified {
    pub archive: PathBuf,
    pub hash: String,
    pub version: String,
    pub on_close: bool,
}

impl Verified {
    pub(super) fn zip(&self) -> bool {
        self.archive
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    }

    fn can_queue(&self, path: &Path, expected: &str, current: &str) -> bool {
        self.zip()
            && self.archive == path
            && self.version == expected
            && matches!((Version::parse(&self.version), Version::parse(current)), (Some(new), Some(old)) if new > old)
    }

    /// Keep the archive read-only until extraction finishes. A handle
    /// without write or delete sharing also protects against rename.
    pub(super) fn check(&self) -> Result<fs::File> {
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&self.archive)
            .context("Opening the downloaded update for verification")?;
        if !regular(&self.archive) {
            bail!("The update archive was replaced");
        }
        let actual = net::sha256_file(&self.archive, |_| {}, &|| false)?;
        net::verify_sha256(&self.hash, &actual)
            .context("The downloaded update changed after it was verified, so it was not used")?;
        Ok(held)
    }
}

/// Only the exact current download may be queued. Rollbacks and setup
/// programs always require the explicit install action in Updates.
pub fn queue_on_close(path: Option<&Path>, expected: Option<&str>) -> Result<()> {
    let mut guard = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(path) = path else {
        yield_to_play();
        if let Some(d) = guard.as_mut() {
            d.on_close = false;
        }
        return Ok(());
    };
    let d = guard.as_mut().context("Download the update first")?;
    d.on_close = false;
    if !d.can_queue(
        path,
        expected.unwrap_or_default(),
        env!("CARGO_PKG_VERSION"),
    ) {
        bail!("The offered version changed. Check again in Updates.");
    }
    if !prefs().auto_launcher {
        bail!("Automatic launcher updates are off");
    }
    d.on_close = true;
    Ok(())
}

/// Called after the user closes the window or quits from the tray. Never
/// wait on a transfer, start a setup program or relaunch during shutdown.
pub fn finish_on_close(paths: &Paths) -> Result<()> {
    let Ok(_lock) = UPDATE_LOCK.try_lock() else {
        return Ok(());
    };
    let Some(d) = CURRENT
        .try_lock()
        .ok()
        .and_then(|c| c.clone())
        .filter(|d| d.on_close)
    else {
        return Ok(());
    };
    if !d.can_queue(&d.archive, &d.version, env!("CARGO_PKG_VERSION"))
        || !prefs().auto_launcher
        || crate::rig::game_running()
        || crate::precompile::active()
    {
        return Ok(());
    }
    if paths.found
        && let Some(file) = crate::rig::root_file()
        && !file.is_file()
    {
        crate::rig::write_root_file(&file, &paths.root)?;
    }
    super::install_zip(&d, false)?;
    let _ = fs::remove_file(&d.archive);
    if let Some(dir) = d.archive.parent() {
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| m.is_file() && m.file_attributes() & 0x400 == 0 && m.len() <= MAX_ZIP)
}

/// Consider only the random folders PrivateDir itself creates. Do
/// not follow junctions or look at another program's downloads.
fn prior(dir: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    dir.parent()
        .and_then(|p| fs::read_dir(p).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(move |p| {
            p != dir
                && p.file_name().is_some_and(|n| {
                    let n = n.as_encoded_bytes();
                    n.len() == 32 && n.iter().all(u8::is_ascii_hexdigit)
                })
                && fs::symlink_metadata(p)
                    .is_ok_and(|m| m.is_dir() && m.file_attributes() & 0x400 == 0)
        })
}

/// The checksum comes from this session's release request. Never trust
/// a local checksum file. Check the *copy* before publishing it.
pub(super) fn reuse(dest: &Path, expected: &str) -> bool {
    let (Some(dir), Some(name)) = (dest.parent(), dest.file_name()) else {
        return false;
    };
    for path in prior(dir).take(8) {
        let src = path.join(name);
        if !regular(&src) {
            continue;
        }
        if fs::copy(&src, dest).is_ok()
            && let Ok(hash) = net::sha256_file(dest, |_| {}, &|| false)
            && net::verify_sha256(expected, &hash).is_ok()
        {
            return true;
        }
        let _ = fs::remove_file(dest);
    }
    false
}

pub(super) fn discard_prior(dir: &Path) {
    for path in prior(dir) {
        let _ = fs::remove_dir_all(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{PrivateDir, random_name, replace_pair};

    #[test]
    fn play_interrupts_only_the_current_background_transfer() {
        let epoch = AtomicU64::new(0);
        let first = watch(&epoch, true);
        let manual = watch(&epoch, false);
        assert!(!first());
        epoch.fetch_add(1, Ordering::Relaxed);
        assert!(first());
        assert!(!manual());
        let next = watch(&epoch, true);
        assert!(!next());
        epoch.fetch_add(1, Ordering::Relaxed);
        assert!(first() && next() && !manual());
    }

    fn scratch() -> PrivateDir {
        let root = std::env::temp_dir().join(format!("causeway-quiet-{}", random_name()));
        fs::create_dir(&root).unwrap();
        PrivateDir(Some(root))
    }

    #[test]
    fn setup_downgrade_and_stale_offers_never_install_on_close() {
        let mut d = Verified {
            archive: "new.zip".into(),
            version: "2.1.0".into(),
            hash: "a".repeat(64),
            on_close: false,
        };
        assert!(d.can_queue(&d.archive, "2.1.0", "2.0.0"));
        assert!(!d.can_queue(Path::new("other.zip"), "2.1.0", "2.0.0"));
        assert!(!d.can_queue(&d.archive, "2.1.1", "2.0.0"));
        assert!(!d.can_queue(&d.archive, "2.1.0", "2.1.0"));
        assert!(!d.can_queue(&d.archive, "2.1.0", "2.1.1"));
        d.archive = "setup.exe".into();
        assert!(!d.can_queue(&d.archive, "2.1.0", "2.0.0"));
    }

    #[test]
    fn reuse_checks_fresh_digest_and_installation_checks_again() {
        let base = scratch();
        let a = base.path().join(random_name());
        let b = base.path().join(random_name());
        let foreign = base.path().join("personal");
        for p in [&a, &b, &foreign] {
            fs::create_dir(p).unwrap();
        }
        fs::write(a.join("copy.zip"), b"archive").unwrap();
        fs::write(foreign.join("copy.zip"), b"private").unwrap();
        let hash = net::sha256_file(&a.join("copy.zip"), |_| {}, &|| false).unwrap();
        let dest = b.join("copy.zip");
        assert!(!reuse(&dest, &"c".repeat(64)));
        assert!(!dest.exists());
        assert!(reuse(&dest, &hash));
        let d = Verified {
            archive: dest.clone(),
            hash,
            version: "2.1.0".into(),
            on_close: true,
        };
        let handle = d.check().unwrap();
        assert!(fs::write(&dest, b"changed").is_err());
        assert!(fs::rename(&dest, b.join("new.zip")).is_err());
        drop(handle);
        fs::write(&dest, b"changed").unwrap();
        assert!(d.check().is_err());
        discard_prior(&b);
        assert!(!a.exists() && dest.exists() && foreign.join("copy.zip").is_file());
    }

    #[test]
    fn exit_replaces_a_running_copy_without_relaunching() {
        use std::io::Write;
        use std::process::Command;
        // Isolate CURRENT, the running executable and the preferences
        // together. Only the disposable child can exercise the exit path.
        let me = std::env::current_exe().unwrap();
        let child = "CAUSEWAY_TEST_EXIT_CHILD";
        if let Some(token) = std::env::var_os(child) {
            let base = std::env::temp_dir().join(token);
            assert_eq!(base.parent(), Some(std::env::temp_dir().as_path()));
            assert!(
                base.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("causeway-quiet-")
            );
            assert_eq!(me, base.join("bin/causeway.exe"));
            assert_eq!(
                std::env::var_os("LOCALAPPDATA").unwrap(),
                base.join("local")
            );
            let mut paths = Paths::at(base.join("install"));
            paths.found = false;
            let dir = PrivateDir::new("update").unwrap();
            let archive = dir.path().join("next.zip");
            let mut z = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
            for (name, body) in [
                ("launcher/causeway.exe", "next launcher"),
                ("play/bin/larp.exe", "next layer"),
                ("play/bin/launch.ps1", "new script"),
            ] {
                z.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                z.write_all(body.as_bytes()).unwrap();
            }
            drop(z.finish().unwrap());
            let hash = net::sha256_file(&archive, |_| {}, &|| false).unwrap();
            let version = "999.1.2";
            *CURRENT.lock().unwrap() = Some(Verified {
                archive: archive.clone(),
                hash,
                version: version.into(),
                on_close: false,
            });
            let arm = || queue_on_close(Some(&archive), Some(version)).unwrap();
            arm();
            queue_on_close(None, None).unwrap();
            finish_on_close(&paths).unwrap();
            assert!(archive.is_file());
            arm();
            let busy = UPDATE_LOCK.lock().unwrap();
            finish_on_close(&paths).unwrap();
            assert!(archive.is_file());
            drop(busy);
            finish_on_close(&paths).unwrap();
            assert!(!archive.exists());
            assert_eq!(fs::read(me).unwrap(), b"next launcher");
            return;
        }
        let root = scratch();
        let dir = root.path().join("bin");
        fs::create_dir(&dir).unwrap();
        let copy = dir.join("causeway.exe");
        fs::copy(&me, &copy).unwrap();
        fs::write(dir.join("launcher.json"), b"profile").unwrap();
        let result = Command::new(&copy)
            .env(child, root.path().file_name().unwrap())
            .env("LOCALAPPDATA", root.path().join("local"))
            .args([
                "--exact",
                "update::quiet::tests::exit_replaces_a_running_copy_without_relaunching",
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
        assert_eq!(fs::read(&copy).unwrap(), b"next launcher");
        assert_eq!(
            fs::read(dir.join("resources/payload/play/bin/larp.exe")).unwrap(),
            b"next layer"
        );
        assert_eq!(fs::read(dir.join("launcher.json")).unwrap(), b"profile");
    }

    #[test]
    fn locked_files_or_failed_version_marker_restore_the_whole_installation() {
        let base = scratch();
        let root = base.path().join("new");
        let app = base.path().join("old");
        let payload = app.join("resources/payload/play/bin");
        let exe = app.join("causeway.exe");
        let marker = app.join("version.txt");
        let settings = app.join("launcher.json");
        for p in [
            root.join("launcher"),
            root.join("play/bin"),
            payload.clone(),
        ] {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(&exe, b"old").unwrap();
        fs::write(&marker, b"2.0.0").unwrap();
        fs::write(&settings, b"mine").unwrap();
        fs::write(payload.join("larp.exe"), b"older").unwrap();
        fs::write(root.join("launcher/causeway.exe"), b"new").unwrap();
        fs::write(root.join("play/bin/larp.exe"), b"newer").unwrap();
        for locked in [&exe, &marker] {
            let guard = fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(locked)
                .unwrap();
            assert!(replace_pair(&root, &exe, Some("2.1.0")).is_err());
            drop(guard);
            assert_eq!(fs::read(&exe).unwrap(), b"old");
            assert_eq!(fs::read(payload.join("larp.exe")).unwrap(), b"older");
            assert_eq!(fs::read(&marker).unwrap(), b"2.0.0");
            assert_eq!(fs::read(&settings).unwrap(), b"mine");
            assert_eq!(fs::read_dir(&app).unwrap().count(), 4);
            assert_eq!(fs::read_dir(app.join("resources")).unwrap().count(), 1);
        }
        replace_pair(&root, &exe, Some("2.1.0")).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert_eq!(fs::read(payload.join("larp.exe")).unwrap(), b"newer");
        assert_eq!(fs::read_to_string(&marker).unwrap().trim(), "2.1.0");
        assert_eq!(fs::read(&settings).unwrap(), b"mine");
    }
}
