//! Explicit, resumable shader preparation for the selected guest profile.
//! Use the guest translator and driver exactly as Play does. No launch
//! arguments, add-ons, co-op step or save backup are involved.
use anyhow::{Context, Result, bail, ensure};
use larp_core::ensure_outside_repo;
use regex::Regex;
use serde::Serialize;
use std::{fs, path::Path, process::Command};

use super::{config::Action, drives::Drives, hardware::Limits};

#[cfg(test)]
mod tests;

impl Action {
    pub(super) fn preparation(self) -> bool {
        matches!(self, Self::Translate | Self::PrepareUsed | Self::PrepareAll)
    }

    pub(super) fn needs_game(self) -> bool {
        self.preparation() || matches!(self, Self::Play | Self::Preflight)
    }
}

// Before the first Play, no pipeline list or driver blob has created this
// directory. A missing parent prevents the guest saving its completion stamp.
pub(super) fn create_cache(base: &Path, root: &Path) -> Result<()> {
    for path in [
        base.to_owned(),
        root.to_owned(),
        root.join("shaders"),
        root.join("pipelines"),
    ] {
        ensure_outside_repo(&path)?;
        fs::create_dir_all(&path).context("Cannot create the shader or pipeline cache")?;
        ensure!(
            path.symlink_metadata()?.is_dir(),
            "Use real shader and pipeline cache folders."
        );
    }
    // The guest writes both files directly. A link here would overwrite
    // a different file even if the cache directory itself is real.
    for name in ["precompiled.txt", "precompile-times.txt"] {
        let path = root.join("pipelines").join(name);
        match path.symlink_metadata() {
            Ok(metadata) => ensure!(metadata.is_file(), "Check the pipeline cache files."),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e).context("Cannot inspect the pipeline cache"),
        }
    }
    Ok(())
}

pub(super) fn arguments(
    command: &mut Command,
    action: Action,
    drives: &Drives,
    game: &Path,
    limits: Option<Limits>,
) -> Result<()> {
    command.args(["precompile", "--progress"]);
    match action {
        Action::Translate => command.arg("--translate-only"),
        Action::PrepareUsed => command.args(["--if-needed", "--used-only"]),
        Action::PrepareAll => command.arg("--if-needed"),
        _ => bail!("Choose a shader preparation mode."),
    };
    if let Some(limits) = limits {
        // --jobs replaces the guest's memory cap. Keep within the smaller
        // of the Play worker budget and one job per 1.5 GiB of card budget.
        let workers = u64::from(limits.workers).min(limits.card_mib / 1536).max(1);
        command.arg("--jobs").arg(workers.to_string());
    }
    let mut files = 0;
    for name in crate::model::PRECOMPILE_FILES {
        let path = game.join(name);
        let metadata = match path.symlink_metadata() {
            Ok(metadata) => metadata,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e).context("Cannot read the selected shader files"),
        };
        // A folder argument would make the guest scan it recursively.
        ensure!(
            metadata.is_file(),
            "Preparation needs regular files in the game folder."
        );
        ensure_outside_repo(&path)?;
        command.arg(drives.path(&path).context("Cannot map a shader file")?);
        files += 1;
    }
    ensure!(
        files > 0,
        "No shader input files found in the selected folder."
    );
    Ok(())
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub(super) struct Progress {
    phase: &'static str,
    done: u32,
    total: u32,
    seconds: Option<u32>,
}

fn number(word: &str) -> Option<u32> {
    (!word.is_empty() && word.bytes().all(|b| b.is_ascii_digit()))
        .then(|| word.parse().ok())
        .flatten()
}

fn progress_line(line: &str) -> Option<Progress> {
    let mut parts = line.strip_prefix("progress ")?.split_ascii_whitespace();
    let (done, total) = parts.next()?.split_once('/')?;
    let (done, total) = (number(done)?, number(total)?);
    let phase = match parts.next()? {
        "list" if total == 0 => "Reading pipeline list",
        "shaders" => "Translating shaders",
        "pipelines" => "Building pipelines",
        _ => return None,
    };
    let seconds = match parts.next()? {
        "?" => None,
        n => Some(number(n)?),
    };
    (done <= total && parts.next().is_none()).then_some(Progress {
        phase,
        done,
        total,
        seconds,
    })
}

pub(super) fn progress(log: &str) -> Option<Progress> {
    log.lines().rev().find_map(progress_line)
}

/// Match the guest's terminal records only. A Wine wrapper returning zero
/// without launching the layer cannot mark a preparation as complete.
pub(super) fn summary(action: Action, log: &str) -> Result<String> {
    ensure!(action.preparation(), "Choose a shader preparation mode.");
    let translation = Regex::new(
        r"^precompile: translate only: ([0-9]+) of ([0-9]+) shader containers ready in [0-9]+ s; no pipelines made$",
    )?;
    let pipelines = Regex::new(
        r"^precompile: ([0-9]+) pipelines in [0-9]+ s \([0-9]+/s\): ([0-9]+) compiled, ([0-9]+) already cached$",
    )?;
    let mut result = None;
    let mut missing_stamp = false;
    for line in log.lines() {
        if line.starts_with("precompile: precompiled.txt not written:") {
            missing_stamp = true;
        }
        let message = if let Some(row) = translation.captures(line) {
            ensure!(
                action == Action::Translate,
                "Unexpected translation result."
            );
            let done: u32 = row[1].parse()?;
            let total: u32 = row[2].parse()?;
            ensure!(done <= total, "Unexpected translation counts.");
            if total == 0 {
                "No shader containers found. Check the selected input files.".to_owned()
            } else {
                format!("{done} of {total} shader containers ready.")
            }
        } else if let Some(row) = pipelines.captures(line) {
            ensure!(action != Action::Translate, "Unexpected pipeline result.");
            let total: u32 = row[1].parse()?;
            let compiled: u64 = row[2].parse()?;
            let cached: u64 = row[3].parse()?;
            if total == 0 && compiled == 0 && cached == 0 {
                "No pipelines to build. Play records pipelines for later runs.".to_owned()
            } else {
                format!("{total} pipeline requests. {compiled} compiled, {cached} already cached.")
            }
        } else if line == "precompile: up to date (nothing changed since the last precompile)" {
            ensure!(action != Action::Translate, "Unexpected pipeline stamp.");
            "Cache is up to date.".to_owned()
        } else {
            continue;
        };
        // The layer and its CLI both print a translation summary.
        ensure!(
            result.as_ref().is_none_or(|old| old == &message),
            "Inconsistent preparation results."
        );
        result = Some(message);
    }
    let mut result = result.context("No completion record. Check the guest version and log.")?;
    if missing_stamp {
        result.push_str(" Could not record completion. Check cache permissions.");
    }
    Ok(result)
}
