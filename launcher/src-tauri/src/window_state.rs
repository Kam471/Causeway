// Causeway: captionless window frame hook, ported from VODKA v0.9.0-rc.4
// launcher/src-tauri/src/window_state.rs (commits c5da06e4 and 92e401b8,
// GPL-3.0-or-later, skuza and contributors). Modified 2026-12-21 to install
// on Causeway's main window created in main.rs. See CREDITS.md.

/// Installs the captionless frame subclass on Causeway's main window.
/// Must run on the UI thread; Tauri's setup hook runs there before the event
/// loop starts. Best effort: a missing HWND leaves the window as tao made it.
#[cfg(windows)]
pub fn install(window: &tauri::WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        custom_frame::install(windows::Win32::Foundation::HWND(hwnd.0));
    }
}

// The main webview draws its own title bar. Tao still sets WS_CAPTION
// on top-level windows and can restore it when changing window flags.
// Removing WS_CAPTION suppresses Windows's native caption buttons (#4846),
// but also makes DefWindowProc maximize to rcMonitor instead of rcWork
// (covering the taskbar, #4972). Clamping WM_WINDOWPOSCHANGING while
// maximized (and not minimized) restores taskbar-aware maximization on
// every monitor, including secondary displays larger than primary.
#[cfg(windows)]
mod custom_frame {
    use windows::Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_USE_IMMERSIVE_DARK_MODE,
                DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
            },
            Gdi::{
                ClientToScreen, CreateSolidBrush, DeleteObject, ExcludeClipRect, FillRect,
                GetMonitorInfoW, GetWindowDC, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
                MonitorFromRect, MonitorFromWindow, ReleaseDC,
            },
        },
        UI::{
            Shell::{
                ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, APPBARDATA,
                DefSubclassProc, RemoveWindowSubclass, SHAppBarMessage, SetWindowSubclass,
            },
            WindowsAndMessaging::*,
        },
    };

    const EDGE_LEFT: u8 = 1 << 0;
    const EDGE_TOP: u8 = 1 << 1;
    const EDGE_RIGHT: u8 = 1 << 2;
    const EDGE_BOTTOM: u8 = 1 << 3;
    // Matches the default Coast theme --bg (#0c1220) in Win32 COLORREF (0x00BBGGRR).
    const DEFAULT_FRAME_COLOR: COLORREF = COLORREF(0x0020_120c);

    unsafe fn apply_dwm_frame(hwnd: HWND) {
        unsafe {
            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                size_of_val(&dark) as u32,
            );
            let corner = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corner).cast(),
                size_of_val(&corner) as u32,
            );
            // Suppress Windows 11's bright default DWM border around rounded captionless windows;
            // WM_NCPAINT fills the remaining 1px non-client ring with DEFAULT_FRAME_COLOR.
            let border = DWMWA_COLOR_NONE;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&raw const border).cast(),
                size_of_val(&border) as u32,
            );
        }
    }

    unsafe fn paint_nc_border(hwnd: HWND) {
        unsafe {
            let mut wr = RECT::default();
            let mut cr = RECT::default();
            if GetWindowRect(hwnd, &mut wr).is_err() || GetClientRect(hwnd, &mut cr).is_err() {
                return;
            }
            let hdc = GetWindowDC(Some(hwnd));
            if hdc.0.is_null() {
                return;
            }
            let mut tl = windows::Win32::Foundation::POINT { x: cr.left, y: cr.top };
            let mut br = windows::Win32::Foundation::POINT { x: cr.right, y: cr.bottom };
            if ClientToScreen(hwnd, &mut tl).as_bool() && ClientToScreen(hwnd, &mut br).as_bool() {
                let _ = ExcludeClipRect(
                    hdc,
                    tl.x - wr.left,
                    tl.y - wr.top,
                    br.x - wr.left,
                    br.y - wr.top,
                );
            }
            let full = RECT {
                left: 0,
                top: 0,
                right: wr.right - wr.left,
                bottom: wr.bottom - wr.top,
            };
            let brush = CreateSolidBrush(DEFAULT_FRAME_COLOR);
            if !brush.0.is_null() {
                let _ = FillRect(hdc, &full, brush);
                let _ = DeleteObject(brush.into());
            }
            let _ = ReleaseDC(Some(hwnd), hdc);
        }
    }

    fn maximized_work_rect(mon: RECT, mut work: RECT, autohide_edges: u8) -> Option<RECT> {
        // Reserve 1 px on any auto-hide taskbar edge when rcWork fills the
        // monitor, matching tao's WM_NCCALCSIZE and keeping the captionless
        // window from being classified as borderless fullscreen over the bar.
        if work == mon {
            if autohide_edges & EDGE_LEFT != 0 && work.right.saturating_sub(work.left) > 1 {
                work.left += 1;
            }
            if autohide_edges & EDGE_TOP != 0 && work.bottom.saturating_sub(work.top) > 1 {
                work.top += 1;
            }
            if autohide_edges & EDGE_RIGHT != 0 && work.right.saturating_sub(work.left) > 1 {
                work.right -= 1;
            }
            if autohide_edges & EDGE_BOTTOM != 0 && work.bottom.saturating_sub(work.top) > 1 {
                work.bottom -= 1;
            }
        }
        let width = work.right.checked_sub(work.left)?;
        let height = work.bottom.checked_sub(work.top)?;
        (width > 0 && height > 0).then_some(work)
    }

    fn proposed_rect(wp: &WINDOWPOS, current: Option<RECT>) -> Option<RECT> {
        let nomove = (wp.flags & SWP_NOMOVE) == SWP_NOMOVE;
        let nosize = (wp.flags & SWP_NOSIZE) == SWP_NOSIZE;
        if nomove && nosize {
            return None;
        }
        let (left, top) = if nomove {
            let cur = current?;
            (cur.left, cur.top)
        } else {
            (wp.x, wp.y)
        };
        let (cx, cy) = if nosize {
            let cur = current?;
            (cur.right.checked_sub(cur.left)?, cur.bottom.checked_sub(cur.top)?)
        } else {
            (wp.cx, wp.cy)
        };
        if cx <= 0 || cy <= 0 {
            return None;
        }
        Some(RECT {
            left,
            top,
            right: left.saturating_add(cx),
            bottom: top.saturating_add(cy),
        })
    }

    fn apply_work_rect(wp: &mut WINDOWPOS, work: RECT, current: Option<RECT>) {
        let Some(width) = work.right.checked_sub(work.left) else { return };
        let Some(height) = work.bottom.checked_sub(work.top) else { return };
        if width <= 0 || height <= 0 {
            return;
        }
        let nomove = (wp.flags & SWP_NOMOVE) == SWP_NOMOVE;
        let nosize = (wp.flags & SWP_NOSIZE) == SWP_NOSIZE;
        if !nomove || current.is_some_and(|c| c.left != work.left || c.top != work.top) {
            wp.x = work.left;
            wp.y = work.top;
            wp.flags &= !SWP_NOMOVE;
        }
        if !nosize
            || current.is_some_and(|c| {
                c.right.saturating_sub(c.left) != width || c.bottom.saturating_sub(c.top) != height
            })
        {
            wp.cx = width;
            wp.cy = height;
            wp.flags &= !SWP_NOSIZE;
        }
    }

    unsafe fn autohide_edges_for_monitor(mon: RECT) -> u8 {
        let mut edges = 0u8;
        for (edge, flag) in [
            (ABE_LEFT, EDGE_LEFT),
            (ABE_TOP, EDGE_TOP),
            (ABE_RIGHT, EDGE_RIGHT),
            (ABE_BOTTOM, EDGE_BOTTOM),
        ] {
            let mut abd = APPBARDATA {
                cbSize: size_of::<APPBARDATA>() as u32,
                uEdge: edge,
                rc: mon,
                ..Default::default()
            };
            // SAFETY: abd has valid cbSize, edge, and target monitor rect.
            if unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut abd) } != 0 {
                edges |= flag;
            }
        }
        edges
    }

    unsafe fn monitor_work_rect(monitor: HMONITOR) -> Option<RECT> {
        if monitor.is_invalid() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: the monitor comes from Windows and info has the required size.
        unsafe {
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return None;
            }
            let edges = if info.rcWork == info.rcMonitor {
                autohide_edges_for_monitor(info.rcMonitor)
            } else {
                0
            };
            maximized_work_rect(info.rcMonitor, info.rcWork, edges)
        }
    }

    unsafe fn clamp_maximized_windowpos(hwnd: HWND, wp: &mut WINDOWPOS) {
        let nomove = (wp.flags & SWP_NOMOVE) == SWP_NOMOVE;
        let nosize = (wp.flags & SWP_NOSIZE) == SWP_NOSIZE;
        if nomove && nosize {
            return;
        }
        // SAFETY: hwnd is a valid window handle passed to our subclass proc.
        unsafe {
            let mut cur = RECT::default();
            let current = if nomove || nosize {
                GetWindowRect(hwnd, &mut cur).ok().map(|()| cur)
            } else {
                None
            };
            let monitor = match proposed_rect(wp, current) {
                Some(rect) => MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST),
                None => MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            };
            if let Some(work) = monitor_work_rect(monitor) {
                apply_work_rect(wp, work, current);
            }
        }
    }

    unsafe fn refit_maximized_window(hwnd: HWND) {
        // SAFETY: called on the owning thread. SetWindowPos reenters the position
        // clamp, which only edits the proposed bounds and never calls SetWindowPos.
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let Some(work) = monitor_work_rect(monitor) else {
                return;
            };
            let mut current = RECT::default();
            if GetWindowRect(hwnd, &mut current).is_ok() && current != work {
                let _ = SetWindowPos(
                    hwnd, None, work.left, work.top, work.right - work.left, work.bottom - work.top,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
                );
            }
        }
    }

    unsafe extern "system" fn frame(
        hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, id: usize, _: usize,
    ) -> LRESULT {
        // SAFETY: Windows passes writable STYLESTRUCT / WINDOWPOS pointers
        // for WM_STYLECHANGING and WM_WINDOWPOSCHANGING. Leave extended styles
        // and all resize, menu, and minimize flags intact. Note: the launcher
        // never enters borderless fullscreen; if fullscreen is ever added, skip
        // clamping while fullscreen because tao keeps WS_MAXIMIZE set.
        unsafe {
            if msg == WM_ERASEBKGND {
                let hdc = HDC(w.0 as *mut core::ffi::c_void);
                let mut rc = RECT::default();
                if !hdc.0.is_null() && GetClientRect(hwnd, &mut rc).is_ok() {
                    let brush = CreateSolidBrush(DEFAULT_FRAME_COLOR);
                    if !brush.0.is_null() {
                        let _ = FillRect(hdc, &rc, brush);
                        let _ = DeleteObject(brush.into());
                    }
                }
                return LRESULT(1);
            }
            // DefWindowProcW paints a classic 1px white/gray 3D edge (COLOR_3DHILIGHT /
            // COLOR_3DSHADOW) around the client rect when WS_EX_WINDOWEDGE is set and
            // DWMWA_COLOR_NONE hides DWM's own border. Fill that ring dark instead.
            if msg == WM_NCPAINT {
                paint_nc_border(hwnd);
                return LRESULT(0);
            }
            if msg == WM_NCACTIVATE {
                let res = DefSubclassProc(hwnd, msg, w, LPARAM(-1));
                paint_nc_border(hwnd);
                return res;
            }
            if msg == WM_STYLECHANGING && w.0 as i32 == GWL_STYLE.0 && l.0 != 0 {
                (*(l.0 as *mut STYLESTRUCT)).styleNew &= !WS_CAPTION.0;
            } else if msg == WM_NCDESTROY {
                let _ = RemoveWindowSubclass(hwnd, Some(frame), id);
            }
            let res = DefSubclassProc(hwnd, msg, w, l);
            if msg == WM_DPICHANGED || msg == WM_DWMCOLORIZATIONCOLORCHANGED {
                apply_dwm_frame(hwnd);
                paint_nc_border(hwnd);
            } else if msg == WM_WINDOWPOSCHANGING
                && l.0 != 0
                && IsZoomed(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool()
            {
                clamp_maximized_windowpos(hwnd, &mut *(l.0 as *mut WINDOWPOS));
            } else if (msg == WM_DISPLAYCHANGE
                || (msg == WM_SETTINGCHANGE && w.0 == SPI_SETWORKAREA.0 as usize))
                && IsZoomed(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool()
            {
                refit_maximized_window(hwnd);
            }
            res
        }
    }

    pub(super) fn install(hwnd: HWND) {
        // SAFETY: installed on the owning UI thread. The callback holds no
        // borrowed state. Refresh just the frame, without activation or moves.
        unsafe {
            if !SetWindowSubclass(hwnd, Some(frame), 1, 0).as_bool() {
                return;
            }
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            if style & WS_CAPTION.0 != 0 {
                SetWindowLongW(hwnd, GWL_STYLE, (style & !WS_CAPTION.0) as i32);
                let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0,
                    SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
            }
            apply_dwm_frame(hwnd);
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
            paint_nc_border(hwnd);
        }
    }

    #[test]
    fn maximized_work_rect_respects_taskbar_secondary_monitors_and_autohide() {
        let mon = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
        let bottom_bar = RECT { left: 0, top: 0, right: 2560, bottom: 1392 };
        assert_eq!(maximized_work_rect(mon, bottom_bar, EDGE_BOTTOM), Some(bottom_bar));

        let top_bar = RECT { left: 0, top: 48, right: 2560, bottom: 1440 };
        assert_eq!(maximized_work_rect(mon, top_bar, 0), Some(top_bar));

        // Secondary monitor larger than a 1080p primary, positioned to the left with a bottom taskbar.
        let sec_mon = RECT { left: -2560, top: 0, right: 0, bottom: 1440 };
        let sec_work = RECT { left: -2560, top: 0, right: 0, bottom: 1392 };
        let work = maximized_work_rect(sec_mon, sec_work, 0).unwrap();
        assert_eq!(work, sec_work);

        let mut wp = WINDOWPOS {
            x: -2560,
            y: 0,
            cx: 2560,
            cy: 1440,
            flags: SET_WINDOW_POS_FLAGS(0),
            ..Default::default()
        };
        assert_eq!(proposed_rect(&wp, None), Some(sec_mon));
        apply_work_rect(&mut wp, work, None);
        assert_eq!((wp.x, wp.y, wp.cx, wp.cy), (-2560, 0, 2560, 1392));

        // Auto-hide taskbar reserves 1 px only when rcWork equals rcMonitor.
        assert_eq!(
            maximized_work_rect(mon, mon, EDGE_BOTTOM),
            Some(RECT { left: 0, top: 0, right: 2560, bottom: 1439 }),
        );
        assert_eq!(
            maximized_work_rect(mon, mon, EDGE_TOP | EDGE_LEFT),
            Some(RECT { left: 1, top: 1, right: 2560, bottom: 1440 }),
        );

        // No-move + no-size updates (e.g. z-order/activation) are ignored.
        let z_only = WINDOWPOS {
            flags: SWP_NOMOVE | SWP_NOSIZE,
            ..Default::default()
        };
        assert_eq!(proposed_rect(&z_only, Some(sec_mon)), None);
    }

    #[test]
    fn maximized_work_rect_rejects_empty_or_inverted_work_area() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert_eq!(
            maximized_work_rect(mon, RECT { left: 0, top: 0, right: 0, bottom: 1080 }, 0),
            None,
        );
        assert_eq!(
            maximized_work_rect(mon, RECT { left: 100, top: 0, right: 50, bottom: 1080 }, 0),
            None,
        );
        assert_eq!(
            maximized_work_rect(
                mon,
                mon,
                EDGE_LEFT | EDGE_TOP | EDGE_RIGHT | EDGE_BOTTOM,
            ),
            Some(RECT { left: 1, top: 1, right: 1919, bottom: 1079 }),
        );
    }

    #[test]
    fn proposed_rect_uses_current_bounds_for_partial_flags_and_rejects_empty() {
        let cur = RECT { left: 10, top: 20, right: 110, bottom: 220 };
        let nomove = WINDOWPOS {
            x: 999,
            y: 999,
            cx: 300,
            cy: 400,
            flags: SWP_NOMOVE,
            ..Default::default()
        };
        assert_eq!(
            proposed_rect(&nomove, Some(cur)),
            Some(RECT { left: 10, top: 20, right: 310, bottom: 420 }),
        );
        let nosize = WINDOWPOS {
            x: 50,
            y: 60,
            cx: 300,
            cy: 400,
            flags: SWP_NOSIZE,
            ..Default::default()
        };
        assert_eq!(
            proposed_rect(&nosize, Some(cur)),
            Some(RECT { left: 50, top: 60, right: 150, bottom: 260 }),
        );
        assert_eq!(proposed_rect(&nomove, None), None);
        assert_eq!(proposed_rect(&nosize, None), None);
        for (cx, cy) in [(0, 100), (100, 0), (-10, 100)] {
            let wp = WINDOWPOS {
                x: 0,
                y: 0,
                cx,
                cy,
                flags: SET_WINDOW_POS_FLAGS(0),
                ..Default::default()
            };
            assert_eq!(proposed_rect(&wp, None), None);
        }
    }

    #[test]
    fn apply_work_rect_updates_missing_move_or_size_only_when_bounds_differ() {
        let work = RECT { left: -2560, top: 0, right: 0, bottom: 1392 };
        let current = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
        let mut wp = WINDOWPOS {
            x: 100,
            y: 100,
            cx: 800,
            cy: 600,
            flags: SWP_NOMOVE | SWP_NOSIZE,
            ..Default::default()
        };
        apply_work_rect(&mut wp, work, Some(work));
        assert_eq!((wp.x, wp.y, wp.cx, wp.cy), (100, 100, 800, 600));
        assert_eq!(wp.flags, SWP_NOMOVE | SWP_NOSIZE);

        apply_work_rect(&mut wp, work, Some(current));
        assert_eq!((wp.x, wp.y, wp.cx, wp.cy), (-2560, 0, 2560, 1392));
        assert_eq!(wp.flags & (SWP_NOMOVE | SWP_NOSIZE), SET_WINDOW_POS_FLAGS(0));

        let mut wp = WINDOWPOS {
            x: 10,
            y: 20,
            cx: 30,
            cy: 40,
            flags: SWP_NOMOVE,
            ..Default::default()
        };
        let empty = RECT { left: 0, top: 0, right: 0, bottom: 100 };
        apply_work_rect(&mut wp, empty, None);
        assert_eq!((wp.x, wp.y, wp.cx, wp.cy), (10, 20, 30, 40));
        assert_eq!(wp.flags, SWP_NOMOVE);
    }

    #[test]
    fn hidden_frame_keeps_resize_controls_without_native_caption() {
        use windows::core::w;
        // SAFETY: a hidden test window on this thread, destroyed before return.
        unsafe {
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!(""),
                WS_OVERLAPPEDWINDOW, 20, 20, 1040, 700, None, None, None, None).unwrap();
            let initial = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let extended = GetWindowLongW(hwnd, GWL_EXSTYLE);
            assert_eq!(initial & WS_CAPTION.0, WS_CAPTION.0);
            install(hwnd);
            assert_eq!(GetWindowLongW(hwnd, GWL_STYLE) as u32, initial & !WS_CAPTION.0);
            for flags in [initial ^ WS_MAXIMIZEBOX.0, initial] {
                SetWindowLongW(hwnd, GWL_STYLE, flags as i32);
                assert_eq!(GetWindowLongW(hwnd, GWL_STYLE) as u32, flags & !WS_CAPTION.0);
            }
            assert_eq!(GetWindowLongW(hwnd, GWL_EXSTYLE), extended);
            // Windows 10 does not expose the corner preference.
            let mut corner = windows::Win32::Graphics::Dwm::DWMWCP_DEFAULT;
            if windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
                hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw mut corner).cast(),
                size_of_val(&corner) as u32,
            ).is_ok() {
                assert_eq!(corner, DWMWCP_ROUND);
            }
            assert!(!IsWindowVisible(hwnd).as_bool());
            DestroyWindow(hwnd).unwrap();
        }
    }

    #[test]
    fn hidden_maximized_window_clamps_to_monitor_work_area() {
        use windows::core::w;
        // SAFETY: a hidden, non-activating tool window on this thread, destroyed before return.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_OVERLAPPEDWINDOW | WS_MAXIMIZE,
                20,
                20,
                1040,
                700,
                None,
                None,
                None,
                None,
            ).unwrap();
            install(hwnd);

            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            assert!(GetMonitorInfoW(monitor, &mut info).as_bool());
            let mon = info.rcMonitor;
            let edges = if info.rcWork == mon {
                autohide_edges_for_monitor(mon)
            } else {
                0
            };
            let expected = maximized_work_rect(mon, info.rcWork, edges).unwrap();

            // Attempt to stretch the maximized captionless window over rcMonitor (covering the taskbar).
            SetWindowPos(
                hwnd,
                None,
                mon.left,
                mon.top,
                mon.right - mon.left,
                mon.bottom - mon.top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            ).unwrap();
            let mut actual = RECT::default();
            GetWindowRect(hwnd, &mut actual).unwrap();
            assert_eq!(actual, expected);
            assert!(!IsWindowVisible(hwnd).as_bool());

            DestroyWindow(hwnd).unwrap();
        }
    }

    #[test]
    fn hidden_window_refits_on_work_area_and_display_changes_only_when_maximized() {
        use windows::core::w;
        // SAFETY: hidden tool windows owned by this thread, never activated or shown.
        unsafe {
            for maximized in [false, true] {
                let mut style = WS_OVERLAPPEDWINDOW;
                if maximized {
                    style |= WS_MAXIMIZE;
                }
                let hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!(""),
                    style, 20, 20, 640, 480, None, None, None, None,
                ).unwrap();
                install(hwnd);
                let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                assert!(GetMonitorInfoW(monitor, &mut info).as_bool());
                let edges = if info.rcWork == info.rcMonitor {
                    autohide_edges_for_monitor(info.rcMonitor)
                } else {
                    0
                };
                let work = maximized_work_rect(info.rcMonitor, info.rcWork, edges).unwrap();
                for (msg, param) in [
                    (WM_SETTINGCHANGE, SPI_SETWORKAREA.0 as usize),
                    (WM_DISPLAYCHANGE, 32),
                ] {
                    // Bypass the usual WM_WINDOWPOSCHANGING clamp to simulate stale bounds.
                    SetWindowPos(
                        hwnd, None, work.left + 10, work.top + 10,
                        work.right - work.left - 20, work.bottom - work.top - 20,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING,
                    ).unwrap();
                    let mut stale = RECT::default();
                    GetWindowRect(hwnd, &mut stale).unwrap();
                    assert_ne!(stale, work);
                    assert_eq!(IsZoomed(hwnd).as_bool(), maximized);
                    let _ = SendMessageW(hwnd, WM_SETTINGCHANGE, None, None);
                    let mut actual = RECT::default();
                    GetWindowRect(hwnd, &mut actual).unwrap();
                    assert_eq!(actual, stale);

                    let _ = SendMessageW(hwnd, msg, Some(WPARAM(param)), None);
                    GetWindowRect(hwnd, &mut actual).unwrap();
                    assert_eq!(actual, if maximized { work } else { stale }, "msg={msg:#x}");
                    assert!(!IsWindowVisible(hwnd).as_bool());
                }
                DestroyWindow(hwnd).unwrap();
            }
        }
    }

    #[test]
    #[ignore = "exercises real ShowWindow(SW_SHOWMAXIMIZED) path which activates its window"]
    fn maximized_window_clamps_via_showwindow_without_covering_taskbar() {
        use windows::core::w;
        // SAFETY: an invisible alpha=0 tool window on this thread, destroyed before return.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                w!("STATIC"),
                w!(""),
                WS_OVERLAPPEDWINDOW,
                20,
                20,
                1040,
                700,
                None,
                None,
                None,
                None,
            ).unwrap();
            let _ = SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), 0, LWA_ALPHA);
            install(hwnd);

            // Real maximize path: Windows sets WS_MAXIMIZE before WM_WINDOWPOSCHANGING.
            let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
            assert!(IsZoomed(hwnd).as_bool());
            let mut actual = RECT::default();
            GetWindowRect(hwnd, &mut actual).unwrap();

            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            assert!(GetMonitorInfoW(monitor, &mut info).as_bool());
            let edges = if info.rcWork == info.rcMonitor {
                autohide_edges_for_monitor(info.rcMonitor)
            } else {
                0
            };
            let expected = maximized_work_rect(info.rcMonitor, info.rcWork, edges).unwrap();
            assert_eq!(actual, expected);

            // Minimizing a maximized window must still minimize cleanly (!IsIconic guard).
            let _ = ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
            assert!(IsIconic(hwnd).as_bool());

            // Restoring a minimized maximized window returns maximized and still clamped to rcWork.
            let _ = ShowWindow(hwnd, SW_RESTORE);
            assert!(IsZoomed(hwnd).as_bool());
            GetWindowRect(hwnd, &mut actual).unwrap();
            assert_eq!(actual, expected);

            // Unmaximizing back to normal must not clamp the restored rectangle.
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            assert!(!IsZoomed(hwnd).as_bool());
            GetWindowRect(hwnd, &mut actual).unwrap();
            assert_eq!(actual, RECT { left: 20, top: 20, right: 1060, bottom: 720 });

            DestroyWindow(hwnd).unwrap();
        }
    }
}
