//! Small synthetic Windows x64 functions for both offline translation tests
//! and guest-check. The caller supplies all buffers, no title image involved.
use iced_x86::code_asm::*;
use iced_x86::{Code, IcedError, Instruction, MemoryOperand, Register};

/// Store encoding, vector width in bytes, mask lane size (0 for F16C).
pub(super) const CASES: [(Code, usize, usize); 10] = {
    use Code::*;
    [
        (VEX_Vpmaskmovd_m128_xmm_xmm, 16, 4),
        (VEX_Vpmaskmovd_m256_ymm_ymm, 32, 4),
        (VEX_Vmaskmovps_m128_xmm_xmm, 16, 4),
        (VEX_Vmaskmovps_m256_ymm_ymm, 32, 4),
        (VEX_Vpmaskmovq_m128_xmm_xmm, 16, 8),
        (VEX_Vpmaskmovq_m256_ymm_ymm, 32, 8),
        (VEX_Vmaskmovpd_m128_xmm_xmm, 16, 8),
        (VEX_Vmaskmovpd_m256_ymm_ymm, 32, 8),
        (VEX_Vcvtps2ph_xmmm64_xmm_imm8, 16, 0),
        (VEX_Vcvtps2ph_xmmm128_ymm_imm8, 32, 0),
    ]
};

pub(super) const SENTINEL: u64 = 37;

pub(super) const WIDE: [Code; 3] = [
    Code::VEX_Vmovdqu_ymmm256_ymm,
    Code::VEX_Vmovups_ymmm256_ymm,
    Code::VEX_Vmovupd_ymmm256_ymm,
];

/// rcx = destination, rdx = mask, r8 = source, r9 = 96-byte report.
/// Touch only volatile Win64 registers. Report flags and both scratch
/// registers and vectors before returning.
pub(super) fn function(ip: u64, case: (Code, usize, usize)) -> Result<Vec<u8>, IcedError> {
    let (kind, bytes, lane) = case;
    let mut asm = CodeAssembler::new(64)?;
    asm.vmovdqu(ymm1, ymmword_ptr(rdx))?;
    asm.vmovdqu(ymm2, ymmword_ptr(r8))?;
    asm.mov(rax, SENTINEL)?;
    asm.cmp(rax, 51)?;
    asm.pushfq()?;
    asm.pop(qword_ptr(r9))?;
    let dest = MemoryOperand::with_base(Register::RCX);
    let (mask, src) = if bytes == 32 {
        (Register::YMM1, Register::YMM2)
    } else {
        (Register::XMM1, Register::XMM2)
    };
    if WIDE.contains(&kind) {
        // The four-byte store borrows one register operation. A missed
        // or repeated NOT changes the report. Neither NOT alters flags.
        asm.not(rax)?;
        asm.add_instruction(Instruction::with2(kind, dest, src)?)?;
        asm.not(rax)?;
    } else {
        asm.add_instruction(if lane == 0 {
            Instruction::with3(kind, dest, src, 0u32)?
        } else {
            Instruction::with3(kind, dest, mask, src)?
        })?;
    }
    asm.pushfq()?;
    asm.pop(qword_ptr(r9 + 8))?;
    asm.mov(qword_ptr(r9 + 16), rax)?;
    asm.mov(qword_ptr(r9 + 24), rcx)?;
    asm.vmovdqu(xmmword_ptr(r9 + 32), xmm1)?;
    asm.vextractf128(xmmword_ptr(r9 + 48), ymm1, 1)?;
    asm.vmovdqu(xmmword_ptr(r9 + 64), xmm2)?;
    asm.vextractf128(xmmword_ptr(r9 + 80), ymm2, 1)?;
    asm.vzeroupper()?;
    asm.ret()?;
    asm.assemble(ip)
}

/// rcx = start, rdx = limit, r8 = report. Put the limit in either RCX
/// or RDX to cover the case where the scratch register is also an input.
pub(super) fn clearing(ip: u64, use_rcx: bool, step: i32) -> Result<Vec<u8>, IcedError> {
    let mut asm = CodeAssembler::new(64)?;
    asm.mov(rax, rcx)?;
    if use_rcx {
        asm.mov(rcx, rdx)?;
    }
    let mut again = asm.create_label();
    asm.set_label(&mut again)?;
    asm.clzero()?;
    asm.add(rax, step)?;
    asm.cmp(rax, if use_rcx { rcx } else { rdx })?;
    asm.jb(again)?;
    asm.pushfq()?;
    asm.pop(qword_ptr(r8))?;
    asm.mov(qword_ptr(r8 + 8), rcx)?;
    asm.ret()?;
    asm.assemble(ip)
}

/// rcx = start, rdx = inclusive limit, r8 = report, r9 = expected end.
/// Keep the final comparison flags as well as flags for the reference
/// result. Only the translated synthetic function will be called.
pub(super) fn write_back(ip: u64, high: bool, step: i32) -> Result<Vec<u8>, IcedError> {
    let mut asm = CodeAssembler::new(64)?;
    let (base, limit) = if high { (r10, r11) } else { (rax, rdx) };
    asm.mov(base, rcx)?;
    if high {
        asm.mov(limit, rdx)?;
    }
    let mut again = asm.create_label();
    asm.set_label(&mut again)?;
    asm.clwb(byte_ptr(base))?;
    asm.add(base, step)?;
    asm.cmp(base, limit)?;
    asm.jbe(again)?;
    asm.pushfq()?;
    asm.pop(qword_ptr(r8))?;
    asm.mov(qword_ptr(r8 + 8), limit)?;
    asm.cmp(r9, rdx)?;
    asm.pushfq()?;
    asm.pop(qword_ptr(r8 + 16))?;
    if high {
        asm.mov(rax, base)?;
    }
    asm.ret()?;
    asm.assemble(ip)
}
