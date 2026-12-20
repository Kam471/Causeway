//! Shared by the baseline x86_64 macOS preflight and the actual Windows
//! guest. Always query the live processor before calling this code, even
//! when the Rust compiler has already enabled these features.
use std::arch::x86_64::*;
use std::hint::black_box;

use crate::cpu_guard::{RequiredIsa, detect_host_features, missing_features};

pub fn check() -> Result<(), String> {
    let missing = missing_features(RequiredIsa::X86_64V3, detect_host_features());
    if !missing.is_empty() {
        return Err(format!(
            "x86-64-v3 features missing: {}",
            missing.join(", ")
        ));
    }
    // SAFETY: CPUID reports all of these features. Register state is
    // either enabled per XGETBV or verified under Rosetta in a separate
    // process using the same executable.
    unsafe { arithmetic() }.map_err(str::to_owned)
}

#[target_feature(enable = "avx2,bmi1,bmi2,f16c,fma,lzcnt,movbe,popcnt")]
#[inline(never)]
unsafe fn arithmetic() -> Result<(), &'static str> {
    // Variable shifts across both halves of a YMM register. Use inputs
    // opaque to the optimizer, including for a link-time optimized build.
    let value = _mm256_set1_epi32(black_box(3));
    let shift = black_box(_mm256_setr_epi32(0, 1, 2, 7, 16, 29, 31, 32));
    let actual = _mm256_sllv_epi32(value, shift);
    let mut lanes = [0u32; 8];
    // SAFETY: storage for all eight lanes, no alignment requirement.
    unsafe { _mm256_storeu_si256(lanes.as_mut_ptr().cast(), actual) };
    if lanes != [3, 6, 12, 384, 196608, 0x6000_0000, 0x8000_0000, 0] {
        return Err("AVX2 variable shifts failed");
    }

    // One rounding gives -2^-46 here. A separate multiply and subtract
    // round the product to one, losing the residual.
    let x = _mm256_set1_ps(black_box(1. + f32::EPSILON));
    let y = _mm256_set1_ps(black_box(1. - f32::EPSILON));
    let fused = _mm256_fmadd_ps(black_box(x), black_box(y), _mm256_set1_ps(-1.));
    let mut floats = [0.0; 8];
    // SAFETY: eight f32 values and no alignment requirement.
    unsafe { _mm256_storeu_ps(floats.as_mut_ptr(), fused) };
    if floats != [-f32::EPSILON * f32::EPSILON; 8] {
        return Err("FMA lost the fused rounding");
    }

    let source = black_box([0., 1., -2., 65504., 1. / 16384., 0.5, 64., -0.0]);
    // SAFETY: both arrays hold eight f32 values.
    unsafe {
        let halves = _mm256_cvtps_ph::<0>(_mm256_loadu_ps(source.as_ptr()));
        _mm256_storeu_ps(floats.as_mut_ptr(), _mm256_cvtph_ps(black_box(halves)));
    }
    if floats.map(f32::to_bits) != source.map(f32::to_bits) {
        return Err("F16C conversion changed an exact value");
    }

    let mask = black_box(0x8000_0000_0010_0102u64);
    let deposited = _pdep_u64(black_box(0b1011), mask);
    if deposited != 0x8000_0000_0000_0102 || _pext_u64(black_box(deposited), mask) != 0b1011 {
        return Err("BMI2 bit placement failed");
    }
    if _blsi_u64(mask) != 2 || black_box(_lzcnt_u64(mask >> 7)) != 7 || _popcnt64(mask as i64) != 4
    {
        return Err("BMI1, LZCNT or POPCNT failed");
    }
    let bytes = black_box([0x12, 0x34, 0x56, 0x78, 0x90, 0xab, 0xcd, 0xef]);
    if black_box(u64::from_be_bytes(*black_box(&bytes))) != 0x1234_5678_90ab_cdef {
        return Err("big-endian load failed");
    }
    Ok(())
}

#[test]
fn verifies_the_live_host_or_lists_its_missing_features() {
    let missing = missing_features(RequiredIsa::X86_64V3, detect_host_features());
    if missing.is_empty() {
        check().unwrap();
    } else {
        assert!(check().unwrap_err().contains(&missing.join(", ")));
    }
}
