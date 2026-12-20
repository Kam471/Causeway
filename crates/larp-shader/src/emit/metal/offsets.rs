//! D3DMetal offset samples share the normal sample paths. Keep the offset
//! in the address registers, including the full dword ahead of f16 pairs.
//! The offset applies at the selected mip, after taking derivatives.
use std::cell::Cell;
use std::sync::OnceLock;

pub fn metal_sample_offsets() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        super::selected(
            crate::emit::on_wine(),
            std::env::var("LARP_D3DMETAL").ok().as_deref(),
            std::env::var("LARP_METAL_SAMPLE_OFFSETS").ok().as_deref(),
        )
    })
}

thread_local! {
    // Offline probes exercise the production translator on other systems.
    // They never change the cache key or a concurrent translator.
    static PROBE: Cell<Option<bool>> = const { Cell::new(None) };
}

pub(in crate::emit) fn offset_sample(name: &str) -> Option<&str> {
    let base = name.strip_suffix("_o")?;
    match base {
        "image_sample_cl" | "image_sample_d" | "image_sample_d_cl" | "image_sample_l"
        | "image_sample_b" | "image_sample_b_cl" | "image_sample_c" | "image_sample_c_cl"
        | "image_sample_c_lz" => PROBE
            .get()
            .unwrap_or_else(metal_sample_offsets)
            .then_some(base),
        // Leave the existing plain, zero-level and gather paths untouched.
        _ => None,
    }
}

/// Only the new implicit sample forms can use the wave-independent
/// path. Keep mixed programs, shared memory and control flow conservative.
pub(in crate::emit) fn standalone_quad(
    name: &str,
    [x, y, z]: [u32; 3],
    shared: u32,
    blocks: usize,
) -> bool {
    matches!(
        name,
        "image_sample_cl_o" | "image_sample_b_o" | "image_sample_b_cl_o"
    ) && (4..=32).contains(&x)
        && x.is_multiple_of(4)
        && y == 1
        && z == 1
        && shared == 0
        && blocks == 1
        && offset_sample(name).is_some()
}

mod fixture;
pub use fixture::{offset_comparisons, offset_programs};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quads_cannot_reorder_a_2d_group_or_split_shared_work() {
        crate::scope::with_cell(&PROBE, Some(true), || {
            let op = "image_sample_b_o";
            for x in 0..=64 {
                assert_eq!(
                    standalone_quad(op, [x, 1, 1], 0, 1),
                    x != 0 && x <= 32 && x % 4 == 0
                );
            }
            assert!(!standalone_quad(op, [4, 2, 1], 0, 1));
            assert!(!standalone_quad(op, [4, 1, 2], 0, 1));
            assert!(!standalone_quad(op, [32, 1, 1], 1, 1));
            assert!(!standalone_quad(op, [32, 1, 1], 0, 2));
            assert!(!standalone_quad("image_sample_b", [32, 1, 1], 0, 1));
        });
    }

    #[test]
    fn only_the_new_forms_are_redirected_and_the_change_is_reversible() {
        for enabled in [false, true] {
            crate::scope::with_cell(&PROBE, Some(enabled), || {
                for suffix in ["cl", "d", "d_cl", "l", "b", "b_cl", "c", "c_cl", "c_lz"] {
                    let base = format!("image_sample_{suffix}");
                    assert_eq!(offset_sample(&base), None);
                    assert_eq!(
                        offset_sample(&format!("{base}_o")),
                        enabled.then_some(base.as_str())
                    );
                }
                for op in [
                    "image_sample_o",
                    "image_sample_lz_o",
                    "image_sample_c_b_o",
                    "image_gather4_l_o",
                ] {
                    assert_eq!(offset_sample(op), None);
                }
            });
        }
    }
}
