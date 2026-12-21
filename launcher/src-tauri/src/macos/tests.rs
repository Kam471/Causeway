//! Default tests launch only a temporary argument recorder. Neither PE
//! fixture contains code. The ignored integration test requires a real
//! Wine installation, a dedicated prefix and a locally built test guest.
use super::config::{Action, RayWalks, Selection};
use super::*;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub(super) struct Sandbox(pub(super) PathBuf);

impl Sandbox {
    pub(super) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "causeway-mac-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub(super) fn desktop(&self) -> Desktop {
        Desktop {
            dirs: MacDirs::new(&self.0),
            session: Mutex::default(),
        }
    }

    pub(super) fn profile(&self) -> Profile {
        let package = self.0.join("Windows install");
        let game = self.0.join("Gäme & $(echo shell)");
        let prefix = self.0.join("prefix");
        let wine = self.0.join("wine64");
        for dir in [
            package.join("play/bin"),
            game.clone(),
            prefix.join("drive_c"),
            prefix.join("dosdevices"),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        symlink("/", prefix.join("dosdevices/z:")).unwrap();
        fs::write(prefix.join("system.reg"), "").unwrap();
        fs::write(game.join("MicrosoftGame.Config"), "").unwrap();
        header(&game.join("game_scarlett_master.exe"), 0x8664);
        header(&package.join("play/bin/larp.exe"), 0x8664);
        fs::write(
            &wine,
            r#"#!/bin/sh
printf '\033[32m%s\033[0m\n' "$@"
printf 'cache=%s\n' "$LARP_CACHE_DIR" >&2
i=0
while [ ! -f "$WINEPREFIX/done" ] && [ "$i" -lt 100 ]; do
    sleep 0.02
    i=$((i+1))
done
exit 7
"#,
        )
        .unwrap();
        fs::set_permissions(&wine, fs::Permissions::from_mode(0o700)).unwrap();
        let mut profile = Profile::default();
        for (field, value) in [
            (Selection::Game, game),
            (Selection::Package, package),
            (Selection::Wine, wine),
            (Selection::Prefix, prefix),
        ] {
            profile.choose(field, Some(value));
        }
        profile
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn header(path: &Path, machine: u16) {
    let mut bytes = [0u8; 90];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60] = 64;
    bytes[64..68].copy_from_slice(b"PE\0\0");
    bytes[68..70].copy_from_slice(&machine.to_le_bytes());
    bytes[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
    fs::write(path, bytes).unwrap();
}

pub(super) fn wine_profile() -> Profile {
    let mut profile = Profile::default();
    for (selection, key) in [
        (Selection::Package, "CAUSEWAY_TEST_PACKAGE"),
        (Selection::Wine, "CAUSEWAY_TEST_WINE"),
        (Selection::Prefix, "CAUSEWAY_TEST_PREFIX"),
    ] {
        profile.choose(selection, Some(std::env::var_os(key).expect(key).into()));
    }
    profile
}

#[test]
#[ignore = "requires CAUSEWAY_TEST_PACKAGE, CAUSEWAY_TEST_WINE and CAUSEWAY_TEST_PREFIX"]
fn wine_guest_receives_the_mapped_mac_profile() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = wine_profile();
    let mut session = Session::default();
    let mut actions = vec![
        Action::Check,
        Action::Runtime,
        Action::Files,
        Action::Memory,
        Action::Devices,
        Action::Gamepads,
    ];
    if std::env::var("CAUSEWAY_TEST_LOADER").as_deref() == Ok("1") {
        actions.push(Action::Loader);
    }
    if std::env::var("CAUSEWAY_TEST_AUDIO").as_deref() == Ok("1") {
        actions.push(Action::Audio);
    }
    if std::env::var("CAUSEWAY_TEST_SPATIAL").as_deref() == Ok("1") {
        actions.push(Action::Spatial);
        profile.options.stereo_mix = std::env::var("CAUSEWAY_TEST_STEREO").as_deref() == Ok("1");
        profile.options.spatial_retry =
            std::env::var("CAUSEWAY_TEST_SPATIAL_RETRY").as_deref() == Ok("1");
        profile.options.cushion = std::env::var("CAUSEWAY_TEST_CUSHION").as_deref() == Ok("1");
    }
    for action in actions {
        let command = profile.command(&dirs, action).unwrap();
        session.start(&dirs, &profile, action).unwrap();
        let start = Instant::now();
        let status = loop {
            let status = session.status().unwrap();
            if !status.running {
                break status;
            }
            if start.elapsed() >= Duration::from_secs(120) {
                session.stop_test(status.id).unwrap();
                panic!("Guest check timed out");
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(
            status.exit.as_deref(),
            Some("Finished successfully."),
            "{}",
            status.output
        );
        if action == Action::Check {
            for (key, label) in [
                ("LARP_CACHE_DIR", "cache_dir"),
                ("LARP_DATA_DIR", "data_dir"),
            ] {
                let (_, path) = command.get_envs().find(|(k, _)| *k == key).unwrap();
                let expected = path.unwrap().to_str().unwrap();
                assert!(
                    status
                        .output
                        .lines()
                        .any(|line| line.starts_with(label) && line.ends_with(expected)),
                    "Wrong {label}"
                );
            }
        } else {
            assert!(status.output.contains("Guest checks passed."));
            let facts = facts::extract(action, &status.output);
            if action == Action::Runtime {
                assert_eq!(facts["cpuV3"], true);
                assert_eq!(facts["exception"], true);
                assert!(facts["clockHz"].as_u64().is_some());
            }
            if action == Action::Files {
                assert_eq!(facts["bytesPerFile"], larp_core::file_probe::LEN);
                for folder in [&dirs.data, &profile.cache_dir(&dirs)] {
                    assert!(!folder.read_dir().unwrap().any(|entry| {
                        entry
                            .unwrap()
                            .file_name()
                            .to_string_lossy()
                            .starts_with(larp_core::file_probe::PREFIX)
                    }));
                }
            }
            if action == Action::Loader {
                assert_eq!(facts["workers"], 4);
                assert_eq!(facts["afterUnload"], true);
                assert_eq!(facts["reportPairs"], 256);
            }
            if action == Action::Memory {
                assert_eq!(facts["stores"], 34);
                assert_eq!(facts["clears"], 12);
                assert_eq!(facts["writeBacks"], 20);
                assert_eq!(facts["aliases"], true);
                assert_eq!(facts["partialCommit"], true);
                assert!(facts["pageBytes"].as_u64().is_some());
                assert!(status.output.contains("partial commit preserved"));
                assert!(status.output.contains("34 write-watch cases"));
                assert!(status.output.contains("99 write-watch cases"));
                assert_eq!(facts["wideStores"], 99);
                assert_eq!(facts["pressureChecks"], 8);
                assert!(status.output.contains("12 write-watch cases"));
            }
            if action == Action::Spatial {
                assert_eq!(facts["objects"], 2);
                assert_eq!(facts["stereoMix"], profile.options.stereo_mix);
                assert_eq!(
                    facts["retryAttempts"].as_u64().is_some(),
                    profile.options.spatial_retry && !profile.options.stereo_mix
                );
                assert_eq!(
                    facts["bufferRestart"] == true,
                    profile.options.stereo_mix && profile.options.cushion
                );
                assert_eq!(
                    facts["outputRecovery"],
                    profile.options.stereo_mix && !profile.options.legacy_output
                );
                assert_eq!(facts["updates"], 48);
                assert_eq!(facts["sampleHz"], 48000);
            }
            if action == Action::Audio {
                assert_eq!(facts["restart"], true);
                assert!(facts["bufferFrames"].as_u64().is_some());
                assert!(facts["sampleHz"].as_u64().is_some());
                assert!(status.output.contains("before and after restart"));
            }
            if action == Action::Gamepads {
                assert_eq!(facts["packets"], 32);
                assert_eq!(facts["motorReplies"], 32);
                assert_eq!(facts["slots"], 4);
            }
            if action == Action::Devices {
                assert_eq!(facts["inputMasks"], 16384);
                assert_eq!(facts["shortcutCases"], 30);
                assert_eq!(facts["wheelCases"], 240);
                for key in [
                    "audioOutput",
                    "rawInput",
                    "xinput",
                    "rosettaFocus",
                    "rosettaKeys",
                    "rosettaScroll",
                ] {
                    assert!(facts[key].is_boolean(), "missing {key}");
                }
                for kind in ["WASAPI:", "Raw Input:", "XInput:"] {
                    assert!(status.output.contains(kind));
                }
            }
        }
    }
}

#[test]
fn mac_settings_are_separate_and_atomic() {
    let home = Sandbox::new();
    let desktop = home.desktop();
    let dirs = &desktop.dirs;
    assert_eq!(Profile::load(dirs).unwrap(), Profile::default());
    assert!(!dirs.support.exists());
    let original = home.profile();
    original.save(dirs).unwrap();
    assert_eq!(Profile::load(dirs).unwrap(), original);
    for bad in [
        Options {
            frame_rate: Some(99),
            ..Default::default()
        },
        Options {
            language: Some("unsupported".into()),
            ..Default::default()
        },
    ] {
        assert!(desktop.edit(|p| p.options = bad).is_err());
        assert_eq!(Profile::load(dirs).unwrap(), original);
    }
    assert!(!dirs.support.join("launcher.json").exists());
    assert!(!dirs.data.exists());
    let path = dirs.support.join("macos.json");
    fs::write(&path, "{").unwrap();
    assert!(desktop.edit(|p| p.choose(Selection::Game, None)).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "{");
}

#[test]
fn an_oversize_profile_cannot_be_truncated_or_overwritten() {
    let home = Sandbox::new();
    let desktop = home.desktop();
    let dirs = &desktop.dirs;
    fs::create_dir_all(&dirs.support).unwrap();
    let path = dirs.support.join("macos.json");
    let mut data = b"{}".to_vec();
    data.resize(64 * 1024, b' ');
    fs::write(&path, &data).unwrap();
    assert_eq!(Profile::load(dirs).unwrap(), Profile::default());
    data.push(b'!');
    fs::write(&path, &data).unwrap();
    assert!(desktop.edit(|p| p.options.intro = true).is_err());
    assert_eq!(fs::read(&path).unwrap(), data);
}

#[test]
fn previously_ignored_size_keeps_the_game_choice_without_editing_the_profile() {
    let home = Sandbox::new();
    let desktop = home.desktop();
    fs::create_dir_all(&desktop.dirs.support).unwrap();
    let file = desktop.dirs.support.join("macos.json");
    let old = br#"{"options":{"resolution":"1600x900","frameRate":40}}"#;
    fs::write(&file, old).unwrap();
    let profile = Profile::load(&desktop.dirs).unwrap();
    assert_eq!(profile.options.resolution, None);
    assert_eq!(profile.options.frame_rate, Some(40));
    assert_eq!(profile.options.borderless, None);
    assert_eq!(fs::read(&file).unwrap(), old);
    for invalid in ["1600x900", "2880x1801", "1920x1080 ", ""] {
        let options = Options {
            resolution: Some(invalid.to_owned()),
            ..Options::default()
        };
        assert!(options.validate().is_err());
    }
    fs::write(&file, br#"{"options":{"resolution":"2560x1601"}}"#).unwrap();
    assert!(Profile::load(&desktop.dirs).is_err());
}

#[test]
fn supported_display_sizes_and_window_styles_only_reach_play() {
    let home = Sandbox::new();
    let desktop = home.desktop();
    let mut profile = home.profile();
    let launch = |p: &Profile, action| {
        p.command(&desktop.dirs, action)
            .unwrap()
            .get_envs()
            .filter_map(|(name, value)| {
                Some((name.to_str()?.to_owned(), value?.to_str()?.to_owned()))
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let overview = desktop.overview().unwrap();
    assert_eq!(
        overview.resolutions.len(),
        larp_core::display::OUTPUTS.len()
    );
    let original = launch(&profile, Action::Play);
    assert!(!original.contains_key("LARP_FULLSCREEN"));
    assert!(!original.contains_key("LARP_RESOLUTION"));
    assert!(!original.contains_key("LARP_METAL_PRESENT_MAX"));
    for mode in overview.resolutions {
        profile.options.resolution = Some(mode.to_owned());
        for borderless in [false, true] {
            profile.options.borderless = Some(borderless);
            let play = launch(&profile, Action::Play);
            assert_eq!(play["LARP_RESOLUTION"], mode);
            assert_eq!(
                play["LARP_FULLSCREEN"],
                if borderless { "on" } else { "off" }
            );
        }
    }
    for cap in [720, 1080, 1440] {
        profile.options.present_max = Some(cap);
        for metal in [false, true] {
            profile.options.d3d_metal = metal;
            let play = launch(&profile, Action::Play);
            assert_eq!(
                play.get("LARP_METAL_PRESENT_MAX").cloned(),
                metal.then(|| cap.to_string())
            );
            assert_eq!(
                play["LARP_RESOLUTION"],
                larp_core::display::OUTPUTS.last().unwrap().name
            );
        }
    }
    for action in [Action::Graphics, Action::Check, Action::Preflight] {
        let probe = launch(&profile, action);
        assert!(!probe.contains_key("LARP_METAL_PRESENT_MAX"));
        assert!(!probe.contains_key("LARP_RESOLUTION"));
        assert!(!probe.contains_key("LARP_FULLSCREEN"));
    }
    for unsupported in [0, 1, 360, 900, 2160, u16::MAX] {
        profile.options.present_max = Some(unsupported);
        assert!(profile.options.validate().is_err());
    }
}

#[test]
fn guest_config_needs_no_game_and_play_keeps_paths_literal() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    profile.options = Options {
        series_s: true,
        frame_rate: Some(40),
        language: Some("en".into()),
        intro: false,
        ..Default::default()
    };
    let command = profile.command(&dirs, Action::Play).unwrap();
    let args: Vec<_> = command.get_args().map(|s| s.to_str().unwrap()).collect();
    assert!(args[0].ends_with(r"\Windows install\play\bin\larp.exe"));
    assert!(args[2].ends_with(r"\Gäme & $(echo shell)\game_scarlett_master.exe"));
    assert_eq!(args[1], "run");
    assert_eq!(
        args[3..],
        ["--execute", "--console", "series-s", "--", "-skipToIIS"]
    );
    let env: std::collections::BTreeMap<_, _> = command
        .get_envs()
        .filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?)))
        .collect();
    assert_eq!(env["LARP_FRAME_RATE"], "40");
    assert_eq!(env["LARP_LANGUAGE"], "en");
    assert_eq!(env["LARP_NATIVE_MODS"], "0");
    assert_eq!(env["LARP_MODS_ONLY"], "0");
    assert_eq!(env["LARP_VISE"], "0");
    assert_eq!(env["LARP_SHADER_REPLACE"], "0");
    assert!(env["LARP_DATA_DIR"].ends_with(r"\Library\Application Support\Causeway\data"));
    assert!(env["LARP_CACHE_DIR"].ends_with(r"\Library\Caches\Causeway\cache"));
    profile.choose(Selection::Game, None);
    assert!(profile.command(&dirs, Action::Play).is_err());
    let command = profile.command(&dirs, Action::Check).unwrap();
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(args.len(), 2);
    assert_eq!(args[1], "config");
    assert!(!dirs.support.exists());
}

#[test]
fn mac_profile_is_opt_in_separates_caches_and_limits_only_play() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    let limits = Some(hardware::Limits {
        card_mib: 6400,
        stream_mib: 3072,
        workers: 5,
    });
    let old: Options = serde_json::from_str(r#"{"seriesS":true,"frameRate":30}"#).unwrap();
    assert!(
        !old.d3d_metal
            && !old.shared_limits
            && !old.legacy_memory
            && !old.legacy_shaders
            && !old.legacy_mesh
            && !old.legacy_link
            && !old.legacy_replay
            && !old.legacy_weights
            && !old.legacy_triangle
            && old.ray_walks == RayWalks::Auto
            && !old.legacy_views
            && !old.legacy_rgb32
            && !old.legacy_queue
            && !old.legacy_index
            && !old.library
            && !old.legacy_split_unknown
            && !old.tiles
            && !old.legacy_lock_recovery
            && !old.legacy_volume
            && !old.legacy_size
            && !old.legacy_offsets
            && !old.legacy_gradients
            && !old.legacy_gather
            && old.present_max.is_none()
            && !old.light_copy
            && !old.legacy_atomics
            && !old.legacy_ballot
            && !old.umax
            && !old.legacy_stores
            && !old.legacy_tls
            && !old.legacy_reports
            && !old.legacy_monitor
            && !old.legacy_zero
            && !old.legacy_clwb
            && !old.split_wide
            && !old.legacy_focus
            && !old.legacy_keys
            && !old.legacy_scroll
            && !old.legacy_pressure
            && !old.legacy_budget
            && !old.legacy_output
            && !old.legacy_spatial_wait
            && !old.spatial_retry
            && !old.cushion
            && !old.apple_pads
            && !old.apple_rumble
            && !old.stereo_mix
            && !old.legacy_avx
            && !old.legacy_translator
    );
    assert_eq!(profile.cache_dir(&dirs), dirs.cache);
    let command = profile
        .command_with_limits(&dirs, Action::Play, limits)
        .unwrap();
    assert!(!command.get_envs().any(|(k, v)| (k == "LARP_D3DMETAL"
        || k == "LARP_ROSETTA_ZERO"
        || k == "LARP_ROSETTA_CLWB"
        || k == "LARP_ROSETTA_WIDE"
        || k == "LARP_ROSETTA_FOCUS"
        || k == "LARP_ROSETTA_KEYS"
        || k == "LARP_ROSETTA_SCROLL"
        || k == "LARP_APPLE_PRESSURE"
        || k == "LARP_APPLE_BUDGET"
        || k == "LARP_WINE_PCM_FOLLOW"
        || k == "LARP_WINE_SPATIAL_WAIT"
        || k == "LARP_WINE_SPATIAL_RETRY"
        || k == "LARP_WINE_PCM_BUFFER"
        || k == "LARP_ROSETTA_AVX"
        || k == "LARP_CROSSARCH_DETECT"
        || k == "LARP_ROSETTA_STORES"
        || k == "LARP_WINE_TLS_UNLOAD"
        || k == "LARP_CRASH_RECORD"
        || k == "LARP_FPS_MONITOR"
        || k == "LARP_WINE_PCM"
        || k == "LARP_METAL_MESH_GUARD"
        || k == "LARP_METAL_MESH_LINK"
        || k == "LARP_METAL_MESH_REPLAY"
        || k == "LARP_METAL_MESH_WEIGHTS"
        || k == "LARP_METAL_TRIANGLE_WEIGHTS"
        || k == "LARP_SOFT_RT"
        || k == "LARP_METAL_AUTO_RT"
        || k == "LARP_METAL_VIEW_FILLS"
        || k == "LARP_METAL_RGB32"
        || k == "LARP_METAL_QUEUE_RECOVERY"
        || k == "LARP_METAL_SHADER_INDEX"
        || k == "LARP_METAL_PIPELINE_LIBRARY"
        || k == "LARP_METAL_SPLIT_UNKNOWN"
        || k == "LARP_METAL_TILES"
        || k == "LARP_METAL_LOCK_RECOVERY"
        || k == "LARP_METAL_VOLUME_READS"
        || k == "LARP_METAL_UAV_SIZE"
        || k == "LARP_METAL_SAMPLE_OFFSETS"
        || k == "LARP_METAL_GRADIENTS"
        || k == "LARP_METAL_GATHER"
        || k == "LARP_METAL_PRESENT_MAX"
        || k == "LARP_METAL_LIGHT_COPY"
        || k == "LARP_METAL_ATOMIC_LOCKS"
        || k == "LARP_METAL_LOCK_BALLOT"
        || k == "LARP_METAL_ATOMIC_UMAX"
        || k == "LARP_WINE_HLSL"
        || k == "ROSETTA_ADVERTISE_AVX"
        || k == "LARP_PIPELINE_WORKERS")
        && v.is_some()));
    for bad in [
        Options {
            resolution: Some("0x0".into()),
            ..Default::default()
        },
        Options {
            ray_tracing: Some("arbitrary".into()),
            ..Default::default()
        },
    ] {
        assert!(bad.validate().is_err());
    }
    profile.options = Options {
        d3d_metal: true,
        legacy_memory: true,
        legacy_shaders: true,
        legacy_mesh: true,
        legacy_link: true,
        legacy_replay: true,
        legacy_weights: true,
        legacy_triangle: true,
        ray_walks: RayWalks::RequireDxr,
        legacy_views: true,
        legacy_rgb32: true,
        legacy_queue: true,
        legacy_index: true,
        library: true,
        legacy_split_unknown: true,
        tiles: true,
        legacy_lock_recovery: true,
        legacy_volume: true,
        legacy_size: true,
        legacy_offsets: true,
        legacy_gradients: true,
        legacy_gather: true,
        light_copy: true,
        legacy_atomics: true,
        legacy_ballot: true,
        umax: true,
        legacy_stores: true,
        legacy_tls: true,
        legacy_reports: true,
        legacy_monitor: true,
        legacy_zero: true,
        legacy_clwb: true,
        split_wide: true,
        legacy_focus: true,
        legacy_keys: true,
        legacy_scroll: true,
        legacy_pressure: true,
        legacy_budget: true,
        legacy_output: true,
        legacy_spatial_wait: true,
        cushion: true,
        apple_pads: true,
        apple_rumble: true,
        stereo_mix: true,
        legacy_avx: true,
        legacy_translator: true,
        shared_limits: true,
        ray_tracing: Some("off".into()),
        resolution: Some("1280x720".into()),
        ..old
    };
    profile.save(&dirs).unwrap();
    assert_eq!(profile, Profile::load(&dirs).unwrap());
    assert_eq!(profile.cache_dir(&dirs), dirs.cache.join("d3dmetal"));
    assert!(
        profile
            .command_with_limits(&dirs, Action::Play, None)
            .is_err()
    );
    for action in [
        Action::Play,
        Action::Check,
        Action::Memory,
        Action::Spatial,
        Action::Graphics,
    ] {
        let command = profile
            .command_with_limits(
                &dirs,
                action,
                if action == Action::Play { limits } else { None },
            )
            .unwrap();
        let env: std::collections::BTreeMap<_, _> = command
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?)))
            .collect();
        assert_eq!(env["LARP_D3DMETAL"], "1");
        assert_eq!(env["LARP_WINE_XMEM"], "0");
        assert_eq!(env["LARP_WINE_HLSL"], "0");
        assert_eq!(
            env.get("LARP_WINE_PCM").copied(),
            matches!(action, Action::Play | Action::Spatial).then_some("1")
        );
        assert_eq!(env["LARP_METAL_MESH_GUARD"], "0");
        assert_eq!(env["LARP_METAL_MESH_LINK"], "0");
        assert_eq!(env["LARP_METAL_MESH_REPLAY"], "0");
        assert_eq!(env["LARP_METAL_MESH_WEIGHTS"], "0");
        assert_eq!(env["LARP_METAL_TRIANGLE_WEIGHTS"], "0");
        assert_eq!(env["LARP_METAL_AUTO_RT"], "0");
        assert!(!env.contains_key("LARP_SOFT_RT"));
        assert_eq!(env["LARP_METAL_VIEW_FILLS"], "0");
        assert_eq!(env["LARP_METAL_RGB32"], "0");
        assert_eq!(env["LARP_METAL_QUEUE_RECOVERY"], "0");
        assert_eq!(env["LARP_METAL_SHADER_INDEX"], "0");
        let libraries = matches!(action, Action::Graphics | Action::Play);
        assert_eq!(
            env.get("LARP_METAL_PIPELINE_LIBRARY").copied(),
            libraries.then_some("1")
        );
        assert_eq!(
            env.get("CAUSEWAY_METAL_RUNTIME").map(|v| v.len()),
            libraries.then_some(64)
        );
        assert_eq!(env["LARP_METAL_SPLIT_UNKNOWN"], "0");
        assert_eq!(
            env.get("LARP_METAL_TILES").copied(),
            matches!(action, Action::Graphics | Action::Play).then_some("1")
        );
        assert_eq!(env["LARP_METAL_LOCK_RECOVERY"], "0");
        assert_eq!(env["LARP_METAL_VOLUME_READS"], "0");
        assert_eq!(env["LARP_METAL_UAV_SIZE"], "0");
        assert_eq!(env["LARP_METAL_SAMPLE_OFFSETS"], "0");
        assert_eq!(env["LARP_METAL_GRADIENTS"], "0");
        assert_eq!(env["LARP_METAL_GATHER"], "0");
        assert_eq!(env["LARP_METAL_LIGHT_COPY"], "1");
        assert_eq!(env["LARP_METAL_ATOMIC_LOCKS"], "0");
        assert_eq!(env["LARP_METAL_LOCK_BALLOT"], "0");
        assert_eq!(env["LARP_METAL_ATOMIC_UMAX"], "1");
        assert_eq!(env["LARP_ROSETTA_STORES"], "0");
        assert_eq!(env["LARP_WINE_TLS_UNLOAD"], "0");
        assert_eq!(env["LARP_CRASH_RECORD"], "0");
        assert_eq!(
            env.get("LARP_FPS_MONITOR").copied(),
            (action == Action::Play).then_some("0")
        );
        assert_eq!(env["LARP_ROSETTA_ZERO"], "0");
        assert_eq!(env["LARP_ROSETTA_CLWB"], "0");
        assert_eq!(env["LARP_ROSETTA_WIDE"], "1");
        assert_eq!(env["LARP_ROSETTA_FOCUS"], "0");
        assert_eq!(env["LARP_ROSETTA_KEYS"], "0");
        assert_eq!(env["LARP_ROSETTA_SCROLL"], "0");
        assert_eq!(env["LARP_APPLE_PRESSURE"], "0");
        assert_eq!(
            env.get("LARP_APPLE_BUDGET").copied(),
            (action == Action::Play).then_some("0")
        );
        assert_eq!(env["LARP_WINE_PCM_FOLLOW"], "0");
        assert!(!env.contains_key("LARP_WINE_SPATIAL_WAIT"));
        assert_eq!(
            env.get("LARP_WINE_PCM_BUFFER").copied(),
            matches!(action, Action::Play | Action::Spatial).then_some("1")
        );
        assert_eq!(env["LARP_ROSETTA_AVX"], "0");
        assert_eq!(env["LARP_CROSSARCH_DETECT"], "0");
        assert_eq!(env["ROSETTA_ADVERTISE_AVX"], "1");
        assert!(!env.contains_key("WINEDLLOVERRIDES"));
        assert!(env["LARP_CACHE_DIR"].ends_with(r"\cache\d3dmetal"));
        if action == Action::Play {
            assert_eq!(env["LARP_RAY_TRACING"], "off");
            assert_eq!(env["LARP_PIPELINE_WORKERS"], "5");
            assert_eq!(env["LARP_RESOLUTION"], "1280x720");
            let args: Vec<_> = command.get_args().skip(6).collect();
            assert_eq!(
                args,
                [
                    "--card-budget",
                    "6400",
                    "--stream-budget",
                    "3072",
                    "--",
                    "-skipToIIS"
                ]
            );
        } else {
            assert!(!env.contains_key("LARP_RAY_TRACING"));
            assert!(!env.contains_key("LARP_PIPELINE_WORKERS"));
            assert!(!command.get_args().any(|a| a == "--stream-budget"));
        }
    }
}

#[test]
fn ray_walk_mode_is_metal_only_and_independent_of_game_quality() {
    assert!(serde_json::from_str::<Options>(r#"{"rayWalks":"anything"}"#).is_err());
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    profile.options.ray_tracing = Some("off".into());
    for mode in [RayWalks::Auto, RayWalks::Software, RayWalks::RequireDxr] {
        profile.options.ray_walks = mode;
        for metal in [false, true] {
            profile.options.d3d_metal = metal;
            for action in [Action::Play, Action::Graphics] {
                let command = profile.command_with_limits(&dirs, action, None).unwrap();
                let env: std::collections::BTreeMap<_, _> = command
                    .get_envs()
                    .filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?)))
                    .collect();
                assert_eq!(
                    env.get("LARP_SOFT_RT").copied(),
                    (metal && mode == RayWalks::Software).then_some("1")
                );
                assert_eq!(
                    env.get("LARP_METAL_AUTO_RT").copied(),
                    (metal && mode == RayWalks::RequireDxr).then_some("0")
                );
                assert_eq!(
                    env.get("LARP_RAY_TRACING").copied(),
                    (action == Action::Play).then_some("off")
                );
            }
        }
    }
}

#[test]
fn wrong_machine_missing_markers_and_unmapped_paths_are_rejected() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let profile = home.profile();
    fs::remove_file(home.0.join("Gäme & $(echo shell)/MicrosoftGame.Config")).unwrap();
    assert!(profile.command(&dirs, Action::Play).is_err());
    let exe = home.0.join("Windows install/play/bin/larp.exe");
    header(&exe, 0xaa64);
    assert!(profile.command(&dirs, Action::Check).is_err());
    header(&exe, 0x8664);
    assert!(profile.command(&dirs, Action::Check).is_ok());
    let mapping = home.0.join("prefix/dosdevices/z:");
    fs::remove_file(&mapping).unwrap();
    symlink(home.0.join("prefix/drive_c"), mapping).unwrap();
    assert!(profile.command(&dirs, Action::Check).is_err());
}

#[test]
fn private_drives_cover_only_their_own_directories_and_future_data() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    let devices = home.0.join("prefix/dosdevices");
    fs::remove_file(devices.join("z:")).unwrap();
    symlink(home.0.join("Windows install"), devices.join("p:")).unwrap();
    assert!(profile.command(&dirs, Action::Check).is_err());
    let library = home.0.join("Library");
    fs::create_dir(&library).unwrap();
    symlink(&library, devices.join("d:")).unwrap();
    let command = profile.command(&dirs, Action::Check).unwrap();
    assert_eq!(command.get_args().next().unwrap(), r"P:\play\bin\larp.exe");
    assert!(
        command
            .get_envs()
            .any(|(key, value)| key == "LARP_CACHE_DIR"
                && value == Some(std::ffi::OsStr::new(r"D:\Caches\Causeway\cache")))
    );
    assert!(!dirs.cache.exists());
    assert!(profile.command(&dirs, Action::Play).is_err());
    let game = home.0.join("Gäme & $(echo shell)");
    symlink(&game, devices.join("g:")).unwrap();
    let alias = home.0.join("alias");
    symlink(&game, &alias).unwrap();
    profile.choose(Selection::Game, Some(alias));
    let command = profile.command(&dirs, Action::Play).unwrap();
    assert_eq!(
        command.get_args().nth(2).unwrap(),
        r"G:\game_scarlett_master.exe"
    );
    assert!(
        command
            .get_envs()
            .any(|(key, value)| key == "LARP_GAME_DIR"
                && value == Some(std::ffi::OsStr::new("G:\\")))
    );
}

#[test]
fn prefers_specific_mappings_and_rechecks_links_before_launch() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let profile = home.profile();
    let devices = home.0.join("prefix/dosdevices");
    let package = home.0.join("Windows install");
    symlink(&home.0, devices.join("e:")).unwrap();
    symlink(&package, devices.join("s:")).unwrap();
    symlink(&package, devices.join("p:")).unwrap();
    let command = profile.command(&dirs, Action::Play).unwrap();
    assert_eq!(command.get_args().next().unwrap(), r"P:\play\bin\larp.exe");
    fs::remove_file(devices.join("p:")).unwrap();
    assert_eq!(
        profile
            .command(&dirs, Action::Check)
            .unwrap()
            .get_args()
            .next()
            .unwrap(),
        r"S:\play\bin\larp.exe"
    );
    fs::create_dir_all(dirs.cache.parent().unwrap()).unwrap();
    symlink(home.0.join("missing"), &dirs.cache).unwrap();
    assert!(profile.command(&dirs, Action::Check).is_err());
}

#[test]
fn ignores_neither_a_repo_marker_nor_a_symlink_to_one() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let profile = home.profile();
    fs::write(home.0.join("Windows install/.larp-root"), "").unwrap();
    assert!(profile.command(&dirs, Action::Check).is_err());
    fs::create_dir_all(dirs.support.parent().unwrap()).unwrap();
    symlink(home.0.join("Windows install"), &dirs.support).unwrap();
    assert!(profile.save(&dirs).is_err());
}

#[test]
fn fake_runner_records_stderr_duplicate_launch_and_exit() {
    let home = Sandbox::new();
    let profile = home.profile();
    let dirs = home.desktop().dirs;
    let mut session = Session::default();
    session.start(&dirs, &profile, Action::Check).unwrap();
    assert!(session.active().unwrap());
    assert!(session.start(&dirs, &profile, Action::Check).is_err());
    assert!(
        Session::default()
            .start(&dirs, &profile, Action::Check)
            .is_err()
    );
    fs::write(home.0.join("prefix/done"), "").unwrap();
    let start = Instant::now();
    while session.active().unwrap() {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    let status = session.status().unwrap();
    assert_eq!(status.action, Some(Action::Check));
    assert!(status.exit.unwrap().contains("code 7"));
    assert!(status.output.contains("\nconfig\ncache=Z:"));
    assert!(!status.output.contains('\x1b'));
    assert!(!status.output.contains("--execute"));
}

#[test]
fn command_line_guest_check_requires_a_result_and_releases_the_session_lock() {
    let home = Sandbox::new();
    let profile = home.profile();
    let dirs = home.desktop().dirs;
    profile.save(&dirs).unwrap();
    let run = |action| probe::run(&dirs, action, Duration::from_secs(5));
    assert!(run(Action::Play).is_err());
    assert!(!dirs.logs.exists());
    let timeout = probe::run(&dirs, Action::Runtime, Duration::ZERO).unwrap_err();
    assert!(timeout.to_string().contains("timed out"));
    let wine = home.0.join("wine64");
    fs::write(&wine, "#!/bin/sh\nexit 0\n").unwrap();
    assert!(run(Action::Runtime).is_err());
    fs::write(
        &wine,
        r#"#!/bin/sh
printf 'CPU: x86-64-v3 arithmetic matched.\nThreads: ok\nExceptions: ok\nGuest checks passed.\n'
"#,
    )
    .unwrap();
    run(Action::Runtime).unwrap();
    assert!(run(Action::Devices).is_err());
    assert!(run(Action::Audio).is_err());
    assert!(run(Action::Spatial).is_err());
    // A wrapper that echoes a perfect guest transcript cannot attest
    // to writes that never reached the two native folders.
    fs::write(
        &wine, r#"#!/bin/sh
printf 'Files: two Unicode paths, sharing, overlapped reads, mapped writes and replacements matched (131109 bytes each, host true).\nGuest checks passed.\n'
"#,
    ).unwrap();
    assert!(run(Action::Files).is_err());
    for folder in [&dirs.data, &profile.cache_dir(&dirs)] {
        assert!(folder.read_dir().unwrap().next().is_none());
    }
}

#[test]
fn guest_tests_never_execute_a_title_and_stop_applies_only_to_the_current_test() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    let mut session = Session::default();
    for (action, flags) in [
        (Action::Runtime, vec!["guest-check"]),
        (Action::Loader, vec!["guest-check", "--loader"]),
        (Action::Files, vec!["guest-check", "--files"]),
        (Action::Memory, vec!["guest-check", "--memory"]),
        (Action::Devices, vec!["guest-check", "--devices"]),
        (Action::Gamepads, vec!["guest-check", "--gamepads"]),
        (Action::Audio, vec!["guest-check", "--audio"]),
        (Action::Spatial, vec!["guest-check", "--spatial"]),
        (Action::Graphics, vec!["guest-check", "--present"]),
    ] {
        let command = profile.command(&dirs, action).unwrap();
        assert_eq!(command.get_args().skip(1).collect::<Vec<_>>(), flags);
        assert!(
            !command
                .get_envs()
                .any(|(k, v)| k == "LARP_GAME_DIR" && v.is_some())
        );
    }
    session.start(&dirs, &profile, Action::Play).unwrap();
    let snapshot = session.status().unwrap();
    assert!(snapshot.monitoring);
    assert_eq!(snapshot.power.is_some(), cfg!(target_os = "macos"));
    let play = snapshot.id;
    assert!(session.stop_test(play).is_err());
    assert!(session.active().unwrap());
    fs::write(home.0.join("prefix/done"), "").unwrap();
    let start = Instant::now();
    while session.active().unwrap() {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    fs::remove_file(home.0.join("prefix/done")).unwrap();
    profile.choose(Selection::Game, None);
    session.start(&dirs, &profile, Action::Graphics).unwrap();
    let snapshot = session.status().unwrap();
    assert!(!snapshot.monitoring && snapshot.power.is_none());
    let id = snapshot.id;
    assert!(session.stop_test(play).is_err());
    assert!(session.active().unwrap());
    let stopped = session.stop_test(id).unwrap();
    assert!(!stopped.running);
    assert_eq!(stopped.exit.as_deref(), Some("Test stopped."));
    session.start(&dirs, &profile, Action::Runtime).unwrap();
    assert!(session.stop_test(id).is_err());
    let next = session.status().unwrap().id;
    assert!(!session.stop_test(next).unwrap().running);
}

#[test]
fn truncating_or_removing_a_log_does_not_lose_the_child() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut session = Session::default();
    session
        .start(&dirs, &home.profile(), Action::Check)
        .unwrap();
    let path = fs::read_dir(&dirs.logs)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    // Replace the pathname while the child still holds the original file.
    fs::remove_file(&path).unwrap();
    let missing = session.status().unwrap();
    assert!(missing.running && missing.output.contains("Cannot read"));
    fs::write(&path, format!("discard{}", "x".repeat(64 * 1024))).unwrap();
    assert_eq!(session.status().unwrap().output, "x".repeat(64 * 1024));
    fs::write(&path, "new log").unwrap();
    assert_eq!(session.status().unwrap().output, "new log");
    fs::remove_file(&path).unwrap();
    fs::write(home.0.join("prefix/done"), "").unwrap();
    let start = Instant::now();
    while session.status().unwrap().running {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(session.status().unwrap().exit.unwrap().contains("code 7"));
}

#[test]
fn saved_app_bundle_error_names_the_resolved_crossover_wrapper_path() {
    let home = Sandbox::new();
    let desktop = home.desktop();
    let mut profile = home.profile();
    let app = home.0.join("Apps/CrossOver.app");
    fs::create_dir_all(&app).unwrap();
    profile.choose(Selection::Wine, Some(app));
    profile.save(&desktop.dirs).unwrap();
    let saved = fs::read(desktop.dirs.support.join("macos.json")).unwrap();
    let loaded = Profile::load(&desktop.dirs).unwrap();
    let message = format!("{:#}", loaded.validate(Selection::Wine).unwrap_err());
    assert!(message.contains("not the .app bundle"));
    assert!(message.contains("Contents/SharedSupport/CrossOver/bin/wine"));
    assert_eq!(fs::read(desktop.dirs.support.join("macos.json")).unwrap(), saved);
}

#[test]
fn bundle_picker_uses_only_the_selected_app_and_known_binary_names() {
    let home = Sandbox::new();
    let app = home.0.join("Wine Stable.app");
    let bin = app.join("Contents/Resources/wine/bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("wineboot"), b"").unwrap();
    assert!(prefix::picked_wine(app.clone()).is_err());
    for name in ["wine", "wine64"] {
        fs::write(bin.join(name), b"").unwrap();
        assert_eq!(prefix::picked_wine(app.clone()).unwrap(), bin.join(name));
        assert_eq!(prefix::picked_wine(bin.join(name)).unwrap(), bin.join(name));
    }
}

const WINE_SETUP: &str = r#"#!/bin/sh
set -eu
test "$#" -eq 4
test "$1" = 'C:\windows\system32\cmd.exe'
test "$2 $3 $4" = '/d /c ver'
test "$WINEARCH" = win64
test "$WINEPREFIX" -ef .
test ! -e system.reg
mkdir -p drive_c/windows/system32 dosdevices
cp "$(dirname "$0")/cmd" drive_c/windows/system32/cmd.exe
ln -s ../drive_c dosdevices/c:
ln -s / dosdevices/z:
printf 'WINE REGISTRY Version 2\n;; Machine\n\n#arch=win64\n' > system.reg
"#;

fn setup_fixture(home: &Sandbox) -> (Desktop, Profile, PathBuf) {
    let desktop = home.desktop();
    let mut profile = home.profile();
    profile.choose(Selection::Prefix, None);
    profile.save(&desktop.dirs).unwrap();
    let wine = home.0.join("wine64");
    fs::write(&wine, WINE_SETUP).unwrap();
    header(&home.0.join("cmd"), 0x8664);
    (desktop, profile, wine)
}

#[test]
fn initializes_only_a_fresh_prefix_and_never_runs_a_changed_selection() {
    let home = Sandbox::new();
    let (desktop, mut expected, wine) = setup_fixture(&home);
    let dirs = &desktop.dirs;
    let parent = dirs.support.join("Prefixes");
    assert!(desktop.new_prefix(Some(&home.0.join("changed"))).is_err());
    let lock = session::profile_lock(dirs).unwrap();
    assert!(desktop.new_prefix(Some(&wine)).is_err());
    assert!(desktop.edit(|p| p.options.intro = true).is_err());
    drop(lock);
    assert!(!parent.exists());
    desktop.new_prefix(Some(&wine)).unwrap();
    let saved = Profile::load(dirs).unwrap();
    let prefix = saved.validate(Selection::Prefix).unwrap();
    assert_eq!(prefix.parent(), Some(parent.as_path()));
    assert_eq!(
        prefix.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    expected.choose(Selection::Prefix, Some(prefix.into()));
    assert_eq!(saved, expected);
    assert!(desktop.new_prefix(None).is_err());
    assert_eq!(parent.read_dir().unwrap().count(), 1);
    assert_eq!(fs::read(home.0.join("prefix/system.reg")).unwrap(), b"");
    saved.command(dirs, Action::Files).unwrap();
}

#[test]
fn failed_wine_setup_keeps_the_original_profile_and_releases_its_lock() {
    let home = Sandbox::new();
    let (desktop, original, wine) = setup_fixture(&home);
    let dirs = &desktop.dirs;
    for script in [
        "#!/bin/sh\nexit 7\n".to_owned(),
        WINE_SETUP.replace("#arch=win64", "#arch=win32"),
        WINE_SETUP.replace("../drive_c", "/"),
        WINE_SETUP.replace("ln -s / dosdevices/z:", ":"),
        WINE_SETUP.replace(
            "ln -s / dosdevices/z:",
            "mv dosdevices backup\nln -s backup dosdevices",
        ),
    ] {
        fs::write(&wine, script).unwrap();
        assert!(prefix::create(dirs, Some(&wine), Duration::from_secs(1)).is_err());
        assert_eq!(Profile::load(dirs).unwrap(), original);
    }
    fs::write(&wine, "#!/bin/sh\nexec sleep 30\n").unwrap();
    let error = prefix::create(dirs, None, Duration::from_millis(200)).unwrap_err();
    assert!(format!("{error:#}").contains("timed out"));
    assert_eq!(Profile::load(dirs).unwrap(), original);
    assert!(session::profile_lock(dirs).is_ok());
}

#[test]
fn setup_does_not_follow_a_prefix_parent_link_or_initialize_a_bottle() {
    let home = Sandbox::new();
    let (desktop, mut profile, wine) = setup_fixture(&home);
    let dirs = &desktop.dirs;
    let target = home.0.join("existing");
    fs::create_dir(&target).unwrap();
    let parent = dirs.support.join("Prefixes");
    symlink(&target, &parent).unwrap();
    assert!(desktop.new_prefix(Some(&wine)).is_err());
    assert_eq!(target.read_dir().unwrap().count(), 0);
    fs::remove_file(parent).unwrap();
    let app = home.0.join("CrossOver.app");
    fs::create_dir(&app).unwrap();
    symlink(&wine, app.join("wine")).unwrap();
    profile.choose(Selection::Wine, Some(app.join("wine")));
    profile.save(dirs).unwrap();
    assert!(format!("{:#}", desktop.new_prefix(None).unwrap_err()).contains("CrossOver"));
    assert!(
        Profile::load(dirs)
            .unwrap()
            .slot(Selection::Prefix)
            .is_none()
    );
}

#[test]
#[ignore = "requires CAUSEWAY_TEST_PACKAGE and CAUSEWAY_TEST_WINE with a working x64 runtime"]
fn create_a_clean_wine_prefix_and_check_real_guest_files() {
    let home = Sandbox::new();
    let desktop = home.desktop();
    let mut profile = Profile::default();
    for (selection, key) in [
        (Selection::Package, "CAUSEWAY_TEST_PACKAGE"),
        (Selection::Wine, "CAUSEWAY_TEST_WINE"),
    ] {
        profile.choose(selection, Some(std::env::var_os(key).expect(key).into()));
    }
    profile.save(&desktop.dirs).unwrap();
    desktop.new_prefix(None).unwrap();
    assert!(desktop.new_prefix(None).is_err());
    for action in [Action::Check, Action::Files, Action::Runtime] {
        probe::run(&desktop.dirs, action, prefix::TIMEOUT).unwrap();
    }
}

fn crossover_fixture(home: &Sandbox, name: &str) -> (Desktop, Profile, PathBuf) {
    let desktop = home.desktop();
    let mut profile = home.profile();
    let app = home.0.join("Apps/CrossOver Preview.app");
    let wine = app.join(crossover::WRAPPER);
    fs::create_dir_all(wine.parent().unwrap()).unwrap();
    fs::write(
        &wine,
        r#"#!/bin/sh
set -eu
test "$1" = "--bottle"
test "$CX_BOTTLE" = "$2"
test -z "${WINEPREFIX+x}"
test -z "${WINELOADER+x}"
test -z "${CX_BOTTLE_PATH+x}"
test "$3" != ""
printf '%s\n%s\n' "$2" "$4"
"#,
    )
    .unwrap();
    fs::set_permissions(&wine, fs::Permissions::from_mode(0o700)).unwrap();
    let path = prefix::picked_wine(app).unwrap();
    assert_eq!(path, wine);
    let dir = crossover::bottles(&desktop.dirs).unwrap();
    fs::create_dir_all(&dir).unwrap();
    let bottle = dir.join(name);
    fs::rename(profile.slot(Selection::Prefix).as_ref().unwrap(), &bottle).unwrap();
    fs::write(bottle.join("cxbottle.conf"), "original").unwrap();
    profile.choose(Selection::Wine, Some(path));
    profile.choose(Selection::Prefix, Some(bottle.clone()));
    (desktop, profile, bottle)
}

#[test]
fn crossover_selects_one_existing_bottle_for_checks_and_play() {
    let home = Sandbox::new();
    let name = "M2 Pro & $(echo quote)";
    let (desktop, profile, bottle) = crossover_fixture(&home, name);
    profile.save(&desktop.dirs).unwrap();
    let view = desktop.overview().unwrap();
    assert!(view.crossover);
    let locations = serde_json::to_value(view.locations).unwrap();
    assert!(
        locations
            .as_array()
            .unwrap()
            .iter()
            .all(|loc| loc["problem"].is_null())
    );
    for (action, verb) in [
        (Action::Check, "config"),
        (Action::Graphics, "guest-check"),
        (Action::Play, "run"),
    ] {
        let mut runner = profile.command(&desktop.dirs, action).unwrap();
        let args: Vec<_> = runner.get_args().collect();
        assert_eq!(args[0], "--bottle");
        assert_eq!(args[1], name);
        assert!(args[2].to_str().unwrap().ends_with(r"\play\bin\larp.exe"));
        let output = runner.output().unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{name}\n{verb}\n")
        );
    }
    assert_eq!(
        fs::read_to_string(bottle.join("cxbottle.conf")).unwrap(),
        "original"
    );
}

#[test]
fn crossover_rechecks_configuration_parent_and_name_before_launch() {
    let home = Sandbox::new();
    let (desktop, mut profile, mut bottle) = crossover_fixture(&home, "Test");
    let marker = bottle.join("cxbottle.conf");
    fs::remove_file(&marker).unwrap();
    let rejected = |profile: &Profile| {
        assert!(profile.command(&desktop.dirs, Action::Play).is_err());
        let locations = serde_json::to_value(profile.locations(&desktop.dirs)).unwrap();
        let prefix = locations
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["selection"] == "prefix")
            .unwrap();
        assert!(prefix["problem"].is_string());
    };
    rejected(&profile);
    symlink(bottle.join("system.reg"), &marker).unwrap();
    rejected(&profile);
    fs::remove_file(&marker).unwrap();
    fs::write(&marker, "original").unwrap();
    for path in [
        bottle.with_file_name("--unknown"),
        bottle.with_file_name("name\nwith newline"),
        home.0.join("Test"),
    ] {
        fs::rename(&bottle, &path).unwrap();
        profile.choose(Selection::Prefix, Some(path.clone()));
        rejected(&profile);
        bottle = path;
    }
}

#[test]
fn install_check_uses_exact_confirmed_paths_and_cannot_inherit_execution_flags() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    let selections: Vec<_> = Selection::ALL
        .into_iter()
        .map(|selection| {
            profile
                .slot(selection)
                .as_ref()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert!(preflight::still_selected(&profile, Some(&selections)));
    assert!(!preflight::still_selected(&profile, Some(&selections[..3])));
    assert!(!preflight::still_selected(&profile, None));
    profile.options.series_s = true;
    profile.options.apple_pads = true;
    profile.options.apple_rumble = true;
    let cmd = profile.command(&dirs, Action::Preflight).unwrap();
    let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
    assert_eq!(args.len(), 5);
    assert_eq!(args[1], "run");
    assert!(args[2].ends_with(config::TITLE));
    assert_eq!(&args[3..], &["--console", "series-s"]);
    assert!(!args.contains(&"--execute"));
    for key in ["LARP_VISE", "LARP_MODS_ONLY", "LARP_NATIVE_MODS"] {
        assert!(
            cmd.get_envs()
                .any(|(k, v)| k == key && v.is_some_and(|s| s == "0"))
        );
    }
    assert!(probe::run(&dirs, Action::Preflight, Duration::from_secs(1)).is_err());
    profile.choose(Selection::Game, None);
    assert!(!preflight::still_selected(&profile, Some(&selections)));
    assert!(profile.command(&dirs, Action::Preflight).is_err());
}

#[test]
#[ignore = "requires a local synthetic loader fixture and dedicated Wine prefix"]
fn synthetic_install_maps_into_disposable_directories_without_execution() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    for (field, key) in [
        (Selection::Package, "CAUSEWAY_TEST_PACKAGE"),
        (Selection::Wine, "CAUSEWAY_TEST_WINE"),
        (Selection::Prefix, "CAUSEWAY_TEST_PREFIX"),
    ] {
        profile.choose(field, Some(std::env::var_os(key).expect(key).into()));
    }
    let fixture = PathBuf::from(std::env::var_os("CAUSEWAY_TEST_FIXTURE").expect("threads.exe"));
    assert_eq!(fixture.file_name().unwrap(), "threads.exe");
    let game = profile.slot(Selection::Game).as_ref().unwrap();
    let program = game.join(config::TITLE);
    fs::copy(&fixture, &program).unwrap();
    let original = fs::read(&program).unwrap();
    profile.options.series_s = true;
    profile.options.d3d_metal = true;
    let mut session = Session::default();
    session.start(&dirs, &profile, Action::Preflight).unwrap();
    let start = Instant::now();
    while session.active().unwrap() {
        if start.elapsed() >= Duration::from_secs(60) {
            let id = session.status().unwrap().id;
            session.stop_test(id).unwrap();
            panic!("Install check did not finish");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let status = session.status().unwrap();
    assert!(session.passed, "{:?}", status.exit);
    assert!(
        status
            .exit
            .as_deref()
            .unwrap()
            .contains("1 unresolved import.")
    );
    assert!(!dirs.data.exists());
    assert_eq!(profile.cache_dir(&dirs).read_dir().unwrap().count(), 0);
    assert_eq!(fs::read(program).unwrap(), original);
}

#[test]
fn opt_in_backup_precedes_play_and_never_blocks_the_game_free_checks() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    assert!(!profile.options.backup_before_play);
    let wine = home.0.join("wine64");
    let marker = home.0.join("prefix/spawned");
    fs::write(&wine, "#!/bin/sh\n: > \"$WINEPREFIX/spawned\"\n").unwrap();
    let live = dirs.data.join(format!("{:08X}", 9)).join("saves");
    fs::create_dir_all(&live).unwrap();
    fs::write(live.join("file"), b"protected").unwrap();
    symlink(&home.0, live.join("symlink")).unwrap();
    let mut session = Session::default();
    let mut start = |action, enabled| {
        profile.options.backup_before_play = enabled;
        session.start(&dirs, &profile, action)?;
        let start = Instant::now();
        while session.active().unwrap() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(marker.is_file());
        fs::remove_file(&marker).unwrap();
        session.status()
    };
    start(Action::Runtime, true).unwrap();
    start(Action::Preflight, true).unwrap();
    if saves::backup_override() != Some(true) {
        start(Action::Play, false).unwrap();
    }
    assert!(!saves::folder(&dirs).exists());
    if saves::backup_override() != Some(false) {
        let error = start(Action::Play, true).err().unwrap();
        assert!(error.to_string().contains("Play stopped"));
        assert!(!marker.exists());
        fs::remove_file(live.join("symlink")).unwrap();
        let first = start(Action::Play, true).unwrap();
        assert!(first.output.contains("New 1 · Reused 0"));
        let second = start(Action::Play, true).unwrap();
        assert!(second.output.contains("New 0 · Reused 1"));
        let records = saves::manage(&dirs, saves::Request::List).unwrap();
        assert_eq!(records.copies.len(), 1);
        assert!(records.copies[0].automatic);
    }
}

#[test]
fn keyboard_and_controller_choices_only_reach_play() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    profile.options =
        serde_json::from_str(r#"{"controls":{"layout":"pc","throttle":250,"padWake":true,"padPoll":4,"menuF6":true,"legacyWheel":true,"aimSpeed":50,"vehicleLook":125,"mapWheel":true,"fastSwipe":true,"rawThread":true}}"#)
            .unwrap();
    profile.save(&dirs).unwrap();
    let saved = Profile::load(&dirs).unwrap();
    assert_eq!(saved.options, profile.options);
    for action in [
        Action::Preflight,
        Action::Check,
        Action::Devices,
        Action::Gamepads,
        Action::Play,
    ] {
        let cmd = saved.command(&dirs, action).unwrap();
        let env: std::collections::BTreeMap<_, _> = cmd
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?)))
            .collect();
        for (key, value) in [
            ("LARP_KEYBOARD", "1"),
            ("LARP_GAS_RISE_MS", "250"),
            ("LARP_ADS_SENS", "0.50"),
            ("LARP_MOUSE_SENS_VEHICLE", "1.25"),
            ("LARP_MAP_MOUSE", "wheel"),
            ("LARP_MOUSE_SWIPE", "1"),
            ("LARP_MOUSE_RAW_THREAD", "1"),
            ("LARP_PAD_WAKE", "1"),
            ("LARP_PAD_POLL_MS", "4"),
            ("LARP_MENU_SHORTCUT", "f6"),
            ("LARP_WHEEL_RELEASE", "0"),
        ] {
            assert_eq!(
                env.get(key).copied(),
                (action == Action::Play).then_some(value)
            );
        }
    }
    profile.options.controls.throttle = Some(4000);
    assert!(profile.command(&dirs, Action::Play).is_err());
}

#[test]
fn one_more_native_spatial_event_is_exclusive_with_the_stereo_mixer() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    for retry in [false, true] {
        for stereo in [false, true] {
            profile.options.spatial_retry = retry;
            profile.options.stereo_mix = stereo;
            for action in [
                Action::Spatial,
                Action::Play,
                Action::Preflight,
                Action::Audio,
                Action::Devices,
                Action::Check,
            ] {
                let cmd = profile.command(&dirs, action).unwrap();
                let present = cmd.get_envs().any(|(k, value)| {
                    k == "LARP_WINE_SPATIAL_RETRY" && value.is_some_and(|s| s == "1")
                });
                assert_eq!(
                    present,
                    retry
                        && !stereo
                        && matches!(action, Action::Spatial | Action::Play | Action::Preflight)
                );
            }
        }
    }
}

#[test]
fn only_native_spatial_checks_can_restore_the_event_limit() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    profile.options.legacy_spatial_wait = true;
    for action in [Action::Spatial, Action::Audio, Action::Play] {
        let cmd = profile.command(&dirs, action).unwrap();
        assert_eq!(
            cmd.get_envs()
                .find(|(k, _)| *k == "LARP_WINE_SPATIAL_WAIT")
                .and_then(|(_, value)| value?.to_str()),
            (action == Action::Spatial).then_some("0")
        );
    }
    profile.options.stereo_mix = true;
    let cmd = profile.command(&dirs, Action::Spatial).unwrap();
    assert!(
        !cmd.get_envs()
            .any(|(k, v)| k == "LARP_WINE_SPATIAL_WAIT" && v.is_some())
    );
}

#[test]
fn unified_accounting_and_streaming_minimum_require_the_mac_preset_and_play() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    for (enabled, legacy, action, card_mib, expected, stream) in [
        (false, false, Action::Play, 3072, None, None),
        (true, false, Action::Memory, 3072, None, None),
        (true, false, Action::Graphics, 3072, None, None),
        (true, false, Action::Preflight, 3072, None, None),
        (true, false, Action::Play, 3072, Some("1"), Some("2400")),
        (true, true, Action::Play, 3072, Some("0"), Some("1536")),
        (true, false, Action::Play, 2048, Some("1"), None),
        (true, false, Action::Play, 6400, Some("1"), Some("3072")),
    ] {
        profile.options.shared_limits = enabled;
        profile.options.legacy_budget = legacy;
        let limits = hardware::Limits {
            card_mib,
            stream_mib: card_mib / 512 * 256,
            workers: 4,
        };
        let cmd = profile
            .command_with_limits(&dirs, action, Some(limits))
            .unwrap();
        let env = cmd
            .get_envs()
            .find(|(k, _)| *k == "LARP_APPLE_BUDGET")
            .and_then(|(_, value)| value?.to_str());
        let mut args = cmd.get_args();
        let amount = args
            .find(|arg| *arg == "--stream-budget")
            .and_then(|_| args.next()?.to_str());
        assert_eq!(env, expected);
        assert_eq!(amount, stream);
    }
}
