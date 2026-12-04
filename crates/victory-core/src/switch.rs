//! The `VICTORY_*` on/off switches for the crates below `victory-gpu` (the loader, the console layer, the app).
//!
//! The same two meanings as `victory-gpu`'s `asked_for!` and `toggled!`, so that a switch means one thing in every
//! crate: [`asked_for!`](crate::asked_for) is on only when the value is exactly `1`, [`toggled!`](crate::toggled) is
//! on unless the value is exactly `0`. Each call site reads its variable once and keeps the answer, as the
//! hand-written `static ON: OnceLock<bool>` reads did. Unlike `victory-gpu`'s, these do not follow `VICTORY_AB`.

use std::ffi::OsStr;

/// Whether a value asks for an off-by-default switch: exactly `1`.
#[doc(hidden)]
pub fn asked(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v == "1")
}

/// Whether a value leaves an on-by-default switch on: anything but exactly `0`, unset included.
#[doc(hidden)]
pub fn not_zero(value: Option<&OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

/// An off-by-default switch: on only when its variable is `1`, read once.
#[macro_export]
macro_rules! asked_for {
    ($name:literal) => {{
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| $crate::switch::asked(std::env::var_os($name).as_deref()))
    }};
}

/// An on-by-default switch: on unless its variable is `0`, read once.
#[macro_export]
macro_rules! toggled {
    ($name:literal) => {{
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| $crate::switch::not_zero(std::env::var_os($name).as_deref()))
    }};
}

#[cfg(test)]
mod tests {
    use super::{asked, not_zero};
    use std::ffi::OsStr;

    #[test]
    fn asked_only_by_exactly_one() {
        assert!(asked(Some(OsStr::new("1"))));
        for value in [None, Some(""), Some("0"), Some("2"), Some(" 1"), Some("1 "), Some("true")] {
            assert!(!asked(value.map(OsStr::new)), "{value:?}");
        }
    }

    #[test]
    fn left_on_by_anything_but_exactly_zero() {
        assert!(!not_zero(Some(OsStr::new("0"))));
        for value in [None, Some(""), Some("1"), Some("2"), Some(" 0"), Some("0 "), Some("00")] {
            assert!(not_zero(value.map(OsStr::new)), "{value:?}");
        }
    }

    #[test]
    fn the_macros_read_once() {
        // A name nothing else reads; set before the first read, changed after it.
        const NAME: &str = "VICTORY_CORE_SWITCH_TEST_ONCE";
        fn read() -> (bool, bool) {
            (crate::asked_for!("VICTORY_CORE_SWITCH_TEST_ONCE"), crate::toggled!("VICTORY_CORE_SWITCH_TEST_ONCE"))
        }
        // SAFETY: only this test reads or writes this variable.
        unsafe { std::env::set_var(NAME, "1") };
        assert_eq!(read(), (true, true));
        // SAFETY: as above.
        unsafe { std::env::set_var(NAME, "0") };
        assert_eq!(read(), (true, true));
        // SAFETY: as above.
        unsafe { std::env::remove_var(NAME) };
    }
}
