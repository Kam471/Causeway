//! Isolated diagnostic for Rosetta versions advertising AVX instructions
//! without the usual x86 OSXSAVE bit. Never used to select guest code.
//! Run in a separate, baseline x86_64 process. An unsupported instruction
//! can terminate this process. The launcher does not run this experiment.

use std::arch::x86_64::{__cpuid, __cpuid_count};
use std::process::ExitCode;

pub fn run() -> ExitCode {
    let leaf = __cpuid(1).ecx;
    let avx = leaf & (1 << 28) != 0;
    let fma = leaf & (1 << 12) != 0;
    let f16c = leaf & (1 << 29) != 0;
    let avx2 = __cpuid(0).eax >= 7 && __cpuid_count(7, 0).ebx & (1 << 5) != 0;
    let os = leaf & (1 << 27) != 0;
    println!("CPUID: AVX {avx}, AVX2 {avx2}, FMA {fma}, F16C {f16c}, OSXSAVE {os}.");
    if !(avx && avx2 && fma && f16c) {
        return ExitCode::from(2);
    }
    // On macOS the caller has already verified sysctl.proc_translated.
    // On a native x86 host require normal AVX state support even here.
    #[cfg(not(target_os = "macos"))]
    if !crate::cpu_guard::detect_host_features().avx2 {
        return ExitCode::from(2);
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
            eprintln!("Vector experiment: {message}");
            return ExitCode::FAILURE;
        }
    }
    println!(
        "Vector experiment: AVX2, fused rounding and half conversions matched in eight threads."
    );
    ExitCode::SUCCESS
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
