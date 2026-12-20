//! Some Rosetta versions advertise AVX2, FMA and F16C but do not expose
//! the x86 OSXSAVE API. Verify the exact instructions in a separate x64
//! process. An unsupported instruction must never count as success.

use super::{HostCpuFeatures, RequiredIsa, hardware_features, missing_features};
use std::arch::x86_64::{__cpuid, __cpuid_count};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const ARGUMENT: &str = "--vector-probe";
const MATCHED: &str =
    "Vector check: AVX2, fused rounding and half conversions matched in eight threads.";

pub fn requested() -> bool {
    let mut args = std::env::args_os().skip(1);
    args.next().is_some_and(|arg| arg == ARGUMENT) && args.next().is_none()
}

fn translated() -> bool {
    #[cfg(target_os = "macos")]
    return crate::translated();
    #[cfg(windows)]
    return larp_loader::rosetta_wine();
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}

#[derive(Clone, Copy)]
struct Advertised {
    avx: bool,
    avx2: bool,
    fma: bool,
    f16c: bool,
    osxsave: bool,
}

impl Advertised {
    fn read() -> Self {
        let leaf = __cpuid(1).ecx;
        Self {
            avx: leaf & (1 << 28) != 0,
            avx2: __cpuid(0).eax >= 7 && __cpuid_count(7, 0).ebx & (1 << 5) != 0,
            fma: leaf & (1 << 12) != 0,
            f16c: leaf & (1 << 29) != 0,
            osxsave: leaf & (1 << 27) != 0,
        }
    }

    fn complete(self) -> bool {
        self.avx && self.avx2 && self.fma && self.f16c
    }

    /// Only the missing OSXSAVE case is eligible. A real XCR0 with
    /// disabled state, or even one missing instruction, is a hard failure.
    fn eligible(self, host: HostCpuFeatures) -> Option<HostCpuFeatures> {
        if self.osxsave || !self.complete() {
            return None;
        }
        let candidate = HostCpuFeatures {
            avx2: self.avx2,
            fma: self.fma,
            f16c: self.f16c,
            ..host
        };
        missing_features(RequiredIsa::X86_64V3, candidate)
            .is_empty()
            .then_some(candidate)
    }
}

pub(super) fn verified(host: HostCpuFeatures) -> HostCpuFeatures {
    if host.avx2 {
        return host;
    }
    let Some(candidate) = Advertised::read().eligible(host) else {
        return host;
    };
    if std::env::var_os("LARP_ROSETTA_AVX").is_some_and(|v| v == "0") || !translated() {
        return host;
    }
    if !isolated().unwrap_or(false) {
        eprintln!("Rosetta: isolated vector check did not pass.");
        return host;
    }
    println!("Rosetta: isolated vector check passed without OSXSAVE.");
    candidate
}

fn confirmed(code: Option<i32>, stdout: &[u8]) -> bool {
    code == Some(0)
        && std::str::from_utf8(stdout).is_ok_and(|s| s.lines().any(|line| line == MATCHED))
}

/// Execute this binary only, without going through a shell or searching
/// PATH. Bound the wait and stop only the probe process on timeout.
fn isolated() -> std::io::Result<bool> {
    let mut probe = Command::new(std::env::current_exe()?)
        .arg(ARGUMENT)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    loop {
        match probe.try_wait() {
            Ok(None) if start.elapsed() < Duration::from_secs(15) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(Some(status)) => {
                let result = probe.wait_with_output()?;
                return Ok(confirmed(status.code(), &result.stdout));
            }
            Ok(None) | Err(_) => {
                let _ = probe.kill();
                let _ = probe.wait();
                return Ok(false);
            }
        }
    }
}

pub fn run() -> i32 {
    let features = Advertised::read();
    let Advertised {
        avx,
        avx2,
        fma,
        f16c,
        osxsave,
    } = features;
    println!("CPUID: AVX {avx}, AVX2 {avx2}, FMA {fma}, F16C {f16c}, OSXSAVE {osxsave}.");
    let host = hardware_features();
    if !features.complete() || (!host.avx2 && (features.eligible(host).is_none() || !translated()))
    {
        return 2;
    }
    let results = std::thread::scope(|s| {
        let workers = (1..=8)
            .map(|seed| s.spawn(move || arithmetic(seed)))
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .map(|job| job.join().unwrap())
            .collect::<Vec<_>>()
    });
    for result in results {
        if let Err(message) = result {
            eprintln!("Vector check: {message}");
            return 1;
        }
    }
    println!("{MATCHED}");
    0
}

fn arithmetic(seed: u32) -> Result<(), &'static str> {
    let input: [u32; 8] = std::array::from_fn(|i| seed * 13 + i as u32);
    let half = [0f32, 1., -2., 65504., 1. / 16384., 0.5, 64., -0.0];
    let mut sum = [0u32; 8];
    let mut fused = [0f32; 8];
    let mut converted = [0f32; 8];
    // These are explicit probe instructions. Do not tell LLVM to assume
    // any target features for the baseline helper. Use unaligned transfers
    // of eight lanes and name every clobbered register. Keep a distinct
    // pattern per worker in both halves for a long chain of dependent adds.
    const ITERATIONS: u32 = 1 << 24;
    // SAFETY: all pointers are valid for the stated loads or stores. No
    // OS state instruction (in particular XGETBV) is issued here.
    unsafe {
        std::arch::asm!(
            "vmovdqu ymm0, [{input}]",
            "vpxor ymm1, ymm1, ymm1",
            "2:",
            "vpaddd ymm1, ymm1, ymm0",
            "dec ecx",
            "jnz 2b",
            "vmovdqu [{sum}], ymm1",
            "vbroadcastss ymm0, [{a}]",
            "vbroadcastss ymm1, [{b}]",
            "vbroadcastss ymm2, [{c}]",
            "vfmadd213ps ymm0, ymm1, ymm2",
            "vmovups [{fused}], ymm0",
            "vmovups ymm1, [{half}]",
            "vcvtps2ph xmm0, ymm1, 0",
            "vcvtph2ps ymm1, xmm0",
            "vmovups [{converted}], ymm1",
            "vzeroupper",
            input = in(reg) input.as_ptr(),
            sum = in(reg) sum.as_mut_ptr(),
            a = in(reg) &(1.0 + f32::EPSILON),
            b = in(reg) &(1.0 - f32::EPSILON),
            c = in(reg) &-1f32,
            fused = in(reg) fused.as_mut_ptr(),
            half = in(reg) half.as_ptr(),
            converted = in(reg) converted.as_mut_ptr(),
            inout("ecx") ITERATIONS => _,
            out("xmm0") _, out("xmm1") _, out("xmm2") _,
            options(nostack)
        );
    }
    if sum != input.map(|n| n.wrapping_mul(ITERATIONS)) {
        return Err("AVX2 accumulation mismatch");
    }
    if fused != [-f32::EPSILON * f32::EPSILON; 8] {
        return Err("FMA rounding mismatch");
    }
    if converted.map(f32::to_bits) != half.map(f32::to_bits) {
        return Err("F16C round-trip mismatch");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_relaxation_for_missing_raw_isa_or_explicit_xcr0_state() {
        let all = Advertised {
            avx: true,
            avx2: true,
            fma: true,
            f16c: true,
            osxsave: false,
        };
        let base = HostCpuFeatures {
            bmi1: true,
            bmi2: true,
            popcnt: true,
            lzcnt: true,
            movbe: true,
            ..Default::default()
        };
        assert!(all.eligible(base).is_some());
        for lacking in [
            Advertised { avx: false, ..all },
            Advertised { avx2: false, ..all },
            Advertised { fma: false, ..all },
            Advertised { f16c: false, ..all },
            Advertised {
                osxsave: true,
                ..all
            },
        ] {
            assert!(lacking.eligible(base).is_none());
        }
        assert!(
            all.eligible(HostCpuFeatures {
                bmi2: false,
                ..base
            })
            .is_none()
        );
    }

    #[test]
    fn success_requires_both_normal_exit_and_complete_arithmetic_report() {
        assert!(confirmed(
            Some(0),
            format!("CPUID\r\n{MATCHED}\r\n").as_bytes()
        ));
        assert!(!confirmed(Some(0), b""));
        assert!(!confirmed(
            Some(0),
            format!("incomplete: {MATCHED}").as_bytes()
        ));
        assert!(!confirmed(None, MATCHED.as_bytes()));
        assert!(!confirmed(Some(1), MATCHED.as_bytes()));
    }
}
