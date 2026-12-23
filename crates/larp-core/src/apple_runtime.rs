//! Clean-room Apple Silicon runtime policy helpers (macOS 26/27 guards,
//! 8–48+ GB unified-memory tier presets, ARM64EC / CrossArch runtime detection,
//! Wine Bluetooth haptics floor, and D3DMetal queue fault guidance).
//!
//! Pure logic only — compiles and unit-tests cleanly on Windows, macOS, and Linux.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MacMemoryTier {
    /// 8 GB unified memory (e.g., base M1/M2 Air): strict streaming & 2 workers.
    Tight8Gb,
    /// 16 GB unified memory (e.g., M2/M3/M4 Pro 16 GB): balanced 1080p/720p present.
    Balanced16Gb,
    /// 24–32 GB unified memory: higher cache & 4–6 pipeline workers.
    High24To32Gb,
    /// 36–48+ GB unified memory (Max/Ultra): full Series X streaming headroom.
    Ultra48PlusGb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacTierPreset {
    pub tier: MacMemoryTier,
    pub card_mib: u64,
    pub stream_mib: u64,
    pub pipeline_workers: u32,
    pub present_max_height: u32,
    /// Minimum BT haptics buffer in ms to avoid CoreAudio/Wine HID stalls.
    pub bt_haptics_min_ms: u32,
}

impl MacMemoryTier {
    /// Parses `LARP_MAC_MEMORY_TIER` (`8`, `16`, `24`, `32`, `48`, or `auto`).
    pub fn parse_override(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "8" | "8gb" | "tight" => Some(Self::Tight8Gb),
            "16" | "16gb" | "balanced" => Some(Self::Balanced16Gb),
            "24" | "24gb" | "32" | "32gb" | "high" => Some(Self::High24To32Gb),
            "36" | "48" | "48gb" | "64" | "64gb" | "ultra" => Some(Self::Ultra48PlusGb),
            _ => None,
        }
    }

    /// Selects a unified-memory tier from total physical memory in MiB.
    pub fn from_memory_mib(memory_mib: u64) -> Self {
        let gib = memory_mib / 1024;
        if gib <= 10 {
            Self::Tight8Gb
        } else if gib <= 18 {
            Self::Balanced16Gb
        } else if gib <= 34 {
            Self::High24To32Gb
        } else {
            Self::Ultra48PlusGb
        }
    }

    /// Returns safe, conservative defaults for Apple Silicon unified memory.
    pub fn preset(self) -> MacTierPreset {
        match self {
            Self::Tight8Gb => MacTierPreset {
                tier: self,
                card_mib: 3072,
                stream_mib: 1536,
                pipeline_workers: 2,
                present_max_height: 720,
                bt_haptics_min_ms: 128,
            },
            Self::Balanced16Gb => MacTierPreset {
                tier: self,
                card_mib: 6400,
                stream_mib: 3072,
                pipeline_workers: 4,
                present_max_height: 1080,
                bt_haptics_min_ms: 96,
            },
            Self::High24To32Gb => MacTierPreset {
                tier: self,
                card_mib: 10240,
                stream_mib: 4096,
                pipeline_workers: 6,
                present_max_height: 1440,
                bt_haptics_min_ms: 96,
            },
            Self::Ultra48PlusGb => MacTierPreset {
                tier: self,
                card_mib: 14336,
                stream_mib: 4096,
                pipeline_workers: 8,
                present_max_height: 2160,
                bt_haptics_min_ms: 64,
            },
        }
    }
}

/// Execution architecture path detected inside Wine on Apple Silicon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppleExecMode {
    /// Standard x86-64 guest under Rosetta 2 + Wine.
    RosettaX64,
    /// Native ARM64 host + ARM64EC/CrossArch guest thunking (eliminates Rosetta
    /// overhead on D3D12/Metal calls when supported by CrossOver/Wine).
    Arm64EcCrossArch,
}

/// Detects whether ARM64EC / CrossArch execution is active or requested via env.
pub fn detect_exec_mode(
    crossarch_env: Option<&str>,
    wine_arm64ec_env: Option<&str>,
    host_is_arm64: bool,
) -> AppleExecMode {
    let truthy = |v: Option<&str>| {
        matches!(
            v.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
            Some("1" | "on" | "true" | "yes" | "arm64ec")
        )
    };
    if truthy(crossarch_env) || (host_is_arm64 && truthy(wine_arm64ec_env)) {
        AppleExecMode::Arm64EcCrossArch
    } else {
        AppleExecMode::RosettaX64
    }
}

/// Whether the macOS major version requires macOS 26/27 Tahoe+ compatibility
/// guards (non-`.app` D3DMetal overlay to preserve notarization and compute
/// mesh replay default on D3DMetal 4.0b4 AGX).
pub fn needs_macos_26_plus_guards(os_version: &str) -> bool {
    let major = os_version
        .trim()
        .split('.')
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    major >= 26
}

/// Diagnostic hint for D3DMetal queue faults (`DXGI_ERROR_DEVICE_REMOVED` /
/// `MTLCompilerService` XPC interruptions) logged in `play.log`.
pub fn d3dmetal_fault_hint(hresult: u32) -> Option<&'static str> {
    match hresult {
        0x887A_0005 | 0x887A_0006 | 0x887A_0007 => Some(
            "D3DMetal queue revoked or reset: keep LARP_METAL_MESH_NATIVE unset (compute replay default), enable LARP_METAL_QUEUE_RECOVERY=1, and verify LARP_MAC_MEMORY_TIER matches your unified memory.",
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unified_memory_tiers_scale_from_8_to_48_gb() {
        assert_eq!(MacMemoryTier::from_memory_mib(8 * 1024), MacMemoryTier::Tight8Gb);
        assert_eq!(MacMemoryTier::from_memory_mib(16 * 1024), MacMemoryTier::Balanced16Gb);
        assert_eq!(MacMemoryTier::from_memory_mib(24 * 1024), MacMemoryTier::High24To32Gb);
        assert_eq!(MacMemoryTier::from_memory_mib(32 * 1024), MacMemoryTier::High24To32Gb);
        assert_eq!(MacMemoryTier::from_memory_mib(48 * 1024), MacMemoryTier::Ultra48PlusGb);

        assert_eq!(MacMemoryTier::parse_override("16gb"), Some(MacMemoryTier::Balanced16Gb));
        assert_eq!(MacMemoryTier::parse_override("48"), Some(MacMemoryTier::Ultra48PlusGb));
        assert_eq!(MacMemoryTier::parse_override("auto"), None);

        let p16 = MacMemoryTier::Balanced16Gb.preset();
        assert_eq!(p16.pipeline_workers, 4);
        assert!(p16.bt_haptics_min_ms >= 96);
    }

    #[test]
    fn detects_arm64ec_crossarch_and_macos_26_guards() {
        assert_eq!(detect_exec_mode(None, None, true), AppleExecMode::RosettaX64);
        assert_eq!(detect_exec_mode(Some("1"), None, false), AppleExecMode::Arm64EcCrossArch);
        assert_eq!(detect_exec_mode(None, Some("1"), true), AppleExecMode::Arm64EcCrossArch);

        assert!(!needs_macos_26_plus_guards("15.8.3"));
        assert!(needs_macos_26_plus_guards("26.7.3"));
        assert!(needs_macos_26_plus_guards("27.4"));
        assert!(d3dmetal_fault_hint(0x887A_0005).is_some());
        assert!(d3dmetal_fault_hint(0).is_none());
    }
}
