//! Opt-in creation of a fresh, per-user Wine prefix. Never initialize a
//! path supplied by the WebView or repair an existing prefix in place.
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use larp_core::{config::MacDirs, ensure_outside_repo};
use rustix::fs::OFlags;
use tempfile::Builder;

use super::{
    config::{Profile, Selection, check_pe},
    drives::Drives,
    session::profile_lock,
};

pub(super) const TIMEOUT: Duration = Duration::from_secs(150);

/// Accept a standard Wine bundle selected in the native file picker. Do
/// not search the system, PATH, bottle directories or a user-supplied
/// command line. Store the concrete executable for subsequent review.
pub(super) fn picked_wine(path: PathBuf) -> Result<PathBuf> {
    if !path.is_dir() || path.extension().is_none_or(|ext| ext != "app") {
        return Ok(path);
    }
    ensure_outside_repo(&path)?;
    if super::crossover::enabled() {
        let wrapper = path.join(super::crossover::WRAPPER);
        if wrapper.is_file() {
            ensure_outside_repo(&wrapper)?;
            return Ok(wrapper);
        }
    }
    for bin in ["Contents/Resources/wine/bin", "Contents/Resources/bin"] {
        for name in ["wine64", "wine"] {
            let candidate = path.join(bin).join(name);
            if candidate.is_file() {
                ensure_outside_repo(&candidate)?;
                return Ok(candidate);
            }
        }
    }
    bail!("Choose a Wine app containing wine or wine64, or select the executable directly.")
}

fn bottle_runtime(path: &Path) -> bool {
    path.ancestors().filter_map(Path::file_name).any(|name| {
        let name = name.to_string_lossy().to_ascii_lowercase();
        name == "cxoffice"
            || name == "crossover"
            || (name.starts_with("crossover") && name.ends_with(".app"))
    })
}

fn validate_new(prefix: &Path, identity: &fs::Metadata, dirs: &MacDirs) -> Result<()> {
    let current = prefix.symlink_metadata()?;
    ensure!(
        current.is_dir() && current.dev() == identity.dev() && current.ino() == identity.ino(),
        "The new Wine prefix folder changed."
    );
    for item in ["drive_c", "dosdevices"] {
        let path = prefix.join(item);
        ensure_outside_repo(&path)?;
        ensure!(
            path.symlink_metadata()?.is_dir(),
            "Wine did not create {item}."
        );
    }
    let system = prefix.join("system.reg");
    ensure_outside_repo(&system)?;
    let registry = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(&system)?;
    ensure!(
        registry.metadata()?.is_file(),
        "Expected a Wine registry file."
    );
    let mut start = Vec::with_capacity(4096);
    registry.take(4096).read_to_end(&mut start)?;
    ensure!(
        start.starts_with(b"WINE REGISTRY Version ")
            && start
                .split(|b| *b == b'\n')
                .any(|l| l.strip_suffix(b"\r").unwrap_or(l) == b"#arch=win64"),
        "The new prefix did not report a 64-bit Wine registry."
    );
    check_pe(&prefix.join("drive_c/windows/system32/cmd.exe"))
        .context("Missing x64 command interpreter")?;
    ensure!(
        prefix.join("dosdevices/c:").canonicalize()? == prefix.join("drive_c").canonicalize()?,
        "Wine drive C does not point to the new prefix."
    );
    let drives = Drives::read(prefix)?;
    drives
        .path(&dirs.data)
        .context("Cannot map the Mac data folder")?;
    drives
        .path(&dirs.cache)
        .context("Cannot map the Mac cache folder")?;
    Ok(())
}

fn initialize(
    wine: &Path,
    prefix: &Path,
    log: File,
    dirs: &MacDirs,
    timeout: Duration,
) -> Result<()> {
    let identity = prefix.symlink_metadata()?;
    let started = Instant::now();
    // Let Wine perform its normal first start. The fixed /d disables
    // AutoRun. No path, shell fragment or other user text enters cmd.
    let mut command = Command::new(wine);
    let mut child = command
        .current_dir(prefix)
        .args([r"C:\windows\system32\cmd.exe", "/d", "/c", "ver"])
        .env("WINEPREFIX", prefix)
        .env("WINEARCH", "win64")
        .env(
            "WINEDLLOVERRIDES",
            "mscoree,mshtml,winemenubuilder.exe,winegstreamer,winedbg=",
        )
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()
        .context("Cannot start the selected Wine executable")?;
    loop {
        if let Some(exit) = child.try_wait()? {
            ensure!(
                exit.success(),
                "Wine could not initialize the prefix ({exit})."
            );
            break;
        }
        if started.elapsed() >= timeout {
            // Never signal a wineserver or a process we did not start.
            let _ = child.kill();
            let _ = child.wait();
            bail!("Wine setup timed out.");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Wine 10 and 11 can finish the command before their server flushes
    // system.reg. Wait for that file, without running an unrelated server.
    let wait = Instant::now();
    while !prefix.join("system.reg").try_exists()?
        && wait.elapsed() < Duration::from_secs(30)
        && started.elapsed() < timeout
    {
        std::thread::sleep(Duration::from_millis(100));
    }
    validate_new(prefix, &identity, dirs)
}

pub(super) fn create(
    dirs: &MacDirs,
    expected_wine: Option<&Path>,
    timeout: Duration,
) -> Result<()> {
    let _lock = profile_lock(dirs)?;
    let original = Profile::load(dirs)?;
    ensure!(
        original.slot(Selection::Prefix).is_none(),
        "A Wine prefix is already selected. Forget its selection before making another."
    );
    let wine = original.validate(Selection::Wine)?;
    ensure!(
        expected_wine.is_none_or(|expected| expected == wine),
        "The selected Wine executable changed. Recheck the selection."
    );
    ensure!(
        !super::crossover::selected(wine)
            && !bottle_runtime(wine)
            && !bottle_runtime(&wine.canonicalize()?)
            && std::env::var_os("CX_BOTTLE").is_none()
            && std::env::var_os("CX_ROOT").is_none(),
        "For CrossOver, choose a dedicated existing bottle instead."
    );
    let parent = dirs.support.join("Prefixes");
    for path in [&parent, &dirs.logs] {
        ensure_outside_repo(path)?;
        fs::create_dir_all(path)?;
        ensure!(
            path.symlink_metadata()?.is_dir(),
            "Use a local folder for Causeway setup."
        );
    }
    let log = OpenOptions::new()
        .write(true)
        .mode(0o600)
        .create_new(true)
        .open(dirs.logs.join(format!(
            "prefix-{}.log",
            chrono::Local::now().format("%Y%m%d-%H%M%S-%f")
        )))?;
    // Prefixes can contain links to Mac folders and be in use by a Wine
    // service after the command exits. Never recursively delete or move
    // them, including when initialization fails.
    let prefix = Builder::new()
        .prefix("Wine-")
        .rand_bytes(10)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)?
        .keep();
    let finish = || -> Result<()> {
        initialize(wine, &prefix, log, dirs, timeout)?;
        let mut updated = Profile::load(dirs)?;
        ensure!(
            updated == original,
            "The profile changed while Wine was starting. Recheck your setup."
        );
        updated.choose(Selection::Prefix, Some(prefix.clone()));
        updated.validate(Selection::Prefix)?;
        updated.save(dirs)
    };
    finish().with_context(|| format!(
        "Could not select the new prefix. Check the setup log in Logs. The new folder remains at {}.",
        prefix.display()
    ))
}
