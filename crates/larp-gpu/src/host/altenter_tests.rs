    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{AssociationTarget, association_targets, exclusive_after_event, wants_fullscreen_check, WM_ACTIVATE, WM_SIZE};

    #[test]
    fn dxgi_recovery_queries_once_per_event_and_requires_exclusive_mode() {
        let pending = AtomicBool::new(false);
        for state in [None, Some(false), Some(true)] {
            assert!(!exclusive_after_event(&pending, || panic!("unexpected DXGI query")));
            pending.store(true, Ordering::Relaxed);
            assert_eq!(exclusive_after_event(&pending, || state), state == Some(true));
            assert!(!pending.load(Ordering::Relaxed));
        }
    }

    #[test]
    fn association_targets_cover_proxy_plain_and_distinct_parent_once_each() {
        use AssociationTarget::{Factory, Parent, Plain};
        // No Streamline proxy: the plain factory is the one used.
        assert_eq!(association_targets(Some(10), 10, Some(10)), [Factory]);
        assert_eq!(association_targets(Some(10), 10, None), [Factory]);
        assert_eq!(association_targets(None, 10, None), [Factory]);
        // Streamline proxy in front: both identities, plus a distinct parent.
        assert_eq!(association_targets(Some(10), 20, Some(10)), [Factory, Plain]);
        assert_eq!(association_targets(Some(10), 20, Some(20)), [Factory, Plain]);
        assert_eq!(association_targets(Some(10), 20, Some(30)), [Factory, Plain, Parent]);
        assert_eq!(association_targets(Some(0), 20, Some(0)), [Factory]);
    }

    #[test]
    fn fullscreen_check_only_for_the_shown_window_on_activate_or_size() {
        assert!(wants_fullscreen_check(7, 7, WM_ACTIVATE));
        assert!(wants_fullscreen_check(7, 7, WM_SIZE));
        assert!(!wants_fullscreen_check(7, 7, 0x000F));
        assert!(!wants_fullscreen_check(8, 7, WM_SIZE));
        assert!(!wants_fullscreen_check(0, 0, WM_SIZE));
        assert!(!wants_fullscreen_check(7, 0, WM_ACTIVATE));
    }
