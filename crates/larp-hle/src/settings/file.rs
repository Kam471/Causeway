//! The settings file: an ini of `key = value` lines under `[section]`
//! headers, with `;` or `#` comments. Kept as its lines, so that a value
//! changed from the menu replaces its one line and every comment stays.

use larp_game::settings::{Page, SETTINGS, Setting, When};

pub(super) struct File {
    lines: Vec<String>,
}

/// One `key = value` line: its number (from 1), the key and the value,
/// trimmed, without an inline comment.
pub(super) struct Entry<'a> {
    pub(super) line: usize,
    pub(super) key: &'a str,
    pub(super) value: &'a str,
}

/// A line's key and value, if it is a `key = value` line.
fn entry(line: &str) -> Option<(&str, &str)> {
    entry_with(line, aligned())
}

pub(super) fn aligned() -> bool {
    static ORDER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ORDER.get_or_init(|| larp_core::switch_on("LARP_F10_ORDER"))
}

pub(super) fn same(key: &str, other: &str, align: bool) -> bool {
    if align {
        key.eq_ignore_ascii_case(other)
    } else {
        key == other
    }
}

fn entry_with(line: &str, align: bool) -> Option<(&str, &str)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with([';', '#', '[']) {
        return None;
    }
    let (key, value) = t.split_once('=')?;
    let value = value.split([';', '#']).next().unwrap_or("");
    let value = value.trim();
    let value = if align {
        value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
            .unwrap_or(value)
            .trim()
    } else {
        value
    };
    Some((key.trim(), value))
}

/// The key and the byte range of its value in the line, excluding whitespace
/// and any trailing comment, so a menu change keeps indentation and comments.
fn entry_range(line: &str) -> Option<(&str, std::ops::Range<usize>)> {
    let t = line.trim_start();
    if t.is_empty() || t.starts_with([';', '#', '[']) {
        return None;
    }
    let (key, rest) = t.split_once('=')?;
    let rest_start = line.len() - t.len() + key.len() + 1;
    let value = rest.trim_start();
    let start = rest_start + (rest.len() - value.len());
    let value = value.split([';', '#']).next()?.trim_end();
    Some((key.trim(), start..start + value.len()))
}

#[test]
fn quoted_menu_overrides_and_final_defaults_match_the_launch_script() {
    for (line, expected) in [
        ("Frame_Rate = '40' ; note", "40"),
        ("frame_rate = \" 60 \"# comment", "60"),
        ("frame_rate = 30", "30"),
        ("FrAmE_RaTe = 'default'", "default"),
    ] {
        let (key, value) = entry_with(line, true).unwrap();
        assert!(same(key, "frame_rate", true));
        assert_eq!(value, expected);
    }
    assert_eq!(
        entry_with("Frame_Rate = '40'", false),
        Some(("Frame_Rate", "'40'"))
    );
    assert!(!same("Frame_Rate", "frame_rate", false));
    assert_eq!(
        entry_with("frame_rate = \"40'", true),
        Some(("frame_rate", "\"40'"))
    );
}

/// The section a page's options are in.
pub(super) fn section(page: Page) -> &'static str {
    match page {
        Page::Picture => "picture",
        Page::Untested => "untested",
    }
}

/// `LARP_SETTINGS_REREAD` (default on; `0`/`off` = the menu writes its own
/// copy of the file, read at the start, over whatever is on disk): before
/// the menu (F10, the first-person key, an import) saves the file, it takes
/// the file as it is on disk now, so the edits of another program made while
/// the title runs (native-settings, `LARP_VISE`) are kept.
pub(super) fn reread() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_SETTINGS_REREAD"))
}

// Windows PowerShell and the launcher accept CR, LF and CRLF. Keep
// the existing split for old installs and avoid allocating a second file.
fn file_lines(text: &str, align: bool) -> Vec<String> {
    if !align || !text.as_bytes().contains(&b'\r') {
        return text.lines().map(str::to_owned).collect();
    }
    text.split_terminator('\n')
        .flat_map(|line| line.strip_suffix('\r').unwrap_or(line).split('\r'))
        .map(str::to_owned)
        .collect()
}

#[test]
fn menu_lines_follow_powershell_endings_and_keep_empty_rows() {
    for ending in ["\n", "\r\n", "\r"] {
        let body = ["[picture]", "", "frame_rate=40", "Frame_Rate=default"];
        let text = body.join(ending);
        assert_eq!(file_lines(&text, true), body);
        assert_eq!(file_lines(&format!("{text}{ending}"), true), body);
    }
    assert!(file_lines("", true).is_empty());
    assert_eq!(file_lines("a\r\r\nb\nc\r", true), ["a", "", "b", "c"]);
    assert_eq!(file_lines("a\rb", false), ["a\rb"]);
}

impl File {
    pub(super) fn parse(text: &str) -> File {
        // `LARP_SETTINGS_BOM` (on unless `0`/`off`): skip a leading byte order
        // mark, which would hide the first key. Source larpcity ae0c39c2.
        static BOM: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let text = if *BOM.get_or_init(|| larp_core::switch_on("LARP_SETTINGS_BOM")) {
            text.trim_start_matches('\u{FEFF}')
        } else {
            text
        };
        File {
            lines: file_lines(text, aligned()),
        }
    }

    /// Lines that are not entries, comments, blank or a section header.
    pub(super) fn strays(&self) -> impl Iterator<Item = usize> + '_ {
        self.lines.iter().enumerate().filter_map(|(i, l)| {
            let t = l.trim();
            let plain = t.is_empty()
                || t.starts_with([';', '#'])
                || (t.starts_with('[') && t.ends_with(']'));
            (!plain && entry(l).is_none()).then_some(i + 1)
        })
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = Entry<'_>> {
        self.lines.iter().enumerate().filter_map(|(i, l)| {
            entry(l).map(|(key, value)| Entry {
                line: i + 1,
                key,
                value,
            })
        })
    }

    /// Update the key's last line in place, replacing only its value so every
    /// comment and spacing stays; a key the file does not have goes at the end
    /// of its section, a section it does not have at the end of the file.
    pub(super) fn set(&mut self, key: &str, value: &str, page: Page) {
        for line in self.lines.iter_mut().rev() {
            if let Some((k, range)) = entry_range(line)
                && same(k, key, aligned())
            {
                line.replace_range(range, value);
                return;
            }
        }
        let line = format!("{key} = {value}");
        let header = format!("[{}]", section(page));
        match self.lines.iter().position(|l| l.trim() == header) {
            Some(start) => {
                // After the section's last entry, or its header.
                let end = self.lines[start + 1..]
                    .iter()
                    .position(|l| l.trim().starts_with('['))
                    .map_or(self.lines.len(), |n| start + 1 + n);
                let after = (start + 1..end)
                    .rev()
                    .find(|&i| entry(&self.lines[i]).is_some())
                    .unwrap_or(start);
                self.lines.insert(after + 1, line);
            }
            None => {
                self.lines.push(String::new());
                self.lines.push(header);
                self.lines.push(line);
            }
        }
    }

    /// The file as it is on disk now (`disk`, a read of it) in place of the
    /// lines read at the start, when that read worked; else nothing changes.
    /// So a line another program wrote while the title runs (native-settings
    /// in the game's own Settings screen) stays when the menu saves.
    pub(super) fn reread(&mut self, disk: std::io::Result<String>) {
        if let Ok(text) = disk {
            *self = File::parse(&text);
        }
    }

    /// Takes every `key = value` line of `key` out; with the last one, the
    /// comment written above it when the file was made (its first line
    /// starts with `about`, as [`default_text`] wrote it) and the blank line
    /// before that comment. A comment of another kind stays. False if the
    /// file has no such line.
    pub(super) fn remove(&mut self, key: &str, about: &str) -> bool {
        let mut removed = false;
        while let Some(i) = self
            .lines
            .iter()
            .rposition(|l| entry(l).is_some_and(|(k, _)| same(k, key, aligned())))
        {
            let mut first = i;
            while first > 0 && self.lines[first - 1].trim_start().starts_with(';') {
                first -= 1;
            }
            if first == i || !self.lines[first].trim_start().starts_with(about) {
                first = i;
            } else if first > 0 && self.lines[first - 1].trim().is_empty() {
                first -= 1;
            }
            self.lines.drain(first..=i);
            removed = true;
        }
        removed
    }

    pub(super) fn text(&self) -> String {
        let mut text = self.lines.join("\n");
        text.push('\n');
        text
    }
}

/// The values an option takes, for its comment and for a warning.
pub(super) fn values(setting: &Setting) -> String {
    let numbers: Vec<Option<i64>> = setting
        .choices
        .iter()
        .map(|c| c.text.parse::<i64>().ok().filter(|&n| n as f64 == c.value))
        .collect();
    let consecutive = numbers.len() > 4
        && numbers.iter().all(Option::is_some)
        && numbers
            .windows(2)
            .all(|w| w[1].unwrap() == w[0].unwrap() + 1);
    if consecutive {
        return format!(
            "default, {} to {}",
            setting.choices[0].text,
            setting.choices[setting.choices.len() - 1].text
        );
    }
    let mut out = String::from("default");
    for c in setting.choices {
        out.push_str(", ");
        out.push_str(c.text);
    }
    out
}

/// When a change takes effect, as the file's comments and the menu say it.
pub(super) fn when(when: When) -> String {
    match when {
        When::Now => "Takes effect at once.".into(),
        When::Reset => "Takes effect at once: the title makes its renderer's resources again.".into(),
        When::Start(why) => format!("Takes effect at the next start ({why})."),
    }
}

/// Localised version of [`when`] for the F10 overlay menu.
pub(super) fn when_localized(when: When) -> String {
    match when {
        When::Now => larp_core::i18n::text("menu.effect.now").to_owned(),
        When::Reset => larp_core::i18n::text("menu.effect.reset").to_owned(),
        When::Start(why) => larp_core::i18n::format("menu.effect.start", &[&localize_start_reason(why)]),
    }
}

fn localize_start_reason(why: &str) -> &str {
    let key = match why {
        "the title makes its window and back buffers at this size once, at start" => "setting.start_reason.resolution",
        "no hook of the condition of the settings manager's update" => "setting.start_reason.no_update_hook",
        "neither DLSS nor FSR is there, or no hook of the title's frame reset" => "setting.start_reason.no_upscaler_or_reset",
        _ => return why,
    };
    larp_core::i18n::text(key)
}

/// The file as it is written when there is none: every option at its
/// default, which leaves the title's own values.
pub(super) fn default_text() -> String {
    let mut out = String::from(
        "; The compatibility layer's settings for this title: the title's graphics settings, which the
; console build has no menu for, and the layer's own options.
;
; `default` leaves the title's own value (the layer's, for one of the layer's options): with every key at
; default this file changes nothing. The menu over the game (F10) shows the same options and writes
; each change here at once, keeping these comments. An environment variable that sets the same thing
; (each option's comment names it) wins over this file. Unknown keys and values not listed are
; reported in the log and ignored.
",
    );
    for page in [Page::Picture, Page::Untested] {
        out.push('\n');
        match page {
            Page::Picture => out.push_str("; Settings whose effect was read in the title's code.\n"),
            Page::Untested => out.push_str(
                "; Untested: settings the title reads whose effect on this host is not known. Quality levels:\n\
                 ; low, medium, high, ultra.\n",
            ),
        }
        out.push_str(&format!("[{}]\n", section(page)));
        for s in SETTINGS.iter().filter(|s| s.page == page && !s.at_launch() && larp_game::settings::active(s)) {
            out.push('\n');
            out.push_str(&format!("; {}. {}\n", s.label, s.about));
            let when = if s.works() { when(s.when) } else { "Not working yet: nothing in the game reads it.".to_owned() };
            let mut tail = format!("Values: {}. {when}", values(s));
            if let Some(var) = s.env {
                tail.push_str(&format!(" {var} wins over it."));
            }
            out.push_str(&format!("; {tail}\n"));
            out.push_str(&format!("{} = default\n", s.key));
        }
    }
    out
}

#[cfg(test)]
mod bom_tests {
    use super::*;

    #[test]
    fn a_byte_order_mark_does_not_hide_the_first_line() {
        let file = File::parse("\u{FEFF}upscaler = fsr ; comment\n[picture]\nreflex = on\n");
        let entries: Vec<(&str, &str)> = file.entries().map(|e| (e.key, e.value)).collect();
        assert_eq!(entries, [("upscaler", "fsr"), ("reflex", "on")]);
        assert_eq!(file.strays().count(), 0);
    }
}

#[cfg(test)]
mod reread_tests {
    use super::*;

    /// A line another program wrote after the start stays when the menu sets its own.
    #[test]
    fn a_reread_keeps_the_other_programs_line() {
        let mut file = File::parse("[picture]\nreflex = on\nupscaler = default\n");
        file.reread(Ok("[picture]\nreflex = off\nupscaler = default\n".to_owned()));
        file.set("upscaler", "dlss", Page::Picture);
        assert_eq!(file.text(), "[picture]\nreflex = off\nupscaler = dlss\n");
    }

    /// A failed read keeps the lines read at the start.
    #[test]
    fn a_failed_reread_keeps_the_start_copy() {
        let mut file = File::parse("[picture]\nreflex = on\n");
        file.reread(Err(std::io::Error::other("gone")));
        assert_eq!(file.text(), "[picture]\nreflex = on\n");
    }

    #[test]
    fn a_set_replaces_only_the_value_and_keeps_inline_comments() {
        let text = "[picture]\nhdr = on ; earlier\n\thdr\t=  off\t# old = off\nfov=80; note\n";
        let mut file = File::parse(text);
        file.set("hdr", "default", Page::Picture);
        file.set("fov", "85", Page::Picture);
        assert_eq!(
            file.text(),
            "[picture]\nhdr = on ; earlier\n\thdr\t=  default\t# old = off\nfov=85; note\n"
        );
        assert_eq!(file.entries().last().unwrap().value, "85");
    }
}
