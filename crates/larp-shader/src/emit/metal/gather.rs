//! D3DMetal gathers at a level take the exact product `u * size` and
//! round the texel position to 1/512 of a texel, half up, as the console
//! hardware does (WinMac 9f4adbb9, docs/macos.md "Gather positions").
//! Taking `u * size` in f32 first rounds it too early and can select the
//! neighbouring texel at a boundary. The calculation stays in 32-bit
//! integers so the translated program does not need global 64-bit integer
//! support. Windows and ordinary Wine keep the original lowering.
use super::super::bitcode::{Attr, Bin, Cast, V, pred};
use super::super::shader::Shader;
use super::selected;
use std::cell::Cell;
use std::sync::OnceLock;

/// D3DMetal profile default for exact gather positions. `LARP_METAL_GATHER=0`
/// restores the previous lowering and its D3DMetal cache key.
pub fn metal_gather() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        selected(
            crate::emit::on_wine(),
            std::env::var("LARP_D3DMETAL").ok().as_deref(),
            std::env::var("LARP_METAL_GATHER").ok().as_deref(),
        )
    })
}

thread_local! {
    // Offline probes and tests exercise both lowerings without changing
    // process-wide switches or touching the legacy Windows path.
    pub(in crate::emit) static PROBE: Cell<Option<bool>> = const { Cell::new(None) };
}

pub(in crate::emit) fn exact_gather() -> bool {
    PROBE.get().unwrap_or_else(metal_gather)
}

/// The first texel of a gather's footprint along one axis of `size` texels
/// at coordinate `u`, matching the console's hardware rounding:
/// `floor(u * size * 512) - 255 >> 9` with the product exact, NaN as zero and
/// |u| clamped to 2. Every operation is 32-bit: `m * size` is split across
/// the top 11 and low 13 bits of the mantissa so its shifted quotient fits
/// without an i64. See WinMac `Lower::gather_first` (9f4adbb9).
pub(in crate::emit) fn gather_first(s: &mut Shader, at: usize, u: V, size: V) -> V {
    let i32t = s.t.i32;
    let f32t = s.t.f32;
    let k0 = s.m.i32(0);
    let k1 = s.m.i32(1);
    let k9 = s.m.i32(9);
    let k13 = s.m.i32(13);
    let k23 = s.m.i32(23);
    let k26 = s.m.i32(26);
    let k128 = s.m.i32(128);
    let k255 = s.m.i32(255);
    let kmask1ffffff = s.m.i32(0x7FFF_FFFF);
    let kmask7fffff = s.m.i32(0x7F_FFFF);
    let kmask1fff = s.m.i32(0x1FFF);
    let kraft = s.m.i32(0xFF);
    let kinf = s.m.i32(0x7F80_0000);
    let kimplicit = s.m.i32(0x80_0000);
    let zero_f = s.m.f32(0);
    let lo_f = s.m.f32((-2.0f32).to_bits());
    let hi_f = s.m.f32(2.0f32.to_bits());
    let x = s.m.cast(at, Cast::Bitcast, u, i32t);
    let abs = s.m.bin(at, Bin::And, x, kmask1ffffff);
    let nan = s.m.cmp(at, pred::IUGT, abs, kinf);
    let u = s.m.select(at, nan, zero_f, u);
    let u = s.op(at, "binary.f32", Attr::ReadNone, f32t, 35, &[u, lo_f]); // FMax
    let u = s.op(at, "binary.f32", Attr::ReadNone, f32t, 36, &[u, hi_f]); // FMin
    let x = s.m.cast(at, Cast::Bitcast, u, i32t);
    let negative = s.m.cmp(at, pred::SLT, x, k0);
    let ax = s.m.bin(at, Bin::And, x, kmask1ffffff);
    let shifted = s.m.bin(at, Bin::LShr, ax, k23);
    let e_raw = s.m.bin(at, Bin::And, shifted, kraft);
    let normal = s.m.cmp(at, pred::NE, e_raw, k0);
    let frac = s.m.bin(at, Bin::And, ax, kmask7fffff);
    let implicit = s.m.select(at, normal, kimplicit, k0);
    let mant = s.m.bin(at, Bin::Or, frac, implicit);
    let e = s.m.select(at, normal, e_raw, k1);
    // m * size = (m_hi * size) << 13 + (m_lo * size). Both products and the
    // sum fit 32 bits; S = floor(m * size / 2^13) < 2^25.
    let m_hi = s.m.bin(at, Bin::LShr, mant, k13);
    let hi_prod = s.m.bin(at, Bin::Mul, m_hi, size);
    let m_lo = s.m.bin(at, Bin::And, mant, kmask1fff);
    let lo_prod = s.m.bin(at, Bin::Mul, m_lo, size);
    let lo_hi = s.m.bin(at, Bin::LShr, lo_prod, k13);
    let s_val = s.m.bin(at, Bin::Add, hi_prod, lo_hi);
    let rem = s.m.bin(at, Bin::And, lo_prod, kmask1fff);
    let has_rem = s.m.cmp(at, pred::NE, rem, k0);
    // shift = 141 - e = 13 + k; e is 1..128 after clamping.
    let k_raw = s.m.bin(at, Bin::Sub, k128, e);
    let kk = s.op(at, "binary.i32", Attr::ReadNone, i32t, 40, &[k_raw, k26]); // UMin
    let pos = s.m.bin(at, Bin::LShr, s_val, kk);
    let add = s.m.select(at, has_rem, k1, k0);
    let base = s.m.bin(at, Bin::Add, s_val, add);
    let pow = s.m.bin(at, Bin::Shl, k1, kk);
    let mask = s.m.bin(at, Bin::Sub, pow, k1);
    let rounded = s.m.bin(at, Bin::Add, base, mask);
    let neg_mag = s.m.bin(at, Bin::LShr, rounded, kk);
    let neg = s.m.bin(at, Bin::Sub, k0, neg_mag);
    let g = s.m.select(at, negative, neg, pos);
    let g = s.m.bin(at, Bin::Sub, g, k255);
    s.m.bin(at, Bin::AShr, g, k9)
}

/// Inputs for the translated GFX10 gather programs. The coordinates sit
/// just below or at texel-edge rounding thresholds where the old f32
/// product and subtraction choose the neighbouring texel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GatherCase {
    pub u: f32,
    pub v: f32,
    pub lod: f32,
    pub with_offset: bool,
    pub offset: [i32; 2],
}

pub const GATHER_CASES: [GatherCase; 4] = [
    GatherCase {
        u: f32::from_bits(0x3e8f_f800),
        v: f32::from_bits(0x3ecf_f800),
        lod: 0.0,
        with_offset: false,
        offset: [0, 0],
    },
    GatherCase {
        u: f32::from_bits(0x3e9f_f000),
        v: f32::from_bits(0x3f0f_f800),
        lod: 1.0,
        with_offset: false,
        offset: [0, 0],
    },
    GatherCase {
        u: f32::from_bits(0x3e8f_f800),
        v: f32::from_bits(0x3ecf_f800),
        lod: 0.0,
        with_offset: true,
        offset: [1, 2],
    },
    GatherCase {
        u: f32::from_bits(0x3e9f_f000),
        v: f32::from_bits(0x3f0f_f800),
        lod: 1.0,
        with_offset: true,
        offset: [-1, 1],
    },
];

pub fn gather_cases() -> &'static [GatherCase] {
    &GATHER_CASES
}

fn program(case: &GatherCase, enabled: bool) -> Result<Vec<u8>, crate::ShaderError> {
    use crate::emit::lower;
    use crate::native::{
        ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource,
    };
    use crate::{io, ir, resource, structure};

    let root = |user_data, slot| RootParam {
        root: RootType::Table,
        user_data,
        slot,
        table_offset_dwords: 0,
        sgprs: 1,
        base_register: 0,
    };
    let range = |kind, table_offset_dwords, dwords, slot| UsedResource {
        kind,
        root: RootType::Table,
        table_offset_dwords,
        lower_bound: 0,
        stride: 0,
        dwords,
        user_data: slot,
        slot,
    };
    // Same root-table and sampler setup as the sample fixture programs.
    let mut words = vec![
        0xbe84_0300u32,
        0xbe85_0380,
        0xbe86_0301,
        0xbe87_0380,
        0xf40c_0202,
        0xfa00_0000,
        0xf408_0403,
        0xfa00_0000,
        0xf408_0502,
        0xfa00_0040,
    ];
    let mut params = Vec::new();
    if case.with_offset {
        let word = ((case.offset[0] as u32) & 0x3F) | (((case.offset[1] as u32) & 0x3F) << 8);
        params.push(word);
    }
    params.extend([case.u.to_bits(), case.v.to_bits(), case.lod.to_bits()]);
    let count = params.len();
    assert!(count <= 11);
    for (i, word) in params.into_iter().enumerate() {
        words.extend([0x7e00_02ff | (i as u32 + 5) << 17, word]); // v_mov_b32 v5+i, literal
    }
    // v3 = lane * 16 bytes; four gather results per lane from v4..v7.
    words.push((0x1a << 25) | (3 << 17) | (128 + 4));
    let op = if case.with_offset { 0x54 } else { 0x44 };
    words.extend([
        0xf000_0100 | 1 << 3 | op << 18,
        0x0082_0400 | 5, // texture in v5..., data v4..v7
        0xe078_1000,     // buffer_store_dwordx4
        0x8005_0403,     // v4..v7, s[20:23], byte offset v3
        0xbf81_0000,
    ]);
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 16,
        layout: vec![root(0, 0), root(1, 1)],
        used: vec![
            range(ResourceType::Srv, 0, 8, 0),
            range(ResourceType::Sampler, 0, 4, 1),
            range(ResourceType::Uav, 16, 4, 0),
        ],
        io: StageIo::Cs(ComputeIo {
            rsrc2: 2 << 1,
            threads: [32, 1, 1],
        }),
        code: words.into_iter().flat_map(u32::to_le_bytes).collect(),
    };
    crate::scope::with_cell(&PROBE, Some(enabled), || {
        let p = ir::build(&native.code, native.wave64, native.vgprs)?;
        let st = structure::structure(&p)?;
        let res = resource::track(&p, &native.layout, native.stage, Some(&st))?;
        let io = io::raise(&p, &native)?;
        lower::lower(&lower::Parts {
            native: &native,
            p: &p,
            st: &st,
            io: &io,
            res: &res,
            inputs: vec![],
            outputs: vec![],
            prims: vec![],
            mesh_stride: 0,
        })
        .map(|shader| shader.dxil)
    })
}

/// Four synthetic gather programs: two image_gather4_l and two offset
/// variants, covering level zero and level one boundary coordinates.
pub fn gather_programs(enabled: bool) -> Result<Vec<Vec<u8>>, crate::ShaderError> {
    GATHER_CASES.iter().map(|c| program(c, enabled)).collect()
}

#[cfg(test)]
fn reference(u: f32, size: u32) -> i32 {
    let u = if u.is_nan() { 0.0 } else { u.clamp(-2.0, 2.0) };
    (((f64::from(u) * f64::from(size) * 512.0).floor() as i64 - 255) >> 9) as i32
}

#[cfg(test)]
fn first32(bits: u32, size: u32) -> i32 {
    let mut u = f32::from_bits(bits);
    if u.is_nan() {
        u = 0.0;
    }
    u = u.max(-2.0).min(2.0);
    let x = u.to_bits() as i32;
    let negative = x < 0;
    let ax = (x as u32) & 0x7FFF_FFFF;
    let e_raw = ((ax >> 23) & 0xFF) as i32;
    let normal = e_raw != 0;
    let mant = (ax & 0x7F_FFFF) | if normal { 0x80_0000 } else { 0 };
    let e = if normal { e_raw } else { 1 };
    let hi = (mant >> 13).wrapping_mul(size);
    let lo = (mant & 0x1FFF).wrapping_mul(size);
    let s_val = hi.wrapping_add(lo >> 13) as i32;
    let has_rem = lo & 0x1FFF != 0;
    let kk = ((128 - e).max(0) as u32).min(26);
    let pos = (s_val as u32 >> kk) as i32;
    let mag = (s_val as u32)
        .wrapping_add(u32::from(has_rem))
        .wrapping_add((1u32 << kk) - 1)
        >> kk;
    let g = if negative { -(mag as i32) } else { pos };
    (g - 255) >> 9
}

#[cfg(test)]
fn half_to_f32_bits(h: u16) -> u32 {
    let sign = ((h as u32) & 0x8000) << 16;
    let exp = ((h >> 10) & 0x1F) as u32;
    let frac = (h & 0x3FF) as u32;
    if exp == 0 {
        if frac == 0 {
            sign
        } else {
            let v = frac as f32 * 2f32.powi(-24);
            sign | (v.to_bits() & 0x7FFF_FFFF)
        }
    } else if exp == 31 {
        sign | 0x7F80_0000 | (frac << 13)
    } else {
        sign | ((exp + 112) << 23) | (frac << 13)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_gather_positions_match_reference_on_every_half_boundary() {
        let mut total = 0usize;
        let mut legacy_mismatches = 0usize;
        for h in 0..=0xFFFFu16 {
            let bits = half_to_f32_bits(h);
            let u = f32::from_bits(bits);
            for size in 1..=27u32 {
                total += 1;
                let want = reference(u, size);
                assert_eq!(
                    first32(bits, size),
                    want,
                    "half {h:#06x} ({u:?}) size {size}"
                );
                let legacy = ((u * size as f32) - 0.5).floor() as i32;
                if legacy != want {
                    legacy_mismatches += 1;
                }
            }
        }
        assert_eq!(total, 1_769_472);
        assert!(legacy_mismatches > 0, "legacy formula did not differ");
    }

    #[test]
    fn exact_gather_positions_hold_f32_straddling_edges_and_specials() {
        // Coordinates around texel thresholds where f32(u * size) falls on
        // the other side from the exact product.
        for &size in &[24u32, 72, 100, 1000, 4321, 8192, 16384] {
            let n = size as f64;
            let count = 64.min(size);
            for k in 0..count {
                let i = ((k as f64 + 0.5) * n / count as f64).floor();
                let u0 = ((i + 127.5 / 256.0) / n) as f32;
                for d in -32i32..=32 {
                    let bits = u0.to_bits().wrapping_add_signed(d);
                    let u = f32::from_bits(bits);
                    assert_eq!(
                        first32(bits, size),
                        reference(u, size),
                        "size {size} bits {bits:#x}"
                    );
                }
            }
        }
        for &size in &[
            1u32, 2, 3, 4, 16, 24, 72, 100, 255, 256, 1000, 1024, 4321, 8192, 16384,
        ] {
            for &u in &[
                0.0f32,
                -0.0,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
                2.0,
                -2.0,
                f32::from_bits(0x3FFF_FFFF),
                f32::from_bits(0x4000_0000),
                f32::from_bits(0xBFFF_FFFF),
                f32::from_bits(0xC000_0000),
                f32::MIN_POSITIVE,
                -f32::MIN_POSITIVE,
                f32::from_bits(1),
                -f32::from_bits(1),
            ] {
                assert_eq!(
                    first32(u.to_bits(), size),
                    reference(u, size),
                    "u {u:?} size {size}"
                );
            }
        }
        let mut state = 0x1234_5678u32;
        for &size in &[1u32, 3, 16, 72, 1000, 4321, 16384] {
            for _ in 0..50_000 {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let u = f32::from_bits(state);
                assert_eq!(
                    first32(state, size),
                    reference(u, size),
                    "bits {state:#x} size {size}"
                );
            }
        }
    }

    #[test]
    fn boundary_coordinates_choose_the_reference_texel() {
        for case in GATHER_CASES {
            let (size, lod) = if case.lod == 0.0 {
                (16u32, 0usize)
            } else {
                (8u32, 1usize)
            };
            assert_eq!(lod, case.lod as usize);
            let x = reference(case.u, size);
            let y = reference(case.v, size);
            let old_x = ((case.u * size as f32) - 0.5).floor() as i32;
            let old_y = ((case.v * size as f32) - 0.5).floor() as i32;
            assert!(
                old_x != x || old_y != y,
                "gather case does not cross a threshold: {case:?} old=({old_x},{old_y}) ref=({x},{y})"
            );
        }
    }

    #[test]
    fn translated_gather_programs_change_only_when_enabled() {
        assert!(!exact_gather());
        let legacy = gather_programs(false).unwrap();
        assert_eq!(legacy.len(), GATHER_CASES.len());
        assert!(!exact_gather());
        for code in legacy {
            assert!(code.starts_with(b"DXBC"));
        }
        let mut validator = crate::emit::validator::Validator::load(
            crate::emit::validator::Validator::default_path().as_deref(),
        )
        .ok();
        for case in 0..GATHER_CASES.len() {
            let mut legacy = gather_programs(false).unwrap()[case].clone();
            let mut exact = gather_programs(true).unwrap()[case].clone();
            assert_ne!(legacy, exact, "case {case}");
            assert!(legacy.starts_with(b"DXBC") && exact.starts_with(b"DXBC"));
            if let Some(v) = &mut validator {
                v.validate(&mut legacy)
                    .unwrap_or_else(|e| panic!("legacy case {case}: {e}"));
                v.validate(&mut exact)
                    .unwrap_or_else(|e| panic!("exact case {case}: {e}"));
            }
        }
        assert!(!exact_gather());
    }

    #[test]
    fn exact_gather_only_selects_on_wine_with_d3dmetal() {
        assert!(selected(true, Some("1"), None));
        assert!(selected(true, Some("1"), Some("1")));
        assert!(!selected(true, Some("1"), Some("0")));
        assert!(!selected(false, Some("1"), None));
        assert!(!selected(true, None, None));
    }
}
