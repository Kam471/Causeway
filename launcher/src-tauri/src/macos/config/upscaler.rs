//! Map the optional Windows FidelityFX runtime only when explicitly
//! selected for Play. No probes, DLL loading or copying on the Mac.
use super::{Drives, Profile, Selection, pe_characteristics};
use anyhow::{Context, Result, ensure};
use larp_core::ensure_outside_repo;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

const RUNTIME: [&str; 2] = [
    "amd_fidelityfx_loader_dx12.dll",
    "amd_fidelityfx_upscaler_dx12.dll",
];

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Upscaler {
    #[default]
    Layer,
    Game,
    FsrUltraPerformance,
    FsrPerformance,
    FsrBalanced,
    FsrQuality,
    FsrUltraQuality,
    FsrNative,
}

fn folder(package: &Path) -> Result<PathBuf> {
    let path = package.join("play/bin/fsr");
    ensure_outside_repo(&path)?;
    ensure!(
        path.symlink_metadata()?.is_dir()
            && path.canonicalize()?.starts_with(package.canonicalize()?),
        "Use a regular FSR folder inside this package."
    );
    for file in RUNTIME {
        let dll = path.join(file);
        ensure!(
            dll.symlink_metadata()?.is_file() && pe_characteristics(&dll)? & 0x2000 != 0,
            "Expected an x64 Windows library."
        );
    }
    Ok(path)
}

impl Profile {
    pub fn fsr_available(&self) -> bool {
        self.slot(Selection::Package)
            .as_deref()
            .is_some_and(|p| folder(p).is_ok())
    }
}

impl Upscaler {
    /// Changing packages must not opt a new set of DLLs into execution.
    pub(super) fn forget_runtime(&mut self) {
        if *self != Self::Game {
            *self = Self::Layer;
        }
    }

    /// Return whether Play needs an explicitly selected runtime. The
    /// settings preview can inspect the choices without accessing any DLL.
    pub(super) fn choices(self, command: &mut Command, series_s: bool) -> bool {
        let scale = match self {
            Self::Layer => return false,
            Self::Game => {
                command.env("LARP_UPSCALER", "off");
                return false;
            }
            Self::FsrUltraPerformance => "ultra performance",
            Self::FsrPerformance => "performance",
            Self::FsrBalanced => "balanced",
            Self::FsrQuality => "quality",
            Self::FsrUltraQuality => "ultra quality",
            // The layer itself also enforces this limit.
            Self::FsrNative if series_s => "quality",
            Self::FsrNative => "native",
        };
        command
            .env("LARP_UPSCALER", "fsr")
            .env("LARP_UPSCALER_SCALE", scale);
        true
    }
}

pub(super) fn map_runtime(command: &mut Command, drives: &Drives, package: &Path) -> Result<()> {
    let path = folder(package).context(
        "Check the two FSR libraries in play/bin/fsr or select Layer default in Settings → Game.",
    )?;
    let mapped = drives
        .path(&path)
        .context("Cannot map the selected FSR folder into Wine.")?;
    command.env("LARP_FSR_PATH", mapped);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macos::config::Action;
    use crate::macos::tests::Sandbox;
    use std::{collections::BTreeMap, fs, os::unix::fs::symlink};

    fn install(profile: &Profile) -> PathBuf {
        let bin = profile
            .validate(Selection::Package)
            .unwrap()
            .join("play/bin");
        let path = bin.join("fsr");
        fs::create_dir(&path).unwrap();
        let mut header = fs::read(bin.join("larp.exe")).unwrap();
        header[87] |= 0x20;
        for name in RUNTIME {
            fs::write(path.join(name), &header).unwrap();
        }
        path
    }

    fn settings(profile: &Profile, home: &Sandbox, action: Action) -> BTreeMap<String, String> {
        let command = profile.command(&home.desktop().dirs, action).unwrap();
        command
            .get_envs()
            .filter_map(|(k, v)| {
                let key = k.to_str()?;
                matches!(
                    key,
                    "LARP_FSR_PATH" | "LARP_UPSCALER" | "LARP_UPSCALER_SCALE"
                )
                .then_some((key.to_owned(), v?.to_str()?.to_owned()))
            })
            .collect()
    }

    #[test]
    fn runtime_is_selected_per_package_and_only_used_for_play() {
        let home = Sandbox::new();
        let mut p = home.profile();
        let play = Action::Play;
        assert!(!p.fsr_available());
        assert!(settings(&p, &home, play).is_empty());
        p.options.upscaler = Upscaler::Game;
        assert_eq!(
            settings(&p, &home, play),
            BTreeMap::from([("LARP_UPSCALER".into(), "off".into())])
        );
        p.options.upscaler = Upscaler::FsrQuality;
        assert!(p.command(&home.desktop().dirs, play).is_err());
        let path = install(&p);
        assert!(p.fsr_available());
        for action in [
            Action::Graphics,
            Action::Preflight,
            Action::Translate,
            Action::PrepareAll,
        ] {
            assert!(settings(&p, &home, action).is_empty());
        }
        let mapped = Drives::read(p.validate(Selection::Prefix).unwrap())
            .unwrap()
            .path(&path)
            .unwrap();
        for (mode, expected) in [
            (Upscaler::FsrUltraPerformance, "ultra performance"),
            (Upscaler::FsrPerformance, "performance"),
            (Upscaler::FsrBalanced, "balanced"),
            (Upscaler::FsrQuality, "quality"),
            (Upscaler::FsrUltraQuality, "ultra quality"),
            (Upscaler::FsrNative, "native"),
        ] {
            p.options.upscaler = mode;
            let env = settings(&p, &home, play);
            assert_eq!(env["LARP_UPSCALER"], "fsr");
            assert_eq!(env["LARP_FSR_PATH"], mapped);
            assert_eq!(env["LARP_UPSCALER_SCALE"], expected);
        }
        p.options.series_s = true;
        assert_eq!(settings(&p, &home, play)["LARP_UPSCALER_SCALE"], "quality");
        p.choose(Selection::Package, p.slot(Selection::Package).clone());
        assert_eq!(p.options.upscaler, Upscaler::FsrNative);
        p.choose(Selection::Package, None);
        assert_eq!(p.options.upscaler, Upscaler::Layer);
    }

    #[test]
    fn stale_window_cannot_enable_libraries_from_a_different_package_or_replace_controls() {
        let home = Sandbox::new();
        let desktop = home.desktop();
        let mut p = home.profile();
        install(&p);
        let path = p.validate(Selection::Package).unwrap().to_path_buf();
        p.save(&desktop.dirs).unwrap();
        let previous = p.options.clone();
        let mut next = previous.clone();
        next.upscaler = Upscaler::FsrQuality;
        p.choose(Selection::Package, None);
        p.save(&desktop.dirs).unwrap();
        assert!(
            desktop
                .options(Some(&path), previous.clone(), next.clone())
                .is_err()
        );
        assert_eq!(Profile::load(&desktop.dirs).unwrap().options, previous);

        p.choose(Selection::Package, Some(path.clone()));
        p.save(&desktop.dirs).unwrap();
        desktop
            .options(Some(&path), previous.clone(), next.clone())
            .unwrap();
        assert!(
            desktop
                .options(Some(&path), previous.clone(), previous)
                .is_err()
        );
        assert_eq!(Profile::load(&desktop.dirs).unwrap().options, next);
    }

    #[test]
    fn missing_invalid_and_linked_libraries_never_silently_enable_fsr() {
        for kind in 0..4 {
            let home = Sandbox::new();
            let mut p = home.profile();
            let dir = install(&p);
            let dll = dir.join(RUNTIME[1]);
            let file = home.0.join("old");
            fs::rename(&dll, &file).unwrap();
            match kind {
                1 => symlink(file, dll).unwrap(),
                2 => {
                    fs::copy(dir.parent().unwrap().join("larp.exe"), dll).unwrap();
                }
                3 => {
                    let mut header = fs::read(file).unwrap();
                    header[68] = 0;
                    fs::write(dll, header).unwrap();
                }
                _ => {}
            }
            assert!(!p.fsr_available());
            p.options.upscaler = Upscaler::FsrBalanced;
            assert!(p.command(&home.desktop().dirs, Action::Play).is_err());
        }
    }
}
