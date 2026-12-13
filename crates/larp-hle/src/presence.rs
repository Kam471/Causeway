//! The title's rich presence ("playing as ..."), kept on this PC for the launcher.
//!
//! Before it sets its presence on `userpresence.xboxlive.com`, the title asks for
//! that request's token (`XUserGetTokenAndSignatureAsync`, `modules::xuser`), which
//! hands the layer the request's body, as for achievements (`crate::achievements`).
//! The body's `activity.richPresence` `id` and `params` are written to
//! `presence.json` beside the title's `settings.ini`, and logged once per change.
//! Nothing is sent anywhere: the token request still fails as before.

use std::sync::Mutex;

/// The file's name, beside `settings.ini`.
pub(crate) const FILE: &str = "presence.json";

/// The largest body read.
pub(crate) const MAX_BODY: usize = 16 << 10;

/// `LARP_PRESENCE` (on unless `0` or `off`): keep the title's rich presence.
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_PRESENCE"))
}

/// Whether a URL is the title's presence:
/// `https://userpresence.xboxlive.com/users/<user>/devices/current/titles/current`
/// (scheme and host in any case, an optional `:443`, no query or fragment).
pub(crate) fn is_endpoint(url: &str) -> bool {
    let Some(rest) = url.get(..8).filter(|s| s.eq_ignore_ascii_case("https://")).and_then(|_| url.get(8..)) else {
        return false;
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = authority.strip_suffix(":443").unwrap_or(authority);
    if !host.eq_ignore_ascii_case("userpresence.xboxlive.com") || path.contains(['?', '#']) {
        return false;
    }
    let parts: Vec<&str> = path.split('/').collect();
    matches!(parts.as_slice(), ["", "users", user, "devices", "current", "titles", "current"] if !user.is_empty())
}

/// A presence: its id and its parameters.
#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct Presence {
    pub id: String,
    pub params: Vec<String>,
}

/// The rich presence in a presence body, if it has one.
pub(crate) fn parse(body: &[u8]) -> Option<Presence> {
    use crate::achievements::Json;
    let json = crate::achievements::parse_json(std::str::from_utf8(body).ok()?)?;
    let rich = json.get("activity")?.get("richPresence")?;
    let Json::Str(id) = rich.get("id")? else { return None };
    let params = match rich.get("params") {
        Some(Json::Arr(items)) => items.iter().filter_map(|v| if let Json::Str(s) = v { Some(s.clone()) } else { None }).collect(),
        _ => Vec::new(),
    };
    Some(Presence { id: id.clone(), params })
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The file's text for `p`, set at `time` (seconds since 1970).
pub(crate) fn render(p: &Presence, time: u64) -> String {
    let params: Vec<String> = p.params.iter().map(|s| quote(s)).collect();
    format!("{{\"id\":{},\"params\":[{}],\"time\":{time}}}\n", quote(&p.id), params.join(","))
}

static LAST: Mutex<Option<Presence>> = Mutex::new(None);

/// A presence body ([`is_endpoint`] already checked): kept and logged when it changed.
pub(crate) fn noted(body: &[u8]) {
    let Some(p) = parse(body) else {
        tracing::debug!(body_size = body.len(), "presence: body not understood");
        return;
    };
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref() == Some(&p) {
            return;
        }
        *last = Some(p.clone());
    }
    tracing::info!("presence id={} params={:?}", p.id, p.params);
    let title = crate::runtime::title();
    if title.storage.as_os_str().is_empty() {
        return;
    }
    let path = title.storage.with_file_name(FILE);
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let tmp = path.with_extension("json.tmp");
    if let Err(e) = std::fs::write(&tmp, render(&p, time)).and_then(|()| std::fs::rename(&tmp, &path)) {
        tracing::warn!(path = %path.display(), "presence: not written: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_title_presence_url() {
        assert!(is_endpoint("https://userpresence.xboxlive.com/users/xuid(1)/devices/current/titles/current"));
        assert!(is_endpoint("HTTPS://UserPresence.xboxlive.com:443/users/me/devices/current/titles/current"));
        assert!(!is_endpoint("https://userpresence.xboxlive.com/users/x/devices/current/titles/current?x=1"));
        assert!(!is_endpoint("https://evil.example/userpresence.xboxlive.com/users/x/devices/current/titles/current"));
        assert!(!is_endpoint("https://userpresence.xboxlive.com/users//devices/current/titles/current"));
        assert!(!is_endpoint("http://userpresence.xboxlive.com/users/x/devices/current/titles/current"));
    }

    #[test]
    fn reads_id_and_params_and_writes_them_back() {
        let body = br#"{"id":"1","activity":{"richPresence":{"id":"PlayingAs","scid":"00000000-0000-0000-0000-000000000000","params":["Jason","Story \"x\""]}}}"#;
        let p = parse(body).expect("parsed");
        assert_eq!(p, Presence { id: "PlayingAs".into(), params: vec!["Jason".into(), "Story \"x\"".into()] });
        assert_eq!(render(&p, 7), "{\"id\":\"PlayingAs\",\"params\":[\"Jason\",\"Story \\\"x\\\"\"],\"time\":7}\n");
        assert!(parse(br#"{"activity":{}}"#).is_none());
        assert!(parse(b"not json").is_none());
    }
}
