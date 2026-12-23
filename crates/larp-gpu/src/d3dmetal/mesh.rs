//! D3DMetal can hang the queue on a mesh pipeline that passes the DXIL
//! validator. Estimate the output allocation of the final program at PSO
//! creation, after translation, cache lookup and any local replacement.
//!
//! Layout from the synthetic probes in WinMac 9f4adbb9, emit/mesh_size.rs
//! (D3DMetal 4 beta 3 on M4 Pro). Other drivers may pack differently.

use super::Backend;
use larp_shader::{Container, FourCC};

pub(crate) const OUTPUT_LIMIT: u32 = 32 * 1024;

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// ISG1, OSG1 and PSG1 all use 32-byte descriptors. Read only the
/// declared rows, never padding or the following string table.
fn rows(data: &[u8]) -> Option<&[[u8; 32]]> {
    let count = word(data, 0)? as usize;
    let base = word(data, 4)? as usize;
    // 32 registers of four scalar elements plus system values.
    if count > 256 || base < 8 {
        return None;
    }
    Some(data.get(base..)?.get(..count * 32)?.as_chunks::<32>().0)
}

/// Vertex expansion can add culled triangles between groups. Their
/// primitive numbers must never be observed by the pixel shader.
#[cfg(any(windows, test))]
pub(crate) fn replay_pixel(pixel: &[u8]) -> bool {
    if pixel.is_empty() {
        return true;
    }
    Container::parse(pixel)
        .ok()
        .and_then(|c| rows(c.part(FourCC::ISG1)?.data))
        .is_some_and(|rows| rows.iter().all(|row| word(row, 12) != Some(7)))
}

fn stride(elements: &[[u8; 32]]) -> Option<u32> {
    // The translator emits metadata in signature order. Position and
    // the extra clip vector are first even when their registers are not.
    let outputs = elements
        .iter()
        .filter(|e| e[20..24] != u32::MAX.to_le_bytes());
    let has = |system: u32| outputs.clone().any(|e| e[12..16] == system.to_le_bytes());
    let mut offset = 16 * (u32::from(has(1)) + u32::from(has(2)));
    for element in outputs {
        if word(element, 12)? == 1 {
            continue;
        }
        let mask = element[24];
        if !(1..=15).contains(&mask) {
            return None;
        }
        // No tail padding. A three-component member aligns to 12, not
        // 16. Two members sharing one register align independently.
        let width = mask.count_ones() * 4;
        offset = offset.next_multiple_of(width) + width;
    }
    Some(offset)
}

fn allocation(bytes: &[u8]) -> Option<u32> {
    let shader = Container::parse(bytes).ok()?;
    let psv = shader.part(FourCC::PSV0)?.data;
    let info = psv.get(4..)?.get(..word(psv, 0)? as usize)?;
    if info.get(24) != Some(&13) {
        return None;
    }
    let count = |at| u32::from(u16::from_le_bytes([info[at], info[at + 1]]));
    let (vertices, primitives) = (count(12), count(14));
    if vertices > 256 || primitives > 256 {
        return None;
    }
    let vertex = stride(rows(shader.part(FourCC::OSG1)?.data)?)?;
    let primitive = match shader.part(FourCC::PSG1) {
        Some(part) => stride(rows(part.data)?)?,
        None if info.get(30) == Some(&0) => 0,
        None => return None,
    };
    Some(vertex * vertices.next_multiple_of(4) + primitive * primitives)
}

impl Backend {
    /// A geometry program and its consuming pixel shader form a single
    /// PSO. Leave the original vertex stage and resource bindings alone.
    #[cfg(any(windows, test))]
    pub(crate) fn triangle_pair(
        self,
        vertex: &[u8],
        source: &[u8],
        pixel: &larp_shader::emit::HostShader,
        quad: bool,
    ) -> Option<(Vec<u8>, Vec<u8>)> {
        if self != Self::D3DMetal {
            return None;
        }
        let (mut gs, mut ps) =
            larp_shader::emit::triangle_weights(vertex, source, pixel, quad)?;
        self.identify_shader(&mut gs).ok()?;
        self.identify_shader(&mut ps).ok()?;
        Some((gs, ps))
    }

    fn oversized(self, setting: Option<&str>, bytes: &[u8]) -> Option<u32> {
        if self != Self::D3DMetal || setting == Some("0") {
            return None;
        }
        // Keep the existing host validation path for unknown formats.
        allocation(bytes).filter(|&size| size > OUTPUT_LIMIT)
    }

    /// This retry runs only for a PSO the guard would otherwise reject.
    /// Never pass an unmeasurable or still oversized result to D3DMetal.
    pub(crate) fn linked(
        self,
        source: &[u8],
        original: &larp_shader::emit::HostShader,
        pixel: Option<&[u8]>,
    ) -> Option<Vec<u8>> {
        let mut code = larp_shader::emit::link_mesh(source, original, pixel)?;
        let bytes = allocation(&code)?;
        if bytes > OUTPUT_LIMIT {
            return None;
        }
        self.identify_shader(&mut code).ok()?;
        #[cfg(windows)]
        tracing::debug!(bytes, "D3DMetal: linked mesh outputs fit");
        Some(code)
    }

    #[cfg(windows)]
    pub(crate) fn try_mesh_link(
        self,
        source: &[u8],
        original: &larp_shader::emit::HostShader,
        pixel: Option<&[u8]>,
    ) -> Option<Vec<u8>> {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if self != Self::D3DMetal
            || !*ENABLED.get_or_init(|| crate::portswitch::env_on("LARP_METAL_MESH_LINK"))
        {
            return None;
        }
        self.linked(source, original, pixel)
    }

    #[cfg(windows)]
    pub(crate) fn mesh_overflow(self, bytes: &[u8]) -> Option<u32> {
        static SETTING: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        if self == Self::Default {
            return None;
        }
        self.oversized(
            SETTING
                .get_or_init(|| std::env::var("LARP_METAL_MESH_GUARD").ok())
                .as_deref(),
            bytes,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangle_pair_is_metal_only_and_retains_the_original_input_programs() {
        use larp_shader::emit;
        let vs = emit::triangle_weights_vertex();
        let source = emit::mesh_weights_pixel();
        let ps = emit::translate(&source).unwrap();
        assert!(Backend::Default.triangle_pair(&vs, &source, &ps, false).is_none());
        let (gs, linked) = Backend::D3DMetal.triangle_pair(&vs, &source, &ps, false).unwrap();
        assert_ne!(gs, vs);
        assert_ne!(linked, ps.dxil);
        for code in [&gs, &linked] {
            let c = Container::parse(code).unwrap();
            assert!(c.part(FourCC::HASH).unwrap().data[4..].iter().any(|&b| b != 0));
        }
        assert_eq!(ps, emit::translate(&source).unwrap());
        assert_eq!(vs, emit::triangle_weights_vertex());
    }

    fn element(system: u32, mask: u8) -> [u8; 32] {
        let mut row = [0u8; 32];
        row[12..16].copy_from_slice(&system.to_le_bytes());
        row[24] = mask;
        row
    }

    fn signature(elements: &[[u8; 32]]) -> Vec<u8> {
        let mut data = (elements.len() as u32).to_le_bytes().to_vec();
        data.extend(8u32.to_le_bytes());
        data.extend(elements.as_flattened());
        data
    }

    #[test]
    fn replay_requires_a_known_pixel_signature_without_generated_primitive_ids() {
        assert!(replay_pixel(&[]));
        assert!(replay_pixel(&larp_shader::emit::mesh_probe_pixel()));
        assert!(!replay_pixel(&[0; 48]));
        let mut pixel = larp_shader::emit::mesh_probe_pixel();
        let input = Container::parse(&pixel)
            .unwrap()
            .part(FourCC::ISG1)
            .unwrap()
            .data;
        let at = input.as_ptr() as usize - pixel.as_ptr() as usize
            + word(input, 4).unwrap() as usize
            + 12;
        pixel[at..at + 4].copy_from_slice(&7u32.to_le_bytes());
        assert!(!replay_pixel(&pixel));
    }

    fn mesh(
        vertices: u16,
        vertex: &[[u8; 32]],
        primitives: u16,
        primitive: &[[u8; 32]],
    ) -> Vec<u8> {
        let mut psv = vec![0; 52];
        psv[..4].copy_from_slice(&48u32.to_le_bytes());
        psv[4 + 24] = 13;
        psv[4 + 12..4 + 14].copy_from_slice(&vertices.to_le_bytes());
        psv[4 + 14..4 + 16].copy_from_slice(&primitives.to_le_bytes());
        psv[4 + 30] = primitive.len() as u8;
        let mut bytes = vec![0; 44];
        bytes[..4].copy_from_slice(b"DXBC");
        bytes[28..32].copy_from_slice(&3u32.to_le_bytes());
        for (n, (tag, data)) in [
            (FourCC::PSV0, psv),
            (FourCC::OSG1, signature(vertex)),
            (FourCC::PSG1, signature(primitive)),
        ]
        .into_iter()
        .enumerate()
        {
            let offset = bytes.len() as u32;
            bytes[32 + n * 4..36 + n * 4].copy_from_slice(&offset.to_le_bytes());
            bytes.extend(tag.0);
            bytes.extend((data.len() as u32).to_le_bytes());
            bytes.extend(data);
        }
        let len = bytes.len() as u32;
        bytes[24..28].copy_from_slice(&len.to_le_bytes());
        bytes
    }

    #[test]
    fn padding_and_clip_reservation_follow_d3dmetal_probes() {
        let position = element(1, 15);
        let clip = element(2, 1);
        let cull = element(3, 1);
        let mut unallocated = element(2, 15);
        unallocated[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(stride(&[element(0, 7), position, element(0, 15)]), Some(64));
        assert_eq!(stride(&[position, element(0, 15), element(0, 7)]), Some(48));
        assert_eq!(stride(&[position, clip, clip, cull]), Some(44));
        assert_eq!(stride(&[unallocated, cull, position]), Some(20));
        assert_eq!(stride(&[position, element(0, 1), element(0, 12)]), Some(32));
        assert_eq!(
            allocation(&mesh(5, &[position], 3, &[cull])),
            Some(8 * 16 + 3 * 4)
        );
    }

    #[test]
    fn refuse_only_d3dmetal_above_the_boundary_even_if_packed_outputs_fit() {
        let mut vertex = vec![element(0, 15); 16];
        vertex[0] = element(1, 15);
        let full = mesh(128, &vertex, 128, &[]);
        assert_eq!(allocation(&full), Some(OUTPUT_LIMIT));
        assert_eq!(Backend::D3DMetal.oversized(None, &full), None);
        // Still exactly 64 floats, but three floats then one float waste
        // alignment before the next float4.
        vertex[1] = element(0, 7);
        vertex.insert(2, element(0, 8));
        let over = mesh(128, &vertex, 128, &[]);
        assert_eq!(Backend::D3DMetal.oversized(None, &over), Some(34_816));
        assert_eq!(Backend::D3DMetal.oversized(Some("0"), &over), None);
        assert_eq!(Backend::Default.oversized(Some("1"), &over), None);
    }

    #[test]
    fn oversized_mesh_is_retranslated_for_the_actual_consumer() {
        let ms = larp_shader::emit::mesh_probe_source();
        let ps = larp_shader::emit::mesh_probe_pixel();
        let original = larp_shader::emit::translate(&ms).unwrap();
        let metal = Backend::D3DMetal;
        assert_eq!(metal.oversized(None, &original.dxil), Some(38 * 1024));
        let code = metal.linked(&ms, &original, Some(&ps)).unwrap();
        assert_eq!(allocation(&code), Some(4096));
        let depth = metal.linked(&ms, &original, None).unwrap();
        assert_eq!(allocation(&depth), Some(2048));
        assert!(metal.linked(&ms, &original, Some(&[])).is_none());
    }

    #[test]
    fn malformed_or_unrelated_parts_do_not_classify_or_panic() {
        let mut bytes = mesh(128, &[element(1, 15)], 0, &[]);
        for end in 0..bytes.len() {
            assert_eq!(allocation(&bytes[..end]), None);
        }
        bytes[44 + 8 + 4 + 24] = 5;
        assert_eq!(allocation(&bytes), None);
        assert_eq!(allocation(&mesh(257, &[], 1, &[])), None);
        assert_eq!(allocation(&mesh(128, &[element(0, 0)], 0, &[])), None);
        assert_eq!(allocation(&mesh(128, &[element(0, 16)], 0, &[])), None);
        assert_eq!(rows(&[255; 8]), None);
        assert_eq!(rows(&[1, 0, 0, 0, 8, 0, 0, 0]), None);
    }
}
