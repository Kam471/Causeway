//! `CS_ShadowTileBalanceRTCost` (`7b2c3c1db2298f44`) with its tile loop
//! bounded as the console's 12-entry `v11..v22` array bounds it
//! (`LARP_TILE_BALANCE_CLAMP`, ON unless `=0`; adapted from Vertex v3.3.0 /
//! larp-more-better v0.8.1, GPL-3.0-or-later).
//!
//! Clamping `hi` to `min(hi, 11)` before the loop entry test keeps every
//! valid range (`hi <= 11`) bit-identical and limits out-of-range lanes to at
//! most 12 iterations instead of running to the 4,096-iteration compute cap.

use crate::native::{HwStage, NativeProgram};

const PROGRAM: &str = "7b2c3c1db2298f44";
const CODE_BYTES: usize = 11_648;
/// `v_cmp_gt_u32 vcc, v28, v29` (`lo > hi`).
const ENTRY_TEST: usize = 0x114c;
const ENTRY_TEST_WORD: u32 = 0x7d88_3b1c;
/// `v_mov_b32 v42, v32` (writes `0` that `v42` already holds).
const SPARE: usize = 0x116c;
const SPARE_WORD: u32 = 0x7e54_0320;
/// `v_min_u32 v29, 11, v29` (VOP2 0x13, inline constant 11 = 128 + 11).
const CLAMP_WORD: u32 = 0x263a_3a8b;
pub(crate) const LAST_INDEX: u32 = 11;
const _: () = assert!(CLAMP_WORD & 0x1ff == 128 + LAST_INDEX);

fn clamp_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("LARP_TILE_BALANCE_CLAMP")
            .ok()
            .as_deref()
            .map(str::trim)
            .is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    })
}

fn word(code: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(code[at..at + 4].try_into().unwrap())
}

/// Bounds `CS_ShadowTileBalanceRTCost`'s tile loop when enabled and `container`
/// matches `7b2c3c1db2298f44` with the expected machine-code words.
pub(super) fn apply(container: &[u8], native: &mut NativeProgram) -> bool {
    let found = clamp_on()
        && native.stage == HwStage::Cs
        && native.wave64
        && native.code.len() == CODE_BYTES
        && word(&native.code, ENTRY_TEST) == ENTRY_TEST_WORD
        && word(&native.code, SPARE) == SPARE_WORD
        && blake3::hash(container).to_hex()[..16] == *PROGRAM;
    if found {
        clamp(&mut native.code);
    }
    found
}

pub(crate) fn clamp(code: &mut [u8]) {
    code[ENTRY_TEST..ENTRY_TEST + 4].copy_from_slice(&CLAMP_WORD.to_le_bytes());
    code[SPARE..SPARE + 4].copy_from_slice(&ENTRY_TEST_WORD.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx10;
    use crate::native::{ComputeIo, StageIo};

    #[test]
    fn only_verified_tile_balance_code_is_clamped() {
        let mut code: Vec<u8> = (0..CODE_BYTES / 4)
            .flat_map(|i| if i == CODE_BYTES / 4 - 1 { 0xbf81_0000u32 } else { 0xbf80_0000 }.to_le_bytes())
            .collect();
        code[ENTRY_TEST..ENTRY_TEST + 4].copy_from_slice(&ENTRY_TEST_WORD.to_le_bytes());
        code[SPARE..SPARE + 4].copy_from_slice(&SPARE_WORD.to_le_bytes());
        let mut native = NativeProgram {
            stage: HwStage::Cs,
            wave64: true,
            vgprs: 80,
            layout: Vec::new(),
            used: Vec::new(),
            io: StageIo::Cs(ComputeIo { rsrc2: 0, threads: [8, 6, 1] }),
            code: code.clone(),
        };
        assert!(!apply(b"other container", &mut native));
        assert_eq!(native.code, code);
        clamp(&mut native.code);
        let insts = gfx10::decode(&native.code).unwrap();
        let at = |offset| insts.iter().find(|i| i.offset == offset).and_then(gfx10::Instruction::name);
        assert_eq!((at(ENTRY_TEST), at(SPARE)), (Some("v_min_u32"), Some("v_cmp_gt_u32")));
        assert_eq!(native.code[SPARE..SPARE + 4], code[ENTRY_TEST..ENTRY_TEST + 4]);
    }
}
