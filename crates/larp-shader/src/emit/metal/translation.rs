//! Exercise the GFX10 decoder, resource tracker and lowering together. A
//! synthetic compute shader loads a table UAV, performs an image operation
//! and, for GLC, feeds its return value to a second image operation.
use crate::emit::{lower, validator::Validator};
use crate::native::{
    ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource,
};
use crate::{io, ir, resource, structure};

fn lower_atomic(opcode: u32, wide: bool, glc: bool, locked: bool, fold: bool) -> lower::Lowered {
    // s0 is the table. s[8:15] holds the descriptor. v0 is the lane's
    // x coordinate, v1 the y coordinate, v[2:5] data and comparand.
    let mut words = vec![
        0xbe81_0380u32, // s_mov_b32 s1, 0
        (0x3d << 26) | (3 << 18) | (8 << 6),
        125 << 25, // s_load_dwordx8
    ];
    for reg in 1..=5 {
        words.push(0x7e00_0200 | (reg << 17) | (128 + reg));
    }
    let image = |op: u32, ret: bool| {
        let components = (1 + u32::from(wide)) * (1 + u32::from(op == 0x10));
        let mask = (1 << components) - 1;
        [
            (0x3c << 26) | (op << 18) | (u32::from(ret) << 13) | (mask << 8) | (1 << 3),
            (2 << 16) | (2 << 8),
        ]
    };
    words.extend(image(opcode, glc));
    if glc {
        words.extend(image(0x0f, false)); // image_atomic_swap
    }
    words.push(0xbf81_0000); // s_endpgm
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
        used: vec![UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords: 0,
            lower_bound: 0,
            stride: 0,
            dwords: 8,
            user_data: 0,
            slot: 0,
        }],
        io: StageIo::Cs(ComputeIo {
            rsrc2: 1 << 1,
            threads: [32, 1, 1],
        }),
        code: words.into_iter().flat_map(u32::to_le_bytes).collect(),
    };
    let p = ir::build(&native.code, native.wave64, native.vgprs).unwrap();
    let st = structure::structure(&p).unwrap();
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
    let io = io::raise(&p, &native).unwrap();
    let old_fold = super::TEST_UMAX.replace(Some(fold));
    let previous = super::TEST_LOCKS.replace(Some(locked));
    let lowered = lower::lower(&lower::Parts {
        native: &native,
        p: &p,
        st: &st,
        io: &io,
        res: &res,
        inputs: Vec::new(),
        outputs: Vec::new(),
        prims: Vec::new(),
        mesh_stride: 0,
    });
    super::TEST_UMAX.set(old_fold);
    super::TEST_LOCKS.set(previous);
    lowered.unwrap()
}

#[test]
fn only_wide_gfx10_image_atomics_switch_to_locks() {
    let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
    for opcode in (0x0f..=0x1a).filter(|&op| op != 0x13) {
        for wide in [false, true] {
            for glc in [false, true] {
                let mut native = lower_atomic(opcode, wide, glc, false, false);
                let mut emulated = lower_atomic(opcode, wide, glc, true, false);
                let mut folded = lower_atomic(opcode, wide, glc, true, true);
                assert_eq!(
                    folded.dxil != emulated.dxil,
                    wide && !glc && opcode == 0x17 && super::metal_lock_ballot(),
                    "op {opcode}, wide {wide}, glc {glc}"
                );
                assert_eq!(native.user_data, emulated.user_data);
                assert_eq!(native.slot_views, emulated.slot_views);
                assert_eq!(native.dxil != emulated.dxil, wide);
                for (locked, program) in [
                    (false, &mut native),
                    (true, &mut emulated),
                    (true, &mut folded),
                ] {
                    let c = crate::Container::parse(&program.dxil).unwrap();
                    let flags = c.part(crate::FourCC::SFI0).unwrap().data;
                    let features = u64::from_le_bytes(flags.try_into().unwrap());
                    let needs_native = if wide && !locked { 0x1040_0000 } else { 0 };
                    assert_eq!(features & 0x1040_0000, needs_native);
                    if let Some(v) = &mut validator {
                        v.validate(&mut program.dxil).unwrap_or_else(|e| {
                            panic!("op {opcode}, wide {wide}, glc {glc}, locked {locked}: {e}")
                        });
                    }
                }
            }
        }
    }
}
