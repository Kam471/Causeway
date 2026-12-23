//! The data model of the daily launcher script (play\bin\launch-200-fix.ps1) and of the run copy
//! causeway writes from it. Ported from the gimzzy-launcher.ps1 prototype: same regex, same
//! defaults, same override rules, same run-copy rewrite.
//!
//! The daily script is never written. A switch is every `$env:LARP_X = "..."` or
//! `$env:LARP_X = Join-Path $var '...'` line, active or commented out (`# $env:LARP_X = ...`),
//! or the same assignment inside a one-line `if (…) { $env:LARP_X = ... }  # note` guard.
//! A name can have several lines (variants).

/// The game's own files whose shaders are translated, in the game folder; only those there are passed.
pub(crate) const PRECOMPILE_FILES: &[&str] = &["shaders.rpf", "game_scarlett_master.exe", "XboxBvhBuilder.dll", "amd_fidelityfx_upscaler_xbox.dll"];

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

mod layer_controls;

/// Automatic save backups kept when launcher.json names no count. Manual and before-* copies
/// are never counted or removed by automatic pruning.
pub const DEFAULT_KEEP_AUTO: usize = 10;

pub static LINE_RX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^(\s*)(#\s*)?\$env:(LARP_[A-Z0-9_]+)\s*=\s*("[^"]*"|Join-Path\s+\$\w+\s+'[^']*')(.*)$"#,
    )
    .expect("switch regex")
});

/// A one-line `if (...) { $env:LARP_X = value }  # note` guard (active, or commented as a whole
/// line with `# ` after the indent). The guard is kept byte for byte when only the value changes;
/// lines with a second statement, an `else`, or a `{` before the assignment do not match.
static COND_RX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^(\s*)(#\s*)?(if\b[^{}]*\{\s*)\$env:(LARP_[A-Z0-9_]+)\s*=\s*("[^"]*"|Join-Path\s+\$\w+\s+'[^']*')(\s*\}\s*(?:#.*)?)$"#,
    )
    .expect("cond switch regex")
});

static NOTE_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*#\s*").expect("note regex"));

/// One parsed switch line, top-level or conditional.
struct ParsedLine<'a> {
    is_cond: bool,
    off: bool,
    /// indentation for a top-level line; indentation + `if (...) { ` for a conditional (no `# `)
    prefix: String,
    name: &'a str,
    val: &'a str,
    /// text after the value: the trailing comment/note of a top-level line, or ` }...` of a guard
    rest: &'a str,
    note: String,
}

fn parse_line(line: &str) -> Option<ParsedLine<'_>> {
    if let Some(m) = LINE_RX.captures(line) {
        let note = NOTE_RX.replace(&m[5], "").trim().to_owned();
        return Some(ParsedLine {
            is_cond: false,
            off: m.get(2).is_some(),
            prefix: m.get(1)?.as_str().to_owned(),
            name: m.get(3)?.as_str(),
            val: m.get(4)?.as_str(),
            rest: m.get(5)?.as_str(),
            note,
        });
    }
    let m = COND_RX.captures(line)?;
    let rest = m.get(6)?.as_str();
    let note = NOTE_RX.replace(rest.trim_start().trim_start_matches('}'), "").trim().to_owned();
    Some(ParsedLine {
        is_cond: true,
        off: m.get(2).is_some(),
        prefix: format!("{}{}", &m[1], &m[3]),
        name: m.get(4)?.as_str(),
        val: m.get(5)?.as_str(),
        rest,
        note,
    })
}

/// A section header of the daily script: `# --- ab-1215 (12-09 night): QoL ... ---`.
static HEADER_RX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*#\s*-{3,}\s*(.*?)\s*-*\s*$").expect("header regex"));

/// PowerShell's -eq and -like compare strings without case; the prototype relied on that.
pub fn ieq(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

#[derive(Clone, Debug, Serialize)]
pub struct Line {
    pub index: usize,
    pub off: bool,
    pub val: String,
    pub note: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Switch {
    pub name: String,
    pub note: String,
    /// the text of the nearest `# --- ... ---` header above the switch's first line ("" if none)
    pub section: String,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Value {
    pub on: bool,
    pub val: String,
}

#[derive(Clone, Debug)]
pub struct Daily {
    pub lines: Vec<String>,
    pub switches: Vec<Switch>,
    /// Optional controls outside the script apply only on a recognized build.
    pub layer: u32,
}

/// Splits like .NET File.ReadAllLines: \r\n, \n or \r end a line; a last empty line is not one.
pub fn split_lines(text: &str) -> Vec<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(std::mem::take(&mut cur));
            }
            '\n' => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Decodes the bytes of a script: UTF-8 (with or without BOM); anything else is read as lossy UTF-8.
pub fn decode(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes).into_owned();
    match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_owned(),
        None => text,
    }
}

impl Daily {
    pub fn parse(text: &str) -> Daily {
        let lines = split_lines(text);
        let mut switches: Vec<Switch> = Vec::new();
        let mut section = String::new();
        for (i, line) in lines.iter().enumerate() {
            let Some(p) = parse_line(line) else {
                if let Some(h) = HEADER_RX.captures(line) {
                    section = h[1].to_owned();
                }
                continue;
            };
            let name = p.name.to_owned();
            let note = p.note;
            let entry = Line { index: i, off: p.off, val: p.val.to_owned(), note: note.clone() };
            match switches.iter_mut().find(|s| s.name == name) {
                Some(s) => {
                    if s.note.is_empty() && !note.is_empty() {
                        s.note = note;
                    }
                    s.lines.push(entry);
                }
                None => switches.push(Switch { name, note, section: section.clone(), lines: vec![entry] }),
            }
        }
        Daily { lines, switches, layer: 0 }
    }

    pub fn get(&self, name: &str) -> Option<&Switch> {
        self.switches.iter().find(|s| s.name == name)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// The release script tries the bundled folder, then sets "0" only if
    /// that failed. Treat this particular guarded pair as Automatic. Do not
    /// infer semantics from arbitrary PowerShell or from the comments.
    pub fn automatic_shaders(&self, s: &Switch) -> bool {
        if s.name != "LARP_SHADER_REPLACE" {
            return false;
        }
        let mut active = s.lines.iter().filter(|line| !line.off);
        let (Some(pack), Some(fallback), None) = (active.next(), active.next(), active.next()) else {
            return false;
        };
        if !pack.val.starts_with("Join-Path ") || fallback.val != "\"0\"" {
            return false;
        }
        let guarded = |line: &Line, expected: &str| {
            parse_line(&self.lines[line.index]).is_some_and(|p| {
                p.is_cond && p.prefix.trim().eq_ignore_ascii_case(expected)
            })
        };
        guarded(pack, &format!("if (Test-Path ({})) {{", pack.val))
            && guarded(fallback, "if (-not $env:LARP_SHADER_REPLACE) {")
    }

    /// Use the last active line, except when the release's last line is
    /// the fallback for an absent shader folder. Off uses the first value.
    pub fn default_of(&self, name: &str) -> Option<Value> {
        let s = self.get(name)?;
        if self.automatic_shaders(s) {
            return s.lines.iter().find(|l| !l.off).map(|l| Value { on: true, val: l.val.clone() });
        }
        // PowerShell runs every active line, so the last one wins. (The prototype took the
        // first; they differ only when the script has two active lines of one name.)
        match s.lines.iter().rev().find(|l| !l.off) {
            Some(l) => Some(Value { on: true, val: l.val.clone() }),
            None => Some(Value { on: false, val: s.lines[0].val.clone() }),
        }
    }
}

/// A named set of choices, kept in launcher.json under the optional `profiles` key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub overrides: BTreeMap<String, Value>,
    pub series_s: bool,
    pub intro: bool,
    /// Absent in older profiles. Never infer a cap from a multiplier.
    pub frame_rate: Option<u32>,
}

impl Profile {
    pub fn revision(&self) -> String {
        use sha2::{Digest, Sha256};
        let data = serde_json::to_vec(&(&self.overrides, self.series_s, self.intro, self.frame_rate))
            .expect("profile choices are serializable");
        format!("{:x}", Sha256::digest(data))
    }
}

/// A layer switch the launcher can opt into even when the daily script has no line for it.
pub const ANISOTROPY_SWITCH: &str = "LARP_ANISOTROPY";
const PIPELINE_WORKERS: &str = "LARP_PIPELINE_WORKERS";
const NGX_PACING: &str = "LARP_NGX_PACING";
const FPS_MONITOR: &str = "LARP_FPS_MONITOR";
const PERF_OVERLAY: &str = "LARP_PERF_OVERLAY";
const FG_REPORT: &str = "LARP_FG_REPORT";
const WARM_PROFILES: &str = "LARP_WARM_PROFILES";
const RETIRE_GROUPS: &str = "LARP_RETIRE_GROUPS";
const XMA_BLOCK_COPY: &str = "LARP_XMA_BLOCK_COPY";
const BT_HAPTICS: &str = "LARP_DS_BT_HAPTICS";
const MIXER_GUARD: &str = "LARP_PAD_MIXER_GUARD";
pub const FRAME_WARP_SWITCH: &str = "LARP_FRAME_WARP";
pub const FRAME_WARP_WITH_FG_SWITCH: &str = "LARP_FRAME_WARP_WITH_FG";
pub const FRAME_WARP_FG_FIELD_SWITCH: &str = "LARP_FRAME_WARP_FG_FIELD";
pub const FRAME_WARP_ORBIT_SWITCH: &str = "LARP_FRAME_WARP_ORBIT";
pub const FRAME_WARP_PITCH_SWITCH: &str = "LARP_FRAME_WARP_PITCH";
pub const FRAME_WARP_EDGE_PAD_SWITCH: &str = "LARP_FRAME_WARP_EDGE_PAD";
pub const FRAME_WARP_PREDICTOR_SWITCH: &str = "LARP_FRAME_WARP_PREDICTOR";
/// the line the run copy gets when Frame Warp is enabled (inserted before the launch section)
#[cfg(test)]
pub const FRAME_WARP_RUN_LINE: &str = "$env:LARP_FRAME_WARP = \"on\"  # added by Causeway (Reflex 2 Frame Warp)";

/// One optional layer switch: shown by the launcher even when the daily script
/// has no line for it, and written into the generated run copy only (never the
/// daily script) when the owner picks a non-default choice. `def_val` is the
/// value a commented daily line would carry, so the absent default reads
/// exactly like a commented line in a daily script that has one: WITH_FG and
/// FG_FIELD unset show On, ORBIT/PITCH unset show 0 (their
/// numeric unset labels), EDGE_PAD unset shows 96 and PREDICTOR unset
/// shows the adaptive (v2) predictor.
pub struct OptionalSwitch {
    pub name: &'static str,
    pub note: &'static str,
    pub section: &'static str,
    pub line_val: &'static str,
    pub line_off: bool,
    pub def_val: &'static str,
}

impl OptionalSwitch {
    /// Inject only controls a recognized layer understands. A stored choice
    /// stays visible across a rollback so it can still be cleared.
    pub fn visible(&self, layer: u32, configured: bool) -> bool {
        let minimum = match self.name {
            NGX_PACING | FG_REPORT | FPS_MONITOR | PERF_OVERLAY | WARM_PROFILES | RETIRE_GROUPS | XMA_BLOCK_COPY | BT_HAPTICS | MIXER_GUARD => 46,
            ANISOTROPY_SWITCH => 45,
            PIPELINE_WORKERS => 44,
            _ => layer_controls::get(self.name).map_or(0, |control| control.since),
        };
        configured || layer >= minimum
    }
}

const fn optional_off(name: &'static str, note: &'static str, section: &'static str) -> OptionalSwitch {
    OptionalSwitch { name, note, section, line_val: "\"0\"", line_off: true, def_val: "\"0\"" }
}

pub const OPTIONAL_SWITCHES: &[OptionalSwitch] = &[
    optional_off(NGX_PACING, "Direct NGX only. Set to 0 for the original graphics queue.", "Frame generation and shaders"),
    optional_off(FG_REPORT, "Include the share of single-frame samples in Streamline status reports.", "Diagnostics and folders"),
    optional_off(FPS_MONITOR, "Set to 0 to restore the old F9 cycle and omit the local monitor readings.", "Diagnostics and folders"),
    OptionalSwitch { name: PERF_OVERLAY, note: "Select the F9 view at startup. Leave unset to keep in-game settings.", section: "Diagnostics and folders", line_val: "\"monitor\"", line_off: true, def_val: "\"monitor\"" },
    optional_off(WARM_PROFILES, "Remember up to four pipeline indexes per cache folder.", "Performance"),
    optional_off(RETIRE_GROUPS, "Check GPU objects waiting on the same submission together.", "Performance"),
    optional_off(BT_HAPTICS, "Use the pad mix over Bluetooth when no wired DualSense is playing.", "Input and controller"),
    optional_off(MIXER_GUARD, "Skip idle controller audio and avoid mixer stalls.", "Input and controller"),
    optional_off(XMA_BLOCK_COPY, "Copy decoded XMA audio in blocks at normal gain.", "Audio"),
    OptionalSwitch { name: PIPELINE_WORKERS, note: "Leave unset for automatic sizing. Explicit preload thread settings take priority.", section: "Performance", line_val: "\"4\"", line_off: true, def_val: "\"4\"" },
    OptionalSwitch { name: ANISOTROPY_SWITCH, note: "Layer v45 and newer. Unset keeps the original texture filtering.", section: "Picture", line_val: "\"16\"", line_off: true, def_val: "\"16\"" },
    OptionalSwitch { name: FRAME_WARP_SWITCH, note: "Experimental NVIDIA Reflex 2 Frame Warp. Needs nvngx_latewarp.dll you supply; never bundled.", section: "Frame generation and shaders", line_val: "\"on\"", line_off: false, def_val: "\"off\"" },
    OptionalSwitch { name: FRAME_WARP_WITH_FG_SWITCH, note: "Frame Warp with frame generation: on by default (unset); 0 rolls back to FG-off only. Read at launch.", section: "Frame generation and shaders", line_val: "\"0\"", line_off: true, def_val: "\"0\"" },
    OptionalSwitch { name: FRAME_WARP_FG_FIELD_SWITCH, note: "DLSS-G gets the warped picture plus a rotation distortion field. On by default (tomk134 build 5); 0 turns it off (the old un-fielded warp). The field is rotation-only, so raising ORBIT above 0 under FG needs 0 here. Read at launch.", section: "Frame generation and shaders", line_val: "\"0\"", line_off: true, def_val: "\"0\"" },
    OptionalSwitch { name: FRAME_WARP_ORBIT_SWITCH, note: "How much of the inferred orbit the warp follows: 0 (default) is rotation only, 1 is the full orbit. Read at launch.", section: "Frame generation and shaders", line_val: "\"1\"", line_off: true, def_val: "\"1\"" },
    OptionalSwitch { name: FRAME_WARP_PITCH_SWITCH, note: "How much of the stick foretold up/down turn the warp makes: 0 (default) is none, mouse unaffected. Read at launch.", section: "Frame generation and shaders", line_val: "\"1\"", line_off: true, def_val: "\"1\"" },
    OptionalSwitch { name: FRAME_WARP_EDGE_PAD_SWITCH, note: "Mirrored margin in output pixels per side for revealed edges: 96 by default, 0 is no margin. Read at launch.", section: "Frame generation and shaders", line_val: "\"0\"", line_off: true, def_val: "\"0\"" },
    OptionalSwitch { name: FRAME_WARP_PREDICTOR_SWITCH, note: "Frame Warp predictor: adaptive camera-rate predictor by default (unset); legacy restores the exact previous fixed-gain predictor, status wording and trace line. Read at launch.", section: "Frame generation and shaders", line_val: "\"legacy\"", line_off: true, def_val: "\"legacy\"" },
];

pub fn optional_switches() -> impl Iterator<Item = &'static OptionalSwitch> {
    OPTIONAL_SWITCHES.iter().chain(layer_controls::CONTROLS.iter().map(|control| &control.option))
}

fn optional_info(name: &str) -> Option<&'static OptionalSwitch> {
    optional_switches().find(|s| s.name == name)
}

pub fn is_optional_switch(name: &str) -> bool {
    optional_info(name).is_some()
}

pub fn optional_default(name: &str) -> Option<Value> {
    optional_info(name).map(|s| Value { on: false, val: s.def_val.to_owned() })
}

fn quoted_content(val: &str) -> Option<&str> {
    val.strip_prefix('"')?.strip_suffix('"')
}

/// The values an optional switch may take in the run copy: the on/off words
/// the layer reads, or a quoted number in the layer's own range. Anything
/// else (a hand-edited launcher.json included) is refused by `set` and skipped
/// by `rewrite`, on top of the generic `safe_value` quoted-string check.
pub(crate) fn optional_allowed(name: &str, val: &str) -> bool {
    let content = quoted_content(val).map(str::trim).unwrap_or("");
    match name {
        NGX_PACING | FG_REPORT | FPS_MONITOR | WARM_PROFILES | RETIRE_GROUPS | XMA_BLOCK_COPY | BT_HAPTICS | MIXER_GUARD => matches!(content, "0" | "1"),
        PIPELINE_WORKERS => matches!(content.parse::<u32>(), Ok(1..=24)),
        PERF_OVERLAY => matches!(content.to_ascii_lowercase().as_str(), "0" | "1" | "off" | "mini" | "small" | "monitor" | "medium"),
        ANISOTROPY_SWITCH => {
            let value = content.strip_suffix(['x', 'X']).unwrap_or(content);
            matches!(content, "0" | "off" | "title") || matches!(value.parse::<u32>(), Ok(2..=16))
        }
        FRAME_WARP_SWITCH => ieq(val, "\"on\"") || ieq(val, "\"off\""),
        FRAME_WARP_WITH_FG_SWITCH | FRAME_WARP_FG_FIELD_SWITCH => matches!(content.to_ascii_lowercase().as_str(), "0" | "1" | "on" | "off" | "true" | "false" | "yes" | "no"),
        FRAME_WARP_ORBIT_SWITCH | FRAME_WARP_PITCH_SWITCH => content.parse::<f64>().is_ok_and(|n| n.is_finite() && (0.0..=1.0).contains(&n)),
        FRAME_WARP_EDGE_PAD_SWITCH => content.parse::<u32>().is_ok_and(|n| n <= 256),
        FRAME_WARP_PREDICTOR_SWITCH => matches!(content.to_ascii_lowercase().as_str(), "legacy" | "v1" | "v2" | "0" | "1" | "2" | "on" | "off" | "true" | "false" | "yes" | "no"),
        _ => layer_controls::allowed(name, content),
    }
}

/// The explicit value `set(..., on=true, val=None)` writes for an optional switch.
fn optional_on_default(name: &str) -> &'static str {
    match name {
        NGX_PACING | FG_REPORT | FPS_MONITOR | WARM_PROFILES | RETIRE_GROUPS | XMA_BLOCK_COPY | BT_HAPTICS | MIXER_GUARD => "\"0\"",
        PIPELINE_WORKERS => "\"4\"",
        PERF_OVERLAY => "\"monitor\"",
        ANISOTROPY_SWITCH => "\"16\"",
        FRAME_WARP_SWITCH => "\"on\"",
        FRAME_WARP_WITH_FG_SWITCH | FRAME_WARP_FG_FIELD_SWITCH => "\"1\"",
        FRAME_WARP_ORBIT_SWITCH | FRAME_WARP_PITCH_SWITCH => "\"0\"",
        FRAME_WARP_EDGE_PAD_SWITCH => "\"96\"",
        FRAME_WARP_PREDICTOR_SWITCH => "\"legacy\"",
        _ => layer_controls::get(name).map_or("\"on\"", |c| c.option.line_val),
    }
}

/// Whether `val` may be chosen for an optional switch: the whitelist above,
/// or one of the daily script's own values for that name (activating the
/// script's own line in place stays the script author's choice; the layer
/// reads and clamps it as it always has). Non-optional switches: always.
/// Applied on BOTH the absent-line and the daily-line paths, in `set` and
/// in `rewrite`, so a hand-edited launcher.json cannot smuggle an
/// out-of-range value past the whitelist just because the daily script
/// happens to carry the line.
fn optional_value_ok(daily: &Daily, name: &str, val: &str) -> bool {
    !is_optional_switch(name)
        // A script which already defines a newer switch keeps its existing
        // safe literal choices, even if the editor does not list every one.
        || (daily.contains(name) && layer_controls::get(name).is_some())
        || optional_allowed(name, val)
        || daily.get(name).is_some_and(|s| s.lines.iter().any(|l| ieq(&l.val, val)))
}

pub fn optional_run_line(name: &str, val: &str) -> String {
    let feature = match name {
        ANISOTROPY_SWITCH => "texture filtering",
        NGX_PACING => "direct NGX timing",
        FG_REPORT => "Streamline status",
        FPS_MONITOR => "FPS monitor",
        PERF_OVERLAY => "F9 starting view",
        WARM_PROFILES => "pipeline indexes",
        RETIRE_GROUPS => "GPU object releases",
        XMA_BLOCK_COPY => "block audio copies",
        BT_HAPTICS => "DualSense Bluetooth haptics",
        MIXER_GUARD => "Controller audio guard",
        PIPELINE_WORKERS => "shader compile threads",
        _ if layer_controls::get(name).is_some() => "layer setting",
        _ => "Reflex 2 Frame Warp",
    };
    format!("$env:{name} = {val}  # added by Causeway ({feature})")
}

/// Run-copy lines for optional switches the daily script lacks, in table order.
/// Empty for switches the daily script already has (the normal rewrite path
/// activates their own line instead) and for refused or unsafe values.
fn optional_run_lines(daily: &Daily, state: &State) -> Vec<(String, String)> {
    optional_switches()
        .filter_map(|s| {
            let o = state.overrides.get(s.name)?;
            if daily.contains(s.name) || layer_controls::get(s.name).is_some_and(|c| daily.layer < c.since) {
                return None;
            }
            if !o.on || !safe_value(daily, s.name, &o.val) || !optional_allowed(s.name, &o.val) {
                return None;
            }
            if s.name == FRAME_WARP_SWITCH && !ieq(&o.val, "\"on\"") {
                return None;
            }
            Some((s.name.to_owned(), optional_run_line(s.name, &o.val)))
        })
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub overrides: BTreeMap<String, Value>,
    pub series_s: bool,
    pub intro: bool,
    /// optional: a launcher.json without the key (the prototype's format) has none
    pub profiles: BTreeMap<String, Profile>,
    /// automatic save backups kept: None = DEFAULT_KEEP_AUTO (10), Some(0) = keep all
    pub backup_keep: Option<u64>,
    /// top-level keys causeway does not know: written back as they came
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn truthy(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Bool(b) => *b,
        serde_json::Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        serde_json::Value::String(s) => !s.is_empty(),
        serde_json::Value::Null => false,
        _ => true,
    }
}

fn read_overrides(j: Option<&serde_json::Value>) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    let Some(o) = j.and_then(|o| o.as_object()) else { return out };
    for (k, v) in o {
        let on = v.get("on").map(truthy).unwrap_or(false);
        let val = match v.get("val") {
            Some(serde_json::Value::String(x)) => x.clone(),
            Some(serde_json::Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        };
        out.insert(k.clone(), Value { on, val });
    }
    out
}

fn write_overrides(overrides: &BTreeMap<String, Value>) -> serde_json::Value {
    let mut o = serde_json::Map::new();
    for (k, v) in overrides {
        o.insert(k.clone(), serde_json::json!({ "on": v.on, "val": v.val }));
    }
    serde_json::Value::Object(o)
}

/// A profile name as it is stored: trimmed, inner runs of spaces single, at most 32 characters.
pub fn profile_name(raw: &str) -> Option<String> {
    let name: String = raw.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(32).collect();
    let name = name.trim().to_owned();
    if name.is_empty() { None } else { Some(name) }
}

impl State {
    /// Reads launcher.json as the prototype writes it: {overrides:{NAME:{on,val}}, seriesS, intro},
    /// plus the optional {profiles:{NAME:{overrides,seriesS,intro}}}. A BOM (Windows PowerShell's
    /// Set-Content -Encoding utf8) is allowed.
    #[cfg(test)]
    pub fn from_json(text: &str) -> State {
        State::parse_json(text).unwrap_or_default()
    }

    /// As `from_json`, but None when the text is not a JSON object (a damaged or cut-off file),
    /// so the caller can fall back to the backup copy.
    pub fn parse_json(text: &str) -> Option<State> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut s = State::default();
        let Ok(serde_json::Value::Object(j)) = serde_json::from_str::<serde_json::Value>(text) else { return None };
        s.overrides = read_overrides(j.get("overrides"));
        s.series_s = j.get("seriesS").map(truthy).unwrap_or(false);
        s.intro = j.get("intro").map(truthy).unwrap_or(false);
        s.backup_keep = j.get("backupKeep").and_then(|v| v.as_u64());
        if let Some(ps) = j.get("profiles").and_then(|p| p.as_object()) {
            for (name, p) in ps {
                let Some(name) = profile_name(name) else { continue };
                if !p.is_object() {
                    continue;
                }
                s.profiles.insert(
                    name,
                    Profile {
                        overrides: read_overrides(p.get("overrides")),
                        series_s: p.get("seriesS").map(truthy).unwrap_or(false),
                        intro: p.get("intro").map(truthy).unwrap_or(false),
                        frame_rate: p.get("frameRate").and_then(|f| f.as_u64())
                            .filter(|&f| matches!(f, 30 | 40 | 60)).map(|f| f as u32),
                    },
                );
            }
        }
        for (k, v) in j {
            if !matches!(k.as_str(), "overrides" | "seriesS" | "intro" | "profiles" | "backupKeep") {
                s.extra.insert(k, v);
            }
        }
        Some(s)
    }

    /// The `profiles` key is written only when there is a profile: without one the file is the
    /// prototype's format exactly.
    pub fn to_json(&self) -> String {
        let mut j = self.extra.clone();
        j.insert("overrides".into(), write_overrides(&self.overrides));
        j.insert("seriesS".into(), self.series_s.into());
        j.insert("intro".into(), self.intro.into());
        if let Some(k) = self.backup_keep {
            j.insert("backupKeep".into(), k.into());
        }
        if !self.profiles.is_empty() {
            let mut ps = serde_json::Map::new();
            for (name, p) in &self.profiles {
                let mut profile = serde_json::json!({ "overrides": write_overrides(&p.overrides), "seriesS": p.series_s, "intro": p.intro });
                if let Some(cap) = p.frame_rate {
                    profile["frameRate"] = cap.into();
                }
                ps.insert(name.clone(), profile);
            }
            j.insert("profiles".into(), serde_json::Value::Object(ps));
        }
        serde_json::to_string_pretty(&serde_json::Value::Object(j)).unwrap_or_default() + "\n"
    }

    /// Keeps the choices as they are now under a name (an old profile of that name is replaced).
    pub fn save_profile(&mut self, raw: &str) -> Option<String> {
        let name = profile_name(raw)?;
        // one profile per name, whatever its case
        self.profiles.retain(|k, _| !ieq(k, &name));
        self.profiles.insert(
            name.clone(),
            Profile { overrides: self.overrides.clone(), series_s: self.series_s, intro: self.intro, frame_rate: None },
        );
        Some(name)
    }

    /// Makes a profile the choices. A switch the daily script does not have (any more) is left
    /// out; the rest of the profile still applies. Returns how many were left out, or None when
    /// the profile is missing, invalid or entirely unavailable. The stored profile stays intact.
    pub fn apply_profile(&mut self, daily: &Daily, name: &str) -> Option<usize> {
        let (choices, skipped) = self.profile_choices(daily, name)?;
        self.overrides = choices.overrides;
        self.series_s = choices.series_s;
        self.intro = choices.intro;
        Some(skipped)
    }

    /// Validate the same replacement for preview, the active badge and
    /// applying. Only the three choice fields are meaningful on the result.
    /// Avoid cloning every other profile to check a single badge.
    pub fn profile_choices(&self, daily: &Daily, name: &str) -> Option<(State, usize)> {
        let p = self.profiles.get(name)?;
        let mut choices = State { series_s: p.series_s, intro: p.intro, ..State::default() };
        let mut skipped = 0;
        for (k, v) in &p.overrides {
            if daily.contains(k) || is_optional_switch(k) {
                if !choices.set(daily, k, v.on, Some(v.val.clone())) {
                    return None;
                }
                // Preserve a hand-pinned choice shared with this profile
                // even if the script has since adopted the same default.
                if self.overrides.get(k) == Some(v) {
                    choices.retain_pin(daily, k, v);
                }
            } else {
                skipped += 1;
            }
        }
        if skipped > 0 && skipped == p.overrides.len() {
            return None;
        }
        Some((choices, skipped))
    }

    /// Optimistic concurrency check for the Support preview and one-step undo.
    /// Include the actual script so a change in defaults also invalidates a review.
    /// Profiles, save retention and unknown keys are kept from the fresh disk read.
    pub fn review_key(&self, daily: &Daily) -> String {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        for line in &daily.lines {
            hash.update(line.as_bytes());
            hash.update(b"\n");
        }
        hash.update(daily.layer.to_le_bytes());
        hash.update(serde_json::to_vec(&(&self.overrides, self.series_s, self.intro))
            .expect("switches and start options are serializable"));
        format!("{:x}", hash.finalize())
    }

    pub fn check_review(&self, daily: &Daily, expected: &str) -> Result<(), String> {
        if expected != self.review_key(daily) {
            return Err("Settings changed on disk. Review the current choices before trying again.".into());
        }
        Ok(())
    }

    /// Applies a settings code: replaces the switch overrides with the code's choices, skipping
    /// switches this daily script does not have, and sets the start choices it names. Every value
    /// is checked before anything changes; a bad value returns Err and leaves the state as it was.
    pub fn apply_code(
        &mut self,
        daily: &Daily,
        switches: &BTreeMap<String, Value>,
        series_s: Option<bool>,
        intro: Option<bool>,
    ) -> Result<usize, String> {
        let mut next = self.clone();
        next.overrides.clear();
        let mut skipped = 0usize;
        for (name, v) in switches {
            if daily.contains(name) || is_optional_switch(name) {
                if !next.set(daily, name, v.on, Some(v.val.clone())) {
                    return Err(format!("That value can't go in the script: {name}"));
                }
            } else {
                skipped += 1;
            }
        }
        // The daily script may change between the launcher preview and this read.
        if !switches.is_empty() && skipped == switches.len() {
            return Err("None of those switches are available. Your settings are unchanged.".into());
        }
        if let Some(v) = series_s {
            next.series_s = v;
        }
        if let Some(v) = intro {
            next.intro = v;
        }
        *self = next;
        Ok(skipped)
    }

    // Called after set or apply_code validates a choice. Only an exact
    // existing script default can be restored this way.
    pub fn retain_pin(&mut self, daily: &Daily, name: &str, value: &Value) {
        if !self.overrides.contains_key(name) && daily.default_of(name).as_ref() == Some(value) {
            self.overrides.insert(name.to_owned(), value.clone());
        }
    }

    /// The choices are what applying this profile gives.
    pub fn profile_active(&self, daily: &Daily, name: &str) -> bool {
        self.profile_choices(daily, name).is_some_and(|(probe, _)| {
            probe.overrides == self.overrides && probe.series_s == self.series_s && probe.intro == self.intro
        })
    }

    /// The daily launcher exactly: no choice, no series s, no intro. Profiles stay.
    pub fn back_to_daily(&mut self) {
        self.overrides.clear();
        self.series_s = false;
        self.intro = false;
    }

    /// Automatic save backups kept: DEFAULT_KEEP_AUTO (10) unless set; Some(0) = keep all.
    /// A profile never carries this, so applying one leaves retention as it is.
    pub fn backup_keep_auto(&self) -> usize {
        match self.backup_keep {
            Some(0) => usize::MAX,
            Some(n) => n.min(1000) as usize,
            None => DEFAULT_KEEP_AUTO,
        }
    }

    /// A switch the daily script no longer has is dropped.
    pub fn prune(&mut self, daily: &Daily) {
        self.overrides.retain(|k, _| daily.contains(k) || is_optional_switch(k));
    }

    pub fn effective(&self, daily: &Daily, name: &str) -> Option<Value> {
        self.overrides.get(name).cloned().or_else(|| daily.default_of(name)).or_else(|| optional_default(name))
    }

    /// Set-Sw of the prototype. `val` None keeps the current value; off forgets the value (it is
    /// the daily one when turned on again); a choice equal to the daily one is no override.
    /// Returns false, and changes nothing, for a value that is not safe to paste into the script
    /// (see `safe_value`).
    pub fn set(&mut self, daily: &Daily, name: &str, on: bool, val: Option<String>) -> bool {
        let Some(d) = daily.default_of(name) else {
            // Optional controls may be missing from a customized script.
            // The launcher can still opt in for this run (the run copy gets the line, never the
            // daily script); any other line the daily script does not have is left out.
            if optional_info(name).is_none() {
                return true;
            }
            if !on {
                self.overrides.remove(name);
                return true;
            }
            let v = val.unwrap_or_else(|| optional_on_default(name).to_owned());
            if !safe_value(daily, name, &v) || !optional_allowed(name, &v) {
                return false;
            }
            if name == FRAME_WARP_SWITCH && ieq(&v, "\"off\"") {
                self.overrides.remove(name);
            } else {
                self.overrides.insert(name.to_owned(), Value { on: true, val: v });
            }
            return true;
        };
        let mut val = match val {
            Some(v) => v,
            None => self.effective(daily, name).map(|e| e.val).unwrap_or_default(),
        };
        if on && !safe_value(daily, name, &val) {
            return false;
        }
        if on && !optional_value_ok(daily, name, &val) {
            return false;
        }
        if !on {
            val = d.val.clone();
        }
        // two active lines of one name: keep the choice so the run copy has only one
        let ambiguous = daily.get(name).is_some_and(|s| s.lines.iter().filter(|l| !l.off).count() > 1);
        if !ambiguous && on == d.on && ieq(&val, &d.val) {
            self.overrides.remove(name);
        } else {
            self.overrides.insert(name.to_owned(), Value { on, val });
        }
        true
    }
}

/// A value the run copy may hold for a switch: one of the daily script's own values for that
/// name, a double-quoted string with nothing PowerShell would end or expand (no `"`, backtick,
/// `$`, line breaks or other control characters), or `Join-Path $here|$bin '<folder>'` with no
/// quote in the folder. `rewrite` pastes the value into a script that runs with
/// -ExecutionPolicy Bypass, so anything else (from the page or a hand-edited launcher.json) is refused.
pub fn safe_value(daily: &Daily, name: &str, val: &str) -> bool {
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^"[^"`$\x00-\x1f\x7f]*"$"#).unwrap());
    static JOIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^Join-Path \$(?i:here|bin) '[^'`$\x00-\x1f\x7f]+'$").unwrap());
    if daily.get(name).is_some_and(|s| s.lines.iter().any(|l| l.val == val)) {
        return true;
    }
    val.len() <= 1024 && (QUOTED.is_match(val) || JOIN.is_match(val))
}

/// Write-Run of the prototype: the daily lines with each overridden switch rewritten.
/// On: the line whose value is the chosen one (else the first active, else the first) becomes
/// active with that value; every other active line of the name is commented out. Off: the active
/// lines are commented out. Lines already commented out are left exactly as written.
/// Returns the new lines and the lines that changed, in file order.
pub fn rewrite(daily: &Daily, state: &State) -> (Vec<String>, Vec<String>) {
    let mut out = daily.lines.clone();
    let mut changed: Vec<(usize, String)> = Vec::new();
    for s in &daily.switches {
        let Some(o) = state.overrides.get(&s.name) else { continue };
        // a value that could break out of its line (a damaged or hand-edited launcher.json) is
        // no choice: the daily lines stay as they are; the same for an optional switch's
        // out-of-whitelist value, daily line or not
        if o.on && (!safe_value(daily, &s.name, &o.val) || !optional_value_ok(daily, &s.name, &o.val)) {
            continue;
        }
        let pick = if o.on {
            s.lines
                .iter()
                .find(|l| ieq(&l.val, &o.val))
                .or_else(|| s.lines.iter().find(|l| !l.off))
                .or_else(|| s.lines.first())
        } else {
            None
        };
        for l in &s.lines {
            let orig = &daily.lines[l.index];
            let Some(p) = parse_line(orig) else { continue };
            let new = if pick.is_some_and(|p| p.index == l.index) {
                if p.is_cond && !ieq(&l.val, &o.val) {
                    // a chosen value that differs from a guarded line's own value must not stay inside the
                    // guard: when the guard is false the choice would silently never apply
                    let indent = &orig[..orig.len() - orig.trim_start().len()];
                    let note = if p.note.is_empty() { String::new() } else { format!("  # {}", p.note) };
                    format!("{indent}$env:{} = {}{}", s.name, o.val, note)
                } else {
                    // active or commented, top-level or guarded: the guard and the note stay byte for byte
                    format!("{}$env:{} = {}{}", p.prefix, s.name, o.val, p.rest)
                }
            } else if l.off {
                continue;
            } else if p.is_cond {
                // a one-line guard: comment the whole line, never the assignment inside the braces
                // (that would comment out the closing brace and leave an unclosed block)
                let ws = orig.len() - orig.trim_start().len();
                format!("{}# {}", &orig[..ws], &orig[ws..])
            } else {
                format!("{}# $env:{} = {}{}", p.prefix, s.name, l.val, p.rest)
            };
            if &new != orig {
                out[l.index] = new.clone();
                changed.push((l.index, new));
            }
        }
    }
    let mut extra = Vec::new();
    let injected = optional_run_lines(daily, state);
    if !injected.is_empty() {
        let pos = out
            .iter()
            .position(|l| {
                let t = l.trim_start();
                t.starts_with("$logs = Join-Path") || t.starts_with("New-Item -ItemType Directory -Force") || t.starts_with("$p = Start-Process")
            })
            .unwrap_or(out.len());
        for (i, (_, line)) in injected.iter().enumerate() {
            out.insert(pos + i, line.clone());
            extra.push(line.clone());
        }
    }
    changed.sort_by_key(|(i, _)| *i);
    let mut lines: Vec<String> = changed.into_iter().map(|(_, l)| l).collect();
    lines.extend(extra);
    (out, lines)
}

/// One line the run copy has differently from the daily script. `line` is
/// the 1-based position in the run copy (`rewrite`'s output): changed
/// daily lines and injected optional lines share that one coordinate
/// system, so `out[line - 1]` is always the `after` line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DiffLine {
    pub line: usize,
    pub name: String,
    pub before: String,
    pub after: String,
}

/// "Your launch vs the daily script": every line `rewrite` changes, in file order.
pub fn diff(daily: &Daily, state: &State) -> Vec<DiffLine> {
    let (out, _) = rewrite(daily, state);
    // Injected optional lines, located in the order `rewrite` inserted them so
    // the base (daily) lines still align one to one with the daily script.
    let injected = optional_run_lines(daily, state);
    let mut inserted: Vec<(usize, String, String)> = Vec::new();
    let mut from = 0usize;
    for (name, line) in &injected {
        if let Some(rel) = out[from..].iter().position(|l| l == line) {
            inserted.push((from + rel, name.clone(), line.clone()));
            from += rel + 1;
        }
    }
    // Base rows keep their run-copy index (injected lines before them are
    // already counted in it), so every DiffLine numbers the run copy.
    let base: Vec<(usize, &String)> = out.iter().enumerate().filter(|(i, _)| !inserted.iter().any(|(at, _, _)| at == i)).map(|(i, l)| (i, l)).collect();
    let mut lines: Vec<DiffLine> = base
        .iter()
        .zip(&daily.lines)
        .filter(|((_, new), old)| *new != *old)
        .map(|((at, new), old)| DiffLine {
            line: at + 1,
            name: parse_line(old).map(|p| p.name.to_owned()).unwrap_or_default(),
            before: old.clone(),
            after: (*new).clone(),
        })
        .collect();
    for (i, name, line) in inserted {
        lines.push(DiffLine { line: i + 1, name, before: String::new(), after: line });
    }
    lines.sort_by_key(|d| d.line);
    lines
}

/// Drop the same CSI sequences as the reference pattern in the tests. A log can
/// carry several per line. Scan ASCII escapes and copy only the gaps between them.
pub fn strip_ansi(line: &str) -> std::borrow::Cow<'_, str> {
    let bytes = line.as_bytes();
    let mut scan = 0;
    let mut kept = 0;
    let mut out = String::new();
    while let Some(offset) = line[scan..].find('\x1b') {
        let start = scan + offset;
        scan = start + 1;
        if bytes.get(scan) != Some(&b'[') {
            continue;
        }
        scan += 1;
        while matches!(bytes.get(scan), Some(b'0'..=b'9' | b';' | b'?')) {
            scan += 1;
        }
        if bytes.get(scan).is_some_and(u8::is_ascii_alphabetic) {
            if kept == 0 {
                out.reserve(line.len());
            }
            out.push_str(&line[kept..start]);
            scan += 1;
            kept = scan;
        }
    }
    if kept == 0 {
        return std::borrow::Cow::Borrowed(line);
    }
    out.push_str(&line[kept..]);
    std::borrow::Cow::Owned(out)
}

/// A frame this long counts as a freeze (the daily script's LARP_LONG_FRAME_MS is 250 too).
pub const FREEZE_MS: f32 = 250.0;

/// What one run's log says about it. Everything is read from the layer's own lines; a field the
/// log does not give stays empty (the exit code is only in the launch console, never in the log).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    /// first and last time stamp, as written (UTC), "" when the log has none
    pub started: String,
    pub ended: String,
    pub seconds: u64,
    /// median and 10th percentile of the meter's "N fps" lines (title frames, before frame generation)
    pub fps: Option<f32>,
    pub fps_low: Option<f32>,
    /// meter windows (about 5 s each) whose longest time between presents was FREEZE_MS or more
    pub freezes: u32,
    pub longest_ms: f32,
    pub warns: u32,
    pub errors: u32,
    /// the layer wrote "title: ending": the game was closed, it did not die
    pub clean_end: bool,
    pub first_error: String,
    pub lines: u32,
    /// the graphics card as the layer's start banner names it: "name · driver N · N GB"
    pub gpu: String,
    /// a plain-word guess at what ended the run, from the first known crash sign in the log; "" when none
    pub cause: String,
    /// for an access violation in the game image, where it faulted ("larp-image+0x..", the
    /// offset only; the image name's hash is never kept); "" when the log gives no such site
    pub fault: String,
}

const MEMORY: &str = "it ran out of memory";
const COMMIT: &str = "Windows reached its memory commit limit";
const VRAM: &str = "the graphics card ran out of video memory";

/// Known crash signs. A specific fault takes priority over memory
/// pressure, which the allocator can recover from. The distinction
/// between commitment and VRAM follows Tequila 0.3.0's launcher.
const CAUSES: &[(&[&str], &str)] = &[
    (&["0x887a0005", "device_removed", "0x887a0006", "device_hung", "0x887a0007", "device_reset", "vk_error_device_lost"], "the graphics driver reset (a gpu crash)"),
    // A real Rust panic. The copyslab/one-maker "(must be zero; said once)" ERROR is a
    // warning (a slab miss), not a panic: treating it as the crash cause hid the
    // title's own unhandled exception later in the log.
    (&["panicked at"], "the game layer stopped on an internal error (a panic)"),
    (&["access violation", "access_violation", "0xc0000005"], "the game crashed (access violation)"),
    // An unhandled exception raised inside the title image (e.g. 0xc0000094 divide by
    // zero); access violations above keep their own cause and fault offset.
    (&["unhandled exception 0x"], "the game crashed inside the title (unhandled Windows exception)"),
    (&["windows commit limit reached", "os error 1455", "error_commitment_limit", "paging file is too small", "0x800705af"], COMMIT),
    (&["out of vram", "out of video memory", "out_of_device_memory"], VRAM),
    (&["out of memory", "out_of_host_memory", "e_outofmemory"], MEMORY),
];

fn cause_of(line: &str) -> Option<&'static str> {
    static RX: LazyLock<regex::RegexSet> = LazyLock::new(|| {
        let patterns = CAUSES.iter().map(|(terms, kind)| {
            let terms = terms.iter().map(|s| regex::escape(s)).collect::<Vec<_>>().join("|");
            if *kind == COMMIT { format!(r"\b(?:{terms})\b") } else { terms }
        });
        regex::RegexSetBuilder::new(patterns).case_insensitive(true).unicode(false).build().unwrap()
    });
    RX.matches(line).iter().next().map(|i| CAUSES[i].1)
}

/// The fault offset of an access violation in the game image, from a real header line only
/// (from VODKA pull request 2951, skuza-oss/vodka, GPL-3.0-or-later): the trimmed line must
/// start with the loader's unhandled-exception header, the reported code must be the access
/// violation the summary is about, and the site token must name the game image. A header a
/// title line merely quotes (or one reporting another code) supplies no site, so two runs
/// that fault at different offsets stay told apart without either being given a guessed cause.
fn game_fault_offset(line: &str) -> Option<u64> {
    if !matches!(line.trim_start().as_bytes().first(), Some(b'l' | b'L' | b'u' | b'U')) { return None }
    let lower = line.to_ascii_lowercase();
    let trimmed = lower.trim();
    let header = trimmed.strip_prefix("larp: ").unwrap_or(trimmed).strip_prefix("unhandled exception ")?;
    let (reported, location) = header.split_once(" at ")?;
    if u32::from_str_radix(reported.strip_prefix("0x")?, 16).ok()? != 0xc000_0005 {
        return None;
    }
    let token = location.split_whitespace().next()?;
    let (module, offset) = token.rsplit_once("+0x")?;
    if token.len() > 120 || !(module.starts_with("larp-image-") && module.ends_with(".dll")) || offset.is_empty() || !offset.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(offset, 16).ok()
}

/// `gpu   NVIDIA NVIDIA GeForce RTX 9999 (vendor 0x.., device 0x..), driver 1.2; ... 16000 MiB own memory; ...`
fn gpu_of(line: &str) -> Option<String> {
    static RX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^gpu\s+(.+?) \(vendor [^)]*\), driver ([\w.]+);(?:.*?\b(\d+) MiB own memory)?").unwrap()
    });
    let m = RX.captures(line)?;
    let mut words: Vec<&str> = m[1].split_whitespace().collect();
    words.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    let mut out = format!("{} · driver {}", words.join(" "), &m[2]);
    if let Some(mib) = m.get(3).and_then(|x| x.as_str().parse::<f64>().ok()) {
        out.push_str(&format!(" · {:.0} GB", mib / 1024.0));
    }
    Some(out)
}

/// Parsed tracing header, shared by the console and the session recap. The message
/// borrows the rest of the line, so long diagnostics are never scanned by the header regex.
#[derive(Debug, PartialEq)]
pub struct LogLine<'a> {
    pub stamp: &'a str,
    pub level: &'a str,
    pub target: &'a str,
    pub message: &'a str,
}

pub fn log_line(line: &str) -> Option<LogLine<'_>> {
    // Tracing's common UTC prefix uses only ASCII. Fall back for other accepted
    // forms, including Unicode digits and non-ASCII whitespace.
    let b = line.as_bytes();
    if b.len() >= 25 && b[4] == b'-' && b[7] == b'-' && b[10] == b'T' && b[13] == b':' && b[16] == b':'
        && [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18].iter().all(|&i| b[i].is_ascii_digit())
    {
        let mut i = 19;
        if b[i] == b'.' && b[i + 1].is_ascii_digit() {
            i += 2;
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
        if b.get(i) == Some(&b'Z') {
            i += 1;
        }
        if b.get(i) == Some(&b' ') {
            let after = line[i..].trim_start();
            if let Some((level, rest)) = after.split_once(char::is_whitespace)
                && matches!(level, "INFO" | "WARN" | "ERROR" | "DEBUG" | "TRACE")
            {
                let body = rest.trim_start();
                if !body.is_empty() {
                    let (target, message) = body.split_once(char::is_whitespace)
                        .and_then(|(first, msg)| Some((first.strip_suffix(':')?, msg)))
                        .filter(|(name, _)| !name.is_empty())
                        .unwrap_or(("", body));
                    return Some(LogLine { stamp: &line[..19], level, target, message });
                }
            }
        }
    }
    log_line_regex(line)
}

fn log_line_regex(line: &str) -> Option<LogLine<'_>> {
    static LINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(?:\.\d+)?Z?\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s+(?:(\S+?):\s)?").unwrap()
    });
    let m = LINE.captures(line)?;
    Some(LogLine {
        stamp: m.get(1)?.as_str(),
        level: m.get(2)?.as_str(),
        target: m.get(3).map(|t| t.as_str()).unwrap_or(""),
        message: &line[m.get(0)?.end()..],
    })
}

pub fn summarize_log(text: &str) -> RunSummary {
    static FPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+(?:\.\d+)?) fps\b").unwrap());
    static LONGEST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\blongest (\d+(?:\.\d+)?)").unwrap());
    let mut s = RunSummary::default();
    let mut fps: Vec<f32> = Vec::new();
    for raw in text.lines() {
        let line = strip_ansi(raw.trim_end_matches('\r'));
        if line.trim().is_empty() {
            continue;
        }
        s.lines += 1;
        if matches!(s.cause.as_str(), "" | MEMORY | COMMIT | VRAM) {
            if let Some(what) = cause_of(&line) {
                // No extra scans during normal play. Refine a general
                // memory hint, or supersede it with the actual fault.
                if matches!(s.cause.as_str(), "" | MEMORY) || !matches!(what, MEMORY | COMMIT | VRAM) {
                    s.cause = what.to_owned();
                }
            }
        }
        if s.fault.is_empty() {
            if let Some(offset) = game_fault_offset(&line) {
                s.fault = format!("larp-image+0x{offset:x}");
            }
        }
        let Some(m) = log_line(&line) else {
            if s.gpu.is_empty() && line.starts_with("gpu") {
                s.gpu = gpu_of(&line).unwrap_or_default();
            }
            continue;
        };
        if s.started.is_empty() {
            s.started = m.stamp.to_owned();
        }
        s.ended.clear();
        s.ended.push_str(m.stamp);
        let target = m.target;
        let msg = m.message;
        match m.level {
            "WARN" => s.warns += 1,
            "ERROR" => {
                s.errors += 1;
                if s.first_error.is_empty() {
                    s.first_error = msg.chars().take(160).collect();
                }
            }
            _ => {}
        }
        if target.ends_with("host::meter") {
            if let Some(f) = FPS.captures(msg).and_then(|f| f[1].parse::<f32>().ok()) {
                fps.push(f);
            } else if msg.starts_with("times between presents") {
                // the first "longest" of the line is the longest time between two presents
                if let Some(ms) = LONGEST.captures(msg).and_then(|l| l[1].parse::<f32>().ok()) {
                    if ms >= FREEZE_MS {
                        s.freezes += 1;
                    }
                    s.longest_ms = s.longest_ms.max(ms);
                }
            }
        }
        if msg.starts_with("title: ending") {
            s.clean_end = true;
        }
    }
    let stamp = |t: &str| chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S").ok();
    if let (Some(a), Some(b)) = (stamp(&s.started), stamp(&s.ended)) {
        s.seconds = (b - a).num_seconds().max(0) as u64;
    }
    if !fps.is_empty() {
        fps.sort_by(|a, b| a.total_cmp(b));
        s.fps = Some(fps[fps.len() / 2]);
        s.fps_low = Some(fps[fps.len() / 10]);
    }
    s
}

/// The run copy's bytes: a header line, then the lines, CRLF, UTF-8 with a BOM (Windows
/// PowerShell 5.1 reads a BOM-less file as the ANSI code page).
pub fn encode_run(header: &str, lines: &[String]) -> Vec<u8> {
    let mut s = String::from("\u{feff}");
    s.push_str(header);
    s.push_str("\r\n");
    for l in lines {
        s.push_str(l);
        s.push_str("\r\n");
    }
    s.into_bytes()
}

/// `frame_rate = N` from options.ini; 60 when absent.
pub fn frame_rate(ini: &str) -> String {
    static RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*frame_rate\s*=\s*(\d+)").unwrap());
    split_lines(ini)
        .iter()
        .find_map(|l| RX.captures(l).map(|m| m[1].to_owned()))
        .unwrap_or_else(|| "60".to_owned())
}

/// Refuse ambiguous lines. Preserve the rest of the file including the
/// original byte order mark, comments, line endings and spacing.
pub fn with_frame_rate(text: &str, fps: u32) -> Result<String, &'static str> {
    if !matches!(fps, 30 | 40 | 60) {
        return Err("Choose a frame cap of 30, 40 or 60.");
    }
    let mut range = None;
    let mut offset = 0;
    for line in text.split_inclusive(['\r', '\n']) {
        let trimmed = if offset == 0 { line.trim_start_matches('\u{feff}') } else { line };
        if let Some((key, value)) = trimmed.split_once('=')
            && key.trim().eq_ignore_ascii_case("frame_rate")
        {
            let value = value.trim_start();
            let n = value.bytes().take_while(u8::is_ascii_digit).count();
            let tail = value[n..].trim_start();
            if range.is_some() || key.trim() != "frame_rate" || n == 0 || (!tail.is_empty() && !tail.starts_with([';', '#'])) {
                return Err("Check the frame_rate line in options.ini. The frame cap was left alone.");
            }
            let start = offset + line.len() - value.len();
            range = Some(start..start + n);
        }
        offset += line.len();
    }
    let mut next = text.to_owned();
    if let Some(r) = range {
        next.replace_range(r, &fps.to_string());
    } else {
        let newline = if text.contains('\n') && !text.contains("\r\n") { "\n" } else { "\r\n" };
        if !text.is_empty() && !text.ends_with(['\r', '\n']) {
            next.push_str(newline);
        }
        next.push_str(&format!("frame_rate = {fps}{newline}"));
    }
    Ok(next)
}

/// A shader pack folder the picker may offer without a line of its own in the daily script:
/// any folder (a pack the rig adds later, e.g. narrow-try), except `*-src` source folders, made of characters that are safe inside the script's quotes.
pub fn is_offered_pack(dir: &str) -> bool {
    static OK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]*$").unwrap());
    let d = dir.to_lowercase();
    OK.is_match(dir) && !d.ends_with("-src") && d != "grp-"
}

/// The script value that points LARP_SHADER_REPLACE at a folder of play\shader-packs.
pub fn pack_value(dir: &str) -> String {
    format!(r"Join-Path $here 'shader-packs\{dir}'")
}

/// The groups of shader-packs\GROUPS.md and how many shaders each adds: its `## gi-lighting (23)`
/// headings. Nothing else of the file is read.
pub fn pack_counts(md: &str) -> BTreeMap<String, u32> {
    static HEAD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^##\s+([A-Za-z0-9][A-Za-z0-9._-]*)\s+\((\d+)\)\s*$").unwrap());
    split_lines(md)
        .iter()
        .filter_map(|l| HEAD.captures(l).and_then(|m| Some((m[1].to_lowercase(), m[2].parse().ok()?))))
        .collect()
}

/// Where a folder switch points: `Join-Path $here 'x'` is play\\x, `Join-Path $bin 'x'` is
/// play\\bin\\x, `"C:\\x"` is itself. Anything else (another variable, a relative path) is not resolved.
pub fn resolve_dir(val: &str, here: &std::path::Path, bin: &std::path::Path) -> Option<std::path::PathBuf> {
    static JOIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Join-Path\s+\$(\w+)\s+'([^']+)'$").unwrap());
    if let Some(m) = JOIN.captures(val) {
        let base = match m[1].to_lowercase().as_str() {
            "here" => here,
            "bin" => bin,
            _ => return None,
        };
        return Some(base.join(&m[2]));
    }
    let q = val.strip_prefix('"')?.strip_suffix('"')?;
    let path = std::path::Path::new(q);
    if path.is_absolute() && !q.contains('$') { Some(path.to_owned()) } else { None }
}

/// `larp-200-fix-ab1212` -> `ab-1212`; `Rollback-To-ab1211` -> `ab-1211`.
pub fn build_label(stem: &str, prefix: &str) -> String {
    static RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^ab(\d)").unwrap());
    let rest = if stem.len() >= prefix.len() && stem[..prefix.len()].eq_ignore_ascii_case(prefix) {
        &stem[prefix.len()..]
    } else {
        stem
    };
    RX.replace(rest, "ab-$1").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic lines in the shape of the daily script; nothing here comes from the live file.
    const FIXTURE: &str = "param([switch]$Intro)\r\n\
$bin = $PSScriptRoot\r\n\
$env:LARP_ALPHA = \"1\"  # alpha: first note\r\n\
$env:LARP_BETA = \"reduced\"  # beta note\r\n\
# $env:LARP_GAMMA = \"1\"  # gamma: off by default\r\n\
$env:LARP_DIR = Join-Path $bin 'streamline'  # dir: two variants\r\n\
# $env:LARP_DIR = Join-Path $bin 'no-streamline'\r\n\
\x20   $env:LARP_INDENT = \"x\"\r\n\
# $env:LARP_PACK = \"..\\packs\\forks\"  # pack variant\r\n\
$env:LARP_PACK = Join-Path $bin 'replace-200'  # default pack\r\n\
$env:LARP_RATE = $opt['frame_rate']\r\n";

    fn daily() -> Daily {
        Daily::parse(&decode(FIXTURE.as_bytes()))
    }

    fn set(st: &mut State, d: &Daily, n: &str, on: bool, v: Option<&str>) {
        st.set(d, n, on, v.map(str::to_owned));
    }

    #[test]
    fn log_header_matches_the_reference_on_different_separators_and_targets() {
        for stamp in ["2026-01-01T02:03:04", "2026-01-01T02:03:04.10Z", "2026-01-01T02:03:04Z",
                      "2026-01-01T02:03:04.Z", "a", "2026-01-01T02:03:04.01234"] {
            for sep in ["", " ", "   ", "\t", "\u{2002}"] {
                for level in ["TRACE", "DEBUG", "INFO", "WARN", "ERROR", "WRONG"] {
                    for body in ["", "message", "a::b: hello", "a:   two", ": empty", ":: t", "é: ok", "a:\tb", "name no: msg"] {
                        let line = format!("{stamp}{sep}{level}{sep}{body}");
                        assert_eq!(log_line(&line), log_line_regex(&line), "{line:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn crash_matcher_keeps_the_first_rule_even_if_the_signs_arrive_in_reverse_order() {
        for (terms, expected) in CAUSES {
            for term in *terms {
                assert_eq!(cause_of(&format!("… {} …", term.to_ascii_uppercase())), Some(*expected));
            }
        }
        assert_eq!(cause_of("panicked at: out of memory, DEVICE_HUNG"), Some(CAUSES[0].1));
        assert_eq!(cause_of("no diagnostic here"), None);
    }

    #[test]
    fn ansi_scan_matches_the_original_pattern_including_partial_sequences() {
        let reference = Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").unwrap();
        let pieces = ["", "plain", "été 😎", "\x1b[31m", "\x1b[0m", "\x1b[?", "\x1b[", "\x1b", "[K", "\x1b[?25h", "\x1b[;中", "123M", "\x1b[1:2m"];
        for a in pieces {
            for b in pieces {
                for c in pieces {
                    let input = format!("{a}{b}{c}");
                    assert_eq!(strip_ansi(&input), reference.replace_all(&input, ""), "{input:?}");
                }
            }
        }
        assert!(matches!(strip_ansi("no color"), std::borrow::Cow::Borrowed(_)));
    }

    #[test]
    fn a_value_that_breaks_out_of_its_line_is_refused() {
        let d = daily();
        for bad in [
            "\"1\"\r\nStart-Process calc\r\n$env:X = \"",
            "\"$(Start-Process calc)\"",
            "\"a`\"b\"",
            "\"1\"; Start-Process calc",
            "1",
            "Join-Path $bin 'x'; calc",
            "Join-Path $env:TEMP 'x'",
            "Join-Path $bin 'x\r\ny'",
        ] {
            assert!(!safe_value(&d, "LARP_ALPHA", bad), "{bad:?}");
            let mut st = State::default();
            assert!(!st.set(&d, "LARP_ALPHA", true, Some(bad.to_owned())), "{bad:?}");
            assert!(st.overrides.is_empty(), "nothing stored for {bad:?}");
        }
        // a hand-edited launcher.json with such a value: the run copy keeps the daily line
        let mut st = State::default();
        st.overrides.insert("LARP_ALPHA".into(), Value { on: true, val: "\"1\"\r\ncalc\r\n#\"".into() });
        assert!(rewrite(&d, &st).1.is_empty());
        // what the page sends is fine: typed text through quote(), pack folders, the script's own lines
        for good in ["\"2\"", "\"C:\\some folder\\x\"", "\"\"", "Join-Path $here 'shader-packs\\grp-mesh'", "Join-Path $bin 'other'"] {
            assert!(safe_value(&d, "LARP_ALPHA", good), "{good:?}");
        }
        assert!(safe_value(&d, "LARP_PACK", "\"..\\packs\\forks\""), "a value the daily script has itself");
    }

    #[test]
    fn parses_switches_and_defaults() {
        let d = daily();
        let names: Vec<_> = d.switches.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["LARP_ALPHA", "LARP_BETA", "LARP_GAMMA", "LARP_DIR", "LARP_INDENT", "LARP_PACK"]);
        assert_eq!(d.get("LARP_ALPHA").unwrap().note, "alpha: first note");
        assert_eq!(d.default_of("LARP_GAMMA"), Some(Value { on: false, val: "\"1\"".into() }));
        assert_eq!(d.default_of("LARP_PACK"), Some(Value { on: true, val: "Join-Path $bin 'replace-200'".into() }));
        assert_eq!(d.get("LARP_DIR").unwrap().lines.len(), 2);
        assert!(!d.contains("LARP_RATE"), "an unquoted value is not a switch");
        assert_eq!(d.lines[7], "    $env:LARP_INDENT = \"x\"");
    }

    #[test]
    fn a_switch_knows_the_header_it_falls_under() {
        let d = Daily::parse(
            "$env:LARP_OLD = \"1\"
# --- ab-1214 (evening): fork ports ---
$env:LARP_A = \"1\"  # plain
# a plain comment is no header
# $env:LARP_B = \"0\"
# --- ab-1215 (night): QoL ---
$env:LARP_C = \"1\"
# $env:LARP_OLD = \"2\"
",
        );
        let sec = |n: &str| d.get(n).unwrap().section.clone();
        assert_eq!(sec("LARP_OLD"), "", "the first line of a name decides, not a later variant");
        assert_eq!(sec("LARP_A"), "ab-1214 (evening): fork ports");
        assert_eq!(sec("LARP_B"), "ab-1214 (evening): fork ports");
        assert_eq!(sec("LARP_C"), "ab-1215 (night): QoL");
        // a header changes nothing in the run copy
        assert!(rewrite(&d, &State::default()).1.is_empty());
    }

    #[test]
    fn no_overrides_changes_nothing() {
        let d = daily();
        let (out, changed) = rewrite(&d, &State::default());
        assert!(changed.is_empty());
        assert_eq!(out, d.lines);
    }

    #[test]
    fn off_comments_the_active_line() {
        let d = daily();
        let mut st = State::default();
        set(&mut st, &d, "LARP_ALPHA", false, None);
        let (out, changed) = rewrite(&d, &st);
        assert_eq!(changed, ["# $env:LARP_ALPHA = \"1\"  # alpha: first note"]);
        assert_eq!(out[2], changed[0]);
    }

    #[test]
    fn on_activates_a_commented_line_and_keeps_indent() {
        let d = daily();
        let mut st = State::default();
        set(&mut st, &d, "LARP_GAMMA", true, None);
        set(&mut st, &d, "LARP_INDENT", false, None);
        let (_, changed) = rewrite(&d, &st);
        assert_eq!(changed, ["$env:LARP_GAMMA = \"1\"  # gamma: off by default", "    # $env:LARP_INDENT = \"x\""]);
    }

    #[test]
    fn value_edit_substitutes_the_value() {
        let d = daily();
        let mut st = State::default();
        set(&mut st, &d, "LARP_BETA", true, Some("\"full\""));
        let (_, changed) = rewrite(&d, &st);
        assert_eq!(changed, ["$env:LARP_BETA = \"full\"  # beta note"]);
        // setting it back to the daily value is no override at all
        set(&mut st, &d, "LARP_BETA", true, Some("\"REDUCED\""));
        assert!(st.overrides.is_empty());
    }

    #[test]
    fn multi_variant_pick_swaps_lines() {
        let d = daily();
        let mut st = State::default();
        set(&mut st, &d, "LARP_DIR", true, Some("Join-Path $bin 'no-streamline'"));
        let (out, changed) = rewrite(&d, &st);
        assert_eq!(
            changed,
            [
                "# $env:LARP_DIR = Join-Path $bin 'streamline'  # dir: two variants",
                "$env:LARP_DIR = Join-Path $bin 'no-streamline'",
            ]
        );
        assert_eq!(out[5], changed[0]);
        assert_eq!(out[6], changed[1]);
        // a variant before the active line (the shader pack shape)
        let mut st = State::default();
        set(&mut st, &d, "LARP_PACK", true, Some("\"..\\packs\\forks\""));
        let (_, changed) = rewrite(&d, &st);
        assert_eq!(
            changed,
            ["$env:LARP_PACK = \"..\\packs\\forks\"  # pack variant", "# $env:LARP_PACK = Join-Path $bin 'replace-200'  # default pack"]
        );
    }

    #[test]
    fn unknown_value_goes_on_the_first_active_line() {
        let d = daily();
        let mut st = State::default();
        set(&mut st, &d, "LARP_DIR", true, Some("Join-Path $bin 'other'"));
        let (_, changed) = rewrite(&d, &st);
        assert_eq!(changed, ["$env:LARP_DIR = Join-Path $bin 'other'  # dir: two variants"]);
    }

    #[test]
    fn a_pack_without_a_line_goes_on_the_active_line_and_comes_back() {
        // the shader picker offers folders the script has no line for
        let d = Daily::parse(
            "$env:LARP_SHADER_REPLACE = Join-Path $bin 'shader-replace-200'  # default\r\n\
# $env:LARP_SHADER_REPLACE = Join-Path $here 'shader-packs\\forks'  # broken\r\n",
        );
        let mut st = State::default();
        let val = pack_value("grp-mesh");
        assert_eq!(val, r"Join-Path $here 'shader-packs\grp-mesh'");
        set(&mut st, &d, "LARP_SHADER_REPLACE", true, Some(&val));
        let (out, changed) = rewrite(&d, &st);
        assert_eq!(changed, vec![r"$env:LARP_SHADER_REPLACE = Join-Path $here 'shader-packs\grp-mesh'  # default"]);
        assert_eq!(out[1], d.lines[1], "the commented line is not touched");
        // the rewritten line is still one switch line with that value: the script stays valid
        let again = Daily::parse(&out.join("\r\n"));
        assert_eq!(again.default_of("LARP_SHADER_REPLACE").unwrap(), Value { on: true, val: val.clone() });
        assert_eq!(
            resolve_dir(&val, std::path::Path::new(r"C:\p"), std::path::Path::new(r"C:\p\bin")).unwrap(),
            std::path::Path::new(r"C:\p").join(r"shader-packs\grp-mesh")
        );
        // picking the daily one again is no choice at all
        set(&mut st, &d, "LARP_SHADER_REPLACE", true, Some("Join-Path $bin 'shader-replace-200'"));
        assert!(st.overrides.is_empty());
        assert!(rewrite(&d, &st).1.is_empty());
    }

    #[test]
    fn offered_packs_and_group_counts() {
        for ok in ["safe-guess", "grp-gi-lighting", "GRP-Post", "grp-a.b_c", "narrow-try", "forks"] {
            assert!(is_offered_pack(ok), "{ok}");
        }
        for no in ["forks-src", "grp-", "grp-a'b", "grp-a b", "grp-$x", "GROUPS md", ""] {
            assert!(!is_offered_pack(no), "{no}");
        }
        let c = pack_counts("# title\n\n## gi-lighting (23)\n| a | b |\n## Test\n## post (5)\r\n## Suspects (red, pink)\n## other (4)\n");
        assert_eq!(c.get("gi-lighting"), Some(&23));
        assert_eq!(c.get("post"), Some(&5));
        assert_eq!(c.get("other"), Some(&4));
        assert_eq!(c.len(), 3);
    }

    #[test]
    fn already_commented_lines_stay_byte_identical() {
        let d = daily();
        let mut st = State::default();
        set(&mut st, &d, "LARP_DIR", false, None);
        set(&mut st, &d, "LARP_PACK", false, None);
        let (out, changed) = rewrite(&d, &st);
        assert_eq!(out[6], d.lines[6]);
        assert_eq!(out[8], d.lines[8]);
        assert_eq!(changed.len(), 2);
        assert!(changed.iter().all(|l| l.starts_with("# $env:")));
    }

    #[test]
    fn off_forgets_the_value() {
        let d = daily();
        let mut st = State::default();
        set(&mut st, &d, "LARP_BETA", true, Some("\"full\""));
        set(&mut st, &d, "LARP_BETA", false, None);
        assert_eq!(st.overrides["LARP_BETA"], Value { on: false, val: "\"reduced\"".into() });
        set(&mut st, &d, "LARP_BETA", true, None);
        assert!(st.overrides.is_empty());
    }

    #[test]
    fn run_copy_has_bom_header_and_crlf() {
        let d = daily();
        let bytes = encode_run("# head", &d.lines);
        assert_eq!(&bytes[..3], &[0xef, 0xbb, 0xbf]);
        let text = String::from_utf8(bytes[3..].to_vec()).unwrap();
        assert!(text.starts_with("# head\r\nparam("));
        assert!(text.ends_with("$env:LARP_RATE = $opt['frame_rate']\r\n"));
        assert_eq!(split_lines(&text).len(), d.lines.len() + 1);
        // a BOM on the daily script is not part of its first line
        let with_bom = format!("\u{feff}{FIXTURE}");
        assert_eq!(Daily::parse(&decode(with_bom.as_bytes())).lines, d.lines);
    }

    #[test]
    fn state_json_round_trip_and_bom() {
        let j = "\u{feff}{\"overrides\":{\"LARP_A\":{\"on\":true,\"val\":\"\\\"2\\\"\"}},\"seriesS\":true,\"intro\":false}";
        let s = State::from_json(j);
        assert!(s.series_s && !s.intro);
        assert_eq!(s.overrides["LARP_A"], Value { on: true, val: "\"2\"".into() });
        assert_eq!(State::from_json(&s.to_json()), s);
        assert_eq!(State::from_json("{\"overrides\":{},\"seriesS\":false,\"intro\":false}"), State::default());
    }

    #[test]
    fn two_active_lines_last_wins_and_a_choice_sticks() {
        let d = Daily::parse("$env:LARP_P = Join-Path $bin 'replace-200'\r\n$env:LARP_P = Join-Path $here 'shader-packs\\forks'  # pack\r\n");
        assert_eq!(d.default_of("LARP_P").unwrap().val, r"Join-Path $here 'shader-packs\forks'");
        let mut st = State::default();
        set(&mut st, &d, "LARP_P", true, Some("Join-Path $bin 'replace-200'"));
        let (_, changed) = rewrite(&d, &st);
        assert_eq!(changed, [r"# $env:LARP_P = Join-Path $here 'shader-packs\forks'  # pack"]);
        set(&mut st, &d, "LARP_P", true, Some(r"Join-Path $here 'shader-packs\forks'"));
        let (_, changed) = rewrite(&d, &st);
        assert_eq!(changed, ["# $env:LARP_P = Join-Path $bin 'replace-200'"]);
    }

    #[test]
    fn frame_rate_lines() {
        assert_eq!(frame_rate(""), "60");
        assert_eq!(frame_rate("; c\r\nframe_rate = 40\r\n"), "40");
        assert_eq!(with_frame_rate("stream_budget = 2000\r\n", 30).unwrap(), "stream_budget = 2000\r\nframe_rate = 30\r\n");
        assert_eq!(with_frame_rate("a\nframe_rate=60\nb", 40).unwrap(), "a\nframe_rate=40\nb");
    }

    #[test]
    fn folder_switch_values_resolve() {
        use std::path::{Path, PathBuf};
        let (here, bin) = (Path::new(r"C:\rig\play"), Path::new(r"C:\rig\play\bin"));
        assert_eq!(resolve_dir("Join-Path $here 'cache-1'", here, bin), Some(here.join("cache-1")));
        assert_eq!(resolve_dir("Join-Path $bin 'dlss'", here, bin), Some(bin.join("dlss")));
        #[cfg(unix)]
        assert_eq!(resolve_dir(r#""/caches/one""#, here, bin), Some(PathBuf::from("/caches/one")));
        #[cfg(windows)]
        assert_eq!(resolve_dir(r#""D:\caches\one""#, here, bin), Some(PathBuf::from(r"D:\caches\one")));
        assert_eq!(resolve_dir("Join-Path $other 'x'", here, bin), None);
        assert_eq!(resolve_dir(r#""relative\x""#, here, bin), None);
        assert_eq!(resolve_dir(r#""$env:TEMP\x""#, here, bin), None);
    }

    #[test]
    fn labels() {
        assert_eq!(build_label("larp-200-fix-ab1212", "larp-200-fix-"), "ab-1212");
        assert_eq!(build_label("larp-200-fix-84fe50fd", "larp-200-fix-"), "84fe50fd");
        assert_eq!(build_label("Rollback-To-ab1211", "Rollback-To-"), "ab-1211");
    }

    #[test]
    fn backup_keep_round_trips_absent_is_none_zero_is_keep_all() {
        let plain = State::from_json("{\"overrides\":{},\"seriesS\":false,\"intro\":false}");
        assert_eq!(plain.backup_keep, None);
        assert_eq!(plain.backup_keep_auto(), 10);
        assert!(!plain.to_json().contains("backupKeep"), "written only when set");
        let zero = State::from_json("{\"overrides\":{},\"backupKeep\":0}");
        assert_eq!(zero.backup_keep, Some(0));
        assert_eq!(zero.backup_keep_auto(), usize::MAX, "0 keeps every automatic backup");
        assert!(zero.extra.is_empty(), "backupKeep is a known key, not kept as extra");
        let back = State::from_json(&zero.to_json());
        assert_eq!(back.backup_keep, Some(0));
        assert!(back.to_json().contains("\"backupKeep\": 0"));
        assert_eq!(State::from_json("{\"backupKeep\":25}").backup_keep_auto(), 25);
        assert_eq!(State::from_json("{\"backupKeep\":99999}").backup_keep_auto(), 1000);
        assert_eq!(State::from_json("{\"backupKeep\":\"x\"}").backup_keep, None);
        // a profile never carries the retention count and applying one leaves it alone
        let d = daily();
        let mut st = State::default();
        set(&mut st, &d, "LARP_GAMMA", true, None);
        st.backup_keep = Some(4);
        st.save_profile("kept");
        st.backup_keep = Some(7);
        st.apply_profile(&d, "kept").unwrap();
        assert_eq!(st.backup_keep, Some(7));
        assert_eq!(State::from_json(&st.to_json()).backup_keep, Some(7));
    }

    #[test]
    fn profiles_keep_matching_pins_and_reject_unusable_entries_atomically() {
        let d = daily();
        let mut st = State::default();
        let pin = d.default_of("LARP_ALPHA").unwrap();
        st.overrides.insert("LARP_ALPHA".into(), pin.clone());
        st.save_profile("original");
        assert!(st.profile_active(&d, "original"));
        set(&mut st, &d, "LARP_GAMMA", true, None);
        assert_eq!(st.apply_profile(&d, "original"), Some(0));
        assert_eq!(st.overrides.get("LARP_ALPHA"), Some(&pin));
        st.intro = true;
        let kept = st.overrides.clone();
        for (key, val) in [("LARP_GONE", "\"1\""), ("LARP_BETA", "\"$unsafe\"")] {
            let p = st.profiles.get_mut("original").unwrap();
            p.overrides.clear();
            p.overrides.insert(key.into(), Value { on: true, val: val.into() });
            assert_eq!(st.apply_profile(&d, "original"), None);
            assert_eq!(st.overrides, kept);
            assert!(st.intro);
        }
        st.back_to_daily();
        st.apply_code(&d, &kept, None, None).unwrap();
        assert!(st.overrides.is_empty());
        st.retain_pin(&d, "LARP_ALPHA", &pin);
        st.retain_pin(&d, "LARP_BETA", &Value { on: true, val: "\"$unsafe\"".into() });
        st.retain_pin(&d, "LARP_GONE", &pin);
        assert_eq!(st.overrides, kept);
    }

    #[test]
    fn old_launcher_json_loads_and_saves_without_new_keys() {
        // the prototype's file, byte for byte what it writes when nothing is chosen
        let old = "{\"overrides\":{},\"seriesS\":false,\"intro\":false}";
        let s = State::from_json(old);
        assert_eq!(s, State::default());
        let out: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
        assert_eq!(out, serde_json::from_str::<serde_json::Value>(old).unwrap(), "no profiles key while there is no profile");
        // with overrides, as the prototype writes them
        let old = "{\"overrides\":{\"LARP_ALPHA\":{\"on\":false,\"val\":\"\\\"1\\\"\"}},\"seriesS\":true,\"intro\":true}";
        let s = State::from_json(old);
        assert!(s.profiles.is_empty() && s.series_s && s.intro);
        assert_eq!(serde_json::from_str::<serde_json::Value>(&s.to_json()).unwrap(), serde_json::from_str::<serde_json::Value>(old).unwrap());
    }

    #[test]
    fn profiles_round_trip_and_unknown_keys_stay() {
        let d = daily();
        let mut st = State::from_json("{\"overrides\":{},\"seriesS\":false,\"intro\":false,\"later\":{\"x\":1}}");
        set(&mut st, &d, "LARP_GAMMA", true, None);
        st.series_s = true;
        assert_eq!(st.save_profile("  fps   run "), Some("fps run".into()));
        assert_eq!(st.save_profile("   "), None);
        let back = State::from_json(&st.to_json());
        assert_eq!(back, st);
        assert_eq!(back.profiles["fps run"].overrides["LARP_GAMMA"], Value { on: true, val: "\"1\"".into() });
        assert!(back.profiles["fps run"].series_s);
        assert_eq!(back.extra["later"]["x"], 1);
        // a profile of the same name in another case replaces the old one
        st.back_to_daily();
        assert_eq!(st.save_profile("FPS RUN"), Some("FPS RUN".into()));
        assert_eq!(st.profiles.len(), 1);
        assert!(st.profiles["FPS RUN"].overrides.is_empty());
        // a broken profiles value is no profile, and the rest still loads
        let odd = State::from_json("{\"overrides\":{},\"profiles\":[1,2],\"seriesS\":true}");
        assert!(odd.profiles.is_empty() && odd.series_s);
        let odd = State::from_json("{\"profiles\":{\"a\":7,\"b\":{}}}");
        assert_eq!(odd.profiles.keys().collect::<Vec<_>>(), ["b"]);
    }

    #[test]
    fn applying_a_profile_skips_missing_switches_and_replaces_the_choices() {
        let d = daily();
        let mut st = State::default();
        set(&mut st, &d, "LARP_GAMMA", true, None);
        set(&mut st, &d, "LARP_BETA", true, Some("\"full\""));
        st.intro = true;
        st.save_profile("pretty");
        // the stored profile also names a switch this script does not have
        st.profiles.get_mut("pretty").unwrap().overrides.insert("LARP_GONE".into(), Value { on: true, val: "\"1\"".into() });
        st.back_to_daily();
        set(&mut st, &d, "LARP_ALPHA", false, None);
        assert!(!st.profile_active(&d, "pretty"));
        assert_eq!(st.apply_profile(&d, "pretty"), Some(1), "one switch left out");
        assert_eq!(st.overrides.keys().collect::<Vec<_>>(), ["LARP_BETA", "LARP_GAMMA"]);
        assert!(st.intro && !st.series_s);
        assert!(st.profile_active(&d, "pretty"));
        assert!(st.profiles["pretty"].overrides.contains_key("LARP_GONE"), "the stored profile is kept whole");
        let (_, changed) = rewrite(&d, &st);
        assert_eq!(changed, ["$env:LARP_BETA = \"full\"  # beta note", "$env:LARP_GAMMA = \"1\"  # gamma: off by default"]);
        assert_eq!(st.apply_profile(&d, "nope"), None);
        // a profile entry equal to what the daily script does now is no override
        st.profiles.get_mut("pretty").unwrap().overrides.insert("LARP_ALPHA".into(), Value { on: true, val: "\"1\"".into() });
        st.apply_profile(&d, "pretty");
        assert!(!st.overrides.contains_key("LARP_ALPHA"));
    }

    #[test]
    fn preset_ops_on_missing_switches_are_ignored() {
        // a preset is a list of set() calls; names the script lacks do nothing, the rest applies
        let d = daily();
        let mut st = State::default();
        for (name, on, val) in [("LARP_NOT_THERE", true, Some("\"1\"")), ("LARP_ALPHA", false, None), ("LARP_BETA", true, Some("\"full\""))] {
            set(&mut st, &d, name, on, val);
        }
        assert_eq!(st.overrides.keys().collect::<Vec<_>>(), ["LARP_ALPHA", "LARP_BETA"]);
        let (out, changed) = rewrite(&d, &st);
        assert_eq!(changed.len(), 2);
        assert!(!out.iter().any(|l| l.contains("LARP_NOT_THERE")), "no line is invented");
        assert_eq!(out.len(), d.lines.len());
    }

    #[test]
    fn diff_lists_changed_lines_with_numbers() {
        let d = daily();
        assert!(diff(&d, &State::default()).is_empty());
        let mut st = State::default();
        set(&mut st, &d, "LARP_DIR", true, Some("Join-Path $bin 'no-streamline'"));
        set(&mut st, &d, "LARP_ALPHA", false, None);
        let got = diff(&d, &st);
        assert_eq!(got.iter().map(|l| l.line).collect::<Vec<_>>(), [3, 6, 7]);
        assert_eq!(got[0].name, "LARP_ALPHA");
        assert_eq!(got[0].before, "$env:LARP_ALPHA = \"1\"  # alpha: first note");
        assert_eq!(got[0].after, "# $env:LARP_ALPHA = \"1\"  # alpha: first note");
        assert_eq!(got[2].after, "$env:LARP_DIR = Join-Path $bin 'no-streamline'");
    }

    // The one-line guards of the daily script: lines 75, 115, 116, 117.
    const COND_FIXTURE: &str = concat!(
        "if (-not $env:LARP_BY_HASH_DIR -and (Test-Path (Join-Path $bin 'by-hash'))) { $env:LARP_BY_HASH_DIR = Join-Path $bin 'by-hash' }  # shader-fix lists shipped in bin\\by-hash\r\n",
        "if (Test-Path (Join-Path $bin 'shader-replace-200')) { $env:LARP_SHADER_REPLACE = Join-Path $bin 'shader-replace-200' }  # 2.0.0: compiled shader replacements\r\n",
        "if (Test-Path (Join-Path $bin 'streamline')) { $env:LARP_STREAMLINE_DIR = Join-Path $bin 'streamline' }  # 12-09: Streamline 2.14.16; 'no-streamline' = the layer's NGX path\r\n",
        "if ($env:LARP_STREAMLINE_DIR) { $env:LARP_FRAME_GENERATOR = \"streamline\" }  # 12-09: frame generation through Streamline\r\n",
    );

    #[test]
    fn conditional_one_liners_are_switches() {
        let d = Daily::parse(COND_FIXTURE);
        let names: Vec<_> = d.switches.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            ["LARP_BY_HASH_DIR", "LARP_SHADER_REPLACE", "LARP_STREAMLINE_DIR", "LARP_FRAME_GENERATOR"]
        );
        let val = |n: &str| d.default_of(n).unwrap();
        assert_eq!(val("LARP_BY_HASH_DIR"), Value { on: true, val: "Join-Path $bin 'by-hash'".into() });
        assert_eq!(val("LARP_SHADER_REPLACE"), Value { on: true, val: "Join-Path $bin 'shader-replace-200'".into() });
        assert_eq!(val("LARP_STREAMLINE_DIR"), Value { on: true, val: "Join-Path $bin 'streamline'".into() });
        assert_eq!(val("LARP_FRAME_GENERATOR"), Value { on: true, val: "\"streamline\"".into() });
        assert_eq!(
            d.get("LARP_FRAME_GENERATOR").unwrap().note,
            "12-09: frame generation through Streamline"
        );
        assert!(!d.get("LARP_FRAME_GENERATOR").unwrap().note.contains('}'));
        assert_eq!(d.get("LARP_SHADER_REPLACE").unwrap().note, "2.0.0: compiled shader replacements");
    }

    #[test]
    fn conditional_off_comments_the_whole_line() {
        let d = Daily::parse(COND_FIXTURE);
        let mut st = State::default();
        set(&mut st, &d, "LARP_FRAME_GENERATOR", false, None);
        set(&mut st, &d, "LARP_STREAMLINE_DIR", false, None);
        let (out, changed) = rewrite(&d, &st);
        assert_eq!(
            changed,
            [
                "# if (Test-Path (Join-Path $bin 'streamline')) { $env:LARP_STREAMLINE_DIR = Join-Path $bin 'streamline' }  # 12-09: Streamline 2.14.16; 'no-streamline' = the layer's NGX path",
                "# if ($env:LARP_STREAMLINE_DIR) { $env:LARP_FRAME_GENERATOR = \"streamline\" }  # 12-09: frame generation through Streamline",
            ]
        );
        assert!(changed.iter().all(|l| l.starts_with("# if (") && !l.contains("{# $env")));
        // the output stays valid PowerShell and still reads as the same switches, off
        let again = Daily::parse(&out.join("\r\n"));
        for n in ["LARP_STREAMLINE_DIR", "LARP_FRAME_GENERATOR"] {
            let v = again.default_of(n).unwrap();
            assert!(!v.on, "{n}");
            assert_eq!(v.val, d.default_of(n).unwrap().val);
        }
        // whitepsace before the guard is kept and the comment goes right after it
        let ind = Daily::parse("    if ($true) { $env:LARP_X = \"1\" }  # x\n");
        let mut s2 = State::default();
        set(&mut s2, &ind, "LARP_X", false, None);
        assert_eq!(rewrite(&ind, &s2).1, ["    # if ($true) { $env:LARP_X = \"1\" }  # x"]);
    }

    #[test]
    fn conditional_on_substitutes_inside_the_guard() {
        let d = Daily::parse(COND_FIXTURE);
        let mut st = State::default();
        set(&mut st, &d, "LARP_STREAMLINE_DIR", true, Some("Join-Path $bin 'no-streamline'"));
        set(&mut st, &d, "LARP_FRAME_GENERATOR", true, Some("\"dlss\""));
        let (out, changed) = rewrite(&d, &st);
        // a chosen value that differs from the guarded line's own value becomes an unconditional line,
        // so a false guard cannot drop the choice
        assert_eq!(
            changed,
            [
                "$env:LARP_STREAMLINE_DIR = Join-Path $bin 'no-streamline'  # 12-09: Streamline 2.14.16; 'no-streamline' = the layer's NGX path",
                "$env:LARP_FRAME_GENERATOR = \"dlss\"  # 12-09: frame generation through Streamline",
            ]
        );
        let again = Daily::parse(&out.join("\r\n"));
        assert_eq!(again.default_of("LARP_STREAMLINE_DIR").unwrap().val, "Join-Path $bin 'no-streamline'");
        assert_eq!(again.default_of("LARP_FRAME_GENERATOR").unwrap().val, "\"dlss\"");
        // diff names the guarded switch, not the condition
        let got = diff(&d, &st);
        assert_eq!(got.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["LARP_STREAMLINE_DIR", "LARP_FRAME_GENERATOR"]);
        assert_eq!(got[0].line, 3);
    }

    #[test]
    fn no_overrides_changes_nothing_with_conditionals() {
        let d = Daily::parse(COND_FIXTURE);
        let (out, changed) = rewrite(&d, &State::default());
        assert!(changed.is_empty());
        assert_eq!(out, d.lines);
    }

    #[test]
    fn multi_statement_lines_are_not_switches() {
        let d = Daily::parse(concat!(
            "if ($true) { $env:LARP_A = \"1\"; $env:LARP_B = \"2\" }\r\n",
            "if ($true) { $env:LARP_C = \"1\" } else { $env:LARP_D = \"2\" }\r\n",
            "if ($true) { $env:LARP_E = \"1\" } # one\r\n",
        ));
        let names: Vec<_> = d.switches.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["LARP_E"], "only the single-assignment guard is a switch");
        assert!(d.default_of("LARP_A").is_none() && d.default_of("LARP_C").is_none());
    }

    #[test]
    fn separates_pagefile_failures_and_video_memory_without_hiding_a_crash() {
        for msg in [
            "Windows commit limit reached while committing 64 bytes",
            "E_OUTOFMEMORY (os error 1455)",
            "0x800705AF",
            "The paging file is too small for this operation to complete.",
        ] {
            assert_eq!(summarize_log(msg).cause, COMMIT);
        }
        assert_eq!(summarize_log("GPU thread 1455 started, os error 14550").cause, "");
        assert_eq!(summarize_log("commit limit 64 GB, VRAM budget 6 GB").cause, "");
        assert_eq!(summarize_log("E_OUTOFMEMORY").cause, MEMORY);
        assert_eq!(summarize_log("out of memory\nOut of VRAM").cause, VRAM);
        assert_eq!(summarize_log("VK_ERROR_OUT_OF_DEVICE_MEMORY").cause, VRAM);
        assert_eq!(summarize_log("os error 1455\nE_OUTOFMEMORY").cause, COMMIT);
        assert_eq!(summarize_log("out of VRAM\nDEVICE_HUNG").cause, CAUSES[0].1);
        let panic = summarize_log("thread panicked at game.rs\nout of VRAM").cause;
        assert_eq!(panic, summarize_log("os error 1455\nthread panicked at game.rs").cause);
        assert_eq!(panic, summarize_log("thread panicked at game.rs: out of memory").cause);
        assert!(panic.contains("panic"));
    }

    #[test]
    fn log_summary_names_the_first_crash_sign() {
        let s = summarize_log("2026-12-10T08:00:00Z ERROR host::gpu: present failed: 0x887A0005\nthread 'x' panicked at src/a.rs\n");
        assert_eq!(s.cause, "the graphics driver reset (a gpu crash)");
        let s = summarize_log("thread 'main' panicked at src/a.rs:1:1\n");
        assert_eq!(s.cause, "the game layer stopped on an internal error (a panic)");
        assert_eq!(summarize_log("2026-12-10T08:00:00Z INFO host: fine\n").cause, "");
        let warning = "2026-12-10T08:00:00Z ERROR larp_gpu::copyslab: LARP_COPY_SLABS / LARP_ONE_MAKER: a card copy committed: its class's stock ran dry and the slab worker, not making a heap of it, had not answered the low stock in 250 ms (under bound and target) (must be zero; said once)\n";
        let s = summarize_log(warning);
        assert_eq!(s.cause, "", "a must-be-zero copyslab warning alone is not a crash cause");
        let s = summarize_log(&format!("{warning}larp: unhandled exception 0xc0000094 at larp-image-00112233aabbccdd.dll+0x2a (write 0x0)\n"));
        assert_eq!(s.cause, "the game crashed inside the title (unhandled Windows exception)", "the title's unhandled exception is the cause, not the earlier copyslab warning");
        let healthy = summarize_log("2026-12-10T08:00:00Z INFO larp_gpu::copyslab: copy slabs, card kinds (LARP_COPY_SLABS=verify) copy: MUST BE ZERO: stock ran dry with the worker 250 ms+ late on its low stock (under bound and target) 0, reused piece with no fill 0\n");
        assert_eq!(healthy.cause, "", "a healthy periodic statistics line is not a crash cause");
    }

    #[test]
    fn access_violation_fault_site_is_kept_and_stays_distinct() {
        // synthetic offsets only: real fault offsets are title data and never enter git
        let header = "larp: unhandled exception 0xc0000005 at larp-image-00112233aabbccdd.dll";
        for offset in ["1234", "5abc0"] {
            let s = summarize_log(&format!("{header}+0x{offset} (read 0x0)\n"));
            assert_eq!(s.cause, "the game crashed (access violation)");
            assert_eq!(s.fault, format!("larp-image+0x{offset}"), "the two synthetic sites stay told apart, hash dropped");
        }
        // a header a title line merely quotes supplies no site
        let quoted = summarize_log(&format!("title said: {header}+0x1234\n"));
        assert_eq!(quoted.fault, "");
        // a header reporting another code supplies no site (and no access-violation cause)
        let other = summarize_log(&format!("{}+0x1234\n", header.replace("0xc0000005", "0x80000003")));
        assert_eq!(other.fault, "");
        assert_eq!(other.cause, "the game crashed inside the title (unhandled Windows exception)");
        // a site in some other image is not the game image's fault
        let foreign = summarize_log(&format!("larp: unhandled exception 0xc0000005 at other-1234.dll+0x1234\n"));
        assert_eq!(foreign.fault, "");
        assert_eq!(foreign.cause, "the game crashed (access violation)", "the generic cause still stands without a site");
        // a bare mention keeps the old generic cause and no site
        let bare = summarize_log("access violation somewhere\n");
        assert_eq!((bare.cause.as_str(), bare.fault.as_str()), ("the game crashed (access violation)", ""));
        assert_eq!(game_fault_offset("larp: unhandled exception 0xc0000005 at larp-image-x.dll+0xzz"), None);
    }

    #[test]
    fn log_summary_reads_times_fps_freezes_and_the_end() {
        // synthetic lines in the layer's shape, with the colour codes it writes
        let log = "banner line without a stamp\r\n\
\x1b[2m2026-01-02T10:00:00.100000Z\x1b[0m \x1b[32m INFO\x1b[0m \x1b[2mlarp\x1b[0m\x1b[2m:\x1b[0m start\r\n\
2026-01-02T10:00:05.000000Z  INFO larp_gpu::host::meter: 60.0 fps, 16.7 ms/frame (x)\n\
2026-01-02T10:00:05.000001Z  INFO larp_gpu::host::meter: times between presents over 240 frames: shortest 3.8 ms, median 16.7, 95th percentile 18.8, 99th 60.6, longest 264.2; change from one to the next: median 0.2 ms, largest 900.0\n\
2026-01-02T10:00:10.000000Z  INFO larp_gpu::host::meter: 30.0 fps, 33.3 ms/frame (x)\n\
2026-01-02T10:00:10.000001Z  INFO larp_gpu::host::meter: times between presents over 150 frames: shortest 3.8 ms, median 33.3, longest 249.9; change\n\
2026-01-02T10:00:15.000000Z  INFO larp_gpu::host::meter: 40.0 fps, 25.0 ms/frame (x)\n\
2026-01-02T10:00:20.000000Z  WARN larp_gpu::list: slow, longest 999.0\n\
2026-01-02T10:00:30.000000Z ERROR larp_gpu::regions: something broke\n\
2026-01-02T10:10:00.000000Z ERROR larp_gpu::regions: again\n\
2026-01-02T11:00:01.900000Z  INFO larp_hle::modules::lifecycle: title: ending (suspended)\n";
        let s = summarize_log(log);
        assert_eq!((s.started.as_str(), s.ended.as_str()), ("2026-01-02T10:00:00", "2026-01-02T11:00:01"));
        assert_eq!(s.seconds, 3601);
        assert_eq!(s.fps, Some(40.0));
        assert_eq!(s.fps_low, Some(30.0));
        assert_eq!(s.freezes, 1, "264.2 counts, 249.9 and a non-meter line do not");
        assert_eq!(s.longest_ms, 264.2);
        assert_eq!((s.warns, s.errors), (1, 2));
        assert_eq!(s.first_error, "something broke");
        assert!(s.clean_end);
        assert_eq!(s.lines, 11);
        assert_eq!(s.gpu, "");
        let s = summarize_log("gpu            ACME ACME Pixel 9000 (vendor 0x1, device 0x2), driver 12.34; SM 6.8, 15995 MiB own memory; more\r\n");
        assert_eq!(s.gpu, "ACME Pixel 9000 · driver 12.34 · 16 GB");
        assert_eq!(gpu_of("gpu  Card (vendor 0x1, device 0x2), driver 7; nothing else"), Some("Card · driver 7".into()));
        // a start that never reached the layer's own lines
        let s = summarize_log("build   x\r\nsettings   y\r\n");
        assert_eq!(s, RunSummary { lines: 2, ..RunSummary::default() });
        assert!(!summarize_log("2026-01-02T10:00:00.1Z  INFO larp: start\n").clean_end);
    }

    #[test]
    fn frame_warp_optional_switch_is_injected_before_launch_and_kept_by_prune() {
        let d = Daily::parse("$env:LARP_ALPHA = \"1\"\r\n$logs = Join-Path $here 'logs'\r\n$p = Start-Process -FilePath x\r\n");
        let mut st = State::default();
        set(&mut st, &d, FRAME_WARP_SWITCH, true, Some("\"on\""));
        let (out, changed) = rewrite(&d, &st);
        let at = out.iter().position(|l| l == FRAME_WARP_RUN_LINE).expect("frame warp line");
        assert!(at < out.iter().position(|l| l.starts_with("$logs = Join-Path")).unwrap());
        assert!(out.iter().any(|l| l == FRAME_WARP_RUN_LINE));
        assert!(changed.iter().any(|l| l == FRAME_WARP_RUN_LINE));
        let df = diff(&d, &st);
        assert_eq!(df.len(), 1);
        assert_eq!(df[0].line, at + 1);
        assert_eq!(df[0].name, FRAME_WARP_SWITCH);
        st.prune(&d);
        assert!(st.overrides.contains_key(FRAME_WARP_SWITCH));
        set(&mut st, &d, FRAME_WARP_SWITCH, false, None);
        assert!(st.overrides.is_empty());
        assert!(rewrite(&d, &st).0.iter().all(|l| !l.contains("LARP_FRAME_WARP")));
    }

    #[test]
    fn custom_scripts_get_only_supported_controls_and_only_choices_enter_the_run_copy() {
        let daily = Daily::parse("$env:LARP_ALPHA = \"1\"\r\n$logs = Join-Path $here 'logs'\r\n");
        let mut st = State::default();
        for name in [NGX_PACING, FG_REPORT, FPS_MONITOR, WARM_PROFILES, RETIRE_GROUPS, XMA_BLOCK_COPY, BT_HAPTICS, MIXER_GUARD] {
            let row = optional_info(name).unwrap();
            assert!(!row.visible(45, false));
            assert!(row.visible(46, false));
            assert!(row.visible(44, true));
            assert_eq!(optional_default(name), Some(Value { on: false, val: "\"0\"".into() }));
            assert!(!st.set(&daily, name, true, Some("\"2\"".into())));
            assert!(st.set(&daily, name, true, Some("\"0\"".into())));
        }
        let view = optional_info(PERF_OVERLAY).unwrap();
        assert!(!view.visible(45, false));
        assert!(view.visible(46, false));
        assert!(!st.set(&daily, PERF_OVERLAY, true, Some("\"unknown\"".into())));
        for choice in ["0", "mini", "medium", "monitor"] {
            assert!(st.set(&daily, PERF_OVERLAY, true, Some(format!("\"{choice}\""))));
        }
        let threads = optional_info(PIPELINE_WORKERS).unwrap();
        assert!(!threads.visible(0, false));
        assert!(threads.visible(44, false));
        for bad in ["\"0\"", "\"-1\"", "\"25\"", "\"1.5\"", "\"auto\"", "\"2\"; x"] {
            assert!(!st.set(&daily, PIPELINE_WORKERS, true, Some(bad.into())));
        }
        for n in [1, 3, 24] {
            assert!(st.set(&daily, PIPELINE_WORKERS, true, Some(format!("\"{n}\""))));
        }
        let (out, changed) = rewrite(&daily, &st);
        let controls = [NGX_PACING, FG_REPORT, FPS_MONITOR, PERF_OVERLAY, WARM_PROFILES, RETIRE_GROUPS, XMA_BLOCK_COPY, BT_HAPTICS, MIXER_GUARD, PIPELINE_WORKERS];
        assert_eq!(changed.len(), controls.len());
        assert_eq!(out[1..=controls.len()], changed);
        assert!(out[1 + controls.len()].starts_with("$logs"));
        assert!(out.contains(&optional_run_line(BT_HAPTICS, "\"0\"")));
        assert!(out.contains(&optional_run_line(MIXER_GUARD, "\"0\"")));
        assert!(out.contains(&optional_run_line(PERF_OVERLAY, "\"monitor\"")));
        assert!(out.contains(&optional_run_line(PIPELINE_WORKERS, "\"24\"")));
        assert!(out.iter().all(|l| !l.contains("Frame Warp")));
        st.prune(&daily);
        assert_eq!(diff(&daily, &st).len(), controls.len());
        for name in controls {
            assert!(st.set(&daily, name, false, None));
        }
        assert_eq!(rewrite(&daily, &st).0, daily.lines);
        assert!(st.overrides.is_empty());
    }

    #[test]
    fn optional_frame_warp_switches_opt_in_without_a_daily_line() {
        let d = Daily::parse("$env:LARP_ALPHA = \"1\"\r\n$logs = Join-Path $here 'logs'\r\n$p = Start-Process -FilePath x\r\n");
        // Absent defaults read like the commented daily lines would: WithFg/Field/Orbit/Pitch/EdgePad.
        assert_eq!(optional_default(FRAME_WARP_WITH_FG_SWITCH), Some(Value { on: false, val: "\"0\"".into() }));
        assert_eq!(optional_default(FRAME_WARP_FG_FIELD_SWITCH), Some(Value { on: false, val: "\"0\"".into() }));
        assert_eq!(optional_default(FRAME_WARP_ORBIT_SWITCH), Some(Value { on: false, val: "\"1\"".into() }));
        assert_eq!(optional_default(FRAME_WARP_PITCH_SWITCH), Some(Value { on: false, val: "\"1\"".into() }));
        assert_eq!(optional_default(FRAME_WARP_EDGE_PAD_SWITCH), Some(Value { on: false, val: "\"0\"".into() }));
        assert_eq!(optional_default(FRAME_WARP_PREDICTOR_SWITCH), Some(Value { on: false, val: "\"legacy\"".into() }));
        let mut st = State::default();
        assert!(st.set(&d, FRAME_WARP_WITH_FG_SWITCH, true, Some("\"0\"".into())));
        assert!(st.set(&d, FRAME_WARP_FG_FIELD_SWITCH, true, Some("\"1\"".into())));
        assert!(st.set(&d, FRAME_WARP_ORBIT_SWITCH, true, Some("\"0.5\"".into())));
        assert!(st.set(&d, FRAME_WARP_PITCH_SWITCH, true, Some("\"1\"".into())));
        assert!(st.set(&d, FRAME_WARP_EDGE_PAD_SWITCH, true, Some("\"0\"".into())));
        assert!(st.set(&d, FRAME_WARP_PREDICTOR_SWITCH, true, Some("\"legacy\"".into())));
        let (out, changed) = rewrite(&d, &st);
        let logs_at = out.iter().position(|l| l.starts_with("$logs = Join-Path")).unwrap();
        for (name, val) in [(FRAME_WARP_WITH_FG_SWITCH, "\"0\""), (FRAME_WARP_FG_FIELD_SWITCH, "\"1\""), (FRAME_WARP_ORBIT_SWITCH, "\"0.5\""), (FRAME_WARP_PITCH_SWITCH, "\"1\""), (FRAME_WARP_EDGE_PAD_SWITCH, "\"0\""), (FRAME_WARP_PREDICTOR_SWITCH, "\"legacy\"")] {
            let line = optional_run_line(name, val);
            let at = out.iter().position(|l| l == &line).unwrap_or_else(|| panic!("missing {line}"));
            assert!(at < logs_at, "{line} before the launch section");
            assert!(changed.contains(&line), "{line} in the changed list");
        }
        // The daily lines themselves are untouched: injections sit between them.
        assert_eq!(out[0], "$env:LARP_ALPHA = \"1\"");
        assert_eq!(out[logs_at], "$logs = Join-Path $here 'logs'");
        let df = diff(&d, &st);
        assert_eq!(df.len(), 6);
        for (name, val) in [(FRAME_WARP_WITH_FG_SWITCH, "\"0\""), (FRAME_WARP_FG_FIELD_SWITCH, "\"1\""), (FRAME_WARP_ORBIT_SWITCH, "\"0.5\""), (FRAME_WARP_PITCH_SWITCH, "\"1\""), (FRAME_WARP_EDGE_PAD_SWITCH, "\"0\""), (FRAME_WARP_PREDICTOR_SWITCH, "\"legacy\"")] {
            let line = optional_run_line(name, val);
            let row = df.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("diff for {name}"));
            assert_eq!(row.after, line);
            assert_eq!(row.before, "");
            assert_eq!(out[row.line - 1], line, "diff line number for {name}");
        }
        // Prune keeps optional overrides; a profile carries them too.
        st.prune(&d);
        assert_eq!(st.overrides.len(), 6);
        assert_eq!(st.save_profile("combo"), Some("combo".to_owned()));
        st.back_to_daily();
        assert!(st.overrides.is_empty());
        assert_eq!(st.apply_profile(&d, "combo"), Some(0));
        assert_eq!(st.overrides.len(), 6);
        assert!(st.profile_active(&d, "combo"));
        st.back_to_daily();
        assert!(st.overrides.is_empty());
        assert!(rewrite(&d, &st).0.iter().all(|l| !l.contains("LARP_FRAME_WARP")));
        // Out-of-range and unsafe values are refused and store nothing.
        for (name, bad) in [(FRAME_WARP_ORBIT_SWITCH, "\"2\""), (FRAME_WARP_ORBIT_SWITCH, "\"$(calc)\""), (FRAME_WARP_PITCH_SWITCH, "\"-1\""), (FRAME_WARP_EDGE_PAD_SWITCH, "\"999\""), (FRAME_WARP_EDGE_PAD_SWITCH, "\"1.5\""), (FRAME_WARP_FG_FIELD_SWITCH, "\"maybe\""), (FRAME_WARP_WITH_FG_SWITCH, "\"maybe\""), (FRAME_WARP_WITH_FG_SWITCH, "\"0\"; calc"), (FRAME_WARP_PREDICTOR_SWITCH, "\"maybe\""), (FRAME_WARP_PREDICTOR_SWITCH, "\"legacy\"; calc")] {
            let mut fresh = State::default();
            assert!(!fresh.set(&d, name, true, Some(bad.to_owned())), "{name} {bad}");
            assert!(fresh.overrides.is_empty(), "{name} {bad}");
        }
        // The layer's own predictor words are accepted (case-insensitively):
        // legacy words roll back, v2 words name the adaptive predictor.
        for val in ["\"legacy\"", "\"V1\"", "\"0\"", "\"v2\"", "\"2\"", "\"on\""] {
            let mut fresh = State::default();
            assert!(fresh.set(&d, FRAME_WARP_PREDICTOR_SWITCH, true, Some(val.to_owned())), "{val}");
        }
        // A hand-edited launcher.json with a refused value injects nothing.
        let mut dirty = State::default();
        dirty.overrides.insert(FRAME_WARP_EDGE_PAD_SWITCH.into(), Value { on: true, val: "\"999\"".into() });
        assert!(rewrite(&d, &dirty).0.iter().all(|l| !l.contains("LARP_FRAME_WARP")));
        // Frame Warp itself still maps its run line exactly.
        assert_eq!(optional_run_line(FRAME_WARP_SWITCH, "\"on\""), FRAME_WARP_RUN_LINE);
    }

    #[test]
    fn optional_frame_warp_switches_use_the_daily_line_when_it_has_one() {
        let d = Daily::parse("# $env:LARP_FRAME_WARP_WITH_FG = \"0\"  # roll back\r\n# $env:LARP_FRAME_WARP_EDGE_PAD = \"0\"  # margin\r\n$logs = Join-Path $here 'logs'\r\n");
        let mut st = State::default();
        assert!(st.set(&d, FRAME_WARP_WITH_FG_SWITCH, true, Some("\"0\"".into())));
        assert!(st.set(&d, FRAME_WARP_EDGE_PAD_SWITCH, true, Some("\"96\"".into())));
        let (out, _) = rewrite(&d, &st);
        // Activated in place: exactly one line each, no injected duplicates.
        assert_eq!(out.iter().filter(|l| l.contains("LARP_FRAME_WARP_WITH_FG")).count(), 1);
        assert_eq!(out.iter().filter(|l| l.contains("LARP_FRAME_WARP_EDGE_PAD")).count(), 1);
        assert!(out[0].starts_with("$env:LARP_FRAME_WARP_WITH_FG = \"0\""), "{}", out[0]);
        assert!(out[1].starts_with("$env:LARP_FRAME_WARP_EDGE_PAD = \"96\""), "{}", out[1]);
        assert!(diff(&d, &st).iter().all(|r| !r.before.is_empty()));
    }

    #[test]
    fn optional_whitelist_applies_when_the_daily_line_exists() {
        let d = Daily::parse(concat!(
            "# $env:LARP_FRAME_WARP_WITH_FG = \"0\"  # roll back\r\n",
            "# $env:LARP_FRAME_WARP_FG_FIELD = \"0\"  # field\r\n",
            "# $env:LARP_FRAME_WARP_ORBIT = \"1\"  # orbit\r\n",
            "# $env:LARP_FRAME_WARP_EDGE_PAD = \"0\"  # margin\r\n",
            "# $env:LARP_FRAME_WARP_PREDICTOR = \"legacy\"  # predictor\r\n",
            "$logs = Join-Path $here 'logs'\r\n",
        ));
        // Out-of-range or off-whitelist values are refused on the daily-line
        // path too, and store nothing (as on the absent-line path).
        for (name, bad) in [(FRAME_WARP_EDGE_PAD_SWITCH, "\"999\""), (FRAME_WARP_ORBIT_SWITCH, "\"2\""), (FRAME_WARP_FG_FIELD_SWITCH, "\"maybe\""), (FRAME_WARP_WITH_FG_SWITCH, "\"maybe\""), (FRAME_WARP_PREDICTOR_SWITCH, "\"maybe\""), (FRAME_WARP_EDGE_PAD_SWITCH, "\"0\"; calc")] {
            let mut fresh = State::default();
            assert!(!fresh.set(&d, name, true, Some(bad.to_owned())), "{name} {bad}");
            assert!(fresh.overrides.is_empty(), "{name} {bad}");
        }
        // In-range values still apply on the daily line, in place.
        let mut st = State::default();
        assert!(st.set(&d, FRAME_WARP_EDGE_PAD_SWITCH, true, Some("\"128\"".into())));
        assert!(st.set(&d, FRAME_WARP_ORBIT_SWITCH, true, Some("\"0.5\"".into())));
        assert!(st.set(&d, FRAME_WARP_PREDICTOR_SWITCH, true, Some("\"legacy\"".into())));
        let (out, _) = rewrite(&d, &st);
        assert!(out[2].starts_with("$env:LARP_FRAME_WARP_ORBIT = \"0.5\""), "{}", out[2]);
        assert!(out[3].starts_with("$env:LARP_FRAME_WARP_EDGE_PAD = \"128\""), "{}", out[3]);
        assert!(out[4].starts_with("$env:LARP_FRAME_WARP_PREDICTOR = \"legacy\""), "{}", out[4]);
        assert_eq!(out.iter().filter(|l| l.contains("LARP_FRAME_WARP_PREDICTOR")).count(), 1);
        // A hand-edited launcher.json with a refused value: rewrite keeps the
        // daily line exactly as written (still commented, no 999 anywhere).
        let mut dirty = State::default();
        dirty.overrides.insert(FRAME_WARP_EDGE_PAD_SWITCH.into(), Value { on: true, val: "\"999\"".into() });
        let (out, _) = rewrite(&d, &dirty);
        assert!(out.iter().all(|l| !l.contains("999")), "{out:?}");
        assert!(out[3].starts_with("# $env:LARP_FRAME_WARP_EDGE_PAD"), "{}", out[3]);
    }

    #[test]
    fn diff_numbers_every_row_in_the_run_copy() {
        // A changed daily line below the injection point plus injected lines:
        // every row's number is its position in the run copy.
        let d = Daily::parse(concat!(
            "$env:LARP_ALPHA = \"1\"  # alpha\r\n",
            "$logs = Join-Path $here 'logs'\r\n",
            "$env:LARP_BETA = \"full\"  # beta\r\n",
            "$p = Start-Process -FilePath x\r\n",
        ));
        let mut st = State::default();
        set(&mut st, &d, "LARP_ALPHA", false, None);
        set(&mut st, &d, "LARP_BETA", true, Some("\"lite\""));
        assert!(st.set(&d, FRAME_WARP_EDGE_PAD_SWITCH, true, Some("\"96\"".into())));
        let (out, _) = rewrite(&d, &st);
        let got = diff(&d, &st);
        // Run copy: ALPHA(1), injected EDGE_PAD(2), $logs(3), BETA(4), $p(5).
        // BETA is daily line 3 but run-copy line 4; the old mixed numbering
        // said 3 for it and 2 for the injected row, unsortable together.
        assert_eq!(got.iter().map(|l| l.line).collect::<Vec<_>>(), [1, 2, 4]);
        assert_eq!(got.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["LARP_ALPHA", "LARP_FRAME_WARP_EDGE_PAD", "LARP_BETA"]);
        for row in &got {
            assert_eq!(out[row.line - 1], row.after, "row {} ({})", row.line, row.name);
        }
        let beta = got.iter().find(|r| r.name == "LARP_BETA").unwrap();
        assert_eq!(beta.before, "$env:LARP_BETA = \"full\"  # beta");
    }
    #[test]
    fn bundled_shaders_default_to_the_guarded_folder_and_keep_the_fallback() {
        let name = "LARP_SHADER_REPLACE";
        let daily = Daily::parse(include_str!("../../../package/play/bin/launch.ps1"));
        let switch = daily.get(name).unwrap();
        assert!(daily.automatic_shaders(switch));
        let first = "Join-Path $bin 'shader-replace-200'";
        assert_eq!(daily.default_of(name).unwrap(), Value { on: true, val: first.into() });
        let mut state = State::default();
        assert_eq!(rewrite(&daily, &state).0, daily.lines);

        // An explicit opt-out must remain distinct across a profile round trip.
        assert!(state.set(&daily, name, true, Some("\"0\"".into())));
        let (translated, _) = rewrite(&daily, &state);
        let lines = &switch.lines;
        assert!(translated[lines[0].index].starts_with("# if "));
        assert_eq!(translated[lines[1].index], daily.lines[lines[1].index]);
        let saved = state.overrides.clone();
        let mut restored = State::default();
        assert_eq!(restored.apply_code(&daily, &saved, None, None).unwrap(), 0);
        assert_eq!(rewrite(&daily, &restored).0, translated);
        restored.overrides.remove(name);
        assert_eq!(rewrite(&daily, &restored).0, daily.lines);

        // No broad exception to last-active-line semantics for custom scripts.
        let primary = &daily.lines[lines[0].index];
        let fallback = &daily.lines[lines[1].index];
        for script in [
            format!("{primary}\n$env:{name} = \"0\""),
            format!("{primary}\n{}", fallback.replace("-not", "-not $other -and")),
            format!("$env:{name} = {first}\n{fallback}"),
            format!("{primary}\n{fallback}\n$env:{name} = \"0\""),
        ] {
            let other = Daily::parse(&script);
            assert!(!other.automatic_shaders(other.get(name).unwrap()));
            assert_eq!(other.default_of(name).unwrap().val, "\"0\"");
        }
    }

    #[test]
    fn texture_filtering_on_a_custom_script_is_opt_in_and_only_changes_the_run_copy() {
        let d = daily();
        let mut state = State::default();
        let initial = rewrite(&d, &state);
        for bad in ["\"17\"", "\"8xX\"", "\"1\"", "\"-1\"", "16"] {
            assert!(!state.set(&d, ANISOTROPY_SWITCH, true, Some(bad.to_owned())));
        }
        assert_eq!(initial, rewrite(&d, &state));
        assert!(state.set(&d, ANISOTROPY_SWITCH, true, Some("\"8\"".into())));
        let (out, _) = rewrite(&d, &state);
        assert!(out.contains(&optional_run_line(ANISOTROPY_SWITCH, "\"8\"")));
        assert!(!d.contains(ANISOTROPY_SWITCH));
        assert!(state.set(&d, ANISOTROPY_SWITCH, false, None));
        assert_eq!(initial, rewrite(&d, &state));
    }

    #[test]
    fn stale_reviews_cannot_replace_newer_settings_or_use_different_defaults() {
        let mut d = daily();
        let mut s = State::default();
        let key = s.review_key(&d);
        s.backup_keep = Some(5);
        assert!(s.check_review(&d, &key).is_ok());
        s.intro = true;
        assert!(s.check_review(&d, &key).is_err());
        s.intro = false;
        s.overrides.insert("LARP_TEST".into(), Value { on: true, val: "1".into() });
        assert!(s.check_review(&d, &key).is_err());
        s.overrides.clear();
        d.lines.push("# newer daily".into());
        assert!(s.check_review(&d, &key).is_err());
    }

    #[test]
    fn settings_code_replaces_overrides_skips_unknown_and_is_atomic() {
        let d = daily();
        let mut st = State::default();
        set(&mut st, &d, "LARP_ALPHA", false, None);
        st.series_s = true;
        let mut sw = BTreeMap::new();
        sw.insert("LARP_BETA".to_owned(), Value { on: true, val: "\"lite\"".to_owned() });
        sw.insert("LARP_MISSING".to_owned(), Value { on: true, val: "\"1\"".to_owned() });
        assert_eq!(st.apply_code(&d, &sw, Some(false), Some(true)), Ok(1));
        assert!(!st.overrides.contains_key("LARP_ALPHA"), "old overrides are replaced");
        assert_eq!(st.overrides.get("LARP_BETA").map(|v| (v.on, v.val.as_str())), Some((true, "\"lite\"")));
        assert!(!st.series_s && st.intro);
        let before = st.clone();
        let mut unknown = sw.clone();
        unknown.remove("LARP_BETA");
        assert!(st.apply_code(&d, &unknown, Some(true), Some(false)).is_err());
        assert_eq!(st.overrides, before.overrides);
        assert_eq!((st.series_s, st.intro), (before.series_s, before.intro));
        let mut bad = BTreeMap::new();
        bad.insert("LARP_BETA".to_owned(), Value { on: true, val: "\"$(calc)\"".to_owned() });
        assert!(st.apply_code(&d, &bad, Some(true), None).is_err());
        assert_eq!(st.overrides, before.overrides);
        assert_eq!(st.series_s, before.series_s);
        assert_eq!(st.intro, before.intro);
        let mut bad_opt = BTreeMap::new();
        bad_opt.insert(FRAME_WARP_EDGE_PAD_SWITCH.to_owned(), Value { on: true, val: "\"999\"".to_owned() });
        assert!(st.apply_code(&d, &bad_opt, None, None).is_err());
        assert_eq!(st.overrides, before.overrides);
    }

}
