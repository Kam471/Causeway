//! The title's own window, for the swap chain (kept out of host.rs for the
//! repository's per-file policy size limit).

use std::sync::OnceLock;

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// `LARP_TITLE_WINDOW` (on unless `0` or `off`, trimmed, any case): the
/// swap chain prefers the title's own top-level window (the one carrying the
/// `larp.wndproc` property) over other windows of this process. From VODKA
/// #3996 via J-BOX v1.6.0, GPL-3.0-or-later.
fn title_window_prefers_title() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_TITLE_WINDOW"))
}

/// A visible top-level window of this process: the one the title made, if
/// it made one.
///
/// Native mods run in this process too and may make their own top-level
/// windows (a trainer menu or an overlay). The title's windows carry the
/// `larp.wndproc` property set by the HLE `CreateWindowEx` hook so those
/// win; a foreign window is only accepted if it is plausibly a game window
/// and only while the title has not created a hidden window yet.
pub(super) fn title_window() -> Option<HWND> {
    #[derive(Default)]
    struct Found {
        prefer: bool,
        title: Option<HWND>,
        other: Option<HWND>,
        title_hidden: bool,
    }
    let prefer = title_window_prefers_title();
    extern "system" fn visit(hwnd: HWND, found: LPARAM) -> windows::core::BOOL {
        let mut process = 0;
        // SAFETY: a window handle from the enumeration; `found` is ours.
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut process));
            if process != windows::Win32::System::Threading::GetCurrentProcessId() {
                return true.into();
            }
            let found = &mut *(found.0 as *mut Found);
            if !found.prefer {
                if IsWindowVisible(hwnd).as_bool() {
                    found.title = Some(hwnd);
                    return false.into();
                }
                return true.into();
            }
            let hooked = GetPropW(hwnd, w!("larp.wndproc")).0.is_null() == false;
            if !IsWindowVisible(hwnd).as_bool() {
                found.title_hidden |= hooked;
                return true.into();
            }
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            match window_candidate(hooked, ex_style, client.right - client.left, client.bottom - client.top) {
                WindowCandidate::Title => {
                    found.title = Some(hwnd);
                    return false.into();
                }
                WindowCandidate::Other if found.other.is_none() => found.other = Some(hwnd),
                _ => {}
            }
        }
        true.into()
    }
    let mut found = Found { prefer, ..Default::default() };
    // SAFETY: the callback only writes `found`, which outlives the call.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut found as isize)) };
    if !prefer {
        return found.title;
    }
    let chosen = pick_window(found.title, found.other, found.title_hidden);
    if found.title.is_none() && found.other.is_some() {
        if chosen.is_some() {
            tracing::info!("swap chain: the title made no window yet; using another window of this process");
        } else {
            tracing::info!("swap chain: the title's window is not shown yet; not using another window of this process");
        }
    }
    chosen
}

/// The title's own window if found, else another process window only while
/// the title has not made a hidden window yet.
fn pick_window<T>(title: Option<T>, other: Option<T>, title_hidden: bool) -> Option<T> {
    title.or(if title_hidden { None } else { other })
}

/// A window of this process by what it tells the swap chain.
#[derive(Debug, PartialEq, Eq)]
enum WindowCandidate {
    Title,
    Other,
    No,
}

/// A foreign (unhooked) window smaller than this in either dimension is
/// taken for a helper or overlay, not a game window.
const MIN_FOREIGN_WINDOW: (i32, i32) = (320, 200);

/// Whether a top-level window of this process is the title's, another
/// plausible game window, or no candidate: tool, non-activating and
/// transparent windows and windows under `MIN_FOREIGN_WINDOW` are refused.
fn window_candidate(hooked: bool, ex_style: u32, width: i32, height: i32) -> WindowCandidate {
    if hooked {
        WindowCandidate::Title
    } else if ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) != 0
        || width < MIN_FOREIGN_WINDOW.0
        || height < MIN_FOREIGN_WINDOW.1
    {
        WindowCandidate::No
    } else {
        WindowCandidate::Other
    }
}

#[cfg(test)]
mod title_window_tests {
    use super::{pick_window, window_candidate, WindowCandidate, MIN_FOREIGN_WINDOW};

    #[test]
    fn the_title_window_wins_and_plausible_others_are_only_a_fallback() {
        assert_eq!(pick_window(Some(1), Some(2), false), Some(1));
        assert_eq!(pick_window(Some(1), Some(2), true), Some(1));
        assert_eq!(pick_window(None, Some(2), false), Some(2));
        // Once the title has a hidden window, another window is not its window.
        assert_eq!(pick_window(None, Some(2), true), None);
        assert_eq!(pick_window::<u8>(None, None, false), None);
    }

    #[test]
    fn only_plausible_window_styles_are_candidates() {
        assert_eq!(window_candidate(true, 0, 1, 1), WindowCandidate::Title);
        assert_eq!(window_candidate(false, 0, 320, 200), WindowCandidate::Other);
        assert_eq!(window_candidate(false, 0, MIN_FOREIGN_WINDOW.0 - 1, 400), WindowCandidate::No);
        assert_eq!(window_candidate(false, 0, 800, MIN_FOREIGN_WINDOW.1 - 1), WindowCandidate::No);
        for style in [
            windows::Win32::UI::WindowsAndMessaging::WS_EX_TOOLWINDOW.0,
            windows::Win32::UI::WindowsAndMessaging::WS_EX_NOACTIVATE.0,
            windows::Win32::UI::WindowsAndMessaging::WS_EX_TRANSPARENT.0,
        ] {
            assert_eq!(window_candidate(false, style as u32, 1280, 720), WindowCandidate::No);
        }
    }
}
