//! HDR10 presentation (`LARP_HDR=1`): queries the host display's HDR luminance
//! via `IDXGIOutput6::GetDesc1` for `XDisplayTryEnableHdrMode` and configures
//! the swap chain color space (`DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`).
//!
//! Ported from Darner (`host/hdr.rs`, GPL-3.0-or-later).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
    DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM,
};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_HDR_METADATA_HDR10, DXGI_HDR_METADATA_TYPE_HDR10, DXGI_OUTPUT_DESC1,
    IDXGIFactory1, IDXGIOutput6, IDXGISwapChain3, IDXGISwapChain4,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible};
use windows::core::{BOOL, Interface};

static HDR_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Whether HDR10 output was opted in via `LARP_HDR=1`.
pub fn hdr_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_HDR").is_ok_and(|v| asked_on(&v))
            || std::env::var("DARNER_HDR").is_ok_and(|v| asked_on(&v))
    })
}

/// Whether a `LARP_HDR` value asks for HDR10: `1`, the spaces around it
/// left out (a cmd line's `set LARP_HDR=1 && ...` leaves `1 `, which kept
/// HDR off with nothing said), as `LARP_HDR_PAPER_WHITE` is read.
fn asked_on(value: &str) -> bool {
    value.trim() == "1"
}

#[cfg(test)]
mod tests {
    use super::{asked_on, display_of};

    #[test]
    fn the_display_is_the_one_that_holds_the_window() {
        let (left, right) = ([0, 0, 1920, 1080], [1920, 0, 3840, 1080]);
        let both = [left, right];
        assert_eq!(display_of([100, 100, 1000, 900], &both), Some(0));
        assert_eq!(display_of([1500, 100, 2900, 900], &both), Some(1), "420 columns on one, 980 on the other");
        assert_eq!(display_of([1500, 100, 2300, 900], &both), Some(0), "420 and 380");
        assert_eq!(display_of([1420, 0, 2420, 1080], &both), Some(0), "equal: the first");
        assert_eq!(display_of([0, 0, 1, 1], &[right, left]), Some(1));
        assert_eq!(display_of([4000, 0, 4100, 100], &both), Some(1));
        assert_eq!(display_of([-500, 0, -400, 100], &both), Some(0));
        assert_eq!(display_of(left, &[]), None);
    }

    #[test]
    fn hdr_is_asked_for_by_1_with_spaces_around_it() {
        // `set LARP_HDR=1 && larp.exe ...` in cmd leaves `1 `.
        for v in ["1", "1 ", " 1", "\t1\r\n"] {
            assert!(asked_on(v), "{v:?} asks for HDR");
        }
        for v in ["", "0", " 0 ", "10", "on"] {
            assert!(!asked_on(v), "{v:?} does not");
        }
    }
}

/// Whether the swap chain is currently presenting in HDR10 (PQ / BT.2020).
pub fn hdr_active() -> bool {
    HDR_ACTIVE.load(Ordering::Relaxed)
}

/// SDR UI paper white brightness in nits on an HDR10 output (`LARP_HDR_PAPER_WHITE`, 80..=500, default 150).
pub fn paper_white() -> f32 {
    static NITS: OnceLock<f32> = OnceLock::new();
    *NITS.get_or_init(|| {
        std::env::var("LARP_HDR_PAPER_WHITE")
            .or_else(|_| std::env::var("DARNER_HDR_PAPER_WHITE"))
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(150.0)
            .clamp(80.0, 500.0)
    })
}

/// A rectangle of the desktop: left, top, right, bottom.
type Rect = [i32; 4];

fn rect_of(r: RECT) -> Rect {
    [r.left, r.top, r.right, r.bottom]
}

/// The area two rectangles share.
fn shared(a: Rect, b: Rect) -> i64 {
    let w = i64::from(a[2].min(b[2])) - i64::from(a[0].max(b[0]));
    let h = i64::from(a[3].min(b[3])) - i64::from(a[1].max(b[1]));
    if w > 0 && h > 0 { w * h } else { 0 }
}

/// Which of `displays` holds `window`: the one it shares the most with (the
/// first of equals), else the one whose middle is nearest. `None`: no display.
/// Adapted from act-mandy f874678c2 (Darner 75bc2fe2, GPL-3.0-or-later).
fn display_of(window: Rect, displays: &[Rect]) -> Option<usize> {
    let middle = |r: Rect| ((i64::from(r[0]) + i64::from(r[2])) / 2, (i64::from(r[1]) + i64::from(r[3])) / 2);
    let (x, y) = middle(window);
    (0..displays.len()).min_by_key(|&i| {
        let (dx, dy) = middle(displays[i]);
        (-shared(window, displays[i]), (dx - x).pow(2) + (dy - y).pow(2))
    })
}

/// This process's largest visible window; the first pixels of the main
/// display where it has none yet.
fn window_rect() -> Rect {
    unsafe extern "system" fn seen(window: HWND, best: LPARAM) -> BOOL {
        let mut process = 0;
        let mut r = RECT::default();
        // SAFETY: plain queries on a window the system names; `best` is the caller's rectangle,
        // alive and not shared for the length of the enumeration.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut process));
            if process == std::process::id() && IsWindowVisible(window).as_bool() && GetWindowRect(window, &mut r).is_ok() {
                let best = &mut *(best.0 as *mut Rect);
                if shared(rect_of(r), rect_of(r)) > shared(*best, *best) {
                    *best = rect_of(r);
                }
            }
        }
        true.into()
    }
    let mut best: Rect = [0, 0, 1, 1];
    // SAFETY: `seen` has the callback's signature, and `best` outlives the call.
    let _ = unsafe { EnumWindows(Some(seen), LPARAM(&raw mut best as isize)) };
    best
}

/// The display that holds the game's window, among every card's. The first
/// card's first display was asked before, whichever the game was on.
fn output_desc() -> Option<DXGI_OUTPUT_DESC1> {
    let mut found = Vec::new();
    // SAFETY: DXGI enumeration; every interface is owned and let go here.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        for adapter in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
            for output in (0..).map_while(|i| adapter.EnumOutputs(i).ok()) {
                found.extend(output.cast::<IDXGIOutput6>().ok().and_then(|o| o.GetDesc1().ok()));
            }
        }
    }
    let displays: Vec<Rect> = found.iter().map(|d| rect_of(d.DesktopCoordinates)).collect();
    display_of(window_rect(), &displays).map(|i| found[i])
}

/// Whether the HDR10 static metadata is put on the swap chain
/// (`LARP_HDR_METADATA=1`, off unless asked: some displays change their
/// tone mapping when it is set, which is a picture change to try, not one
/// to make by default; VODKA 0.4.5).
fn metadata_asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_HDR_METADATA").is_ok_and(|v| v.trim() == "1"))
}

/// `DXGI_HDR_METADATA_HDR10` for the display's `[min, max, max_full]` nits,
/// its primaries the BT.2020 ones the colour space above names.
fn metadata([min, max, max_full]: [f32; 3]) -> DXGI_HDR_METADATA_HDR10 {
    let xy = |x: f64, y: f64| [(x * 50000.0).round() as u16, (y * 50000.0).round() as u16];
    let nits = |n: f32| n.clamp(0.0, 10000.0).round() as u16;
    DXGI_HDR_METADATA_HDR10 {
        RedPrimary: xy(0.708, 0.292),
        GreenPrimary: xy(0.170, 0.797),
        BluePrimary: xy(0.131, 0.046),
        WhitePoint: xy(0.3127, 0.3290),
        MaxMasteringLuminance: max.clamp(0.0, 10000.0).round() as u32,
        MinMasteringLuminance: (min.clamp(0.0, 1.0) * 10000.0).round() as u32,
        MaxContentLightLevel: nits(max),
        MaxFrameAverageLightLevel: nits(max_full),
    }
}

/// Host display HDR luminance `[min, max, max_full_frame]` in nits when
/// `LARP_HDR=1` and the Windows display is in HDR mode.
pub fn display_info() -> Option<[f32; 3]> {
    static INFO: OnceLock<Option<[f32; 3]>> = OnceLock::new();
    *INFO.get_or_init(|| {
        if !hdr_enabled() {
            return None;
        }
        let Some(d) = output_desc() else {
            tracing::warn!("HDR: could not query DXGI output; falling back to SDR");
            return None;
        };
        tracing::info!(
            color_space = d.ColorSpace.0,
            min_nits = d.MinLuminance,
            max_nits = d.MaxLuminance,
            max_full_nits = d.MaxFullFrameLuminance,
            "HDR display output queried via DXGI"
        );
        if d.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
            tracing::warn!(
                color_space = d.ColorSpace.0,
                "HDR: Windows display is not in HDR mode; falling back to SDR"
            );
            return None;
        }
        let override_max = std::env::var("LARP_HDR_MAX_NITS")
            .or_else(|_| std::env::var("DARNER_HDR_MAX_NITS"))
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .map(|n| n.clamp(200.0, 10_000.0));
        let min = if d.MinLuminance > 0.0 && d.MinLuminance.is_finite() {
            d.MinLuminance
        } else {
            0.001
        };
        let mut max = if d.MaxLuminance > 100.0 && d.MaxLuminance.is_finite() {
            d.MaxLuminance
        } else {
            1000.0
        };
        let mut max_full = if d.MaxFullFrameLuminance > 100.0 && d.MaxFullFrameLuminance.is_finite() {
            d.MaxFullFrameLuminance
        } else {
            max
        };
        if let Some(m) = override_max {
            max = m;
            max_full = max_full.min(m);
        }
        Some([min, max, max_full])
    })
}

/// Configures the swap chain color space for HDR10 when `LARP_HDR=1` is active
/// and the back buffer is 10-bit (`DXGI_FORMAT_R10G10B10A2_UNORM`).
pub(crate) fn apply_swap_chain(swap_chain: &IDXGISwapChain3, format: DXGI_FORMAT) {
    let want_hdr = display_info().is_some() && format == DXGI_FORMAT_R10G10B10A2_UNORM;
    let cs = if want_hdr {
        DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
    } else {
        DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
    };
    let ok = unsafe { swap_chain.SetColorSpace1(cs) }.is_ok();
    HDR_ACTIVE.store(want_hdr && ok, Ordering::Relaxed);
    if want_hdr {
        if ok {
            if metadata_asked()
                && let (Some(info), Ok(sc4)) = (display_info(), swap_chain.cast::<IDXGISwapChain4>())
            {
                let m = metadata(info);
                // SAFETY: our live swap chain; the struct's own bytes.
                let set = unsafe {
                    let bytes = std::slice::from_raw_parts(
                        std::ptr::from_ref(&m).cast::<u8>(),
                        std::mem::size_of_val(&m),
                    );
                    sc4.SetHDRMetaData(DXGI_HDR_METADATA_TYPE_HDR10, Some(bytes))
                };
                match set {
                    Ok(()) => tracing::info!(max_nits = info[1], "swap chain: HDR10 static metadata set (LARP_HDR_METADATA=1)"),
                    Err(e) => tracing::warn!(error = %e, "swap chain: HDR10 metadata refused; presenting without it"),
                }
            }
            tracing::info!("swap chain: HDR10 (DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020) active");
        } else {
            tracing::warn!("swap chain: SetColorSpace1(HDR10) failed; presenting SDR");
        }
    }
}
