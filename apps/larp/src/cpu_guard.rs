//! Fail-fast CPUID/XGETBV ISA compatibility guard for x86-64-v3 builds.
//!
//! Why raw `CPUID` instead of `std::arch::is_x86_feature_detected!`: when the binary is
//! compiled with `-C target-cpu=x86-64-v3` (or a newer microarchitecture), the std macro
//! constant-folds compile-time enabled features to `true` without querying hardware. A
//! pre-Haswell CPU then faults with `0xC000001D` (`STATUS_ILLEGAL_INSTRUCTION`) somewhere
//! after startup. A raw CPUID + XGETBV check at entry catches incompatible CPUs immediately
//! and directs the user to the x86-64-v3 build.
//!
//! Ported from larp-more-better v0.4.1 (GPL-3.0-or-later, `apps/larp/src/cpu_guard.rs`),
//! trimmed to x86-64-v3 (no Znver5/AVX-512 fields; this tree ships only x86-64-v3 and
//! Raptor Lake builds).

#[cfg(target_arch = "x86_64")]
#[path = "cpu_guard/vectors.rs"]
pub(crate) mod vectors;

/// Snapshot of host CPU ISA features queried directly via `CPUID` + `XGETBV`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostCpuFeatures {
    pub avx2: bool,
    pub fma: bool,
    pub bmi1: bool,
    pub bmi2: bool,
    pub f16c: bool,
    pub lzcnt: bool,
    pub movbe: bool,
    pub popcnt: bool,
}

/// Minimum ISA level required by the compiled binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequiredIsa {
    /// Baseline x86-64 (SSE2).
    Generic,
    /// `x86-64-v3` (AVX2, FMA, BMI1/2, F16C, LZCNT, MOVBE, POPCNT).
    X86_64V3,
}

impl RequiredIsa {
    /// ISA required by the currently compiled binary: x86-64-v3 when AVX2 is enabled at
    /// compile time (portable x86-64-v3 and Raptor Lake builds), else baseline.
    #[must_use]
    pub const fn compiled() -> Self {
        if cfg!(target_feature = "avx2") { Self::X86_64V3 } else { Self::Generic }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Generic => "x86-64",
            Self::X86_64V3 => "x86-64-v3",
        }
    }
}

/// Decodes `HostCpuFeatures` from raw `CPUID` leaf registers and `XCR0` (`XGETBV(0)`).
/// Kept pure so every CPU generation (pre-AVX2, Haswell/Skylake, Zen) can be verified
/// deterministically in unit tests.
#[must_use]
pub fn decode_cpuid_features(
    max_leaf: u32,
    max_ext_leaf: u32,
    leaf1_ecx: u32,
    leaf7_0_ebx: u32,
    ext1_ecx: u32,
    xcr0: u64,
) -> HostCpuFeatures {
    let osxsave = (leaf1_ecx & (1 << 27)) != 0;
    let avx_bit = (leaf1_ecx & (1 << 28)) != 0;
    let os_avx = osxsave && avx_bit && (xcr0 & 0x6) == 0x6;
    let has_leaf7 = max_leaf >= 7;
    HostCpuFeatures {
        avx2: os_avx && has_leaf7 && (leaf7_0_ebx & (1 << 5)) != 0,
        fma: os_avx && (leaf1_ecx & (1 << 12)) != 0,
        bmi1: has_leaf7 && (leaf7_0_ebx & (1 << 3)) != 0,
        bmi2: has_leaf7 && (leaf7_0_ebx & (1 << 8)) != 0,
        f16c: os_avx && (leaf1_ecx & (1 << 29)) != 0,
        lzcnt: max_ext_leaf >= 0x8000_0001 && (ext1_ecx & (1 << 5)) != 0,
        movbe: (leaf1_ecx & (1 << 22)) != 0,
        popcnt: (leaf1_ecx & (1 << 23)) != 0,
    }
}

/// Ordinary raw CPUID and OS register state. Do not apply any Rosetta
/// exception here. The isolated vector probe also calls this function.
#[cfg(target_arch = "x86_64")]
#[inline(never)]
fn hardware_features() -> HostCpuFeatures {
    use core::arch::x86_64::{__cpuid, __cpuid_count, _xgetbv};

    // SAFETY: `CPUID` is architecturally required on all x86_64 CPUs; `_xgetbv(0)`
    // is only executed when `CPUID.1:ECX[27]` (OSXSAVE) is set.
    unsafe {
        let leaf0 = __cpuid(0);
        let max_leaf = leaf0.eax;
        let ext0 = __cpuid(0x8000_0000);
        let max_ext_leaf = ext0.eax;

        let leaf1 = if max_leaf >= 1 { __cpuid(1) } else { core::mem::zeroed() };
        let osxsave = (leaf1.ecx & (1 << 27)) != 0;
        let xcr0 = if osxsave { _xgetbv(0) } else { 0 };

        let leaf7_0 = if max_leaf >= 7 { __cpuid_count(7, 0) } else { core::mem::zeroed() };
        let ext1 = if max_ext_leaf >= 0x8000_0001 { __cpuid(0x8000_0001) } else { core::mem::zeroed() };

        decode_cpuid_features(max_leaf, max_ext_leaf, leaf1.ecx, leaf7_0.ebx, ext1.ecx, xcr0)
    }
}

/// Check once for the whole process. On Rosetta, AVX can be translated
/// even when the usual XSAVE state API is unavailable. Never issue
/// XGETBV in that case. Verify the advertised arithmetic out of process.
#[cfg(target_arch = "x86_64")]
pub fn detect_host_features() -> HostCpuFeatures {
    static CPU: std::sync::OnceLock<HostCpuFeatures> = std::sync::OnceLock::new();
    *CPU.get_or_init(|| vectors::verified(hardware_features()))
}

/// Returns the list of ISA features required by `required` that `host` does not support.
#[must_use]
pub fn missing_features(required: RequiredIsa, host: HostCpuFeatures) -> Vec<&'static str> {
    let mut missing = Vec::new();
    if required == RequiredIsa::X86_64V3 {
        if !host.avx2 { missing.push("avx2"); }
        if !host.fma { missing.push("fma"); }
        if !host.bmi1 { missing.push("bmi1"); }
        if !host.bmi2 { missing.push("bmi2"); }
        if !host.f16c { missing.push("f16c"); }
        if !host.lzcnt { missing.push("lzcnt"); }
        if !host.movbe { missing.push("movbe"); }
        if !host.popcnt { missing.push("popcnt"); }
    }
    missing
}

/// Formats an actionable error message when the host CPU lacks required ISA extensions.
#[must_use]
pub fn format_incompatible_message(required: RequiredIsa, missing: &[&str]) -> String {
    let list = missing.join(", ");
    match required {
        RequiredIsa::X86_64V3 => format!(
            "Incompatible CPU for this {} build: missing required instruction set feature(s): {list}.\n\
             This build requires a CPU with AVX2/FMA/BMI2 (AMD Ryzen or Intel Haswell/4th-gen and newer).",
            required.label()
        ),
        RequiredIsa::Generic => format!("Incompatible CPU: missing required instruction set feature(s): {list}."),
    }
}

/// Checks host CPUID against the compiled binary's ISA requirements and
/// exits with an actionable message if the CPU or OS lacks them.
#[inline(never)]
pub fn check_host_cpu_or_exit() {
    let required = RequiredIsa::compiled();
    if required == RequiredIsa::Generic {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        let host = detect_host_features();
        let missing = missing_features(required, host);
        if !missing.is_empty() {
            let msg = format_incompatible_message(required, &missing);
            #[cfg(windows)]
            eprintln!("{}", larp_core::virtual_cpu::process());
            eprintln!("larp: {msg}");
            #[cfg(windows)]
            show_windows_error_box(&msg);
            std::process::exit(0x4E4F_4350_u32 as i32); // distinct non-zero exit (not 0xC000001D)
        }
    }
}

#[cfg(windows)]
fn show_windows_error_box(msg: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

    // Only pop a dialog if stdin/stdout isn't explicitly headless/automated.
    if std::env::var_os("LARP_NO_MESSAGEBOX").is_some() {
        return;
    }
    let title: Vec<u16> = "larp: Incompatible CPU Build\0".encode_utf16().collect();
    let body: Vec<u16> = msg.encode_utf16().chain(core::iter::once(0)).collect();
    // SAFETY: NUL-terminated UTF-16 buffers, null owner window.
    unsafe {
        MessageBoxW(core::ptr::null_mut(), body.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v3_base() -> HostCpuFeatures {
        HostCpuFeatures {
            avx2: true,
            fma: true,
            bmi1: true,
            bmi2: true,
            f16c: true,
            lzcnt: true,
            movbe: true,
            popcnt: true,
        }
    }

    #[test]
    fn pre_haswell_fails_x86_64_v3() {
        let old = HostCpuFeatures::default();
        let missing = missing_features(RequiredIsa::X86_64V3, old);
        assert!(missing.contains(&"avx2"));
        assert!(missing.contains(&"fma"));
        assert!(missing.contains(&"bmi2"));
        assert!(missing_features(RequiredIsa::Generic, old).is_empty());
    }

    #[test]
    fn v3_capable_host_passes() {
        let host = v3_base();
        assert!(missing_features(RequiredIsa::X86_64V3, host).is_empty());
        assert!(missing_features(RequiredIsa::Generic, host).is_empty());
    }

    #[test]
    fn decoder_requires_osxsave_and_xcr0() {
        let leaf1_ecx = (1 << 12) | (1 << 22) | (1 << 23) | (1 << 27) | (1 << 28) | (1 << 29);
        let leaf7_0_ebx = (1 << 3) | (1 << 5) | (1 << 8);
        let ext1_ecx = 1 << 5;
        // A real v3 CPU: all bits set and the OS has XMM/YMM state enabled (XCR0 0x6).
        assert_eq!(
            decode_cpuid_features(0x10, 0x8000_0008, leaf1_ecx, leaf7_0_ebx, ext1_ecx, 0x6),
            v3_base()
        );
        // OSXSAVE/AVX bits set but the OS enables no AVX state (0x0, or only SSE 0x2): no AVX2/FMA/F16C.
        for xcr0 in [0x0, 0x2] {
            let h = decode_cpuid_features(0x10, 0x8000_0008, leaf1_ecx, leaf7_0_ebx, ext1_ecx, xcr0);
            assert!(!h.avx2 && !h.fma && !h.f16c, "xcr0 {xcr0:#x}");
            assert!(h.bmi1 && h.bmi2 && h.lzcnt && h.movbe && h.popcnt);
        }
        // No OSXSAVE at all: XGETBV is not run (xcr0 0) and the AVX-dependent features are off.
        let no_osxsave = leaf1_ecx & !(1 << 27);
        let h = decode_cpuid_features(0x10, 0x8000_0008, no_osxsave, leaf7_0_ebx, ext1_ecx, 0x6);
        assert!(!h.avx2 && !h.fma && !h.f16c);
        // Too old for leaf 7: no AVX2/BMI at all.
        let h = decode_cpuid_features(6, 0x8000_0008, leaf1_ecx, leaf7_0_ebx, ext1_ecx, 0x6);
        assert!(!h.avx2 && !h.bmi1 && !h.bmi2);
        assert!(h.fma && h.f16c);
        // No extended leaf 1: no LZCNT.
        let h = decode_cpuid_features(0x10, 0x8000_0000, leaf1_ecx, leaf7_0_ebx, ext1_ecx, 0x6);
        assert!(!h.lzcnt && h.avx2);
    }

    #[test]
    fn incompatible_message_names_missing_features() {
        let missing = missing_features(RequiredIsa::X86_64V3, HostCpuFeatures::default());
        assert!(missing.contains(&"avx2") && missing.contains(&"fma") && missing.contains(&"bmi2"));
        let msg = format_incompatible_message(RequiredIsa::X86_64V3, &missing);
        for feature in &missing {
            assert!(msg.contains(feature), "{feature}");
        }
        assert!(msg.contains("AVX2/FMA/BMI2"));
        assert!(msg.contains("x86-64-v3"));
    }
}
