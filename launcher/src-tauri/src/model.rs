//! The data model of the daily launcher script (play\bin\launch-200-fix.ps1) and of the run copy
//! causeway writes from it. Ported from an earlier PowerShell prototype: same regex, same
//! defaults, same override rules, same run-copy rewrite.
//!
//! The daily script is never written. A switch is every `$env:LARP_X = "..."` or
//! `$env:LARP_X = Join-Path $var '...'` line, active or commented out (`# $env:LARP_X = ...`).
//! A name can have several lines (variants).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

pub static LINE_RX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^(\s*)(#\s*)?\$env:(LARP_[A-Z0-9_]+)\s*=\s*("[^"]*"|Join-Path\s+\$\w+\s+'[^']*')(.*)$"#,
    )
    .expect("switch regex")
});

static NOTE_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*#\s*").expect("note regex"));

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
            let Some(m) = LINE_RX.captures(line) else {
                if let Some(h) = HEADER_RX.captures(line) {
                    section = h[1].to_owned();
                }
                continue;
            };
            let name = m[3].to_owned();
            let note = NOTE_RX.replace(&m[5], "").trim().to_owned();
            let entry = Line { index: i, off: m.get(2).is_some(), val: m[4].to_owned(), note: note.clone() };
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
        Daily { lines, switches }
    }

    pub fn get(&self, name: &str) -> Option<&Switch> {
        self.switches.iter().find(|s| s.name == name)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// What the daily script does for a switch: on with the value of its last active line,
    /// else off with the value of its first line.
    pub fn default_of(&self, name: &str) -> Option<Value> {
        let s = self.get(name)?;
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
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub overrides: BTreeMap<String, Value>,
    pub series_s: bool,
    pub intro: bool,
    /// optional: a launcher.json without the key (the prototype's format) has none
    pub profiles: BTreeMap<String, Profile>,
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
    pub fn from_json(text: &str) -> State {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut s = State::default();
        let Ok(serde_json::Value::Object(j)) = serde_json::from_str::<serde_json::Value>(text) else { return s };
        s.overrides = read_overrides(j.get("overrides"));
        s.series_s = j.get("seriesS").map(truthy).unwrap_or(false);
        s.intro = j.get("intro").map(truthy).unwrap_or(false);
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
                    },
                );
            }
        }
        for (k, v) in j {
            if !matches!(k.as_str(), "overrides" | "seriesS" | "intro" | "profiles") {
                s.extra.insert(k, v);
            }
        }
        s
    }

    /// The `profiles` key is written only when there is a profile: without one the file is the
    /// prototype's format exactly.
    pub fn to_json(&self) -> String {
        let mut j = self.extra.clone();
        j.insert("overrides".into(), write_overrides(&self.overrides));
        j.insert("seriesS".into(), self.series_s.into());
        j.insert("intro".into(), self.intro.into());
        if !self.profiles.is_empty() {
            let mut ps = serde_json::Map::new();
            for (name, p) in &self.profiles {
                ps.insert(
                    name.clone(),
                    serde_json::json!({ "overrides": write_overrides(&p.overrides), "seriesS": p.series_s, "intro": p.intro }),
                );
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
            Profile { overrides: self.overrides.clone(), series_s: self.series_s, intro: self.intro },
        );
        Some(name)
    }

    /// Makes a profile the choices. A switch the daily script does not have (any more) is left
    /// out; the rest of the profile still applies. Returns how many were left out, or None when
    /// there is no such profile. The stored profile is not changed.
    pub fn apply_profile(&mut self, daily: &Daily, name: &str) -> Option<usize> {
        let p = self.profiles.get(name)?.clone();
        self.overrides.clear();
        let mut skipped = 0;
        for (k, v) in &p.overrides {
            if daily.contains(k) {
                self.set(daily, k, v.on, Some(v.val.clone()));
            } else {
                skipped += 1;
            }
        }
        self.series_s = p.series_s;
        self.intro = p.intro;
        Some(skipped)
    }

    /// The choices are what applying this profile gives.
    pub fn profile_active(&self, daily: &Daily, name: &str) -> bool {
        let mut probe = self.clone();
        probe.apply_profile(daily, name).is_some()
            && probe.overrides == self.overrides
            && probe.series_s == self.series_s
            && probe.intro == self.intro
    }

    /// The daily launcher exactly: no choice, no series s, no intro. Profiles stay.
    pub fn back_to_daily(&mut self) {
        self.overrides.clear();
        self.series_s = false;
        self.intro = false;
    }

    /// A switch the daily script no longer has is dropped.
    pub fn prune(&mut self, daily: &Daily) {
        self.overrides.retain(|k, _| daily.contains(k));
    }

    pub fn effective(&self, daily: &Daily, name: &str) -> Option<Value> {
        self.overrides.get(name).cloned().or_else(|| daily.default_of(name))
    }

    /// Set-Sw of the prototype. `val` None keeps the current value; off forgets the value (it is
    /// the daily one when turned on again); a choice equal to the daily one is no override.
    pub fn set(&mut self, daily: &Daily, name: &str, on: bool, val: Option<String>) {
        let Some(d) = daily.default_of(name) else { return };
        let mut val = match val {
            Some(v) => v,
            None => self.effective(daily, name).map(|e| e.val).unwrap_or_default(),
        };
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
    }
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
            let Some(m) = LINE_RX.captures(orig) else { continue };
            let ind = &m[1];
            let rest = &m[5];
            let new = if pick.is_some_and(|p| p.index == l.index) {
                format!("{ind}$env:{} = {}{rest}", s.name, o.val)
            } else if l.off {
                continue;
            } else {
                format!("{ind}# $env:{} = {}{rest}", s.name, l.val)
            };
            if &new != orig {
                out[l.index] = new.clone();
                changed.push((l.index, new));
            }
        }
    }
    changed.sort_by_key(|(i, _)| *i);
    (out, changed.into_iter().map(|(_, l)| l).collect())
}

/// One line the run copy has differently from the daily script (1-based line number).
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
    out.iter()
        .zip(&daily.lines)
        .enumerate()
        .filter(|(_, (new, old))| new != old)
        .map(|(i, (new, old))| DiffLine {
            line: i + 1,
            name: LINE_RX.captures(old).map(|m| m[3].to_owned()).unwrap_or_default(),
            before: old.clone(),
            after: new.clone(),
        })
        .collect()
}

static ANSI_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").unwrap());

pub fn strip_ansi(line: &str) -> std::borrow::Cow<'_, str> {
    ANSI_RX.replace_all(line, "")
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
    /// the graphics card as the layer's start banner names it: "name · driver N · N gb"
    pub gpu: String,
    /// a plain-word guess at what ended the run, from the first known crash sign in the log; "" when none
    pub cause: String,
}

/// Known crash signs, first match wins: (needles, lowercase; what it means).
const CAUSES: &[(&[&str], &str)] = &[
    (&["0x887a0005", "device_removed", "0x887a0006", "device_hung", "0x887a0007", "device_reset", "vk_error_device_lost"], "the graphics driver reset (a gpu crash)"),
    (&["out of memory", "out_of_device_memory", "out_of_host_memory", "e_outofmemory"], "it ran out of memory"),
    (&["panicked at"], "the game layer stopped on an internal error (a panic)"),
    (&["access violation", "access_violation", "0xc0000005"], "the game crashed (access violation)"),
];

fn cause_of(line: &str) -> Option<&'static str> {
    let low = line.to_ascii_lowercase();
    CAUSES.iter().find(|(needles, _)| needles.iter().any(|n| low.contains(n))).map(|(_, what)| *what)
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
        out.push_str(&format!(" · {:.0} gb", mib / 1024.0));
    }
    Some(out)
}

pub fn summarize_log(text: &str) -> RunSummary {
    static LINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(?:\.\d+)?Z?\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s+(?:(\S+?):\s)?(.*)$").unwrap()
    });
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
        if s.cause.is_empty() {
            if let Some(what) = cause_of(&line) {
                s.cause = what.to_owned();
            }
        }
        let Some(m) = LINE.captures(&line) else {
            if s.gpu.is_empty() && line.starts_with("gpu") {
                s.gpu = gpu_of(&line).unwrap_or_default();
            }
            continue;
        };
        if s.started.is_empty() {
            s.started = m[1].to_owned();
        }
        s.ended = m[1].to_owned();
        let target = m.get(3).map(|t| t.as_str()).unwrap_or("");
        let msg = &m[4];
        match &m[2] {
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

/// options.ini with its frame_rate line set (added when absent); other lines kept.
pub fn with_frame_rate(ini: &str, fps: u32) -> String {
    static RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*frame_rate\s*=").unwrap());
    let mut done = false;
    let mut lines: Vec<String> = split_lines(ini)
        .into_iter()
        .map(|l| {
            if RX.is_match(&l) {
                done = true;
                format!("frame_rate = {fps}")
            } else {
                l
            }
        })
        .collect();
    if !done {
        lines.push(format!("frame_rate = {fps}"));
    }
    let mut s = lines.join("\r\n");
    s.push_str("\r\n");
    s
}

/// A shader pack folder the picker may offer without a line of its own in the daily script:
/// any folder (a pack added later, e.g. narrow-try), except `*-src` source folders, made of characters that are safe inside the script's quotes.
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

/// The build named in `<exe stem>.build` next to the exe: one line, `<name> <hash>`, where the
/// hash is the start of the exe's SHA-256 in hex (at least 8 digits). `None` when the line has
/// no hash or the hash is not this exe's, so a file left over from an older install is ignored.
pub fn build_file_name(text: &str, exe_sha256_hex: &str) -> Option<String> {
    let mut words = text.lines().map(str::trim).find(|l| !l.is_empty())?.split_whitespace();
    let (name, hash) = (words.next()?, words.next()?.to_ascii_lowercase());
    let ours = exe_sha256_hex.to_ascii_lowercase();
    (hash.len() >= 8 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && ours.starts_with(&hash))
        .then(|| build_label(name, ""))
}

/* ---- where the play folder is, and what its files are called ---- */

/// The daily script's name: the long name wins over the public one.
const SCRIPT_NAMES: [&str; 2] = ["launch-200-fix.ps1", "launch.ps1"];

/// The first of the known script names that `has` accepts.
pub fn pick_script_name(has: impl Fn(&str) -> bool) -> Option<&'static str> {
    SCRIPT_NAMES.into_iter().find(|n| has(n))
}

/// `<bin>\launch-200-fix.ps1` if there, else `<bin>\launch.ps1`.
pub fn find_script(bin: &std::path::Path) -> Option<std::path::PathBuf> {
    pick_script_name(|n| bin.join(n).is_file()).map(|n| bin.join(n))
}

/// A play folder root holds `play\bin\<daily script>`.
pub fn is_play_root(root: &std::path::Path) -> bool {
    !root.as_os_str().is_empty() && find_script(&root.join("play").join("bin")).is_some()
}

/// The first candidate (in the order given) that is a play folder root.
pub fn choose_root(candidates: impl IntoIterator<Item = std::path::PathBuf>) -> Option<std::path::PathBuf> {
    candidates.into_iter().find(|r| is_play_root(r))
}

/// Names of programs the script starts: `.exe` words on lines that are not comments.
pub fn exe_names_in_script(text: &str) -> Vec<String> {
    static RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)([A-Za-z0-9][A-Za-z0-9._-]*\.exe)\b").unwrap());
    let mut out: Vec<String> = Vec::new();
    for line in text.lines().filter(|l| !l.trim_start().starts_with('#')) {
        for c in RX.captures_iter(line) {
            let name = c[1].to_owned();
            let l = name.to_lowercase();
            if ["powershell.exe", "pwsh.exe", "cmd.exe"].contains(&l.as_str()) || out.iter().any(|o| o.to_lowercase() == l) {
                continue;
            }
            out.push(name);
        }
    }
    out
}

/// The layer exe: what the script starts (if it is in `bin`), else `larp-200-fix.exe`, else
/// `larp.exe`; when none is there, the name that goes with the script's name.
pub fn pick_exe(bin: &std::path::Path, script_text: &str, script: &std::path::Path) -> std::path::PathBuf {
    let from_script = exe_names_in_script(script_text).into_iter().find(|n| bin.join(n).is_file());
    let name = from_script.or_else(|| ["larp-200-fix.exe", "larp.exe"].into_iter().find(|n| bin.join(n).is_file()).map(str::to_owned));
    bin.join(name.unwrap_or_else(|| {
        let long_name = script.file_name().is_some_and(|f| f.eq_ignore_ascii_case("launch-200-fix.ps1"));
        (if long_name { "larp-200-fix.exe" } else { "larp.exe" }).to_owned()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("causeway-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn build_file_names_the_exe_only_when_the_hash_matches() {
        let sha = "79b6adff4ee527c3aa00000000000000000000000000000000000000000000ff";
        assert_eq!(build_file_name("ab-1226 79b6adff4ee527c3\r\n", sha).as_deref(), Some("ab-1226"));
        assert_eq!(build_file_name("\n  ab1226 79B6ADFF\n", sha).as_deref(), Some("ab-1226"));
        assert_eq!(build_file_name("ab-1225 0123456789abcdef", sha), None);
        assert_eq!(build_file_name("ab-1226", sha), None);
        assert_eq!(build_file_name("ab-1226 79b6", sha), None);
        assert_eq!(build_file_name("", sha), None);
    }

    #[test]
    fn script_name_prefers_the_long_name() {
        assert_eq!(pick_script_name(|_| true), Some("launch-200-fix.ps1"));
        assert_eq!(pick_script_name(|n| n == "launch.ps1"), Some("launch.ps1"));
        assert_eq!(pick_script_name(|_| false), None);
    }

    #[test]
    fn roots_are_checked_for_the_script() {
        let a = scratch("root-a");
        let b = scratch("root-b");
        let bin = b.join("play").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        assert!(!is_play_root(&a) && !is_play_root(&b) && !is_play_root(std::path::Path::new("")));
        std::fs::write(bin.join("launch.ps1"), "x").unwrap();
        assert!(is_play_root(&b));
        assert_eq!(find_script(&bin), Some(bin.join("launch.ps1")));
        std::fs::write(bin.join("launch-200-fix.ps1"), "x").unwrap();
        assert_eq!(find_script(&bin), Some(bin.join("launch-200-fix.ps1")));
        assert_eq!(choose_root([a.clone(), b.clone()]), Some(b.clone()));
        assert_eq!(choose_root([a.clone()]), None);
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn the_exe_is_what_the_script_starts() {
        let text = "# & .\\old.exe\r\n& powershell.exe -x\r\n& \"$here\\bin\\layer.exe\" run\r\n";
        assert_eq!(exe_names_in_script(text), ["layer.exe"]);
        let bin = scratch("exe");
        let script = bin.join("launch.ps1");
        // nothing there: the public name
        assert_eq!(pick_exe(&bin, text, &script), bin.join("larp.exe"));
        std::fs::write(bin.join("larp.exe"), "x").unwrap();
        assert_eq!(pick_exe(&bin, "", &script), bin.join("larp.exe"));
        std::fs::write(bin.join("larp-200-fix.exe"), "x").unwrap();
        assert_eq!(pick_exe(&bin, "", &script), bin.join("larp-200-fix.exe"));
        std::fs::write(bin.join("layer.exe"), "x").unwrap();
        assert_eq!(pick_exe(&bin, text, &script), bin.join("layer.exe"));
        let _ = std::fs::remove_dir_all(&bin);
    }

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
            std::path::PathBuf::from(r"C:\p\shader-packs\grp-mesh")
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
        assert_eq!(with_frame_rate("stream_budget = 2000\r\n", 30), "stream_budget = 2000\r\nframe_rate = 30\r\n");
        assert_eq!(with_frame_rate("a\nframe_rate=60\nb", 40), "a\r\nframe_rate = 40\r\nb\r\n");
    }

    #[test]
    fn folder_switch_values_resolve() {
        use std::path::{Path, PathBuf};
        let (here, bin) = (Path::new(r"C:\game\play"), Path::new(r"C:\game\play\bin"));
        assert_eq!(resolve_dir("Join-Path $here 'cache-1'", here, bin), Some(PathBuf::from(r"C:\game\play\cache-1")));
        assert_eq!(resolve_dir("Join-Path $bin 'dlss'", here, bin), Some(PathBuf::from(r"C:\game\play\bin\dlss")));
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

    #[test]
    fn log_summary_names_the_first_crash_sign() {
        let s = summarize_log("2026-12-10T08:00:00Z ERROR host::gpu: present failed: 0x887A0005\nthread 'x' panicked at src/a.rs\n");
        assert_eq!(s.cause, "the graphics driver reset (a gpu crash)");
        let s = summarize_log("thread 'main' panicked at src/a.rs:1:1\n");
        assert_eq!(s.cause, "the game layer stopped on an internal error (a panic)");
        assert_eq!(summarize_log("2026-12-10T08:00:00Z INFO host: fine\n").cause, "");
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
        assert_eq!(s.gpu, "ACME Pixel 9000 · driver 12.34 · 16 gb");
        assert_eq!(gpu_of("gpu  Card (vendor 0x1, device 0x2), driver 7; nothing else"), Some("Card · driver 7".into()));
        // a start that never reached the layer's own lines
        let s = summarize_log("build   x\r\nsettings   y\r\n");
        assert_eq!(s, RunSummary { lines: 2, ..RunSummary::default() });
        assert!(!summarize_log("2026-01-02T10:00:00.1Z  INFO larp: start\n").clean_end);
    }
}
