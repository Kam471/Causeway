//! Opt-in Discord status ("playing causeway" and the mission) over Discord's local IPC pipe,
//! with a small hand-written client: the handshake frame, then SET_ACTIVITY frames, written to
//! `\\.\pipe\discord-ipc-N` with `std::fs::OpenOptions`. Nothing leaves the pc except through the
//! Discord app the player already runs. While `DISCORD_APP_ID` is empty nothing is opened or sent:
//! the owner has to create a Discord application and put its id here.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::sync::Mutex;

use anyhow::{Result, bail};
use serde_json::json;

/// The application id of the "causeway" app in the Discord developer portal.
pub const DISCORD_APP_ID: &str = "1581761074414358620";
/// The second app, named "Grand Theft Auto VI". Empty = not offered.
pub const DISCORD_APP_ID_GAME: &str = "1581761718328229910";

/// The client id for a "show as" choice; empty when that app does not exist.
pub fn app_id_for(show_as: &str) -> &'static str {
    if show_as == "game" { DISCORD_APP_ID_GAME } else { DISCORD_APP_ID }
}

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const MAX_REPLY: usize = 64 * 1024;

/// The open pipe and the client id it was opened for (a changed id means a reconnect).
static CONN: Mutex<Option<(String, File)>> = Mutex::new(None);

/// One IPC frame: opcode and length as little-endian u32, then the json.
pub fn frame(op: u32, json: &str) -> Vec<u8> {
    let body = json.as_bytes();
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    out
}

pub fn handshake_json(app_id: &str) -> String {
    json!({"v": 1, "client_id": app_id}).to_string()
}

/// A status text made safe: no control characters, `max` characters at most, and at most
/// `max * 2` UTF-8 bytes (Discord's text limit is 128 bytes, so CJK/emoji-heavy text fits too).
pub fn clean_text(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut chars = 0;
    for c in text.chars().filter(|c| !c.is_control()) {
        if chars >= max || out.len() + c.len_utf8() > max * 2 {
            break;
        }
        out.push(c);
        chars += 1;
    }
    out.trim().to_owned()
}

/// A mission name made safe for a status line: no control characters, 64 characters at most.
#[cfg(test)]
pub fn clean_mission(mission: &str) -> String {
    clean_text(mission, 64)
}

/// What the launcher wants shown. The launcher builds the lines; this side only cleans them.
#[derive(serde::Deserialize, Default, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct ActivityIn {
    pub details: String,
    pub state: String,
    /// unix seconds the game started, 0 = no timer
    pub start: u64,
    pub small_text: String,
    /// a static art key: seriesx, seriess, host, guest, jason, lucia; anything else is dropped
    pub small_image: String,
    /// "watching" for the launcher, anything else plays
    pub kind: String,
    /// status_display_type: 0 name, 1 state, 2 details
    pub display: u8,
    /// a random per-session id, never an invite or session code
    pub party_id: String,
    pub party_size: Option<[u32; 2]>,
}

/// The only small-image keys the Discord app has art for.
const SMALL_KEYS: [&str; 6] = ["seriesx", "seriess", "host", "guest", "jason", "lucia"];

/// The SET_ACTIVITY command. `activity` None clears the status.
pub fn activity_json(pid: u32, activity: Option<&ActivityIn>, nonce: &str) -> String {
    let activity = activity.map(|i| {
        let mut a = json!({"assets": {"large_image": "logo", "large_text": "causeway"}});
        let details = clean_text(&i.details, 64);
        let state = clean_text(&i.state, 64);
        let small = clean_text(&i.small_text, 64);
        if !details.is_empty() {
            a["details"] = json!(details);
        }
        if !state.is_empty() {
            a["state"] = json!(state);
        }
        if SMALL_KEYS.contains(&i.small_image.as_str()) {
            a["assets"]["small_image"] = json!(i.small_image);
            if !small.is_empty() {
                a["assets"]["small_text"] = json!(small);
            }
        }
        if i.kind == "watching" {
            a["type"] = json!(3);
        }
        if i.display <= 2 && i.display > 0 {
            a["status_display_type"] = json!(i.display);
        }
        let party_id = clean_text(&i.party_id, 64);
        if let Some([n, m]) = i.party_size {
            if !party_id.is_empty() && n >= 1 && m >= n && m <= 99 {
                a["party"] = json!({"id": party_id, "size": [n, m]});
            }
        }
        if i.start > 0 {
            a["timestamps"] = json!({"start": i.start});
        }
        a
    });
    json!({"cmd": "SET_ACTIVITY", "args": {"pid": pid, "activity": activity}, "nonce": nonce}).to_string()
}

fn read_frame(f: &mut File) -> Result<(u32, Vec<u8>)> {
    let mut head = [0u8; 8];
    f.read_exact(&mut head)?;
    let op = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    if len > MAX_REPLY {
        bail!("Discord sent too much");
    }
    let mut body = vec![0u8; len];
    f.read_exact(&mut body)?;
    Ok((op, body))
}

/// A handshake reply is ready only when it names READY and is not an ERROR frame.
pub fn reply_ready(reply: &str) -> bool {
    reply.contains("\"READY\"") && !reply_is_error(reply)
}

/// A reply frame that says Discord refused the command.
pub fn reply_is_error(reply: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(reply).ok().is_some_and(|v| v.get("evt").and_then(|e| e.as_str()) == Some("ERROR"))
}

fn connect(app_id: &str) -> Result<File> {
    let mut last: Option<String> = None;
    for i in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{i}");
        match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(mut f) => {
                let hello: Result<bool> = (|| {
                    f.write_all(&frame(OP_HANDSHAKE, &handshake_json(app_id)))?;
                    let (_, reply) = read_frame(&mut f)?;
                    Ok(reply_ready(&String::from_utf8_lossy(&reply)))
                })();
                match hello {
                    Ok(true) => return Ok(f),
                    Ok(false) => last = Some("handshake refused".to_owned()),
                    Err(e) => last = Some(e.to_string()),
                }
            }
            Err(e) => last = Some(e.to_string()),
        }
    }
    bail!("Discord is not running{}", last.map(|e| format!(" ({e})")).unwrap_or_default())
}

fn send(conn: &mut Option<(String, File)>, app_id: &str, activity: Option<&ActivityIn>) -> Result<()> {
    // another app name = another client id = a new connection
    if conn.as_ref().is_some_and(|(id, _)| id != app_id) {
        *conn = None;
    }
    if conn.is_none() {
        *conn = Some((app_id.to_owned(), connect(app_id)?));
    }
    let (_, f) = conn.as_mut().expect("just connected");
    let nonce = format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    f.write_all(&frame(OP_FRAME, &activity_json(std::process::id(), activity, &nonce)))?;
    // the answer must be read, or the pipe fills up; an ERROR means the status was not accepted
    let (_, reply) = read_frame(f)?;
    if reply_is_error(&String::from_utf8_lossy(&reply)) {
        bail!("Discord refused the status");
    }
    Ok(())
}

/// Sets (Some) or clears (None) the status for the app named by `show_as`.
/// Ok(false) = did nothing (that app has no id).
pub fn set(show_as: &str, activity: Option<&ActivityIn>) -> Result<bool> {
    let app_id = app_id_for(show_as);
    if app_id.is_empty() {
        return Ok(false);
    }
    let mut guard = CONN.lock().map_err(|_| anyhow::anyhow!("Discord state is stuck"))?;
    // nothing connected in this process: no status to clear, do not open Discord just for a clear
    if activity.is_none() && guard.is_none() {
        return Ok(true);
    }
    // a pipe Discord closed (it was restarted) is dropped and opened once more
    if send(&mut guard, app_id, activity).is_err() {
        *guard = None;
        let r = send(&mut guard, app_id, activity);
        if r.is_err() {
            *guard = None;
        }
        r?;
    }
    Ok(true)
}

/// Which apps this build has: [causeway, grand theft auto vi].
#[tauri::command]
pub fn discord_available() -> Vec<bool> {
    vec![!DISCORD_APP_ID.is_empty(), !DISCORD_APP_ID_GAME.is_empty()]
}

/// Shows the activity, or clears the status when `activity` is null. `show_as` is "causeway" or
/// "game". A missing Discord is not an error the player needs: it answers false.
#[tauri::command(async)]
pub fn discord_status(activity: Option<ActivityIn>, show_as: Option<String>) -> bool {
    let show_as = show_as.unwrap_or_default();
    set(&show_as, activity.as_ref()).unwrap_or(false)
}

/* ---- the character the game says the player is (future: the game layer writes presence.json) ---- */

/// What `play\data\7952987A\presence.json` says. Every field is null when unknown.
#[derive(serde::Serialize, Default, Debug, PartialEq)]
pub struct GamePresence {
    /// "jason" or "lucia"
    pub character: Option<String>,
    pub raw_id: Option<String>,
    pub params: Option<Vec<String>>,
    pub time: Option<u64>,
}

/// A presence file older than this is ignored.
const PRESENCE_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(600);

fn key_of<'a>(v: &'a serde_json::Value, names: &[&str]) -> Option<&'a serde_json::Value> {
    let obj = v.as_object()?;
    names.iter().find_map(|n| obj.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v))
}

fn text_of(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// "jason" or "lucia", whichever a string names first, ignoring case.
fn character_in(text: &str) -> Option<&'static str> {
    let low = text.to_lowercase();
    match (low.find("jason"), low.find("lucia")) {
        (Some(a), Some(b)) => Some(if a < b { "jason" } else { "lucia" }),
        (Some(_), None) => Some("jason"),
        (None, Some(_)) => Some("lucia"),
        _ => None,
    }
}

/// Reads a presence file of any shape: an object with an id and params, or only a string. Garbage gives
/// all nulls. `time` is unix seconds (a millisecond value is divided down).
pub fn parse_presence(text: &str) -> GamePresence {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return GamePresence::default() };
    let raw_id = match &v {
        serde_json::Value::String(s) => Some(s.clone()),
        _ => key_of(&v, &["id", "presence_id", "presenceId", "presence", "name", "state"]).and_then(text_of),
    };
    let params = key_of(&v, &["params", "parameters", "args"]).and_then(|p| match p {
        serde_json::Value::Array(a) => Some(a.iter().filter_map(text_of).collect::<Vec<_>>()),
        serde_json::Value::Object(o) => Some(o.values().filter_map(text_of).collect()),
        serde_json::Value::String(s) => Some(vec![s.clone()]),
        _ => None,
    });
    let time = key_of(&v, &["time", "timestamp", "updated", "ts"]).and_then(|t| t.as_u64()).map(|t| if t > 100_000_000_000 { t / 1000 } else { t });
    let character = raw_id
        .iter()
        .map(String::as_str)
        .chain(params.iter().flatten().map(String::as_str))
        .find_map(character_in)
        .map(str::to_owned);
    GamePresence { character, raw_id, params, time }
}

/// The presence to report: nothing while the game is not running, the file is missing or it is
/// older than ten minutes.
pub fn presence_for(text: Option<&str>, age: Option<std::time::Duration>, running: bool) -> GamePresence {
    match (text, age) {
        (Some(t), Some(a)) if running && a <= PRESENCE_MAX_AGE => parse_presence(t),
        _ => GamePresence::default(),
    }
}

#[tauri::command(async)]
pub fn game_presence(app: tauri::State<'_, crate::App>) -> GamePresence {
    let path = crate::rig::saves_dir(&app.paths).join("7952987A").join("presence.json");
    let age = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    let text = std::fs::read_to_string(&path).ok();
    presence_for(text.as_deref(), age, crate::rig::game_running())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_opcode_length_json() {
        let f = frame(1, "{}");
        assert_eq!(f, vec![1, 0, 0, 0, 2, 0, 0, 0, b'{', b'}']);
        assert_eq!(&frame(0, &handshake_json("123"))[..4], &[0, 0, 0, 0]);
        assert!(handshake_json("123").contains("\"client_id\":\"123\""));
    }

    #[test]
    fn the_status_carries_the_lines_and_clears() {
        let i = ActivityIn { details: "Car Service".into(), state: "40% of the story".into(), start: 1700000000, small_text: "series x".into(), small_image: "seriesx".into(), display: 2, party_id: "6f1c0a52-0b7e-4c1e-9a43-1d2f3e4a5b6c".into(), party_size: Some([2, 3]), ..Default::default() };
        let v: serde_json::Value = serde_json::from_str(&activity_json(7, Some(&i), "n")).unwrap();
        assert_eq!(v["cmd"], "SET_ACTIVITY");
        assert_eq!(v["args"]["pid"], 7);
        let a = &v["args"]["activity"];
        assert_eq!(a["details"], "Car Service");
        assert_eq!(a["state"], "40% of the story");
        assert_eq!(a["timestamps"]["start"], 1700000000u64);
        assert_eq!(a["assets"]["large_image"], "logo");
        assert_eq!(a["assets"]["large_text"], "causeway");
        assert_eq!(a["assets"]["small_text"], "series x");
        assert_eq!(a["assets"]["small_image"], "seriesx");
        assert_eq!(a["status_display_type"], 2);
        assert_eq!(a["party"]["size"][1], 3);
        assert!(a.get("type").is_none());
        let w = ActivityIn { kind: "watching".into(), small_image: "https://x/y.png".into(), party_size: Some([3, 2]), ..Default::default() };
        let v: serde_json::Value = serde_json::from_str(&activity_json(7, Some(&w), "n")).unwrap();
        assert_eq!(v["args"]["activity"]["type"], 3);
        assert!(v["args"]["activity"]["assets"].get("small_image").is_none());
        assert!(v["args"]["activity"].get("party").is_none());
        let v: serde_json::Value = serde_json::from_str(&activity_json(7, Some(&ActivityIn::default()), "n")).unwrap();
        assert!(v["args"]["activity"].get("state").is_none());
        assert!(v["args"]["activity"].get("timestamps").is_none());
        let v: serde_json::Value = serde_json::from_str(&activity_json(7, None, "n")).unwrap();
        assert!(v["args"]["activity"].is_null());
    }

    #[test]
    fn texts_are_cleaned_and_capped() {
        assert_eq!(clean_mission("a\nb\u{7}c"), "abc");
        assert_eq!(clean_mission(&"x".repeat(100)).chars().count(), 64);
        let i = ActivityIn { state: "y".repeat(200), ..Default::default() };
        let v: serde_json::Value = serde_json::from_str(&activity_json(1, Some(&i), "n")).unwrap();
        assert_eq!(v["args"]["activity"]["state"].as_str().unwrap().chars().count(), 64);
    }

    #[test]
    fn app_ids_follow_the_choice() {
        assert_eq!(app_id_for("causeway"), "1581761074414358620");
        assert_eq!(app_id_for(""), DISCORD_APP_ID);
        assert_eq!(app_id_for("game"), "1581761718328229910");
        assert_eq!(discord_available(), vec![true, !DISCORD_APP_ID_GAME.is_empty()]);
    }

    #[test]
    fn an_app_without_an_id_does_nothing() {
        if DISCORD_APP_ID_GAME.is_empty() {
            assert_eq!(set("game", Some(&ActivityIn::default())).unwrap(), false);
            assert!(!discord_status(None, Some("game".into())));
        }
    }

    #[test]
    fn presence_names_the_character() {
        use std::time::Duration;
        let by_id = parse_presence(r#"{"id": "PlayingAsLucia", "time": 1700000000}"#);
        assert_eq!(by_id.character.as_deref(), Some("lucia"));
        assert_eq!(by_id.raw_id.as_deref(), Some("PlayingAsLucia"));
        assert_eq!(by_id.time, Some(1700000000));
        let by_params = parse_presence(r#"{"presence": "free_roam", "params": ["Lucia", "Vice City"], "timestamp": 1700000000000}"#);
        assert_eq!(by_params.character.as_deref(), Some("lucia"));
        assert_eq!(by_params.params, Some(vec!["Lucia".to_owned(), "Vice City".to_owned()]));
        assert_eq!(by_params.time, Some(1700000000));
        assert_eq!(parse_presence(r#""in_jason_mission""#).character.as_deref(), Some("jason"));
        assert_eq!(parse_presence(r#"{"id": "x", "params": {"who": "JASON"}}"#).character.as_deref(), Some("jason"));
        assert_eq!(parse_presence(r#"{"id": "Menu", "params": []}"#).character, None);
        // garbage and odd shapes give nulls, never a panic
        for bad in ["", "not json", "{", "[1,2", "null", "42", r#"{"id": 5, "params": 7}"#] {
            let g = parse_presence(bad);
            assert_eq!(g.character, None, "{bad}");
        }
        assert_eq!(parse_presence("not json"), GamePresence::default());
        // missing file, stale file, game not running
        let ok = Some(r#"{"id": "PlayingAsLucia"}"#);
        assert_eq!(presence_for(None, None, true), GamePresence::default());
        assert_eq!(presence_for(ok, Some(Duration::from_secs(30)), true).character.as_deref(), Some("lucia"));
        assert_eq!(presence_for(ok, Some(Duration::from_secs(601)), true), GamePresence::default());
        assert_eq!(presence_for(ok, Some(Duration::from_secs(30)), false), GamePresence::default());
    }
}

#[cfg(test)]
mod rpc_reply_tests {
    use super::*;

    #[test]
    fn ready_and_error_replies_are_told_apart() {
        assert!(reply_ready(r#"{"cmd":"DISPATCH","evt":"READY","data":{"v":1}}"#));
        assert!(!reply_ready(r#"{"cmd":"SET_ACTIVITY","evt":"ERROR","data":{"code":4000}}"#));
        assert!(reply_is_error(r#"{"cmd":"SET_ACTIVITY","evt":"ERROR","data":{"code":4000}}"#));
        assert!(!reply_is_error(r#"{"cmd":"SET_ACTIVITY","evt":null,"data":{}}"#));
    }

    #[test]
    fn clean_text_respects_characters_and_discord_byte_limit() {
        assert_eq!(clean_text("  hi\u{7}there ", 64), "hithere");
        let wide = clean_text(&"\u{6f22}".repeat(100), 64);
        assert_eq!(wide.chars().count(), 42);
        assert!(wide.len() <= 128);
        let emoji = clean_text(&"\u{1f600}".repeat(100), 64);
        assert!(emoji.len() <= 128);
    }
}
