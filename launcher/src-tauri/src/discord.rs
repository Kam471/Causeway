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

/// A status text made safe: no control characters, `max` characters at most.
pub fn clean_text(text: &str, max: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_owned()
}

/// A mission name made safe for a status line: no control characters, 64 characters at most.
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
}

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
        if !small.is_empty() {
            a["assets"]["small_image"] = json!("logo");
            a["assets"]["small_text"] = json!(small);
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
        bail!("discord sent too much");
    }
    let mut body = vec![0u8; len];
    f.read_exact(&mut body)?;
    Ok((op, body))
}

fn connect(app_id: &str) -> Result<File> {
    let mut last = None;
    for i in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{i}");
        match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(mut f) => {
                f.write_all(&frame(OP_HANDSHAKE, &handshake_json(app_id)))?;
                let (_, reply) = read_frame(&mut f)?;
                if !String::from_utf8_lossy(&reply).contains("\"READY\"") {
                    bail!("discord did not accept the handshake");
                }
                return Ok(f);
            }
            Err(e) => last = Some(e),
        }
    }
    bail!("discord is not running{}", last.map(|e| format!(" ({e})")).unwrap_or_default())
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
    // the answer must be read, or the pipe fills up
    read_frame(f)?;
    Ok(())
}

/// Sets (Some) or clears (None) the status for the app named by `show_as`.
/// Ok(false) = did nothing (that app has no id).
pub fn set(show_as: &str, activity: Option<&ActivityIn>) -> Result<bool> {
    let app_id = app_id_for(show_as);
    if app_id.is_empty() {
        return Ok(false);
    }
    let mut guard = CONN.lock().map_err(|_| anyhow::anyhow!("discord state is stuck"))?;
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
        let i = ActivityIn { details: "Car Service".into(), state: "40% of the story".into(), start: 1700000000, small_text: "build ab-1231".into() };
        let v: serde_json::Value = serde_json::from_str(&activity_json(7, Some(&i), "n")).unwrap();
        assert_eq!(v["cmd"], "SET_ACTIVITY");
        assert_eq!(v["args"]["pid"], 7);
        let a = &v["args"]["activity"];
        assert_eq!(a["details"], "Car Service");
        assert_eq!(a["state"], "40% of the story");
        assert_eq!(a["timestamps"]["start"], 1700000000u64);
        assert_eq!(a["assets"]["large_image"], "logo");
        assert_eq!(a["assets"]["large_text"], "causeway");
        assert_eq!(a["assets"]["small_text"], "build ab-1231");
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
}
