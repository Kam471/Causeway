//! Rosetta can fail to resume an AVX masked store across a write-watched
//! page boundary, or a half conversion into a protected page. Lower these
//! stores and recognized cache-line loops before starting the guest.
//! See docs/macos.md.
//!
//! Based on the issue and translation strategy from vodka-macos ea9df825
//! (larp-macos c97f36cc and VIctory-macOS). The decoder, control-flow walk
//! and code generation here use iced-x86 and the existing Causeway loader.
mod cache_line;
mod fixture;
#[cfg(all(windows, target_arch = "x86_64"))]
mod probe;
mod scan;
mod store;
#[cfg(windows)]
mod virtual_cpu;
mod wide;
#[cfg(windows)]
mod windows;
#[cfg(all(windows, target_arch = "x86_64"))]
pub use probe::check_vector_stores;
#[cfg(windows)]
pub use windows::rosetta_wine;
#[cfg(windows)]
pub(super) use windows::translate;
#[cfg(test)]
mod tests;

/// The largest form emits two saves and eight conditional lane stores.
/// Only publish a branch when both directions fit and the entire body
/// fits a slot in our code page.
const SLOT: usize = 256;

fn slot(site: &scan::Site<'_>) -> usize {
    // Plain vector stores are much more common than masked writes. Two
    // VEX stores with flag saves, one register op of up to 15 bytes and a rel32
    // return fit in 48 bytes. Keep all slots aligned to 16 bytes.
    if wide::supported(&site.op) { 48 } else { SLOT }
}

fn lower(site: &scan::Site<'_>, at: u64) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut jump = store::branch(site.op.ip(), at)?;
    if site.original.len() < jump.len() {
        return None;
    }
    jump.resize(site.original.len(), 0x90); // x86 NOP
    let body = match site.cache_loop {
        Some(loop_) => loop_.body(at)?,
        None if wide::supported(&site.op) => wide::body(site, at)?,
        None => store::body(&site.op, at)?,
    };
    (body.len() <= slot(site)).then_some((jump, body))
}
