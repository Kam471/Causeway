//! A second, uncached translation for one over-budget mesh pipeline.
//! Inspired by WinMac 9f4adbb9. Only remove unconsumed ordinary exports.
//! No register remapping, narrowing, changes to the pixel shader or edits
//! to the original program. The caller checks the final allocation again.

use super::{Container, FourCC, HostShader, container::SigElement, signature};
use crate::native::{MeshIo, StageIo, Usage};

/// Bound table reads before using the shared signature decoder. The
/// consumer can be a generated pixel stage. A missing input table does
/// not mean an empty input table.
pub(super) fn elements(part: &[u8]) -> Option<Vec<SigElement>> {
    use crate::dxbc::u32_at;
    let n = u32_at(part, 0).ok()? as usize;
    let base = u32_at(part, 4).ok()? as usize;
    if base != 8 || n > 256 || part.len() > 65536 {
        return None;
    }
    let end = base + n * 32;
    for row in part.get(base..end)?.chunks_exact(32) {
        let name = u32_at(row, 4).ok()? as usize;
        if name < end || !part.get(name..)?.contains(&0) {
            return None;
        }
        let mask = row[24];
        if !(1..=15).contains(&mask) {
            return None;
        }
        let normalized = mask >> mask.trailing_zeros();
        if normalized & (normalized + 1) != 0 {
            return None;
        }
    }
    signature(part).ok()
}

fn required(out: &SigElement, primitive: bool, io: &MeshIo, inputs: &[SigElement]) -> bool {
    if out.kind != 0
        || out.half
        || !out.name.is_ascii()
        || out.name.is_empty()
        || out
            .name
            .get(..3)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("SV_"))
    {
        return true;
    }
    let Some(row) = out.row else { return true };
    // Keep unnamed rows. The lowerer pairs some of them with packed
    // exports and resolves others by elimination. Removing one can change
    // which slot an unrelated store targets.
    let mut named = false;
    for entry in &io.outputs {
        if (entry.param & 0x80 != 0) != primitive || u32::from(entry.row) != row {
            continue;
        }
        if entry.usage != Usage::Generic || entry.fp16 || entry.pack2 {
            return true;
        }
        named = true;
    }
    !named
        || inputs
            .iter()
            .any(|input| input.index == out.index && input.name.eq_ignore_ascii_case(&out.name))
}

/// Preserve the original type encodings, register numbers, masks and name
/// offsets, even on signatures containing both FP16 and ordinary elements.
fn retained(data: &[u8], primitive: bool, io: &MeshIo, inputs: &[SigElement]) -> Option<Vec<u8>> {
    let mut copy = data.to_vec();
    let mut count = 0u32;
    for (i, out) in elements(data)?.iter().enumerate() {
        if required(out, primitive, io, inputs) {
            let start = 8 + i * 32;
            let dest = 8 + count as usize * 32;
            copy[dest..dest + 32].copy_from_slice(&data[start..start + 32]);
            count += 1;
        }
    }
    copy[..4].copy_from_slice(&count.to_le_bytes());
    Some(copy)
}

/// Retry a translated mesh program with the actual next stage's inputs.
/// Returns only the new bytecode, and only if all other HostShader fields
/// match. A missing pixel stage denotes a depth-only draw. Replacements
/// must be excluded by the caller.
pub fn link_mesh(source: &[u8], original: &HostShader, pixel: Option<&[u8]>) -> Option<Vec<u8>> {
    let inputs = match pixel {
        Some(code) => {
            let ps = Container::parse(code).ok()?;
            let psv = ps.part(FourCC::PSV0)?.data;
            if psv.get(4 + 24) != Some(&0) {
                return None;
            }
            let inputs = elements(ps.part(FourCC::ISG1)?.data)?;
            if psv.get(4 + 28).copied().map(usize::from) != Some(inputs.len())
                || inputs.iter().any(|e| !e.name.is_ascii())
            {
                return None;
            }
            inputs
        }
        None => Vec::new(),
    };
    let c = Container::parse(source).ok()?;
    let native = super::translated_program(&c).ok()?;
    let StageIo::Ms(io) = &native.io else {
        return None;
    };
    let outputs = c.part(FourCC::OSG1)?.data;
    let vertex = retained(outputs, false, io, &inputs)?;
    let prims = c.part(FourCC::PSG1).map(|part| part.data);
    let primitive = match prims {
        Some(part) => Some(retained(part, true, io, &inputs)?),
        None => None,
    };
    if vertex == outputs && primitive.as_deref() == prims {
        return None;
    }

    // Only the two parsed signature views change. raw, the original
    // program identity and the native layout stay intact. Decline any
    // program needing a separate ray-query substitution.
    let mut view = c;
    for part in &mut view.parts {
        match part.fourcc {
            FourCC::OSG1 => part.data = &vertex,
            FourCC::PSG1 => part.data = primitive.as_deref()?,
            _ => {}
        }
    }
    let hash = blake3::hash(source).to_hex();
    super::with_program(&hash[..16], || {
        if super::sites::has_bodies(super::by_hash::hash(&view)) {
            return None;
        }
        let p = crate::spill::build(&native).ok()?;
        let mut linked = super::translate_built(&view, &native, &p).ok()?;
        let code = std::mem::replace(&mut linked.dxil, original.dxil.clone());
        (&linked == original).then_some(code)
    })
}

pub(super) mod fixture;

#[cfg(test)]
mod tests;
