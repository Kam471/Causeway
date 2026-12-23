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

use larp_game::settings::{Page, SETTINGS, Setting, Target, When};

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

/// Whether `s` is a plain boolean switch (`off` and `on`).
fn is_bool_setting(s: &Setting) -> bool {
    s.choices.len() == 2
        && s.choices.iter().any(|c| c.text.eq_ignore_ascii_case("off"))
        && s.choices.iter().any(|c| c.text.eq_ignore_ascii_case("on"))
}

/// Human-friendly label for a setting choice or resolved default.
fn display_choice(text: &str) -> String {
    let t = text.trim();
    match t.to_ascii_lowercase().as_str() {
        "on" => "On".to_owned(),
        "off" => "Off".to_owned(),
        "auto" => "Auto".to_owned(),
        "dlss" => "DLSS".to_owned(),
        "dlss-rr" => "DLSS Ray Reconstruction".to_owned(),
        "fsr" => "FSR".to_owned(),
        "mvfg" => "MVFG".to_owned(),
        "streamline" => "Streamline".to_owned(),
        "default" => "Game default".to_owned(),
        _ => {
            let mut chars = t.chars();
            match chars.next() {
                Some(first) if first.is_ascii_lowercase() => {
                    let mut out = String::with_capacity(t.len());
                    out.push(first.to_ascii_uppercase());
                    out.push_str(chars.as_str());
                    out
                }
                _ => t.to_owned(),
            }
        }
    }
}

/// Resolve the true label for a row's `"default"` choice from the current
/// launcher environment (`env_override`) or the layer's static default.
/// Returns `(short_default_label, choice_label)`.
fn resolve_default(s: &Setting, env_override: Option<&str>) -> (String, String) {
    if let Some(raw) = env_override.map(str::trim).filter(|v| !v.is_empty()) {
        let short = if is_bool_setting(s) {
            match raw.to_ascii_lowercase().as_str() {
                "1" | "on" | "true" | "yes" => "On".to_owned(),
                "0" | "off" | "false" | "no" => "Off".to_owned(),
                _ => display_choice(raw),
            }
        } else if let Some(c) = s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(raw)) {
            display_choice(c.text)
        } else if let Ok(n) = raw.parse::<f64>()
            && let Some(c) = s.choices.iter().find(|c| (c.value - n).abs() < 1e-4)
        {
            display_choice(c.text)
        } else {
            display_choice(raw)
        };
        let choice = format!("{short} (launcher)");
        return (short, choice);
    }
    let layer_default = if s.key == "ds_bt_buffer" {
        Some("64")
    } else {
        s.target.layer_default()
    };
    match layer_default {
        Some(raw) if !raw.eq_ignore_ascii_case("default") => {
            let short = display_choice(raw);
            let choice = format!("{short} (default)");
            (short, choice)
        }
        _ => ("Game default".to_owned(), "Game default".to_owned()),
    }
}

/// The row's help: what it does, when it takes effect, the variable that wins.
#[cfg(test)]
fn help(s: &Setting) -> String {
    help_with_env(s, s.env.and_then(|var| std::env::var(var).ok()).as_deref())
}

fn help_with_env(s: &Setting, env_override: Option<&str>) -> String {
    let mut help = s.about.to_owned();
    let (_, default_choice) = resolve_default(s, env_override);
    // Written to the file by the game's screen: read by the layer at the next start.
    help.push_str(&match (s.target, s.when) {
        (Target::MouseSpeed { .. }, When::Now) if larp_core::switch_on("LARP_NS_LIVE") =>
            " Applies within a second. Choose 100% (default) for your original speed.".to_owned(),
        _ => " Takes effect at the next start.".to_owned(),
    });
    if let Some(var) = s.env {
        help.push_str(&format!(" {default_choice} keeps the launcher's value ({var}); any other choice here wins over it at the next start."));
    }
    cut(&help, MAX_HELP).to_owned()
}

/// One option's row, or `None` for one native-settings could not take.
fn row(s: &Setting) -> Option<String> {
    let env_val = s.env.and_then(|var| std::env::var(var).ok());
    row_with_env(s, env_val.as_deref())
}

fn row_with_env(s: &Setting, env_override: Option<&str>) -> Option<String> {
    if !plain_key(s.key) {
        return None;
    }
    let (default_label, default_choice_label) = resolve_default(s, env_override);
    let mut seen = vec!["default".to_owned()];
    let mut choices = format!("        <choice value=\"default\" label=\"{}\" />\n", escape(&default_choice_label));
    for c in s.choices.iter().take(MAX_CHOICES - 1) {
        let lower = c.text.to_ascii_lowercase();
        if !plain_value(c.text) || seen.contains(&lower) {
            continue;
        }
        seen.push(lower);
        choices.push_str(&format!(
            "        <choice value=\"{}\" label=\"{}\" />\n",
            escape(c.text),
            escape(&display_choice(c.text)),
        ));
    }
    if seen.len() < 2 {
        return None;
    }
    // No `env`: native-settings locks a row whose variable is set, and the launcher sets most of
    // them. The launch script drops its variable for a row the player set here instead.
    let env = "";
    Some(format!(
        "      <row label=\"{}\" help=\"{}\" mode=\"restart\" file=\"settings\" key=\"{}\"{env} kind=\"choice\" default=\"default\" default-label=\"{}\">\n{choices}      </row>\n",
        escape(s.label),
        escape(&help_with_env(s, env_override)),
        s.key,
        escape(&default_label),
    ))
}

/// The whole file. `data_dir`: the folder whose title folder holds the
/// `settings.ini` this layer reads (native-settings' `data-dir`), so its
/// edits land in that very file; `None` leaves native-settings' own rule
/// (`LARP_DATA_DIR`, else `%LOCALAPPDATA%\larp\data`).
pub(crate) fn xml(data_dir: Option<&Path>) -> String {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
    let extras = Extras {
        multiplayer: larp_core::switch_on("LARP_NS_MULTIPLAYER"),
        actions: larp_core::switch_on("LARP_NS_ACTIONS"),
        mods_on: env("LARP_NATIVE_MODS").as_deref() == Some("1"),
        invite: env("LARP_COOP_INVITE"),
        ready: env("LARP_COOP_READY"),
        first_person: env("LARP_FIRST_PERSON_KEY"),
        sixm_ui: env("LARP_SIXM_UI").as_deref() == Some("1"),
    };
    xml_with(data_dir, &extras)
}

/// The rows of the tab that are not options of this layer's menu
/// ([`super::extras`]) and what they show.
#[derive(Default)]
pub(crate) struct Extras {
    /// `LARP_NS_MULTIPLAYER` (on): the "Multiplayer" section.
    pub multiplayer: bool,
    /// `LARP_NS_ACTIONS` (on): the "Quick actions" and "Controls" sections.
    pub actions: bool,
    /// Multiplayer is on this run (`LARP_NATIVE_MODS=1`): sixm's keys in
    /// "Controls".
    pub mods_on: bool,
    /// The co-op invite code this run hosts (`LARP_COOP_INVITE`).
    pub invite: Option<String>,
    /// The launch script's co-op ready check (`LARP_COOP_READY`): `name=state`
    /// entries split by `;`.
    pub ready: Option<String>,
    /// `LARP_FIRST_PERSON_KEY`, if set.
    pub first_person: Option<String>,
    /// `LARP_SIXM_UI=1`: sixm as it comes, its server browser and console
    /// on the keys the launch script seeds for it (Home, F8). Off: Causeway
    /// runs sixm underneath, and only its chat, players, ride along, spawn
    /// and talk keys are shown.
    pub sixm_ui: bool,
}

/// A row: a choice written to `settings.ini`, or a line to read.
enum Extra<'a> {
    Choice { key: &'a str, label: &'a str, about: &'a str, choices: &'a [(&'a str, &'a str)], default_label: &'a str },
    Info { label: &'a str, value: String, about: &'a str },
}

fn extra_row(row: &Extra) -> String {
    match row {
        Extra::Choice { key, label, about, choices, default_label } => {
            let mut list = format!("        <choice value=\"default\" label=\"{}\" />\n", escape(default_label));
            for (value, text) in *choices {
                list.push_str(&format!("        <choice value=\"{value}\" label=\"{}\" />\n", escape(text)));
            }
            format!(
                "      <row label=\"{}\" help=\"{}\" mode=\"restart\" file=\"settings\" key=\"{key}\" kind=\"choice\" default=\"default\" default-label=\"{}\">\n{list}      </row>\n",
                escape(label),
                escape(cut(about, MAX_HELP)),
                escape(default_label),
            )
        }
        Extra::Info { label, value, about } => format!(
            "      <row label=\"{}\" help=\"{}\" mode=\"read-only\" default-label=\"{}\" />\n",
            escape(label),
            escape(cut(about, MAX_HELP)),
            escape(cut(value, 256)),
        ),
    }
}

fn section(label: &str, rows: &[Extra]) -> String {
    let rows: String = rows.iter().map(extra_row).collect();
    format!("    <section label=\"{label}\">\n{rows}    </section>\n")
}

/// The ready check's entries (`name=state`), at most 8.
fn ready_rows(ready: &str) -> Vec<(String, String)> {
    ready
        .split(';')
        .filter_map(|e| e.split_once('='))
        .map(|(n, v)| (n.trim().to_owned(), v.trim().to_owned()))
        .filter(|(n, v)| !n.is_empty() && !v.is_empty())
        .take(8)
        .collect()
}

/// The sections after the options: "Quick actions", "Multiplayer", "Controls".
fn extra_sections(x: &Extras) -> String {
    let mut out = String::new();
    if x.actions {
        out.push_str(&section("Quick actions", &[
            Extra::Choice {
                key: "next_start",
                label: "Next start",
                about: "Safe mode: the next Play starts with the launcher's safe settings. Back to tested setup: the next Play goes back to the last setup marked as tested. Once only, then back to Normal. Read by the launcher.",
                choices: &[("safe", "Safe mode"), ("tested", "Back to tested setup")],
                default_label: "Normal",
            },
            Extra::Choice {
                key: "perf_panel",
                label: "Performance panel",
                about: "Changes within a second. Also F9 on a keyboard, or hold L3 + R3 on a pad for a second.",
                choices: &[("off", "Off"), ("small", "Small"), ("monitor", "Monitor"), ("full", "Full")],
                default_label: "As started",
            },
            Extra::Choice {
                key: "support_zip",
                label: "Make a support zip",
                about: "Make one now: the logs and settings (never your saves) go into a zip in play\\support, and a note says where. Share it when asking for help.",
                choices: &[("now", "Make one now")],
                default_label: "Not now",
            },
        ]));
    }
    if x.multiplayer {
        let mut rows = vec![
            Extra::Choice {
                key: "multiplayer",
                label: "Multiplayer (experimental)",
                about: "Play with a friend: invite or join here or in the launcher. The multiplayer add-on is downloaded on the first start. Off: the game as always. Takes effect at the next start; the launcher's own switch wins over it.",
                choices: &[("off", "Off"), ("on", "On")],
                default_label: "Launcher decides",
            },
            Extra::Choice {
                key: "coop",
                label: "Co-op with a friend",
                about: "Host for a friend: a server starts with the game and its invite code shows here. Rejoin: joins the last invite code given in the launcher. Turns multiplayer on. Takes effect at the next start; the launcher's own switch wins over it.",
                choices: &[("off", "Off"), ("host", "Host for a friend"), ("rejoin", "Rejoin last friend")],
                default_label: "Launcher decides",
            },
        ];
        if let Some(code) = &x.invite {
            rows.push(Extra::Info {
                label: "Your invite code",
                value: code.trim().to_owned(),
                about: "Send this to your friend: they paste it in the launcher's co-op box. It was copied when the game started, and it stays the same every time you host. Its last part is your build: theirs must match.",
            });
            rows.push(Extra::Choice {
                key: "copy_invite",
                label: "Copy invite code",
                about: "Copy it now: the code goes to the clipboard again, to paste in a chat app.",
                choices: &[("now", "Copy it now")],
                default_label: "Not now",
            });
        }
        let ready = x.ready.as_deref().map(ready_rows).unwrap_or_default();
        let labels: Vec<String> = ready.iter().map(|(n, _)| format!("Ready check: {n}")).collect();
        for ((_, state), label) in ready.iter().zip(&labels) {
            rows.push(Extra::Info {
                label,
                value: state.clone(),
                about: "Checked by the launch script when this game started. The launcher's PC setup page has the fixes.",
            });
        }
        out.push_str(&section("Multiplayer", &rows));
    }
    if x.actions {
        let first_person = x.first_person.clone().unwrap_or_else(|| (if x.mods_on { "F12" } else { "F8" }).to_owned());
        let mut lines: Vec<(&str, String)> = vec![
            ("Performance panel", "F9, or hold L3 + R3".to_owned()),
            ("First person", first_person),
        ];
        if x.mods_on {
            lines.extend([
                ("Chat", "T, or LB + Right".to_owned()),
                ("Players", "RB + Down".to_owned()),
                ("Ride along", "H, or RB + Right".to_owned()),
                ("Spawn a car", "F3, or LB + Left".to_owned()),
                ("Talk", "hold N".to_owned()),
            ]);
            if x.sixm_ui {
                lines.extend([("Servers (sixm)", "Home, or RB + Up".to_owned()), ("sixm console", "F8".to_owned())]);
            }
        }
        let rows: Vec<Extra> = lines
            .iter()
            .map(|(label, value)| Extra::Info { label, value: value.clone(), about: "A key or button of this build." })
            .collect();
        out.push_str(&section("Controls", &rows));
    }
    out
}

fn xml_with(data_dir: Option<&Path>, extras: &Extras) -> String {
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
            .filter(|s| s.page == page && s.works() && !s.at_launch() && super::menu::available(s))
            .filter_map(row)
            .collect();
        if !rows.is_empty() {
            out.push_str(&format!("    <section label=\"{label}\">\n{rows}    </section>\n"));
        }
    }
    out.push_str(&extra_sections(extras));
    out.push_str("  </tab>\n</native-settings>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_working_option_has_one_row() {
        let text = xml(None);
        for s in SETTINGS.iter().filter(|s| s.works() && !s.at_launch() && super::super::menu::available(s)) {
            assert_eq!(text.matches(&format!(" key=\"{}\"", s.key)).count(), 1, "{}", s.key);
        }
        assert_eq!(text.matches("<row ").count(), text.matches("</row>").count() + text.matches("mode=\"read-only\"").count());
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
    fn each_row_takes_resolved_default_and_its_choices() {
        let s = SETTINGS.iter().find(|s| s.key == "reflex").expect("reflex");
        let r = row_with_env(s, None).expect("a row");
        assert!(r.contains("default-label=\"On\""), "{r}");
        assert!(r.contains("<choice value=\"default\" label=\"On (default)\" />"), "{r}");
        let over = row_with_env(s, Some("boost")).expect("a row");
        assert!(over.contains("default-label=\"Boost\""), "{over}");
        assert!(over.contains("<choice value=\"default\" label=\"Boost (launcher)\" />"), "{over}");
        for c in s.choices {
            assert!(r.contains(&format!("<choice value=\"{}\"", c.text)));
        }
        let bool_s = SETTINGS.iter().find(|s| s.key == "first_person").expect("first_person");
        let bool_def = row_with_env(bool_s, None).expect("a bool row");
        assert!(bool_def.contains("default-label=\"Off\""), "{bool_def}");
        assert!(bool_def.contains("<choice value=\"default\" label=\"Off (default)\" />"), "{bool_def}");
        let bool_on = row_with_env(bool_s, Some("1")).expect("a bool row");
        assert!(bool_on.contains("default-label=\"On\""), "{bool_on}");
        assert!(bool_on.contains("<choice value=\"default\" label=\"On (launcher)\" />"), "{bool_on}");
        let field_s = SETTINGS.iter().find(|s| matches!(s.target, Target::Field { .. })).expect("field setting");
        let field_row = row_with_env(field_s, None).expect("a field row");
        assert!(field_row.contains("default-label=\"Game default\""), "{field_row}");
        assert!(field_row.contains("<choice value=\"default\" label=\"Game default\" />"), "{field_row}");
        assert!(!xml(None).contains("default-label=\"Default\""));
        assert!(!xml(None).contains("label=\"Default\""));
        assert!(help(s).len() <= MAX_HELP);
    }

    #[test]
    fn the_extra_sections_are_their_switches() {
        let all = Extras { multiplayer: true, actions: true, ..Default::default() };
        let on = xml_with(None, &all);
        let off = xml_with(None, &Extras::default());
        for label in ["Quick actions", "Multiplayer", "Controls"] {
            assert!(on.contains(&format!("<section label=\"{label}\">")), "{label}");
            assert!(!off.contains(&format!("<section label=\"{label}\">")), "{label}");
        }
        let only_mp = xml_with(None, &Extras { multiplayer: true, ..Default::default() });
        assert!(only_mp.contains("Multiplayer") && !only_mp.contains("Quick actions"));
        for text in [&on, &off, &only_mp] {
            assert_eq!(text.matches("<row ").count(), text.matches("</row>").count() + text.matches("mode=\"read-only\"").count());
            assert_eq!(text.matches("<section ").count(), text.matches("</section>").count());
        }
    }

    #[test]
    fn every_written_key_is_a_known_extra() {
        let x = Extras { multiplayer: true, actions: true, mods_on: true, invite: Some("sixm-abcd-efgh-jkmn-8092".into()), ready: Some("build=8092;firewall=allowed".into()), first_person: None, sixm_ui: false };
        let text = xml_with(None, &x);
        for key in super::super::extras::KEYS {
            assert_eq!(text.matches(&format!(" key=\"{key}\"")).count(), 1, "{key}");
            assert!(plain_key(key));
            assert!(!SETTINGS.iter().any(|s| s.key == key), "{key} is an option of the layer too");
        }
        assert!(text.contains("default-label=\"sixm-abcd-efgh-jkmn-8092\""));
        assert!(text.contains("label=\"Ready check: firewall\"") && text.contains("default-label=\"allowed\""));
        // Causeway runs sixm: its chat and the rest show, its browser and console do not.
        assert!(text.contains("label=\"Chat\"") && text.contains("default-label=\"F12\""));
        assert!(!text.contains("(sixm)") && !text.contains("sixm console") && !text.contains("sixm multiplayer"));
        let as_comes = xml_with(None, &Extras { sixm_ui: true, ..x });
        assert!(as_comes.contains("label=\"Servers (sixm)\"") && as_comes.contains("label=\"sixm console\""));
        // A read-only row has no key or choices; a choice row has two or more.
        for row in text.split("<row ").skip(1) {
            let head = row.split('>').next().unwrap_or_default();
            if head.contains("mode=\"read-only\"") {
                assert!(!head.contains(" key=") && head.ends_with('/'), "{head}");
            } else {
                assert!(row.split("</row>").next().unwrap_or_default().matches("<choice ").count() >= 2, "{head}");
            }
        }
    }

    #[test]
    fn the_ready_check_is_read_as_name_equals_state() {
        assert_eq!(ready_rows(" build = 8092 ; firewall=not allowed;;x=;=y"), vec![("build".into(), "8092".into()), ("firewall".into(), "not allowed".into())]);
    }

    #[test]
    fn a_cut_stays_on_a_character() {
        assert_eq!(cut("ééé", 3), "é");
        assert_eq!(cut("abc", 10), "abc");
    }
}
