//! Public subset of the guest's local log. Never copy an arbitrary line,
//! path, device name, driver string, error or command argument. Preserve
//! completed checks even when a later requirement fails.

use super::config::Action;
use regex::Regex;
use serde_json::{Map, Value};

/// Only exact lines with bounded numbers, booleans or fixed alternatives
/// reach the CLI. Enforce the same constraints again in the kit when
/// reading a report from a different machine.
pub(super) fn extract(action: Action, log: &str) -> Value {
    let mut facts = Map::new();
    let has = |text| log.lines().any(|line| line == text);
    let mut observe = |pattern: &str, keys: &[&str]| {
        let pattern = Regex::new(&format!(r"(?m)^{pattern}\r?$")).expect("guest report pattern");
        let mut matches = pattern.captures_iter(log);
        let Some(fields) = matches.next() else { return };
        if matches.next().is_some() {
            return; // Don't pick between contradictory reports.
        }
        assert_eq!(keys.len() + 1, fields.len());
        for (name, value) in keys.iter().zip(fields.iter().skip(1)) {
            let Some(field) = value else { continue };
            let value = match field.as_str() {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                other => match other.parse::<u64>() {
                    Ok(n) => Value::from(n),
                    Err(_) => Value::from(other),
                },
            };
            facts.insert((*name).to_owned(), value);
        }
    };
    match action {
        Action::Runtime => {
            observe(
                r"Guest runtime: Wine ([1-9][0-9]?\.[0-9]{1,2}(?:\.[0-9]{1,2})?|unknown) on (Darwin|Linux|other|unknown), translation hint (VirtualApple|CrossArch|unknown), Rosetta path (true|false)\.",
                &["wineVersion", "wineHost", "translationHint", "rosettaPath"],
            );
            observe(
                r"Threads: independent thread-local values matched\. Clock advanced across threads \(reported frequency ([1-9][0-9]{0,10}) Hz\)\.",
                &["clockHz"],
            );
            if has("CPU: x86-64-v3 arithmetic matched.") {
                facts.insert("cpuV3".into(), true.into());
            }
            if has("Exceptions: a Windows handler received and resumed a test exception.") {
                facts.insert("exception".into(), true.into());
            }
            for (line, ok) in [
                (
                    "Rosetta: isolated vector check passed without OSXSAVE.",
                    true,
                ),
                ("Rosetta: isolated vector check did not pass.", false),
            ] {
                if has(line) {
                    facts.insert("vectorCheck".into(), ok.into());
                }
            }
        }
        Action::Loader => {
            observe(
                r"Loader: (256) synthetic report headers matched their text\.",
                &["reportPairs"],
            );
            observe(
                r"Loader: mapped image, import, entry and static TLS matched on (4) workers\.",
                &["workers"],
            );
            if has("Loader: host worker kept independent storage after unload.") {
                facts.insert("afterUnload".into(), true.into());
            }
        }
        Action::Files => {
            observe(
                r"Files: two Unicode paths, sharing, overlapped reads, mapped writes and replacements matched \((131109) bytes each, host true\)\.",
                &["bytesPerFile"],
            );
        }
        Action::Memory => {
            observe(
                r"Memory: dirty pages and reset matched \((4096|8192|16384|32768|65536) bytes per write-watch page\)\.",
                &["pageBytes"],
            );
            observe(
                r"Memory: translated vector stores matched all (34) write-watch cases\.",
                &["stores"],
            );
            observe(
                r"Memory: split vector stores matched all (99) write-watch cases\.",
                &["wideStores"],
            );
            observe(
                r"Memory: (8) simulated Mac pressure levels matched\.",
                &["pressureChecks"],
            );
            observe(
                r"Memory: translated cache-line clears matched all (12) write-watch cases\.",
                &["clears"],
            );
            observe(
                r"Memory: translated write-back loops matched all (20) cases\.",
                &["writeBacks"],
            );
            if has("Memory: 64 KiB aliases shared writes and separated after remapping.") {
                facts.insert("aliases".into(), true.into());
            }
            if has("Memory: partial commit preserved the adjacent page's protection.") {
                facts.insert("partialCommit".into(), true.into());
            }
        }
        Action::Gamepads => {
            observe(
                r"Apple controllers: haptic pattern validated, ([0-9]{1,3}) capable profiles\.",
                &["hapticPads"],
            );
            observe(
                r"Apple controllers: (32) synthetic motor replies sent\.",
                &["motorReplies"],
            );
            observe(
                r"Apple controllers: (32) synthetic packets matched across (4) slots\.",
                &["packets", "slots"],
            );
            observe(
                r"Apple controllers: ([0-9]{1,3}) extended profiles available\.",
                &["nativePads"],
            );
            if has("Apple controllers: framework snapshot matched.") {
                facts.insert("snapshot".into(), true.into());
            }
        }
        Action::Devices => {
            observe(
                r"Input: (30) shortcut cases matched \(Rosetta keys (true|false)\)\.",
                &["shortcutCases", "rosettaKeys"],
            );
            observe(
                r"Input: (240) wheel splits matched \(Rosetta scrolling (true|false)\)\.",
                &["wheelCases", "rosettaScroll"],
            );
            observe(
                r"Input: (16384) button combinations, focus, reconnect and motor reset matched \(Rosetta focus (true|false)\)\.",
                &["inputMasks", "rosettaFocus"],
            );
            observe(
                r"Raw Input: mice ([0-9]{1,4}), keyboards ([0-9]{1,4}), other HID devices ([0-9]{1,4})\.",
                &["mice", "keyboards", "otherHid"],
            );
            observe(r"XInput: ([0-4]) connected slots\.", &["controllers"]);
            observe(
                r"WASAPI: default output, ([1-9][0-9]?) channels at ([1-9][0-9]{3,5}) Hz, (8|16|24|32|64) bits(?:, [0-9]{1,4}\.[0-9]{2} ms default period)?\.",
                &["channels", "sampleHz", "sampleBits"],
            );
            if has("Raw Input: enumeration unavailable.") {
                facts.insert("rawInput".into(), false.into());
            } else if facts.contains_key("mice") {
                facts.insert("rawInput".into(), true.into());
            }
            if has("XInput: capability query unavailable.") {
                facts.insert("xinput".into(), false.into());
            } else if facts.contains_key("controllers") {
                facts.insert("xinput".into(), true.into());
            }
            if facts.contains_key("channels") {
                facts.insert("audioOutput".into(), true.into());
            } else if log
                .lines()
                .any(|l| l.starts_with("WASAPI: default output unavailable ("))
            {
                facts.insert("audioOutput".into(), false.into());
            }
        }
        Action::Audio => {
            observe(
                r"WASAPI: silent shared output at ([1-9][0-9]{3,5}) Hz, ([1-9][0-9]{0,5}) frames per buffer\.",
                &["sampleHz", "bufferFrames"],
            );
            if has(
                "WASAPI: playback clock and silent buffer refills advanced before and after restart.",
            ) {
                facts.insert("restart".into(), true.into());
            }
        }
        Action::Spatial => {
            observe(
                r"Spatial audio: ([0-9]|[1-3][0-9]|4[0-8]) of ([0-9]|[1-9][0-9]|1[0-3][0-9]|14[0-4]) native retries recovered\.",
                &["retrySuccesses", "retryAttempts"],
            );
            observe(
                r"Spatial audio: ([0-9]|[1-8][0-9]|9[0-6]) full-buffer events deferred\.",
                &["fullBufferEvents"],
            );
            observe(
                r"Spatial audio: ([0-9]|[1-8][0-9]|9[0-6]) consecutive deferrals at most\.",
                &["longestDeferralRun"],
            );
            observe(
                r"Spatial audio: stopped at (endpoint|client|format|stream|objects|start|event|room|reopen|drain|refill|begin|buffer|end|stop|delivery) after ([0-9]|[1-3][0-9]|4[0-8]) complete updates\.",
                &["stopStage", "completedBeforeStop"],
            );
            observe(
                r"Spatial audio: Wine stereo mix (true|false)\.",
                &["stereoMix"],
            );
            observe(
                r"Spatial audio: simulated output recovery (true|false)\.",
                &["outputRecovery"],
            );
            observe(
                r"Spatial audio: buffered restart after a gap (true|false)\.",
                &["bufferRestart"],
            );
            observe(
                r"Spatial audio: ([1-9][0-9]{0,5}) stereo frames written to WASAPI\.",
                &["written"],
            );
            observe(
                r"Spatial audio: (2) static objects at (48000) Hz, ([1-9][0-9]{0,3}) frames maximum, ([1-9][0-9]{0,5}) frames submitted\.",
                &["objects", "sampleHz", "maxFrames", "frames"],
            );
            observe(
                r"Spatial audio: (48) silent object updates completed across two starts\.",
                &["updates"],
            );
        }
        Action::Graphics => {
            let library = "(D3DMetal|vkd3d|DXVK|DXMT|Wine|Apple|Microsoft|absent|unknown)";
            observe(
                &format!(
                    r"D3D12: loaded libraries d3d12 {library}, d3d12core {library}, dxgi {library}\."
                ),
                &["d3d12Provider", "d3d12CoreProvider", "dxgiProvider"],
            );
            observe(
                r"D3D12: feature level (11\.0|12\.0) device created \(Wine: (true|false)\)\.",
                &["featureLevel", "wine"],
            );
            observe(
                r"D3D12: compatibility profile (Default|D3DMetal)\.",
                &["profile"],
            );
            observe(
                r"D3D12: view heap protection (true|false)\.",
                &["viewFills"],
            );
            observe(r"DXGI: local memory query (true|false)\.", &["memoryQuery"]);
            observe(
                r"DXGI: local budget ([0-9]{1,7}) MiB\.",
                &["localBudgetMiB"],
            );
            observe(
                r"DXGI: local usage increased with three buffers (true|false)\.",
                &["localUsageIncreased"],
            );
            observe(
                r"D3D12: tracked three graphics heaps (true|false), released (true|false)\.",
                &["trackedHeaps", "releasedHeaps"],
            );
            observe(
                r"D3D12: (4) shared budget cases matched\.",
                &["budgetCases"],
            );
            observe(
                r"D3D12: shader model ([56]\.[0-9]|unknown), enhanced barriers (true|false), binding tier 3 (true|false), typed UAV loads (true|false)\.",
                &[
                    "shaderModel",
                    "enhancedBarriers",
                    "bindingTier3",
                    "typedUav",
                ],
            );
            observe(
                r"D3D12: wave operations (true|false) \(([0-9]{1,3}) to ([0-9]{1,3}) lanes\), 64-bit integers (true|false), mesh shaders (true|false)\.",
                &["waveOps", "minWave", "maxWave", "int64", "mesh"],
            );
            observe(
                r"D3D12: DXR tier 1\.1 (true|false), barycentrics (true|false), stencil reference output (true|false), GPU upload heaps (true|false)\.",
                &["dxr11", "barycentrics", "stencilRef", "gpuUpload"],
            );
            observe(
                r"D3D12: ray walk mode (hardware|software|reduced|unavailable)\.",
                &["rayMode"],
            );
            observe(
                r"D3D12: software ray traversal matched all (64) rays and (768) results\.",
                &["softwareRays", "rayResults"],
            );
            observe(
                r"D3D12: Wine shader helpers (true|false)\.",
                &["wineShaders"],
            );
            observe(
                r"D3D12: indirect clamp matched all (1280) words \((precompiled|parallel|serial), (2|4) parts\)\.",
                &["indirectWords", "indirectMode", "indirectParts"],
            );
            observe(
                r"D3D12: verified (100000|259200) indirect groups in (2|4) parts and restored group zero\.",
                &["indirectGroups", "groupParts"],
            );
            observe(
                r"D3D12: geometry tiles tier ([234]) verified (262144) words\.",
                &["tileTier", "tileWords"],
            );
            observe(
                r"D3D12: pipeline libraries reloaded (64) words and (33153) pixels\.",
                &["libraryWords", "libraryPixels"],
            );
            observe(
                r"D3D12: 64-bit atomics on typed resources (true|false), on heap resources (true|false)\.",
                &["typedAtomics64", "heapAtomics64"],
            );
            observe(
                r"D3D12: 64-bit image atomic emulation (true|false)\.",
                &["emulatedAtomics64"],
            );
            observe(
                r"D3D12: combined image maxima (true|false)\.",
                &["combinedMaxima"],
            );
            observe(
                r"D3D12: shared image lock recovery (true|false)\.",
                &["lockRecovery"],
            );
            observe(r"D3D12: image lock ballot (true|false)\.", &["lockBallot"]);
            observe(
                r"D3D12: 64-bit image atomics matched (24) texels and (512) return values\.",
                &["atomicTexels", "atomicReturns"],
            );
            observe(
                r"D3D12: ray tracing helpers matched all (4781) words across (7) passes\.",
                &["rayWords", "rayPasses"],
            );
            observe(
                r"D3D12: explicit writable texture level (true|false)\.",
                &["explicitMip"],
            );
            observe(
                r"D3D12: writable texture sizes matched all (4) mip views\.",
                &["mipViews"],
            );
            observe(
                r"D3D12: RGB32 buffers matched (4992) words across (13) cases\.",
                &["rgbWords", "rgbCases"],
            );
            observe(
                r"D3D12: sample offsets matched (416) values in (13) programs\.",
                &["sampleValues", "samplePrograms"],
            );
            observe(
                r"D3D12: explicit gradients matched (256|384) values in (8|12) programs\.",
                &["gradientValues", "gradientPrograms"],
            );
            observe(
                r"D3D12: gather positions matched (512) values in (4) programs\.",
                &["gatherValues", "gatherPrograms"],
            );
            observe(
                r"D3D12: packed light copy matched ([0-9]{1,5}) of 24192 texels across 3 mips\.",
                &["lightCopyTexels"],
            );
            observe(
                r"D3D12: packed light cast matched ([0-9]{1,5}) of 24192 texels across 3 mips\.",
                &["lightCastTexels"],
            );
            observe(
                r"D3D12: packed light path (copy|forced|refused|cast)\.",
                &["lightPath"],
            );
            observe(
                r"D3D12: D32 depth, 1152 texels per pass\. Shader clear (true|false), upload (true|false), clone (true|false)\. Copy clear (true|false), upload (true|false), clone (true|false)\.",
                &[
                    "d32ShaderClear",
                    "d32ShaderUpload",
                    "d32ShaderClone",
                    "d32CopyClear",
                    "d32CopyUpload",
                    "d32CopyClone",
                ],
            );
            observe(
                r"D3D12: D24 depth, 1152 texels per pass\. Shader clear (true|false), upload (true|false), clone (true|false)\. Copy clear (true|false), upload (true|false), clone (true|false)\.",
                &[
                    "d24ShaderClear",
                    "d24ShaderUpload",
                    "d24ShaderClone",
                    "d24CopyClear",
                    "d24CopyUpload",
                    "d24CopyClone",
                ],
            );
            observe(
                r"D3D12: volume reads matched all (16384) texels across (4) writes \(split (true|false)\)\.",
                &["volumeTexels", "volumeWrites", "volumeSplit"],
            );
            observe(
                r"D3D12: translated mesh dispatch, fence and readback matched all (33153) pixels\.",
                &["meshPixels"],
            );
            observe(
                r"D3D12: compute mesh replay, fence and readback matched all (33153) pixels\.",
                &["meshReplayPixels"],
            );
            observe(
                r"D3D12: mesh triangle weights, fence and readback matched all (33153) pixels\.",
                &["meshWeightPixels"],
            );
            observe(
                r"D3D12: indexed triangle weights, fence and readback matched all (33024) pixels\.",
                &["indexedWeightPixels"],
            );
            observe(
                r"D3D12: geometry weight fallback (true|false)\.",
                &["geometryWeights"],
            );
            observe(
                r"D3D12: triangle weight fallback (true|false)\.",
                &["meshWeights"],
            );
            observe(
                r"D3D12: compute mesh fallback (true|false)\.",
                &["meshFallback"],
            );
            observe(
                r"D3D12: indirect mesh batches matched all (288) words\.",
                &["meshArgumentWords"],
            );
            observe(
                r"D3D12: indirect mesh replay, fence and readback matched all (33153) pixels\.",
                &["indirectMeshPixels"],
            );
            let frames = log
                .lines()
                .filter_map(|line| match line {
                    "D3D12: draw, fence and readback matched all 33153 pixels." => Some(33153),
                    "D3D12: draw, fence and readback matched all 83635 pixels." => Some(83635),
                    _ => None,
                })
                .take(5)
                .collect::<Vec<u32>>();
            if !frames.is_empty() && [33153, 83635, 83635, 33153].starts_with(&frames) {
                facts.insert("frames".into(), frames.len().into());
                facts.insert("framePixels".into(), frames.iter().sum::<u32>().into());
            }
            for (name, count, line) in [
                (
                    "scaledUiPixels",
                    2304,
                    "D3D12: downsampled UI matched 2304 pixels.",
                ),
                (
                    "fractionalUiPixels",
                    4608,
                    "D3D12: fractional UI matched 4608 pixels.",
                ),
                (
                    "centredUiPixels",
                    2560,
                    "D3D12: centred UI matched 2560 pixels.",
                ),
                ("hdrUiPixels", 2304, "D3D12: HDR10 UI matched 2304 pixels."),
            ] {
                if has(line) {
                    facts.insert(name.into(), count.into());
                }
            }
            for name in ["lightCopyTexels", "lightCastTexels"] {
                if facts
                    .get(name)
                    .and_then(Value::as_u64)
                    .is_some_and(|n| n > 24192)
                {
                    facts.remove(name);
                }
            }
            for (name, line) in [
                (
                    "queueRecovery",
                    "D3D12: simulated queue loss recovered on direct and compute queues, swap chain recreated.",
                ),
                (
                    "present",
                    "DXGI: Present accepted four frames across two buffer resizes.",
                ),
                (
                    "composition",
                    "D3D12: composition and overlay pipelines created.",
                ),
                (
                    "meshLinked",
                    "D3D12: translated and linked the synthetic mesh.",
                ),
            ] {
                if has(line) {
                    facts.insert(name.into(), true.into());
                }
            }
        }
        Action::Check
        | Action::Preflight
        | Action::Play
        | Action::Translate
        | Action::PrepareUsed
        | Action::PrepareAll => {}
    }
    Value::Object(facts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn library_labels_can_precede_a_device_creation_failure() {
        let libraries = "D3D12: loaded libraries d3d12 vkd3d, d3d12core absent, dxgi DXVK.";
        let profile = "D3D12: compatibility profile D3DMetal.";
        assert_eq!(
            extract(Action::Graphics, &format!("{libraries}\r\n{profile}")),
            json!({
                "profile":"D3DMetal", "d3d12Provider":"vkd3d", "d3d12CoreProvider":"absent", "dxgiProvider":"DXVK"
            })
        );
        for value in [
            "D3DMetal",
            "vkd3d",
            "DXVK",
            "DXMT",
            "Wine",
            "Apple",
            "Microsoft",
            "unknown",
            "absent",
        ] {
            assert_eq!(
                extract(Action::Graphics, &libraries.replace("vkd3d", value))["d3d12Provider"],
                value
            );
        }
        for bad in [
            libraries.replace("DXVK", "Private"),
            format!("{libraries}\n{libraries}"),
        ] {
            assert_eq!(extract(Action::Graphics, &bad), json!({}));
        }
    }

    #[test]
    fn packed_light_counts_are_bounded_and_independent() {
        let sample = "D3D12: packed light copy matched 24192 of 24192 texels across 3 mips.\n\
                      D3D12: packed light cast matched 1 of 24192 texels across 3 mips.\n\
                      D3D12: packed light path cast.";
        assert_eq!(
            extract(Action::Graphics, sample),
            json!({"lightCopyTexels":24192,"lightCastTexels":1,"lightPath":"cast"})
        );
        let bad = sample
            .replace("1 of", "24193 of")
            .replace("path cast.", "path private.");
        assert_eq!(
            extract(Action::Graphics, &bad),
            json!({"lightCopyTexels":24192})
        );
        assert_eq!(
            extract(Action::Graphics, &format!("{sample}\n{sample}")),
            json!({})
        );
    }

    #[test]
    fn missing_depth_copies_stay_visible_even_if_shader_clear_works() {
        let line = "D3D12: D24 depth, 1152 texels per pass. Shader clear true, upload false, clone false. Copy clear false, upload false, clone false.";
        let result = extract(Action::Graphics, line);
        assert_eq!(result["d24ShaderClear"], true);
        for field in [
            "d24ShaderClear",
            "d24ShaderUpload",
            "d24ShaderClone",
            "d24CopyClear",
            "d24CopyUpload",
            "d24CopyClone",
        ]
        .into_iter()
        .skip(1)
        {
            assert_eq!(result[field], false);
        }
        assert!(result.get("d32CopyUpload").is_none());
        for invalid in [
            format!("{line}\n{line}"),
            line.replace("1152", "128"),
            line.replace("clone true", "private")
                .replace("clone false", "private"),
        ] {
            assert!(
                extract(Action::Graphics, &invalid)
                    .get("d24ShaderClear")
                    .is_none()
            );
        }
    }

    #[test]
    fn incomplete_graphics_report_preserves_work_and_negative_capabilities() {
        let mut log = "D3D12: feature level 11.0 device created (Wine: true).\r\n\
            D3D12: compatibility profile D3DMetal.\r\n\
            D3D12: view heap protection true.\r\n\
            D3D12: shader model 5.1, enhanced barriers false, binding tier 3 true, typed UAV loads true.\r\n\
            D3D12: wave operations true (8 to 32 lanes), 64-bit integers true, mesh shaders false.\r\n\
            D3D12: DXR tier 1.1 false, barycentrics false, stencil reference output true, GPU upload heaps false.\r\n\
            D3D12: 64-bit atomics on typed resources false, on heap resources true.\r\n\
            D3D12: combined image maxima false.\r\n\
            D3D12: shared image lock recovery true.\r\n\
            D3D12: image lock ballot true.\r\n\
            D3D12: 64-bit image atomic emulation true.\r\n\
            D3D12: explicit writable texture level false.\r\n\
            D3D12: ray walk mode software.\r\n\
            D3D12: Wine shader helpers true.\r\n\
            D3D12: composition and overlay pipelines created.\r\n\
            D3D12: indirect clamp matched all 1280 words (serial, 4 parts).\r\n\
            D3D12: translated and linked the synthetic mesh.\r\n\
            Error: private driver message\r\n".to_string();
        for pixels in [33153, 83635, 83635, 33153] {
            log.push_str(&format!(
                "D3D12: draw, fence and readback matched all {pixels} pixels.\r\n"
            ));
        }
        let result = extract(Action::Graphics, &log);
        assert_eq!(result["shaderModel"], "5.1");
        assert_eq!(result["profile"], "D3DMetal");
        assert_eq!(result["viewFills"], true);
        assert_eq!(result["mesh"], false);
        assert_eq!(result["meshLinked"], true);
        assert_eq!(result["enhancedBarriers"], false);
        assert_eq!(result["gpuUpload"], false);
        assert_eq!(result["maxWave"], 32);
        assert_eq!(result["indirectMode"], "serial");
        assert_eq!(result["framePixels"], 233576);
        assert!(result.get("present").is_none());
        assert!(result.get("meshPixels").is_none());
        assert!(result.get("meshReplayPixels").is_none());
        assert!(result.get("mipViews").is_none());
        assert!(result.get("volumeTexels").is_none());
        assert_eq!(result["explicitMip"], false);
        assert_eq!(result["emulatedAtomics64"], true);
        assert_eq!(result["combinedMaxima"], false);
        assert_eq!(result["lockRecovery"], true);
        assert_eq!(result["lockBallot"], true);
        assert_eq!(result["typedAtomics64"], false);
        assert_eq!(result["rayMode"], "software");
        assert_eq!(result["heapAtomics64"], true);
        assert!(result.get("atomicTexels").is_none());
        log.push_str("D3D12: compute mesh replay, fence and readback matched all 33153 pixels.\n");
        log.push_str("D3D12: compute mesh fallback true.\n");
        log.push_str("D3D12: indirect mesh batches matched all 288 words.\n");
        log.push_str("D3D12: indirect mesh replay, fence and readback matched all 33153 pixels.\n");
        log.push_str("D3D12: triangle weight fallback true.\n");
        log.push_str(
            "D3D12: mesh triangle weights, fence and readback matched all 33153 pixels.\n",
        );
        log.push_str("D3D12: geometry weight fallback true.\n");
        log.push_str(
            "D3D12: indexed triangle weights, fence and readback matched all 33024 pixels.\n",
        );
        let replay = extract(Action::Graphics, &log);
        assert_eq!(replay["geometryWeights"], true);
        assert_eq!(replay["indexedWeightPixels"], 33024);
        assert_eq!(replay["meshWeights"], true);
        assert_eq!(replay["meshWeightPixels"], 33153);
        assert_eq!(replay["meshFallback"], true);
        assert_eq!(replay["meshArgumentWords"], 288);
        assert_eq!(replay["indirectMeshPixels"], 33153);
        assert_eq!(replay["meshReplayPixels"], 33153);
        assert!(replay.get("meshPixels").is_none());
        log.push_str("DXGI: Present accepted four frames across two buffer resizes.\nD3D12: translated mesh dispatch, fence and readback matched all 33153 pixels.\n");
        log.push_str("D3D12: writable texture sizes matched all 4 mip views.\n");
        log.push_str(
            "D3D12: simulated queue loss recovered on direct and compute queues, swap chain recreated.\n\
            D3D12: verified 259200 indirect groups in 4 parts and restored group zero.\n\
            D3D12: pipeline libraries reloaded 64 words and 33153 pixels.\n\
            D3D12: geometry tiles tier 2 verified 262144 words.\n\
            D3D12: explicit gradients matched 384 values in 12 programs.\n\
            D3D12: gather positions matched 512 values in 4 programs.\n\
            D3D12: sample offsets matched 416 values in 13 programs.\n\
            D3D12: RGB32 buffers matched 4992 words across 13 cases.\n\
            D3D12: volume reads matched all 16384 texels across 4 writes (split true).\n",
        );
        log.push_str("D3D12: 64-bit image atomics matched 24 texels and 512 return values.\n");
        let completed = extract(Action::Graphics, &log);
        assert_eq!(completed["atomicTexels"], 24);
        assert_eq!(completed["atomicReturns"], 512);
        assert!(completed.get("rayWords").is_none());
        log.push_str("D3D12: ray tracing helpers matched all 4781 words across 7 passes.\n");
        let ray = extract(Action::Graphics, &log);
        assert_eq!(ray["rayWords"], 4781);
        assert_eq!(ray["rayPasses"], 7);
        assert!(ray.get("softwareRays").is_none());
        log.push_str("D3D12: software ray traversal matched all 64 rays and 768 results.\n");
        let walked = extract(Action::Graphics, &log);
        assert_eq!(walked["softwareRays"], 64);
        assert_eq!(walked["rayResults"], 768);
        assert_eq!(completed["mipViews"], 4);
        assert_eq!(completed["queueRecovery"], true);
        assert_eq!(completed["gradientValues"], 384);
        assert_eq!(completed["gradientPrograms"], 12);
        assert_eq!(completed["gatherValues"], 512);
        assert_eq!(completed["gatherPrograms"], 4);
        assert_eq!(completed["sampleValues"], 416);
        assert_eq!(completed["samplePrograms"], 13);
        assert_eq!(completed["libraryWords"], 64);
        assert_eq!(completed["libraryPixels"], 33153);
        assert_eq!(completed["tileTier"], 2);
        assert_eq!(completed["tileWords"], 262144);
        assert_eq!(completed["indirectGroups"], 259200);
        assert_eq!(completed["groupParts"], 4);
        assert_eq!(completed["rgbWords"], 4992);
        assert_eq!(completed["rgbCases"], 13);
        assert_eq!(completed["volumeTexels"], 16384);
        assert_eq!(completed["volumeWrites"], 4);
        assert_eq!(completed["volumeSplit"], true);
        assert_eq!(completed["meshPixels"], 33153);
        assert_eq!(completed["present"], true);
        assert!(!completed.to_string().contains("private"));
    }

    #[test]
    fn counts_and_return_messages_never_include_pad_labels() {
        let lines = "Apple controllers: 32 synthetic motor replies sent.\nApple controllers: haptic pattern validated, 2 capable profiles.\n";
        assert_eq!(
            extract(Action::Gamepads, lines),
            json!({"hapticPads":2,"motorReplies":32})
        );
        assert_eq!(extract(Action::Devices, lines), json!({}));
        let bad = lines
            .replace("32", "33")
            .replace("2 capable", "my pad capable");
        assert_eq!(extract(Action::Gamepads, &bad), json!({}));
    }

    #[test]
    fn synthetic_input_and_physical_controllers_are_independent() {
        let wheel = "Input: 240 wheel splits matched (Rosetta scrolling true).";
        assert_eq!(
            extract(Action::Devices, wheel),
            json!({"wheelCases":240,"rosettaScroll":true})
        );
        for bad in [
            wheel.replace("240", "239"),
            format!("{wheel} private"),
            format!("{wheel}\n{wheel}"),
        ] {
            assert_eq!(extract(Action::Devices, &bad), json!({}));
        }
        let line = "Input: 30 shortcut cases matched (Rosetta keys true).\nInput: 16384 button combinations, focus, reconnect and motor reset matched (Rosetta focus false).";
        let log = format!("{line}\r\nXInput: 0 connected slots.\r\n");
        assert_eq!(
            extract(Action::Devices, &log),
            json!({"shortcutCases":30,"rosettaKeys":true,"inputMasks":16384,"rosettaFocus":false,"xinput":true,"controllers":0})
        );
        let (shortcut, buttons) = line.split_once('\n').unwrap();
        for bad in [
            format!("{line}\n{line}"),
            buttons.replace("16384", "100"),
            format!("{buttons} path"),
            shortcut.replace("30", "29"),
            shortcut.replace("true", "other"),
            format!("{shortcut} path"),
        ] {
            assert_eq!(extract(Action::Devices, &bad), json!({}));
        }
        assert_eq!(
            extract(Action::Devices, &line.replace("16384", "100")),
            json!({"shortcutCases":30,"rosettaKeys":true})
        );
    }

    #[test]
    fn distinguish_unavailable_devices_from_zero_and_report_silent_playback() {
        let log = "Raw Input: mice 1, keyboards 2, other HID devices 3.\n\
            XInput: 0 connected slots.\n\
            WASAPI: default output, 2 channels at 48000 Hz, 32 bits, 10.00 ms default period.\n\
            WASAPI: silent shared output at 48000 Hz, 480 frames per buffer.\n\
            WASAPI: playback clock and silent buffer refills advanced before and after restart.\n";
        assert_eq!(
            extract(Action::Devices, log),
            json!({"rawInput":true, "mice":1, "keyboards":2, "otherHid":3,
            "xinput":true, "controllers":0, "audioOutput":true, "channels":2, "sampleHz":48000, "sampleBits":32})
        );
        assert_eq!(
            extract(Action::Audio, log),
            json!({"sampleHz":48000, "bufferFrames":480, "restart":true})
        );
        let none = "WASAPI: default output unavailable (private error).\nRaw Input: enumeration unavailable.\nXInput: capability query unavailable.";
        assert_eq!(
            extract(Action::Devices, none),
            json!({"xinput":false,"rawInput":false,"audioOutput":false})
        );
    }

    #[test]
    fn spatial_failures_only_publish_known_stages_and_bounded_counts() {
        let log = "Spatial audio: 8 full-buffer events deferred.\nSpatial audio: stopped at begin after 25 complete updates.";
        assert_eq!(
            extract(Action::Spatial, log),
            json!({"fullBufferEvents":8, "stopStage":"begin", "completedBeforeStop":25})
        );
        assert_eq!(extract(Action::Audio, log), json!({}));
        for total in [0, 9, 12, 89, 90, 96] {
            let delayed = format!(
                "Spatial audio: {total} full-buffer events deferred.\nSpatial audio: {total} consecutive deferrals at most.\nSpatial audio: stopped at room after 4 complete updates."
            );
            assert_eq!(
                extract(Action::Spatial, &delayed),
                json!({"fullBufferEvents":total, "longestDeferralRun":total,"stopStage":"room","completedBeforeStop":4})
            );
        }
        for bad in [log.replace("begin", "private"), log.replace("25", "49")] {
            assert_eq!(
                extract(Action::Spatial, &bad.replace("8 full", "97 full")),
                json!({})
            );
        }
    }

    #[test]
    fn only_fixed_runtime_hints_survive_capture() {
        let line =
            "Guest runtime: Wine 11.0.1 on Darwin, translation hint CrossArch, Rosetta path false.";
        assert_eq!(
            extract(Action::Runtime, line),
            json!({
                "wineVersion": "11.0.1", "wineHost": "Darwin", "translationHint": "CrossArch", "rosettaPath": false
            })
        );
        let missing = "Guest runtime: Wine unknown on unknown, translation hint VirtualApple, Rosetta path true.";
        assert_eq!(extract(Action::Runtime, missing)["rosettaPath"], true);
        for bad in [
            line.replace("11.0.1", "11.0-private"),
            line.replace("Darwin", "Private"),
            line.replace("CrossArch", "Private"),
            format!("{line}\r\n{missing}"),
        ] {
            assert_eq!(extract(Action::Runtime, &bad), json!({}));
        }
        assert_eq!(extract(Action::Graphics, line), json!({}));
    }

    #[test]
    fn capture_memory_and_runtime_checks_only_in_the_expected_stage() {
        let log = "Rosetta: isolated vector check passed without OSXSAVE.\n\
            CPU: x86-64-v3 arithmetic matched.\n\
            Threads: independent thread-local values matched. Clock advanced across threads (reported frequency 10000000 Hz).\n\
            Exceptions: a Windows handler received and resumed a test exception.\n\
            Memory: dirty pages and reset matched (4096 bytes per write-watch page).\n\
            Memory: 64 KiB aliases shared writes and separated after remapping.\n\
            Memory: partial commit preserved the adjacent page's protection.\n\
            Memory: translated vector stores matched all 34 write-watch cases.\n\
            Memory: 8 simulated Mac pressure levels matched.\n\
            Memory: split vector stores matched all 99 write-watch cases.\n\
            Memory: translated cache-line clears matched all 12 write-watch cases.\n\
            Memory: translated write-back loops matched all 20 cases.";
        assert_eq!(
            extract(Action::Runtime, log),
            json!({"cpuV3":true,"clockHz":10000000,"exception":true,"vectorCheck":true})
        );
        assert_eq!(
            extract(Action::Memory, log),
            json!({"aliases":true,"partialCommit":true,"stores":34,"wideStores":99,"pressureChecks":8,"clears":12,"writeBacks":20,"pageBytes":4096})
        );
        assert_eq!(extract(Action::Loader, log), json!({}));
        assert_eq!(
            extract(
                Action::Loader,
                "Loader: mapped image, import, entry and static TLS matched on 4 workers."
            ),
            json!({"workers":4})
        );
        assert_eq!(extract(Action::Check, log), json!({}));
        assert_eq!(extract(Action::Play, log), json!({}));
    }

    #[test]
    fn no_untrusted_strings_malformed_or_duplicate_measurements() {
        let log = "XInput: 1 connected slots.\nXInput: 3 connected slots.\n\
            D3D12: compatibility profile private.\n\
            D3D12: indirect clamp matched all 1280 words (private, 4 parts).\n\
            D3D12: draw, fence and readback matched all 83635 pixels.\n\
            WASAPI: default output, 2 channels at 48000 Hz, 32 bits, private.\n\
            Raw Input: mice 99999, keyboards 0, other HID devices 0.\n\
            Guest facts: {\"controllers\":3}\n";
        for action in [Action::Graphics, Action::Devices] {
            assert_eq!(extract(action, log), json!({}));
        }
    }
}

#[test]
fn graphics_memory_distinguishes_zero_usage_missing_and_late_releases() {
    let log = "DXGI: local memory query true.\r\n\
        DXGI: local budget 0 MiB.\r\n\
        DXGI: local usage increased with three buffers false.\r\n\
        D3D12: tracked three graphics heaps true, released false.\r\n\
        D3D12: 4 shared budget cases matched.\r\n";
    let result = extract(Action::Graphics, log);
    assert_eq!(result["memoryQuery"], true);
    assert_eq!(result["localBudgetMiB"], 0);
    assert_eq!(result["localUsageIncreased"], false);
    assert_eq!(result["trackedHeaps"], true);
    assert_eq!(result["releasedHeaps"], false);
    assert_eq!(result["budgetCases"], 4);
    let result = extract(
        Action::Graphics,
        "DXGI: local memory query false.\nDXGI: local budget 99999999 MiB.\n",
    );
    assert_eq!(result["memoryQuery"], false);
    assert!(result.get("localBudgetMiB").is_none());
}
