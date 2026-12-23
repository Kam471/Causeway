//! Only measured facts and fixed step keys are exported. Paths, native
//! device labels, command lines, and all error text stay outside the file.
use super::*;
#[cfg(target_os = "macos")]
use crate::macos::hardware::{safe_chip, safe_os};
use anyhow::Context;
use serde_json::json;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;

pub(super) struct Report(Value);

impl Report {
    pub fn new(options: Options) -> Self {
        let (revision, modified) = crate::macos::hardware::source();
        Self(json!({
            "source": "launcher",
            "checkout": revision,
            "modified": modified,
            "launcherVersion": env!("CARGO_PKG_VERSION"),
            "kitGuest": null,
            "guestRequested": options.wine,
            "rosettaRequested": options.rosetta,
            "loaderRequested": options.loader,
            "filesRequested": options.wine,
            "gamepadsRequested": options.wine,
            "audioRequested": options.audio,
            "spatialRequested": options.audio,
            "graphicsRequested": options.graphics,
            "steps": {},
            "hardware": null,
            "guest": {},
            "indexedCases": null,
            "generatedCases": null,
            "compositedPixels": null,
            "sampleValues": null,
            "gradientValues": null,
        }))
    }

    pub fn record(&mut self, step: Stage, trial: &Trial) {
        let status = match trial.end {
            End::Cancelled | End::Changed => return,
            End::Passed => "pass",
            End::Timeout | End::Failed => "fail",
        };
        self.0["steps"][step.key()] = status.into();
        if let Some(name) = step.key().strip_prefix("Wine ")
            && trial.facts.is_object()
        {
            self.0["guest"][name] = trial.facts.clone();
        }
    }

    pub fn native_count(&mut self, stage: Stage, line: &str) -> Result<()> {
        if stage == Stage::Sampling {
            ensure!(
                line == "416 sample offset values matched across 13 cases. 384 gradient values matched across 12 cases.",
                "Incomplete Metal sample offset or gradient check"
            );
            self.0["sampleValues"] = 416.into();
            self.0["gradientValues"] = 384.into();
        }
        if stage == Stage::Planes {
            ensure!(
                line == "20992 composited pixels matched across 7 passes.",
                "Incomplete Metal composition check"
            );
            self.0["compositedPixels"] = 20992.into();
        }
        if matches!(stage, Stage::Indexed | Stage::Generated) {
            let count = line
                .split_once(' ')
                .and_then(|(n, _)| n.parse::<u32>().ok())
                .filter(|n| matches!(n, 4 | 8 | 12 | 16))
                .context("Unexpected indexed draw count")?;
            if stage == Stage::Indexed {
                self.0["indexedCases"] = count.into();
            } else {
                self.0["generatedCases"] = count.into();
                ensure!(
                    self.0["indexedCases"].is_null() || self.0["indexedCases"] == count,
                    "Indexed sample counts disagree"
                );
            }
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    pub fn hardware(&mut self) -> Result<()> {
        let info = larp_gpu::metal::system_info();
        let device = info.device.context("No Metal device")?;
        self.0["hardware"] = json!({
            "macOS": safe_os(info.os.as_deref()),
            "chip": safe_chip(info.cpu.as_deref()),
            "memoryMiB": info.memory_mib,
            "logicalCPUs": info.logical_cpus,
            "appleGPUFamily": device.family,
            "recommendedMiB": device.working_set_mib,
            "maxBufferMiB": device.max_buffer_mib,
            "bcTextures": device.bc_textures,
            "rayTracingAPI": device.ray_queries,
            "sampleCounts": device.sample_counts,
        });
        Ok(())
    }

    /// Make one private directory per batch. Publish the leaf to Finder
    /// only after a complete file is flushed. A failed write drops the
    /// temporary directory and never replaces an earlier report.
    pub fn save(mut self, dirs: &MacDirs, view: &View) -> Result<PathBuf> {
        self.0["ok"] = view.passed().into();
        self.0["cancelled"] = view.cancelled.into();
        larp_core::ensure_outside_repo(&dirs.logs)?;
        fs::create_dir_all(&dirs.logs)?;
        ensure!(
            dirs.logs.symlink_metadata()?.is_dir(),
            "Expected a local logs folder"
        );
        let prefix = chrono::Local::now()
            .format("Checks-%Y%m%d-%H%M%S-")
            .to_string();
        let folder = tempfile::Builder::new()
            .prefix(&prefix)
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(&dirs.logs)?;
        let path = folder.path().join("summary.json");
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)?;
        serde_json::to_writer_pretty(&mut file, &self.0)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        drop(file);
        Ok(folder.keep().join("summary.json"))
    }
}
