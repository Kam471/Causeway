//! D3D12.X on host D3D12.
//!
//! D3D12.X records commands from code inlined into the title, which writes
//! packets into the command list while its put pointer is below a limit and
//! calls the list's method otherwise. Our lists keep the limits at zero, so
//! every command arrives here as a call, to be run on host D3D12. The
//! title's GPU addresses are CPU addresses (console memory is unified).
//!
#![cfg_attr(windows, doc = r#"
[`device`] is the device object titles create, [`dxgi`] its adapter side,
[`resource`] heaps and resources, [`fence`] fences, [`queue`] command
queues, [`list`] command allocators and lists, [`descriptor`]
descriptor heaps, [`root`] root signatures, [`query`] query heaps,
[`signature`] command signatures, [`pipeline`] pipeline states,
[`frame`] frame pacing, [`object`] what all console graphics objects
share, [`console`] which console model the title sees. Planned:
`present` (swap chain)."#)]
#![cfg_attr(not(windows), doc = "Other hosts expose [`console`] budgets. On macOS, `metal` runs synthetic graphics checks.")]

/// Low RAM guard (`larp_hle` dstorage `lowram`): takes the NVIDIA driver's
/// shader cache out of the process's working set now, on an idle thread of
/// its own. Other hosts have no NVIDIA driver cache to trim.
#[cfg(windows)]
pub fn trim_driver_cache_for_low_ram(free_mb: u64) {
    drivercache::trim_now(free_mb);
}
#[cfg(not(windows))]
pub fn trim_driver_cache_for_low_ram(_free_mb: u64) {}

// Keep the host modules at their original crate paths on Windows.
#[cfg(windows)]
include!("win32.rs");

// Console budgets also describe an offline configuration. The Mac host can
// check texture transfers, but does not yet record D3D12.X command lists.
pub mod console;

#[cfg(any(windows, test))]
mod d3dmetal;

#[cfg(all(test, not(windows)))]
#[path = "pipeline/blobs/metal/entry.rs"]
mod pipeline_library_entry;

#[cfg(all(test, not(windows)))]
#[path = "pipeline/created/index.rs"]
mod shader_index;

#[cfg(all(test, not(windows)))]
#[path = "guest/atomic.rs"]
mod guest_atomic;

#[cfg(all(test, not(windows)))]
#[path = "guest/runtime.rs"]
mod graphics_runtime;

#[cfg(all(test, not(windows)))]
#[path = "sparse/tiles.rs"]
mod geometry_tiles;

#[cfg(test)]
#[path = "indirect/container.rs"]
mod helper_container;

#[cfg(target_os = "macos")]
pub mod metal {
    pub use larp_metal::{Report, SystemInfo, Timings, check, check_planes, system_info};
    pub use larp_metal::indexed::{check as check_render, check_generated as check_generated_render};
    pub use larp_metal::texture::{check_lighting, check_sampling, check_textures};

    /// Exercise the same rectangle expansion the Windows fallback uses.
    pub fn check_draw() -> anyhow::Result<String> {
        larp_metal::draw_rect(&super::primitive::reference_rect())
    }

    #[test]
    #[ignore = "requires a Metal device and the runtime shader compiler"]
    fn gpu_draw_checks_both_triangles() {
        let device = check_draw().unwrap();
        println!("Two passes matched the CPU reference on {device}.");
        let mut missing = super::primitive::reference_rect();
        missing[24..].fill(0);
        let error = larp_metal::draw_rect(&missing).unwrap_err();
        assert!(error.to_string().contains("texture mismatch"), "{error}");
    }
}

#[cfg(any(windows, target_os = "macos", test))]
mod primitive;
