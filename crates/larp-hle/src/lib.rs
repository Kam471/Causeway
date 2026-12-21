//! Our implementation of the Xbox system API surface.
//!
#![cfg_attr(windows, doc = r#"
A title imports from three kinds of DLLs, and each gets its own policy:

| kind | examples | handled by |
|------|----------|------------|
| Windows API sets the console shares with PC | `api-ms-win-core-synch-*`, `ws2_32.dll` | host pass-through, overridden here where console behaviour differs (paths, memory) |
| console-only system APIs | `xgameruntime.dll`, `xmem.dll`, `d3d12_xs.dll` | implemented here, in [`modules`] |
| anything else | | an unimplemented-import stub from the loader |

Resolution order for every import: an implementation in [`modules`],
then the host if [`HostPolicy`] allows that DLL, then `Missing`."#)]
#![cfg_attr(not(windows), doc = "Other hosts expose [`console`] budgets and [`RawMotion`] packet accounting without loading Win32.")]

// Keep the host modules at their original crate paths on Windows.
#[cfg(windows)]
include!("win32.rs");

// This module exports hle_export! at the crate root. Rust requires its
// declaration outside macro expansion for absolute paths in the runtime.
#[cfg(windows)]
mod registry;

// Input packets and console budgets do not need a live Windows host.
pub use larp_gpu::console;
#[cfg(any(test, windows))]
mod apple_keys;
#[cfg(any(test, windows))]
mod apple_scroll;
#[cfg(any(test, windows))]
mod pcm_buffer;
pub(crate) mod rawmotion;
#[cfg(not(windows))]
pub use rawmotion::RawMotion;

#[cfg(any(windows, test))]
pub mod coop;
