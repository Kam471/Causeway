//! Shared plumbing for every larp crate and tool.
//!
//! * [`commit`]: Windows' commit limit: refusals recorded lock-free for the crash report, and the message that explains them.
//! * [`config`]: where the user's files live (never inside the repository).
//! * [`policy`]: the runtime half of rule #1, refusing to write
//!   game-derived data into the source tree.
//! * [`logging`]: one tracing setup for all binaries.
//! * [`out`]: console lines that do not panic when they cannot be written.

pub mod allocator;
pub mod apple_feedback;
pub mod apple_pad;
pub mod apple_pressure;
pub mod apple_runtime;
pub mod commit;
pub mod config;
pub mod display;
pub mod file_probe;
pub mod i18n;
pub mod logging;
pub mod out;
pub mod pad;
pub mod policy;
pub mod virtual_cpu;

pub use config::Config;
pub use policy::{PolicyError, ensure_outside_repo};

/// A port switch that is on unless its variable is `0` or `off` (trimmed,
/// case-insensitive). Read the variable once and keep the answer (`OnceLock`)
/// where the call is hot.
pub fn switch_on(name: &str) -> bool {
    std::env::var(name).map_or(true, |v| {
        let v = v.trim();
        v != "0" && !v.eq_ignore_ascii_case("off")
    })
}
