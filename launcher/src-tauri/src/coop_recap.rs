//! The co-op recap: one read-only, bounded pass over the last co-op files in play\
//! (coop-status.txt, coop-invite.txt, coop-crash.txt, coop-ready.txt, coop-friend.txt and
//! coop-server\server.log), turned into the few numbers the multiplayer card shows. Files are
//! only ever opened shared for reading, so a running game or server is never blocked and
//! nothing on disk changes. Invite codes and player names are never returned: the recap
//! carries booleans and counts only (the status line that may hold a code is classified,
//! never passed through).

use std::collections::HashMap;
use std::fs::{File, Metadata};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use serde::Serialize;

use crate::rig::Paths;

/// The sixm release multiplayer.ps1 pins (its $release), and that release's sixm build.
pub const SIXM_PINNED: &str = "p11.199";
pub const SIXM_BUILD: u32 = 194;
/// SHA-256 of the installed sixm DLLs at the pinned release (multiplayer.ps1's $modFiles).
/// The pin-drift test below parses that script (embedded here at compile time) and fails
/// if these constants and the script ever disagree, so a pin bump moves both or neither.
pub const SIXM_DLL_SHA256: &str = "6499F1A41C5F6DB542107B010BB2A9D1832B09E0455224ED0BA9DBE9004B47D9";
pub const SIXM_HOST_DLL_SHA256: &str = "8CEE37547F8C92CA10597C939A2967CEA97B381AEEE11A811910B53FE774ECEC";
#[cfg(test)]
const MULTIPLAYER_PS1: &str = include_str!("../../../package/play/bin/multiplayer.ps1");

/// Whether the installed sixm DLLs match the pinned release. Serialized kebab-case;
/// carries no paths, hashes or names, only this judgement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SixmInstallStatus {
    /// both required DLLs present and matching the pinned hashes
    Pinned,
    /// present but any hash differs; the next co-op start replaces them with the pinned
    /// ones, unless Raw sixm (LARP_SIXM_UI=1) is on, when the script keeps them as they are
    OlderOrDifferent,
    /// not downloaded yet (a required DLL is absent and none differs); the first co-op
    /// start downloads the pinned release
    Missing,
    /// a required DLL could not be read or statted, so nothing is claimed
    #[default]
    Unknown,
}
/// How long after a co-op crash the launcher offers a rejoin (launch.ps1 writes
/// coop-crash.txt; coop_crash in rig.rs drops the offer after this).
pub const REJOIN_WINDOW_SECS: u64 = 15 * 60;

/// Bounded reads: the small co-op files are a few short lines; the server log is read
/// from its tail only, so a long-running server never turns a poll into a full audit.
const SMALL_MAX: u64 = 4096;
const SERVER_TAIL: u64 = 512 * 1024;

/// What the last co-op session left behind. A field the files do not give stays
/// empty/false/null; exists is false when no file describes a session at all.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoopRecap {
    pub exists: bool,
    /// "host", "join", "rejoin", or "off" when nothing says otherwise
    pub mode: String,
    /// "ready", "waiting", "crashed", "blocked", "unknown", or "none"
    pub phase: String,
    /// the outcome in one word (the same derivation as phase)
    pub outcome: String,
    /// when it happened, as logged (the crash time) or the newest file's time; "" when unknown
    pub when: String,
    pub crash_exit_code: Option<i32>,
    pub crash_age_secs: Option<u64>,
    /// seconds left of the rejoin window; 0 once it has run out, none without a crash
    pub rejoin_seconds_left: Option<u64>,
    /// an invite code file has content (the code itself is never returned)
    pub has_invite: bool,
    /// a friend's code is saved for rejoin (coop-friend.txt; the code is never returned)
    pub has_friend_code: bool,
    /// the status line classified: "ready", "hosting", "joining", "blocked", "other", or ""
    pub status_kind: String,
    pub status_blocked: bool,
    /// from coop-ready.txt: the firewall rule for sixm-server (hosting only)
    pub firewall_allowed: Option<bool>,
    /// from coop-ready.txt: SDL3.dll present, so sixm can read a DualSense
    pub sdl3_found: Option<bool>,
    /// from coop-ready.txt: sixm installed and at the pinned release
    pub sixm_ready: bool,
    /// from coop-ready.txt: a build tag was checked (the tag itself is never returned)
    pub build_checked: bool,
    /// player in/out lines in the server log (counts only, never names)
    pub joins: u32,
    pub leaves: u32,
    /// the largest "N players" a join line reported
    pub players_max: u32,
    pub server_warns: u32,
    pub server_errors: u32,
    pub server_lines: u32,
    pub server_listening: bool,
    pub sixm_pinned: String,
    pub sixm_build: u32,
    /// live read-only check of the installed sixm DLLs against the pinned hashes
    pub sixm_install_status: SixmInstallStatus,
    /// Raw sixm (LARP_SIXM_UI=1) was on for this recap: the script then keeps whatever
    /// sixm files are there instead of putting the pinned ones back
    pub sixm_ui_raw: bool,
}

/// The parsed lines of coop-crash.txt (time=, exit=, coop=; written by launch.ps1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrashInfo {
    pub exit_code: Option<i32>,
    /// the logged time, when it is shaped like one (digits, -, :, T, ., Z, +)
    pub time: String,
    /// "host", "join", or "rejoin" as logged, "" otherwise
    pub mode: String,
}

pub fn parse_crash(text: &str) -> CrashInfo {
    let mut c = CrashInfo::default();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "time" if !v.is_empty()
                && v.len() <= 40
                && v.chars().all(|ch| ch.is_ascii_digit() || matches!(ch, '-' | ':' | 'T' | '.' | 'Z' | '+' | 'z')) =>
            {
                c.time = v.to_owned();
            }
            "exit" => c.exit_code = v.parse().ok(),
            "coop" => {
                let m = v.to_ascii_lowercase();
                if matches!(m.as_str(), "host" | "join" | "rejoin") {
                    c.mode = m;
                }
            }
            _ => {}
        }
    }
    c
}

/// Classify the coop-status.txt line without keeping it: the line can carry an invite
/// code, so only its kind (and whether co-op did not happen) leaves this function. The
/// blocked words mirror coopStatusBlocked in features.ts.
pub fn classify_status(text: &str) -> (&'static str, bool) {
    let s = text.trim().to_ascii_lowercase();
    if s.is_empty() {
        return ("", false);
    }
    const BLOCKED: [&str; 12] = [
        "different build",
        "update first",
        "could not be checked",
        "not installed",
        "did not start",
        "not hosting",
        "could not",
        "no friend",
        "no local app data",
        "not the expected file",
        "no layer exe",
        "was not joined",
    ];
    if BLOCKED.iter().any(|b| s.contains(b)) {
        return ("blocked", true);
    }
    if s.contains("ready") {
        return ("ready", false);
    }
    if s.contains("hosting") {
        return ("hosting", false);
    }
    if s.contains("joining") {
        return ("joining", false);
    }
    ("other", false)
}

/// The ready check (coop-ready.txt name=value lines from Get-ReadyCheck in
/// multiplayer.ps1). Values that can carry a build tag are reduced to booleans.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadyInfo {
    pub firewall_allowed: Option<bool>,
    pub sdl3_found: Option<bool>,
    pub sixm_ready: bool,
    pub build_checked: bool,
}

pub fn parse_ready(text: &str) -> ReadyInfo {
    let mut r = ReadyInfo::default();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim().to_ascii_lowercase();
        match key.as_str() {
            "firewall" => {
                r.firewall_allowed =
                    Some(if val.contains("not allowed") { false } else { val.contains("allowed") });
            }
            "dualsense" => {
                r.sdl3_found = Some(
                    !val.contains("no sdl3") && (val.contains("found") || val.contains("sdl3.dll")),
                );
            }
            "sixm" => r.sixm_ready = val.contains("installed") && val.contains(SIXM_PINNED),
            "build" => r.build_checked = !val.is_empty() && !val.starts_with("unknown"),
            _ => {}
        }
    }
    r
}

/// Counts from coop-server\server.log. Join/leave lines use the shapes the layer's
/// co-op notices read (crates\larp-hle\src\coop.rs): ") in; N players" and
/// " out: ", with an old connection taken over by the same player not a leave.
/// Names are never kept, only counted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerCounts {
    pub joins: u32,
    pub leaves: u32,
    pub players_max: u32,
    pub warns: u32,
    pub errors: u32,
    pub lines: u32,
    pub listening: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineKind {
    In(u32),
    Out,
    Other,
}

fn server_line_kind(line: &str) -> LineKind {
    if let Some(i) = line.find(") in; ") {
        let players = line[i + 6..]
            .split_whitespace()
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        return LineKind::In(players);
    }
    if let Some(i) = line.find(" out: ") && !line[..i].ends_with(" old connection") {
        return LineKind::Out;
    }
    LineKind::Other
}

pub fn parse_server_log(text: &str) -> ServerCounts {
    let mut c = ServerCounts::default();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        c.lines += 1;
        let low = line.to_ascii_lowercase();
        if low.contains("sixm-server on") {
            c.listening = true;
        }
        if low.contains("warn") {
            c.warns += 1;
        }
        if low.contains("error") || low.contains("failed") {
            c.errors += 1;
        }
        match server_line_kind(line) {
            LineKind::In(n) => {
                c.joins += 1;
                c.players_max = c.players_max.max(n);
            }
            LineKind::Out => c.leaves += 1,
            LineKind::Other => {}
        }
    }
    c
}

/// The file contents the summary is built from (None: absent, empty, or unreadable).
/// crash_age_secs and when_fallback come from file times, which only the file pass knows.
pub struct CoopInputs<'a> {
    pub status: Option<&'a str>,
    pub invite: Option<&'a str>,
    pub crash: Option<&'a str>,
    pub ready: Option<&'a str>,
    pub friend: Option<&'a str>,
    pub server_log: Option<&'a str>,
    /// True only when the file pass proved the server log belongs to the current session
    /// (its mtime is consistent with the newest status/invite file). A stale log left by
    /// an earlier host session stays false, so its counts are never credited.
    pub server_log_current: bool,
    pub crash_age_secs: Option<u64>,
    pub when_fallback: &'a str,
    /// the installed-sixm check from the file pass (summarize stays pure)
    pub sixm_install_status: SixmInstallStatus,
    /// Raw sixm state for this recap (summarize stays pure)
    pub sixm_ui_raw: bool,
}

fn present(text: Option<&str>) -> bool {
    text.is_some_and(|t| !t.trim().is_empty())
}

/// Build the recap from the file texts. Pure, so tests feed it synthetic strings.
pub fn summarize(i: CoopInputs<'_>) -> CoopRecap {
    let crash = i.crash.map(parse_crash).filter(|c| !c.time.is_empty() || c.exit_code.is_some() || !c.mode.is_empty());
    let (status_kind, status_blocked) = i.status.map(classify_status).unwrap_or(("", false));
    let ready = i.ready.map(parse_ready).unwrap_or_default();
    let has_invite = present(i.invite);
    let has_friend_code = present(i.friend);
    // multiplayer.ps1 deletes server.log only in its host branch, so a join launch (or a
    // solo launch) leaves the previous host session's log in place. It counts only when
    // the file pass proved it current AND a session file corroborates this session:
    // on its own it creates neither a session nor a host mode.
    let corroborated = present(i.status) || has_invite || crash.is_some();
    let server = if i.server_log_current && corroborated {
        i.server_log.map(parse_server_log).unwrap_or_default()
    } else {
        ServerCounts::default()
    };

    let exists = present(i.status) || crash.is_some() || has_invite || present(i.ready);

    let mode = if let Some(c) = &crash && !c.mode.is_empty() {
        c.mode.clone()
    } else if status_kind == "joining" {
        // a real join outranks any server-derived host inference
        "join".to_owned()
    } else if status_kind == "ready" || status_kind == "hosting" || has_invite || server.listening || server.joins > 0 {
        "host".to_owned()
    } else if has_friend_code {
        "join".to_owned()
    } else {
        "off".to_owned()
    };

    let outcome = if crash.is_some() {
        "crashed"
    } else if status_blocked {
        "blocked"
    } else if status_kind == "ready" {
        "ready"
    } else if status_kind == "hosting" || status_kind == "joining" {
        "waiting"
    } else if !exists {
        "none"
    } else {
        "unknown"
    }
    .to_owned();

    let when = match &crash {
        Some(c) if !c.time.is_empty() => c.time.clone(),
        _ => i.when_fallback.to_owned(),
    };

    CoopRecap {
        exists,
        phase: outcome.clone(),
        outcome,
        when,
        crash_exit_code: crash.as_ref().and_then(|c| c.exit_code),
        crash_age_secs: if crash.is_some() { i.crash_age_secs } else { None },
        // an unknown age (a crash mtime in the future) earns no window, not a full one
        rejoin_seconds_left: if crash.is_some() {
            i.crash_age_secs.map(|a| REJOIN_WINDOW_SECS.saturating_sub(a))
        } else {
            None
        },
        has_invite,
        has_friend_code,
        status_kind: status_kind.to_owned(),
        status_blocked,
        firewall_allowed: ready.firewall_allowed,
        sdl3_found: ready.sdl3_found,
        sixm_ready: ready.sixm_ready,
        build_checked: ready.build_checked,
        joins: server.joins,
        leaves: server.leaves,
        players_max: server.players_max,
        server_warns: server.warns,
        server_errors: server.errors,
        server_lines: server.lines,
        server_listening: server.listening,
        sixm_pinned: SIXM_PINNED.to_owned(),
        sixm_build: SIXM_BUILD,
        sixm_install_status: i.sixm_install_status,
        sixm_ui_raw: i.sixm_ui_raw,
        mode,
    }
}


/// One required DLL against its pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SixmFileCheck {
    Match,
    Different,
    Missing,
    Unknown,
}

/// Combine the two DLL checks. Precedence: an unreadable file claims nothing (Unknown);
/// a differing file is the actionable case even if the other is absent (OlderOrDifferent);
/// an absent required file with none differing is not downloaded yet (Missing).
fn sixm_status_from_checks(sixm: SixmFileCheck, host: SixmFileCheck) -> SixmInstallStatus {
    use SixmFileCheck::*;
    if matches!((sixm, host), (Unknown, _) | (_, Unknown)) {
        SixmInstallStatus::Unknown
    } else if matches!((sixm, host), (Different, _) | (_, Different)) {
        SixmInstallStatus::OlderOrDifferent
    } else if matches!((sixm, host), (Match, Match)) {
        SixmInstallStatus::Pinned
    } else {
        SixmInstallStatus::Missing
    }
}

/// SHA-256 by (path, length, mtime): the recap polls every few seconds, and rehashing
/// ~10 MB of DLLs each time would be wasted work. A changed length or mtime rehashes.
type SixmHashKey = (PathBuf, u64, u128);
static SIXM_HASH_CACHE: OnceLock<Mutex<HashMap<SixmHashKey, String>>> = OnceLock::new();

fn sixm_hash_key(path: &Path, meta: &Metadata) -> Option<SixmHashKey> {
    let mtime = meta.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_nanos();
    Some((path.to_path_buf(), meta.len(), mtime))
}

fn sha256_cached(path: &Path, before: &Metadata) -> Option<String> {
    let key = sixm_hash_key(path, before);
    if let Some(k) = &key {
        let cache = SIXM_HASH_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let guard = cache.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(hit) = guard.get(k) {
            return Some(hit.clone());
        }
    }
    let hash = crate::net::sha256_file(path, |_| {}, &|| false).ok()?;
    // cache only when the file stood still while hashing; store nothing for a moving target
    if let Some(k) = key
        && std::fs::metadata(path).ok().and_then(|m| sixm_hash_key(path, &m)) == Some(k.clone())
    {
        let cache = SIXM_HASH_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let mut guard = cache.lock().unwrap_or_else(|p| p.into_inner());
        if guard.len() >= 64 {
            guard.clear();
        }
        guard.insert(k, hash.clone());
    }
    Some(hash)
}

/// A file bigger than this is certainly not a pinned sixm DLL (a few MB): it is
/// classified Different without hashing, so a stray huge file named sixm.dll can
/// never turn the capped poll into an unbounded read.
const SIXM_DLL_MAX_BYTES: u64 = 64 * 1024 * 1024;

fn check_sixm_file(path: &Path, pinned: &str) -> SixmFileCheck {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return SixmFileCheck::Missing,
        Err(_) => return SixmFileCheck::Unknown,
    };
    if !meta.is_file() {
        return SixmFileCheck::Unknown;
    }
    if meta.len() > SIXM_DLL_MAX_BYTES {
        return SixmFileCheck::Different;
    }
    match sha256_cached(path, &meta) {
        Some(h) if h.eq_ignore_ascii_case(pinned) => SixmFileCheck::Match,
        Some(_) => SixmFileCheck::Different,
        None => SixmFileCheck::Unknown,
    }
}

fn sixm_status_in(mods: &Path, sixm_pin: &str, host_pin: &str) -> SixmInstallStatus {
    sixm_status_from_checks(
        check_sixm_file(&mods.join("sixm.dll"), sixm_pin),
        check_sixm_file(&mods.join("sixm_host.dll"), host_pin),
    )
}

/// The installed sixm build in the mods folder, read-only: existence plus SHA-256 of the
/// two DLLs against the pins, hashed once and then cached by length+mtime.
pub fn sixm_install_status(mods: &Path) -> SixmInstallStatus {
    sixm_status_in(mods, SIXM_DLL_SHA256, SIXM_HOST_DLL_SHA256)
}

/// The mods folder sixm is actually installed in, resolved the way multiplayer.ps1
/// resolves it: the launcher's LARP_MODS value when the frontend snapshot has one
/// (Some, possibly empty = the default folder), else this process's LARP_MODS env,
/// else LARP_MODS_DIR (the layer's own fallback), else play\bin\mods. A relative
/// folder is taken relative to play\bin, the script's own folder. The folder named
/// here is never returned or logged: only the status enum leaves the backend.
pub fn resolve_mods_dir(bin: &Path, override_dir: Option<&str>) -> PathBuf {
    resolve_mods_dir_from(
        bin,
        override_dir,
        std::env::var_os("LARP_MODS").map(PathBuf::from),
        std::env::var_os("LARP_MODS_DIR").map(PathBuf::from),
    )
}

fn resolve_mods_dir_from(
    bin: &Path,
    override_dir: Option<&str>,
    env_mods: Option<PathBuf>,
    env_mods_dir: Option<PathBuf>,
) -> PathBuf {
    let default = bin.join("mods");
    // an explicit snapshot value wins outright, empty meaning the default folder
    // (the script's own test is the same: an empty LARP_MODS falls back)
    if let Some(v) = override_dir {
        let t = v.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        if t.is_empty() {
            return default;
        }
        let p = PathBuf::from(t);
        return if p.is_absolute() { p } else { bin.join(p) };
    }
    for cand in [env_mods, env_mods_dir].into_iter().flatten() {
        if !cand.as_os_str().is_empty() {
            return if cand.is_absolute() { cand } else { bin.join(cand) };
        }
    }
    default
}

/// A small co-op file's text, or None (absent, over the bound, unreadable, empty).
/// Opened shared for reading only: a running game or server is never blocked.
fn read_small(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len > SMALL_MAX {
        return None;
    }
    let mut buf = String::new();
    f.by_ref().take(SMALL_MAX + 1).read_to_string(&mut buf).ok()?;
    if buf.trim().is_empty() {
        None
    } else {
        Some(buf)
    }
}

/// The tail of the server log (its last SERVER_TAIL bytes), lossy-decoded.
fn read_tail(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    let start = len.saturating_sub(SERVER_TAIL);
    if start > 0 {
        f.seek(SeekFrom::Start(start)).ok()?;
    }
    let mut buf = Vec::new();
    f.by_ref().take(SERVER_TAIL + 1).read_to_end(&mut buf).ok()?;
    // start at the next line when the tail cut mid-line, so a half line is not counted
    let text = String::from_utf8_lossy(&buf).into_owned();
    let text = if start > 0 {
        text[text.find('\n')? + 1..].to_owned()
    } else {
        text
    };
    (!text.trim().is_empty()).then_some(text)
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Is a server log's mtime consistent with the newest session file? A current host log is
/// deleted and recreated at launch, so it is never materially older than the status/invite
/// files of its own session; a stale log from an earlier host session is. The 5 s allowance
/// covers a quiet host whose log written at start slightly precedes its invite file.
const SERVER_LOG_GRACE_SECS: u64 = 5;
fn server_log_is_current(server: SystemTime, session: SystemTime) -> bool {
    match session.duration_since(server) {
        Ok(older) => older.as_secs() <= SERVER_LOG_GRACE_SECS,
        Err(_) => true,
    }
}

fn stamp(t: SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// The recap of the last co-op session from play\: read-only, bounded, and silent
/// about anything absent or unreadable (the card simply says there is none yet).
/// The recap with the frontend snapshot's mods folder and Raw-sixm state: the command
/// passes the effective LARP_MODS value (or "" when the switch is off/unset with a
/// snapshot line present, None when there is no snapshot line at all) and whether
/// LARP_SIXM_UI is on. Read-only either way.
pub fn recap_for_mods(paths: &Paths, mods_override: Option<&str>, sixm_ui_raw: bool) -> CoopRecap {
    let play = &paths.play;
    let status_p = play.join("coop-status.txt");
    let invite_p = play.join("coop-invite.txt");
    let crash_p = play.join("coop-crash.txt");
    let ready_p = play.join("coop-ready.txt");
    let friend_p = play.join("coop-friend.txt");
    let server_p = play.join("coop-server").join("server.log");

    let status = read_small(&status_p);
    let invite = read_small(&invite_p);
    let crash = read_small(&crash_p);
    let ready = read_small(&ready_p);
    let friend = read_small(&friend_p);
    let server_log = read_tail(&server_p);

    // a crash mtime in the future (clock skew, a copied file) gives no age, not age zero
    let crash_age_secs = if crash.is_some() {
        modified(&crash_p)
            .and_then(|t| t.elapsed().ok())
            .map(|d| d.as_secs())
    } else {
        None
    };
    let session_newest = [(&status_p, &status), (&invite_p, &invite), (&crash_p, &crash), (&ready_p, &ready)]
        .iter()
        .filter(|(_, text)| text.is_some())
        .filter_map(|(p, _)| modified(p))
        .max();
    // the freshness gate is the newest status/invite file (a host recreates server.log
    // after the ready check and before the invite, then writes through the session);
    // crash/ready files only stand in when neither status nor invite is there
    let gate_newest = [(&status_p, &status), (&invite_p, &invite)]
        .iter()
        .filter(|(_, text)| text.is_some())
        .filter_map(|(p, _)| modified(p))
        .max()
        .or(session_newest);
    let server_log_current = server_log.is_some()
        && matches!((modified(&server_p), gate_newest), (Some(sm), Some(gate)) if server_log_is_current(sm, gate));
    // when falls back to the newest file that is actually credited: a stale server log
    // must not lend its mtime to a session it does not describe
    let newest = if server_log_current {
        session_newest.max(modified(&server_p))
    } else {
        session_newest
    };
    let when_fallback = newest.map(stamp).unwrap_or_default();
    // the mods folder multiplayer.ps1 manages (LARP_MODS when set, else play\bin\mods);
    // read-only and cached
    let sixm_install_status = sixm_install_status(&resolve_mods_dir(&paths.bin, mods_override));

    summarize(CoopInputs {
        status: status.as_deref(),
        invite: invite.as_deref(),
        crash: crash.as_deref(),
        ready: ready.as_deref(),
        friend: friend.as_deref(),
        server_log: server_log.as_deref(),
        server_log_current,
        crash_age_secs,
        when_fallback: &when_fallback,
        sixm_install_status,
        sixm_ui_raw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs() -> CoopInputs<'static> {
        CoopInputs {
            status: None,
            invite: None,
            crash: None,
            ready: None,
            friend: None,
            server_log: None,
            server_log_current: false,
            crash_age_secs: None,
            when_fallback: "",
            sixm_install_status: SixmInstallStatus::Unknown,
            sixm_ui_raw: false,
        }
    }

    #[test]
    fn nothing_there_means_no_session() {
        let r = summarize(inputs());
        assert!(!r.exists);
        assert_eq!(r.mode, "off");
        assert_eq!(r.outcome, "none");
        assert_eq!(r.sixm_pinned, "p11.199");
        assert_eq!(r.rejoin_seconds_left, None);
    }

    #[test]
    fn a_crash_is_the_outcome_with_its_rejoin_window() {
        let mut i = inputs();
        i.crash = Some("time=2026-01-02T10:00:00Z\nexit=-1073741819\ncoop=host\n");
        i.crash_age_secs = Some(7 * 60);
        i.invite = Some("sixm-abcd-efgh-ijkl-mnop\n");
        let r = summarize(i);
        assert!(r.exists);
        assert_eq!(r.mode, "host");
        assert_eq!(r.outcome, "crashed");
        assert_eq!(r.phase, "crashed");
        assert_eq!(r.crash_exit_code, Some(-1073741819));
        assert_eq!(r.when, "2026-01-02T10:00:00Z");
        assert_eq!(r.crash_age_secs, Some(420));
        assert_eq!(r.rejoin_seconds_left, Some(8 * 60));
        assert!(r.has_invite);
        // the code itself never leaves the recap
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains("sixm-abcd"), "{json}");
    }

    #[test]
    fn an_expired_crash_keeps_the_outcome_but_no_window_is_left() {
        let mut i = inputs();
        i.crash = Some("time=2026-01-02T10:00:00Z\nexit=1\ncoop=join\n");
        i.crash_age_secs = Some(20 * 60);
        let r = summarize(i);
        assert_eq!(r.mode, "join");
        assert_eq!(r.outcome, "crashed");
        assert_eq!(r.rejoin_seconds_left, Some(0));
    }

    #[test]
    fn a_ready_host_session_is_ready_and_the_status_code_stays_behind() {
        let mut i = inputs();
        i.status = Some("co-op: hosting, ready. Invite code: sixm-abcd-efgh-ijkl-mnop");
        i.invite = Some("sixm-abcd-efgh-ijkl-mnop-mnop");
        i.when_fallback = "2026-01-02T10:05:00";
        let r = summarize(i);
        assert_eq!(r.mode, "host");
        assert_eq!(r.outcome, "ready");
        assert_eq!(r.status_kind, "ready");
        assert_eq!(r.when, "2026-01-02T10:05:00");
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains("sixm-abcd"), "{json}");
    }

    #[test]
    fn waiting_and_blocked_statuses_are_classified() {
        let mut i = inputs();
        i.status = Some("co-op: joining sixm-abcd-efgh-ijkl once your game has loaded.");
        let r = summarize(i);
        assert_eq!(r.mode, "join");
        assert_eq!(r.outcome, "waiting");
        assert_eq!(r.status_kind, "joining");

        let mut i = inputs();
        i.status = Some("co-op: your friend is on a different build. update first, then join.");
        let r = summarize(i);
        assert_eq!(r.outcome, "blocked");
        assert!(r.status_blocked);
    }

    #[test]
    fn a_saved_friend_code_alone_is_a_join_not_a_session() {
        let mut i = inputs();
        i.friend = Some("sixm-abcd-efgh-ijkl-mnop");
        let r = summarize(i);
        assert!(!r.exists);
        assert_eq!(r.mode, "join");
        assert!(r.has_friend_code);
        assert!(!r.has_invite);
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains("sixm-abcd"), "{json}");
    }

    #[test]
    fn the_ready_check_becomes_booleans() {
        let r = parse_ready(
            "build=zzzz (must match your friend's)\nsixm=installed (p11.199)\nDualSense=SDL3.dll found\nfirewall=sixm-server allowed\n",
        );
        assert!(r.build_checked);
        assert!(r.sixm_ready);
        assert_eq!(r.sdl3_found, Some(true));
        assert_eq!(r.firewall_allowed, Some(true));

        let r = parse_ready("build=unknown\nsixm=installed (old)\nDualSense=no SDL3.dll: sixm cannot read a DualSense\nfirewall=not allowed yet: PC setup can add it\n");
        assert!(!r.build_checked);
        assert!(!r.sixm_ready);
        assert_eq!(r.sdl3_found, Some(false));
        assert_eq!(r.firewall_allowed, Some(false));
        assert_eq!(parse_ready(""), ReadyInfo::default());
    }

    #[test]
    fn the_server_log_is_counted_never_named() {
        let log = [
            "10:00:01 sixm-server on 127.0.0.1:30120 certificate sha256 abcdef0123456789",
            "10:00:02 127.0.0.1:5000: #1 Hosty (aa11bb) in; 1 players build=192",
            "10:00:03 203.0.113.9:5001: #2 Guest (cc22dd) in; 2 players build=192",
            "10:00:04 #2 Guest old connection out: replaced by a new one",
            "10:00:05 #2 Guest out: left the game",
            "10:00:06 WARN something odd",
            "10:00:07 request failed with an error",
        ]
        .join("\n");
        let c = parse_server_log(&log);
        assert_eq!(c.lines, 7);
        assert!(c.listening);
        assert_eq!(c.joins, 2);
        assert_eq!(c.leaves, 1);
        assert_eq!(c.players_max, 2);
        assert_eq!(c.warns, 1);
        assert_eq!(c.errors, 1);

        // credited only with a corroborating session file and a current log
        let mut i = inputs();
        i.status = Some("co-op: hosting");
        i.server_log = Some(&log);
        i.server_log_current = true;
        let r = summarize(i);
        assert_eq!(r.mode, "host");
        assert_eq!(r.joins, 2);
        assert_eq!(r.leaves, 1);
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains("Guest") && !json.contains("Hosty"), "{json}");
    }

    #[test]
    fn a_joining_status_outranks_a_stale_hosting_server_log() {
        let log = "sixm-server on 127.0.0.1:30120\nGuest in; 2 players\n";
        let mut i = inputs();
        i.status = Some("co-op: joining sixm-abcd once your game has loaded.");
        i.server_log = Some(log);
        // the file pass found the log older than the joining status: not current
        let r = summarize(i);
        assert!(r.exists);
        assert_eq!(r.mode, "join");
        assert_eq!(r.outcome, "waiting");
        assert_eq!(r.status_kind, "joining");
        // none of the stale host session's figures are credited
        assert_eq!(r.joins, 0);
        assert_eq!(r.leaves, 0);
        assert_eq!(r.server_lines, 0);
        assert!(!r.server_listening);
    }

    #[test]
    fn a_server_log_alone_is_no_session() {
        let log = "sixm-server on 127.0.0.1:30120\nGuest in; 2 players\n";
        // even a "current" log creates nothing without a corroborating session file
        let mut i = inputs();
        i.server_log = Some(log);
        i.server_log_current = true;
        let r = summarize(i);
        assert!(!r.exists);
        assert_eq!(r.mode, "off");
        assert_eq!(r.outcome, "none");
        assert_eq!(r.joins, 0);
        assert_eq!(r.server_lines, 0);
        assert!(!r.server_listening);
    }

    #[test]
    fn a_current_host_log_is_credited_with_an_invite() {
        let log = "sixm-server on 127.0.0.1:30120\n#1 Guest (cc22dd) in; 2 players\n#1 Guest (cc22dd) out: left\n";
        let mut i = inputs();
        i.invite = Some("sixm-abcd-efgh-ijkl-mnop\n");
        i.server_log = Some(log);
        i.server_log_current = true;
        let r = summarize(i);
        assert!(r.exists);
        assert_eq!(r.mode, "host");
        assert_eq!(r.joins, 1);
        assert_eq!(r.leaves, 1);
        assert!(r.server_listening);
    }

    #[test]
    fn a_crash_of_unknown_age_earns_no_rejoin_window() {
        let mut i = inputs();
        i.crash = Some("time=2026-01-02T10:00:00Z\nexit=1\ncoop=host\n");
        // crash_age_secs stays None: the file pass could not age it (future mtime)
        let r = summarize(i);
        assert_eq!(r.outcome, "crashed");
        assert_eq!(r.crash_age_secs, None);
        assert_eq!(r.rejoin_seconds_left, None);
    }

    #[test]
    fn server_log_freshness_allows_the_startup_grace_only() {
        let t = |s: u64| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s);
        assert!(server_log_is_current(t(100), t(100)));
        assert!(server_log_is_current(t(200), t(100)));
        assert!(server_log_is_current(t(96), t(100)));
        assert!(!server_log_is_current(t(94), t(100)));
        assert!(!server_log_is_current(t(1), t(100_000)));
    }

    fn temp_paths(tag: &str) -> crate::rig::Paths {
        let base = std::env::temp_dir().join(format!("causeway-coop-{}-{tag}", std::process::id()));
        let play = base.join("play");
        std::fs::create_dir_all(play.join("coop-server")).unwrap();
        crate::rig::Paths {
            root: base.clone(),
            play: play.clone(),
            bin: base.join("bin"),
            src: base.join("src"),
            run: base.join("run"),
            options: base.join("options"),
            state: base.join("state"),
            exe: base.join("larp.exe"),
            log: play.join("play.log"),
            logs: play.join("logs"),
            found: true,
        }
    }

    fn write_at(path: &Path, text: &str, secs: u64) {
        std::fs::write(path, text).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_times(std::fs::FileTimes::new().set_modified(
            SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs),
        ))
        .unwrap();
    }

    #[test]
    fn files_joining_status_with_stale_server_log_is_a_join() {
        let paths = temp_paths("stale-host");
        let t0 = 1_700_000_000u64;
        write_at(&paths.play.join("coop-server").join("server.log"),
            "sixm-server on 127.0.0.1:30120\n#1 Hosty in; 1 players\nWARN old\n", t0);
        let status_p = paths.play.join("coop-status.txt");
        write_at(&status_p, "co-op: joining sixm-abcd once your game has loaded.", t0 + 86_400);
        let r = recap_for_mods(&paths, Some(""), false);
        assert!(r.exists);
        assert_eq!(r.mode, "join");
        assert_eq!(r.outcome, "waiting");
        assert_eq!(r.joins, 0);
        assert_eq!(r.server_lines, 0);
        assert_eq!(r.server_warns, 0);
        assert!(!r.server_listening);
        // when falls back to the joining status, not the stale log
        assert_eq!(r.when, stamp(modified(&status_p).unwrap()));
        let _ = std::fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn files_fresh_host_log_is_credited_and_server_log_alone_is_nothing() {
        let paths = temp_paths("fresh-host");
        let t0 = 1_700_000_000u64;
        write_at(&paths.play.join("coop-server").join("server.log"),
            "sixm-server on 127.0.0.1:30120\n#1 Guest (cc22dd) in; 2 players\n", t0 + 600);
        write_at(&paths.play.join("coop-invite.txt"), "sixm-abcd-efgh-ijkl-mnop\n", t0);
        let r = recap_for_mods(&paths, Some(""), false);
        assert!(r.exists);
        assert_eq!(r.mode, "host");
        assert_eq!(r.joins, 1);
        assert!(r.server_listening);
        let _ = std::fs::remove_dir_all(&paths.root);

        let paths = temp_paths("server-only");
        write_at(&paths.play.join("coop-server").join("server.log"),
            "sixm-server on 127.0.0.1:30120\n#1 Guest in; 2 players\n", t0);
        let r = recap_for_mods(&paths, Some(""), false);
        assert!(!r.exists);
        assert_eq!(r.mode, "off");
        assert_eq!(r.outcome, "none");
        assert_eq!(r.joins, 0);
        let _ = std::fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn files_stale_crash_with_stale_server_log_keeps_crash_mode_only() {
        let paths = temp_paths("stale-crash");
        let t0 = 1_700_000_000u64;
        write_at(&paths.play.join("coop-server").join("server.log"),
            "sixm-server on 127.0.0.1:30120\n#1 Guest in; 2 players\n", t0);
        // the crash file is newer than the log: the log is stale for this session,
        // but the crash still owns mode and outcome
        write_at(&paths.play.join("coop-crash.txt"),
            "time=2026-01-02T10:00:00Z\nexit=1\ncoop=join\n", t0 + 86_400);
        let r = recap_for_mods(&paths, Some(""), false);
        assert!(r.exists);
        assert_eq!(r.mode, "join");
        assert_eq!(r.outcome, "crashed");
        assert_eq!(r.joins, 0);
        assert_eq!(r.server_lines, 0);
        let _ = std::fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn crash_parsing_survives_garbage() {
        let c = parse_crash("exit=abc\ncoop=sideways\ntime=\nnonsense\n");
        assert_eq!(c, CrashInfo::default());
        // a path-shaped time is not a time
        let c = parse_crash("time=C:\\Users\\someone\\now\nexit=3\n");
        assert_eq!(c.time, "");
        assert_eq!(c.exit_code, Some(3));
    }

    /// The pinned release as multiplayer.ps1 writes it (its $release line).
    fn script_release(text: &str) -> Option<String> {
        let line = text.lines().find(|l| l.contains("$release"))?;
        let rest = &line[line.find('\'')? + 1..];
        Some(rest[..rest.find('\'')?].to_owned())
    }

    /// A $modFiles hash as multiplayer.ps1 writes it ('name' = 'HASH').
    fn script_mod_hash(text: &str, name: &str) -> Option<String> {
        let needle = format!("'{name}' = '");
        let rest = &text[text.find(&needle)? + needle.len()..];
        Some(rest[..rest.find('\'')?].to_owned())
    }

    #[test]
    fn pinned_constants_match_multiplayer_script() {
        // the drift guard: bumping the pin in multiplayer.ps1 without these
        // constants (or vice versa) fails here, at build-test time
        assert_eq!(script_release(MULTIPLAYER_PS1).as_deref(), Some(SIXM_PINNED));
        assert!(script_mod_hash(MULTIPLAYER_PS1, "sixm.dll")
            .is_some_and(|h| h.eq_ignore_ascii_case(SIXM_DLL_SHA256)));
        assert!(script_mod_hash(MULTIPLAYER_PS1, "sixm_host.dll")
            .is_some_and(|h| h.eq_ignore_ascii_case(SIXM_HOST_DLL_SHA256)));
        for pin in [SIXM_DLL_SHA256, SIXM_HOST_DLL_SHA256] {
            assert_eq!(pin.len(), 64);
            assert!(pin.bytes().all(|b| b.is_ascii_hexdigit()));
        }
        let addon = crate::deps::manifest().into_iter().find(|dep| dep.id == "sixm").unwrap();
        assert!(addon.url.ends_with(&format!("/{SIXM_PINNED}/sixm-mod-p11.zip")));
        let archive = MULTIPLAYER_PS1.lines().find(|line| line.starts_with("$modZip = ")).unwrap();
        assert!(archive.contains(&addon.sha256.to_ascii_uppercase()));
        assert_eq!(script_release("no pin here"), None);
        assert_eq!(script_mod_hash("no pin here", "sixm.dll"), None);
    }

    #[test]
    fn sixm_status_decision_precedence() {
        use SixmFileCheck::*;
        use SixmInstallStatus as S;
        assert_eq!(sixm_status_from_checks(Match, Match), S::Pinned);
        assert_eq!(sixm_status_from_checks(Missing, Missing), S::Missing);
        assert_eq!(sixm_status_from_checks(Match, Missing), S::Missing);
        assert_eq!(sixm_status_from_checks(Missing, Match), S::Missing);
        assert_eq!(sixm_status_from_checks(Different, Match), S::OlderOrDifferent);
        assert_eq!(sixm_status_from_checks(Match, Different), S::OlderOrDifferent);
        // a differing file is surfaced even when the other one is absent
        assert_eq!(sixm_status_from_checks(Different, Missing), S::OlderOrDifferent);
        // unreadable claims nothing, whatever the other file says
        assert_eq!(sixm_status_from_checks(Unknown, Match), S::Unknown);
        assert_eq!(sixm_status_from_checks(Match, Unknown), S::Unknown);
        assert_eq!(sixm_status_from_checks(Unknown, Missing), S::Unknown);
        assert_eq!(sixm_status_from_checks(Unknown, Different), S::Unknown);
    }

    #[test]
    fn sixm_status_serializes_as_kebab_words_only() {
        let mut i = inputs();
        i.sixm_install_status = SixmInstallStatus::OlderOrDifferent;
        let r = summarize(i);
        assert_eq!(r.sixm_install_status, SixmInstallStatus::OlderOrDifferent);
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"sixmInstallStatus\":\"older-or-different\""), "{json}");
        assert!(!json.contains("sixm.dll"), "{json}");
    }

    fn synthetic_mods(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("causeway-sixm-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file_hash(path: &Path) -> String {
        crate::net::sha256_file(path, |_| {}, &|| false).unwrap()
    }

    #[test]
    fn sixm_status_from_synthetic_files() {
        let mods = synthetic_mods("files");
        // nothing downloaded yet
        assert_eq!(sixm_status_in(&mods, "a".repeat(64).as_str(), "b".repeat(64).as_str()), SixmInstallStatus::Missing);

        std::fs::write(mods.join("sixm.dll"), "synthetic sixm").unwrap();
        std::fs::write(mods.join("sixm_host.dll"), "synthetic host").unwrap();
        let sixm_pin = file_hash(&mods.join("sixm.dll"));
        let host_pin = file_hash(&mods.join("sixm_host.dll"));
        assert_eq!(sixm_status_in(&mods, &sixm_pin, &host_pin), SixmInstallStatus::Pinned);

        // one file changed under the same length: no longer pinned (fresh mtime rehashes)
        let t0 = 1_700_000_000u64;
        write_at(&mods.join("sixm_host.dll"), "synthetic HOST", t0 + 3600);
        assert_eq!(sixm_status_in(&mods, &sixm_pin, &host_pin), SixmInstallStatus::OlderOrDifferent);

        // the pinned host alone, client gone: not downloaded in full
        std::fs::remove_file(mods.join("sixm_host.dll")).ok();
        std::fs::write(mods.join("sixm_host.dll"), "synthetic host").unwrap();
        std::fs::remove_file(mods.join("sixm.dll")).unwrap();
        assert_eq!(sixm_status_in(&mods, &sixm_pin, &host_pin), SixmInstallStatus::Missing);

        // a directory where the DLL belongs cannot be checked
        std::fs::create_dir(mods.join("sixm.dll")).unwrap();
        assert_eq!(sixm_status_in(&mods, &sixm_pin, &host_pin), SixmInstallStatus::Unknown);
        let _ = std::fs::remove_dir_all(&mods);
    }

    #[test]
    fn sixm_hash_cache_keys_on_length_and_mtime() {
        let dir = synthetic_mods("cache");
        let path = dir.join("sixm.dll");
        let t0 = 1_700_000_000u64;
        let hash_of = |p: &Path| sha256_cached(p, &std::fs::metadata(p).unwrap()).unwrap();

        write_at(&path, "aaaa", t0);
        let first = hash_of(&path);
        // same length and mtime, different bytes: the cached digest is served, proving
        // the 4 s poll does not rehash when nothing stat-able changed
        write_at(&path, "bbbb", t0);
        assert_eq!(hash_of(&path), first);
        // a new mtime forces the rehash and sees the new bytes
        write_at(&path, "bbbb", t0 + 60);
        assert_ne!(hash_of(&path), first);
        assert_eq!(hash_of(&path), file_hash(&path));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_recap_reports_the_installed_sixm_state() {
        let paths = temp_paths("sixm-live");
        // no mods folder yet: missing, and the recap still works with no session files
        let r = recap_for_mods(&paths, Some(""), false);
        assert_eq!(r.sixm_install_status, SixmInstallStatus::Missing);
        assert!(!r.exists);

        let mods = paths.bin.join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("sixm.dll"), "synthetic").unwrap();
        std::fs::write(mods.join("sixm_host.dll"), "synthetic").unwrap();
        let r = recap_for_mods(&paths, Some(""), false);
        assert_eq!(r.sixm_install_status, SixmInstallStatus::OlderOrDifferent);
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"sixmInstallStatus\":\"older-or-different\""), "{json}");
        // no path, tag or hash leaves the recap: only the enum word
        assert!(!json.contains("sixm-live"), "{json}");
        assert!(!json.contains("sixm.dll"), "{json}");
        let _ = std::fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn mods_dir_resolution_mirrors_the_script() {
        let bin = std::env::temp_dir().join("causeway-test-bin");
        let custom = std::env::temp_dir().join("causeway-test-custom-mods");
        let other = std::env::temp_dir().join("causeway-test-other-mods");
        let none: Option<PathBuf> = None;
        // the snapshot value wins outright, quoted or not; empty means the default folder
        assert_eq!(resolve_mods_dir_from(&bin, Some(""), none.clone(), none.clone()), bin.join("mods"));
        assert_eq!(resolve_mods_dir_from(&bin, Some("   "), none.clone(), none.clone()), bin.join("mods"));
        assert_eq!(resolve_mods_dir_from(&bin, custom.to_str().unwrap().into(), Some(other.clone()), none.clone()), custom);
        assert_eq!(resolve_mods_dir_from(&bin, Some("relmods"), none.clone(), none.clone()), bin.join("relmods"));
        assert_eq!(resolve_mods_dir_from(&bin, Some("\"relmods\""), none.clone(), none.clone()), bin.join("relmods"));
        // no snapshot line: the script's env reads, LARP_MODS then LARP_MODS_DIR, then default
        assert_eq!(resolve_mods_dir_from(&bin, None, Some(custom.clone()), Some(other.clone())), custom);
        assert_eq!(resolve_mods_dir_from(&bin, None, none.clone(), Some(other.clone())), other);
        assert_eq!(resolve_mods_dir_from(&bin, None, Some(PathBuf::from("")), none.clone()), bin.join("mods"));
        assert_eq!(resolve_mods_dir_from(&bin, None, none.clone(), none), bin.join("mods"));
    }

    #[test]
    fn sixm_status_oversize_file_is_different_without_hashing() {
        let mods = synthetic_mods("oversize");
        let big = mods.join("sixm.dll");
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(SIXM_DLL_MAX_BYTES + 1).unwrap();
        drop(f);
        // host absent would alone read Missing; the oversize client reads Different,
        // and Different is the actionable verdict (no multi-MB read happened)
        assert_eq!(
            sixm_status_in(&mods, &"a".repeat(64), &"b".repeat(64)),
            SixmInstallStatus::OlderOrDifferent
        );
        let _ = std::fs::remove_dir_all(&mods);
    }

    #[test]
    fn files_recap_uses_the_relocated_mods_folder() {
        let paths = temp_paths("sixm-custom-mods");
        let custom = paths.root.join("elsewhere-mods");
        std::fs::create_dir_all(&custom).unwrap();
        std::fs::write(custom.join("sixm.dll"), "synthetic").unwrap();
        std::fs::write(custom.join("sixm_host.dll"), "synthetic").unwrap();
        // the relocated folder is the one hashed, and Raw sixm rides along
        let r = recap_for_mods(&paths, Some(custom.to_str().unwrap()), true);
        assert_eq!(r.sixm_install_status, SixmInstallStatus::OlderOrDifferent);
        assert!(r.sixm_ui_raw);
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"sixmUiRaw\":true"), "{json}");
        assert!(!json.contains("elsewhere-mods"), "{json}");
        // an explicit empty override goes back to the default folder (nothing there)
        let r = recap_for_mods(&paths, Some(""), false);
        assert_eq!(r.sixm_install_status, SixmInstallStatus::Missing);
        assert!(!r.sixm_ui_raw);
        let _ = std::fs::remove_dir_all(&paths.root);
    }
}