//! A child belongs to this launcher. Never look for a process by name or
//! terminate unrelated Wine processes.
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Child;

use anyhow::{Context, Result, ensure};
use larp_core::{config::MacDirs, ensure_outside_repo};
use rustix::fs::OFlags;
use serde::Serialize;

use super::config::{Action, Profile};
use super::gamepads::Feed;
use super::probe::Expectation;

pub(super) mod run;

const LOG_LIMIT: u64 = 64 * 1024;

pub(super) struct ProfileLock(File);

impl Drop for ProfileLock {
    fn drop(&mut self) {
        // A simultaneous fork can retain the open file until exec even
        // with CLOEXEC. Release the lock explicitly when the job ends.
        let _ = self.0.unlock();
    }
}

#[test]
fn ending_an_operation_unlocks_even_if_another_descriptor_is_still_open() {
    let home = tempfile::tempdir().unwrap();
    let dirs = MacDirs::new(home.path());
    let guard = profile_lock(&dirs).unwrap();
    let _duplicate = guard.0.try_clone().unwrap();
    assert!(profile_lock(&dirs).is_err());
    drop(guard);
    let _next = profile_lock(&dirs).unwrap();
}

/// A second launcher or a command-line check may use the same profile.
/// Both save operations and Wine hold this lock until they finish.
pub(super) fn profile_lock(dirs: &MacDirs) -> Result<ProfileLock> {
    ensure_outside_repo(&dirs.support)?;
    fs::create_dir_all(&dirs.support)?;
    let lock = dirs.support.join("session.lock");
    ensure_outside_repo(&lock)?;
    let guard = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .mode(0o600)
        .open(lock)?;
    ensure!(guard.metadata()?.is_file(), "Invalid session lock.");
    guard
        .try_lock()
        .context("Another Causeway session is using this profile")?;
    Ok(ProfileLock(guard))
}

#[derive(Default)]
pub struct Session {
    pub(super) f10: super::saves::settings::History,
    id: u32,
    child: Option<(Child, ProfileLock)>,
    log: Option<PathBuf>,
    action: Option<Action>,
    exit: Option<String>,
    expected: Option<Expectation>,
    scratch: Option<super::preflight::Scratch>,
    gamepads: Option<Feed>,
    pub(super) passed: bool,
    monitoring: bool,
    trial: bool,
    run: Option<run::Run>,
}

#[derive(Serialize)]
pub struct Status {
    pub id: u32,
    pub running: bool,
    pub action: Option<Action>,
    pub exit: Option<String>,
    pub output: String,
    pub(super) monitoring: bool,
    pub(super) trial: bool,
    pub(super) completed: Option<run::Completed>,
    pub(super) power: Option<super::power::Power>,
    pub(super) progress: Option<super::preparation::Progress>,
}

impl Session {
    pub fn active(&mut self) -> Result<bool> {
        if let Some((child, _)) = &mut self.child
            && let Some(status) = child.try_wait()?
        {
            if let Some(run) = &mut self.run {
                run.finish(status.success());
            }
            self.exit = Some(match status.code() {
                Some(0) => {
                    // A wrapper can exit successfully without starting the
                    // requested guest. Require explicit evidence for every test.
                    let verified = (|| -> Result<String> {
                        let path = self.log.as_deref().context("Missing test log")?;
                        if self.action == Some(Action::Preflight) {
                            return super::preflight::summary(&read_log(path, true)?);
                        }
                        if let Some(action) = self.action.filter(|action| action.preparation()) {
                            return super::preparation::summary(action, &tail(path)?);
                        }
                        if let Some(expected) = &self.expected {
                            expected.verify(&tail(path)?)?;
                        }
                        Ok("Finished successfully.".to_owned())
                    })();
                    self.passed = verified.is_ok();
                    match verified {
                        Ok(summary) => summary,
                        Err(e) if self.action.is_some_and(Action::preparation) => {
                            format!("Could not verify shader preparation. {e}")
                        }
                        Err(e) => format!("Could not verify the guest test. {e}"),
                    }
                }
                Some(_)
                    if self.action.is_some_and(Action::preparation)
                        && self
                            .log
                            .as_deref()
                            .and_then(|path| tail(path).ok())
                            .is_some_and(|text| {
                                text.contains("no host device or no cache folder")
                            }) =>
                {
                    "Check D3D12 frame and cache permissions before preparing shaders.".into()
                }
                Some(code) => format!("Exited with code {code}. Check the log below."),
                None => "Wine stopped before returning an exit code.".to_string(),
            });
            self.scratch = None;
            self.gamepads = None;
            self.expected = None;
            self.child = None;
        }
        Ok(self.child.is_some())
    }

    /// A batch can reveal its own helper log, never an earlier game log.
    pub(super) fn test_log(&self) -> Option<&Path> {
        self.action
            .filter(|action| !action.needs_game())
            .and(self.log.as_deref())
    }

    pub fn status(&mut self) -> Result<Status> {
        let running = self.active()?;
        // Deleting a log in Finder must not lose the child's status or
        // stop polling. A later poll can recover if the file returns.
        let output = self
            .log
            .as_deref()
            .map(|path| {
                tail(path).unwrap_or_else(|e| format!("Cannot read the session log. {e:#}"))
            })
            .unwrap_or_default();
        let progress = if running && self.action.is_some_and(Action::preparation) {
            super::preparation::progress(&output)
        } else {
            None
        };
        Ok(Status {
            id: self.id,
            running,
            action: self.action,
            exit: self.exit.clone(),
            output,
            monitoring: self.monitoring,
            trial: self.trial,
            completed: self.run.as_ref().and_then(run::Run::completed),
            power: if running && self.monitoring {
                super::power::read()
            } else {
                None
            },
            progress,
        })
    }

    /// Load the current profile only after we hold the lock. Keep it
    /// through validation, backups, spawn and the lifetime of the child.
    pub(super) fn start_reviewed(
        &mut self,
        dirs: &MacDirs,
        action: Action,
        confirmed: Option<&[String]>,
        expected: Option<&str>,
        trial: Option<super::profiles::Trial>,
    ) -> Result<()> {
        ensure!(!self.active()?, "Wine is already running in Causeway.");
        let guard = profile_lock(dirs)?;
        let mut profile = Profile::load(dirs)?;
        if let Some(current) = profile.review()? {
            ensure!(
                expected == Some(current.as_str()),
                "The setup changed in another window. Refresh before starting Wine."
            );
        }
        if action == Action::Preflight || action.preparation() {
            ensure!(
                super::preflight::still_selected(&profile, confirmed),
                "A selection changed. Recheck the paths before reading game files."
            );
        }
        let once = trial.is_some();
        if let Some(trial) = trial {
            ensure!(
                action == Action::Play,
                "A one-time profile is only available for Play."
            );
            trial.prepare(dirs, &mut profile)?;
        }
        self.start_locked(dirs, &profile, action, guard, once)
    }

    /// Keep one setup throughout a batch without holding the Wine lock
    /// while the independent native checks run. A stale setup stops the batch.
    pub(super) fn start_probe(
        &mut self,
        dirs: &MacDirs,
        profile: &Profile,
        action: Action,
    ) -> Result<bool> {
        ensure!(!self.active()?, "Wine is already running in Causeway.");
        ensure!(!action.needs_game(), "Choose a guest test.");
        let guard = profile_lock(dirs)?;
        if larp_core::switch_on("LARP_APPLE_REVIEW") && Profile::load(dirs)? != *profile {
            return Ok(false);
        }
        self.start_locked(dirs, profile, action, guard, false)?;
        Ok(true)
    }

    #[cfg(test)]
    pub fn start(&mut self, dirs: &MacDirs, profile: &Profile, action: Action) -> Result<()> {
        ensure!(!self.active()?, "Wine is already running in Causeway.");
        self.start_locked(dirs, profile, action, profile_lock(dirs)?, false)
    }

    fn start_locked(
        &mut self,
        dirs: &MacDirs,
        profile: &Profile,
        action: Action,
        guard: ProfileLock,
        trial: bool,
    ) -> Result<()> {
        let scratch = (action == Action::Preflight)
            .then(|| super::preflight::Scratch::new(&profile.cache_dir(dirs), dirs))
            .transpose()?;
        let dirs = scratch.as_ref().map_or(dirs, |scope| &scope.dirs);
        let mut command = profile.command(dirs, action)?;
        for dir in [&dirs.logs, &dirs.data] {
            fs::create_dir_all(dir)?;
        }
        let cache = profile.cache_dir(dirs);
        if action.preparation() {
            super::preparation::create_cache(&dirs.cache, &cache)?;
        } else {
            fs::create_dir_all(&cache)?;
        }
        command.env_remove(larp_core::apple_feedback::SCOPE);
        let expected = if action == Action::Gamepads {
            Some(Expectation::Gamepads(super::feedback::Pipe::open(
                &mut command,
                &profile.cache_dir(dirs),
            )?))
        } else if action == Action::Files {
            Some(Expectation::Files(super::files::Exchange::prepare(
                &mut command,
                &dirs.data,
                &profile.cache_dir(dirs),
            )?))
        } else {
            Expectation::new(&command, action)?
        };
        let kind = match action {
            Action::Check => "check",
            Action::Runtime => "runtime",
            Action::Loader => "loader",
            Action::Files => "files",
            Action::Memory => "memory",
            Action::Devices => "devices",
            Action::Gamepads => "gamepads",
            Action::Audio => "audio",
            Action::Spatial => "spatial",
            Action::Graphics => "graphics",
            Action::Preflight => "preflight",
            Action::Translate | Action::PrepareUsed | Action::PrepareAll => "prepare",
            Action::Play => "play",
        };
        let path = dirs.logs.join(format!(
            "{kind}-{}.log",
            chrono::Local::now().format("%Y%m%d-%H%M%S-%f")
        ));
        let mut log = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        if action == Action::Play
            && super::saves::backup_override().unwrap_or(profile.options.backup_before_play)
        {
            use std::io::Write;
            let protection = super::saves::before_play(dirs, &guard)
                .context("Play stopped before starting Wine. Could not verify a save backup")?;
            writeln!(
                log,
                "Save backups verified before Play. New {} · Reused {}.",
                protection.created, protection.reused
            )?;
        }
        let feedback = match super::feedback::Pipe::for_play(
            &mut command,
            &profile.cache_dir(dirs),
            action,
            &profile.options,
        ) {
            Ok(pipe) => pipe,
            Err(_) => {
                use std::io::Write;
                writeln!(
                    log,
                    "Could not create the Apple feedback pipe. Controller input stays active."
                )?;
                None
            }
        };
        let gamepads = Feed::prepare(
            &mut command,
            action,
            profile.options.apple_pads,
            !profile.options.legacy_pressure,
            feedback,
            &mut log,
        )?;
        let child = command
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .context("Cannot start the selected Wine executable")?;
        self.child = Some((child, guard));
        self.id = self.id.wrapping_add(1);
        self.action = Some(action);
        self.trial = trial;
        self.run = run::Run::start(action, profile, run::enabled());
        self.monitoring = action == Action::Play && !profile.options.legacy_monitor;
        self.log = Some(path);
        self.exit = None;
        self.passed = false;
        self.gamepads = gamepads;
        self.scratch = scratch;
        self.expected = expected;
        Ok(())
    }

    /// A delayed click must never terminate a later check or a game. Only
    /// address the exact child we spawned. Never stop a bottle or wineserver.
    pub fn stop_test(&mut self, id: u32) -> Result<Status> {
        ensure!(id == self.id, "This test is no longer current.");
        ensure!(
            matches!(
                self.action,
                Some(
                    Action::Check
                        | Action::Runtime
                        | Action::Loader
                        | Action::Files
                        | Action::Memory
                        | Action::Devices
                        | Action::Gamepads
                        | Action::Audio
                        | Action::Spatial
                        | Action::Graphics
                        | Action::Preflight
                        | Action::Translate
                        | Action::PrepareUsed
                        | Action::PrepareAll
                )
            ),
            "Only a layer test can be stopped."
        );
        if self.active()? {
            let (child, _) = self.child.as_mut().unwrap();
            child.kill().context("Could not stop the test process")?;
            child
                .wait()
                .context("Could not wait for the test process")?;
            self.scratch = None;
            self.gamepads = None;
            self.expected = None;
            self.child = None;
            self.exit = Some(if self.action.is_some_and(Action::preparation) {
                "Preparation stopped. You can resume it later.".into()
            } else {
                "Test stopped.".into()
            });
        }
        self.status()
    }
}

fn tail(path: &Path) -> Result<String> {
    read_log(path, false)
}

fn read_log(path: &Path, complete: bool) -> Result<String> {
    ensure_outside_repo(path)?;
    ensure!(
        path.symlink_metadata()?.is_file(),
        "The log is no longer a regular file."
    );
    let mut file = File::open(path)?;
    let limit = if complete { 4 * 1024 * 1024 } else { LOG_LIMIT };
    let start = file.metadata()?.len().saturating_sub(limit);
    ensure!(!complete || start == 0, "Import log too large to verify.");
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(crate::model::strip_ansi(&text).into_owned())
}
