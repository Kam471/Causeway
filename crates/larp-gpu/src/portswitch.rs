//! Reads the on/off switches of ported changes (`LARP_VODKA_*`): on unless set to `0` or `off`.

/// Whether a switch value leaves its port on: unset, or anything but `0` / `off` (any case).
pub(crate) fn on(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some(v) if v == "0" || v.eq_ignore_ascii_case("off"))
}

/// Reads the environment variable `name` through [`on`].
pub(crate) fn env_on(name: &str) -> bool {
    let on = on(std::env::var(name).ok().as_deref());
    // Callers read it once (a `OnceLock`): one line per switch.
    if on {
        tracing::info!("{name}: on by default ({name}=0 turns it off)");
    } else {
        tracing::info!("{name}: off ({name}=0)");
    }
    on
}

#[cfg(test)]
mod tests {
    use super::on;

    #[test]
    fn unset_is_on() {
        assert!(on(None));
    }

    #[test]
    fn zero_and_off_are_off() {
        for v in ["0", "off", "OFF", " Off ", " 0"] {
            assert!(!on(Some(v)), "{v:?}");
        }
    }

    #[test]
    fn anything_else_is_on() {
        for v in ["1", "on", "true", ""] {
            assert!(on(Some(v)), "{v:?}");
        }
    }
}
