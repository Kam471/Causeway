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

/// The application id from the Discord developer portal. Empty = the feature does nothing.
pub const DISCORD_APP_ID: &str = "";

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const MAX_REPLY: usize = 64 * 1024;

static CONN: Mutex<Option<File>> = Mutex::new(None);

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

/// A mission name made safe for a status line: no control characters, 64 characters at most.
pub fn clean_mission(mission: &str) -> String {
    mission.chars().filter(|c| !c.is_control()).take(64).collect::<String>().trim().to_owned()
}

/// The SET_ACTIVITY command. `mission` None clears the status.
pub fn activity_json(pid: u32, mission: Option<&str>, nonce: &str) -> String {
    let activity = mission.map(|m| {
        let m = clean_mission(m);
        let mut a = json!({"details": "playing causeway"});
        if !m.is_empty() {
            a["state"] = json!(m);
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

fn connect() -> Result<File> {
    let mut last = None;
    for i in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{i}");
        match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(mut f) => {
                f.write_all(&frame(OP_HANDSHAKE, &handshake_json(DISCORD_APP_ID)))?;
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

fn send(conn: &mut Option<File>, mission: Option<&str>) -> Result<()> {
    if conn.is_none() {
        *conn = Some(connect()?);
    }
    let f = conn.as_mut().expect("just connected");
    let nonce = format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    f.write_all(&frame(OP_FRAME, &activity_json(std::process::id(), mission, &nonce)))?;
    // the answer must be read, or the pipe fills up
    read_frame(f)?;
    Ok(())
}

/// Sets (Some) or clears (None) the status. Ok(false) = did nothing (no application id).
pub fn set(mission: Option<&str>) -> Result<bool> {
    if DISCORD_APP_ID.is_empty() {
        return Ok(false);
    }
    let mut guard = CONN.lock().map_err(|_| anyhow::anyhow!("discord state is stuck"))?;
    // a pipe Discord closed (it was restarted) is dropped and opened once more
    if send(&mut guard, mission).is_err() {
        *guard = None;
        let r = send(&mut guard, mission);
        if r.is_err() {
            *guard = None;
        }
        r?;
    }
    Ok(true)
}

/// Is there a Discord application id in this build?
#[tauri::command]
pub fn discord_available() -> bool {
    !DISCORD_APP_ID.is_empty()
}

/// Shows "playing causeway" with the mission, or clears the status when `mission` is null.
/// A missing Discord is not an error the player needs: it answers false.
#[tauri::command(async)]
pub fn discord_status(mission: Option<String>, playing: bool) -> bool {
    let m = playing.then(|| mission.unwrap_or_default());
    set(m.as_deref()).unwrap_or(false)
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
    fn the_status_names_the_mission_and_clears() {
        let v: serde_json::Value = serde_json::from_str(&activity_json(7, Some("Car Service"), "n")).unwrap();
        assert_eq!(v["cmd"], "SET_ACTIVITY");
        assert_eq!(v["args"]["pid"], 7);
        assert_eq!(v["args"]["activity"]["details"], "playing causeway");
        assert_eq!(v["args"]["activity"]["state"], "Car Service");
        let v: serde_json::Value = serde_json::from_str(&activity_json(7, Some(""), "n")).unwrap();
        assert!(v["args"]["activity"].get("state").is_none());
        let v: serde_json::Value = serde_json::from_str(&activity_json(7, None, "n")).unwrap();
        assert!(v["args"]["activity"].is_null());
    }

    #[test]
    fn missions_are_cleaned() {
        assert_eq!(clean_mission("a\nb\u{7}c"), "abc");
        assert_eq!(clean_mission(&"x".repeat(100)).chars().count(), 64);
    }

    #[test]
    fn with_no_application_id_nothing_happens() {
        assert!(DISCORD_APP_ID.is_empty());
        assert!(!discord_available());
        assert_eq!(set(Some("x")).unwrap(), false);
        assert!(!discord_status(Some("x".into()), true));
    }
}
