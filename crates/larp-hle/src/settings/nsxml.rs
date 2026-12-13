//! `LARP_NS_XML`: the `NativeSettings.xml` that native-settings (rdtg,
//! git.gtahub.st/rdtg/native-settings, GPL-3.0; its VISE edition, loaded by
//! `crate::vise`) reads beside its `.asi`, written from this build's own
//! options ([`SETTINGS`]): one row per option of `settings.ini`, with the
//! file's own key and values, so the game's Settings screen shows and writes
//! exactly what this layer reads. native-settings' own XML lists the options
//! of another LARP build, most of which this one does not have.
//!
//! The XML's layout (the `native-settings` root, `tab`, `section`, `row` and
//! `choice`, their attributes and limits) is native-settings'
//! `CUSTOM_SETTINGS_XML.md`; nothing of its code is here.

use std::path::Path;

use larp_game::settings::{Page, SETTINGS, Setting, When};

/// The line that marks a file this layer wrote: one that has it is written
/// again at each start; one without it is the player's and is left alone.
pub(crate) const MARK: &str = "causeway-generated";

/// native-settings' limits: a row's help, choices per row.
const MAX_HELP: usize = 2048;
const MAX_CHOICES: usize = 128;

/// `text` for an XML attribute value.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\r' | '\n' | '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// What native-settings takes as a key or a variable's name.
fn plain_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 112 && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// What native-settings takes as a choice's value.
fn plain_value(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 && !value.contains(['\0', '\r', '\n', ';', '#'])
}

/// At most `max` bytes of `text`, cut at a character.
fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The row's help: what it does, when it takes effect, the variable that wins.
fn help(s: &Setting) -> String {
    let mut help = s.about.to_owned();
    // Written to the file by the game's screen: read by the layer at the next start.
    help.push_str(match s.when {
        When::Start(_) => " Takes effect at the next start.",
        When::Now | When::Reset => " Takes effect at the next start (F10 changes it at once).",
    });
    if let Some(var) = s.env {
        help.push_str(&format!(" {var} given at the launch wins over it."));
    }
    cut(&help, MAX_HELP).to_owned()
}

/// One option's row, or `None` for one native-settings could not take.
fn row(s: &Setting) -> Option<String> {
    if !plain_key(s.key) {
        return None;
    }
    let mut seen = vec!["default".to_owned()];
    let mut choices = String::from("        <choice value=\"default\" label=\"Default\" />\n");
    for c in s.choices.iter().take(MAX_CHOICES - 1) {
        let lower = c.text.to_ascii_lowercase();
        if !plain_value(c.text) || seen.contains(&lower) {
            continue;
        }
        seen.push(lower);
        choices.push_str(&format!("        <choice value=\"{0}\" label=\"{0}\" />\n", escape(c.text)));
    }
    if seen.len() < 2 {
        return None;
    }
    let env = s.env.filter(|v| v.starts_with("LARP_") && plain_key(v)).map(|v| format!(" env=\"{v}\"")).unwrap_or_default();
    Some(format!(
        "      <row label=\"{}\" help=\"{}\" mode=\"restart\" file=\"settings\" key=\"{}\"{env} kind=\"choice\" default=\"default\" default-label=\"Default\">\n{choices}      </row>\n",
        escape(s.label),
        escape(&help(s)),
        s.key,
    ))
}

/// The whole file. `data_dir`: the folder whose title folder holds the
/// `settings.ini` this layer reads (native-settings' `data-dir`), so its
/// edits land in that very file; `None` leaves native-settings' own rule
/// (`LARP_DATA_DIR`, else `%LOCALAPPDATA%\larp\data`).
pub(crate) fn xml(data_dir: Option<&Path>) -> String {
    let data_dir = data_dir
        .and_then(|d| d.to_str())
        .map(|d| format!(" data-dir=\"{}\"", escape(d)))
        .unwrap_or_default();
    let mut out = format!(
        "<?xml version='1.0' encoding='utf-8'?>\n<native-settings version=\"1\"{data_dir}>\n  \
         <!-- {MARK}: written by the layer (LARP_NS_XML) from this build's settings at each start. \
         Remove this line to keep your own edits. -->\n  <tab type=\"custom\" label=\"Causeway\">\n"
    );
    for (page, label) in [(Page::Picture, "Picture"), (Page::Untested, "Untested")] {
        let rows: String = SETTINGS
            .iter()
            .filter(|s| s.page == page && s.works() && !s.at_launch())
            .filter_map(row)
            .collect();
        if !rows.is_empty() {
            out.push_str(&format!("    <section label=\"{label}\">\n{rows}    </section>\n"));
        }
    }
    out.push_str("  </tab>\n</native-settings>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_working_option_has_one_row() {
        let text = xml(None);
        for s in SETTINGS.iter().filter(|s| s.works() && !s.at_launch()) {
            assert_eq!(text.matches(&format!(" key=\"{}\"", s.key)).count(), 1, "{}", s.key);
        }
        assert_eq!(text.matches("<row ").count(), text.matches("</row>").count());
        assert_eq!(text.matches("<section ").count(), text.matches("</section>").count());
        assert!(text.contains(MARK));
        assert!(!text.contains("data-dir"));
    }

    #[test]
    fn attributes_are_escaped() {
        assert_eq!(escape("a&b<c>\"d'\ne"), "a&amp;b&lt;c&gt;&quot;d&apos; e");
        let text = xml(Some(Path::new(r"C:\Games & Co\larp\data")));
        assert!(text.contains(r#" data-dir="C:\Games &amp; Co\larp\data""#));
    }

    #[test]
    fn each_row_takes_default_and_its_choices() {
        let s = SETTINGS.iter().find(|s| s.key == "reflex").expect("reflex");
        let r = row(s).expect("a row");
        assert!(r.contains("<choice value=\"default\" label=\"Default\" />"));
        for c in s.choices {
            assert!(r.contains(&format!("<choice value=\"{}\"", c.text)));
        }
        assert!(help(s).len() <= MAX_HELP);
    }

    #[test]
    fn a_cut_stays_on_a_character() {
        assert_eq!(cut("ééé", 3), "é");
        assert_eq!(cut("abc", 10), "abc");
    }
}
