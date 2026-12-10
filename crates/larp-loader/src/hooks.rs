//! Per-build addresses in known title builds.
//!
//! Only per-build offsets live here (nothing of the title
//! itself). Every lookup checks the build's hash first.

// The build and the watchdog's heartbeat: title data (`larp_title`).
larp_title::items!("crates-larp-loader-src-hooks");

/// The address of the title's watchdog heartbeat ([`HEARTBEAT`]) in the
/// image at `base` whose original BLAKE3 is `hash`; `None` for another build.
pub fn watchdog_heartbeat(base: usize, hash: &blake3::Hash) -> Option<usize> {
    if !larp_title::PRESENT {
        tracing::info!("title data not built in: watchdog heartbeat off");
        return None;
    }
    hash.to_hex().starts_with(BUILD_1_0_2_1).then_some(base + HEARTBEAT)
}

// The watchdog's quit flag, its trap and the trap's bytes: title data (`larp_title`).
larp_title::items!("crates-larp-loader-src-hooks--2");

/// The address of the title's watchdog quit flag ([`WATCHDOG_QUIT`]) in the
/// image at `base` whose original BLAKE3 is `hash`, when the watchdog's trap
/// is where it was found; `None` for another build.
pub fn watchdog_quit_flag(base: usize, hash: &blake3::Hash) -> Option<usize> {
    if !hash.to_hex().starts_with(BUILD_1_0_2_1) {
        return None;
    }
    // SAFETY: inside the mapped image of the build the offsets were read
    // from; code is readable.
    let found = unsafe {
        std::slice::from_raw_parts((base + WATCHDOG_TRAP) as *const u8, WATCHDOG_TRAP_BYTES.len())
    };
    (found == WATCHDOG_TRAP_BYTES).then_some(base + WATCHDOG_QUIT)
}
