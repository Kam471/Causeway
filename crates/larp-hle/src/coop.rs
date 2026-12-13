//! Co-op notices for the host: the launch script (`multiplayer.ps1`) that
//! hosts a sixm server for a friend names its log (`LARP_COOP_SERVER_LOG`)
//! and the status file the launcher shows (`LARP_COOP_STATUS_FILE`). A
//! thread reads the log's new lines once a second: the host's own player in
//! marks the session ready in the status file, a friend in or out is a
//! notice at the bottom of the screen ("Sam joined (2 players)", "Sam
//! left").
//!
//! `LARP_COOP_TOASTS` (on; `0`/`off` = the log is not read, as before).
//! Nothing runs when no server is hosted.

use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::Duration;

/// A player in or out, as sixm's server logs it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    /// `#3 Sam (ab12cd) in; 2 players build=190`.
    In { name: String, players: u32 },
    /// `#3 Sam out: left`; a connection taken over by the same player's new
    /// one (`#3 Sam old connection out: ...`) is not a player out.
    Out { name: String },
}

/// The player's number and name after the first `#<digits> ` in `head`.
fn named(head: &str) -> Option<&str> {
    let at = head.char_indices().find(|&(i, c)| c == '#' && head[i + 1..].starts_with(|d: char| d.is_ascii_digit()))?.0;
    let rest = &head[at + 1..];
    let digits = rest.find(|c: char| !c.is_ascii_digit())?;
    let name = rest[digits..].strip_prefix(' ')?.trim();
    (!name.is_empty()).then_some(name)
}

/// A line of the server's log, if it is a player in or out.
pub(crate) fn seen(line: &str) -> Option<Seen> {
    if let Some(i) = line.find(") in; ") {
        let head = &line[..i];
        let name = named(&head[..head.rfind(" (")?])?;
        let players = line[i + 6..].split(' ').next()?.parse().ok()?;
        return Some(Seen::In { name: name.to_owned(), players });
    }
    let i = line.find(" out: ")?;
    let head = &line[..i];
    if head.ends_with(" old connection") {
        return None;
    }
    Some(Seen::Out { name: named(head)?.to_owned() })
}

/// What the host sees for `seen`: the notice's line. `host`: the first
/// player in, the host's own (its game joins its own server first); its
/// own coming and going is no notice. Its first in is the session ready.
pub(crate) fn shown(seen: &Seen, host: &mut Option<String>) -> Option<String> {
    match seen {
        Seen::In { name, .. } if host.is_none() => {
            *host = Some(name.clone());
            None
        }
        Seen::In { name, .. } | Seen::Out { name } if host.as_deref() == Some(name.as_str()) => None,
        Seen::In { name, players } => Some(format!("{name} joined ({players} playing)")),
        Seen::Out { name } => Some(format!("{name} left")),
    }
}

/// Starts the log's reading when a server is hosted (`LARP_COOP_SERVER_LOG`).
pub fn start() {
    let Some(log) = std::env::var_os("LARP_COOP_SERVER_LOG").map(PathBuf::from) else { return };
    if !larp_core::switch_on("LARP_COOP_TOASTS") {
        return;
    }
    let status = std::env::var_os("LARP_COOP_STATUS_FILE").map(PathBuf::from);
    let _ = std::thread::Builder::new().name("larp co-op log".into()).spawn(move || {
        let mut at = 0u64;
        let mut rest = String::new();
        let mut host = None;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let Ok(mut f) = std::fs::File::open(&log) else { continue };
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            if len < at {
                at = 0;
            }
            let mut new = Vec::new();
            if f.seek(SeekFrom::Start(at)).is_err() || f.read_to_end(&mut new).is_err() {
                continue;
            }
            at += new.len() as u64;
            rest.push_str(&String::from_utf8_lossy(&new));
            let done = rest.rfind('\n').map_or(0, |i| i + 1);
            let lines: Vec<String> = rest[..done].lines().map(str::to_owned).collect();
            rest.drain(..done);
            for line in lines {
                let Some(seen) = seen(&line) else { continue };
                let was_ready = host.is_some();
                let notice = shown(&seen, &mut host);
                if !was_ready
                    && host.is_some()
                    && let Some(status) = &status
                {
                    let _ = std::fs::write(status, "co-op: hosting, ready. Your friend can join with your invite code now.\r\n");
                }
                if let Some(text) = notice {
                    larp_gpu::overlay::notice::show("co-op", &[&text], Some(Duration::from_secs(5)));
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_in_and_out_are_read_from_the_servers_lines() {
        assert_eq!(
            seen("12:00:01 1.2.3.4:5000: #3 Sam P (ab12cd) in; 2 players build=190"),
            Some(Seen::In { name: "Sam P".into(), players: 2 })
        );
        assert_eq!(seen("12:00:09 #3 Sam P out: left the game"), Some(Seen::Out { name: "Sam P".into() }));
        assert_eq!(seen("12:00:09 #3 Sam old connection out: replaced"), None);
        assert_eq!(seen("12:00:02 #3 respawned"), None);
        assert_eq!(seen("object 7 handed to #2 (#3 left)"), None);
    }

    #[test]
    fn the_hosts_own_join_is_ready_not_a_notice() {
        let mut host = None;
        assert_eq!(shown(&Seen::In { name: "Me".into(), players: 1 }, &mut host), None);
        assert_eq!(host.as_deref(), Some("Me"));
        assert_eq!(shown(&Seen::In { name: "Sam".into(), players: 2 }, &mut host).as_deref(), Some("Sam joined (2 playing)"));
        assert_eq!(shown(&Seen::Out { name: "Sam".into() }, &mut host).as_deref(), Some("Sam left"));
        assert_eq!(shown(&Seen::Out { name: "Me".into() }, &mut host), None);
        assert_eq!(shown(&Seen::In { name: "Me".into(), players: 1 }, &mut host), None);
    }
}
