//! Recognize complete cache-line loops with a single entry. Rosetta
//! cannot execute AMD CLZERO, and CLWB can raise an exception on each
//! visit (WinMac 9f4adbb9). Keep unknown loops on the usual fault path.
use iced_x86::code_asm::*;
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, OpKind, Register};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Operation {
    Clear,
    WriteBack,
}

#[derive(Clone, Copy)]
pub(super) struct CacheLoop {
    pub operation: Operation,
    base: Register,
    limit: Register,
    end: u64,
    inside: [u64; 3],
}

impl CacheLoop {
    pub fn decode(first: &Instruction, rest: &[u8]) -> Option<Self> {
        let (operation, base) = match first.code() {
            Code::Clzeroq if first.len() == 3 => (Operation::Clear, Register::RAX),
            Code::Clwb_m8
                if first.op0_kind() == OpKind::Memory
                    && first.memory_base().is_gpr64()
                    && first.memory_base() != Register::RSP
                    && first.memory_index() == Register::None
                    && first.memory_displacement64() == 0
                    && !first.has_segment_prefix()
                    && !first.has_rep_prefix()
                    && !first.has_repne_prefix() =>
            {
                (Operation::WriteBack, first.memory_base())
            }
            _ => return None,
        };
        let mut decoder = Decoder::with_ip(64, rest, first.next_ip(), DecoderOptions::NONE);
        let add = decoder.decode();
        let cmp = decoder.decode();
        let back = decoder.decode();
        if !matches!(
            add.code(),
            Code::Add_rm64_imm8 | Code::Add_rm64_imm32 | Code::Add_RAX_imm32
        ) || add.op0_register() != base
            || add.try_immediate(1).ok() != Some(64)
            || !matches!(cmp.code(), Code::Cmp_rm64_r64 | Code::Cmp_r64_rm64)
            || cmp.op0_kind() != OpKind::Register
            || cmp.op0_register() != base
            || cmp.op1_kind() != OpKind::Register
            || !cmp.op1_register().is_gpr64()
            || cmp.op1_register() == base
            || cmp.op1_register() == Register::RSP
            || !matches!(
                (operation, back.code()),
                (Operation::Clear, Code::Jb_rel8_64 | Code::Jb_rel32_64)
                    | (Operation::WriteBack, Code::Jbe_rel8_64 | Code::Jbe_rel32_64)
            )
            || back.near_branch_target() != first.ip()
        {
            return None;
        }
        Some(Self {
            operation,
            base,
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
        match self.operation {
            Operation::Clear => self.clear(&mut asm)?,
            Operation::WriteBack => self.write_back(&mut asm)?,
        }
        let mut code = asm.assemble(at).ok()?;
        code.extend(super::store::branch(
            at.checked_add(code.len() as u64)?,
            self.end,
        )?);
        Some(code)
    }

    fn clear(self, asm: &mut CodeAssembler) -> Option<()> {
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
        Some(())
    }

    /// CLWB is a hint on coherent guest memory, as on the existing
    /// exception path. The original loop executes at least once and exits
    /// with base > limit. Preserve the low six address bits, both inputs
    /// except the incremented base, and all flags from the final CMP.
    /// No scratch register, data access or stack space is needed.
    fn write_back(self, asm: &mut CodeAssembler) -> Option<()> {
        let add = Instruction::with2(Code::Add_rm64_imm8, self.base, 64i32).ok()?;
        let cmp = Instruction::with2(Code::Cmp_rm64_r64, self.base, self.limit).ok()?;
        let xor = Instruction::with2(Code::Xor_rm64_r64, self.base, self.limit).ok()?;
        let mask = Instruction::with2(Code::And_rm64_imm8, self.base, 63i32).ok()?;
        let mut next = asm.create_label();
        let mut done = asm.create_label();
        asm.set_label(&mut next).ok()?;
        asm.add_instruction(add).ok()?;
        asm.add_instruction(cmp).ok()?;
        asm.ja(done).ok()?;

        // Jump to the address in the last cache line with the same
        // offset: limit ^ ((base ^ limit) & 63). If it is still in
        // range, one more ADD finishes, including a wrap as in the guest.
        asm.add_instruction(xor).ok()?;
        asm.add_instruction(mask).ok()?;
        asm.add_instruction(xor).ok()?;
        asm.add_instruction(cmp).ok()?;
        asm.jbe(next).ok()?;
        asm.set_label(&mut done).ok()?;
        asm.nop().ok()?;
        Some(())
    }
}
