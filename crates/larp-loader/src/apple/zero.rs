//! Rosetta cannot execute AMD's CLZERO. Recognize the same cache-line loop
//! as console_insn before the first fault, including unaligned starts. Keep
//! single instructions and unknown loops on the existing exception path.
use iced_x86::code_asm::*;
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, OpKind, Register};

#[derive(Clone, Copy)]
pub(super) struct Clear {
    limit: Register,
    end: u64,
    inside: [u64; 3],
}

impl Clear {
    pub fn decode(first: &Instruction, rest: &[u8]) -> Option<Self> {
        if first.code() != Code::Clzeroq || first.len() != 3 {
            return None;
        }
        let mut decoder = Decoder::with_ip(64, rest, first.next_ip(), DecoderOptions::NONE);
        let add = decoder.decode();
        let cmp = decoder.decode();
        let back = decoder.decode();
        if !matches!(
            add.code(),
            Code::Add_rm64_imm8 | Code::Add_rm64_imm32 | Code::Add_RAX_imm32
        ) || add.op0_register() != Register::RAX
            || add.try_immediate(1).ok() != Some(64)
            || !matches!(cmp.code(), Code::Cmp_rm64_r64 | Code::Cmp_r64_rm64)
            || cmp.op0_kind() != OpKind::Register
            || cmp.op0_register() != Register::RAX
            || cmp.op1_kind() != OpKind::Register
            || !cmp.op1_register().is_gpr64()
            || matches!(cmp.op1_register(), Register::RAX | Register::RSP)
            || !matches!(back.code(), Code::Jb_rel8_64 | Code::Jb_rel32_64)
            || back.near_branch_target() != first.ip()
        {
            return None;
        }
        Some(Self {
            limit: cmp.op1_register(),
            end: back.next_ip(),
            inside: [add.ip(), cmp.ip(), back.ip()],
        })
    }

    pub fn starts_at(self, ip: u64) -> bool {
        self.inside.contains(&ip)
    }

    pub fn len(self, ip: u64) -> usize {
        (self.end - ip) as usize
    }

    pub fn body(self, at: u64) -> Option<Vec<u8>> {
        let mut asm = CodeAssembler::new(64).ok()?;
        let mut again = asm.create_label();
        asm.push(rcx).ok()?;
        asm.set_label(&mut again).ok()?;
        asm.mov(rcx, rax).ok()?;
        asm.and(rcx, -64).ok()?;
        for offset in (0..64).step_by(8) {
            asm.mov(qword_ptr(rcx + offset), 0).ok()?;
        }
        asm.add(rax, 64).ok()?;
        if self.limit == Register::RCX {
            asm.cmp(rax, qword_ptr(rsp)).ok()?;
        } else {
            asm.add_instruction(
                Instruction::with2(Code::Cmp_rm64_r64, Register::RAX, self.limit).ok()?,
            )
            .ok()?;
        }
        asm.jb(again).ok()?;
        // The final unsigned comparison, advanced RAX and original RCX
        // are all visible to the next instruction.
        asm.pop(rcx).ok()?;
        let mut code = asm.assemble(at).ok()?;
        code.extend(super::store::branch(
            at.checked_add(code.len() as u64)?,
            self.end,
        )?);
        Some(code)
    }
}
