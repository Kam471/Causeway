//! The Wine 10 built-in compiler lacks the finite tests and embedded root
//! signatures. Limit the workarounds to the affected layer-owned helpers.
//! Translated shaders, cache keys and native Windows compilation are unchanged.

use windows::core::{PCSTR, s};

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::host::on_wine() && crate::switch_on("LARP_WINE_HLSL"))
}

// Inspect the IEEE exponent and mantissa. Unlike (v == v) or abs(v) <=
// FLT_MAX these tests survive fast math, also for vector components.
const PRELUDE: &str = r#"
#define LARP_WINE_HLSL 1
#define isfinite(v) ((asuint(v) & 0x7f800000u) != 0x7f800000u)
#define isnan(v) ((asuint(v) & 0x7fffffffu) > 0x7f800000u)
#define isinf(v) ((asuint(v) & 0x7fffffffu) == 0x7f800000u)
"#;

pub(crate) enum Stage {
    Vertex,
    Pixel,
    Compute,
}

/// No helper needs register spaces. Wine 10 can return DXBC with a bogus
/// space on a raw buffer in 5.1 even on a successful compile. Model 5.0
/// uses the same registers without space metadata.
pub(crate) fn compile(source: &str, entry: PCSTR, stage: Stage) -> windows::core::Result<Vec<u8>> {
    compile_for(source, entry, stage, enabled())
}

pub(crate) fn compile_for(
    source: &str,
    entry: PCSTR,
    stage: Stage,
    wine: bool,
) -> windows::core::Result<Vec<u8>> {
    let target = match (stage, wine) {
        (Stage::Vertex, true) => s!("vs_5_0"),
        (Stage::Vertex, false) => s!("vs_5_1"),
        (Stage::Pixel, true) => s!("ps_5_0"),
        (Stage::Pixel, false) => s!("ps_5_1"),
        (Stage::Compute, true) => s!("cs_5_0"),
        (Stage::Compute, false) => s!("cs_5_1"),
    };
    if wine {
        crate::host::compile(&format!("{PRELUDE}{source}"), entry, target)
    } else {
        crate::host::compile(source, entry, target)
    }
}

#[test]
fn bit_tests_cover_infinities_signed_zero_subnormals_and_nan() {
    for bits in [
        0,
        1,
        0x0080_0000,
        0x7f7f_ffff,
        0x7f80_0000,
        0x7f80_0001,
        0x7fc0_0000,
    ] {
        for bits in [bits, bits | 0x8000_0000u32] {
            let v = f32::from_bits(bits);
            assert_eq!(bits & 0x7f80_0000 != 0x7f80_0000, v.is_finite());
            assert_eq!(bits & 0x7fff_ffff > 0x7f80_0000, v.is_nan());
            assert_eq!(bits & 0x7fff_ffff == 0x7f80_0000, v.is_infinite());
        }
    }
}
