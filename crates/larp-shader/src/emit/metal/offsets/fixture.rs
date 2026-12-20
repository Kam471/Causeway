//! Small GFX10 programs built from public instruction encodings. Each
//! loads a texture and sampler from tables and stores the result in a UAV.
use crate::emit::lower;
use crate::native::{
    ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource,
};
use crate::{ShaderError, io, ir, resource, structure};

fn program(
    op: u32,
    half: bool,
    wide: bool,
    offset: u32,
    enabled: bool,
) -> Result<Vec<u8>, ShaderError> {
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
    let mut words = vec![
        0xbe84_0300u32,
        0xbe85_0380, // table s0
        0xbe86_0301,
        0xbe87_0380, // sampler table s1
        0xf40c_0202,
        0xfa00_0000, // s[8:15] texture
        0xf408_0403,
        0xfa00_0000, // s[16:19] sampler
        0xf408_0502,
        0xfa00_0040, // s[20:23] buffer
    ];
    let pixel = matches!(op, 0x38 | 0x39);
    if pixel {
        words.push(0x7e00_0280); // no interpolants, v0 = 0
    }
    let mut params = vec![offset];
    // The offset and bias each take their own register. The two gradients
    // pack independently. LOD (or clamp) follows the coordinates.
    let pair = |a: f32, b: f32, packed: u32| {
        if half {
            vec![packed]
        } else {
            vec![a.to_bits(), b.to_bits()]
        }
    };
    if matches!(op, 0x35 | 0x36) {
        params.push(if half { 0x3c00 } else { 1.0f32.to_bits() });
    }
    if pixel || op == 0x3f {
        params.push(0.75f32.to_bits());
    }
    if matches!(op, 0x32 | 0x33) {
        params.extend(pair(0.125, 0.0, 0x3000));
        params.extend(pair(0.0, 0.125, 0x3000_0000));
    }
    let coord = params.len() as u32 + 5;
    params.extend(pair(0.5, 0.25, 0x3400_3800));
    if matches!(op, 0x31 | 0x33 | 0x34 | 0x36 | 0x39) {
        params.push(if half { 0x4000 } else { 2.0f32.to_bits() });
    }
    for (i, word) in params.into_iter().enumerate() {
        words.extend([0x7e00_02ff | (i as u32 + 5) << 17, word]); // v_mov_b32
    }
    // 2x2 quads: add one eighth to x in odd lanes, to y in
    // bottom lanes. These are exact single mantissa bits. Keep
    // the packed halves in their original address register.
    let binary = |op: u32, dest: u32, v: u32, src: u32| op << 25 | dest << 17 | v << 9 | src;
    let x = coord;
    let y = coord + u32::from(!half);
    for (mask, shift, dest) in [
        (1, if half { 8 } else { 21 }, x),
        (2, if half { 24 } else { 21 }, y),
    ] {
        words.push(binary(0x1b, 2, 0, 128 + mask)); // v_and_b32
        words.push(binary(0x1a, 2, 2, 128 + shift)); // v_lshlrev_b32
        words.push(binary(0x1c, dest, dest, 256 + 2)); // v_or_b32
    }
    words.push(binary(0x1a, 3, 0, 128 + 2)); // v3 = lane * sizeof(float)
    words.extend([
        0xf000_0108 | op << 18,
        0x0082_0405 | u32::from(half) << 30, // sample from v5 to v4
        0xe070_1000,
        0x8005_0403, // buffer_store_dword v4 with per-lane byte offset v3
        0xbf81_0000,
    ]);
    let native = NativeProgram {
        stage: if pixel { HwStage::Ps } else { HwStage::Cs },
        wave64: wide,
        vgprs: 16,
        layout: vec![root(0, 0), root(1, 1)],
        used: vec![
            range(ResourceType::Srv, 0, 8, 0),
            range(ResourceType::Sampler, 0, 4, 1),
            range(ResourceType::Uav, 16, 4, 0),
        ],
        io: if pixel {
            StageIo::Ps {
                inputs: vec![],
                input_addr: 0,
                db_shader_control: 0,
                cb_shader_mask: 0,
                patches: vec![],
            }
        } else {
            StageIo::Cs(ComputeIo {
                rsrc2: 2 << 1,
                threads: [32, 1, 1],
            })
        },
        code: words.into_iter().flat_map(u32::to_le_bytes).collect(),
    };
    let p = ir::build(&native.code, native.wave64, native.vgprs)?;
    let st = structure::structure(&p)?;
    let res = resource::track(&p, &native.layout, native.stage, Some(&st))?;
    let io = io::raise(&p, &native)?;
    crate::scope::with_cell(&super::PROBE, Some(enabled), || {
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

/// Six offset sample operations with full and packed coordinates and
/// one level-zero comparison with full coordinates.
pub fn offset_programs() -> Result<Vec<Vec<u8>>, ShaderError> {
    let mut code = Vec::new();
    for op in 0x31..=0x36 {
        for half in [false, true] {
            code.push(program(op, half, false, 0x023f, true)?);
        }
    }
    code.push(program(0x3f, false, false, 0x023f, true)?);
    Ok(code)
}

/// Implicit comparison and comparison with a minimum mip are pixel-only.
pub fn offset_comparisons() -> Result<[Vec<u8>; 2], ShaderError> {
    Ok([
        program(0x38, false, false, 0x023f, true)?,
        program(0x39, false, false, 0x023f, true)?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_with_signed_offsets_use_the_real_translator() {
        for op in (0x31..=0x36).chain([0x38, 0x39, 0x3f]) {
            for wide in [false, true] {
                for half in [false, true] {
                    let translate = |offset, enabled| program(op, half, wide, offset, enabled);
                    let test = format!("op {op:#x}, a16={half}, wave64={wide}");
                    assert!(translate(0, false).is_err(), "{test}");
                    assert!(translate(8, true).is_err(), "{test}");
                    assert!(translate(0x3700, true).is_err(), "{test}");
                    if half && op >= 0x38 {
                        assert!(translate(0, true).is_err(), "{test}");
                        continue;
                    }
                    let a = translate(0x0738, true).unwrap_or_else(|e| panic!("{test}: {e}"));
                    let b = translate(0x3807, true).unwrap_or_else(|e| panic!("{test}: {e}"));
                    assert_ne!(a, b, "{test}");
                    if let Ok(mut validator) = crate::emit::validator::Validator::load(
                        crate::emit::validator::Validator::default_path().as_deref(),
                    ) {
                        for mut code in [a, b] {
                            validator
                                .validate(&mut code)
                                .unwrap_or_else(|e| panic!("{test}: {e}"));
                        }
                    }
                }
            }
        }
    }
}
