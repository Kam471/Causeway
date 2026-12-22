//! Swap-chain buffer count, present flight limit and explicit VSync parameters (VODKA 0.9.0-rc.4).
use super::*;

/// Whether the swap chain was made to present without waiting for the
/// screen's refresh and with tearing allowed (the system says it can:
/// `DXGI_FEATURE_PRESENT_ALLOW_TEARING`). A present that names it goes to the
/// screen when it is made, which a screen of variable refresh follows
/// (G-SYNC, FreeSync); one that does not is held to the fixed refresh, in a
/// window as on the whole screen. Set where the swap chain is made.
pub(super) static TEARING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `LARP_NO_TEARING=1`: tearing is never asked for, so the swap chain is
/// made without `ALLOW_TEARING` and every present waits for the screen
/// ([`TEARING`], [`swap_chain_flags`], [`present_flags`]). For a tear band
/// under a borderless window in Direct Flip. Off: tearing where the system
/// allows it, as before. Read once.
pub(crate) fn no_tearing() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_NO_TEARING").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"))
    })
}

/// `LARP_OVERSIZED_COMPOSED=1`: a swap chain bigger than its monitor drops tearing and keeps the borderless window a pixel short. Off: as before. Read once.
pub(super) fn oversized_composed() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_OVERSIZED_COMPOSED").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true")))
}

/// Whether the swap chain is wider or taller than the monitor its window is
/// on (a picture of 3840x2160 on a 2560x1440@240 Hz screen, which shows no
/// signal at all when that goes to Direct Flip): set where the swap chain
/// is made, read where a borderless window is placed
/// ([`switch_borderless`]), which then stays a pixel short of the monitor.
pub(super) static OVERSIZED_SWAPCHAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The swap chain's flags, at its making and at every resize (which must
/// name them again).
pub(super) fn swap_chain_flags() -> DXGI_SWAP_CHAIN_FLAG {
    if TEARING.load(Ordering::Relaxed) { DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING } else { DXGI_SWAP_CHAIN_FLAG(0) }
}

/// The flags of a present at interval 0 ([`TEARING`]).
pub(crate) fn present_flags() -> DXGI_PRESENT {
    if TEARING.load(Ordering::Relaxed) { DXGI_PRESENT_ALLOW_TEARING } else { DXGI_PRESENT(0) }
}

const NATIVE_BUFFERS_DEFAULT: u32 = 3;

/// `LARP_SWAPCHAIN_BUFFERS`: native (non-Streamline) buffer count, 2 to 4.
/// Unset defaults to 3 as upstream; `off` or `0` restores the old count of 2.
pub(super) fn parse_swapchain_buffers(raw: Option<&str>) -> u32 {
    match raw.map(str::trim) {
        None => NATIVE_BUFFERS_DEFAULT,
        Some(v) if v.eq_ignore_ascii_case("off") || v == "0" => BUFFERS,
        Some(v) => v.parse::<u32>().ok().map_or(NATIVE_BUFFERS_DEFAULT, |n| n.clamp(2, 4)),
    }
}

/// The swap chain's buffers: Streamline's DLSS-G gets the four upstream
/// gives it (so its pacer has a slot for the real and the generated frame of
/// one present), `LARP_SL_BUFFERS` asks for another count (2 to 8) on any
/// path, and the native path defaults to three with `LARP_SWAPCHAIN_BUFFERS`
/// (2/off restores the old two).
pub(crate) fn buffers() -> u32 {
    static SL_OVERRIDE: OnceLock<Option<u32>> = OnceLock::new();
    if let Some(asked) = *SL_OVERRIDE.get_or_init(|| {
        std::env::var("LARP_SL_BUFFERS")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map(|n| n.clamp(2, 8))
    }) {
        return asked;
    }
    if crate::dlssfg::streamline_selected() {
        return 4;
    }
    static NATIVE: OnceLock<u32> = OnceLock::new();
    *NATIVE.get_or_init(|| parse_swapchain_buffers(std::env::var("LARP_SWAPCHAIN_BUFFERS").ok().as_deref()))
}

fn frame_generation_off() -> bool {
    !crate::dlssfg::generator_effective()
}

/// Zero leaves the existing present flight queue unbounded.
fn parse_present_max_inflight(value: &str) -> usize {
    match value.trim().parse::<usize>() {
        Ok(limit @ 0..=8) => limit,
        _ => {
            tracing::warn!(value, "LARP_PRESENT_MAX_INFLIGHT expects 0 (disabled) or 1 through 8, disabling the limit");
            0
        }
    }
}

/// The present flight limit: an explicit `LARP_PRESENT_MAX_INFLIGHT` wins
/// (zero disables it); otherwise the native path with frame generation off
/// and no Reflex present frame keeps at most `buffers - 2` presents in the
/// air (one with the default three buffers).
fn paced_in_flight(explicit: Option<usize>, streamline: bool, fg_off: bool, reflex_frame: u64, asked: u32) -> usize {
    explicit.unwrap_or_else(|| {
        if !streamline && fg_off && reflex_frame == 0 { asked.saturating_sub(2) as usize } else { 0 }
    })
}

pub(super) fn present_max_inflight() -> usize {
    static LIMIT: OnceLock<Option<usize>> = OnceLock::new();
    let explicit = *LIMIT.get_or_init(|| {
        std::env::var_os("LARP_PRESENT_MAX_INFLIGHT")
            .map(|value| parse_present_max_inflight(&value.to_string_lossy()))
    });
    paced_in_flight(
        explicit,
        crate::streamline::active(),
        frame_generation_off(),
        crate::reflex::presenting_frame(),
        buffers(),
    )
}

/// Slots are reused out of order. Wait only for the oldest outstanding
/// submission when the next copy would exceed the limit.
pub(super) fn oldest_excess_flight<T>(ahead: &[(T, u64)], finished: u64, limit: usize) -> Option<u64> {
    if limit == 0 {
        return None;
    }
    let mut count = 0;
    let mut oldest = u64::MAX;
    for &(_, flown) in ahead {
        if flown > finished {
            count += 1;
            oldest = oldest.min(flown);
        }
    }
    (count >= limit).then_some(oldest)
}

#[test]
fn present_native_buffer_count_defaults_to_three_and_clamps() {
    assert_eq!(parse_swapchain_buffers(None), 3);
    assert_eq!(parse_swapchain_buffers(Some("invalid")), 3);
    assert_eq!(parse_swapchain_buffers(Some("1")), 2);
    assert_eq!(parse_swapchain_buffers(Some(" 3 ")), 3);
    assert_eq!(parse_swapchain_buffers(Some("8")), 4);
    // Rollback to the old two-buffer count.
    assert_eq!(parse_swapchain_buffers(Some("2")), 2);
    assert_eq!(parse_swapchain_buffers(Some("off")), 2);
    assert_eq!(parse_swapchain_buffers(Some(" OFF ")), 2);
    assert_eq!(parse_swapchain_buffers(Some("0")), 2);
}

#[test]
pub(super) fn present_max_inflight_overrides_the_native_pacing_default() {
    for asked in 2..=4 {
        assert_eq!(paced_in_flight(None, false, true, 0, asked), (asked - 2) as usize);
        for (sl, off, frame) in [(true, true, 0), (false, false, 0), (false, true, 42)] {
            assert_eq!(paced_in_flight(None, sl, off, frame, asked), 0);
            assert_eq!(paced_in_flight(Some(3), sl, off, frame, asked), 3);
        }
        assert_eq!(paced_in_flight(Some(0), false, true, 0, asked), 0);
        assert_eq!(paced_in_flight(Some(4), false, true, 0, asked), 4);
    }
}

#[test]
pub(super) fn present_max_inflight_accepts_only_disabled_or_one_through_eight() {
    for limit in 0..=8 {
        assert_eq!(parse_present_max_inflight(&format!(" {limit} ")), limit);
    }
    for value in ["", "-1", "9", "1.5", "yes", "18446744073709551616"] {
        assert_eq!(parse_present_max_inflight(value), 0);
    }
}

#[test]
pub(super) fn present_max_inflight_waits_for_oldest_unfinished_flight_in_reused_slots() {
    let ahead = [((), 14), ((), 0), ((), 9), ((), 12), ((), 7)];
    assert_eq!(oldest_excess_flight(&ahead, 0, 0), None);
    assert_eq!(oldest_excess_flight(&ahead, 7, 4), None);
    assert_eq!(oldest_excess_flight(&ahead, 7, 3), Some(9));
    assert_eq!(oldest_excess_flight(&ahead, 7, 2), Some(9));
    assert_eq!(oldest_excess_flight(&ahead, 9, 2), Some(12));
    assert_eq!(oldest_excess_flight(&ahead, 12, 2), None);
    assert_eq!(oldest_excess_flight(&ahead, 12, 1), Some(14));
    assert_eq!(oldest_excess_flight(&ahead, 14, 1), None);
}

fn parse_vsync_request(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"))
}

/// Whether explicit VSync (`LARP_VSYNC=1`) was requested (from VODKA
/// v0.9.0-rc.4, default off as upstream). Off restores Causeway's interval-0
/// presents and tearing flags exactly.
fn vsync_requested() -> bool {
    static VSYNC: OnceLock<bool> = OnceLock::new();
    *VSYNC.get_or_init(|| parse_vsync_request(std::env::var("LARP_VSYNC").ok().as_deref()))
}

/// Resolved `(sync_interval, flags)` for `IDXGISwapChain::Present`.
/// With `LARP_VSYNC=1`, the base interval is one, extended for native
/// exact-refresh-divisor caps by [`present_vblanks`]; otherwise interval 0
/// with the tearing policy as before.
pub(crate) fn present_params() -> (u32, DXGI_PRESENT) {
    if vsync_requested() {
        return (1, DXGI_PRESENT(0));
    }
    (0, present_flags())
}

/// Hold a VSync cap to the exact number of refreshes per frame while
/// adaptive flip pacing is idle (VODKA v0.9.0-rc.4, from larp-more-better
/// b72e757d06). Returns the refresh count `k` to pass to Present and
/// publishes the matching flip-clock period to [`crate::frame`].
pub(crate) fn present_vblanks(hwnd: HWND, sync: u32, flags: DXGI_PRESENT, generating: bool) -> u32 {
    let presenting = vblanks::Presenting {
        vsync: sync == 1,
        // ALLOW_TEARING on the chain is a capability. Only the Present flags enable it.
        tearing: flags.contains(DXGI_PRESENT_ALLOW_TEARING),
        generating: generating || (crate::dlssfg::generator_effective() && crate::dlssfg::generating()),
        warping: crate::framewarp::active(),
        cap_pacing: !crate::frame::adaptive_holding(),
    };
    let interval = std::time::Duration::from_micros(u64::from(crate::frame::interval_us()));
    let held = vblanks::held(
        presenting,
        || crate::outputrate::exact_refresh(hwnd.0 as usize),
        || interval,
    );
    crate::frame::hold_to_vblanks(held.map(|(k, refresh)| vblanks::hold_period(refresh, k)));
    let k = held.map_or(1, |(k, _)| k);
    vblanks::say(k, held.map(|(_, refresh)| refresh), interval);
    k
}

/// Bounded drain of older queued presents while a divisor cap holds the
/// swap chain at more than one vblank per frame.
pub(super) fn drain_flips(swap_chain: &IDXGISwapChain3, vblanks: u32) {
    let mut output = None;
    // SAFETY: the presenter owns the live swap chain throughout the bounded wait.
    unsafe {
        vblanks::drain_flips(
            vblanks,
            || {
                let presents = swap_chain.GetLastPresentCount().ok()?;
                let mut stats = DXGI_FRAME_STATISTICS::default();
                swap_chain.GetFrameStatistics(&mut stats).ok()?;
                Some(presents.wrapping_sub(stats.PresentCount))
            },
            || {
                output
                    .get_or_insert_with(|| swap_chain.GetContainingOutput().ok())
                    .as_ref()
                    .is_some_and(|output: &IDXGIOutput| output.WaitForVBlank().is_ok())
            },
        );
    }
}

#[cfg(test)]
mod present_policy_tests {
    use super::parse_vsync_request;

    #[test]
    fn vsync_request_is_opt_in_with_upstream_spellings() {
        for value in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("2")] {
            assert!(!parse_vsync_request(value), "{value:?}");
        }
        for value in ["1", " ON ", "True"] {
            assert!(parse_vsync_request(Some(value)), "{value:?}");
        }
    }
}
