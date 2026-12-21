//! The Mac profile never opens launcher.json, executes PowerShell, or writes
//! to the Windows package. Only native pickers can change executable paths.
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use larp_core::{config::MacDirs, ensure_outside_repo, i18n};
use serde::{Deserialize, Serialize};

mod controls;
mod library;
mod upscaler;

use super::drives::Drives;
use super::hardware::{Limits, hardware};

pub(super) const TITLE: &str = "game_scarlett_master.exe";
const LAYER: &str = "play/bin/larp.exe";
const MAX_PROFILE_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Selection {
    Game,
    Package,
    Wine,
    Prefix,
}

impl Selection {
    pub const ALL: [Self; 4] = [Self::Game, Self::Package, Self::Wine, Self::Prefix];

    pub fn prompt(self) -> &'static str {
        match self {
            Self::Game => "Choose your game folder",
            Self::Package => "Choose the Causeway folder containing play",
            Self::Wine => "Choose a trusted Wine or CrossOver app, wine or wine64",
            Self::Prefix => "Choose a dedicated Wine prefix containing drive_c",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Check,
    Runtime,
    Loader,
    Files,
    Memory,
    Devices,
    Gamepads,
    Audio,
    Spatial,
    Graphics,
    Preflight,
    Translate,
    PrepareUsed,
    PrepareAll,
    Play,
}

/// How translated shaders walk acceleration structures. Independent of
/// the game's user-facing ray tracing quality setting.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RayWalks {
    #[default]
    Auto,
    Software,
    RequireDxr,
}

#[derive(Clone, Debug, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Options {
    pub series_s: bool,
    pub intro: bool,
    pub frame_rate: Option<u16>,
    pub language: Option<String>,
    #[serde(rename = "d3dMetal")]
    pub d3d_metal: bool,
    pub legacy_memory: bool,
    pub legacy_shaders: bool,
    pub legacy_mesh: bool,
    pub legacy_link: bool,
    pub legacy_replay: bool,
    pub legacy_weights: bool,
    pub legacy_triangle: bool,
    pub ray_walks: RayWalks,
    pub legacy_views: bool,
    pub legacy_rgb32: bool,
    pub legacy_queue: bool,
    pub legacy_index: bool,
    pub library: bool,
    pub legacy_split_unknown: bool,
    pub tiles: bool,
    pub legacy_lock_recovery: bool,
    pub legacy_volume: bool,
    pub legacy_size: bool,
    pub legacy_offsets: bool,
    pub legacy_gradients: bool,
    pub legacy_gather: bool,
    pub light_copy: bool,
    pub present_max: Option<u16>,
    pub legacy_atomics: bool,
    pub legacy_ballot: bool,
    pub umax: bool,
    pub legacy_stores: bool,
    pub legacy_tls: bool,
    pub legacy_reports: bool,
    pub legacy_monitor: bool,
    pub legacy_zero: bool,
    pub legacy_clwb: bool,
    pub split_wide: bool,
    pub legacy_focus: bool,
    pub legacy_keys: bool,
    pub legacy_scroll: bool,
    pub controls: controls::Controls,
    pub legacy_pressure: bool,
    pub legacy_budget: bool,
    pub legacy_output: bool,
    pub legacy_spatial_wait: bool,
    pub spatial_retry: bool,
    pub cushion: bool,
    pub apple_pads: bool,
    pub apple_rumble: bool,
    pub backup_before_play: bool,
    pub stereo_mix: bool,
    pub legacy_avx: bool,
    pub legacy_translator: bool,
    pub shared_limits: bool,
    pub resolution: Option<String>,
    pub borderless: Option<bool>,
    pub upscaler: upscaler::Upscaler,
    pub ray_tracing: Option<String>,
}

impl Options {
    /// The choices that can override a saved menu row. Share this exact
    /// translation with Play even before Wine or a package is selected.
    pub(super) fn play_choices(&self, command: &mut Command) -> bool {
        self.controls.apply(command);
        if let Some(fps) = self.frame_rate {
            command.env("LARP_FRAME_RATE", fps.to_string());
        }
        if let Some(borderless) = self.borderless {
            command.env("LARP_FULLSCREEN", if borderless { "on" } else { "off" });
        }
        if let Some(resolution) = &self.resolution {
            command.env("LARP_RESOLUTION", resolution);
        }
        if let Some(ray_tracing) = &self.ray_tracing {
            command.env("LARP_RAY_TRACING", ray_tracing);
        }
        self.upscaler.choices(command, self.series_s)
    }

    pub fn validate(&self) -> Result<()> {
        self.controls.validate()?;
        ensure!(
            matches!(self.frame_rate, None | Some(30 | 40 | 60)),
            "Choose 30, 40, 60 or the in-game frame rate."
        );
        if let Some(tag) = &self.language {
            ensure!(
                i18n::languages().any(|(t, _)| t == tag),
                "Choose a supported menu language."
            );
        }
        ensure!(
            self.resolution
                .as_deref()
                .is_none_or(|value| larp_core::display::OUTPUTS
                    .iter()
                    .any(|mode| mode.name == value)),
            "Choose a listed resolution or the in-game setting."
        );
        ensure!(
            matches!(self.present_max, None | Some(720 | 1080 | 1440)),
            "Choose a listed presentation limit or Off."
        );
        ensure!(
            matches!(
                self.ray_tracing.as_deref(),
                None | Some("off" | "reduced" | "full")
            ),
            "Choose a listed ray tracing setting."
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    game: Option<PathBuf>,
    package: Option<PathBuf>,
    wine: Option<PathBuf>,
    prefix: Option<PathBuf>,
    pub options: Options,
}

#[derive(Serialize)]
pub struct Location {
    selection: Selection,
    path: Option<PathBuf>,
    problem: Option<String>,
}

impl Location {
    pub(super) fn kind(&self) -> Selection {
        self.selection
    }

    pub(super) fn ready(&self) -> bool {
        self.path.is_some() && self.problem.is_none()
    }
}

impl Profile {
    pub(super) fn review(&self) -> Result<Option<String>> {
        use sha2::{Digest, Sha256};
        if !larp_core::switch_on("LARP_APPLE_REVIEW") {
            return Ok(None);
        }
        let bytes = serde_json::to_vec(self)?;
        Ok(Some(format!("{:x}", Sha256::digest(bytes))))
    }

    pub fn cache_dir(&self, dirs: &MacDirs) -> PathBuf {
        if self.options.d3d_metal {
            dirs.cache.join("d3dmetal")
        } else {
            dirs.cache.clone()
        }
    }

    pub fn load(dirs: &MacDirs) -> Result<Self> {
        let path = dirs.support.join("macos.json");
        ensure_outside_repo(&path)?;
        let file = match File::open(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            other => other?,
        };
        // A valid JSON prefix followed by more data must not become a
        // truncated profile that the next edit silently overwrites.
        let mut bytes = Vec::new();
        file.take(MAX_PROFILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() <= MAX_PROFILE_BYTES,
            "macos.json exceeds 64 KiB."
        );
        let mut profile: Self = serde_json::from_slice(&bytes)
            .context("Cannot read macos.json. Move it out of the settings folder and try again.")?;
        // The original Mac page offered this text but the guest ignored
        // it. Keep the effective setting. Do not write during a read.
        if profile.options.resolution.as_deref() == Some("1600x900") {
            profile.options.resolution = None;
        }
        profile.options.validate()?;
        Ok(profile)
    }

    pub fn save(&self, dirs: &MacDirs) -> Result<()> {
        self.options.validate()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        ensure!(
            bytes.len() <= MAX_PROFILE_BYTES,
            "macos.json would exceed 64 KiB."
        );
        ensure_outside_repo(&dirs.support)?;
        fs::create_dir_all(&dirs.support)?;
        let path = dirs.support.join("macos.json");
        let temp = dirs
            .support
            .join(format!("macos-{}.tmp", std::process::id()));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&temp)?;
        let result = (|| -> Result<()> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&temp, path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    pub(super) fn slot(&self, selection: Selection) -> &Option<PathBuf> {
        match selection {
            Selection::Game => &self.game,
            Selection::Package => &self.package,
            Selection::Wine => &self.wine,
            Selection::Prefix => &self.prefix,
        }
    }

    pub fn choose(&mut self, selection: Selection, path: Option<PathBuf>) {
        if selection == Selection::Package && self.package != path {
            self.options.upscaler.forget_runtime();
        }
        let slot = match selection {
            Selection::Game => &mut self.game,
            Selection::Package => &mut self.package,
            Selection::Wine => &mut self.wine,
            Selection::Prefix => &mut self.prefix,
        };
        *slot = path;
    }

    pub fn crossover(&self) -> bool {
        self.wine.as_deref().is_some_and(super::crossover::selected)
    }

    pub fn locations(&self, dirs: &MacDirs) -> Vec<Location> {
        let drives = self.validate(Selection::Prefix).and_then(Drives::read);
        let check = |selection| -> Result<()> {
            if selection == Selection::Prefix {
                if self.crossover() {
                    let prefix = self
                        .prefix
                        .as_deref()
                        .context("Choose an existing CrossOver bottle.")?;
                    super::crossover::bottle(dirs, prefix)?;
                }
                let drives = drives.as_ref().map_err(|e| anyhow::anyhow!("{e:#}"))?;
                drives
                    .path(&dirs.data)
                    .context("Cannot map the Mac data folder")?;
                drives
                    .path(&self.cache_dir(dirs))
                    .context("Cannot map the Mac cache folder")?;
                return Ok(());
            }
            let path = self.validate(selection)?;
            if let Ok(drives) = &drives {
                match selection {
                    Selection::Game => {
                        drives.path(&path.join(TITLE))?;
                    }
                    Selection::Package => {
                        drives.path(&path.join(LAYER))?;
                    }
                    _ => {}
                }
            }
            Ok(())
        };
        Selection::ALL
            .into_iter()
            .map(|selection| Location {
                selection,
                path: self.slot(selection).clone(),
                problem: check(selection).err().map(|e| format!("{e:#}")),
            })
            .collect()
    }

    pub(super) fn validate(&self, selection: Selection) -> Result<&Path> {
        let path = self
            .slot(selection)
            .as_deref()
            .context(selection.prompt())?;
        ensure!(path.is_absolute(), "Choose an absolute path.");
        ensure_outside_repo(path)?;
        match selection {
            Selection::Game => {
                ensure_outside_repo(&path.join("MicrosoftGame.Config"))?;
                ensure!(
                    path.join("MicrosoftGame.Config").is_file(),
                    "Missing MicrosoftGame.Config. Choose the game folder."
                );
                check_pe(&path.join(TITLE))
                    .context("Check game_scarlett_master.exe in the game folder")?;
            }
            Selection::Package => {
                check_pe(&path.join(LAYER))
                    .context("Choose the Windows package containing play/bin/larp.exe")?;
            }
            Selection::Wine => {
                if path.is_dir() && path.extension().is_some_and(|ext| ext == "app") {
                    bail!(
                        "Select the resolved Wine executable inside the app, not the .app bundle. For CrossOver use {}/Contents/SharedSupport/CrossOver/bin/wine; for standard Wine use the wine or wine64 executable inside Contents/Resources.",
                        path.display()
                    );
                }
                ensure!(
                    matches!(
                        path.file_name().and_then(|s| s.to_str()),
                        Some("wine" | "wine64")
                    ),
                    "Choose the wine or wine64 executable inside a configured Wine installation."
                );
                ensure!(
                    path.is_file() && path.metadata()?.permissions().mode() & 0o111 != 0,
                    "The selected Wine file is missing or not executable."
                );
            }
            Selection::Prefix => {
                for child in ["system.reg", "drive_c", "dosdevices"] {
                    ensure_outside_repo(&path.join(child))?;
                }
                ensure!(
                    path.join("drive_c").is_dir() && path.join("system.reg").is_file(),
                    "Choose an initialized Wine prefix with drive_c and system.reg."
                );
            }
        }
        Ok(path)
    }

    /// Prepare direct argv and environment values. Never run a shell or inherit
    /// a Windows tuning profile, a mod list or a co-op invite from the parent.
    pub fn command(&self, dirs: &MacDirs, action: Action) -> Result<Command> {
        self.command_with_limits(dirs, action, hardware().limits)
    }

    pub(super) fn command_with_limits(
        &self,
        dirs: &MacDirs,
        action: Action,
        limits: Option<Limits>,
    ) -> Result<Command> {
        self.options.validate()?;
        let package = self.validate(Selection::Package)?;
        let wine = self.validate(Selection::Wine)?;
        let prefix = self.validate(Selection::Prefix)?;
        let drives = Drives::read(prefix)?;
        let cache = self.cache_dir(dirs);
        for dir in [&dirs.data, &dirs.cache, &cache, &dirs.logs] {
            ensure_outside_repo(dir)?;
        }
        let mut command = Command::new(wine);
        command.env_remove("CAUSEWAY_METAL_RUNTIME");
        super::crossover::configure(&mut command, dirs, wine, prefix)?;
        command.current_dir(package.join("play")).arg(
            drives
                .path(&package.join(LAYER))
                .context("Cannot map the layer executable")?,
        );
        for (key, _) in std::env::vars_os() {
            if key
                .as_encoded_bytes()
                .get(..5)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"LARP_"))
            {
                command.env_remove(key);
            }
        }
        command
            .env(
                "LARP_DATA_DIR",
                drives
                    .path(&dirs.data)
                    .context("Cannot map the Mac data folder")?,
            )
            .env(
                "LARP_CACHE_DIR",
                drives
                    .path(&cache)
                    .context("Cannot map the Mac cache folder")?,
            );
        if self.options.d3d_metal {
            // The chosen runtime owns DLL selection. Never copy libraries
            // into a prefix or replace its WINEDLLOVERRIDES here.
            command
                .env("ROSETTA_ADVERTISE_AVX", "1")
                .env("LARP_D3DMETAL", "1");
            if self.options.legacy_mesh {
                command.env("LARP_METAL_MESH_GUARD", "0");
            }
            if self.options.legacy_link {
                command.env("LARP_METAL_MESH_LINK", "0");
            }
            if self.options.legacy_replay {
                command.env("LARP_METAL_MESH_REPLAY", "0");
            }
            if self.options.legacy_weights {
                command.env("LARP_METAL_MESH_WEIGHTS", "0");
            }
            if self.options.legacy_triangle {
                command.env("LARP_METAL_TRIANGLE_WEIGHTS", "0");
            }
            match self.options.ray_walks {
                RayWalks::Auto => {}
                RayWalks::Software => {
                    command.env("LARP_SOFT_RT", "1");
                }
                RayWalks::RequireDxr => {
                    command.env("LARP_METAL_AUTO_RT", "0");
                }
            }
            if self.options.legacy_views {
                command.env("LARP_METAL_VIEW_FILLS", "0");
            }
            if self.options.legacy_rgb32 {
                command.env("LARP_METAL_RGB32", "0");
            }
            if self.options.legacy_queue {
                command.env("LARP_METAL_QUEUE_RECOVERY", "0");
            }
            if self.options.legacy_index {
                command.env("LARP_METAL_SHADER_INDEX", "0");
            }
            if self.options.library && library::uses_pipelines(action) {
                command
                    .env("LARP_METAL_PIPELINE_LIBRARY", "1")
                    .env("CAUSEWAY_METAL_RUNTIME", library::stamp(wine, prefix));
            }
            if self.options.legacy_split_unknown {
                command.env("LARP_METAL_SPLIT_UNKNOWN", "0");
            }
            if self.options.tiles && matches!(action, Action::Graphics | Action::Play) {
                command.env("LARP_METAL_TILES", "1");
            }
            if self.options.legacy_lock_recovery {
                command.env("LARP_METAL_LOCK_RECOVERY", "0");
            }
            if self.options.legacy_volume {
                command.env("LARP_METAL_VOLUME_READS", "0");
            }
            if self.options.legacy_size {
                command.env("LARP_METAL_UAV_SIZE", "0");
            }
            if self.options.legacy_offsets {
                command.env("LARP_METAL_SAMPLE_OFFSETS", "0");
            }
            if self.options.legacy_gradients {
                command.env("LARP_METAL_GRADIENTS", "0");
            }
            if self.options.legacy_gather {
                command.env("LARP_METAL_GATHER", "0");
            }
            if self.options.light_copy {
                command.env("LARP_METAL_LIGHT_COPY", "1");
            }
            if self.options.legacy_atomics {
                command.env("LARP_METAL_ATOMIC_LOCKS", "0");
            }
            if self.options.legacy_ballot {
                command.env("LARP_METAL_LOCK_BALLOT", "0");
            }
            if self.options.umax {
                command.env("LARP_METAL_ATOMIC_UMAX", "1");
            }
        }
        if self.options.stereo_mix
            && matches!(action, Action::Play | Action::Preflight | Action::Spatial)
        {
            command.env("LARP_WINE_PCM", "1");
            if self.options.cushion && matches!(action, Action::Play | Action::Spatial) {
                command.env("LARP_WINE_PCM_BUFFER", "1");
            }
        }
        if self.options.legacy_memory {
            command.env("LARP_WINE_XMEM", "0");
        }
        if self.options.legacy_zero {
            command.env("LARP_ROSETTA_ZERO", "0");
        }
        if self.options.legacy_clwb {
            command.env("LARP_ROSETTA_CLWB", "0");
        }
        if self.options.split_wide {
            command.env("LARP_ROSETTA_WIDE", "1");
        }
        if self.options.legacy_focus {
            command.env("LARP_ROSETTA_FOCUS", "0");
        }
        if self.options.legacy_keys {
            command.env("LARP_ROSETTA_KEYS", "0");
        }
        if self.options.legacy_scroll {
            command.env("LARP_ROSETTA_SCROLL", "0");
        }
        if self.options.legacy_pressure {
            command.env("LARP_APPLE_PRESSURE", "0");
        }
        if self.options.legacy_output {
            command.env("LARP_WINE_PCM_FOLLOW", "0");
        }
        if self.options.spatial_retry
            && !self.options.stereo_mix
            && matches!(action, Action::Play | Action::Preflight | Action::Spatial)
        {
            command.env("LARP_WINE_SPATIAL_RETRY", "1");
        }
        if action == Action::Spatial && !self.options.stereo_mix && self.options.legacy_spatial_wait
        {
            command.env("LARP_WINE_SPATIAL_WAIT", "0");
        }
        if self.options.legacy_avx {
            command.env("LARP_ROSETTA_AVX", "0");
        }
        if self.options.legacy_translator {
            command.env("LARP_CROSSARCH_DETECT", "0");
        }
        if self.options.legacy_stores {
            command.env("LARP_ROSETTA_STORES", "0");
        }
        if self.options.legacy_reports {
            command.env("LARP_CRASH_RECORD", "0");
        }
        if self.options.legacy_tls {
            command.env("LARP_WINE_TLS_UNLOAD", "0");
        }
        if self.options.legacy_shaders {
            command.env("LARP_WINE_HLSL", "0");
        }
        if action != Action::Play {
            command.env("LARP_NO_MESSAGEBOX", "1");
        }
        if !action.needs_game() {
            match action {
                Action::Check => command.arg("config"),
                Action::Runtime => command.arg("guest-check"),
                Action::Loader => command.args(["guest-check", "--loader"]),
                Action::Files => command.args(["guest-check", "--files"]),
                Action::Memory => command.args(["guest-check", "--memory"]),
                Action::Devices => command.args(["guest-check", "--devices"]),
                Action::Gamepads => command.args(["guest-check", "--gamepads"]),
                Action::Audio => command.args(["guest-check", "--audio"]),
                Action::Spatial => command.args(["guest-check", "--spatial"]),
                Action::Graphics => command.args(["guest-check", "--present"]),
                Action::Play
                | Action::Preflight
                | Action::Translate
                | Action::PrepareUsed
                | Action::PrepareAll => unreachable!(),
            };
            return Ok(command);
        }
        let game = self.validate(Selection::Game)?;
        let replacements = package.join("play/bin/shader-replace-200");
        let shaders = if replacements.is_dir() {
            ensure_outside_repo(&replacements)?;
            drives
                .path(&replacements)
                .context("Cannot map shader replacements")?
        } else {
            "0".to_owned()
        };
        command
            .env("LARP_SHADER_REPLACE", shaders)
            // An existing Windows folder can contain installed add-ons.
            // VISE defaults to auto-detection even with a clean environment.
            .env("LARP_NATIVE_MODS", "0")
            .env("LARP_MODS_ONLY", "0")
            .env("LARP_VISE", "0")
            .env(
                "LARP_GAME_DIR",
                drives.path(game).context("Cannot map the game folder")?,
            );
        if action.preparation() {
            let limits = if self.options.shared_limits {
                Some(limits.context("Cannot read unified memory limits. Check Mac setup.")?)
            } else {
                None
            };
            super::preparation::arguments(&mut command, action, &drives, game, limits)?;
            return Ok(command);
        }
        command.arg("run").arg(
            drives
                .path(&game.join(TITLE))
                .context("Cannot map the game executable")?,
        );
        if action == Action::Preflight {
            // The CLI stops after binding unless --execute is present.
            // Keep this path separate from all execution and title options.
            if self.options.series_s {
                command.args(["--console", "series-s"]);
            }
            return Ok(command);
        }
        command.arg("--execute");
        if self.options.legacy_monitor {
            command.env("LARP_FPS_MONITOR", "0");
        }
        if self.options.play_choices(&mut command) {
            upscaler::map_runtime(&mut command, &drives, package)?;
        }
        if self.options.series_s {
            command.args(["--console", "series-s"]);
        }
        if self.options.d3d_metal
            && let Some(max) = self.options.present_max
        {
            command.env("LARP_METAL_PRESENT_MAX", max.to_string());
        }
        if self.options.shared_limits {
            let limits = limits.context(
                "Cannot read unified memory limits. Turn off shared memory limits in Mac setup.",
            )?;
            let limits = limits.for_profile(self.options.legacy_budget);
            command
                .arg("--card-budget")
                .arg(limits.card_mib.to_string())
                .env(
                    "LARP_APPLE_BUDGET",
                    if self.options.legacy_budget { "0" } else { "1" },
                )
                .env("LARP_PIPELINE_WORKERS", limits.workers.to_string());
            if limits.stream_mib > 0 {
                command
                    .arg("--stream-budget")
                    .arg(limits.stream_mib.to_string());
            }
        }
        if let Some(tag) = &self.options.language {
            command.env(i18n::LANGUAGE, tag);
        }
        command.arg("--");
        if !self.options.intro {
            command.arg("-skipToIIS");
        }
        Ok(command)
    }
}

// Check only the DOS and NT header fields needed to reject a wrong executable.
// Do not load a game image into memory or claim that this verifies its build.
pub(super) fn check_pe(path: &Path) -> Result<()> {
    pe_characteristics(path).map(|_| ())
}

fn pe_characteristics(path: &Path) -> Result<u16> {
    ensure_outside_repo(path)?;
    ensure!(path.is_file(), "File not found.");
    let mut file = File::open(path)?;
    let mut dos = [0; 64];
    file.read_exact(&mut dos)?;
    ensure!(&dos[..2] == b"MZ", "Expected a Windows executable.");
    let offset = u32::from_le_bytes(dos[60..].try_into()?);
    file.seek(SeekFrom::Start(u64::from(offset)))?;
    let mut nt = [0; 26];
    file.read_exact(&mut nt)?;
    ensure!(
        &nt[..4] == b"PE\0\0"
            && u16::from_le_bytes([nt[4], nt[5]]) == 0x8664
            && u16::from_le_bytes([nt[24], nt[25]]) == 0x20b,
        "Expected an x64 Windows executable."
    );
    Ok(u16::from_le_bytes([nt[22], nt[23]]))
}
