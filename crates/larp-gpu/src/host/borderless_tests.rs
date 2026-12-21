    use super::{Borderless, should_switch};

    /// The window's switches decided in one place: only when the window is
    /// not the mode asked for. A menu option left asking for the other mode
    /// switches once and never again, even with queued asks.
    #[test]
    fn the_window_never_switches_back_and_forth() {
        let run = |mut borderless: bool, desired: &[bool]| {
            let mut switches = 0;
            for &want in desired {
                if should_switch(borderless, want) {
                    borderless = !borderless;
                    switches += 1;
                }
            }
            (switches, borderless)
        };
        // The reported case: the old option saved off with the start in
        // borderless: the start wins once, the off ask switches back once,
        // and the rest of the messages leave it alone.
        assert_eq!(run(false, &[true, true, true]), (1, true));
        assert_eq!(run(true, &[false, false, false, false]), (1, false));
        // Desired off with the window already framed: nothing switches.
        assert_eq!(run(false, &[false; 200]), (0, false));
        // Desired on with the window borderless: nothing switches.
        assert_eq!(run(true, &[true; 200]), (0, true));
        // Alternating asks settle at the latest mode, one switch each.
        assert_eq!(run(false, &[true, false, true, false]), (4, false));
        // A stale ask equal to the window's mode switches nothing.
        assert!(!should_switch(false, false));
        assert!(!should_switch(true, true));
        assert!(should_switch(false, true));
        assert!(should_switch(true, false));
    }

    fn short(exact: bool, composed: bool, wine: bool) -> bool {
        Borderless {
            exact,
            composed,
            wine,
        }
        .stays_short()
    }

    #[test]
    fn windows_keeps_a_pixel_off_only_for_composed_flip() {
        assert!(short(false, true, false));
        assert!(!short(false, false, false));
        assert!(!short(true, true, false));
    }

    #[test]
    fn wine_covers_its_monitor_exactly() {
        // winex11 sets _NET_WM_STATE_FULLSCREEN only for a window that
        // covers its whole monitor.
        assert!(!short(false, true, true));
        assert!(!short(false, false, true));
        assert!(!short(true, true, true));
    }
