//! The last-session recap: one read-only pass over the newest play log, turned into the few
//! numbers the Play page card shows. The file is only ever opened for reading (shared), so a
//! running game is never blocked and nothing on disk changes.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::SystemTime;

use regex::Regex;
use serde::Serialize;

#[path = "memory_trail.rs"]
mod memory_trail;

use crate::model::{FREEZE_MS, log_line, strip_ansi};
use crate::rig::Paths;

/// What the newest session log says about that session. A field the log does not give stays
/// empty/null; exists is false when there is no readable log at all.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecap {
    /// Only present for sessions with valid foreground monitor samples under load.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub perf: Option<crate::session_perf::SessionPerf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) monitor_coverage: Option<crate::session_perf::Coverage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) memory_trail: Option<memory_trail::MemoryTrail>,
    /// The file exceeded the bounded history reader. Do not call it an interrupted run.
    pub partial: bool,
    /// file name only (never a path): play.log or a rotated play-*.log
    pub source_name: String,
    pub exists: bool,
    pub started: String,
    pub ended: String,
    pub seconds: u64,
    /// "clean" (the game closed itself), "error" (an ERROR line, no clean end),
    /// "interrupted" (just stops), "unknown" (no readable lines)
    pub outcome: String,
    pub clean_end: bool,
    /// Known crash/failure cause matched from the log; empty for normal Alt+F4 / killed runs.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cause: String,
    pub errors: u32,
    pub warns: u32,
    pub first_error: String,
    pub lines: u32,
    pub resolution: String,
    pub upscaler: String,
    pub upscaler_scale: String,
    /// Launch choice only. A later live edit cannot be inferred.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_cap: Option<u32>,
    pub hdr: String,
    pub ray_tracing: String,
    /// median and 10th percentile of the meter lines (title frames, before frame generation)
    pub fps_median: Option<f32>,
    pub fps_low: Option<f32>,
    pub fps_samples: usize,
    /// Mean values in chronological, equal-count buckets. These are samples, not seconds.
    pub fps_trace: Vec<f32>,
    pub longest_hitch_ms: Option<f32>,
    /// Count of reported frame intervals lasting at least a quarter second.
    pub severe_hitches: u32,
    pub fg_presented_each_last: Option<u32>,
    pub fg_presented_each_max: Option<u32>,
    /// Positive Streamline state readings in completed report windows.
    pub fg_samples: u64,
    pub fg_single: u64,
    /// Focus is sampled at report time only.
    pub fg_focus_reports: u32,
    pub fg_background_reports: u32,
    pub fg_result39_lines: u32,
    pub fg_result39_episodes: u32,
    /// No later report of two or more pictures since a refused switch-on.
    pub fg_result39_pending: bool,
    pub fg_paused_lines: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg_resume_resets: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg_gap_resets: Option<u32>,
    /// The provider confirmed activation during this session.
    pub frame_warp_enabled: bool,
    /// largest cumulative warped count from the frame warp telemetry lines
    pub frame_warp_warped: u32,
    pub warp_orbit: Option<f64>,
    pub warp_stick_pitch: Option<f64>,
    pub warp_edge_pad: Option<u32>,
    /// "unavailable" (a refusal/failure line), "mentioned", or "not_seen"
    pub distortion_field: String,
    pub distortion_lines: u32,
    pub rr_fallbacks: u32,
    pub hitches: u32,
}

/// Recent sessions for the history card: newest first, at most HISTORY_MAX_SESSIONS real
/// sessions. scanned/skipped count the files looked at and the ones left out (empty,
/// unreadable, or beyond the cap), so the UI can say "12 shown, 3 skipped" honestly.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionHistory {
    pub sessions: Vec<SessionRecap>,
    pub scanned: u32,
    pub skipped: u32,
}

/// bound the history pass: at most this many real sessions returned ...
pub const HISTORY_MAX_SESSIONS: usize = 12;
/// ... found by looking at at most this many newest candidate files (a folder full of empty
/// partial logs must not turn one Refresh into a full directory audit)
pub const HISTORY_MAX_CANDIDATES: usize = 40;

static SETTING_RX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(resolution|upscaler|upscaler_mode|ray_tracing|frame_rate)=([^\s,;()]+)")
        .unwrap()
});
static RES_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bresolution\s+(\d+x\d+)").unwrap());
static FPS_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+(?:\.\d+)?) fps\b").unwrap());
static HITCH_MS_RX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bdt_ms\s*=\s*(\d+(?:\.\d+)?)\b").unwrap());
static EACH_RX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bpresented_each\s*=\s*(\d+)").unwrap());
static FG_WINDOW_RX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\brecent_samples\s*=\s*(\d+)\s+recent_1x\s*=\s*(\d+)\b(?:\s+foreground_now\s*=\s*(true|false)\b)?").unwrap()
});
static FG_RESUME_RESETS_RX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bresume_resets\s*=\s*(\d+)\b").unwrap()
});
static FG_GAP_RESETS_RX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bgap_resets\s*=\s*(\d+)\b").unwrap()
});
static WARPED_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bwarped\s*=\s*(\d+)").unwrap());
static ORBIT_RX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\borbit\s*=\s*([0-9]*\.?[0-9]+)").unwrap());
static PITCH_RX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bstick_pitch\s*=\s*([0-9]*\.?[0-9]+)").unwrap());
static PAD_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bedge_pad\s*=\s*(\d+)").unwrap());
static RUN_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^play-\d{8}-\d{6}\.log$").unwrap());

/// Bound the work on a huge log: the numbers are counts and medians, not an exact audit.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Default)]
struct Acc {
    r: SessionRecap,
    fps: Vec<f32>,
    perf: crate::session_perf::PerfAccumulator,
}

impl Acc {
    fn ingest(&mut self, raw: &str) {
        let line = strip_ansi(raw.trim_end_matches(['\r', '\n']));
        if line.trim().is_empty() {
            return;
        }
        let r = &mut self.r;
        r.lines += 1;
        if matches!(r.cause.as_str(), "" | crate::model::MEMORY | crate::model::COMMIT | crate::model::VRAM) {
            if let Some(what) = crate::model::cause_of(&line) {
                if matches!(r.cause.as_str(), "" | crate::model::MEMORY)
                    || !matches!(what, crate::model::MEMORY | crate::model::COMMIT | crate::model::VRAM)
                {
                    r.cause = what.to_owned();
                }
            }
        }

        // the layer's start banner (no time stamp): the settings this run actually used
        if r.resolution.is_empty() || r.upscaler.is_empty() {
            if line.starts_with("settings") && line.contains('=') {
                for c in SETTING_RX.captures_iter(&line) {
                    let v = &c[2];
                    match &c[1] {
                        "frame_rate" if r.frame_cap.is_none() => {
                            r.frame_cap = v.parse().ok().filter(|n| matches!(n, 30 | 40 | 60));
                        }
                        "resolution" if r.resolution.is_empty() => r.resolution = v.to_owned(),
                        "upscaler" if r.upscaler.is_empty() => r.upscaler = v.to_owned(),
                        "upscaler_mode" if r.upscaler_scale.is_empty() => {
                            r.upscaler_scale = v.to_owned()
                        }
                        "ray_tracing" if r.ray_tracing.is_empty() => r.ray_tracing = v.to_owned(),
                        _ => {}
                    }
                }
            }
            if r.resolution.is_empty() {
                if let Some(v) = RES_RX
                    .captures(&line)
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str())
                {
                    r.resolution = v.to_owned();
                }
            }
        }
        if r.hdr.is_empty() && line.contains("HDR mode:") {
            r.hdr = if line.contains("HDR mode: enabled") {
                line.split("HDR mode: enabled")
                    .nth(1)
                    .map(str::trim)
                    .and_then(|s| s.trim_start_matches('(').split(')').next())
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| "on".to_owned())
            } else {
                "off".to_owned()
            };
        }

        let Some(m) = log_line(&line) else {
            return;
        };
        if r.started.is_empty() {
            r.started = m.stamp.to_owned();
        }
        r.ended.clear();
        r.ended.push_str(m.stamp);
        let target = m.target;
        let msg = m.message;
        match m.level {
            "WARN" => r.warns += 1,
            "ERROR" => {
                r.errors += 1;
                if r.first_error.is_empty() {
                    r.first_error = msg.chars().take(160).collect();
                }
            }
            _ => {}
        }
        if target == "larp_gpu::hostmem" && msg.starts_with("card memory account") {
            memory_trail::include(&mut r.memory_trail, msg);
            return;
        }
        if matches!(target, "larp_gpu::monitor" | "larp_gpu::pacing" | "larp_gpu::window") {
            // Keep sub-second precision for pairing adjacent samples.
            let stamp = line.split_ascii_whitespace().next().unwrap_or(m.stamp);
            if target == "larp_gpu::monitor" {
                self.perf.push(stamp, msg);
            } else if target == "larp_gpu::window" {
                self.perf.window_size(stamp, msg);
            } else {
                self.perf.submissions(stamp, msg);
            }
            return;
        }
        if target == "larp_gpu::reflex" && msg.starts_with("Reflex latency over ") {
            self.perf.reflex(m.stamp, msg);
            return;
        }
        if msg.starts_with("title: ending") {
            r.clean_end = true;
        }
        if target.ends_with("host::meter") {
            if let Some(f) = FPS_RX
                .captures(msg)
                .and_then(|c| c[1].parse::<f32>().ok())
                .filter(|f| f.is_finite())
            {
                self.fps.push(f);
            }
        }
        let mut refused = msg.starts_with("DLSS frame generation:")
            && msg.split_once("result 39").is_some_and(|(_, tail)| !tail.starts_with(|c: char| c.is_ascii_digit()));
        if msg.contains("presented_each") && let Some(n) = EACH_RX.captures(msg).and_then(|c| c[1].parse::<u32>().ok()) {
            // While a switch-on is refused, Streamline can have no valid
            // samples for the entire report window. Count the explicit
            // refusal once per line, never as an ordinary 1x observation.
            if n == 1 && msg.starts_with("DLSS frame generation: running")
                && msg.split_ascii_whitespace().any(|field| field == "set_result=39")
            {
                refused = true;
            }
            r.fg_presented_each_last = Some(n);
            r.fg_presented_each_max = Some(r.fg_presented_each_max.map_or(n, |old| old.max(n)));
            if msg.contains("DLSS frame generation: running")
                && let Some(counts) = FG_WINDOW_RX.captures(msg)
                && let (Ok(total), Ok(single)) = (counts[1].parse::<u32>(), counts[2].parse::<u32>())
                && total > 0 && single <= total
            {
                r.fg_samples += u64::from(total);
                r.fg_single += u64::from(single);
                if let Some(focus) = counts.get(3) {
                    r.fg_focus_reports += 1;
                    r.fg_background_reports += u32::from(focus.as_str() == "false");
                }
            }
            if msg.contains("DLSS frame generation: running") {
                if let Some(n) = FG_RESUME_RESETS_RX.captures(msg).and_then(|c| c[1].parse::<u32>().ok()) {
                    r.fg_resume_resets = Some(r.fg_resume_resets.map_or(n, |old| old.max(n)));
                }
                if let Some(n) = FG_GAP_RESETS_RX.captures(msg).and_then(|c| c[1].parse::<u32>().ok()) {
                    r.fg_gap_resets = Some(r.fg_gap_resets.map_or(n, |old| old.max(n)));
                }
            }
            if n >= 2 {
                // generating again: an earlier result-39 episode is over
                r.fg_result39_pending = false;
                refused = false;
            }
        }
        if refused {
            r.fg_result39_lines += 1;
            if !r.fg_result39_pending {
                r.fg_result39_episodes += 1;
                r.fg_result39_pending = true;
            }
        }
        if msg.contains("frame generation: paused") {
            r.fg_paused_lines += 1;
        }
        if msg.contains("Super Resolution in its place") {
            r.rr_fallbacks += 1;
        }
        if msg.contains("hitch: frame interval") {
            r.hitches += 1;
            if let Some(ms) = HITCH_MS_RX
                .captures(msg)
                .and_then(|c| c[1].parse::<f32>().ok())
                .filter(|n| n.is_finite())
            {
                r.longest_hitch_ms = Some(r.longest_hitch_ms.map_or(ms, |old| old.max(ms)));
                r.severe_hitches += u32::from(ms >= FREEZE_MS);
            }
        }
        if target.contains("framewarp") || msg.contains("frame warp") {
            if target.ends_with("::framewarp") && msg.starts_with("frame warp: NVIDIA Reflex 2 Frame Warp enabled") {
                r.frame_warp_enabled = true;
            }
            if let Some(n) = WARPED_RX
                .captures(msg)
                .and_then(|c| c[1].parse::<u32>().ok())
            {
                r.frame_warp_warped = r.frame_warp_warped.max(n);
            }
            if msg.contains("distortion field") {
                r.distortion_lines += 1;
                if msg.contains("refused")
                    || msg.contains("unavailable")
                    || msg.contains("could not create")
                {
                    r.distortion_field = "unavailable".to_owned();
                } else if r.distortion_field.is_empty() {
                    r.distortion_field = "mentioned".to_owned();
                }
            }
        }
        if msg.contains("frame warp: camera tuning") {
            r.warp_orbit = ORBIT_RX
                .captures(msg)
                .and_then(|c| c[1].parse::<f64>().ok());
            r.warp_stick_pitch = PITCH_RX
                .captures(msg)
                .and_then(|c| c[1].parse::<f64>().ok());
            r.warp_edge_pad = PAD_RX.captures(msg).and_then(|c| c[1].parse::<u32>().ok());
        }
    }

    fn finish(mut self, source_name: &str) -> SessionRecap {
        let r = &mut self.r;
        r.monitor_coverage = self.perf.incomplete();
        r.perf = self.perf.finish();
        r.source_name = source_name.to_owned();
        r.outcome = if r.clean_end {
            "clean"
        } else if r.errors > 0 {
            "error"
        } else if r.lines > 0 {
            "interrupted"
        } else {
            "unknown"
        }
        .to_owned();
        if r.distortion_field.is_empty() {
            r.distortion_field = "not_seen".to_owned();
        }
        let stamp = |t: &str| chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S").ok();
        if let (Some(a), Some(b)) = (stamp(&r.started), stamp(&r.ended)) {
            r.seconds = (b - a).num_seconds().max(0) as u64;
        }
        if !self.fps.is_empty() {
            r.fps_samples = self.fps.len();
            let buckets = r.fps_samples.min(90);
            r.fps_trace = (0..buckets)
                .map(|i| {
                    let samples = &self.fps[i * r.fps_samples / buckets..(i + 1) * r.fps_samples / buckets];
                    let sum: f64 = samples.iter().map(|&v| f64::from(v)).sum();
                    (sum / samples.len() as f64) as f32
                })
                .collect();
            self.fps.sort_by(|a, b| a.total_cmp(b));
            r.fps_median = Some(self.fps[self.fps.len() / 2]);
            r.fps_low = Some(self.fps[self.fps.len() / 10]);
        }
        self.r
    }
}

/// Parse one session log's text (what the file pass below feeds line by line).
#[cfg(test)]
pub fn parse_recap(text: &str, source_name: &str) -> SessionRecap {
    let mut acc = Acc::default();
    for line in text.lines() {
        acc.ingest(line);
    }
    let mut r = acc.finish(source_name);
    r.exists = r.lines > 0;
    r
}

/// The newest of (name, modified) candidates; a tie goes to the later candidate (play.log is
/// listed last by the caller, and it is the run the daily script is still writing).
pub fn pick_latest(candidates: &[(String, Option<SystemTime>)]) -> Option<String> {
    let mut best: Option<&(String, Option<SystemTime>)> = None;
    for c in candidates {
        let wins = match (best, c.1) {
            (None, _) => true,
            (Some((_, None)), Some(_)) => true,
            (Some((_, Some(bt))), Some(ct)) => ct >= *bt,
            _ => false,
        };
        if wins {
            best = Some(c);
        }
    }
    best.map(|(n, _)| n.clone())
}

/// A DirEntry whose own file type is a symlink. DirEntry::file_type does not follow
/// links, so a planted symlink in the logs folder is skipped instead of fed to the parser.
fn entry_is_symlink(e: &std::fs::DirEntry) -> bool {
    e.file_type().map(|t| t.is_symlink()).unwrap_or(false)
}

fn candidates(paths: &Paths) -> Vec<(String, Option<SystemTime>)> {
    let mut out: Vec<(String, Option<SystemTime>)> = std::fs::read_dir(&paths.logs)
        .map(|d| {
            d.flatten()
                .filter(|e| !entry_is_symlink(e))
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    RUN_RX
                        .is_match(&name)
                        .then(|| (name, e.metadata().and_then(|m| m.modified()).ok()))
                })
                .collect()
        })
        .unwrap_or_default();
    let log_is_symlink = std::fs::symlink_metadata(&paths.log)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    if paths.log.is_file() && !log_is_symlink {
        out.push((
            "play.log".to_owned(),
            std::fs::metadata(&paths.log)
                .and_then(|m| m.modified())
                .ok(),
        ));
    }
    out
}

fn path_for(paths: &Paths, name: &str) -> PathBuf {
    if name == "play.log" {
        paths.log.clone()
    } else {
        paths.logs.join(name)
    }
}

/// Per-line storage bound while streaming: a line longer than this keeps only its
/// first MAX_LINE_BYTES (the rest is read and discarded), so one huge newline-free
/// "log" never materializes in memory however large the file is.
const MAX_LINE_BYTES: usize = 64 * 1024;

/// Append to the current line buffer without growing it past MAX_LINE_BYTES.
fn append_capped(line: &mut Vec<u8>, bytes: &[u8]) {
    if line.len() >= MAX_LINE_BYTES {
        return;
    }
    let room = MAX_LINE_BYTES - line.len();
    line.extend_from_slice(&bytes[..bytes.len().min(room)]);
}

/// Stream bytes through the shared parser, enforcing max_bytes DURING the read: chunks
/// come from fill_buf, the running total is checked before any of a chunk is stored,
/// and each completed line is lossy-decoded on its own — one invalid UTF-8 byte becomes
/// a replacement character in that line instead of ending the parse (BufRead::lines
/// errors on the first bad segment). A line or file cut short by the cap ingests what
/// was stored; later bytes past the cap are never read into memory.
fn parse_log_reader<R: BufRead>(mut reader: R, source_name: &str, max_bytes: u64) -> SessionRecap {
    let mut acc = Acc::default();
    let mut seen: u64 = 0;
    let mut line: Vec<u8> = Vec::with_capacity(8192);
    loop {
        let consumed = {
            let buf = match reader.fill_buf() {
                Ok(b) => b,
                Err(_) => &[][..],
            };
            if buf.is_empty() {
                0
            } else {
                let remaining = max_bytes.saturating_sub(seen);
                if remaining == 0 {
                    0
                } else {
                    let take = buf.len().min(remaining as usize);
                    seen += take as u64;
                    let mut start = 0usize;
                    while let Some(rel) = buf[start..take].iter().position(|&b| b == b'\n') {
                        let nl = start + rel;
                        append_capped(&mut line, &buf[start..=nl]);
                        acc.ingest(&String::from_utf8_lossy(&line));
                        line.clear();
                        start = nl + 1;
                    }
                    if start < take {
                        append_capped(&mut line, &buf[start..take]);
                    }
                    take
                }
            }
        };
        if consumed == 0 {
            break;
        }
        reader.consume(consumed);
        if seen >= max_bytes {
            break;
        }
    }
    if !line.is_empty() {
        acc.ingest(&String::from_utf8_lossy(&line));
    }
    let mut r = acc.finish(source_name);
    r.exists = r.lines > 0;
    r
}

/// Stream one log file through the shared parser: line by line, at most MAX_BYTES, read-only
/// and shared so a running game is never blocked. An unreadable file gives exists:false.
fn parse_log_file(path: &std::path::Path, source_name: &str) -> SessionRecap {
    parse_log_file_capped(path, source_name, MAX_BYTES)
}

fn parse_log_file_capped(path: &std::path::Path, source_name: &str, max_bytes: u64) -> SessionRecap {
    let Ok(file) = File::open(path) else {
        let mut r = SessionRecap {
            source_name: source_name.to_owned(),
            ..Default::default()
        };
        r.outcome = "unknown".to_owned();
        r.distortion_field = "not_seen".to_owned();
        return r;
    };
    let partial = file.metadata().is_ok_and(|m| m.len() > max_bytes);
    let mut r = parse_log_reader(BufReader::new(file), source_name, max_bytes);
    r.partial = partial;
    if partial && !r.clean_end {
        r.outcome = "unknown".to_owned();
    }
    r
}

/// Newest first for the history card: later modified first, a missing stamp last, and on a
/// tie play.log first (it is the run the daily script may still be writing, as pick_latest).
pub fn sort_history_candidates(candidates: &mut [(String, Option<SystemTime>)]) {
    candidates.sort_by(|a, b| {
        let ord = match (a.1, b.1) {
            (Some(at), Some(bt)) => bt.cmp(&at),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        };
        ord.then_with(|| match (a.0 == "play.log", b.0 == "play.log") {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => b.0.cmp(&a.0),
        })
    });
}

/// Trim a parsed batch into the history the UI shows: only real sessions (exists), newest
/// first as given, at most HISTORY_MAX_SESSIONS. first_error is cleared here: history rows
/// never carry free-form log text, which can hold a user path; the error count stays.
pub fn finish_history(recaps: Vec<SessionRecap>, scanned: u32) -> SessionHistory {
    let mut sessions: Vec<SessionRecap> = recaps.into_iter().filter(|r| r.exists).collect();
    for r in &mut sessions {
        r.first_error.clear();
    }
    sessions.truncate(HISTORY_MAX_SESSIONS);
    let returned = sessions.len() as u32;
    SessionHistory {
        sessions,
        scanned,
        skipped: scanned.saturating_sub(returned),
    }
}

/// One history window. Only stable rotated files are reusable across
/// requests. The two halves of one refresh can share the newest reading.
#[derive(Default)]
pub struct HistoryCache {
    entries: std::collections::HashMap<PathBuf, (SystemTime, u64, SessionRecap)>,
    handoff: Option<Handoff>,
}

struct Handoff {
    request: u32,
    path: PathBuf,
    stamp: (SystemTime, u64),
    written: std::time::Instant,
    row: SessionRecap,
}

fn signature(path: &std::path::Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::symlink_metadata(path).ok()?;
    if !m.is_file() || m.file_type().is_symlink() {
        return None;
    }
    Some((m.modified().ok()?, m.len()))
}

impl HistoryCache {
    /// Return the latest card immediately. Only keep a scrubbed copy to
    /// fill the first row of this particular history request. A live log
    /// may grow even while its timestamp stays fixed on Windows.
    pub fn latest(&mut self, paths: &Paths, request: u32) -> SessionRecap {
        self.handoff = None;
        let Some(name) = pick_latest(&candidates(paths)) else {
            return SessionRecap::default();
        };
        let path = path_for(paths, &name);
        let Some(stamp) = signature(&path) else {
            return SessionRecap::default();
        };
        let r = parse_log_file(&path, &name);
        if r.exists && signature(&path) == Some(stamp) {
            let mut row = r.clone();
            row.first_error.clear();
            self.handoff = Some(Handoff {
                request, path, stamp, row, written: std::time::Instant::now(),
            });
        }
        r
    }

    /// Reuse summaries only when the last write and byte count agree. Never retain
    /// raw error text in this cache, including for a single failed run.
    pub fn read(&mut self, paths: &Paths, request: Option<u32>) -> SessionHistory {
        let mut latest = self.handoff.take().filter(|h| {
            Some(h.request) == request && h.written.elapsed() < std::time::Duration::from_secs(3)
        });
        let mut cands = candidates(paths);
        sort_history_candidates(&mut cands);
        let mut next = Self::default();
        let mut recaps = Vec::new();
        let mut scanned = 0;
        for (name, _) in cands.into_iter().take(HISTORY_MAX_CANDIDATES) {
            scanned += 1;
            let path = path_for(paths, &name);
            let Some(stamp) = signature(&path) else { continue };
            let reusable = !name.eq_ignore_ascii_case("play.log");
            let cached = self.entries.get(&path).filter(|(time, size, _)| reusable && (*time, *size) == stamp);
            let mut r = latest.take()
                .filter(|h| h.stamp == stamp && h.path == path)
                .map(|h| h.row)
                .or_else(|| cached.map(|(_, _, row)| row.clone()))
                .unwrap_or_else(|| parse_log_file(&path, &name));
            if !r.exists {
                continue;
            }
            r.first_error.clear();
            if reusable && signature(&path) == Some(stamp) {
                next.entries.insert(path, (stamp.0, stamp.1, r.clone()));
            }
            recaps.push(r);
            if recaps.len() == HISTORY_MAX_SESSIONS {
                break;
            }
        }
        *self = next;
        finish_history(recaps, scanned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = concat!(
        "settings       C:\\example\\play\\data\\settings.ini: 1 of 3 options set: desired_fps=60; fixed by the environment: resolution=1920x1080 (LARP_RESOLUTION), upscaler=dlss-rr (LARP_UPSCALER), upscaler_mode=0.5 (LARP_UPSCALER_SCALE), ray_tracing=reduced (LARP_RAY_TRACING)\n",
        "\u{1b}[2m2026-01-02T10:00:00.100000Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m larp: start\n",
        "2026-01-02T10:00:05Z  INFO larp_gpu::hdr: HDR mode: enabled (HDR10) preference=0\n",
        "2026-01-02T10:00:06Z  INFO larp_gpu::framewarp: frame warp: camera tuning orbit=0.25 stick_pitch=0.5 edge_pad=8\n",
        "2026-01-02T10:00:10Z  INFO larp_gpu::host::meter: 60.0 fps, 16.7 ms/frame, 3 draws/frame\n",
        "2026-01-02T10:00:15Z  INFO larp_gpu::host::meter: 30.0 fps, 33.3 ms/frame, 3 draws/frame\n",
        "2026-01-02T10:00:20Z  INFO larp_gpu::host::meter: 50.0 fps, 20.0 ms/frame, 3 draws/frame\n",
        "2026-01-02T10:01:00Z  WARN larp_gpu::hitch: hitch: frame interval over the threshold dt_ms=300.0\n",
        "2026-01-02T10:01:10Z  INFO larp_gpu::dlss: DLSS Ray Reconstruction: Super Resolution in its place (the G-buffer is smaller than the scene)\n",
        "2026-01-02T10:02:00Z  WARN larp_gpu::dlssfg: DLSS frame generation: still off after 10 s of world frames (Streamline did not switch DLSS-G on, result 39)\n",
        "2026-01-02T10:02:10Z  WARN larp_gpu::dlssfg: DLSS frame generation: still off after 10 s of world frames (Streamline did not switch DLSS-G on, result 39)\n",
        "2026-01-02T10:03:00Z  INFO larp_gpu::dlssfg: DLSS frame generation: running presented_each=2 most_generated=5\n",
        "2026-01-02T10:04:00Z  INFO larp_gpu::dlssfg: DLSS frame generation: paused (Streamline did not switch DLSS-G on, result 39); the title's frames are presented as they are\n",
        "2026-01-02T10:05:00Z  INFO larp_gpu::framewarp: frame warp (Reflex 2): telemetry warped=120 warp_deg=0.03\n",
        "2026-01-02T10:06:00Z  WARN larp_gpu::dlssfg: frame warp: distortion field unavailable, leaving DLSS-G unwarped until resize\n",
        "2026-01-02T10:10:00Z  INFO larp_hle::modules::lifecycle: title: ending (suspended)\n",
    );

    #[test]
    fn requested_cap_requires_a_recognized_setting() {
        for (raw, expected) in [
            ("frame_rate=30", Some(30)),
            ("frame_rate=40", Some(40)),
            ("frame_rate=60", Some(60)),
            ("frame_rate=60fps", None),
            ("frame_rate=0", None),
            ("desired_fps=60", None),
        ] {
            let mut acc = Acc::default();
            acc.ingest(&format!(
                "settings       fixed by the environment: {raw} (test)"
            ));
            assert_eq!(acc.r.frame_cap, expected);
        }
    }

    #[test]
    fn generation_windows_ignore_legacy_lines_and_invalid_counts() {
        let mut text = String::new();
        for suffix in [
            "",
            "recent_samples=0 recent_1x=0 foreground_now=false",
            "recent_samples=12 recent_1x=13 foreground_now=false",
            "recent_samples=4294967296 recent_1x=0",
            "recent_samples=11 recent_1x=4 foreground_now=false",
            "recent_samples=200 recent_1x=0 foreground_now=true",
            "recent_samples=14 recent_1x=1",
        ] {
            text.push_str(&format!("2026-01-02T10:03:00Z  INFO larp_gpu::dlssfg: DLSS frame generation: running status=0x0 presented_each=2 {suffix} most_generated=3\n"));
        }
        let r = parse_recap(&text, "play.log");
        assert_eq!((r.fg_samples, r.fg_single), (225, 5));
        assert_eq!((r.fg_focus_reports, r.fg_background_reports), (2, 1));
    }

    #[test]
    fn tracks_refused_switch_on_through_empty_windows_and_ends_it_on_recovery() {
        let log = [
            "DLSS frame generation: running presented_each=4 set_result=0",
            "DLSS frame generation: running presented_each=1 recent_samples=0 recent_1x=0 foreground_now=true set_result=39 state_result=39",
            "DLSS frame generation: still off after 10 s of world frames (result 39)",
            "DLSS frame generation: running presented_each=1 set_result=39 state_result=39",
            "DLSS frame generation: running presented_each=4 set_result=39",
            "DLSS frame generation: running presented_each=1 state_result=39",
            "DLSS frame generation: running presented_each=1 set_result=390",
            "DLSS frame generation: paused (result 390)",
            "A different result 39",
            "DLSS frame generation: running presented_each=1 set_result=39 (result 39)",
        ].map(|line| format!("2026-01-02T10:00:00Z  INFO larp_gpu::dlssfg: {line}\n")).concat();
        let r = parse_recap(&log, "play.log");
        assert_eq!(r.fg_result39_lines, 4);
        assert_eq!(r.fg_result39_episodes, 2);
        assert!(r.fg_result39_pending);
        assert_eq!(r.fg_presented_each_last, Some(1));
        assert_eq!(r.fg_samples, 0);
        assert_eq!(r.fg_single, 0);
    }

    #[test]
    fn reports_confirmed_warp_and_clears_the_pending_flag_only_on_recovery() {
        let mut text = String::from("2026-01-02T10:01:00Z  INFO larp_gpu::framewarp: frame warp: camera tuning orbit=0.0\n");
        assert!(!parse_recap(&text, "play.log").frame_warp_enabled);
        text.push_str("2026-01-02T10:01:01Z  INFO larp_gpu::framewarp: frame warp: NVIDIA Reflex 2 Frame Warp enabled (experimental)\n");
        text.push_str("2026-01-02T10:01:02Z  INFO larp_gpu::dlssfg: DLSS frame generation: running presented_each=1 set_result=39\n");
        text.push_str("2026-01-02T10:01:03Z  INFO larp_gpu::dlssfg: DLSS frame generation: running presented_each=1 set_result=0\n");
        let r = parse_recap(&text, "play.log");
        assert!(r.frame_warp_enabled && r.fg_result39_pending);
        text.push_str("2026-01-02T10:01:04Z  INFO larp_gpu::dlssfg: DLSS frame generation: running presented_each=4 set_result=0\n");
        let r = parse_recap(&text, "play.log");
        assert!(!r.fg_result39_pending);
        assert_eq!(r.fg_result39_episodes, 1);
    }

    #[test]
    fn parses_a_synthetic_session() {
        let r = parse_recap(SAMPLE, "play.log");
        assert!(r.exists);
        assert_eq!(r.started, "2026-01-02T10:00:00");
        assert_eq!(r.ended, "2026-01-02T10:10:00");
        assert_eq!(r.seconds, 600);
        assert_eq!(r.outcome, "clean");
        assert!(r.clean_end);
        assert_eq!(r.resolution, "1920x1080");
        assert_eq!(r.upscaler, "dlss-rr");
        assert_eq!(r.upscaler_scale, "0.5");
        assert_eq!(r.ray_tracing, "reduced");
        assert_eq!(r.hdr, "HDR10");
        assert_eq!(r.fps_median, Some(50.0));
        assert_eq!(r.fps_low, Some(30.0));
        assert_eq!(r.fps_samples, 3);
        assert_eq!(r.fps_trace, [60.0, 30.0, 50.0]);
        assert_eq!(r.longest_hitch_ms, Some(300.0));
        assert_eq!(r.severe_hitches, 1);
        assert_eq!(r.fg_presented_each_last, Some(2));
        assert_eq!(r.fg_result39_lines, 3);
        // two result-39 runs separated by a generating (presented_each=2) line
        assert_eq!(r.fg_result39_episodes, 2);
        assert_eq!(r.fg_paused_lines, 1);
        assert_eq!(r.frame_warp_warped, 120);
        assert_eq!(r.warp_orbit, Some(0.25));
        assert_eq!(r.warp_stick_pitch, Some(0.5));
        assert_eq!(r.warp_edge_pad, Some(8));
        assert_eq!(r.distortion_field, "unavailable");
        assert_eq!(r.rr_fallbacks, 1);
        assert_eq!(r.hitches, 1);
    }

    #[test]
    fn trace_buckets_cover_the_tail_and_unknown_durations_stay_unknown() {
        let mut acc = Acc::default();
        for n in 1..=181 {
            acc.ingest(&format!("2026-01-02T10:00:10Z  INFO larp_gpu::host::meter: {n} fps"));
        }
        for dt in ["missing", "249.9", "250", "253.5", "not-a-number"] {
            acc.ingest(&format!("2026-01-02T10:00:11Z  WARN larp_gpu::hitch: hitch: frame interval dt_ms={dt}"));
        }
        let r = acc.finish("play.log");
        assert_eq!(r.fps_samples, 181);
        assert_eq!(r.fps_trace.len(), 90);
        assert_eq!(r.fps_trace[0], 1.5);
        assert_eq!(r.fps_trace[89], 180.0);
        assert_eq!(r.fps_median, Some(91.0));
        assert_eq!(r.hitches, 5);
        assert_eq!(r.longest_hitch_ms, Some(253.5));
        assert_eq!(r.severe_hitches, 2);
        let empty = parse_recap("2026-01-02T10:00:11Z  WARN test: hitch: frame interval", "play.log");
        assert_eq!(empty.longest_hitch_ms, None);
        assert!(empty.fps_trace.is_empty());
    }

    #[test]
    fn error_without_clean_end_and_empty_log() {
        let r = parse_recap(
            "2026-01-02T10:00:00Z ERROR larp: present failed badly\n",
            "play.log",
        );
        assert_eq!(r.outcome, "error");
        assert_eq!(r.errors, 1);
        assert!(r.first_error.contains("present failed"));
        let empty = parse_recap("", "play.log");
        assert!(!empty.exists);
        assert_eq!(empty.outcome, "unknown");
        assert_eq!(empty.distortion_field, "not_seen");
    }

    #[test]
    fn pick_latest_prefers_newest_then_last_listed() {
        let t = |s: u64| Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s));
        let c = vec![
            ("play-20260102-100000.log".to_owned(), t(100)),
            ("play-20260102-110000.log".to_owned(), t(200)),
            ("play.log".to_owned(), t(150)),
        ];
        assert_eq!(pick_latest(&c).as_deref(), Some("play-20260102-110000.log"));
        let tie = vec![
            ("play-20260102-110000.log".to_owned(), t(200)),
            ("play.log".to_owned(), t(200)),
        ];
        assert_eq!(pick_latest(&tie).as_deref(), Some("play.log"));
        assert_eq!(pick_latest(&[]), None);
    }

    #[test]
    fn history_candidates_sort_newest_first_play_log_wins_ties() {
        let t = |s: u64| Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s));
        let mut c = vec![
            ("play-20260101-090000.log".to_owned(), t(100)),
            ("play.log".to_owned(), t(200)),
            ("play-20260102-090000.log".to_owned(), t(300)),
            ("play-20260103-090000.log".to_owned(), None),
        ];
        sort_history_candidates(&mut c);
        let names: Vec<&str> = c.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["play-20260102-090000.log", "play.log", "play-20260101-090000.log", "play-20260103-090000.log"]);
        // tie on modified: play.log first, matching pick_latest
        let mut tie = vec![
            ("play-20260102-090000.log".to_owned(), t(200)),
            ("play.log".to_owned(), t(200)),
        ];
        sort_history_candidates(&mut tie);
        assert_eq!(tie[0].0, "play.log");
    }

    #[test]
    fn finish_history_keeps_only_real_sessions_and_drops_free_text() {
        let real = parse_recap(SAMPLE, "play-20260102-100000.log");
        let err = parse_recap("2026-01-03T09:00:00Z ERROR larp: failed at C:\\example\\x.dll\n", "play.log");
        // err.outcome is error but it is a real (non-empty) session: kept, text cleared
        let empty = parse_recap("", "play-20260101-090000.log");
        let h = finish_history(vec![err, empty, real], 3);
        assert_eq!(h.scanned, 3);
        assert_eq!(h.skipped, 1);
        assert_eq!(h.sessions.len(), 2);
        assert_eq!(h.sessions[0].outcome, "error");
        assert_eq!(h.sessions[0].errors, 1);
        assert_eq!(h.sessions[0].first_error, "");
        assert_eq!(h.sessions[1].outcome, "clean");
        assert_eq!(h.sessions[1].source_name, "play-20260102-100000.log");
        assert!(!h.sessions[1].source_name.contains('\\'));
    }

    #[test]
    fn finish_history_caps_and_counts_skipped() {
        let one = || parse_recap("2026-01-02T10:00:00Z  INFO larp: start\n", "play.log");
        let many: Vec<SessionRecap> = (0..(HISTORY_MAX_SESSIONS + 3)).map(|_| one()).collect();
        let h = finish_history(many, (HISTORY_MAX_SESSIONS + 3) as u32);
        assert_eq!(h.sessions.len(), HISTORY_MAX_SESSIONS);
        assert_eq!(h.skipped, 3);
        let none = finish_history(vec![parse_recap("", "play.log")], 1);
        assert!(none.sessions.is_empty());
        assert_eq!((none.scanned, none.skipped), (1, 1));
        let untouched = finish_history(vec![], 0);
        assert_eq!((untouched.scanned, untouched.skipped), (0, 0));
    }

    #[test]
    fn candidates_skip_symlinked_logs() {
        let base = std::env::temp_dir().join(format!("causeway-cands-{}", std::process::id()));
        let logs = base.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let real = logs.join("play-20260102-100000.log");
        std::fs::write(&real, b"2026-01-02T10:00:00Z  INFO larp: start\n").unwrap();
        let link = logs.join("play-20260103-100000.log");
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&real, &link);
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&real, &link);
        #[cfg(not(any(windows, unix)))]
        let linked: std::io::Result<()> = Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no symlink"));
        if linked.is_err() {
            // this PC cannot create symlinks: the filter itself is one line over
            // DirEntry::file_type, covered by the compile; nothing else to prove here
            let _ = std::fs::remove_dir_all(&base);
            return;
        }
        let paths = crate::rig::Paths {
            root: base.clone(),
            play: base.clone(),
            bin: base.join("bin"),
            src: base.join("src"),
            run: base.join("run"),
            options: base.join("options"),
            state: base.join("state"),
            exe: base.join("larp.exe"),
            log: base.join("play.log"),
            logs: logs.clone(),
            found: true,
        };
        let names: Vec<String> = candidates(&paths).into_iter().map(|(n, _)| n).collect();
        assert!(names.iter().any(|n| n == "play-20260102-100000.log"), "{names:?}");
        assert!(!names.iter().any(|n| n == "play-20260103-100000.log"), "{names:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    fn temp_log(tag: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("causeway-recap-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("play.log");
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn newest_log_handoff_is_scrubbed_one_use_and_stops_at_a_change() {
        let root = std::env::temp_dir().join(format!("causeway-handoff-{}", std::process::id()));
        let paths = Paths::at(root.clone());
        std::fs::create_dir_all(&paths.logs).unwrap();
        std::fs::write(&paths.log, "2026-01-02T10:00:01Z ERROR example: private detail\n").unwrap();
        let mut cache = HistoryCache::default();
        assert_eq!(cache.latest(&paths, 1).first_error, "private detail");
        let row = &mut cache.handoff.as_mut().unwrap().row;
        assert!(row.first_error.is_empty());
        row.warns = 123;
        assert_eq!(cache.read(&paths, Some(1)).sessions[0].warns, 123);
        assert_eq!(cache.read(&paths, Some(1)).sessions[0].warns, 0);
        cache.latest(&paths, 2);
        cache.handoff.as_mut().unwrap().row.warns = 123;
        assert_eq!(cache.read(&paths, Some(3)).sessions[0].warns, 0);
        cache.latest(&paths, 4);
        std::fs::write(&paths.log, SAMPLE).unwrap();
        assert!(cache.read(&paths, Some(4)).sessions[0].fps_median.is_some());
        assert!(cache.handoff.is_none() && cache.entries.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn history_cache_tracks_rotation_changes_and_deletion_without_retaining_errors() {
        let root = std::env::temp_dir().join(format!("causeway-history-cache-{}", std::process::id()));
        let paths = Paths::at(root.clone());
        std::fs::create_dir_all(&paths.logs).unwrap();
        let rotated = paths.logs.join("play-20260102-100000.log");
        std::fs::write(&rotated, "2026-01-02T10:00:01Z ERROR example: private detail\n").unwrap();
        std::fs::write(&paths.log, SAMPLE).unwrap();
        let mut cache = HistoryCache::default();
        let first = cache.read(&paths, None);
        assert_eq!(first.sessions.len(), 2);
        assert_eq!(cache.entries.len(), 1);
        assert!(cache.entries[&rotated].2.first_error.is_empty());
        assert_eq!(first, cache.read(&paths, None));
        std::fs::write(&rotated, SAMPLE).unwrap();
        assert!(cache.read(&paths, None).sessions.iter().all(|r| r.fps_median.is_some()));
        std::fs::remove_file(&rotated).unwrap();
        std::fs::write(&paths.log, "new live log").unwrap();
        let fresh = cache.read(&paths, None);
        assert_eq!(fresh.sessions.len(), 1);
        assert_eq!(fresh.sessions[0].fps_median, None);
        assert!(cache.entries.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    fn drop_temp(p: &PathBuf) {
        if let Some(d) = p.parent() {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn parse_log_file_matches_the_pure_parser_on_a_normal_log() {
        let p = temp_log("normal", SAMPLE.as_bytes());
        let from_file = parse_log_file(&p, "play.log");
        let expected = parse_recap(SAMPLE, "play.log");
        assert_eq!(from_file.lines, expected.lines);
        assert_eq!(from_file.outcome, expected.outcome);
        assert_eq!(from_file.started, expected.started);
        assert_eq!(from_file.ended, expected.ended);
        assert_eq!(from_file.seconds, expected.seconds);
        assert_eq!(from_file.errors, expected.errors);
        assert_eq!(from_file.fps_median, expected.fps_median);
        assert_eq!(from_file.resolution, expected.resolution);
        assert_eq!(from_file.frame_warp_warped, expected.frame_warp_warped);
        drop_temp(&p);
    }

    #[test]
    fn parse_log_file_survives_invalid_utf8_and_an_unterminated_tail() {
        let mut bytes: Vec<u8> = Vec::new();
        bytes.extend_from_slice(b"2026-01-02T10:00:00Z  INFO larp: start\n");
        bytes.extend_from_slice(b"2026-01-02T10:00:05Z ERROR larp: present ");
        bytes.push(0xff); // one corrupt byte mid-file must not end the parse
        bytes.extend_from_slice(b" failed badly\n");
        // last line has no trailing newline and still counts
        bytes.extend_from_slice(b"2026-01-02T10:01:00Z  INFO larp_hle::modules::lifecycle: title: ending (suspended)");
        let p = temp_log("bad-utf8", &bytes);
        let r = parse_log_file(&p, "play.log");
        assert!(r.exists);
        assert_eq!(r.lines, 3);
        assert_eq!(r.errors, 1);
        assert!(r.first_error.contains("present"), "{}", r.first_error);
        assert!(r.first_error.contains("failed badly"), "{}", r.first_error);
        assert_eq!(r.outcome, "clean");
        assert_eq!(r.ended, "2026-01-02T10:01:00");
        drop_temp(&p);
    }

    #[test]
    fn parse_log_file_oversized_single_line_respects_the_cap() {
        let mut bytes: Vec<u8> = Vec::new();
        bytes.extend_from_slice(b"2026-01-02T10:00:00Z  INFO larp: start\n");
        bytes.extend(std::iter::repeat(b'x').take(200_000)); // one huge newline-free line
        bytes.extend_from_slice(b"\n2026-01-02T10:02:00Z ERROR larp: never reached\n");
        let p = temp_log("huge-line", &bytes);
        // a small cap stands in for MAX_BYTES: the read stops at the cap, the lines
        // after it are never parsed, and the huge line is never fully stored
        let r = parse_log_file_capped(&p, "play.log", 512);
        assert_eq!(r.started, "2026-01-02T10:00:00");
        assert_eq!(r.errors, 0);
        assert!(r.partial);
        assert_eq!(r.outcome, "unknown", "the end of a capped log is unread");
        assert!(r.lines <= 2, "lines{}", r.lines);
        drop_temp(&p);

        // the same, through the in-memory reader the file pass uses
        let mut bytes: Vec<u8> = Vec::new();
        bytes.extend_from_slice(b"2026-01-02T10:00:00Z  INFO larp: start\n");
        bytes.extend(std::iter::repeat(b'y').take(50_000));
        let r = parse_log_reader(std::io::Cursor::new(bytes), "play.log", 1024);
        assert_eq!(r.errors, 0);
        assert!(r.lines <= 2);
    }

    #[test]
    fn parse_log_reader_counts_a_long_but_ordinary_line_fully() {
        // a line under MAX_LINE_BYTES is stored whole, patterns and all
        let pad = "x".repeat(4_000);
        let text = format!("2026-01-02T10:00:00Z ERROR larp: present failed {pad}\n");
        let r = parse_log_reader(std::io::Cursor::new(text.into_bytes()), "play.log", MAX_BYTES);
        assert_eq!(r.errors, 1);
        assert!(r.first_error.contains("present failed"));
    }
}
