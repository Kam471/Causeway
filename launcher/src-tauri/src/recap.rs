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

use crate::model::strip_ansi;
use crate::rig::Paths;

/// What the newest session log says about that session. A field the log does not give stays
/// empty/null; exists is false when there is no readable log at all.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecap {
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
    pub errors: u32,
    pub warns: u32,
    pub first_error: String,
    pub lines: u32,
    pub resolution: String,
    pub upscaler: String,
    pub upscaler_scale: String,
    pub hdr: String,
    pub ray_tracing: String,
    /// median and 10th percentile of the meter lines (title frames, before frame generation)
    pub fps_median: Option<f32>,
    pub fps_low: Option<f32>,
    pub fg_presented_each_last: Option<u32>,
    pub fg_presented_each_max: Option<u32>,
    pub fg_result39_lines: u32,
    pub fg_result39_episodes: u32,
    pub fg_paused_lines: u32,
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

static LINE_RX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(?:\.\d+)?Z?\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s+(?:(\S+?):\s)?(.*)$").unwrap()
});
static SETTING_RX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(resolution|upscaler|upscaler_mode|ray_tracing)=([^\s,;()]+)").unwrap()
});
static RES_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bresolution\s+(\d+x\d+)").unwrap());
static FPS_RX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+(?:\.\d+)?) fps\b").unwrap());
static EACH_RX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bpresented_each\s*=\s*(\d+)").unwrap());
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
    in_result39: bool,
}

impl Acc {
    fn ingest(&mut self, raw: &str) {
        let line = strip_ansi(raw.trim_end_matches(['\r', '\n']));
        if line.trim().is_empty() {
            return;
        }
        let r = &mut self.r;
        r.lines += 1;

        // the layer's start banner (no time stamp): the settings this run actually used
        if r.resolution.is_empty() || r.upscaler.is_empty() {
            if line.starts_with("settings") && line.contains('=') {
                for c in SETTING_RX.captures_iter(&line) {
                    let v = &c[2];
                    match &c[1] {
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

        let Some(m) = LINE_RX.captures(&line) else {
            return;
        };
        if r.started.is_empty() {
            r.started = m[1].to_owned();
        }
        r.ended = m[1].to_owned();
        let target = m.get(3).map(|t| t.as_str()).unwrap_or("");
        let msg = &m[4];
        match &m[2] {
            "WARN" => r.warns += 1,
            "ERROR" => {
                r.errors += 1;
                if r.first_error.is_empty() {
                    r.first_error = msg.chars().take(160).collect();
                }
            }
            _ => {}
        }
        if msg.starts_with("title: ending") {
            r.clean_end = true;
        }
        if target.ends_with("host::meter") {
            if let Some(f) = FPS_RX.captures(msg).and_then(|c| c[1].parse::<f32>().ok()) {
                self.fps.push(f);
            }
        }
        if let Some(n) = EACH_RX.captures(msg).and_then(|c| c[1].parse::<u32>().ok()) {
            r.fg_presented_each_last = Some(n);
            r.fg_presented_each_max = Some(r.fg_presented_each_max.map_or(n, |old| old.max(n)));
            if n >= 2 {
                // generating again: an earlier result-39 episode is over
                self.in_result39 = false;
            }
        }
        if msg.contains("result 39") {
            r.fg_result39_lines += 1;
            if !self.in_result39 {
                r.fg_result39_episodes += 1;
                self.in_result39 = true;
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
        }
        if target.contains("framewarp") || msg.contains("frame warp") {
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
            self.fps.sort_by(|a, b| a.total_cmp(b));
            r.fps_median = Some(self.fps[self.fps.len() / 2]);
            r.fps_low = Some(self.fps[self.fps.len() / 10]);
        }
        self.r
    }
}

/// Parse one session log's text (what the file pass below feeds line by line).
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

fn candidates(paths: &Paths) -> Vec<(String, Option<SystemTime>)> {
    let mut out: Vec<(String, Option<SystemTime>)> = std::fs::read_dir(&paths.logs)
        .map(|d| {
            d.flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    RUN_RX
                        .is_match(&name)
                        .then(|| (name, e.metadata().and_then(|m| m.modified()).ok()))
                })
                .collect()
        })
        .unwrap_or_default();
    if paths.log.is_file() {
        out.push((
            "play.log".to_owned(),
            std::fs::metadata(&paths.log)
                .and_then(|m| m.modified())
                .ok(),
        ));
    }
    out
}

/// The recap of the newest session log under play/logs, read-only and shared. A missing,
/// empty or unreadable log gives an exists:false recap instead of an error.
pub fn last_session(paths: &Paths) -> SessionRecap {
    let Some(name) = pick_latest(&candidates(paths)) else {
        return SessionRecap::default();
    };
    let path: PathBuf = if name == "play.log" {
        paths.log.clone()
    } else {
        paths.logs.join(&name)
    };
    let Ok(file) = File::open(&path) else {
        let mut r = SessionRecap {
            source_name: name,
            ..Default::default()
        };
        r.outcome = "unknown".to_owned();
        r.distortion_field = "not_seen".to_owned();
        return r;
    };
    let mut acc = Acc::default();
    let mut seen: u64 = 0;
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else { break };
        seen += line.len() as u64 + 1;
        if seen > MAX_BYTES {
            break;
        }
        acc.ingest(&line);
    }
    let mut r = acc.finish(&name);
    r.exists = r.lines > 0;
    r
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
}
