//! Rosetta may fail to resume an unaligned 32-byte store when only its
//! second page is write-watched. Use the two 128-bit writes described by
//! WinMac 9f4adbb9. This affects the visibility of a concurrent write, so
//! leave it opt-in. Save flags in one stack word across both writes.
use super::{scan::Site, store};
use iced_x86::{
    Code, Decoder, DecoderOptions, Encoder, FlowControl, Instruction, MemoryOperand, Mnemonic,
    OpKind, Register,
};

fn low(code: Code) -> Option<Code> {
    use Code::*;
    Some(match code {
        VEX_Vmovdqu_ymmm256_ymm => VEX_Vmovdqu_xmmm128_xmm,
        VEX_Vmovups_ymmm256_ymm => VEX_Vmovups_xmmm128_xmm,
        VEX_Vmovupd_ymmm256_ymm => VEX_Vmovupd_xmmm128_xmm,
        _ => return None,
    })
}

pub(super) fn supported(op: &Instruction) -> bool {
    if low(op.code()).is_none()
        || op.op0_kind() != OpKind::Memory
        || op.segment_prefix() != Register::None
    {
        return false;
    }
    let base = op.memory_base();
    let index = op.memory_index();
    // Exclude stack spills, address-size overrides and unknown segments.
    // An aligned store cannot span a page. For a fixed RIP target we
    // can decide that here without executing any guest instruction.
    if base == Register::RIP {
        return op.memory_displacement64() & 4095 > 4096 - 32;
    }
    base != Register::RSP
        && (base.is_gpr64() || (base == Register::None && index.is_gpr64()))
        && (index == Register::None || index.is_gpr64())
        && (op.memory_displacement64() as i64) <= i64::from(i32::MAX - 16)
}

/// Four-byte forms need at least one more byte for a near branch. Allow
/// one complete, directly reached, position-independent register operation
/// after the store. Never move a memory access, branch, call or stack op.
/// The section walker also rejects every overlapping entry or branch target.
pub(super) fn tail(op: &Instruction, rest: &[u8]) -> Option<usize> {
    if op.len() >= 5 {
        return Some(0);
    }
    if op.len() != 4 || !supported(op) {
        return None;
    }
    let next = Decoder::with_ip(64, rest, op.next_ip(), DecoderOptions::NONE).decode();
    use Mnemonic::*;
    if next.flow_control() != FlowControl::Next
        || !matches!(
            next.mnemonic(),
            Nop | Vzeroupper | Mov | Cmp | Test | Add | Sub | And | Or | Xor | Inc | Dec | Not
        )
        || next.op_kinds().any(|k| k == OpKind::Memory)
        || (0..next.op_count()).any(|i| {
            next.op_kind(i) == OpKind::Register
                && (!next.op_register(i).is_gpr()
                    || next.op_register(i).full_register() == Register::RSP)
        })
    {
        return None;
    }
    Some(next.len())
}

fn operand(op: &Instruction, offset: u64) -> MemoryOperand {
    let displ = op.memory_displacement64().wrapping_add(offset);
    // A displacement that fits in one signed byte for the low half may
    // need four for the upper half. Use the full 64-bit addressing form.
    MemoryOperand::with_base_index_scale_displ_size(
        op.memory_base(),
        op.memory_index(),
        op.memory_index_scale(),
        displ as i64,
        if displ == 0 { 0 } else { 8 },
    )
}

pub(super) fn body(site: &Site<'_>, at: u64) -> Option<Vec<u8>> {
    let op = &site.op;
    let extra = site.original.get(op.len()..)?;
    if !supported(op) || tail(op, extra)? != extra.len() {
        return None;
    }
    let src = op.op1_register();
    let lo = Instruction::with2(
        low(op.code())?,
        operand(op, 0),
        Register::XMM0 + src.number() as u32,
    )
    .ok()?;
    let hi = Instruction::with3(
        Code::VEX_Vextractf128_xmmm128_ymm_imm8,
        operand(op, 16),
        src,
        1u32,
    )
    .ok()?;
    // Even though the two instructions leave arithmetic flags untouched
    // on x64, under Rosetta with Wine 11 a write-watch fault has returned
    // with different flags. Bracket only the stores. The moved register
    // instruction, if any, must still set its own flags after the restore.
    // supported() excludes RSP, so neither address moves with the stack.
    let mut enc = Encoder::new(64);
    let mut ip = at;
    for inst in [
        Instruction::with(Code::Pushfq),
        lo,
        hi,
        Instruction::with(Code::Popfq),
    ] {
        let size = enc.encode(&inst, ip).ok()?;
        ip = ip.checked_add(size as u64)?;
    }
    let mut code = enc.take_buffer();
    code.extend_from_slice(extra);
    code.extend(store::branch(
        at.checked_add(code.len() as u64)?,
        op.next_ip().checked_add(extra.len() as u64)?,
    )?);
    Some(code)
}
