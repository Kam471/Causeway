//! The command-line test runs exactly one of the launcher's non-game
//! actions. Raw Wine output stays in the session log, outside the report.
use std::ffi::OsString;
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use larp_core::config::MacDirs;

use super::{
    config::{Action, Profile},
    session::Session,
};

pub(super) fn parse(args: &[OsString]) -> Result<Action> {
    match args {
        [name] if name == "paths" => Ok(Action::Check),
        [name] if name == "runtime" => Ok(Action::Runtime),
        [name] if name == "loader" => Ok(Action::Loader),
        [name] if name == "files" => Ok(Action::Files),
        [name] if name == "memory" => Ok(Action::Memory),
        [name] if name == "devices" => Ok(Action::Devices),
        [name] if name == "gamepads" => Ok(Action::Gamepads),
        [name] if name == "audio" => Ok(Action::Audio),
        [name] if name == "spatial" => Ok(Action::Spatial),
        [name] if name == "graphics" => Ok(Action::Graphics),
        _ => {
            bail!(
                "Expected --test-layer paths|runtime|loader|files|memory|devices|gamepads|audio|spatial|graphics"
            )
        }
    }
}

pub(super) fn run(dirs: &MacDirs, action: Action, timeout: Duration) -> Result<()> {
    ensure!(!action.needs_game(), "Choose a guest test.");
    let mut session = Session::default();
    let profile = Profile::load(dirs)?;
    let trial = measure(&mut session, dirs, &profile, action, timeout, || false)?;
    println!("Guest facts: {}", trial.facts);
    ensure!(
        trial.end != End::Changed,
        "The Mac setup changed before the guest test started."
    );
    ensure!(
        trial.end != End::Timeout,
        "Guest test timed out. Inspect its log in the Causeway logs folder."
    );
    ensure!(
        trial.end == End::Passed,
        "Guest test failed. Inspect its log in the Causeway logs folder."
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    Passed,
    Failed,
    Timeout,
    Changed,
    Cancelled,
}

pub(super) struct Trial {
    pub end: End,
    pub facts: serde_json::Value,
}

/// Run a single diagnostic in the saved profile, never either game path.
/// Retain partial facts on failure. Only verify host receipts on success.
pub(super) fn measure(
    session: &mut Session,
    dirs: &MacDirs,
    profile: &Profile,
    action: Action,
    timeout: Duration,
    cancelled: impl Fn() -> bool,
) -> Result<Trial> {
    if !session.start_probe(dirs, profile, action)? {
        return Ok(Trial {
            end: End::Changed,
            facts: serde_json::Value::Null,
        });
    }
    let started = Instant::now();
    let end = loop {
        if !session.active()? {
            break if session.passed {
                End::Passed
            } else {
                End::Failed
            };
        }
        let stop = cancelled();
        if stop || started.elapsed() >= timeout {
            let id = session.status()?.id;
            session.stop_test(id)?;
            break if stop { End::Cancelled } else { End::Timeout };
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let output = session.status()?.output;
    let mut facts = super::facts::extract(action, &output);
    if matches!(action, Action::Files | Action::Gamepads) && end == End::Passed {
        facts["hostVerified"] = true.into();
    }
    Ok(Trial { end, facts })
}

pub(super) enum Expectation {
    Paths {
        cache: String,
        data: String,
    },
    Graphics {
        light_copy: bool,
        weights: bool,
        triangle: bool,
        legacy_rgb32: bool,
        legacy_offsets: bool,
        legacy_gradients: bool,
        legacy_gather: bool,
        legacy_split_unknown: bool,
        tiles: bool,
        library: bool,
        legacy_queue: bool,
        lock_recovery: bool,
        locks: bool,
        ballot: bool,
        umax: bool,
    },
    Files(super::files::Exchange),
    Gamepads(super::feedback::Pipe),
    Devices,
    Spatial {
        stereo: bool,
        follow: bool,
        cushion: bool,
        retry: bool,
    },
    Check(&'static [&'static str]),
}

impl Expectation {
    pub(super) fn new(command: &Command, action: Action) -> Result<Option<Self>> {
        let disabled = |key: &str| {
            command
                .get_envs()
                .any(|(k, v)| k == key && v.is_some_and(|s| s == "0"))
        };
        let folder = |key: &str| {
            command
                .get_envs()
                .find(|(name, _)| *name == key)
                .and_then(|(_, value)| value?.to_str())
                .map(String::from)
                .context("Missing Wine drive mapping")
        };
        Ok(Some(match action {
            Action::Play
            | Action::Preflight
            | Action::Translate
            | Action::PrepareUsed
            | Action::PrepareAll => return Ok(None),
            Action::Check => Self::Paths {
                cache: folder("LARP_CACHE_DIR")?,
                data: folder("LARP_DATA_DIR")?,
            },
            Action::Runtime => Self::Check(&[
                "CPU: x86-64-v3 arithmetic matched.",
                "Threads:",
                "Exceptions:",
            ]),
            Action::Loader => Self::Check(&[
                "Loader: mapped image, import, entry and static TLS matched on 4 workers.",
                "Loader: host worker kept independent storage after unload.",
                "Loader: 256 synthetic report headers matched their text.",
            ]),
            Action::Files => bail!("File tests need both native scratch folders."),
            Action::Memory => Self::Check(&[
                "Memory: dirty pages",
                "Memory: 64 KiB aliases",
                "Memory: partial commit",
                "Memory: translated vector stores matched all 34 write-watch cases.",
                "Memory: split vector stores matched all 99 write-watch cases.",
                "Memory: 8 simulated Mac pressure levels matched.",
                "Memory: translated cache-line clears matched all 12 write-watch cases.",
                "Memory: translated write-back loops matched all 20 cases.",
            ]),
            Action::Devices => Self::Devices,
            Action::Spatial => Self::Spatial {
                retry: command
                    .get_envs()
                    .any(|(k, v)| k == "LARP_WINE_SPATIAL_RETRY" && v.is_some_and(|s| s == "1")),
                cushion: command
                    .get_envs()
                    .any(|(k, v)| k == "LARP_WINE_PCM_BUFFER" && v.is_some_and(|s| s == "1")),
                follow: !command
                    .get_envs()
                    .any(|(k, v)| k == "LARP_WINE_PCM_FOLLOW" && v.is_some_and(|s| s == "0")),
                stereo: command
                    .get_envs()
                    .any(|(k, v)| k == "LARP_WINE_PCM" && v.is_some_and(|s| s == "1")),
            },
            Action::Gamepads => bail!("Controller tests need the launcher feedback pipe."),
            Action::Audio => Self::Check(&[
                "WASAPI: silent shared output at ",
                "WASAPI: playback clock and silent buffer refills advanced before and after restart.",
            ]),
            Action::Graphics => Self::Graphics {
                light_copy: command
                    .get_envs()
                    .any(|(k, v)| k == "LARP_METAL_LIGHT_COPY" && v.is_some_and(|s| s == "1")),
                weights: !disabled("LARP_METAL_MESH_WEIGHTS"),
                triangle: !disabled("LARP_METAL_TRIANGLE_WEIGHTS"),
                legacy_rgb32: disabled("LARP_METAL_RGB32"),
                legacy_offsets: disabled("LARP_METAL_SAMPLE_OFFSETS"),
                legacy_gradients: disabled("LARP_METAL_GRADIENTS"),
                legacy_gather: disabled("LARP_METAL_GATHER"),
                legacy_split_unknown: disabled("LARP_METAL_SPLIT_UNKNOWN"),
                library: command.get_envs().any(|(k, v)| {
                    k == "LARP_METAL_PIPELINE_LIBRARY" && v.is_some_and(|s| s == "1")
                }),
                tiles: command
                    .get_envs()
                    .any(|(k, v)| k == "LARP_METAL_TILES" && v.is_some_and(|s| s == "1")),
                legacy_queue: disabled("LARP_METAL_QUEUE_RECOVERY"),
                lock_recovery: !disabled("LARP_METAL_LOCK_RECOVERY"),
                locks: !disabled("LARP_METAL_ATOMIC_LOCKS"),
                ballot: !disabled("LARP_METAL_LOCK_BALLOT"),
                umax: command
                    .get_envs()
                    .any(|(k, v)| k == "LARP_METAL_ATOMIC_UMAX" && v.is_some_and(|s| s == "1")),
            },
        }))
    }

    pub(super) fn verify(&self, log: &str) -> Result<()> {
        match self {
            Self::Paths { cache, data } => {
                ensure!(
                    !log.contains("POLICY VIOLATION"),
                    "The guest rejected a folder."
                );
                for (label, expected) in [("data_dir", data), ("cache_dir", cache)] {
                    let mut values = log.lines().filter_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        (name.trim() == label).then_some(value.trim())
                    });
                    ensure!(
                        values.next() == Some(expected.as_str()) && values.next().is_none(),
                        "Guest {label} missing or different. Check the prefix drive mappings."
                    );
                }
            }
            Self::Graphics {
                light_copy,
                weights,
                triangle,
                legacy_rgb32,
                legacy_offsets,
                legacy_gradients,
                legacy_gather,
                legacy_split_unknown,
                tiles,
                library,
                legacy_queue,
                lock_recovery,
                locks,
                ballot,
                umax,
            } => {
                let facts = super::facts::extract(Action::Graphics, log);
                ensure!(
                    [
                        "d32ShaderClear",
                        "d32ShaderUpload",
                        "d32ShaderClone",
                        "d32CopyClear",
                        "d32CopyUpload",
                        "d32CopyClone"
                    ]
                    .iter()
                    .all(|key| facts[*key] == true),
                    "D32 depth results are missing or incorrect. Check the guest build and graphics runtime."
                );
                ensure!(
                    [
                        "d24ShaderClear",
                        "d24ShaderUpload",
                        "d24ShaderClone",
                        "d24CopyClear",
                        "d24CopyUpload",
                        "d24CopyClone"
                    ]
                    .iter()
                    .all(|key| facts[*key] == true),
                    "D24 depth results are missing or incorrect. Check the guest build and graphics runtime."
                );
                // Keep a claimed native mesh tier accountable for its own
                // readback. Only a driver reporting no tier may substitute
                // the explicitly selected and fully tested alternative.
                let metal = facts["profile"] == "D3DMetal";
                ensure!(
                    facts["lightCopyTexels"] == 24192,
                    "Packed lighting copy failed or incomplete. Check the guest build and graphics runtime."
                );
                let forced = *light_copy && metal;
                ensure!(
                    !*library
                        || (metal
                            && facts["libraryWords"] == 64
                            && facts["libraryPixels"] == 33153),
                    "This driver could not reload the test pipelines. Turn off Pipeline libraries in D3DMetal → Cache and retry."
                );
                ensure!(
                    !*tiles || (metal && facts["tileWords"] == 262144),
                    "Sparse geometry needs a successful D3DMetal tier 2 remap check. Turn it off in Buffers and queues and retry."
                );
                ensure!(
                    !metal
                        || *legacy_split_unknown
                        || (facts["indirectParts"] == facts["groupParts"]
                            && matches!(
                                (
                                    facts["indirectGroups"].as_u64(),
                                    facts["groupParts"].as_u64()
                                ),
                                (Some(100000), Some(2)) | (Some(259200), Some(4))
                            )),
                    "Incomplete wide dispatch test. Check the guest build, group count and reset to group zero."
                );
                ensure!(
                    match facts["lightPath"].as_str() {
                        Some("cast") => !forced && facts["lightCastTexels"] == 24192,
                        Some("copy" | "refused") => !forced && facts["lightCastTexels"].is_null(),
                        Some("forced") => forced && facts["lightCastTexels"].is_null(),
                        _ => false,
                    },
                    "Packed lighting view failed or incomplete. On D3DMetal try Copy packed lighting."
                );
                ensure!(
                    !metal
                        || *legacy_offsets
                        || (facts["sampleValues"] == 416 && facts["samplePrograms"] == 13),
                    "Incomplete texture sample test. Check the guest version and texture offsets."
                );
                let gradients = if *legacy_offsets { 8 } else { 12 };
                ensure!(
                    !metal
                        || *legacy_gradients
                        || (facts["gradientPrograms"] == gradients
                            && facts["gradientValues"] == gradients * 32),
                    "Incomplete gradient test. Check the guest version and Texture gradient precision."
                );
                ensure!(
                    !metal
                        || *legacy_gather
                        || (facts["gatherPrograms"] == 4 && facts["gatherValues"] == 512),
                    "Incomplete gather position test. Check the guest version and Exact gather positions."
                );
                ensure!(
                    !metal
                        || *legacy_rgb32
                        || (facts["rgbWords"] == 4992 && facts["rgbCases"] == 13),
                    "Incomplete three-channel buffer test. Check the guest version and RGB32 results."
                );
                ensure!(
                    !metal
                        || !*locks
                        || facts["lockRecovery"] == (!*legacy_queue && *lock_recovery),
                    "The shared image lock recovery check did not match the selected settings."
                );
                ensure!(
                    !metal || *legacy_queue || facts["queueRecovery"] == true,
                    "Incomplete queue recovery test. Check the guest version and swap chain log."
                );
                ensure!(
                    !metal
                        || (facts["emulatedAtomics64"] == *locks
                            && facts["lockBallot"] == (*locks && *ballot)
                            && facts["combinedMaxima"] == (*locks && *ballot && *umax)),
                    "Image atomic mode does not match the selected D3DMetal profile. Check the guest version."
                );
                ensure!(
                    !metal
                        || facts["meshFallback"] != true
                        || (facts["meshWeights"] == *weights
                            && (!*weights || facts["meshWeightPixels"] == 33153)),
                    "Missing triangle weight results. Check the guest version and graphics runtime."
                );
                ensure!(
                    !metal
                        || (facts["geometryWeights"] == *triangle
                            && (!*triangle || facts["indexedWeightPixels"] == 33024)),
                    "Missing indexed triangle results. Check the guest version and geometry shader support."
                );
                let fallback = metal
                    && facts["meshFallback"] == true
                    && facts["meshReplayPixels"] == 33153
                    && facts["meshArgumentWords"] == 288
                    && facts["indirectMeshPixels"] == 33153;
                if facts["rayMode"] == "unavailable" {
                    bail!(
                        "DXR 1.1 is unavailable. With a D3DMetal runtime, select the D3DMetal profile and set Ray traversal to Auto."
                    );
                }
                let rays = (facts["rayMode"] == "software"
                    && metal
                    && facts["dxr11"].is_boolean()
                    && facts["softwareRays"] == 64
                    && facts["rayResults"] == 768)
                    || (facts["rayMode"] == "hardware"
                        && facts["dxr11"] == true
                        && facts["rayWords"] == 4781
                        && facts["rayPasses"] == 7);
                let native = facts["mesh"] == true && facts["meshPixels"] == 33153;
                ensure!(
                    log.lines().any(|s| s == "Guest checks passed.")
                        && facts["frames"] == 4
                        && facts["present"] == true
                        && facts["composition"] == true
                        && facts["scaledUiPixels"] == 2304
                        && facts["fractionalUiPixels"] == 4608
                        && facts["centredUiPixels"] == 2560
                        && facts["hdrUiPixels"] == 2304
                        && facts["indirectWords"] == 1280
                        && facts["atomicTexels"] == 24
                        && facts["atomicReturns"] == 512
                        && facts["mipViews"] == 4
                        && facts["volumeTexels"] == 16384
                        && facts["volumeWrites"] == 4
                        && rays
                        && facts["meshLinked"] == true
                        && (!metal || facts["meshFallback"] == false || fallback)
                        && (native || (facts["mesh"] == false && fallback)),
                    "Incomplete graphics test. Check the guest build, four frames, UI composition, indirect arguments, texture mips and volumes, image atomics, ray traversal and mesh readback."
                );
            }
            Self::Spatial {
                stereo,
                follow,
                cushion,
                retry,
            } => {
                let facts = super::facts::extract(Action::Spatial, log);
                let counters = (
                    facts["retrySuccesses"].as_u64(),
                    facts["retryAttempts"].as_u64(),
                );
                ensure!(
                    match counters {
                        (Some(done), Some(attempts)) =>
                            *retry
                                && !stereo
                                && done <= attempts
                                && attempts - done
                                    <= facts["fullBufferEvents"].as_u64().unwrap_or(0),
                        (None, None) => !retry || *stereo,
                        _ => false,
                    },
                    "Missing or inconsistent Wine spatial retry counts. Check the guest version."
                );
                ensure!(
                    (facts["bufferRestart"] == true) == (*stereo && *cushion),
                    "Missing or unexpected stereo restart after an empty buffer. Check the guest version or turn off Extra audio buffer."
                );
                let max = facts["maxFrames"].as_u64().unwrap_or(0);
                let frames = facts["frames"].as_u64().unwrap_or(0);
                ensure!(
                    log.lines().any(|s| s == "Guest checks passed.")
                        && facts["stopStage"].is_null()
                        && facts["stereoMix"] == *stereo
                        && facts["outputRecovery"] == (*stereo && *follow)
                        && (!stereo
                            || (max == 256
                                && frames == 12288
                                && facts["written"].as_u64().is_some_and(|n| n == frames)))
                        && facts["objects"] == 2
                        && facts["sampleHz"] == 48_000
                        && facts["updates"] == 48
                        && (1..=4_800).contains(&max)
                        && (48..=48 * max).contains(&frames),
                    "Missing static audio objects or silent stream updates. Check the Wine output device."
                );
            }
            Self::Gamepads(pipe) => {
                let facts = super::facts::extract(Action::Gamepads, log);
                ensure!(
                    log.lines().any(|s| s == "Guest checks passed.")
                        && facts["packets"] == 32
                        && facts["slots"] == 4
                        && facts["motorReplies"] == 32,
                    "Missing Apple controller test or motor replies. Check the guest version."
                );
                pipe.verify()?;
            }
            Self::Devices => {
                let facts = super::facts::extract(Action::Devices, log);
                ensure!(
                    log.lines().any(|s| s == "Guest checks passed.")
                        && facts["inputMasks"] == 16384
                        && facts["shortcutCases"] == 30
                        && facts["wheelCases"] == 240
                        && [
                            "rawInput",
                            "xinput",
                            "audioOutput",
                            "rosettaFocus",
                            "rosettaKeys",
                            "rosettaScroll"
                        ]
                        .iter()
                        .all(|&key| facts[key].is_boolean()),
                    "Incomplete input test or device report. Use a guest built from this branch."
                );
            }
            Self::Files(exchange) => {
                ensure!(
                    log.lines().any(|s| s == "Guest checks passed.")
                        && super::facts::extract(Action::Files, log)["bytesPerFile"]
                            == larp_core::file_probe::LEN,
                    "Missing file exchange result. Check both drive mappings."
                );
                exchange.verify()?;
            }
            Self::Check(expected) => {
                ensure!(
                    log.lines().any(|s| s == "Guest checks passed.")
                        && expected
                            .iter()
                            .all(|prefix| log.lines().any(|line| line.starts_with(prefix))),
                    "Incomplete result. Check the Wine executable and use a guest built from this branch."
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_test_maps_to_play_or_allows_extra_arguments() {
        for name in [
            "paths", "runtime", "loader", "files", "memory", "devices", "gamepads", "audio",
            "spatial", "graphics",
        ] {
            assert_ne!(parse(&[name.into()]).unwrap(), Action::Play);
            assert!(parse(&[name.into(), "--execute".into()]).is_err());
        }
        assert!(parse(&[]).is_err());
        assert!(parse(&["play".into()]).is_err());
        assert!(parse(&["preflight".into()]).is_err());
    }

    #[test]
    fn check_requires_both_exact_paths_and_no_rejected_folders() {
        let mut command = Command::new("unused");
        assert!(Expectation::new(&command, Action::Check).is_err());
        command
            .env("LARP_CACHE_DIR", "S:\\a b")
            .env("LARP_DATA_DIR", "R:\\test");
        let expected = Expectation::new(&command, Action::Check).unwrap().unwrap();
        let log = "game_dir    : (not set)\r\ncache_dir  : S:\\a b\r\ndata_dir : R:\\test\r\n";
        expected.verify(log).unwrap();
        for bad in [
            log.replace("R:", "S:"),
            log.replace("test", "testing"),
            log.repeat(2),
            format!("{log}POLICY VIOLATION: folder"),
        ] {
            assert!(expected.verify(&bad).is_err());
        }
    }

    #[test]
    fn frame_alone_cannot_confirm_the_screen_and_indirect_pipelines() {
        let graphics = Expectation::new(&Command::new("unused"), Action::Graphics)
            .unwrap()
            .unwrap();
        let sample = "D3D12: wave operations true (8 to 32 lanes), 64-bit integers true, mesh shaders true.\n\
            D3D12: draw, fence and readback matched all 33153 pixels.\n\
            D3D12: draw, fence and readback matched all 83635 pixels.\n\
            D3D12: draw, fence and readback matched all 83635 pixels.\n\
            D3D12: draw, fence and readback matched all 33153 pixels.\n\
            DXGI: Present accepted four frames across two buffer resizes.\n\
            D3D12: DXR tier 1.1 true, barycentrics true, stencil reference output true, GPU upload heaps false.\n\
            D3D12: ray walk mode hardware.\n\
            D3D12: ray tracing helpers matched all 4781 words across 7 passes.\n\
            D3D12: downsampled UI matched 2304 pixels.\n\
            D3D12: fractional UI matched 4608 pixels.\n\
            D3D12: centred UI matched 2560 pixels.\n\
            D3D12: HDR10 UI matched 2304 pixels.\n\
            D3D12: composition and overlay pipelines created.\n\
            D3D12: indirect clamp matched all 1280 words (serial, 4 parts).\n\
            D3D12: writable texture sizes matched all 4 mip views.\n\
            D3D12: packed light copy matched 24192 of 24192 texels across 3 mips.\n\
            D3D12: packed light path copy.\n\
            D3D12: D32 depth, 1152 texels per pass. Shader clear true, upload true, clone true. Copy clear true, upload true, clone true.\n\
            D3D12: D24 depth, 1152 texels per pass. Shader clear true, upload true, clone true. Copy clear true, upload true, clone true.\n\
            D3D12: volume reads matched all 16384 texels across 4 writes (split false).\n\
            D3D12: 64-bit image atomics matched 24 texels and 512 return values.\n\
            D3D12: translated and linked the synthetic mesh.\n\
            D3D12: translated mesh dispatch, fence and readback matched all 33153 pixels.\n\
            Guest checks passed.\n";
        graphics.verify(sample).unwrap();
        let cast = sample.replace("path copy.", "path cast.");
        assert!(graphics.verify(&cast).is_err());
        let cast = format!(
            "D3D12: packed light cast matched 24192 of 24192 texels across 3 mips.\n{cast}"
        );
        graphics.verify(&cast).unwrap();
        assert!(
            graphics
                .verify(&cast.replace("cast matched 24192", "cast matched 0"))
                .is_err()
        );
        assert!(
            graphics
                .verify(&cast.replace("copy matched 24192", "copy matched 1"))
                .is_err()
        );
        assert!(
            graphics
                .verify(&cast.replace("path cast.", "path refused."))
                .is_err()
        );
        graphics
            .verify(&sample.replace("path copy.", "path refused."))
            .unwrap();
        assert!(
            graphics
                .verify(&sample.replace("D32 depth", "unsupported"))
                .is_err()
        );
        assert!(
            graphics
                .verify(&sample.replace("Copy clear true", "Copy clear false"))
                .is_err()
        );
        assert!(
            graphics
                .verify(&sample.replace("16384 texels", "8192 texels"))
                .is_err()
        );
        let missing = sample.replace("4781 words", "100 words");
        assert!(graphics.verify(&missing).is_err());
        let no_dxr = missing.replace("DXR tier 1.1 true", "DXR tier 1.1 false");
        assert!(graphics.verify(&no_dxr).is_err());
        assert!(
            graphics
                .verify(&no_dxr.replace("mode hardware", "mode software"))
                .is_err()
        );
        assert!(
            graphics
                .verify(&sample.replace("DXR tier 1.1", "unknown"))
                .is_err()
        );
        let metal = format!(
            "D3D12: compatibility profile D3DMetal.\nD3D12: shared image lock recovery true.\nD3D12: 64-bit image atomic emulation true.\nD3D12: image lock ballot true.\nD3D12: combined image maxima false.\n{sample}"
        );
        assert!(graphics.verify(&metal).is_err());
        let metal = format!(
            "D3D12: geometry weight fallback true.\n\
             D3D12: indexed triangle weights, fence and readback matched all 33024 pixels.\n\
             D3D12: triangle weight fallback true.\n\
             D3D12: mesh triangle weights, fence and readback matched all 33153 pixels.\n\
             D3D12: compute mesh fallback true.\n\
             D3D12: compute mesh replay, fence and readback matched all 33153 pixels.\n\
             D3D12: indirect mesh replay, fence and readback matched all 33153 pixels.\n\
             D3D12: indirect mesh batches matched all 288 words.\n{metal}"
        );
        assert!(graphics.verify(&metal).is_err());
        let mut legacy = Command::new("unused");
        legacy
            .env("LARP_METAL_SAMPLE_OFFSETS", "0")
            .env("LARP_METAL_GRADIENTS", "0")
            .env("LARP_METAL_GATHER", "0")
            .env("LARP_METAL_SPLIT_UNKNOWN", "0")
            .env("LARP_METAL_RGB32", "0")
            .env("LARP_METAL_QUEUE_RECOVERY", "0");
        Expectation::new(&legacy, Action::Graphics)
            .unwrap()
            .unwrap()
            .verify(&metal.replace("lock recovery true", "lock recovery false"))
            .unwrap();
        let metal = format!("D3D12: RGB32 buffers matched 4992 words across 13 cases.\n{metal}");
        assert!(graphics.verify(&metal).is_err());
        let metal = format!(
            "D3D12: simulated queue loss recovered on direct and compute queues, swap chain recreated.\n{metal}"
        );
        assert!(graphics.verify(&metal).is_err());
        let metal = format!("D3D12: sample offsets matched 416 values in 13 programs.\n{metal}");
        assert!(graphics.verify(&metal).is_err());
        let metal = format!(
            "D3D12: verified 259200 indirect groups in 4 parts and restored group zero.\n{metal}"
        );
        assert!(graphics.verify(&metal).is_err());
        let metal = format!("D3D12: gather positions matched 512 values in 4 programs.\n{metal}");
        let no_gradients = Expectation::new(
            Command::new("unused").env("LARP_METAL_GRADIENTS", "0"),
            Action::Graphics,
        )
        .unwrap()
        .unwrap();
        no_gradients.verify(&metal).unwrap();
        let no_offsets = Expectation::new(
            Command::new("unused").env("LARP_METAL_SAMPLE_OFFSETS", "0"),
            Action::Graphics,
        )
        .unwrap()
        .unwrap();
        let plain = format!("D3D12: explicit gradients matched 256 values in 8 programs.\n{metal}");
        no_offsets.verify(&plain).unwrap();
        assert!(
            no_offsets
                .verify(&plain.replace("256 values", "384 values"))
                .is_err()
        );
        assert!(graphics.verify(&plain).is_err());
        let metal =
            format!("D3D12: explicit gradients matched 384 values in 12 programs.\n{metal}");
        graphics.verify(&metal).unwrap();
        assert!(no_offsets.verify(&metal).is_err());
        assert!(
            graphics
                .verify(&metal.replace("384 values", "383 values"))
                .is_err()
        );
        assert!(graphics.verify(&format!("{plain}\n{metal}")).is_err());
        let no_gather = Expectation::new(
            Command::new("unused").env("LARP_METAL_GATHER", "0"),
            Action::Graphics,
        )
        .unwrap()
        .unwrap();
        let no_gather_log =
            metal.replace("D3D12: gather positions matched 512 values in 4 programs.\n", "");
        assert!(!no_gather_log.contains("gather positions"));
        no_gather.verify(&no_gather_log).unwrap();
        assert!(graphics.verify(&no_gather_log).is_err());
        assert!(
            graphics
                .verify(&metal.replace("512 values", "511 values"))
                .is_err()
        );
        let mut command = Command::new("unused");
        command.env("LARP_METAL_PIPELINE_LIBRARY", "1");
        let library = Expectation::new(&command, Action::Graphics)
            .unwrap()
            .unwrap();
        let line = "D3D12: pipeline libraries reloaded 64 words and 33153 pixels.";
        let reloaded = format!("{line}\n{metal}");
        library.verify(&reloaded).unwrap();
        assert!(library.verify(&metal).is_err());
        assert!(
            library
                .verify(&reloaded.replace("33153 pixels.", "33152 pixels."))
                .is_err()
        );
        assert!(library.verify(&format!("{line}\n{reloaded}")).is_err());
        command.env_remove("LARP_METAL_PIPELINE_LIBRARY");
        command.env("LARP_METAL_TILES", "1");
        let tiles = Expectation::new(&command, Action::Graphics)
            .unwrap()
            .unwrap();
        assert!(tiles.verify(&metal).is_err());
        let tiled = format!("D3D12: geometry tiles tier 2 verified 262144 words.\n{metal}");
        tiles.verify(&tiled).unwrap();
        for tier in [3, 4] {
            tiles
                .verify(&tiled.replace("tiles tier 2", &format!("tiles tier {tier}")))
                .unwrap();
        }
        assert!(
            tiles
                .verify(&tiled.replace("tiles tier 2", "tiles tier 1"))
                .is_err()
        );
        assert!(tiles.verify(&tiled.replace("262144", "262143")).is_err());
        assert!(
            tiles
                .verify(&format!(
                    "D3D12: geometry tiles tier 4 verified 262144 words.\n{tiled}"
                ))
                .is_err()
        );
        let two = metal.replace("259200 indirect groups in 4", "100000 indirect groups in 2");
        assert!(graphics.verify(&two).is_err());
        graphics
            .verify(&two.replace("serial, 4 parts", "serial, 2 parts"))
            .unwrap();
        for invalid in ["259199", "100000"] {
            assert!(graphics.verify(&metal.replace("259200", invalid)).is_err());
        }
        assert!(
            graphics
                .verify(&metal.replace("restored group zero", "missing reset"))
                .is_err()
        );
        assert!(
            graphics
                .verify(&metal.replace("416 values", "415 values"))
                .is_err()
        );
        let forced = metal.replace("path copy.", "path forced.");
        assert!(graphics.verify(&forced).is_err());
        let copied = Expectation::new(
            Command::new("unused").env("LARP_METAL_LIGHT_COPY", "1"),
            Action::Graphics,
        )
        .unwrap()
        .unwrap();
        copied.verify(&forced).unwrap();
        assert!(copied.verify(&metal).is_err());
        let combined = metal.replace("maxima false", "maxima true");
        assert!(graphics.verify(&combined).is_err());
        let mut enable = Command::new("unused");
        enable.env("LARP_METAL_ATOMIC_UMAX", "1");
        let folded = Expectation::new(&enable, Action::Graphics)
            .unwrap()
            .unwrap();
        folded.verify(&combined).unwrap();
        assert!(folded.verify(&metal).is_err());
        let old_vote = metal.replace("ballot true", "ballot false");
        assert!(graphics.verify(&old_vote).is_err());
        let configured = |off| {
            Expectation::new(Command::new("unused").env(off, "0"), Action::Graphics)
                .unwrap()
                .unwrap()
        };
        enable.env("LARP_METAL_LOCK_BALLOT", "0");
        let inactive = Expectation::new(&enable, Action::Graphics)
            .unwrap()
            .unwrap();
        inactive.verify(&old_vote).unwrap();
        assert!(inactive.verify(&combined).is_err());
        let no_recovery = metal.replace("lock recovery true", "lock recovery false");
        assert!(graphics.verify(&no_recovery).is_err());
        let legacy_locks = configured("LARP_METAL_LOCK_RECOVERY");
        legacy_locks.verify(&no_recovery).unwrap();
        assert!(legacy_locks.verify(&metal).is_err());
        let old = configured("LARP_METAL_LOCK_BALLOT");
        old.verify(&old_vote).unwrap();
        assert!(old.verify(&metal).is_err());
        let native = configured("LARP_METAL_ATOMIC_LOCKS");
        native
            .verify(&old_vote.replace("emulation true", "emulation false"))
            .unwrap();
        assert!(native.verify(&old_vote).is_err());
        let software = metal
            .replace("mode hardware", "mode software")
            .replace("4781 words", "missing");
        assert!(graphics.verify(&software).is_err());
        let software = format!(
            "D3D12: software ray traversal matched all 64 rays and 768 results.\n{software}"
        );
        graphics.verify(&software).unwrap();
        let automatic = software.replace("DXR tier 1.1 true", "DXR tier 1.1 false");
        graphics.verify(&automatic).unwrap();
        for mode in ["unavailable", "reduced", "hardware", "missing"] {
            assert!(
                graphics
                    .verify(&automatic.replace("mode software", &format!("mode {mode}")))
                    .is_err()
            );
        }
        let fallback = metal
            .replace("mesh shaders true", "mesh shaders false")
            .replace("translated mesh dispatch", "missing");
        graphics.verify(&fallback).unwrap();
        let mut no_weights = Command::new("unused");
        no_weights.env("LARP_METAL_MESH_WEIGHTS", "0");
        let old = Expectation::new(&no_weights, Action::Graphics)
            .unwrap()
            .unwrap();
        let without = fallback
            .replace(
                "triangle weight fallback true",
                "triangle weight fallback false",
            )
            .replace("mesh triangle weights,", "missing");
        old.verify(&without).unwrap();
        assert!(old.verify(&fallback).is_err());
        assert!(graphics.verify(&without).is_err());
        let without_geometry = fallback
            .replace(
                "geometry weight fallback true",
                "geometry weight fallback false",
            )
            .replace("indexed triangle weights,", "missing");
        let old = configured("LARP_METAL_TRIANGLE_WEIGHTS");
        old.verify(&without_geometry).unwrap();
        assert!(old.verify(&fallback).is_err());
        assert!(graphics.verify(&without_geometry).is_err());
        for missing in [
            "geometry weight fallback true",
            "indexed triangle weights,",
            "triangle weight fallback true",
            "mesh triangle weights,",
            "profile D3DMetal",
            "mesh shaders false",
            "compute mesh fallback true",
            "compute mesh replay",
            "indirect mesh replay",
            "288 words",
        ] {
            assert!(
                graphics
                    .verify(&fallback.replace(missing, "missing"))
                    .is_err()
            );
        }
        let disabled = metal
            .replace("compute mesh fallback true", "compute mesh fallback false")
            .replace("compute mesh replay", "missing")
            .replace("indirect mesh replay", "missing");
        graphics.verify(&disabled).unwrap();
        assert!(
            graphics
                .verify(&disabled.replace("mesh shaders true", "mesh shaders false"))
                .is_err()
        );
        assert!(
            graphics
                .verify(&metal.replace("translated mesh dispatch", "missing"))
                .is_err()
        );
        for missing in [
            "83635 pixels.",
            "composition and overlay",
            "downsampled UI",
            "fractional UI",
            "centred UI",
            "HDR10 UI",
            "indirect clamp",
            "DXGI:",
            "two buffer resizes",
            "writable texture sizes",
            "24 texels",
            "512 return values",
            "translated and linked",
            "translated mesh dispatch",
            "33153 pixels.\nGuest",
            "Guest checks",
        ] {
            assert!(
                graphics
                    .verify(&sample.replace(missing, "missing"))
                    .is_err()
            );
        }
    }

    #[test]
    fn enumerating_a_device_is_not_a_silent_playback_test() {
        let audio = Expectation::new(&Command::new("unused"), Action::Audio)
            .unwrap()
            .unwrap();
        let report = "WASAPI: default output, 2 channels at 48000 Hz.\nGuest checks passed.\n";
        assert!(audio.verify(report).is_err());
        let spatial = Expectation::new(&Command::new("unused"), Action::Spatial)
            .unwrap()
            .unwrap();
        let complete = "Spatial audio: Wine stereo mix false.\nSpatial audio: simulated output recovery false.\nSpatial audio: 2 static objects at 48000 Hz, 480 frames maximum, 23040 frames submitted.\nSpatial audio: 48 silent object updates completed across two starts.\nGuest checks passed.\n";
        spatial.verify(complete).unwrap();
        let retry = Expectation::new(
            Command::new("unused").env("LARP_WINE_SPATIAL_RETRY", "1"),
            Action::Spatial,
        )
        .unwrap()
        .unwrap();
        assert!(retry.verify(complete).is_err());
        let report = |recovered: u32, attempts: u32| {
            format!(
                "Spatial audio: {recovered} of {attempts} native retries recovered.\nSpatial audio: 2 full-buffer events deferred.\n{complete}"
            )
        };
        for (ok, total) in [(0, 0), (1, 1), (1, 3), (48, 50)] {
            let sample = report(ok, total);
            retry.verify(&sample).unwrap();
            assert!(spatial.verify(&sample).is_err());
        }
        for (ok, total) in [(2, 1), (0, 3), (49, 49), (1, 145)] {
            assert!(retry.verify(&report(ok, total)).is_err());
        }
        let stereo = Expectation::new(
            Command::new("unused").env("LARP_WINE_PCM", "1"),
            Action::Spatial,
        )
        .unwrap()
        .unwrap();
        assert!(stereo.verify(complete).is_err());
        let mixed = complete
            .replace(
                "mix false.",
                "mix true.\nSpatial audio: 12288 stereo frames written to WASAPI.",
            )
            .replace("recovery false", "recovery true")
            .replace("480 frames", "256 frames")
            .replace("23040", "12288");
        stereo.verify(&mixed).unwrap();
        let buffered = Expectation::new(
            Command::new("unused")
                .env("LARP_WINE_PCM", "1")
                .env("LARP_WINE_PCM_BUFFER", "1"),
            Action::Spatial,
        )
        .unwrap()
        .unwrap();
        let restarted = format!("Spatial audio: buffered restart after a gap true.\n{mixed}");
        assert!(buffered.verify(&mixed).is_err());
        assert!(stereo.verify(&restarted).is_err());
        assert!(
            buffered
                .verify(&restarted.replace("gap true", "gap false"))
                .is_err()
        );
        assert!(
            buffered
                .verify(&format!(
                    "Spatial audio: stopped at refill after 48 complete updates.\n{restarted}"
                ))
                .is_err()
        );
        buffered.verify(&restarted).unwrap();
        let pinned = Expectation::new(
            Command::new("unused")
                .env("LARP_WINE_PCM", "1")
                .env("LARP_WINE_PCM_FOLLOW", "0"),
            Action::Spatial,
        )
        .unwrap()
        .unwrap();
        let kept = mixed.replace("recovery true", "recovery false");
        assert!(stereo.verify(&kept).is_err());
        pinned.verify(&kept).unwrap();
        assert!(pinned.verify(&mixed).is_err());
        assert!(spatial.verify(&mixed).is_err());
        assert!(
            stereo
                .verify(&mixed.replace("12288 stereo", "123 stereo"))
                .is_err()
        );
        for (old, new) in [
            ("48000", "44100"),
            ("2 static", "1 static"),
            ("23040", "23041"),
            ("480 frames", "8192 frames"),
            ("48 silent", "47 silent"),
            ("Guest checks passed.", ""),
        ] {
            assert!(spatial.verify(&complete.replace(old, new)).is_err());
        }
        assert!(spatial.verify(&complete.repeat(2)).is_err());
        let opened = "WASAPI: silent shared output at 48000 Hz, 4800 frames per buffer.\n";
        assert!(
            audio
                .verify(&format!("{opened}Guest checks passed."))
                .is_err()
        );
        audio.verify(&format!("{opened}WASAPI: playback clock and silent buffer refills advanced before and after restart.\nGuest checks passed.")).unwrap();
    }

    #[test]
    fn zero_exit_without_the_requested_probe_is_inconclusive() {
        let command = Command::new("unused");
        assert!(Expectation::new(&command, Action::Play).unwrap().is_none());
        let devices = Expectation::new(&command, Action::Devices)
            .unwrap()
            .unwrap();
        assert!(devices.verify("Guest checks passed.").is_err());
        let partial = "WASAPI: unavailable.\nRaw Input: mice 0\nXInput: 0 connected slots.\n";
        assert!(devices.verify(partial).is_err());
        assert!(
            devices
                .verify(&format!("{partial}Guest checks passed.\n"))
                .is_err()
        );
        let report = "WASAPI: default output unavailable (test).\nRaw Input: enumeration unavailable.\nXInput: 0 connected slots.\n";
        let old = format!(
            "{report}Input: 16384 button combinations, focus, reconnect and motor reset matched (Rosetta focus true).\nGuest checks passed.\n"
        );
        assert!(devices.verify(&old).is_err());
        let shortcuts = format!("Input: 30 shortcut cases matched (Rosetta keys false).\n{old}");
        assert!(devices.verify(&shortcuts).is_err());
        devices
            .verify(&format!(
                "Input: 240 wheel splits matched (Rosetta scrolling false).\n{shortcuts}"
            ))
            .unwrap();
    }
}
