//! The swap chain's Present result, shared with frame-generation F9 accounting.

use std::sync::atomic::{AtomicBool, Ordering};

static LAST_PRESENT_ACCEPTED: AtomicBool = AtomicBool::new(true);

/// Whether the preceding swap-chain `Present` plainly succeeded (`S_OK`).
pub(crate) fn last_present_accepted() -> bool {
    LAST_PRESENT_ACCEPTED.load(Ordering::Relaxed)
}

/// The result of a swap chain's Present: one other than plain success is
/// said once for each result, since a swap chain that shows nothing says
/// why only there.
pub(crate) fn presented(result: windows::core::HRESULT) {
    LAST_PRESENT_ACCEPTED.store(result.0 == 0, Ordering::Relaxed);
    if result.0 == 0 {
        crate::overlay::perf::presented();
        return;
    }
    static SAID: std::sync::Mutex<Vec<i32>> = std::sync::Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.contains(&result.0) {
        said.push(result.0);
        tracing::warn!(
            result = format_args!("{:#010x}", result.0 as u32),
            message = %result.message(),
            "swap chain: Present did not plainly succeed (said once per result)"
        );
    }
}
