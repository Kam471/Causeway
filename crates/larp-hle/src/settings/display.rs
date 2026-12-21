//! The window's display mode at the start. One row of the menu chooses it
//! (`display_mode`, kept in settings.ini): a window with its frame,
//! borderless, or full screen (also a borderless window over the whole
//! monitor; the layer has no exclusive full screen). At the start the first
//! of these that says a mode gives it:
//!
//! 1. `LARP_WINDOW_MODE`: a launcher, a `.bat`, or the row's variable;
//! 2. settings.ini's `display_mode` row (an in-game choice wins over the
//!    older launcher variable, as other settings.ini rows do here);
//! 3. `LARP_FULLSCREEN`, the older launcher variable (1/on borderless,
//!    0/off windowed), when no row was chosen;
//! 4. settings.ini's old `fullscreen` option (on borderless, off windowed),
//!    read once: it is taken out of the file at this start, whatever said the
//!    mode, and an explicit on/off it gave is written to the row;
//! 5. a window with its frame.
//!
//! While the title runs, the row and Alt+Enter switch the window, and the
//! row shows what the window is. Ported from clancy-larp v1.11.0 (`afc435e`,
//! `0d99dfd`; GPL-3.0-or-later), adapted to this tree's settings file and
//! switches.

use std::path::Path;

use larp_game::settings::Page;

/// The display-mode row's key in settings.ini.
pub(super) const ROW: &str = "display_mode";
/// The settings file's old key for borderless (on or off), moved to [`ROW`].
pub(super) const OLD_OPTION: &str = "fullscreen";
/// How the old option's comment begins in a settings file written with its defaults.
const OLD_ABOUT: &str = "; Fullscreen.";

/// Where the start's display mode came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DisplayFrom {
    /// `LARP_WINDOW_MODE`.
    Variable,
    /// `LARP_FULLSCREEN`.
    OldVariable,
    /// settings.ini's `display_mode` row.
    Menu,
    /// settings.ini's old `fullscreen` option.
    OldOption,
    /// Nothing said one: a window with its frame.
    Default,
}

/// The mode the window starts in (`windowed`, `borderless` or `fullscreen`)
/// and what said it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DisplayAtStart {
    pub mode: &'static str,
    pub from: DisplayFrom,
}

impl DisplayAtStart {
    /// What said the mode, for the log.
    pub fn said_by(&self) -> &'static str {
        match self.from {
            DisplayFrom::Variable => "LARP_WINDOW_MODE (the launcher or a .bat)",
            DisplayFrom::OldVariable => "LARP_FULLSCREEN",
            DisplayFrom::Menu => "the menu's display_mode (F10, Alt+Enter or the launcher)",
            DisplayFrom::OldOption => "the old fullscreen option of settings.ini",
            DisplayFrom::Default => "the default",
        }
    }
}

/// A display mode as `LARP_WINDOW_MODE` or the settings file writes it,
/// with the names the swap chain also takes; none for another text.
pub(super) fn mode_named(text: &str) -> Option<&'static str> {
    match text.trim().to_ascii_lowercase().as_str() {
        "windowed" | "window" => Some("windowed"),
        "borderless" | "borderless-fullscreen" | "borderless_fullscreen" => Some("borderless"),
        "fullscreen" | "full-screen" | "exclusive" => Some("fullscreen"),
        _ => None,
    }
}

/// The old option's value (or `LARP_FULLSCREEN`'s) as a mode: on
/// borderless, off windowed; none for `default` or another text.
fn old_switch(text: &str) -> Option<&'static str> {
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some("borderless"),
        "0" | "off" | "false" | "no" => Some("windowed"),
        _ => None,
    }
}

/// The row's numeric value for a mode (its choice's value in `SETTINGS`).
fn mode_value(mode: &str) -> f64 {
    match mode {
        "borderless" => 1.0,
        "fullscreen" => 2.0,
        _ => 0.0,
    }
}

/// The mode a row value (a choice's value or `None`, the default) names.
pub(super) fn mode_of(value: Option<f64>) -> &'static str {
    match value {
        Some(v) if v >= 1.5 => "fullscreen",
        Some(v) if v >= 0.5 => "borderless",
        _ => "windowed",
    }
}

/// The choice index of a mode in `display_mode`'s choices.
fn choice_index(mode: &str) -> usize {
    match mode {
        "borderless" => 1,
        "fullscreen" => 2,
        _ => 0,
    }
}

/// The start's mode from what each place says (a blank text says nothing):
/// `LARP_WINDOW_MODE` (`variable`), settings.ini's `display_mode` (`saved`),
/// `LARP_FULLSCREEN` (`old_variable`), and settings.ini's old `fullscreen`
/// option (`old_option`), first to last. A `LARP_WINDOW_MODE` it does not
/// know starts a window with its frame, as the swap chain takes it. In this
/// tree the launcher's older `LARP_FULLSCREEN=on` is always set by default,
/// so an explicit row chosen in the game goes before it (an in-game choice
/// wins over the launcher variable, as `launch.ps1` does for other rows).
pub(super) fn decide(
    variable: Option<&str>,
    old_variable: Option<&str>,
    saved: Option<&str>,
    old_option: Option<&str>,
) -> DisplayAtStart {
    fn said(v: Option<&str>) -> Option<&str> {
        v.filter(|v| !v.trim().is_empty())
    }
    if let Some(v) = said(variable) {
        return DisplayAtStart { mode: mode_named(v).unwrap_or("windowed"), from: DisplayFrom::Variable };
    }
    if let Some(mode) = said(saved).and_then(mode_named) {
        return DisplayAtStart { mode, from: DisplayFrom::Menu };
    }
    if let Some(mode) = said(old_variable).and_then(old_switch) {
        return DisplayAtStart { mode, from: DisplayFrom::OldVariable };
    }
    if let Some(mode) = said(old_option).and_then(old_switch) {
        return DisplayAtStart { mode, from: DisplayFrom::OldOption };
    }
    DisplayAtStart { mode: "windowed", from: DisplayFrom::Default }
}

/// The environment's value for the display-mode row, as the row's choice
/// text and numeric value: `LARP_WINDOW_MODE` first, then the older
/// `LARP_FULLSCREEN` (1/on borderless, 0/off windowed) when it gave the
/// start's mode (no row was chosen). Blank variables say nothing. Unknown
/// `LARP_WINDOW_MODE` text is the variable's still: windowed.
pub(super) fn env_value() -> Option<(String, f64)> {
    let nonblank = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
    if let Some(text) = nonblank("LARP_WINDOW_MODE") {
        let mode = mode_named(&text).unwrap_or("windowed");
        if mode_named(&text).is_none() {
            tracing::warn!("settings: LARP_WINDOW_MODE={text} is not windowed, borderless or fullscreen; windowed is used");
        }
        return Some((mode.to_owned(), mode_value(mode)));
    }
    // An explicit row in the game goes before the launcher's old variable.
    let from_old_variable = START
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|s| s.from == DisplayFrom::OldVariable);
    if !from_old_variable {
        return None;
    }
    let text = nonblank("LARP_FULLSCREEN")?;
    match old_switch(&text) {
        Some(mode) => Some((mode.to_owned(), mode_value(mode))),
        None => {
            tracing::warn!("settings: LARP_FULLSCREEN={text} is neither 1/on nor 0/off, not used");
            None
        }
    }
}

/// The variable that gives the display-mode row its environment value.
pub(super) fn env_var() -> Option<&'static str> {
    let nonblank = |name: &str| std::env::var(name).ok().is_some_and(|v| !v.trim().is_empty());
    if nonblank("LARP_WINDOW_MODE") {
        Some("LARP_WINDOW_MODE")
    } else if START
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|s| s.from == DisplayFrom::OldVariable)
        && nonblank("LARP_FULLSCREEN")
    {
        Some("LARP_FULLSCREEN")
    } else {
        None
    }
}

/// The start's mode as [`at_start`] decided it, for the row.
static START: std::sync::Mutex<Option<DisplayAtStart>> = std::sync::Mutex::new(None);

/// The mode the window started in, once [`at_start`] decided it.
fn start_mode() -> Option<&'static str> {
    START.lock().unwrap_or_else(|e| e.into_inner()).map(|s| s.mode)
}

/// The start's display mode ([`decide`]) for the settings file at
/// `settings` (none: only the variables count), said in the log. The old
/// option is taken out of the settings file here, and an explicit on/off
/// that chose the mode is written to the row, so from this start on only the
/// row keeps the mode; nothing is written unless `write`.
pub fn at_start(settings: Option<&Path>, write: bool) -> DisplayAtStart {
    let variable = std::env::var("LARP_WINDOW_MODE").ok();
    let old_variable = std::env::var("LARP_FULLSCREEN").ok();
    let text = settings.and_then(|p| std::fs::read_to_string(p).ok());
    let mut file = text.as_deref().map(super::file::File::parse);
    let last = |f: &super::file::File, key: &str| {
        f.entries()
            .filter(|e| super::file::same(e.key, key, super::file::aligned()))
            .last()
            .map(|e| e.value.to_owned())
    };
    let saved = file.as_ref().and_then(|f| last(f, ROW));
    let old_option = file.as_ref().and_then(|f| last(f, OLD_OPTION));
    let start = decide(variable.as_deref(), old_variable.as_deref(), saved.as_deref(), old_option.as_deref());
    if let Some(v) = old_variable.as_deref().filter(|v| !v.trim().is_empty() && old_switch(v).is_none()) {
        tracing::warn!("display mode: LARP_FULLSCREEN={v} is neither 1 nor 0, so it is not used");
    }
    if write && let (Some(settings), Some(file), Some(old)) = (settings, file.as_mut(), old_option.as_deref()) {
        move_old_option(settings, file, old, start);
    }
    println!("display mode   at the start: {} (from {})", start.mode, start.said_by());
    *START.lock().unwrap_or_else(|e| e.into_inner()) = Some(start);
    start
}

/// Whether the settings file (`file`, as the menu read it) still has the old
/// option: it could not be taken out (a file that cannot be written). The
/// row then keeps even a window explicitly (`display_mode = windowed`), so
/// the old option, after the row at the start, never counts again; said in
/// the log once.
pub(super) fn old_option_left(file: &super::file::File) -> bool {
    let left = file
        .entries()
        .any(|e| super::file::same(e.key, OLD_OPTION, super::file::aligned()));
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if left && !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
        println!(
            "display mode   the settings file still has `{OLD_OPTION}` (it could not be written): the row keeps even a window as display_mode = windowed, so that option does not count again"
        );
    }
    left
}

/// The old option (`old`, its value) taken out of the settings file at
/// `settings` (`file`, its lines) and, where it chose the start's mode
/// (`start`) explicitly, that written to the row.
fn move_old_option(settings: &Path, file: &mut super::file::File, old: &str, start: DisplayAtStart) {
    let explicit = start.from == DisplayFrom::OldOption && old_switch(old).is_some();
    if explicit {
        file.set(ROW, start.mode, Page::Picture);
    }
    file.remove(OLD_OPTION, OLD_ABOUT);
    match save_or_drop(settings, &file.text()) {
        Ok(()) => println!(
            "display mode   `{OLD_OPTION} = {old}` taken out of {}: {}",
            settings.display(),
            if explicit {
                if start.mode == "windowed" {
                    "the menu's display_mode is windowed now"
                } else {
                    "the menu's display_mode is borderless now"
                }
            } else {
                "the mode was said before it"
            }
        ),
        Err(e) => tracing::warn!(
            "display mode: {} not written ({e}), so `{OLD_OPTION} = {old}` stays there",
            settings.display()
        ),
    }
}

/// [`super::save`], and the new file it wrote taken away again where it could
/// not be put in place (a file that cannot be replaced), not left beside it.
fn save_or_drop(path: &Path, text: &str) -> std::io::Result<()> {
    super::save(path, text).inspect_err(|_| {
        let _ = std::fs::remove_file(path.with_extension("ini.new"));
    })
}

/// The name the row last gave a window over its monitor this run
/// (`borderless` or `fullscreen`), shown while the window is so.
static OVER: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

/// Remembers the over-the-monitor name last chosen in the row this run.
pub(super) fn note_chosen(mode: &'static str) {
    if mode != "windowed" {
        *OVER.lock().unwrap_or_else(|e| e.into_inner()) = Some(mode);
    }
}

/// The over-the-monitor name last chosen in the row this run.
pub(super) fn over() -> Option<&'static str> {
    *OVER.lock().unwrap_or_else(|e| e.into_inner())
}

/// The display mode the row shows: `start`, the mode the window started in,
/// until a window is shown; then what that window is (`borderless`, none
/// before it is shown): windowed with its frame, and without it, full
/// screen or borderless as last chosen in the row this run (`over`) or else
/// as at the start (borderless where it started windowed).
pub(super) fn shown_mode(borderless: Option<bool>, start: &'static str, over: Option<&'static str>) -> &'static str {
    match borderless {
        None => start,
        Some(false) => "windowed",
        Some(true) => over.unwrap_or(if start == "fullscreen" { "fullscreen" } else { "borderless" }),
    }
}

/// The mode the row shows now, from the start's mode, the row's last over
/// choice and the window actually shown (if any).
pub(super) fn row_mode(pick: Option<usize>) -> &'static str {
    let picked = match pick {
        Some(0) => "windowed",
        Some(1) => "borderless",
        Some(2) => "fullscreen",
        _ => "windowed",
    };
    let start = start_mode().unwrap_or(picked);
    shown_mode(larp_gpu::shown_borderless(), start, over())
}

/// The choice index for `mode` in `display_mode`'s choices.
pub(super) fn pick_of(mode: &str) -> usize {
    choice_index(mode)
}

#[cfg(test)]
mod tests {
    use super::{DisplayAtStart, DisplayFrom, decide, mode_named, old_switch, shown_mode};

    fn at(mode: &'static str, from: DisplayFrom) -> DisplayAtStart {
        DisplayAtStart { mode, from }
    }

    /// The launcher or a .bat goes first, then the menu's row (an in-game
    /// choice over the older launcher variable), then the old variable, then
    /// the old option, then the default.
    #[test]
    fn the_start_takes_the_variable_then_the_row_then_the_old_variable_then_the_old_option() {
        use DisplayFrom::*;
        // The .bat's borderless over a row and an old option that say windowed.
        assert_eq!(decide(Some("borderless"), None, Some("windowed"), Some("off")), at("borderless", Variable));
        // The launcher's Fullscreen over the old variable and the row.
        assert_eq!(decide(Some("fullscreen"), Some("0"), Some("windowed"), Some("off")), at("fullscreen", Variable));
        // An unknown LARP_WINDOW_MODE is still the variable's: a window, as the swap chain takes it.
        assert_eq!(decide(Some("foo"), None, Some("borderless"), None), at("windowed", Variable));
        // An explicit row chosen in the game wins over the older launcher
        // variable (launch.ps1 always sets LARP_FULLSCREEN=on by default).
        assert_eq!(decide(None, Some("1"), Some("windowed"), None), at("windowed", Menu));
        assert_eq!(decide(None, Some("0"), Some("fullscreen"), Some("on")), at("fullscreen", Menu));
        // With no row, LARP_FULLSCREEN: 1 borderless, 0 windowed, over the old option.
        assert_eq!(decide(None, Some("1"), None, Some("off")), at("borderless", OldVariable));
        assert_eq!(decide(None, Some("0"), Some("default"), Some("on")), at("windowed", OldVariable));
        // Neither 1 nor 0: not used.
        assert_eq!(decide(None, Some("maybe"), Some("fullscreen"), None), at("fullscreen", Menu));
        assert_eq!(decide(None, Some("maybe"), None, Some("on")), at("borderless", OldOption));
        // The row over the old option.
        assert_eq!(decide(None, None, Some("windowed"), Some("on")), at("windowed", Menu));
        assert_eq!(decide(None, None, Some("borderless"), Some("off")), at("borderless", Menu));
        // Blank variables say nothing (cmd's `set X= && ...`).
        assert_eq!(decide(Some(" "), Some(""), Some("fullscreen"), None), at("fullscreen", Menu));
    }

    /// The old option counts only where nothing else says a mode: on is
    /// borderless, off a window, default nothing.
    #[test]
    fn the_old_option_moves_only_where_nothing_else_says_the_mode() {
        use DisplayFrom::*;
        assert_eq!(decide(None, None, None, Some("on")), at("borderless", OldOption));
        assert_eq!(decide(None, None, None, Some("off")), at("windowed", OldOption));
        assert_eq!(decide(None, None, None, Some("default")), at("windowed", Default));
        assert_eq!(decide(None, None, None, None), at("windowed", Default));
        // An unknown row value is as none.
        assert_eq!(decide(None, None, Some("huge"), Some("on")), at("borderless", OldOption));
    }

    #[test]
    fn the_names_the_swap_chain_takes() {
        for (text, mode) in [
            ("Windowed", Some("windowed")),
            ("borderless-fullscreen", Some("borderless")),
            ("borderless_fullscreen", Some("borderless")),
            (" FULLSCREEN ", Some("fullscreen")),
            ("exclusive", Some("fullscreen")),
            ("", None),
            ("on", None),
        ] {
            assert_eq!(mode_named(text), mode, "{text:?}");
        }
        assert_eq!(old_switch("1"), Some("borderless"));
        assert_eq!(old_switch("OFF"), Some("windowed"));
        assert_eq!(old_switch("default"), None);
    }

    /// The display-mode row shows what the window is: the start's mode
    /// before a window is shown, then windowed with its frame, and without
    /// it the name last chosen in the row, else the start's (borderless for
    /// a start windowed: Alt+Enter or another switch took it over).
    #[test]
    fn the_display_row_shows_what_the_window_is() {
        for start in ["windowed", "borderless", "fullscreen"] {
            assert_eq!(shown_mode(None, start, None), start);
            assert_eq!(shown_mode(None, start, Some("fullscreen")), start);
            assert_eq!(shown_mode(Some(false), start, None), "windowed");
            assert_eq!(shown_mode(Some(false), start, Some("fullscreen")), "windowed");
            assert_eq!(shown_mode(Some(true), start, Some("borderless")), "borderless");
            assert_eq!(shown_mode(Some(true), start, Some("fullscreen")), "fullscreen");
        }
        assert_eq!(shown_mode(Some(true), "borderless", None), "borderless");
        assert_eq!(shown_mode(Some(true), "fullscreen", None), "fullscreen");
        assert_eq!(shown_mode(Some(true), "windowed", None), "borderless");
    }

    /// The old option is taken out of a settings file written with its
    /// defaults with its comment; another option and a comment of the
    /// player's stay.
    #[test]
    fn the_old_option_is_taken_out_with_its_comment() {
        let text = "[picture]\n\n; Exposure. x\n; Values: y\nexposure = default\n\n; Fullscreen. The window as a borderless one.\n; Values: default, off, on.\nfullscreen = off\n\n; HDR10 output. z\nhdr = default\n";
        let mut file = super::super::file::File::parse(text);
        assert!(file.remove(super::OLD_OPTION, super::OLD_ABOUT));
        assert_eq!(file.text(), "[picture]\n\n; Exposure. x\n; Values: y\nexposure = default\n\n; HDR10 output. z\nhdr = default\n");
        let mut mine = super::super::file::File::parse("; mine\nfullscreen = on\nhdr = on\n");
        assert!(mine.remove(super::OLD_OPTION, super::OLD_ABOUT));
        assert_eq!(mine.text(), "; mine\nhdr = on\n");
        assert!(!mine.remove(super::OLD_OPTION, super::OLD_ABOUT));
    }

    /// The whole start in files: an old `on` with no row becomes the row's
    /// borderless and leaves the settings file; at the next start the row
    /// says it. An explicit old `off` becomes the row's windowed so the old
    /// choice stays kept. `default` is only taken out.
    #[test]
    fn an_old_on_becomes_the_rows_borderless_once() {
        let dir = std::env::temp_dir().join(format!("larp-display-move-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let value = |path: &std::path::Path, key: &str| {
            let text = std::fs::read_to_string(path).ok()?;
            let file = super::super::file::File::parse(&text);
            file.entries().filter(|e| e.key == key).last().map(|e| e.value.to_owned())
        };
        for (old, after, row, next) in [
            (
                "on",
                "[picture]\nhdr = on\ndisplay_mode = borderless\n",
                Some("borderless"),
                at("borderless", DisplayFrom::Menu),
            ),
            (
                "off",
                "[picture]\nhdr = on\ndisplay_mode = windowed\n",
                Some("windowed"),
                at("windowed", DisplayFrom::Menu),
            ),
            ("default", "[picture]\nhdr = on\n", None, at("windowed", DisplayFrom::Default)),
        ] {
            let settings = dir.join("settings.ini");
            std::fs::write(&settings, format!("[picture]\n\n; Fullscreen. a\n; Values: b\nfullscreen = {old}\nhdr = on\n")).unwrap();
            let text = std::fs::read_to_string(&settings).unwrap();
            let mut file = super::super::file::File::parse(&text);
            let start = decide(None, None, None, Some(old));
            super::move_old_option(&settings, &mut file, old, start);
            let settings_after = std::fs::read_to_string(&settings).unwrap();
            let row_after = value(&settings, super::ROW);
            let next_after = decide(None, None, row_after.as_deref(), None);
            let want_from = if old == "default" { DisplayFrom::Default } else { DisplayFrom::OldOption };
            assert_eq!(start, at(if old == "on" { "borderless" } else { "windowed" }, want_from), "{old}");
            assert_eq!(settings_after, after, "{old}");
            assert_eq!(row_after.as_deref(), row, "{old}");
            assert_eq!(next_after, next, "{old}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
