//! A plain-text report for support requests. The header is built only from
//! facts the launcher already knows and never includes configured paths. The
//! newest log tail has the home folder and /Users/<name> replaced before use.
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::Result;
use chrono::Utc;

use super::config::Selection;
use super::{Desktop, Overview};

const LOG_LIMIT: u64 = 64 * 1024;
const LOG_LINES: usize = 80;

pub(super) fn file_name() -> String {
    format!(
        "causeway-support-{}.txt",
        Utc::now().format("%Y%m%d-%H%M%S")
    )
}

fn selection_name(selection: Selection) -> &'static str {
    match selection {
        Selection::Game => "game folder",
        Selection::Package => "Causeway folder",
        Selection::Wine => "Wine or CrossOver",
        Selection::Prefix => "Wine prefix",
    }
}

pub(super) fn redact_home(text: &str, home: Option<&Path>) -> String {
    let mut out = text.to_owned();
    if let Some(home) = home.and_then(Path::to_str).filter(|home| !home.is_empty()) {
        let trimmed = home.trim_end_matches('/');
        if !trimmed.is_empty() {
            out = out.replace(trimmed, "~");
        }
    }
    let user = regex::Regex::new(r#"/Users/[^/\s"'<>]+"#).expect("static pattern");
    user.replace_all(&out, "/Users/<user>").into_owned()
}

fn newest_log(logs: &Path) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in std::fs::read_dir(logs).ok()?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("log") {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let time = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if best
            .as_ref()
            .is_none_or(|(best_time, _)| time >= *best_time)
        {
            best = Some((time, path));
        }
    }
    best.map(|(_, path)| path)
}

fn read_tail(path: &Path, home: Option<&Path>) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(LOG_LIMIT);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(LOG_LIMIT).read_to_end(&mut bytes)?;
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let clean = crate::model::strip_ansi(&raw).into_owned();
    let lines = clean.lines().collect::<Vec<_>>();
    let tail = lines[lines.len().saturating_sub(LOG_LINES)..].join("\n");
    Ok(redact_home(&tail, home))
}

fn compose(overview: &Overview, log_name: Option<&str>, log_tail: &str) -> String {
    let mut out = String::new();
    out.push_str("Causeway support report\n");
    out.push_str(&format!(
        "Made: {}\n\n",
        Utc::now().format("%Y-%m-%d %H:%M:%S UTC")
    ));
    out.push_str(&format!(
        "Launcher: Causeway {} ({})\n",
        overview.version, overview.architecture
    ));
    out.push_str("\nHardware:\n");
    for line in overview.hardware.report.lines() {
        out.push_str(&format!("  {line}\n"));
    }
    match &overview.hardware.limits {
        Some(limits) => out.push_str(&format!(
            "  Limits: GPU {} MiB, streaming {} MiB, {} workers\n",
            limits.card_mib, limits.stream_mib, limits.workers
        )),
        None => out.push_str("  Limits: layer defaults\n"),
    }

    out.push_str("\nCapabilities:\n");
    for (label, value) in [
        ("shared Mac home (LARP_APPLE_HOME)", overview.shared_home),
        ("profiles", overview.profiles_enabled),
        ("in-game settings", overview.f10_enabled),
        ("session history", overview.history_enabled),
        ("Rosetta", overview.rosetta),
        ("CrossOver", overview.crossover),
        ("D3DMetal", overview.options.d3d_metal),
        ("FSR in package", overview.fsr_available),
    ] {
        out.push_str(&format!(
            "  {label}: {}\n",
            if value { "yes" } else { "no" }
        ));
    }
    let backup = overview
        .backup_override
        .unwrap_or(overview.options.backup_before_play);
    let override_note = if overview.backup_override.is_some() {
        " (LARP_APPLE_BACKUP override)"
    } else {
        ""
    };
    out.push_str(&format!(
        "  save backup before Play: {}{override_note}\n",
        if backup { "on" } else { "off" }
    ));

    out.push_str("\nReadiness:\n");
    for location in &overview.locations {
        out.push_str(&format!(
            "  {}: {}\n",
            selection_name(location.kind()),
            if location.ready() {
                "ready"
            } else {
                "needs attention"
            }
        ));
    }

    let options = &overview.options;
    out.push_str("\nSettings:\n");
    out.push_str(&format!(
        "  console model: {}\n",
        if options.series_s {
            "Series S"
        } else {
            "Series X"
        }
    ));
    out.push_str(&format!(
        "  frame rate: {}\n",
        options
            .frame_rate
            .map_or_else(|| "in-game".to_owned(), |rate| format!("{rate} FPS"))
    ));
    out.push_str(&format!(
        "  resolution: {}\n",
        options.resolution.as_deref().unwrap_or("in-game")
    ));
    out.push_str(&format!(
        "  presentation limit: {}\n",
        options
            .present_max
            .map_or_else(|| "off".to_owned(), |width| format!("{width} lines"))
    ));
    out.push_str(&format!(
        "  borderless: {}\n",
        match options.borderless {
            Some(true) => "on",
            Some(false) => "off",
            None => "fullscreen",
        }
    ));
    out.push_str(&format!(
        "  ray tracing: {}\n",
        options.ray_tracing.as_deref().unwrap_or("in-game")
    ));
    out.push_str(&format!(
        "  shared GPU limits: {}\n",
        if options.shared_limits { "on" } else { "off" }
    ));

    out.push_str("\nLast log");
    match (log_name, log_tail.is_empty()) {
        (Some(name), false) => {
            out.push_str(&format!(" ({name}, last {LOG_LINES} lines max):\n"));
            for line in log_tail.lines() {
                out.push_str("  ");
                out.push_str(line);
                out.push('\n');
            }
        }
        (Some(name), true) => out.push_str(&format!(" ({name}): empty\n")),
        (None, _) => out.push_str(": none yet\n"),
    }
    out
}

fn report_with(desktop: &Desktop, home: Option<&Path>) -> Result<String> {
    let overview = desktop.overview()?;
    let newest = newest_log(&desktop.dirs.logs);
    let name = newest
        .as_ref()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned());
    let tail = match &newest {
        Some(path) => {
            read_tail(path, home).unwrap_or_else(|_| "The newest log could not be read.".to_owned())
        }
        None => String::new(),
    };
    Ok(compose(&overview, name.as_deref(), &tail))
}

pub(super) fn report(desktop: &Desktop) -> Result<String> {
    report_with(desktop, std::env::home_dir().as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macos::session::Session;
    use larp_core::config::MacDirs;
    use std::sync::Mutex;
    use tempfile::TempDir;

    fn desktop(home: &Path) -> Desktop {
        Desktop {
            dirs: MacDirs::new(home),
            session: Mutex::new(Session::default()),
        }
    }

    #[test]
    fn home_folders_are_replaced_before_a_log_tail_is_included() {
        let home = TempDir::new().unwrap();
        let desktop = desktop(home.path());
        std::fs::create_dir_all(&desktop.dirs.logs).unwrap();
        let private = home.path().display().to_string();
        std::fs::write(
            desktop.dirs.logs.join("play-20261220-120000.log"),
            format!(
                "INFO startup prefix={private}/Library/Application Support/Causeway/data\nERROR synthetic failure at {private}/save\nINFO other=/Users/someone/private\n"
            ),
        )
        .unwrap();
        let text = report_with(&desktop, Some(home.path())).unwrap();
        assert!(text.starts_with("Causeway support report\n"));
        assert!(text.contains("Causeway folder: needs attention"));
        assert!(text.contains("ERROR synthetic failure at ~/save"));
        assert!(text.contains("/Users/<user>/private"));
        assert!(!text.contains(&private));
        assert!(!text.contains("/Users/someone"));
        assert!(text.contains("play-20261220-120000.log"));

        // The real entry point works with the machine's home folder too.
        let live = report(&desktop).unwrap();
        assert!(live.starts_with("Causeway support report\n"));
        assert!(live.contains("Last log (play-20261220-120000.log"));
        assert!(!live.contains("/Users/someone"));
    }

    #[test]
    fn redaction_leaves_unrelated_log_text_alone() {
        assert_eq!(
            redact_home("plain line\nINFO path=/tmp/x\n", None),
            "plain line\nINFO path=/tmp/x\n"
        );
        assert_eq!(
            redact_home("at /Users/alice/Games and /Users/alice2/Other", None),
            "at /Users/<user>/Games and /Users/<user>/Other"
        );
        assert_eq!(
            redact_home("at /Users/alice/Games", Some(Path::new("/Users/alice"))),
            "at ~/Games"
        );
    }
}
