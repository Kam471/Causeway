//! A synthetic GFX10 compute program. Read slot 0 through a typed SRV
//! (or UAV), store through a typed UAV in slot 1, echo the registers and
//! both descriptor sizes to a structured buffer in slot 2. The last read
//! would land on element zero if the byte multiplication wrapped.
use crate::emit::lower;
use crate::native::{
    ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource,
};
use crate::{ShaderError, io, ir, resource, structure};

thread_local! {
    pub(super) static OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

struct Restore(Option<bool>);
impl Drop for Restore {
    fn drop(&mut self) {
        OVERRIDE.set(self.0);
    }
}

fn program(uav: bool, d16: bool, packed: bool) -> Result<lower::Lowered, ShaderError> {
    let mut words = vec![0xbe81_0380u32]; // s_mov_b32 s1, 0
    let mut used = Vec::new();
    for i in 0..3 {
        let reg = 8 + 4 * i;
        words.extend([
            (0x3d << 26) | (2 << 18) | (reg << 6),
            (125 << 25) | (32 * i),
        ]);
        used.push(UsedResource {
            kind: if i == 0 && !uav {
                ResourceType::Srv
            } else {
                ResourceType::Uav
            },
            root: RootType::Table,
            table_offset_dwords: 8 * i,
            lower_bound: i,
            stride: if i == 2 { 32 } else { 0 },
            dwords: 8,
            user_data: 0,
            slot: 0,
        });
    }
    // v0 is the local ID, v1..4 hold one four-channel value.
    let buffer = |op: u32, desc: u32, index: u32, offset: u32| {
        [
            (0x38 << 26) | ((op & 0x7f) << 18) | ((op >> 7) << 25) | (1 << 13) | offset,
            (125 << 24) | ((desc / 4) << 16) | (1 << 8) | index,
        ]
    };
    let load = if d16 { 0x83 } else { 3 };
    let echo = if d16 { 0x1d } else { 0x1e };
    words.extend(buffer(load, 8, 0, 0));
    words.extend(buffer(load + 4, 12, 0, 0));
    words.extend(buffer(echo, 16, 0, 0));
    words.extend([0x7e02_020a, 0x7e04_020e]); // v_mov_b32 v1, s10 and v2, s14
    words.extend(buffer(0x1d, 16, 0, 16));
    words.extend([0x7e0e_02ff, 1 << 30]); // v_mov_b32 v7, wrapping index
    words.extend(buffer(load, 8, 7, 0));
    words.extend(buffer(load + 4, 12, 7, 0));
    words.extend(buffer(0x1d, 16, 0, 24));
    words.push(0xbf81_0000);
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 8,
        layout: vec![RootParam {
            root: RootType::Table,
            table_offset_dwords: 0,
            sgprs: 1,
            base_register: 0,
            user_data: 0,
            slot: 0,
        }],
        used,
        io: StageIo::Cs(ComputeIo {
            rsrc2: 1 << 1,
            threads: [32, 1, 1],
        }),
        code: words.into_iter().flat_map(u32::to_le_bytes).collect(),
    };
    let p = ir::build(&native.code, native.wave64, native.vgprs)?;
    let st = structure::structure(&p)?;
    let res = resource::track(&p, &native.layout, native.stage, Some(&st))?;
    let io = io::raise(&p, &native)?;
    let _scope = Restore(OVERRIDE.replace(Some(packed)));
    lower::lower(&lower::Parts {
        native: &native,
        p: &p,
        st: &st,
        io: &io,
        res: &res,
        inputs: Vec::new(),
        outputs: Vec::new(),
        prims: Vec::new(),
        mesh_stride: 0,
    })
}

/// One group of 32 lanes. Bind b0=0 and the table and per-slot offsets
/// at SLOT_TABLES and SLOT_SHIFTS in ROOT_CBV_SPACE.
pub fn rgb32_program(uav: bool, d16: bool) -> Result<Vec<u8>, ShaderError> {
    Ok(program(uav, d16, true)?.dxil)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::{SLOT_SHIFTS, SLOT_TABLES, validator::Validator};

    #[test]
    fn rgb32_lengths_do_not_alias_alignment_structure_or_format() {
        use crate::emit::{RGB32_KIND, SHIFT_STRUCTURE, rgb32_meta};
        for count in [1, 2, 8, 9, 29, 65_536, (1 << 27) - 1, 1 << 27] {
            for bias in [0, 4, 8, 12] {
                let word = rgb32_meta(count, bias).unwrap();
                assert_eq!(word & (SHIFT_STRUCTURE | RGB32_KIND), 0);
                assert_eq!(word & 12, bias);
                assert_eq!(((word >> 4 & 7) | (word >> 5 & !7)) + 1, count);
            }
        }
        for count in [0, (1 << 27) + 1, u32::MAX] {
            assert_eq!(rgb32_meta(count, 0), None);
        }
        for bias in [1, 2, 3, 13, 16, SHIFT_STRUCTURE] {
            assert_eq!(rgb32_meta(1, bias), None);
        }
    }

    #[test]
    fn rgb32_real_lowering_and_original_use_the_same_root_slots() {
        let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
        for uav in [false, true] {
            for d16 in [false, true] {
                let mut typed = program(uav, d16, false).unwrap();
                let mut packed = program(uav, d16, true).unwrap();
                assert_eq!(typed.slot_views, packed.slot_views);
                assert_eq!(typed.user_data, packed.user_data);
                assert_ne!(typed.dxil, packed.dxil);
                for shader in [&mut typed, &mut packed] {
                    let mut slots = shader.root_srvs.clone();
                    slots.sort_unstable();
                    assert_eq!(slots, [SLOT_TABLES, SLOT_SHIFTS]);
                    assert!(shader.root_uavs.is_empty() && shader.root_cbvs.is_empty());
                    if let Some(v) = &mut validator {
                        v.validate(&mut shader.dxil).unwrap();
                    }
                }
            }
        }
        assert_eq!(OVERRIDE.get(), None);
    }
}
