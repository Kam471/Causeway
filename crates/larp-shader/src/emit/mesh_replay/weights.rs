//! Recreate pixel inputs for one triangle-list pipeline without native
//! SV_Barycentrics or attributeAtVertex. The vertex producer emits unit
//! basis vectors for the rasterizer to interpolate, and flat copies of
//! any particular corner data the pixel program reads. Neither translation
//! belongs in the ordinary per-shader cache.
use super::*;
use crate::dxbc::{Container, FourCC};
use crate::emit::{mesh_link, shader::flags};

const SEMANTIC: &str = "CAUSEWAY_TRIANGLE";
const MAX_ROWS: u32 = 32;

#[derive(Clone)]
pub(super) enum Source {
    Basis { screen: bool },
    Corner { input: SigElement, corner: u8 },
}

#[derive(Clone)]
pub(super) struct Extra {
    pub target: SigElement,
    pub source: Source,
}

struct Request {
    next: u32,
    // Pixel input index, original attribute index, triangle corner.
    pulls: Vec<(usize, usize, u8)>,
    outputs: Option<Vec<Extra>>,
}

thread_local! {
    static PIXEL: RefCell<Option<Request>> = const { RefCell::new(None) };
}

struct End;
impl Drop for End {
    fn drop(&mut self) {
        PIXEL.take();
    }
}

/// Add extra registers after the producer's last row. Never change an
/// existing assignment, guess through a malformed signature or reuse an
/// existing semantic name.
fn reserve(next: &mut u32, elements: &[SigElement]) -> Option<()> {
    for el in elements {
        if el.name.eq_ignore_ascii_case(SEMANTIC) {
            return None;
        }
        if let Some(row) = el.row {
            if row >= MAX_ROWS {
                return None;
            }
            *next = (*next).max(row + 1);
        }
    }
    Some(())
}

fn first_free(producer: &[u8]) -> Option<u32> {
    let c = Container::parse(producer).ok()?;
    let mut next = 0;
    reserve(&mut next, &mesh_link::elements(c.part(FourCC::OSG1)?.data)?)?;
    if let Some(part) = c.part(FourCC::PSG1) {
        reserve(&mut next, &mesh_link::elements(part.data)?)?;
    }
    Some(next)
}

/// Used only while recompiling this specific pixel program. The requests
/// for x, y, z and w share one flat interpolant per corner and attribute.
/// Keep the original input even if unused to preserve all original IDs.
pub(in crate::emit) fn corner_input(s: &mut Shader, id: usize, corner: u8) -> Option<usize> {
    PIXEL.with_borrow_mut(|request| {
        let request = request.as_mut()?;
        if let Some(&(slot, _, _)) = request
            .pulls
            .iter()
            .find(|&&(_, original, k)| original == id && k == corner)
        {
            return Some(slot);
        }
        let original = &s.inputs[id];
        let slot = s.inputs.len();
        // The slot receives its unique name, index and final row after
        // all ordinary inputs are known. Read raw 32-bit lanes without
        // interpolating or converting packed integer payloads.
        s.inputs.push(SigElement {
            name: String::new(),
            index: 0,
            row: None,
            kind: 0,
            interp: 1,
            col: 0,
            cols: original.cols,
            comp: 5,
            usage: 0,
            half: false,
        });
        request.pulls.push((slot, id, corner));
        Some(slot)
    })
}

/// Use the same perspective interpolator for both kinds of weight.
/// For screen-linear weights the vertex stage sends W times its unit
/// vector. After interpolation this gives lambda / sum(lambda / W).
/// Normalizing the three components cancels the common factor, including
/// on clipped triangles and at centroid or sample locations. A direct
/// noperspective varying lost one edge in a mixed-mode Wine readback.
pub(in crate::emit) fn screen_weight(s: &mut Shader, id: usize, channel: u8) -> Option<V> {
    if !matches!(s.inputs[id].interp, 4 | 5 | 7) || !PIXEL.with_borrow(Option::is_some) {
        return None;
    }
    s.inputs[id].usage = 7;
    let b = s.entry;
    let components = [0, 1, 2].map(|col| {
        let args = [
            s.m.i32(id as u32),
            s.m.i32(0),
            s.m.i8(col),
            s.m.undef(s.t.i32),
        ];
        s.op(b, "loadInput.f32", Attr::ReadNone, s.t.f32, 4, &args)
    });
    let xy = s.m.bin(b, Bin::Add, components[0], components[1]);
    let total = s.m.bin(b, Bin::Add, xy, components[2]);
    let weight =
        s.m.bin(b, Bin::SDiv, components[usize::from(channel)], total);
    Some(s.m.cast(b, Cast::Bitcast, weight, s.t.i32))
}

/// Called after lowering. All ordinary barycentric reads are loadInput
/// instructions. Preserve their IDs, component numbers and sample placement.
pub(in crate::emit) fn finish_pixel(s: &mut Shader) -> Option<()> {
    if !s.pixel {
        return Some(());
    }
    PIXEL.with_borrow_mut(|state| {
        let Some(request) = state.as_mut() else {
            return Some(());
        };
        reserve(&mut request.next, &s.inputs)?;
        let mut extra = Vec::new();
        for id in 0..s.inputs.len() {
            let el = &s.inputs[id];
            let source = if el.kind == 28 {
                if el.col != 0
                    || el.cols != 3
                    || el.comp != 9
                    || el.half
                    || !(2..=7).contains(&el.interp)
                {
                    return None;
                }
                Source::Basis {
                    screen: matches!(el.interp, 4 | 5 | 7),
                }
            } else if let Some(&(_, original, k)) =
                request.pulls.iter().find(|&&(slot, _, _)| slot == id)
            {
                let input = &s.inputs[original];
                if input.kind != 0
                    || input.interp != 1
                    || input.half
                    || input.row.is_none()
                    || !matches!(input.comp, 4 | 5 | 9)
                    || k > 2
                    || el.usage == 0
                {
                    return None;
                }
                Source::Corner {
                    input: input.clone(),
                    corner: k,
                }
            } else {
                continue;
            };
            if request.next >= MAX_ROWS {
                return None;
            }
            let target = &mut s.inputs[id];
            if let Source::Basis { screen: true } = source {
                target.interp = match target.interp {
                    4 => 2,
                    5 => 3,
                    7 => 6,
                    _ => return None,
                };
            }
            target.kind = 0;
            target.name = SEMANTIC.to_owned();
            target.index = extra.len() as u32;
            target.row = Some(request.next);
            request.next += 1;
            extra.push(Extra {
                target: target.clone(),
                source,
            });
        }
        if extra.is_empty() || request.outputs.is_some() {
            return None;
        }
        request.outputs = Some(extra);
        // No attributeAtVertex instruction was emitted during this request,
        // and all original kind-28 elements now use ordinary interpolants.
        s.flags &= !flags::BARYCENTRICS;
        Some(())
    })
}

pub(super) fn outputs() -> Option<Vec<Extra>> {
    PIXEL.with_borrow(|r| match r {
        Some(r) => r.outputs.clone(),
        None => Some(Vec::new()),
    })
}

/// Both sources are original GFX10 containers. Compare the newly lowered
/// programs to their original binding plans before the caller creates a PSO.
pub fn mesh_replay_weights(
    source: &[u8],
    original: &HostShader,
    pixel_source: &[u8],
    pixel: &HostShader,
    quad: bool,
) -> Option<(MeshReplay, Vec<u8>)> {
    with_pixel(&original.dxil, pixel_source, pixel, quad, |_| {
        mesh_replay(source, original)
    })
}

pub(super) fn with_pixel<T>(
    producer: &[u8],
    pixel_source: &[u8],
    pixel: &HostShader,
    quad: bool,
    make: impl FnOnce(&[u8]) -> Option<T>,
) -> Option<(T, Vec<u8>)> {
    if pixel.stage != HwStage::Ps || requested() || PIXEL.with_borrow(Option::is_some) {
        return None;
    }
    let next = first_free(producer)?;
    PIXEL.set(Some(Request {
        next,
        pulls: Vec::new(),
        outputs: None,
    }));
    let _reset = End;
    let mut translated = if quad {
        crate::emit::translate_quad_masked(pixel_source)
    } else {
        crate::emit::translate(pixel_source)
    }
    .ok()?;
    let bytes = std::mem::replace(&mut translated.dxil, pixel.dxil.clone());
    if &translated != pixel || outputs()?.is_empty() {
        return None;
    }
    Some((make(&bytes)?, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::{
        mesh_link::fixture::weights_pixel, mesh_weights_source, translate, validator::Validator,
    };

    fn requires_weights(code: &[u8]) -> bool {
        let c = Container::parse(code).unwrap();
        c.part(FourCC::SFI0).unwrap().data[2] & 2 != 0
    }

    #[test]
    fn all_triangle_weight_modes_and_explicit_corners_validate_without_native_support() {
        let source = mesh_weights_source();
        let mesh = translate(&source).unwrap();
        let plain = mesh_replay(&source, &mesh).unwrap();
        let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
        for (bit, interpolation) in [(0, 6), (1, 2), (2, 3), (4, 6), (5, 2), (6, 3)] {
            for corners in [false, true] {
                let ps = weights_pixel(bit, corners);
                let pixel = translate(&ps).unwrap();
                assert!(requires_weights(&pixel.dxil));
                let (mut pair, mut bytes) = mesh_replay_weights(&source, &mesh, &ps, &pixel, false)
                    .expect("replay triangle inputs");
                assert!(!requires_weights(&bytes));
                assert_eq!(pair.compute, plain.compute);
                assert_ne!(pair.vertex, plain.vertex);
                assert_eq!(pair.group_bytes, plain.group_bytes);
                assert_eq!(pair.corners, plain.corners);
                if let Some(v) = &mut validator {
                    v.validate(&mut pair.vertex)
                        .expect("valid per-corner vertex shader");
                    v.validate(&mut bytes)
                        .expect("valid interpolated pixel shader");
                }
                let vertex = Container::parse(&pair.vertex).unwrap();
                let modified = Container::parse(&bytes).unwrap();
                let vs = mesh_link::elements(vertex.part(FourCC::OSG1).unwrap().data).unwrap();
                let inputs =
                    mesh_link::elements(modified.part(FourCC::ISG1).unwrap().data).unwrap();
                let extra: Vec<_> = inputs.iter().filter(|i| i.name == SEMANTIC).collect();
                assert_eq!(extra.len(), if corners { 4 } else { 1 });
                assert!(inputs.iter().all(|i| i.kind != 28));
                let modes =
                    crate::emit::psv_interps(modified.part(FourCC::PSV0).unwrap().data, true)
                        .unwrap();
                for input in extra {
                    let out = vs
                        .iter()
                        .find(|o| o.name == SEMANTIC && o.index == input.index)
                        .unwrap();
                    assert_eq!(
                        (input.row, input.cols, input.comp),
                        (out.row, out.cols, out.comp)
                    );
                    let expected = if input.comp == 9 { interpolation } else { 1 };
                    assert_eq!(
                        modes.get(&(true, input.row.unwrap(), input.col, 0)),
                        Some(&expected)
                    );
                }
                assert_eq!(pixel, translate(&ps).unwrap());
                assert_eq!(mesh_replay(&source, &mesh).unwrap(), plain);
            }
        }
    }

    #[test]
    fn mixed_weights_use_separate_inputs_and_preserve_all_three_screen_components() {
        let source = mesh_weights_source();
        let mesh = translate(&source).unwrap();
        let ps = crate::emit::mesh_weights_pixel();
        let native = translate(&ps).unwrap();
        let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
        for masked in [false, true] {
            let pixel = if masked {
                crate::emit::translate_quad_masked(&ps).unwrap()
            } else {
                native.clone()
            };
            let (mut pair, mut bytes) =
                mesh_replay_weights(&source, &mesh, &ps, &pixel, masked).unwrap();
            if let Some(v) = &mut validator {
                v.validate(&mut pair.vertex).unwrap();
                v.validate(&mut bytes).unwrap();
            }
            let modified = Container::parse(&bytes).unwrap();
            // The signature parser initializes usage to zero before
            // lowering. Read the final DXIL input masks directly.
            let part = modified.part(FourCC::ISG1).unwrap().data;
            let inputs = mesh_link::elements(part).unwrap();
            let weights: Vec<_> = inputs
                .iter()
                .zip(part[8..].chunks_exact(32))
                .filter(|(e, _)| e.name == SEMANTIC && e.comp == 9)
                .map(|(e, bytes)| (e.row, bytes[25]))
                .collect();
            assert_eq!(weights.len(), 2);
            assert_ne!(weights[0].0, weights[1].0);
            assert_eq!(weights[0].1, 7);
            assert_eq!(weights[1].1, 6);
            assert!(!requires_weights(&bytes));
            assert_eq!(native, translate(&ps).unwrap());
        }
    }

    #[test]
    fn weights_reject_semantic_collisions_exhaustion_and_changed_bindings() {
        let mut e = SigElement {
            name: SEMANTIC.to_lowercase(),
            index: 0,
            kind: 0,
            comp: 9,
            interp: 2,
            row: Some(1),
            col: 0,
            cols: 4,
            half: false,
            usage: 15,
        };
        let mut next = 0;
        assert!(reserve(&mut next, &[e.clone()]).is_none());
        e.name = "COLOR".into();
        e.row = Some(u32::MAX);
        assert!(reserve(&mut next, &[e.clone()]).is_none());
        e.row = Some(31);
        assert!(reserve(&mut next, &[e]).is_some());
        assert_eq!(next, MAX_ROWS);
        let source = mesh_weights_source();
        let mesh = translate(&source).unwrap();
        let ps = weights_pixel(1, true);
        let mut full = mesh.clone();
        let sig = crate::emit::container::signature(
            &[SigElement {
                name: "COLOR".into(),
                index: 1,
                kind: 0,
                comp: 9,
                interp: 2,
                row: Some(31),
                col: 0,
                cols: 4,
                usage: 15,
                half: false,
            }],
            false,
        );
        full.dxil = crate::emit::container::build(&[(b"OSG1", &sig)]);
        assert_eq!(first_free(&full.dxil), Some(32));
        let pixel = translate(&ps).unwrap();
        assert!(mesh_replay_weights(&source, &full, &ps, &pixel, false).is_none());
        let mut pixel = translate(&ps).unwrap();
        pixel.root_srvs.push(170);
        assert!(mesh_replay_weights(&source, &mesh, &ps, &pixel, false).is_none());
        let pixel = translate(&ps).unwrap();
        assert!(mesh_replay_weights(&source, &mesh, &[], &pixel, false).is_none());
        assert!(mesh_replay_weights(&source, &mesh, &ps, &pixel, false).is_some());
        assert!(requires_weights(&translate(&ps).unwrap().dxil));
    }
}
