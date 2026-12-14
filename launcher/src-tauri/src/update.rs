//! Self-update without signing keys: the latest release of Kam471/Causeway on GitHub carries the
//! setup exe and a SHA256SUMS file. The setup is used only when its sha256 is the one SHA256SUMS
//! names. Unauthenticated, user agent "causeway-launcher", no user data in the request.

use std::cmp::Ordering;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::net;

pub const LATEST_URL: &str = "https://api.github.com/repos/Kam471/Causeway/releases/latest";
/// The release list (newest first, 30 a page): test builds and older versions come from here.
pub const RELEASES_URL: &str = "https://api.github.com/repos/Kam471/Causeway/releases";
/// The release of the game's title data: never an update, whatever it carries.
pub const TITLE_DATA_TAG: &str = "title-data";
const MAX_SETUP: u64 = 200 * 1024 * 1024;
const MAX_SUMS: u64 = 64 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Windows' ERROR_CANCELLED: the UAC prompt was refused.
const ERROR_CANCELLED: i32 = 1223;
/// What the page shows when the owner refuses the update's UAC prompt.
pub const UPDATE_CANCELLED: &str = "Update cancelled";
/// The folder of the downloaded, verified setup (a PrivateDir kept for install).
static CURRENT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// major, minor, patch and an optional pre-release tag (`0.2.0-beta.1`); build metadata dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub nums: [u64; 3],
    pub pre: Option<String>,
}

impl Version {
    /// `launcher-v0.2.0`, `v0.2.0`, `0.2.0`, `Causeway v0.2`: the first x.y[.z] in the text.
    pub fn parse(text: &str) -> Option<Version> {
        let t = text.trim();
        let t = t.strip_prefix("launcher-").unwrap_or(t);
        let t = t.trim_start_matches(['v', 'V']);
        let (core, rest) = match t.find(|c: char| !(c.is_ascii_digit() || c == '.')) {
            Some(i) => (&t[..i], &t[i..]),
            None => (t, ""),
        };
        let core = core.trim_end_matches('.');
        let parts: Vec<&str> = core.split('.').collect();
        if parts.is_empty() || parts.len() > 3 || parts.iter().any(|p| p.is_empty()) {
            return None;
        }
        let mut nums = [0u64; 3];
        for (i, p) in parts.iter().enumerate() {
            nums[i] = p.parse().ok()?;
        }
        let pre = rest
            .strip_prefix('-')
            .map(|r| r.split('+').next().unwrap_or("").to_owned())
            .filter(|r| !r.is_empty());
        Some(Version { nums, pre })
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.nums.cmp(&other.nums).then_with(|| match (&self.pre, &other.pre) {
            (None, None) => Ordering::Equal,
            // a release is newer than its pre-releases
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => a.cmp(b),
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The version a release offers: from the setup's own file name when it has one
/// (`Causeway_0.2.0_x64-setup.exe`), else from the tag. The file name wins so a game-build tag
/// (`v1.1.0`) on the same release never reads as a launcher version.
pub fn offered_version(tag: &str, setup_name: &str) -> Option<Version> {
    let stem = setup_name.split('_').nth(1).and_then(Version::parse);
    stem.or_else(|| Version::parse(tag))
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current: String,
    pub latest: Option<String>,
    pub available: bool,
    pub tag: String,
    pub setup_name: String,
    pub setup_url: String,
    pub setup_size: u64,
    pub sums_url: String,
    /// one plain line when there is nothing to offer and why, for settings > about
    pub note: Option<String>,
    /// the first line of the release notes, when the release has some
    pub notes_line: Option<String>,
}

/// The first line of a release body with text in it: markdown marks and links dropped, 120 characters at most.
pub fn first_notes_line(body: &str) -> Option<String> {
    body.lines().find_map(|raw| {
        let t = raw.trim().trim_start_matches(['#', '-', '*', '>']).trim();
        let t = t.replace(['*', '`'], "");
        let t = t.trim();
        // a bare rule, a table row or an html comment is not a sentence
        if t.is_empty() || t.starts_with("<!--") || t.starts_with('|') || t.chars().all(|c| matches!(c, '-' | '=' | '_' | ' ')) {
            return None;
        }
        Some(t.chars().take(120).collect::<String>())
    })
}

/// Reads a release json (the `releases/latest` answer) against the running version.
pub fn read_release(release: &serde_json::Value, current: &str) -> UpdateInfo {
    read_release_as(release, current, false)
}

/// The launcher setup asset of a release: `Causeway_<version>_x64-setup.exe`.
fn is_causeway_setup(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("causeway_") && n.ends_with("_x64-setup.exe")
}

/// The test channel's pick from the release list (newest first): the first release that is not a
/// draft, is not the title data, and carries a Causeway_*_x64-setup.exe. Pre-releases count.
pub fn pick_release(list: &serde_json::Value) -> Option<&serde_json::Value> {
    list.as_array()?.iter().find(|r| {
        !r["draft"].as_bool().unwrap_or(false)
            && !r["tag_name"].as_str().unwrap_or("").eq_ignore_ascii_case(TITLE_DATA_TAG)
            && r["assets"].as_array().is_some_and(|a| a.iter().any(|x| is_causeway_setup(x["name"].as_str().unwrap_or(""))))
    })
}

/// The release in the list that offers launcher `version` (for reinstall previous); never a draft
/// or the title data.
pub fn release_of_version<'a>(list: &'a serde_json::Value, version: &str) -> Option<&'a serde_json::Value> {
    let want = Version::parse(version)?;
    list.as_array()?.iter().find(|r| {
        if r["draft"].as_bool().unwrap_or(false) || r["tag_name"].as_str().unwrap_or("").eq_ignore_ascii_case(TITLE_DATA_TAG) {
            return false;
        }
        let tag = r["tag_name"].as_str().unwrap_or("");
        r["assets"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).filter(|n| is_causeway_setup(n)).any(|n| offered_version(tag, n).as_ref() == Some(&want))
    })
}

/// read_release; `older` offers the release even when it is not newer (reinstall previous).
pub fn read_release_as(release: &serde_json::Value, current: &str, older: bool) -> UpdateInfo {
    let tag = release["tag_name"].as_str().unwrap_or("").to_owned();
    let assets = release["assets"].as_array().cloned().unwrap_or_default();
    let name_of = |a: &serde_json::Value| a["name"].as_str().unwrap_or("").to_owned();
    let setup = assets.iter().find(|a| {
        let n = name_of(a).to_ascii_lowercase();
        n.contains("setup") && n.ends_with(".exe")
    });
    let sums = assets.iter().find(|a| name_of(a).to_ascii_lowercase().starts_with("sha256sums"));
    let mut info = UpdateInfo {
        current: current.to_owned(),
        latest: None,
        available: false,
        tag: tag.clone(),
        setup_name: String::new(),
        setup_url: String::new(),
        setup_size: 0,
        sums_url: String::new(),
        note: None,
        notes_line: release["body"].as_str().and_then(first_notes_line),
    };
    let Some(setup) = setup else {
        info.note = Some("The latest release has no launcher setup".to_owned());
        return info;
    };
    info.setup_name = name_of(setup);
    info.setup_url = setup["browser_download_url"].as_str().unwrap_or("").to_owned();
    info.setup_size = setup["size"].as_u64().unwrap_or(0);
    info.sums_url = sums.and_then(|s| s["browser_download_url"].as_str()).unwrap_or("").to_owned();
    let (Some(offered), Some(have)) = (offered_version(&tag, &info.setup_name), Version::parse(current)) else {
        info.note = Some("The latest release has no version number".to_owned());
        return info;
    };
    info.latest = Some(match &offered.pre {
        Some(pre) => format!("{}.{}.{}-{pre}", offered.nums[0], offered.nums[1], offered.nums[2]),
        None => format!("{}.{}.{}", offered.nums[0], offered.nums[1], offered.nums[2]),
    });
    if older && offered == have {
        info.note = Some("That is the version running now".to_owned());
    } else if !older && offered <= have {
        info.note = Some("Causeway is up to date".to_owned());
    } else if info.sums_url.is_empty() {
        info.note = Some("An update is out but has no SHA256SUMS, so it is not offered".to_owned());
    } else if !release_url_ok(&info.setup_url, &tag) || !release_url_ok(&info.sums_url, &tag) {
        info.note = Some("An update is out but not from Causeway's own release, so it is not offered".to_owned());
    } else {
        info.available = true;
    }
    info
}

/// A download of the release itself: `https://github.com/Kam471/Causeway/releases/download/<tag>/<file>`
/// for the release's own tag, one plain file name after it.
pub fn release_url_ok(url: &str, tag: &str) -> bool {
    if tag.is_empty() || tag.contains("..") || tag.contains(['?', '#', '\\']) {
        return false;
    }
    let prefix = format!("https://github.com/Kam471/Causeway/releases/download/{tag}/");
    url.strip_prefix(&prefix).is_some_and(|file| !file.is_empty() && !file.contains(['/', '\\', '?', '#']) && file != "." && file != "..")
}

/// The update check. `tests`: the test channel, which also offers pre-releases.
pub fn check(current: &str, tests: bool) -> Result<UpdateInfo> {
    if !tests {
        let json = net::get_json(LATEST_URL)?;
        return Ok(read_release(&json, current));
    }
    let list = net::get_json(RELEASES_URL)?;
    match pick_release(&list) {
        Some(r) => Ok(read_release(r, current)),
        None => Ok(UpdateInfo { note: Some("No release has a launcher setup".to_owned()), ..read_release(&serde_json::json!({}), current) }),
    }
}

/// The release of an older launcher version, offered for reinstall.
pub fn check_version(current: &str, version: &str) -> Result<UpdateInfo> {
    let list = net::get_json(RELEASES_URL)?;
    let release = release_of_version(&list, version).with_context(|| format!("No release of Causeway {version} with a setup was found"))?;
    let info = read_release_as(release, current, true);
    if !info.available {
        bail!("{}", info.note.clone().unwrap_or_else(|| "That release can not be installed".to_owned()));
    }
    Ok(info)
}

/* ---- update history: the versions this pc ran, newest first ---- */

#[derive(Clone, Debug, Serialize, serde::Deserialize, PartialEq)]
pub struct Installed {
    pub version: String,
    /// local "2026-12-14 09:30" when this version first started
    pub since: String,
}

const HISTORY_KEEP: usize = 10;

/// The history with `version` on top: a version already on top stays as it is (same start), a
/// version seen before moves up with the new time. At most HISTORY_KEEP entries.
pub fn record(mut history: Vec<Installed>, version: &str, now: &str) -> Vec<Installed> {
    if history.first().is_some_and(|h| h.version == version) {
        return history;
    }
    history.retain(|h| h.version != version);
    history.insert(0, Installed { version: version.to_owned(), since: now.to_owned() });
    history.truncate(HISTORY_KEEP);
    history
}

/// The version before the one running: the newest entry that is not `current`.
pub fn previous(history: &[Installed], current: &str) -> Option<String> {
    history.iter().find(|h| h.version != current).map(|h| h.version.clone())
}

fn history_file() -> Result<PathBuf> {
    Ok(private_base()?.parent().context("No data folder")?.join("update-history.json"))
}

pub fn read_history() -> Vec<Installed> {
    history_file()
        .ok()
        .and_then(|f| fs::read(f).ok())
        .and_then(|b| serde_json::from_slice::<Vec<Installed>>(&b).ok())
        .map(|mut h| {
            h.retain(|e| Version::parse(&e.version).is_some());
            h.truncate(HISTORY_KEEP);
            h
        })
        .unwrap_or_default()
}

/// At every start: the running version goes on top of the history when it is new.
pub fn note_running(version: &str) -> Vec<Installed> {
    let before = read_history();
    let after = record(before.clone(), version, &chrono::Local::now().format("%Y-%m-%d %H:%M").to_string());
    if after != before {
        if let Ok(f) = history_file() {
            if let Some(dir) = f.parent() {
                let _ = fs::create_dir_all(dir);
            }
            if let Ok(json) = serde_json::to_vec_pretty(&after) {
                let tmp = f.with_extension("json.tmp");
                if fs::write(&tmp, json).is_ok() {
                    let _ = fs::rename(&tmp, &f);
                }
            }
        }
    }
    after
}

/// The sha256 SHA256SUMS gives for `name`: lines of `<hash>  <name>` or `<hash> *<name>`.
pub fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut it = line.split_whitespace();
        let hash = it.next()?;
        let file = it.next()?.trim_start_matches('*');
        let file = file.rsplit(['/', '\\']).next().unwrap_or(file);
        (file.eq_ignore_ascii_case(name) && hash.len() == 64).then(|| hash.to_ascii_lowercase())
    })
}

/* ---- private folders for files that run elevated ---- */

/// %LOCALAPPDATA%\Causeway\run (the launcher's own data folder; %LOCALAPPDATA% is the user's
/// alone), never %TEMP% or another shared place.
fn private_base() -> Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join("AppData").join("Local")))
        .filter(|p| p.is_absolute())
        .context("Windows names no local app data folder")?;
    Ok(local.join("Causeway").join("run"))
}

/// 32 hex digits from windows' random number generator; when that fails, sha256 of the time,
/// the process id and an address.
fn random_name() -> String {
    use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    let mut buf = [0u8; 16];
    let status = unsafe { BCryptGenRandom(None, &mut buf[..], BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.0 < 0 {
        use sha2::{Digest, Sha256};
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let mut h = Sha256::new();
        h.update(nanos.to_le_bytes());
        h.update(std::process::id().to_le_bytes());
        h.update((buf.as_ptr() as usize).to_le_bytes());
        let digest = h.finalize();
        buf.copy_from_slice(&digest[..16]);
    }
    net::hex(&buf)
}

/// A fresh folder with an unpredictable name under private_base()\<kind>, made with create_dir so
/// it is never one that was there before. Removed with what is in it when dropped, unless kept.
pub struct PrivateDir(Option<PathBuf>);

impl PrivateDir {
    pub fn new(kind: &str) -> Result<PrivateDir> {
        let base = private_base()?.join(kind);
        fs::create_dir_all(&base).with_context(|| format!("Making {}", base.display()))?;
        for _ in 0..8 {
            let path = base.join(random_name());
            match fs::create_dir(&path) {
                Ok(()) => return Ok(PrivateDir(Some(path))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(anyhow::Error::new(e).context(format!("Making {}", path.display()))),
            }
        }
        bail!("Could not make a private folder in {}", base.display())
    }

    pub fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or(Path::new(""))
    }

    /// The folder stays after this (the caller removes it).
    pub fn keep(mut self) -> PathBuf {
        self.0.take().unwrap_or_default()
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_dir_all(path);
        }
    }
}

/// Removes what earlier runs left in private_base()\<kind> (a crash, a cancelled update).
pub fn sweep_private(kind: &str) {
    let Ok(base) = private_base() else { return };
    if let Ok(entries) = fs::read_dir(base.join(kind)) {
        for entry in entries.flatten() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Downloads the setup and SHA256SUMS to a fresh PrivateDir and checks the setup against it.
/// Returns the verified setup's path; on a mismatch the folder is deleted and the reason given.
pub fn download(info: &UpdateInfo, progress: impl FnMut(u64, u64)) -> Result<PathBuf> {
    if !info.available {
        bail!("No update to download");
    }
    let name = Path::new(&info.setup_name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty() && !n.contains(['/', '\\']))
        .context("The setup has no usable file name")?
        .to_owned();
    // only the newest download is kept
    *CURRENT.lock().unwrap() = None;
    sweep_private("update");
    let dir = PrivateDir::new("update")?;
    let sums_path = dir.path().join("SHA256SUMS");
    net::download(&info.sums_url, &sums_path, MAX_SUMS, |_, _| {}, || false).context("Downloading SHA256SUMS")?;
    let sums = fs::read_to_string(&sums_path).context("Reading SHA256SUMS")?;
    let expected = sum_for(&sums, &name).context("SHA256SUMS does not list the setup, so it was not used")?;
    let setup = dir.path().join(&name);
    let actual = net::download(&info.setup_url, &setup, MAX_SETUP, progress, || false).context("Downloading the setup")?;
    net::verify_sha256(&expected, &actual)?;
    let _ = fs::remove_file(&sums_path);
    *CURRENT.lock().unwrap() = Some(dir.keep());
    Ok(setup)
}

fn quote_ps(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// base64 for powershell's -EncodedCommand
fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (c.get(1).copied().unwrap_or(0) as u32) << 8 | c.get(2).copied().unwrap_or(0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// `script` as powershell's -EncodedCommand wants it: base64 of its UTF-16LE.
fn encoded_command(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    base64(&bytes)
}

/// The elevated part: waits for this causeway to close, runs the setup silently, removes its folder.
fn install_script(setup: &Path, dir: &Path, launcher_pid: u32) -> String {
    format!(
        "Wait-Process -Id {launcher_pid} -Timeout 60 -ErrorAction SilentlyContinue; Start-Process -FilePath {} -ArgumentList '/S' -Wait; Remove-Item -LiteralPath {} -Recurse -Force -ErrorAction SilentlyContinue",
        quote_ps(&setup.to_string_lossy()),
        quote_ps(&dir.to_string_lossy())
    )
}

/// The non-elevated powershell that asks for the elevated one and prints its process id. A refused
/// UAC prompt makes Start-Process fail (or return nothing): exit 1223, nothing runs.
fn elevate_script(inner: &str) -> String {
    format!(
        "$ErrorActionPreference = 'Stop'; try {{ $p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -WindowStyle Hidden -PassThru -ArgumentList '-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-EncodedCommand','{}' }} catch {{ exit {ERROR_CANCELLED} }}; if (-not $p) {{ exit {ERROR_CANCELLED} }}; Write-Output $p.Id; exit 0",
        encoded_command(inner)
    )
}

/// Not elevated: waits (10 minutes at most) for the elevated setup to end, then starts causeway.
fn relaunch_script(elevated_pid: u32, me: &Path) -> String {
    let me = quote_ps(&me.to_string_lossy());
    format!(
        "$n = 0; while ((Get-Process -Id {elevated_pid} -ErrorAction SilentlyContinue) -and $n -lt 1200) {{ Start-Sleep -Milliseconds 500; $n++ }}; if (Test-Path -LiteralPath {me}) {{ Start-Process -FilePath {me} }}"
    )
}

/// Asks windows for permission first (one UAC prompt) and only then commits: an elevated
/// powershell waits for this causeway to close and runs the verified setup silently (`/S`), and a
/// plain one starts causeway again when the setup is done. The caller exits right after Ok. When
/// the prompt is refused nothing runs and the error is UPDATE_CANCELLED: causeway keeps running.
/// Never while the game runs.
pub fn install(setup: &Path) -> Result<()> {
    if crate::rig::game_running() {
        bail!("Close the game first: Causeway never updates while it runs");
    }
    let dir = CURRENT.lock().unwrap().clone().context("That is not a downloaded update")?;
    if setup.parent() != Some(dir.as_path()) || !setup.is_file() {
        bail!("That is not a downloaded update");
    }
    let me = std::env::current_exe().context("Finding Causeway's own exe")?;
    let outer = elevate_script(&install_script(setup, &dir, std::process::id()));
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &outer])
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("Starting the setup")?;
    match out.status.code() {
        Some(0) => {}
        Some(ERROR_CANCELLED) => bail!(UPDATE_CANCELLED),
        code => bail!("The setup did not start (exit {})", code.map_or("none".to_owned(), |c| c.to_string())),
    }
    // the setup runs now whatever happens here: without its process id causeway is not restarted
    if let Ok(pid) = String::from_utf8_lossy(&out.stdout).trim().parse::<u32>() {
        let _ = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &relaunch_script(pid, &me)])
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap_or_else(|| panic!("{s}"))
    }

    #[test]
    fn versions_compare() {
        assert_eq!(v("launcher-v0.2.0").nums, [0, 2, 0]);
        assert_eq!(v("v0.2.0"), v("0.2.0"));
        assert_eq!(v("v1.2"), v("1.2.0"));
        assert!(v("launcher-v0.2.0") > v("0.1.0"));
        assert!(v("v0.10.0") > v("v0.9.9"));
        assert!(v("v1.0.0") > v("v1.0.0-beta.2"));
        assert!(v("v1.0.0-beta.2") > v("v1.0.0-beta.1"));
        assert_eq!(v("0.2.0+build5"), v("0.2.0"));
        assert!(Version::parse("title-data").is_none());
        assert!(Version::parse("").is_none());
        assert!(Version::parse("v1.2.3.4").is_none());
    }

    #[test]
    fn the_setup_name_wins_over_the_tag() {
        assert_eq!(offered_version("v1.1.0", "Causeway_0.3.0_x64-setup.exe"), Some(v("0.3.0")));
        assert_eq!(offered_version("launcher-v0.3.0", "causeway-setup.exe"), Some(v("0.3.0")));
    }

    fn release(tag: &str, assets: &[&str]) -> serde_json::Value {
        let list: Vec<_> = assets
            .iter()
            .map(|n| serde_json::json!({"name": n, "size": 10, "browser_download_url": format!("https://github.com/Kam471/Causeway/releases/download/{tag}/{n}")}))
            .collect();
        serde_json::json!({"tag_name": tag, "assets": list})
    }

    #[test]
    fn releases_are_read() {
        let r = release("launcher-v0.2.0", &["Causeway_0.2.0_x64-setup.exe", "SHA256SUMS", "causeway-build.zip"]);
        let i = read_release(&r, "0.1.0");
        assert!(i.available);
        assert_eq!(i.latest.as_deref(), Some("0.2.0"));
        assert!(!read_release(&r, "0.2.0").available);
        assert!(!read_release(&r, "0.3.0").available);
        // no sums, no offer
        let r = release("v0.2.0", &["Causeway_0.2.0_x64-setup.exe"]);
        assert!(!read_release(&r, "0.1.0").available);
        // a release without a setup (title data, a game build only)
        let r = release("title-data", &["something.zip"]);
        let i = read_release(&r, "0.1.0");
        assert!(!i.available && i.note.is_some());
    }

    fn listed(tag: &str, assets: &[&str], draft: bool, pre: bool) -> serde_json::Value {
        let mut r = release(tag, assets);
        r["draft"] = serde_json::json!(draft);
        r["prerelease"] = serde_json::json!(pre);
        r
    }

    #[test]
    fn the_test_channel_takes_the_first_usable_release() {
        let list = serde_json::json!([
            listed("v1.4.0", &["Causeway_1.4.0_x64-setup.exe", "SHA256SUMS"], true, false),
            listed("title-data", &["Causeway_9.9.9_x64-setup.exe", "data.zip"], false, false),
            listed("v1.3.0-beta.1", &["causeway-build.zip"], false, true),
            listed("v1.3.0-beta.2", &["Causeway_1.3.0-beta.2_x64-setup.exe", "SHA256SUMS"], false, true),
            listed("v1.2.0", &["Causeway_1.2.0_x64-setup.exe", "SHA256SUMS"], false, false),
        ]);
        let r = pick_release(&list).unwrap();
        assert_eq!(r["tag_name"], "v1.3.0-beta.2");
        let i = read_release(r, "1.2.0");
        assert!(i.available);
        assert_eq!(i.latest.as_deref(), Some("1.3.0-beta.2"));
        // the beta is older than a finished 1.3.0
        assert!(!read_release(r, "1.3.0").available);
        assert!(pick_release(&serde_json::json!([listed("title-data", &["Causeway_1.0.0_x64-setup.exe"], false, false)])).is_none());
        assert!(pick_release(&serde_json::json!({})).is_none());
    }

    #[test]
    fn an_older_version_is_found_and_offered() {
        let list = serde_json::json!([
            listed("v1.2.0", &["Causeway_1.2.0_x64-setup.exe", "SHA256SUMS"], false, false),
            listed("title-data", &["Causeway_1.1.0_x64-setup.exe", "SHA256SUMS"], false, false),
            listed("v1.1.0", &["Causeway_1.1.0_x64-setup.exe", "SHA256SUMS"], false, false),
        ]);
        let r = release_of_version(&list, "1.1.0").unwrap();
        assert_eq!(r["tag_name"], "v1.1.0");
        assert!(!read_release(r, "1.2.0").available);
        let i = read_release_as(r, "1.2.0", true);
        assert!(i.available && i.latest.as_deref() == Some("1.1.0"));
        assert!(!read_release_as(release_of_version(&list, "1.2.0").unwrap(), "1.2.0", true).available);
        assert!(release_of_version(&list, "1.0.0").is_none());
        // without sums an older one is not offered either
        let list = serde_json::json!([listed("v1.0.0", &["Causeway_1.0.0_x64-setup.exe"], false, false)]);
        assert!(!read_release_as(release_of_version(&list, "1.0.0").unwrap(), "1.2.0", true).available);
    }

    #[test]
    fn the_history_keeps_the_versions_in_order() {
        let h = record(Vec::new(), "1.1.0", "a");
        let h = record(h, "1.1.0", "b");
        assert_eq!(h, vec![Installed { version: "1.1.0".into(), since: "a".into() }]);
        let h = record(h, "1.2.0", "c");
        assert_eq!(previous(&h, "1.2.0").as_deref(), Some("1.1.0"));
        // stepping back moves 1.1.0 up; 1.2.0 is then the previous one
        let h = record(h, "1.1.0", "d");
        assert_eq!(h.iter().map(|e| e.version.as_str()).collect::<Vec<_>>(), vec!["1.1.0", "1.2.0"]);
        assert_eq!(previous(&h, "1.1.0").as_deref(), Some("1.2.0"));
        let mut h = h;
        for i in 0..20 {
            h = record(h, &format!("2.0.{i}"), "e");
        }
        assert_eq!(h.len(), HISTORY_KEEP);
        assert_eq!(previous(&[], "1.0.0"), None);
    }

    #[test]
    fn the_first_notes_line_is_plain() {
        assert_eq!(first_notes_line("## What's new\n- more"), Some("What's new".to_owned()));
        assert_eq!(first_notes_line("\n\n---\n**Friends** now `sync`.\nrest"), Some("Friends now sync.".to_owned()));
        assert_eq!(first_notes_line("<!-- x -->\n  \n"), None);
        assert_eq!(first_notes_line(""), None);
        assert_eq!(first_notes_line(&"a".repeat(300)).map(|t| t.chars().count()), Some(120));
        let mut r = release("v0.2.0", &["Causeway_0.2.0_x64-setup.exe", "SHA256SUMS"]);
        assert_eq!(read_release(&r, "0.1.0").notes_line, None);
        r["body"] = serde_json::json!("Faster friends list\nmore");
        assert_eq!(read_release(&r, "0.1.0").notes_line.as_deref(), Some("Faster friends list"));
    }

    #[test]
    fn only_the_releases_own_files_are_offered() {
        let tag = "launcher-v0.2.0";
        let own = "https://github.com/Kam471/Causeway/releases/download/launcher-v0.2.0/Causeway_0.2.0_x64-setup.exe";
        assert!(release_url_ok(own, tag));
        assert!(!release_url_ok(own, "launcher-v0.1.0"));
        assert!(!release_url_ok(own, ""));
        assert!(!release_url_ok("https://github.com/Other/Causeway/releases/download/launcher-v0.2.0/x.exe", tag));
        assert!(!release_url_ok("https://github.com/Kam471/Causeway/releases/download/launcher-v0.2.0/", tag));
        assert!(!release_url_ok("https://github.com/Kam471/Causeway/releases/download/launcher-v0.2.0/a/b.exe", tag));
        assert!(!release_url_ok("http://github.com/Kam471/Causeway/releases/download/launcher-v0.2.0/x.exe", tag));
        assert!(!release_url_ok("https://github.com/Kam471/Causeway/releases/download/launcher-v0.2.0.evil.com/x.exe", tag));
        // a release whose setup or sums come from elsewhere is not offered
        let mut r = release(tag, &["Causeway_0.2.0_x64-setup.exe", "SHA256SUMS"]);
        assert!(read_release(&r, "0.1.0").available);
        r["assets"][1]["browser_download_url"] = serde_json::json!("https://example.com/SHA256SUMS");
        let i = read_release(&r, "0.1.0");
        assert!(!i.available && i.note.is_some());
        let mut r = release(tag, &["Causeway_0.2.0_x64-setup.exe", "SHA256SUMS"]);
        r["assets"][0]["browser_download_url"] = serde_json::json!("https://github.com/Kam471/Causeway/releases/download/launcher-v0.1.0/Causeway_0.2.0_x64-setup.exe");
        assert!(!read_release(&r, "0.1.0").available);
    }

    #[test]
    fn base64_is_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
        // "ab" as UTF-16LE
        assert_eq!(encoded_command("ab"), "YQBiAA==");
    }

    #[test]
    fn a_refused_update_prompt_runs_nothing() {
        let inner = install_script(Path::new(r"C:\Users\x\AppData\Local\Causeway\run\update\ab\Causeway_0.2.0_x64-setup.exe"), Path::new(r"C:\it's"), 42);
        assert!(inner.starts_with("Wait-Process -Id 42 -Timeout 60"));
        assert!(inner.contains(r"Start-Process -FilePath 'C:\Users\x\AppData\Local\Causeway\run\update\ab\Causeway_0.2.0_x64-setup.exe' -ArgumentList '/S' -Wait"));
        assert!(inner.ends_with(r"Remove-Item -LiteralPath 'C:\it''s' -Recurse -Force -ErrorAction SilentlyContinue"));
        let outer = elevate_script(&inner);
        assert!(outer.starts_with("$ErrorActionPreference = 'Stop'; try { $p = Start-Process -FilePath 'powershell.exe' -Verb RunAs"));
        assert!(outer.contains(&format!("'-EncodedCommand','{}' }} catch {{ exit 1223 }}", encoded_command(&inner))));
        assert!(outer.ends_with("if (-not $p) { exit 1223 }; Write-Output $p.Id; exit 0"));
        let again = relaunch_script(7, Path::new(r"C:\Program Files\Causeway\causeway.exe"));
        assert!(again.contains("Get-Process -Id 7 "));
        assert!(again.ends_with(r"Start-Process -FilePath 'C:\Program Files\Causeway\causeway.exe' }"));
    }

    #[test]
    fn private_dirs_are_fresh_and_removed() {
        let a = random_name();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, random_name());
        // only where LOCALAPPDATA is set (always on windows): a folder under it, gone when dropped
        if std::env::var_os("LOCALAPPDATA").is_some() {
            let d = PrivateDir::new("test").unwrap();
            let path = d.path().to_path_buf();
            assert!(path.is_dir());
            assert!(path.starts_with(PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Causeway").join("run").join("test")));
            drop(d);
            assert!(!path.exists());
            let kept = PrivateDir::new("test").unwrap().keep();
            assert!(kept.is_dir());
            let _ = fs::remove_dir_all(&kept);
        }
    }

    #[test]
    fn sums_files_are_read() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let sums = format!("{a}  causeway-build.zip\n{b} *Causeway_0.2.0_x64-setup.exe\n");
        assert_eq!(sum_for(&sums, "Causeway_0.2.0_x64-setup.exe"), Some("b".repeat(64)));
        assert_eq!(sum_for(&sums, "causeway-build.zip"), Some(a));
        assert_eq!(sum_for(&sums, "other.exe"), None);
        assert_eq!(sum_for("short  x.exe", "x.exe"), None);
    }
}
