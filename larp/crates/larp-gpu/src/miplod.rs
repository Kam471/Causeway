//! A texture LOD bias added to the samplers the title makes (the F10
//! menu's TEXTURE LOD BIAS row, `LARP_MENU_LOD_BIAS=0` leaves the row out).
//!
//! Off: the title's own bias, the descriptors untouched. `auto`: NVIDIA's
//! advice for DLSS (Programming Guide 3.5, `DlssMipLevelBias = NativeBias
//! + log2(render width / display width) - 1.0`), only while DLSS answers.
//! `auto-soft`: `log2(render / display)` only (the guide's bound when
//! `auto` flickers; Intel's XeSS formula). A number (`-1.5`, `0.5`): that
//! offset. The offset is added to the title's own bias and the sum kept
//! inside D3D12's range.
//!
//! Samplers kept as the title made them: comparison samplers, minimum and
//! maximum reduction samplers, point samplers, and samplers whose LOD range
//! is flat (no mip filter, or `MinLOD >= MaxLOD`).
//!
//! Live: the bias is read at each sampler made, so the row acts on the
//! samplers made from then on; descriptors already written keep theirs
//! (full effect at the next start). Static samplers in root signatures are
//! not touched, as in Darner.
//!
//! Ported from Darner's `DARNER_MIP_BIAS` (GPL-3.0),
//! `darner-gpu/src/mip_bias.rs`, with the menu row in `larp-hle`
//! `settings/layer.rs`.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

/// The largest offset, the D3D12 range's size (`-16` to `16`).
const MAX_OFFSET: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Off,
    Auto,
    AutoSoft,
    Offset(f32),
}

/// A mode as one word for the atomic: the tag above, the offset's bits
/// below.
fn pack(mode: Mode) -> u64 {
    match mode {
        Mode::Off => 0,
        Mode::Auto => 1 << 32,
        Mode::AutoSoft => 2 << 32,
        Mode::Offset(v) => 3 << 32 | u64::from(v.clamp(-MAX_OFFSET, MAX_OFFSET).to_bits()),
    }
}

/// The mode packed by [`pack`].
fn unpack(word: u64) -> Mode {
    match word >> 32 {
        1 => Mode::Auto,
        2 => Mode::AutoSoft,
        3 => Mode::Offset(f32::from_bits(word as u32)),
        _ => Mode::Off,
    }
}

static MODE: AtomicU64 = AtomicU64::new(0);

/// The mode now (one atomic load).
fn mode() -> Mode {
    unpack(MODE.load(Relaxed))
}

/// The menu's row asks for `mode`; samplers made from now on take it.
pub fn ask(mode: Mode) {
    if unpack(MODE.swap(pack(mode), Relaxed)) != mode {
        tracing::info!("texture LOD bias: {} (samplers made from now on; full effect at the next start)", describe(mode));
    }
}

fn describe(mode: Mode) -> String {
    match mode {
        Mode::Off => "off, the title's own bias".to_owned(),
        Mode::Auto => "auto, log2(render/output) - 1 while DLSS is on".to_owned(),
        Mode::AutoSoft => "auto-soft, log2(render/output) while DLSS is on".to_owned(),
        Mode::Offset(v) => format!("offset {v:+.3}"),
    }
}

/// The menu's line for the row: the mode and how far it reaches.
pub fn status() -> String {
    match mode() {
        Mode::Off => String::new(),
        m => format!(
            "{}. Samplers made from now on; those already made keep the title's bias.",
            describe(m)
        ),
    }
}

/// The offset `mode` adds, given the render size over the display's
/// (`None`: DLSS does not answer, so the automatic modes add nothing).
/// Always finite. Pure.
fn offset(mode: Mode, ratio: Option<f32>) -> f32 {
    let log = ratio
        .filter(|r| r.is_finite() && *r > 0.0)
        .map(f32::log2);
    let v = match mode {
        Mode::Off => 0.0,
        // The automatic modes need DLSS's render size; without it they add
        // nothing, as NVIDIA's advice has them.
        Mode::Auto => log.map_or(0.0, |l| l - 1.0),
        Mode::AutoSoft => log.unwrap_or(0.0),
        Mode::Offset(v) => v,
    };
    if v.is_finite() { v.clamp(-MAX_OFFSET, MAX_OFFSET) } else { 0.0 }
}

/// Whether the bias leaves the sampler alone: a reduction sampler
/// (comparison, minimum or maximum), a comparison function, point
/// filtering, or a LOD range with no mip in it. `filter` is the host's
/// `D3D12_FILTER` bits: mip at 0, magnification at 2, minification at 4 and
/// the reduction type at 7. Pure.
fn kept(filter: u32, compare: u32, min_lod: f32, max_lod: f32) -> bool {
    let reduction = (filter >> 7) & 0x3;
    let point = filter & 0x3C == 0;
    let flat = min_lod >= max_lod;
    reduction != 0 || compare > 1 || point || flat
}

/// The bias `mode` gives a sampler made with these fields, or `None` to
/// keep the title's own: none for a sampler [`kept`], or an offset of zero.
/// Pure.
fn biased(
    mode: Mode,
    ratio: Option<f32>,
    bias: f32,
    filter: u32,
    compare: u32,
    min_lod: f32,
    max_lod: f32,
) -> Option<f32> {
    if mode == Mode::Off || kept(filter, compare, min_lod, max_lod) {
        return None;
    }
    let add = offset(mode, ratio);
    (add != 0.0).then(|| (bias + add).clamp(-MAX_OFFSET, MAX_OFFSET))
}

/// Adds the bias now asked for to a sampler the title is making, in place.
pub(crate) fn adjust(desc: &mut D3D12_SAMPLER_DESC) {
    let mode = mode();
    if mode == Mode::Off {
        return;
    }
    let Some(bias) = biased(
        mode,
        crate::dlss::render_fraction(),
        desc.MipLODBias,
        desc.Filter.0 as u32,
        desc.ComparisonFunc.0 as u32,
        desc.MinLOD,
        desc.MaxLOD,
    ) else {
        return;
    };
    desc.MipLODBias = bias;
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINEAR: u32 = D3D12_FILTER_MIN_MAG_MIP_LINEAR.0 as u32;

    #[test]
    fn the_automatic_modes_follow_the_render_size() {
        // 720 to 1080, 1440, 2160, as Darner's comment has them.
        let ratio = Some(1.0 / 3.0);
        assert!((offset(Mode::Auto, ratio) - (-1.0 + (1.0f32 / 3.0).log2())).abs() < 1e-5);
        assert!((offset(Mode::AutoSoft, ratio) - (1.0f32 / 3.0).log2()).abs() < 1e-5);
        assert_eq!(offset(Mode::Auto, Some(0.5)), -2.0);
        assert_eq!(offset(Mode::AutoSoft, Some(1.0)), 0.0);
        // No DLSS: nothing.
        assert_eq!(offset(Mode::Auto, None), 0.0);
        assert_eq!(offset(Mode::AutoSoft, None), 0.0);
        // A number is itself, inside D3D12's range.
        assert_eq!(offset(Mode::Offset(-1.25), None), -1.25);
        assert_eq!(offset(Mode::Offset(40.0), None), MAX_OFFSET);
    }

    #[test]
    fn samplers_the_title_wants_as_they_are_are_kept() {
        // A comparison sampler, a minimum reduction, point filtering and a
        // flat LOD range.
        assert!(kept(0x90, 1, 0.0, 10.0), "a comparison reduction");
        assert!(kept(0x100, 1, 0.0, 10.0), "a minimum reduction");
        assert!(kept(0x00, 1, 0.0, 10.0), "point filtering");
        assert!(kept(LINEAR, 3, 0.0, 10.0), "a comparison function");
        assert!(kept(LINEAR, 1, 4.0, 4.0), "a flat LOD range");
        assert!(!kept(LINEAR, 1, 0.0, 10.0), "a plain linear sampler");
    }

    #[test]
    fn the_bias_is_added_and_kept_inside_the_range() {
        assert_eq!(biased(Mode::Offset(-1.0), None, 0.5, LINEAR, 1, 0.0, 10.0), Some(-0.5));
        assert_eq!(biased(Mode::Offset(-1.0), None, 16.0, LINEAR, 1, 0.0, 10.0), Some(15.0));
        assert_eq!(biased(Mode::Offset(-30.0), None, 0.0, LINEAR, 1, 0.0, 10.0), Some(-16.0));
        // Off, a kept sampler, or nothing to add: the title's own bias.
        assert_eq!(biased(Mode::Off, None, 1.0, LINEAR, 1, 0.0, 10.0), None);
        assert_eq!(biased(Mode::Offset(-1.0), None, 1.0, LINEAR, 1, 2.0, 2.0), None);
        assert_eq!(biased(Mode::Auto, None, 1.0, LINEAR, 1, 0.0, 10.0), None);
    }
}
