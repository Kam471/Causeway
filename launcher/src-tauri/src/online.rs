//! Friends, presence and co-op invites through causeway-online (a small Cloudflare worker the
//! owner runs). Off until the player turns it on. No accounts: on first use this makes a random
//! 128-bit id and a 256-bit secret, keeps them in %APPDATA%\causeway\online.json (the secret
//! sealed with Windows DPAPI for this user). The server stores only sha256(secret); each call
//! sends the id and secret in the Authorization header, over https.
//! The calls go from here, not from the webview, so the page's CSP keeps connect-src to ipc only.

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The worker's address. The deploy step fills in the subdomain; CAUSEWAY_ONLINE_URL overrides it
/// (http only for localhost, for `wrangler dev`).
pub const BASE_URL: &str = "https://causeway-online.causeway-online.workers.dev";

/// one reader or writer of online.json at a time
static FILE: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize, Default, Clone)]
struct Stored {
    enabled: bool,
    nick: String,
    /// 32 hex chars, empty until registered
    id: String,
    /// the secret, DPAPI-sealed and hex encoded ("dpapi:...") or plain hex off Windows
    secret: String,
    code: String,
}

/// What the friends page shows about this pc. The id and secret never leave Rust.
#[derive(Serialize)]
pub struct OnlineView {
    enabled: bool,
    nick: String,
    code: String,
    /// false while the server address is still the placeholder
    configured: bool,
}

/// The heartbeat fields (PUT /v1/me). Only these go out; the worker checks every one again.
#[derive(Serialize, Deserialize, Default)]
pub struct Me {
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    story_percent: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mission: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    achievements_unlocked: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gamerscore: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    causeway_build: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    game_build: Option<String>,
    /// empty string clears it
    #[serde(skip_serializing_if = "Option::is_none")]
    coop_invite: Option<String>,
}

fn store_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("causeway").join("online.json")
}

fn load() -> Stored {
    fs::read(store_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(s: &Stored) -> Result<()> {
    let path = store_path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("Making {}", dir.display()))?;
    }
    let tmp = path.with_extension("json.part");
    fs::write(&tmp, serde_json::to_vec_pretty(s)?).with_context(|| format!("Writing {}", tmp.display()))?;
    fs::rename(&tmp, &path).with_context(|| format!("Writing {}", path.display()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

fn sha256_hex(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

/* ---- randomness and the sealed secret ---- */

#[cfg(windows)]
fn random(buf: &mut [u8]) -> Result<()> {
    use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    let status = unsafe { BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.0 < 0 {
        bail!("Windows gave no random bytes");
    }
    Ok(())
}

#[cfg(not(windows))]
fn random(buf: &mut [u8]) -> Result<()> {
    fs::File::open("/dev/urandom")?.read_exact(buf)?;
    Ok(())
}

#[cfg(windows)]
fn seal(secret: &str) -> Result<String> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData};
    let mut data = secret.as_bytes().to_vec();
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_mut_ptr() };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    unsafe {
        CryptProtectData(&input, windows::core::w!("causeway online"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            .context("Sealing the secret")?;
        let sealed = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
        Ok(format!("dpapi:{}", hex(&sealed)))
    }
}

#[cfg(windows)]
fn unseal(stored: &str) -> Result<String> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData};
    let Some(sealed) = stored.strip_prefix("dpapi:") else {
        return Ok(stored.to_owned());
    };
    let mut data = unhex(sealed).ok_or_else(|| anyhow!("online.json is damaged"))?;
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_mut_ptr() };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    unsafe {
        CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            .context("The secret belongs to another Windows user")?;
        let plain = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
        String::from_utf8(plain).map_err(|_| anyhow!("online.json is damaged"))
    }
}

#[cfg(not(windows))]
fn seal(secret: &str) -> Result<String> {
    Ok(secret.to_owned())
}

#[cfg(not(windows))]
fn unseal(stored: &str) -> Result<String> {
    Ok(stored.to_owned())
}

/* ---- http ---- */

/// The server address: CAUSEWAY_ONLINE_URL if set, else BASE_URL. https, or http on localhost.
fn base_url() -> Result<String> {
    let url = std::env::var("CAUSEWAY_ONLINE_URL").ok().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| BASE_URL.to_owned());
    check_url(&url)
}

fn check_url(url: &str) -> Result<String> {
    let url = url.trim().trim_end_matches('/');
    if url.contains('<') {
        bail!("The friends server is not set up yet");
    }
    let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"]
        .iter()
        .any(|p| url.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with(':') || rest.starts_with('/')));
    if !url.starts_with("https://") && !local {
        bail!("The friends server address must be https");
    }
    Ok(url.to_owned())
}

fn configured() -> bool {
    base_url().is_ok()
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(crate::net::USER_AGENT)
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .redirects(0)
        .build()
}

/// The error a non-2xx answer becomes: the worker's own words when it sent some.
fn status_error(code: u16, r: ureq::Response) -> anyhow::Error {
    let mut buf = Vec::new();
    let _ = r.into_reader().take(1 << 16).read_to_end(&mut buf);
    let msg = serde_json::from_slice::<serde_json::Value>(&buf).ok().and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned));
    match (code, msg) {
        (_, Some(m)) => anyhow!("{}", m.chars().take(120).collect::<String>()),
        (429, None) => anyhow!("Too many changes, wait a minute"),
        (code, None) => anyhow!("The friends server answered {code}"),
    }
}

fn answer(resp: std::result::Result<ureq::Response, ureq::Error>) -> Result<ureq::Response> {
    match resp {
        Ok(r) => Ok(r),
        Err(ureq::Error::Status(code, r)) => Err(status_error(code, r)),
        Err(ureq::Error::Transport(_)) => Err(anyhow!("No connection to the friends server")),
    }
}

fn read_json(r: ureq::Response) -> Result<serde_json::Value> {
    let mut buf = Vec::new();
    r.into_reader().take(1 << 20).read_to_end(&mut buf).context("Reading the answer")?;
    if buf.is_empty() {
        return Ok(serde_json::Value::Null);
    }
    serde_json::from_slice(&buf).context("The answer is not JSON")
}

/// One call to the worker. `auth` is (id, secret). Answers are json, at most 1 MB.
fn call(method: &str, path: &str, auth: Option<(&str, &str)>, body: Option<String>) -> Result<serde_json::Value> {
    let url = format!("{}{path}", base_url()?);
    let mut req = agent().request(method, &url).set("Accept", "application/json");
    if let Some((id, secret)) = auth {
        req = req.set("Authorization", &format!("Bearer {id}:{secret}"));
    }
    let resp = match body {
        Some(b) => req.set("Content-Type", "application/json").send_string(&b),
        None => req.call(),
    };
    read_json(answer(resp)?)
}

/// a slower agent for the save zips (up to 8 MB each way)
fn bulk_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(crate::net::USER_AGENT)
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(180))
        .redirects(0)
        .build()
}

/// POSTs a zip; the answer is json.
fn post_zip(path: &str, auth: (&str, &str), zip: &[u8]) -> Result<serde_json::Value> {
    let url = format!("{}{path}", base_url()?);
    let resp = bulk_agent()
        .post(&url)
        .set("Accept", "application/json")
        .set("Authorization", &format!("Bearer {}:{}", auth.0, auth.1))
        .set("Content-Type", "application/zip")
        .send_bytes(zip);
    read_json(answer(resp)?)
}

/// GETs bytes, at most `max`.
fn get_bytes(path: &str, auth: (&str, &str), max: usize) -> Result<Vec<u8>> {
    let url = format!("{}{path}", base_url()?);
    let resp = bulk_agent().get(&url).set("Authorization", &format!("Bearer {}:{}", auth.0, auth.1)).call();
    let mut buf = Vec::new();
    answer(resp)?.into_reader().take(max as u64 + 1).read_to_end(&mut buf).context("Downloading the save")?;
    if buf.len() > max {
        bail!("The save is over 8 MB");
    }
    Ok(buf)
}

/// The stored id and the plain secret, or an error when online is off.
fn creds(s: &Stored) -> Result<(String, String)> {
    if !s.enabled || s.id.is_empty() {
        bail!("Friends are off");
    }
    Ok((s.id.clone(), unseal(&s.secret)?))
}

fn view(s: &Stored) -> OnlineView {
    OnlineView { enabled: s.enabled, nick: s.nick.clone(), code: s.code.clone(), configured: configured() }
}

fn clean_nick(nick: &str) -> Result<String> {
    let n = nick.trim();
    let ok = (1..=24).contains(&n.chars().count())
        && n.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '.' | '-' | '\''));
    if !ok {
        bail!("Nickname: 1 to 24 letters, digits, spaces or _ . - '");
    }
    Ok(n.to_owned())
}

fn clean_code(code: &str) -> Result<String> {
    let c: String = code.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_uppercase();
    let ok = c.len() == 8 && c.chars().all(|ch| "23456789ABCDEFGHJKLMNPQRSTUVWXYZ".contains(ch));
    if !ok {
        bail!("A friend code is 8 letters and digits");
    }
    Ok(c)
}

/* ---- commands ---- */

type Reply<T> = std::result::Result<T, String>;

fn reply<T>(r: Result<T>) -> Reply<T> {
    r.map_err(|e| format!("{e:#}"))
}

#[tauri::command(async)]
pub fn online_state() -> OnlineView {
    let _g = FILE.lock().unwrap();
    view(&load())
}

/// Turns friends on: makes the id and secret the first time and registers them.
#[tauri::command(async)]
pub fn online_enable(nick: String) -> Reply<OnlineView> {
    reply((|| -> Result<_> {
        let _g = FILE.lock().unwrap();
        let nick = clean_nick(&nick)?;
        let mut s = load();
        let mut tries = 0;
        let (answer, secret) = loop {
            if s.id.is_empty() {
                let mut id = [0u8; 16];
                let mut secret = [0u8; 32];
                random(&mut id)?;
                random(&mut secret)?;
                s.id = hex(&id);
                s.secret = seal(&hex(&secret))?;
                s.code.clear();
            }
            let secret = unseal(&s.secret)?;
            // registering again with the same id and secret is fine (a lost answer, a new server)
            let body = serde_json::json!({ "id": s.id, "secret_hash": sha256_hex(&secret), "nick": nick });
            match call("POST", "/v1/register", None, Some(body.to_string())) {
                // the id or its friend code is someone else's: make a new id, once
                Err(e) if e.to_string().contains("taken") && tries == 0 => {
                    tries += 1;
                    s.id.clear();
                    s.secret.clear();
                }
                other => break (other?, secret),
            }
        };
        s.code = answer.get("code").and_then(|c| c.as_str()).unwrap_or_default().to_owned();
        s.nick = nick.clone();
        s.enabled = true;
        save(&s)?;
        // the register keeps the first nick: send this one too
        let _ = call("PUT", "/v1/me", Some((s.id.as_str(), secret.as_str())), Some(serde_json::json!({ "nick": nick }).to_string()));
        Ok(view(&s))
    })())
}

/// Turns friends off. `erase` also deletes everything on the server and the local id.
#[tauri::command(async)]
pub fn online_disable(erase: bool) -> Reply<OnlineView> {
    reply((|| -> Result<_> {
        let _g = FILE.lock().unwrap();
        let mut s = load();
        if erase && !s.id.is_empty() {
            let secret = unseal(&s.secret)?;
            call("DELETE", "/v1/me", Some((s.id.as_str(), secret.as_str())), None)?;
            s = Stored::default();
        } else if s.enabled {
            if let Ok((id, secret)) = creds(&s) {
                let _ = call("PUT", "/v1/me", Some((id.as_str(), secret.as_str())), Some(r#"{"status":"offline","coop_invite":""}"#.to_owned()));
            }
            s.enabled = false;
        }
        save(&s)?;
        Ok(view(&s))
    })())
}

#[tauri::command(async)]
pub fn online_set_nick(nick: String) -> Reply<OnlineView> {
    reply((|| -> Result<_> {
        let _g = FILE.lock().unwrap();
        let nick = clean_nick(&nick)?;
        let mut s = load();
        let (id, secret) = creds(&s)?;
        call("PUT", "/v1/me", Some((id.as_str(), secret.as_str())), Some(serde_json::json!({ "nick": nick }).to_string()))?;
        s.nick = nick;
        save(&s)?;
        Ok(view(&s))
    })())
}

#[tauri::command(async)]
pub fn online_heartbeat(me: Me) -> Reply<serde_json::Value> {
    reply((|| -> Result<_> {
        let s = {
            let _g = FILE.lock().unwrap();
            load()
        };
        let (id, secret) = creds(&s)?;
        // the reply may carry a `friends` summary (newer worker); an old worker's {"ok":true} is passed on as is
        call("PUT", "/v1/me", Some((id.as_str(), secret.as_str())), Some(serde_json::to_string(&me)?))
    })())
}

#[tauri::command(async)]
pub fn online_friends() -> Reply<serde_json::Value> {
    reply((|| -> Result<_> {
        let s = {
            let _g = FILE.lock().unwrap();
            load()
        };
        let (id, secret) = creds(&s)?;
        call("GET", "/v1/friends", Some((id.as_str(), secret.as_str())), None)
    })())
}

/// "request", "accept" or "remove" a friend code
#[tauri::command(async)]
pub fn online_friend(action: String, code: String) -> Reply<serde_json::Value> {
    reply((|| -> Result<_> {
        let s = {
            let _g = FILE.lock().unwrap();
            load()
        };
        let (id, secret) = creds(&s)?;
        let code = clean_code(&code)?;
        let auth = Some((id.as_str(), secret.as_str()));
        match action.as_str() {
            "request" => call("POST", "/v1/friends/request", auth, Some(serde_json::json!({ "code": code }).to_string())),
            "accept" => call("POST", "/v1/friends/accept", auth, Some(serde_json::json!({ "code": code }).to_string())),
            "remove" => call("DELETE", &format!("/v1/friends/{code}"), auth, None),
            _ => bail!("Unknown action"),
        }
    })())
}

/// Story progress for the heartbeat: the save slot with the most percent in play\data.
/// Reads only the current saves, not the backups (saves_info walks those too).
#[derive(Serialize)]
pub(crate) struct Story {
    percent: u32,
    mission: String,
}

#[tauri::command(async)]
pub(crate) fn online_story(app: tauri::State<'_, crate::App>) -> Option<Story> {
    let slots = crate::rig::save_slots(&crate::rig::saves_dir(&app.paths));
    slots.into_iter().max_by_key(|s| s.percent).map(|s| Story { percent: s.percent.min(100), mission: s.mission })
}

/* ---- story saves sent between friends (saveshare.rs packs and puts them in) ---- */

/// what "send my save" would send: the story slot that changed last
#[tauri::command(async)]
pub(crate) fn online_save_preview(app: tauri::State<'_, crate::App>) -> Option<crate::saveshare::Preview> {
    crate::saveshare::preview(&crate::rig::saves_dir(&app.paths))
}

/// percent-encodes a query value (everything but letters, digits and - _ . ~)
fn query_value(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn clean_save_id(id: &str) -> Result<String> {
    let id = id.trim().to_ascii_lowercase();
    if id.len() != 32 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("That is not a save ID");
    }
    Ok(id)
}

/// Sends the newest story slot to a friend (by code).
#[tauri::command(async)]
pub(crate) fn online_save_send(app: tauri::State<'_, crate::App>, code: String) -> Reply<serde_json::Value> {
    reply((|| -> Result<_> {
        if crate::rig::game_running() {
            bail!("Close the game first");
        }
        let s = {
            let _g = FILE.lock().unwrap();
            load()
        };
        let (id, secret) = creds(&s)?;
        let code = clean_code(&code)?;
        let (zip, m) = {
            let _lock = app.io.lock().unwrap();
            if crate::rig::game_running() {
                bail!("Close the game first");
            }
            let slot = crate::saveshare::newest_slot(&crate::rig::saves_dir(&app.paths)).ok_or_else(|| anyhow!("No story save to send yet"))?;
            crate::saveshare::pack(&slot, &app.build())?
        };
        let path = format!(
            "/v1/saves/send?to={code}&mission={}&percent={}&slot={}",
            query_value(&m.mission),
            m.percent,
            query_value(&m.slot)
        );
        post_zip(&path, (id.as_str(), secret.as_str()), &zip)
    })())
}

/// {inbox: [...], sent: [...]}: saves friends sent here, and the ones sent from here still waiting
#[tauri::command(async)]
pub fn online_save_inbox() -> Reply<serde_json::Value> {
    reply((|| -> Result<_> {
        let s = {
            let _g = FILE.lock().unwrap();
            load()
        };
        let (id, secret) = creds(&s)?;
        call("GET", "/v1/saves/inbox", Some((id.as_str(), secret.as_str())), None)
    })())
}

/// Declines a save sent here, or takes back one sent from here.
#[tauri::command(async)]
pub fn online_save_delete(id: String) -> Reply<serde_json::Value> {
    reply((|| -> Result<_> {
        let s = {
            let _g = FILE.lock().unwrap();
            load()
        };
        let (me, secret) = creds(&s)?;
        let id = clean_save_id(&id)?;
        call("DELETE", &format!("/v1/saves/{id}"), Some((me.as_str(), secret.as_str())), None)
    })())
}

/// "use this save": download, check the sha256 against the inbox, unpack with checked paths,
/// back up play\data, then put the slot in. Never while the game runs. The answer names the
/// backup that "put back my old save" restores.
#[tauri::command(async)]
pub(crate) fn online_save_use(app: tauri::State<'_, crate::App>, id: String) -> Reply<crate::saveshare::Installed> {
    reply((|| -> Result<_> {
        if crate::rig::game_running() {
            bail!("Close the game first");
        }
        let s = {
            let _g = FILE.lock().unwrap();
            load()
        };
        let (me, secret) = creds(&s)?;
        let auth = (me.as_str(), secret.as_str());
        let id = clean_save_id(&id)?;
        let inbox = call("GET", "/v1/saves/inbox", Some(auth), None)?;
        let item = inbox
            .get("inbox")
            .and_then(|v| v.as_array())
            .and_then(|list| list.iter().find(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str())))
            .ok_or_else(|| anyhow!("That save is gone (declined or expired)"))?;
        let want = item.get("sha256").and_then(|v| v.as_str()).unwrap_or_default().to_ascii_lowercase();
        if want.len() != 64 {
            bail!("The server gave no hash for that save");
        }
        let zip = get_bytes(&format!("/v1/saves/{id}"), auth, crate::saveshare::MAX_ZIP)?;
        if crate::saveshare::sha256_hex(&zip) != want {
            bail!("The save came down damaged, try again");
        }
        let tmp = crate::saveshare::temp_dir("friend-save");
        let done = (|| {
            let manifest = crate::saveshare::unpack(&zip, &tmp)?;
            // the same lock as launch and restore, so play\data has one writer at a time
            let _lock = app.io.lock().unwrap();
            // checked again here: the download can take a while
            if crate::rig::game_running() {
                bail!("Close the game first");
            }
            crate::saveshare::install(&app.paths, &tmp, &manifest)
        })();
        let _ = std::fs::remove_dir_all(&tmp);
        let done = done?;
        // used: it leaves the inbox (best effort; it expires anyway)
        let _ = call("DELETE", &format!("/v1/saves/{id}"), Some(auth), None);
        Ok(done)
    })())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_checked() {
        assert!(check_url(BASE_URL).is_ok(), "the deployed url passes its own check");
        assert!(check_url("https://causeway-online.<subdomain>.workers.dev").is_err());
        assert!(check_url("http://example.com").is_err());
        assert!(check_url("http://localhost.evil.com").is_err());
        assert_eq!(check_url("https://causeway-online.abc.workers.dev/").unwrap(), "https://causeway-online.abc.workers.dev");
        assert_eq!(check_url("http://127.0.0.1:8787").unwrap(), "http://127.0.0.1:8787");
        assert_eq!(check_url("http://localhost:8787").unwrap(), "http://localhost:8787");
    }

    #[test]
    fn codes_and_nicks() {
        assert_eq!(clean_code("abcd-efgh").unwrap(), "ABCDEFGH");
        assert!(clean_code("ABCDEFG0").is_err());
        assert!(clean_code("ABCDEFGHJ").is_err());
        assert_eq!(clean_nick("  kam ").unwrap(), "kam");
        assert!(clean_nick("<b>").is_err());
        assert!(clean_nick(&"x".repeat(25)).is_err());
    }

    #[test]
    fn hex_round_trip_and_hash() {
        assert_eq!(unhex(&hex(&[0, 1, 254, 255])).unwrap(), vec![0, 1, 254, 255]);
        assert!(unhex("abc").is_none());
        assert_eq!(sha256_hex("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn heartbeat_sends_only_set_fields() {
        let me = Me { status: Some("playing".into()), story_percent: Some(42), ..Default::default() };
        assert_eq!(serde_json::to_string(&me).unwrap(), r#"{"status":"playing","story_percent":42}"#);
    }

    #[test]
    fn save_ids_and_query_values() {
        assert_eq!(clean_save_id(" 0123456789ABCDEF0123456789abcdef ").unwrap(), "0123456789abcdef0123456789abcdef");
        assert!(clean_save_id("../x").is_err());
        assert!(clean_save_id(&"g".repeat(32)).is_err());
        assert_eq!(query_value("Car Service: 2&3"), "Car%20Service%3A%202%263");
        assert_eq!(query_value("é"), "%C3%A9");
    }

    #[test]
    fn seal_round_trip() {
        let s = seal("00ff").unwrap();
        assert_eq!(unseal(&s).unwrap(), "00ff");
    }
}
