use super::*;
use iced_x86::{Decoder, DecoderOptions, Mnemonic, Register};

#[test]
fn every_form_has_a_direct_return_and_only_scalar_guest_stores() {
    for case in fixture::CASES {
        let bytes = fixture::function(1024, case).unwrap();
        let mut sites = Vec::new();
        scan::section(&bytes, 1024, vec![0], &mut sites);
        assert_eq!(sites.len(), 1);
        let site = &sites[0];
        assert_eq!(site.op.code(), case.0);
        assert_eq!(site.op.op1_register().size(), case.1);
        let (jump, code) = lower(site, 4096).unwrap();
        let first = Decoder::with_ip(64, &jump, site.op.ip(), DecoderOptions::NONE).decode();
        assert!(first.is_jmp_short_or_near());
        assert_eq!(first.near_branch_target(), 4096);
        let body: Vec<_> = Decoder::with_ip(64, &code, 4096, DecoderOptions::NONE)
            .into_iter()
            .collect();
        assert!(body.iter().all(|op| !op.is_invalid()));
        let last = body.last().unwrap();
        assert!(last.is_jmp_short_or_near());
        assert_eq!(last.near_branch_target(), site.op.next_ip());
        let writes: Vec<_> = body
            .iter()
            .filter(|op| op.memory_base() == Register::RAX)
            .collect();
        assert_eq!(writes.len(), case.1 / if case.2 == 0 { 16 } else { case.2 });
        assert!(writes.iter().all(|op| op.mnemonic() == Mnemonic::Mov));
        assert!(lower(site, 1 << 34).is_none());
    }
}

#[test]
fn never_translates_data_after_return_or_an_overlapping_entry_point() {
    let mut bytes = fixture::function(0, fixture::CASES[3]).unwrap();
    let extra = bytes.len();
    bytes.extend(fixture::function(extra as u64, fixture::CASES[6]).unwrap());
    let mut sites = Vec::new();
    scan::section(&bytes, 0, vec![0, 0, bytes.len()], &mut sites);
    assert_eq!(sites.len(), 1);
    let first = sites[0].op.ip() as usize;
    sites.clear();
    scan::section(&bytes, 0, vec![first + 1, 0, extra], &mut sites);
    assert_eq!(sites.len(), 1);
    assert!(sites[0].op.ip() as usize >= extra);
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn watched_writes_match_in_a_live_x64_process() {
    if std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("f16c") {
        check_vector_stores().unwrap();
    }
}

#[test]
fn keeps_stack_index_and_rip_addresses_and_declines_unsafe_forms() {
    use Register::*;
    use iced_x86::{Code, Encoder, Instruction, MemoryOperand};
    let lower_one = |mem: MemoryOperand| {
        let instruction =
            Instruction::with3(Code::VEX_Vcvtps2ph_xmmm128_ymm_imm8, mem, YMM14, 3u32).unwrap();
        let mut encoder = Encoder::new(64);
        encoder.encode(&instruction, 256).unwrap();
        let bytes = encoder.take_buffer();
        let op = Decoder::with_ip(64, &bytes, 256, DecoderOptions::NONE).decode();
        let body = store::body(&op, 1024)?;
        let decoded = Decoder::with_ip(64, &body, 1024, DecoderOptions::NONE)
            .into_iter()
            .collect::<Vec<_>>();
        let convert = decoded
            .iter()
            .find(|op| op.mnemonic() == Mnemonic::Vcvtps2ph)
            .unwrap();
        assert_eq!(convert.immediate8(), 3);
        assert_eq!(convert.op1_register(), YMM14);
        assert_eq!(convert.memory_base(), RSP);
        decoded
            .into_iter()
            .find(|op| op.mnemonic() == Mnemonic::Lea)
    };
    let stack = lower_one(MemoryOperand::with_base_displ(RSP, 72)).unwrap();
    assert_eq!(
        (stack.memory_base(), stack.memory_displacement64()),
        (RSP, 72 + 24)
    );
    let indirect = lower_one(MemoryOperand::with_base_index_scale_displ_size(
        R12, R9, 4, -13, 1,
    ))
    .unwrap();
    assert_eq!(
        (
            indirect.memory_base(),
            indirect.memory_index(),
            indirect.memory_index_scale()
        ),
        (R12, R9, 4)
    );
    assert_eq!(indirect.memory_displacement64() as i64, -13);
    let relative = lower_one(MemoryOperand::with_base_displ_size(RIP, 2048, 8)).unwrap();
    assert_eq!(relative.ip_rel_memory_address(), 2048);
    assert!(lower_one(MemoryOperand::with_base_displ(RSP, -8)).is_none());
    assert!(lower_one(MemoryOperand::with_base_index(RSP, RAX)).is_none());
    assert!(lower_one(MemoryOperand::with_base(EAX)).is_none());
}

#[test]
fn image_uses_bounded_executable_file_data_and_unwind_entries() {
    use crate::PreparedImage;
    use larp_pe::{ImageInfo, SectionInfo, layout};
    let mut bytes = vec![0u8; 1024];
    let hdr = layout::optional_header_offset(&bytes).unwrap();
    let word = |bytes: &mut [u8], at: usize, value: u32| {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    word(&mut bytes, hdr + layout::OPT_NUMBER_OF_RVA_AND_SIZES, 8);
    let dir = layout::data_directory_offset(&bytes, layout::dir::EXCEPTION).unwrap();
    word(&mut bytes, dir, 300);
    word(&mut bytes, dir + 4, 12);
    let code = fixture::function(512, fixture::CASES[5]).unwrap();
    bytes[512..512 + code.len()].copy_from_slice(&code);
    word(&mut bytes, 300, 512);
    word(&mut bytes, 304, 512 + code.len() as u32);
    word(&mut bytes, 308, 400);
    let info = ImageInfo {
        machine: larp_pe::MACHINE_AMD64,
        characteristics: 0,
        timestamp: 0,
        subsystem: 0,
        dll_characteristics: 0,
        image_base: 0,
        size_of_image: bytes.len() as u32,
        entry_rva: 0,
        stack_reserve: 0,
        stack_commit: 0,
        imports: vec![],
        delay_imports: vec![],
        exports: vec![],
        tls: None,
        has_relocations: false,
        has_exception_table: true,
        has_load_config: false,
        codeview: None,
        sections: vec![
            SectionInfo {
                name: "table".into(),
                rva: 256,
                virtual_size: 256,
                file_offset: 256,
                file_size: 256,
                characteristics: 0x4000_0000,
            },
            SectionInfo {
                name: "code".into(),
                rva: 512,
                virtual_size: 512,
                file_offset: 512,
                file_size: 512,
                characteristics: 0x6000_0000,
            },
        ],
    };
    let mut image = PreparedImage {
        bytes,
        info,
        original_hash: blake3::hash(&[]),
    };
    assert_eq!(scan::image(&image, 0, false).len(), 1);
    word(&mut image.bytes, dir + 4, u32::MAX);
    assert!(scan::image(&image, 0, false).is_empty());
    image.info.entry_rva = 512;
    assert_eq!(scan::image(&image, 0, false).len(), 1);
    image.info.sections[1].characteristics = 0x6200_0000;
    assert!(scan::image(&image, 0, false).is_empty());
    image.info.sections[1].characteristics = 0x6000_0000;
    image.info.sections[1].file_offset = u32::MAX;
    assert!(scan::image(&image, 0, false).is_empty());
}

#[test]
fn only_a_complete_cache_line_loop_with_one_entry_is_eligible() {
    for use_rcx in [false, true] {
        let bytes = fixture::clearing(1024, use_rcx, 64).unwrap();
        let mut sites = Vec::new();
        scan::section(&bytes, 1024, vec![0], &mut sites);
        assert_eq!(sites.len(), 1);
        let site = &sites[0];
        assert_eq!(
            site.cache_loop.unwrap().operation,
            cache_line::Operation::Clear
        );
        let (jump, body) = lower(site, 4096).unwrap();
        let ops: Vec<_> = Decoder::with_ip(64, &body, 4096, DecoderOptions::NONE)
            .into_iter()
            .collect();
        assert!(
            !ops.iter()
                .any(|op| op.is_invalid() || op.mnemonic() == Mnemonic::Clzero)
        );
        assert_eq!(
            ops.iter()
                .filter(|op| op.memory_base() == Register::RCX)
                .count(),
            8
        );
        assert_eq!(
            ops.last().unwrap().near_branch_target(),
            site.op.ip() + jump.len() as u64
        );
        let pos = (site.op.ip() - 1024) as usize;
        for start in pos + 1..pos + jump.len() {
            let mut ambiguous = Vec::new();
            scan::section(&bytes, 1024, vec![0, start], &mut ambiguous);
            assert!(ambiguous.is_empty());
        }
        let mut truncated = Vec::new();
        scan::section(
            &bytes[..pos + jump.len() - 1],
            1024,
            vec![0],
            &mut truncated,
        );
        assert!(truncated.is_empty());
        let shorter = fixture::clearing(1024, use_rcx, 32).unwrap();
        let mut wrong = Vec::new();
        scan::section(&shorter, 1024, vec![0], &mut wrong);
        assert!(wrong.is_empty());
    }
}

#[test]
fn write_back_requires_a_single_entry_and_keeps_guest_memory_untouched() {
    for high in [false, true] {
        let bytes = fixture::write_back(1024, high, 64).unwrap();
        let mut sites = Vec::new();
        scan::section(&bytes, 1024, vec![0], &mut sites);
        assert_eq!(sites.len(), 1);
        let site = &sites[0];
        assert_eq!(
            site.cache_loop.unwrap().operation,
            cache_line::Operation::WriteBack
        );
        let (jump, body) = lower(site, 4096).unwrap();
        let ops = Decoder::with_ip(64, &body, 4096, DecoderOptions::NONE)
            .into_iter()
            .collect::<Vec<_>>();
        let base = if high { Register::R10 } else { Register::RAX };
        assert!(ops.iter().all(|op| {
            matches!(
                op.mnemonic(),
                Mnemonic::Ja | Mnemonic::Jbe | Mnemonic::Jmp | Mnemonic::Nop
            ) || (matches!(
                op.mnemonic(),
                Mnemonic::Add | Mnemonic::Cmp | Mnemonic::Xor | Mnemonic::And
            ) && op.op0_register() == base
                && op.op1_kind() != iced_x86::OpKind::Memory)
        }));
        assert_eq!(
            ops.last().unwrap().near_branch_target(),
            site.op.ip() + jump.len() as u64
        );
        let pos = (site.op.ip() - 1024) as usize;
        for entry in pos + 1..pos + jump.len() {
            let mut ambiguous = Vec::new();
            scan::section(&bytes, 1024, vec![entry, 0], &mut ambiguous);
            assert!(ambiguous.is_empty());
        }
        let mut truncated = Vec::new();
        scan::section(
            &bytes[..pos + jump.len() - 1],
            1024,
            vec![0],
            &mut truncated,
        );
        assert!(truncated.is_empty());
        let wrong = fixture::write_back(1024, high, 32).unwrap();
        let mut sites = Vec::new();
        scan::section(&wrong, 1024, vec![0], &mut sites);
        assert!(sites.is_empty());
    }
}

#[test]
fn short_wide_forms_may_take_one_unambiguous_register_operation() {
    for kind in fixture::WIDE {
        let bytes = fixture::function(1024, (kind, 32, 0)).unwrap();
        let mut sites = Vec::new();
        scan::section(&bytes, 1024, vec![0], &mut sites);
        assert_eq!(sites.len(), 1);
        let site = &sites[0];
        assert_eq!(site.op.code(), kind);
        assert_eq!(site.op.len(), 4);
        assert_eq!(slot(site), 48);
        let next = (site.op.next_ip() - 1024) as usize;
        let (entry, body) = lower(site, 4096).unwrap();
        assert_eq!(entry.len(), site.original.len());
        let decoded: Vec<_> = Decoder::with_ip(64, &body, 4096, DecoderOptions::NONE)
            .into_iter()
            .collect();
        assert_eq!(decoded.len(), 6);
        assert_eq!(decoded[0].mnemonic(), Mnemonic::Pushfq);
        assert_eq!(decoded[1].op1_register(), Register::XMM2);
        assert_eq!(decoded[2].op1_register(), Register::YMM2);
        assert_eq!(decoded[2].mnemonic(), Mnemonic::Vextractf128);
        assert_eq!(decoded[2].immediate8(), 1);
        assert_eq!(decoded[3].mnemonic(), Mnemonic::Popfq);
        assert_eq!(decoded[4].mnemonic(), Mnemonic::Not);
        assert_eq!(
            decoded[5].near_branch_target(),
            site.op.ip() + entry.len() as u64
        );
        for i in next..next + decoded[4].len() {
            let mut partial = Vec::new();
            scan::section(&bytes[..i], 1024, vec![0], &mut partial);
            assert!(partial.is_empty());
            let mut ambiguous = Vec::new();
            scan::section(&bytes, 1024, vec![0, i], &mut ambiguous);
            assert!(ambiguous.is_empty());
        }
    }
}

#[test]
fn wide_stores_keep_negative_and_large_displacements_indices_and_source_registers() {
    use Register::*;
    use iced_x86::{Encoder, Instruction, MemoryOperand};
    let code = |mem: MemoryOperand| {
        let op = Instruction::with2(fixture::WIDE[0], mem, YMM15).unwrap();
        let mut e = Encoder::new(64);
        e.encode(&op, 256).unwrap();
        let original = e.take_buffer();
        let mut sites = Vec::new();
        scan::section(&original, 256, vec![0], &mut sites);
        let (_, body) = lower(sites.first()?, 4096)?;
        Some(
            Decoder::with_ip(64, &body, 4096, DecoderOptions::NONE)
                .into_iter()
                .collect::<Vec<_>>(),
        )
    };
    for displacement in [-173, -16, 0, 119, i64::from(i32::MAX - 16)] {
        let pair = code(MemoryOperand::with_base_index_scale_displ_size(
            R12,
            R9,
            4,
            displacement,
            8,
        ))
        .unwrap();
        assert_eq!(pair.len(), 5);
        assert_eq!(pair[0].mnemonic(), Mnemonic::Pushfq);
        assert_eq!(pair[3].mnemonic(), Mnemonic::Popfq);
        for (i, inst) in pair[1..3].iter().enumerate() {
            assert_eq!(inst.memory_base(), R12);
            assert_eq!(inst.memory_index(), R9);
            assert_eq!(inst.memory_index_scale(), 4);
            assert_eq!(
                inst.memory_displacement64() as i64,
                displacement + i as i64 * 16
            );
            assert_eq!(inst.op1_register(), [XMM15, YMM15][i]);
        }
    }
    let rip = code(MemoryOperand::with_base_displ(RIP, 8191)).unwrap();
    assert_eq!(rip[1].ip_rel_memory_address(), 8191);
    assert_eq!(rip[2].ip_rel_memory_address(), 8207);
    for bad in [
        MemoryOperand::with_base_displ(RIP, 8192),
        MemoryOperand::with_base_displ(RSP, 80),
        MemoryOperand::with_base_displ(RBX, i64::from(i32::MAX - 15)),
        MemoryOperand::with_base_displ(ECX, 64),
    ] {
        assert!(code(bad).is_none());
    }
}

#[test]
fn a_borrowed_compare_keeps_its_flags_for_the_next_instruction() {
    use iced_x86::code_asm::*;
    let mut asm = CodeAssembler::new(64).unwrap();
    asm.vmovups(ymmword_ptr(rcx), ymm1).unwrap();
    asm.cmp(r8d, 1).unwrap();
    asm.sete(al).unwrap();
    asm.ret().unwrap();
    let bytes = asm.assemble(256).unwrap();
    let mut sites = Vec::new();
    scan::section(&bytes, 256, vec![0], &mut sites);
    let (jump, body) = lower(&sites[0], 4096).unwrap();
    let ops = Decoder::with_ip(64, &body, 4096, DecoderOptions::NONE)
        .into_iter()
        .collect::<Vec<_>>();
    assert_eq!(ops[3].mnemonic(), Mnemonic::Popfq);
    assert_eq!(ops[4].mnemonic(), Mnemonic::Cmp);
    assert_eq!(ops[4].op0_register(), Register::R8D);
    assert_eq!(ops[5].near_branch_target(), 256 + jump.len() as u64);
    let after = Decoder::new(64, &bytes[jump.len()..], DecoderOptions::NONE).decode();
    assert_eq!(after.mnemonic(), Mnemonic::Sete);
}

#[test]
fn wide_translation_rejects_a_short_store_before_memory_control_flow_or_stack_changes() {
    use iced_x86::code_asm::*;
    for case in 0..4 {
        let mut asm = CodeAssembler::new(64).unwrap();
        asm.vmovups(ymmword_ptr(rcx), ymm1).unwrap();
        match case {
            0 => asm.ret(),
            1 => asm.mov(rax, qword_ptr(rcx)),
            2 => asm.add(rsp, 32),
            _ => asm.jmp(rax),
        }
        .unwrap();
        let bytes = asm.assemble(256).unwrap();
        let mut sites = Vec::new();
        scan::section(&bytes, 256, vec![0], &mut sites);
        assert!(sites.is_empty());
    }
}
