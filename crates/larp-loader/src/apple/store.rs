//! Equivalent, resumable versions of AVX stores. Adapted from the Rosetta
//! workaround in vodka-macos ea9df825 (larp-macos and VIctory-macOS).
//! Use iced-x86 for both directions. Do not treat a byte match as an
//! instruction, and preserve every vector lane, scratch register and flag.
use iced_x86::code_asm::*;
use iced_x86::{Code, Encoder, IcedError, Instruction, MemoryOperand, OpKind, Register};

#[derive(Clone, Copy, Debug)]
enum Store {
    Masked { lane: i32 },
    Convert,
}

fn classify(op: &Instruction) -> Option<Store> {
    use Code::*;
    if op.op0_kind() != OpKind::Memory || op.segment_prefix() != Register::None || op.len() < 5 {
        return None;
    }
    let base = op.memory_base();
    let index = op.memory_index();
    // RSP points above our temporary stack space. Only adjust simple
    // nonnegative RSP offsets. Leave address-size overrides alone.
    if !(base.is_gpr64() || base == Register::RIP || (base == Register::None && index.is_gpr64()))
        || !(index == Register::None || index.is_gpr64())
        || (base == Register::RSP
            && (index != Register::None || op.memory_displacement64() > (i32::MAX - 24) as u64))
    {
        return None;
    }
    Some(match op.code() {
        VEX_Vpmaskmovd_m128_xmm_xmm
        | VEX_Vpmaskmovd_m256_ymm_ymm
        | VEX_Vmaskmovps_m128_xmm_xmm
        | VEX_Vmaskmovps_m256_ymm_ymm => Store::Masked { lane: 4 },
        VEX_Vpmaskmovq_m128_xmm_xmm
        | VEX_Vpmaskmovq_m256_ymm_ymm
        | VEX_Vmaskmovpd_m128_xmm_xmm
        | VEX_Vmaskmovpd_m256_ymm_ymm => Store::Masked { lane: 8 },
        VEX_Vcvtps2ph_xmmm64_xmm_imm8 | VEX_Vcvtps2ph_xmmm128_ymm_imm8 => Store::Convert,
        _ => return None,
    })
}

pub(super) fn supported(op: &Instruction) -> bool {
    classify(op).is_some()
}

fn address(asm: &mut CodeAssembler, op: &Instruction) -> Result<(), IcedError> {
    let base = op.memory_base();
    let index = op.memory_index();
    // Compute the original effective address before touching either input
    // register. For RIP addressing iced takes the absolute target.
    let shift = if base == Register::RSP { 24 } else { 0 };
    let target = MemoryOperand::with_base_index_scale_displ_size(
        base,
        index,
        op.memory_index_scale(),
        op.memory_displacement64() as i64 + shift,
        if base == Register::RSP {
            8
        } else {
            op.memory_displ_size()
        },
    );
    asm.add_instruction(Instruction::with2(Code::Lea_r64_m, Register::RAX, target)?)
}

fn masked(asm: &mut CodeAssembler, op: &Instruction, lane: i32) -> Result<(), IcedError> {
    let bytes = op.op1_register().size();
    asm.sub(rsp, 64)?;
    // Touch the lowest stack address with an ordinary store before
    // either 256-bit save can straddle an uncommitted stack page.
    asm.mov(qword_ptr(rsp), rax)?;
    let save = if bytes == 32 {
        Code::VEX_Vmovdqu_ymmm256_ymm
    } else {
        Code::VEX_Vmovdqu_xmmm128_xmm
    };
    for (offset, reg) in [(0, op.op1_register()), (32, op.op2_register())] {
        let dest = MemoryOperand::with_base_displ(Register::RSP, offset);
        asm.add_instruction(Instruction::with2(save, dest, reg)?)?;
    }
    // Only the sign bit selects a lane. Never read the destination, even
    // for an active lane, and never access a masked-out page.
    for offset in (0..bytes as i32).step_by(lane as usize) {
        let mut next = asm.create_label();
        asm.cmp(byte_ptr(rsp + (offset + lane - 1)), 0)?;
        asm.jns(next)?;
        if lane == 8 {
            asm.mov(rcx, qword_ptr(rsp + (32 + offset)))?;
            asm.mov(qword_ptr(rax + offset), rcx)?;
        } else {
            asm.mov(ecx, dword_ptr(rsp + (32 + offset)))?;
            asm.mov(dword_ptr(rax + offset), ecx)?;
        }
        asm.set_label(&mut next)?;
    }
    asm.add(rsp, 64)
}

fn halves(asm: &mut CodeAssembler, op: &Instruction) -> Result<(), IcedError> {
    asm.sub(rsp, 16)?;
    // Ensure even the lowest byte is on a committed stack page before
    // converting. Preserve the instruction's rounding mode and MXCSR flags.
    asm.mov(qword_ptr(rsp), rax)?;
    asm.add_instruction(Instruction::with3(
        op.code(),
        MemoryOperand::with_base(Register::RSP),
        op.op1_register(),
        u32::from(op.immediate8()),
    )?)?;
    for offset in (0..op.op1_register().size() as i32 / 2).step_by(8) {
        asm.mov(rcx, qword_ptr(rsp + offset))?;
        asm.mov(qword_ptr(rax + offset), rcx)?;
    }
    asm.add(rsp, 16)
}

/// Limit every branch to a direct near jump. Decline a layout that would
/// require a longer branch or a literal pool in the original instruction.
pub(super) fn branch(at: u64, target: u64) -> Option<Vec<u8>> {
    let mut encoder = Encoder::new(64);
    let jump = Instruction::with_branch(Code::Jmp_rel32_64, target).ok()?;
    encoder.encode(&jump, at).ok()?;
    Some(encoder.take_buffer())
}

pub(super) fn body(op: &Instruction, at: u64) -> Option<Vec<u8>> {
    let kind = classify(op)?;
    let mut asm = CodeAssembler::new(64).ok()?;
    asm.push(rax).ok()?;
    asm.push(rcx).ok()?;
    asm.pushfq().ok()?;
    address(&mut asm, op).ok()?;
    match kind {
        Store::Masked { lane } => masked(&mut asm, op, lane),
        Store::Convert => halves(&mut asm, op),
    }
    .ok()?;
    asm.popfq().ok()?;
    asm.pop(rcx).ok()?;
    asm.pop(rax).ok()?;
    let mut code = asm.assemble(at).ok()?;
    code.extend(branch(at.checked_add(code.len() as u64)?, op.next_ip())?);
    Some(code)
}
