//! D3DMetal compatibility probes using the layer's DXIL writer.
use super::bitcode::{Attr, Term, V};
use super::shader::Shader;

mod atomic;
mod umax;
mod offsets;
mod gather;
pub use gather::{gather_cases, gather_programs, metal_gather, GatherCase};
pub(in crate::emit) use gather::{exact_gather, gather_first};
pub use offsets::{gradient_programs, metal_gradients, metal_sample_offsets, offset_comparisons, offset_programs};
pub(crate) use offsets::diagnostic_gradients;
pub(super) use offsets::{gradients, offset_sample, standalone_quad};
mod lighting;
pub use lighting::lighting_program;
mod depth;
pub use depth::depth_program;
mod volume;
/// The low two bits of the per-slot raw offset are free because all
/// offsets are multiples of four. A table's inline byte offset is also
/// aligned. Neither word can be confused with SHIFT_STRUCTURE (0x80).
pub const RGB32_KIND: u32 = 3;
pub const RGB32_BIAS: u32 = 12;
pub const RGB32_FLOAT: u32 = 1;
pub const RGB32_UINT: u32 = 2;
pub const RGB32_SINT: u32 = 3;
/// Preserve bit 7 for SHIFT_STRUCTURE. The other 27 bits carry
/// count - 1, so padding in the driver never becomes a valid record.
pub fn rgb32_meta(count: u32, bias: u32) -> Option<u32> {
    if !(1..=1 << 27).contains(&count) || bias & !RGB32_BIAS != 0 {
        return None;
    }
    let value = count - 1;
    Some(((value & !7) << 5) | ((value & 7) << 4) | bias)
}

mod rgb_probe;
pub use rgb_probe::rgb32_program;
pub(super) fn rgb32_lowering() -> bool {
    rgb_probe::OVERRIDE.get().unwrap_or_else(metal_rgb32)
}

/// One decision for both descriptor creation and shader translation.
pub fn metal_rgb32() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        selected(
            super::on_wine(),
            std::env::var("LARP_D3DMETAL").ok().as_deref(),
            std::env::var("LARP_METAL_RGB32").ok().as_deref(),
        )
    })
}

pub use volume::volume_program;
pub(super) mod ray;
pub use ray::{ray_copy_program, ray_instances_program};
pub(super) mod locks;
pub use atomic::{image_atomic_probe, image_atomic_umax_probe};
pub use locks::{LOCK_BYTES, metal_lock_slot};

/// Selected by the actual host device before the first translation, even
/// during offline precompilation. Windows and other Wine profiles never
/// enable this. Reading here avoids changing the process environment while
/// worker threads are running.
static SOFTWARE_BVH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn enable_metal_software_bvh() {
    SOFTWARE_BVH.store(true, std::sync::atomic::Ordering::Release);
}

pub fn metal_software_bvh() -> bool {
    SOFTWARE_BVH.load(std::sync::atomic::Ordering::Acquire)
}

/// A writable view already selects a single mip. D3DMetal can return a
/// zero size when the nominally unused level operand is undefined.
/// See WinMac 9f4adbb9, docs/macos.md, "Size queries on writable images".
fn selected(wine: bool, profile: Option<&str>, setting: Option<&str>) -> bool {
    wine && profile.map(str::trim) == Some("1")
        && !setting.is_some_and(|v| v.trim() == "0" || v.trim().eq_ignore_ascii_case("off"))
}

pub fn metal_uav_size() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        selected(
            super::on_wine(),
            std::env::var("LARP_D3DMETAL").ok().as_deref(),
            std::env::var("LARP_METAL_UAV_SIZE").ok().as_deref(),
        )
    })
}

#[cfg(test)]
thread_local! {
    // Exercise both forms of the actual GFX10 lowering without changing
    // process-wide switches or relying on the host to run Wine.
    static TEST_UMAX: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static TEST_LOCKS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
mod translation;

pub fn metal_atomic_locks() -> bool {
    #[cfg(test)]
    if let Some(locked) = TEST_LOCKS.get() {
        return locked;
    }
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        selected(
            super::on_wine(),
            std::env::var("LARP_D3DMETAL").ok().as_deref(),
            std::env::var("LARP_METAL_ATOMIC_LOCKS").ok().as_deref(),
        )
    })
}

/// Used only by emulated image atomics and their standalone checks.
/// Keep the original vote available for a direct comparison.
pub fn metal_lock_ballot() -> bool {
    super::port_on!("LARP_METAL_LOCK_BALLOT")
}

/// Only active with the emulated image path and ballot-based retry.
/// Opt in because distinct pixels incur extra shuffles without saving locks.
pub fn metal_atomic_umax() -> bool {
    #[cfg(test)]
    if let Some(fold) = TEST_UMAX.get() {
        return fold && metal_atomic_locks();
    }
    static ASKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    metal_atomic_locks()
        && metal_lock_ballot()
        && *ASKED.get_or_init(|| std::env::var("LARP_METAL_ATOMIC_UMAX").as_deref() == Ok("1"))
}

/// Included by shader_cache::build only for the translated Metal variant.
/// Bump this tag when the corresponding lowering changes.
pub fn metal_cache_tag() -> &'static [u8] {
    cache_tag(metal_uav_size(), metal_atomic_locks(), metal_lock_ballot())
}

fn cache_tag(size: bool, locked: bool, ballot: bool) -> &'static [u8] {
    match (size, locked, ballot) {
        (false, false, _) => b"",
        (true, false, _) => b"metal-uav-size-v1\0",
        (false, true, false) => b"metal-atomic-locks-v3\0",
        (true, true, false) => b"metal-uav-size-v1\0metal-atomic-locks-v3\0",
        (false, true, true) => b"metal-atomic-locks-v4\0",
        (true, true, true) => b"metal-uav-size-v1\0metal-atomic-locks-v4\0",
    }
}

pub(super) fn view_level(s: &mut Shader, mip: V, uav: bool, enabled: bool) -> V {
    if uav && enabled { s.m.i32(0) } else { mip }
}

/// Report the dimensions of four writable 2D mip views at slots 0..4
/// through a raw buffer at u0 in the root descriptor space.
pub fn image_dimensions_probe(level_zero: bool) -> Vec<u8> {
    let mut s = Shader::new(false);
    s.threads = Some([1, 1, 1]);
    let block = s.entry;
    let result = s.root_uav_handle(0);
    let undef = s.m.undef(s.t.i32);
    let mip = view_level(&mut s, undef, true, level_zero);
    let dims = s.m.named_struct("dx.types.Dimensions", vec![s.t.i32; 4]);
    let pair = s.m.i8(3);
    let alignment = s.m.i32(4);
    for slot in 0..4 {
        let index = s.m.i32(slot);
        let texture = s.heap_handle(block, index, false, false, (2 | 0x1000, 0x409));
        let size = s.op(
            block,
            "getDimensions",
            Attr::ReadOnly,
            dims,
            72,
            &[texture, mip],
        );
        let width = s.m.extract(block, size, 0);
        let height = s.m.extract(block, size, 1);
        let offset = s.m.i32(8 * slot);
        s.op(
            block,
            "rawBufferStore.i32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[
                result, offset, undef, width, height, undef, undef, pair, alignment,
            ],
        );
    }
    s.m.terminate(block, Term::Ret);
    s.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enable_the_size_fix_only_for_the_selected_wine_profile() {
        for value in [None, Some("1"), Some("on")] {
            assert!(selected(true, Some(" 1 "), value));
            assert!(!selected(false, Some("1"), value));
            assert!(!selected(true, None, value));
            assert!(!selected(true, Some("0"), value));
        }
        for value in ["0", "OFF", " off "] {
            assert!(!selected(true, Some("1"), Some(value)));
        }
        assert_eq!(
            metal_cache_tag().is_empty(),
            !(metal_uav_size() || metal_atomic_locks())
        );
        let keys = [
            cache_tag(false, false, false),
            cache_tag(false, true, false),
            cache_tag(true, false, false),
            cache_tag(true, true, false),
            cache_tag(false, true, true),
            cache_tag(true, true, true),
        ];
        assert_eq!(keys[0], b"");
        assert_eq!(keys[0], cache_tag(false, false, true));
        assert_eq!(keys[1], b"metal-atomic-locks-v3\0");
        assert_eq!(keys[2], cache_tag(true, false, true));
        assert_eq!(keys[2], b"metal-uav-size-v1\0");
        assert_eq!(
            keys.into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            6
        );
    }

    #[test]
    fn writable_view_uses_zero_but_read_only_mips_keep_their_operand() {
        let mut s = Shader::new(false);
        let level = s.m.i32(3);
        let zero = s.m.i32(0);
        let undef = s.m.undef(s.t.i32);
        assert_eq!(view_level(&mut s, level, false, true), level);
        assert_eq!(view_level(&mut s, undef, true, false), undef);
        assert_eq!(view_level(&mut s, undef, true, true), zero);
        let ordinary = image_dimensions_probe(false);
        let metal = image_dimensions_probe(true);
        assert_ne!(ordinary, metal);
        for mut code in [ordinary, metal] {
            assert!(crate::Container::parse(&code).is_ok());
            use super::super::validator::Validator;
            if let Ok(mut validator) = Validator::load(Validator::default_path().as_deref()) {
                validator.validate(&mut code).expect("dimensions DXIL");
            }
        }
    }
}
