//! Self-update from Kam471/Causeway releases. Verify the archive against SHA256SUMS at
//! download and before use. Automatic updates only use ZIPs. A setup requires a manual
//! action. Unauthenticated requests carry no user data.

use std::cmp::Ordering;
use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::net;
use crate::rig::Paths;

mod quiet;
use quiet::Verified;
pub use quiet::{finish_on_close, queue_on_close, transfer, yield_to_play};

pub const LATEST_URL: &str = "https://api.github.com/repos/Kam471/Causeway/releases/latest";
/// The release list (newest first, 30 a page): test builds and older versions come from here.
pub const RELEASES_URL: &str = "https://api.github.com/repos/Kam471/Causeway/releases";
/// The release of the game's title data: never an update, whatever it carries.
pub const TITLE_DATA_TAG: &str = "title-data";
const MAX_SETUP: u64 = 200 * 1024 * 1024;
const MAX_ZIP: u64 = 400 * 1024 * 1024;
const MAX_UNPACKED: u64 = 700 * 1024 * 1024;
const MAX_SUMS: u64 = 64 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Windows' ERROR_CANCELLED: the UAC prompt was refused.
const ERROR_CANCELLED: i32 = 1223;
/// What the page shows when the owner refuses the update's UAC prompt.
pub const UPDATE_CANCELLED: &str = "Update cancelled";
/// Only a successful download publishes an exact path, hash and version.
/// The webview cannot supply the expected digest or select another file.
static CURRENT: Mutex<Option<Verified>> = Mutex::new(None);
/// One update download/install at a time (the launcher page can ask for both kinds).
static UPDATE_LOCK: Mutex<()> = Mutex::new(());
static PREFS_LOCK: Mutex<()> = Mutex::new(());
const MAX_ZIP_ENTRIES: usize = 20_000;

/// The automatic update switches (mirrored from the launcher page so the backend applies them
/// before the page loads). Both on by default.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AutoPrefs {
    #[serde(default = "default_true")]
    pub auto_launcher: bool,
    #[serde(default = "default_true")]
    pub auto_layer: bool,
}

fn default_true() -> bool {
    true
}

impl Default for AutoPrefs {
    fn default() -> Self {
        Self { auto_launcher: true, auto_layer: true }
    }
}

fn prefs_file() -> Result<PathBuf> {
    Ok(private_base()?.parent().context("No data folder")?.join("update-prefs.json"))
}

pub fn prefs() -> AutoPrefs {
    prefs_file()
        .ok()
        .and_then(|f| fs::read(f).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_prefs(p: &AutoPrefs) -> Result<AutoPrefs> {
    if !p.auto_launcher {
        queue_on_close(None, None)?;
    }
    let _guard = PREFS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = prefs_file()?;
    if let Some(dir) = f.parent() {
        fs::create_dir_all(dir).with_context(|| format!("Making {}", dir.display()))?;
    }
    let tmp = f.with_file_name(format!("update-prefs-{}.tmp", std::process::id()));
    let body = serde_json::to_vec_pretty(p)?;
    fs::write(&tmp, body).with_context(|| format!("Writing {}", tmp.display()))?;
    fs::rename(&tmp, &f).with_context(|| format!("Writing {}", f.display()))?;
    Ok(p.clone())
}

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

/// Semver pre-release order: dot-separated identifiers, numeric ones compared as numbers
/// (`beta.2` < `beta.10`, `alpha` < `beta`), a shorter list of equal parts first.
fn cmp_pre(a: &str, b: &str) -> Ordering {
    let mut x = a.split('.');
    let mut y = b.split('.');
    loop {
        match (x.next(), y.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) => {
                let ord = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(n), Ok(m)) => n.cmp(&m),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => p.cmp(q),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.nums.cmp(&other.nums).then_with(|| match (&self.pre, &other.pre) {
            (None, None) => Ordering::Equal,
            // a release is newer than its pre-releases
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => cmp_pre(a, b),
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

/// What the release's layer.json and zip offer against the installed layer.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LayerInfo {
    pub available: bool,
    pub current: String,
    pub version: Option<u32>,
    pub build: Option<String>,
    /// the pipelines were prepared on this PC, so the layer needs a rebuild before installing
    pub rebuild: bool,
    pub zip_name: String,
    pub zip_url: String,
    pub zip_size: u64,
    /// one plain line when there is nothing to offer for the layer and why
    pub note: Option<String>,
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
    /// the release's portable zip (launcher, layer and bundled game files)
    pub zip_name: String,
    pub zip_url: String,
    pub zip_size: u64,
    /// the game layer offered by this release (checked against the installed layer)
    pub layer: LayerInfo,
    /// where the release's layer.json asset lives (never serialized to the page)
    #[serde(skip)]
    pub layer_meta_url: String,
}

/// The layer version number at the start of a build label ("v37 1ec1..." -> 37).
pub fn layer_version_of(label: &str) -> Option<u32> {
    let t = label.trim().trim_start_matches(['v', 'V']);
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok().filter(|v| *v > 0)
}

/// The layer.json a release carries: {"layer": 38, "build": "v38 <sha16>"}.
pub fn parse_layer_meta(v: &serde_json::Value) -> Option<(u32, String)> {
    let n = v.get("layer")?.as_u64()?;
    let version = u32::try_from(n).ok().filter(|v| *v > 0)?;
    let build = v.get("build")?.as_str()?.trim().to_owned();
    if build.len() > 80 || !build.starts_with(&format!("v{version} ")) {
        return None;
    }
    if !build.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '.' | '_')) {
        return None;
    }
    Some((version, build))
}

/// Fills UpdateInfo.layer from the release's layer metadata and the installed layer label.
pub fn apply_layer_info(info: &mut UpdateInfo, current_layer: &str, rebuild_cache: bool, meta: Option<(u32, String)>, meta_failed: bool) {
    let mut layer = LayerInfo {
        current: current_layer.to_owned(),
        zip_name: info.zip_name.clone(),
        zip_url: info.zip_url.clone(),
        zip_size: info.zip_size,
        ..Default::default()
    };
    if layer.zip_url.is_empty() || layer.zip_name.is_empty() {
        layer.note = Some("The release has no game zip".to_owned());
        info.layer = layer;
        return;
    }
    if info.sums_url.is_empty() || !release_url_ok(&info.sums_url, &info.tag) {
        layer.note = Some("The release has no SHA256SUMS, so the layer is not offered".to_owned());
        info.layer = layer;
        return;
    }
    let Some((version, build)) = meta else {
        layer.note = Some(
            if meta_failed {
                "The release layer info could not be read; the layer comes with the launcher"
            } else {
                "The release has no layer info, so the layer comes with the launcher"
            }
            .to_owned(),
        );
        info.layer = layer;
        return;
    };
    layer.version = Some(version);
    layer.build = Some(build.clone());
    let cur_trim = current_layer.trim();
    let cur_known = !cur_trim.is_empty() && !cur_trim.starts_with("no exe") && !cur_trim.starts_with("exe ") && !cur_trim.starts_with("latest");
    if cur_trim == build {
        layer.note = Some("The game layer is up to date".to_owned());
    } else if cur_known && layer_version_of(current_layer).is_some_and(|c| version <= c) {
        layer.note = Some("A newer game layer is already installed".to_owned());
    } else {
        layer.available = true;
        layer.rebuild = rebuild_cache;
    }
    info.layer = layer;
}

/// Whether a whole prepare shaders run left prepared pipelines that a layer change would rebuild.
pub fn layer_rebuild_required(paths: &Paths) -> bool {
    crate::payload::pipelines_prepared(paths)
}

/// The older rig layout (launch-200-fix.ps1, no larp.exe) keeps its own files; the release zip
/// layer is never laid over it automatically.
pub fn layer_updates_supported(paths: &Paths) -> bool {
    !(paths.bin.join("launch-200-fix.ps1").is_file() && !paths.bin.join("larp.exe").is_file())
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
        zip_name: String::new(),
        zip_url: String::new(),
        zip_size: 0,
        layer: LayerInfo::default(),
        layer_meta_url: String::new(),
    };
    // the release's portable zip: launcher, layer and bundled game files
    let zip = assets
        .iter()
        .find(|a| name_of(a).to_ascii_lowercase().ends_with(".zip") && name_of(a).to_ascii_lowercase().starts_with("causeway-"))
        .or_else(|| assets.iter().find(|a| name_of(a).to_ascii_lowercase().ends_with(".zip")));
    if let Some(z) = zip {
        let url = z["browser_download_url"].as_str().unwrap_or("").to_owned();
        if release_url_ok(&url, &tag) {
            info.zip_name = name_of(z);
            info.zip_url = url;
            info.zip_size = z["size"].as_u64().unwrap_or(0);
        }
    }
    let meta = assets.iter().find(|a| name_of(a).eq_ignore_ascii_case("layer.json"));
    if let Some(m) = meta {
        let url = m["browser_download_url"].as_str().unwrap_or("").to_owned();
        if !url.is_empty() && release_url_ok(&url, &tag) {
            info.layer_meta_url = url;
        }
    }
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

/// The update check with the installed layer: fills both the launcher offer and the layer offer
/// (from the release's layer.json when it carries one).
pub fn check_for(current: &str, current_layer: &str, rebuild_cache: bool, tests: bool) -> Result<UpdateInfo> {
    let mut info = if !tests {
        let json = net::get_json(LATEST_URL)?;
        read_release(&json, current)
    } else {
        let list = net::get_json(RELEASES_URL)?;
        match pick_release(&list) {
            Some(r) => read_release(r, current),
            None => UpdateInfo { note: Some("No release has a launcher setup".to_owned()), ..read_release(&serde_json::json!({}), current) },
        }
    };
    let had_meta_url = !info.layer_meta_url.is_empty();
    let meta = if had_meta_url { net::get_json(&info.layer_meta_url).ok().and_then(|v| parse_layer_meta(&v)) } else { None };
    apply_layer_info(&mut info, current_layer, rebuild_cache, meta, had_meta_url);
    Ok(info)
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

/// Downloads SHA256SUMS and `url` into `dir`, checks the file against the sum and returns its path.
fn fetch_verified(
    sums_url: &str,
    name: &str,
    url: &str,
    dir: &Path,
    max: u64,
    mut progress: impl FnMut(u64, u64),
    cancelled: impl Fn() -> bool,
) -> Result<(PathBuf, String)> {
    if cancelled() {
        bail!("Stopped");
    }
    let sums_path = dir.join("SHA256SUMS");
    net::download(sums_url, &sums_path, MAX_SUMS, |_, _| {}, &cancelled).context("Downloading SHA256SUMS")?;
    let sums = fs::read_to_string(&sums_path).context("Reading SHA256SUMS")?;
    let expected = sum_for(&sums, name).context("SHA256SUMS does not list the download, so it was not used")?;
    let dest = dir.join(name);
    let actual = if max == MAX_ZIP && quiet::reuse(&dest, &expected) {
        let size = dest.metadata()?.len();
        progress(size, size);
        expected.clone()
    } else {
        if cancelled() {
            bail!("Stopped");
        }
        net::download(url, &dest, max, progress, &cancelled).with_context(|| format!("Downloading {name}"))?
    };
    net::verify_sha256(&expected, &actual)?;
    let _ = fs::remove_file(&sums_path);
    Ok((dest, actual))
}

fn safe_asset_name(name: &str) -> Option<String> {
    Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty() && !n.contains(['/', '\\']))
        .map(str::to_owned)
}

/// Downloads the update archive (the release's zip when it has one, else the setup) and
/// SHA256SUMS to a fresh PrivateDir and checks the archive against the sum. Returns its path.
pub fn download(info: &UpdateInfo, cancelled: impl Fn() -> bool, progress: impl FnMut(u64, u64)) -> Result<PathBuf> {
    let _guard = UPDATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !info.available {
        bail!("No update to download");
    }
    let use_zip = !info.zip_url.is_empty() && !info.zip_name.is_empty() && release_url_ok(&info.zip_url, &info.tag);
    let (name, url, max) = if use_zip { (&info.zip_name, &info.zip_url, MAX_ZIP) } else { (&info.setup_name, &info.setup_url, MAX_SETUP) };
    let name = safe_asset_name(name).context("The update has no usable file name")?;
    // A closed or busy launcher can leave a completed archive behind.
    // Reuse it only against a freshly downloaded checksum.
    *CURRENT.lock().unwrap() = None;
    let dir = PrivateDir::new("update")?;
    let (archive, hash) = fetch_verified(&info.sums_url, &name, url, dir.path(), max, progress, &cancelled)
        .map_err(|e| if cancelled() { anyhow::anyhow!("Background update paused") } else { e })?;
    let version = info.latest.clone().or_else(|| version_from_archive_name(&archive)).context("No launcher version in the download")?;
    quiet::discard_prior(dir.path());
    dir.keep();
    *CURRENT.lock().unwrap() = Some(Verified { archive: archive.clone(), hash, version, on_close: false });
    Ok(archive)
}

/// The top folder shared by every entry of a zip, when there is one (a directory entry on its
/// own is ignored; a file at the root means there is none).
fn common_top(entries: &[(PathBuf, bool)]) -> Option<PathBuf> {
    let mut top: Option<PathBuf> = None;
    for (p, is_dir) in entries {
        let mut comps = p.components();
        let first = comps.next()?;
        if comps.next().is_none() {
            if *is_dir {
                continue;
            }
            return None;
        }
        let f = PathBuf::from(first.as_os_str());
        match &top {
            None => top = Some(f),
            Some(t) if t == &f => {}
            _ => return None,
        }
    }
    top
}

/// Safely unpacks a release zip into a fresh folder under dest and returns the folder root
/// (with a single shared top folder stripped). Entries with unsafe paths and oversized archives
/// are refused.
pub fn extract_zip(zip_path: &Path, dest: &Path) -> Result<PathBuf> {
    if dest.exists() {
        let _ = fs::remove_dir_all(dest);
    }
    fs::create_dir_all(dest).with_context(|| format!("Making {}", dest.display()))?;
    let f = fs::File::open(zip_path).context("Opening the update archive")?;
    let mut zip = zip::ZipArchive::new(f).context("The update is not a ZIP")?;
    if zip.len() > MAX_ZIP_ENTRIES {
        bail!("The update ZIP has more files than expected, so it was not used");
    }
    let mut entries: Vec<(usize, PathBuf, bool)> = Vec::new();
    let mut names: Vec<(PathBuf, bool)> = Vec::new();
    for i in 0..zip.len() {
        let e = zip.by_index(i)?;
        let rel = e.enclosed_name().context("The update ZIP has an unsafe path")?.to_path_buf();
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            bail!("The update ZIP has an unsafe path, so it was not used");
        }
        let is_dir = e.is_dir();
        names.push((rel.clone(), is_dir));
        entries.push((i, rel, is_dir));
    }
    let top = common_top(&names);
    let mut total = 0u64;
    for (i, rel, is_dir) in entries {
        let rel = match &top {
            Some(t) => match rel.strip_prefix(t) {
                Ok(r) => r.to_path_buf(),
                Err(_) => rel,
            },
            None => rel,
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out = dest.join(&rel);
        if is_dir {
            fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let entry = zip.by_index(i)?;
        let left = MAX_UNPACKED.saturating_sub(total);
        if entry.size() > left {
            bail!("The update unpacks to more than expected, so it was not used");
        }
        let mut w = fs::File::create(&out).with_context(|| format!("Writing {}", out.display()))?;
        let n = std::io::copy(&mut entry.take(left + 1), &mut w).context("The update ZIP is damaged")?;
        total += n;
        if total > MAX_UNPACKED {
            bail!("The update unpacks to more than expected, so it was not used");
        }
    }
    let _ = top;
    Ok(dest.to_path_buf())
}

fn dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".causeway-write-{}", random_name()));
    match fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn copy_dir_all(src: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(src).with_context(|| format!("Reading {}", src.display()))? {
        let entry = entry?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        if from.is_dir() {
            copy_dir_all(&from, &to)?;
        } else {
            fs::copy(&from, &to).with_context(|| format!("Copying {} to {}", from.display(), to.display()))?;
        }
    }
    Ok(())
}

/// Stages the release zip's game files in a fresh folder beside the payload destination.
fn stage_payload_dir(root: &Path, dest: &Path) -> Result<PathBuf> {
    let parent = dest.parent().context("The payload has no parent folder")?;
    fs::create_dir_all(parent)?;
    let stage = parent.join(format!("payload.new-{}-{}", std::process::id(), random_name().chars().take(8).collect::<String>()));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage)?;
    let src_play = root.join("play");
    if !src_play.is_dir() {
        bail!("The update archive has no play folder");
    }
    if let Err(e) = copy_dir_all(&src_play, &stage.join("play")) {
        let _ = fs::remove_dir_all(&stage);
        return Err(e);
    }
    for name in ["Causeway.cmd", "layer-version.txt"] {
        let from = root.join(name);
        if from.is_file() {
            if let Err(e) = fs::copy(&from, stage.join(name)) {
                let _ = fs::remove_dir_all(&stage);
                return Err(e).with_context(|| format!("Copying {}", from.display()));
            }
        }
    }
    Ok(stage)
}

/// Moves the staged payload into place, keeping the old folder as a backup for rollback.
fn activate_payload_dir(stage: &Path, dest: &Path) -> Result<Option<PathBuf>> {
    let parent = dest.parent().context("The payload has no parent folder")?;
    let old = parent.join(format!("payload.old-{}-{}", std::process::id(), random_name().chars().take(8).collect::<String>()));
    let had = dest.exists();
    if had {
        fs::rename(dest, &old).with_context(|| format!("Moving the old bundled game files aside ({})", dest.display()))?;
    }
    if let Err(e) = fs::rename(stage, dest) {
        let _ = fs::remove_dir_all(stage);
        if had {
            let _ = fs::rename(&old, dest);
        }
        return Err(e).with_context(|| format!("Putting the new bundled game files in place ({})", dest.display()));
    }
    Ok(had.then_some(old))
}

/// Publish the packaged files and executable together. Retain the old pair
/// until the version marker (for a redirected install) is written too.
fn replace_pair(root: &Path, exe: &Path, marker: Option<&str>) -> Result<()> {
    let dir = exe.parent().context("Finding Causeway's folder")?;
    let name = exe.file_name().and_then(|n| n.to_str()).context("Finding Causeway's filename")?;
    fs::create_dir_all(dir)?;
    let nonce = random_name();
    let tmp = dir.join(format!("{name}.new-{nonce}"));
    let old = dir.join(format!("{name}.old-{nonce}"));
    let payload = dir.join("resources").join("payload");
    let stage = stage_payload_dir(root, &payload)?;
    let mut before = None;
    let (mut published, mut moved, mut replaced) = (false, false, false);
    let result = (|| -> Result<()> {
        let from = root.join("launcher").join("causeway.exe");
        let copied = fs::copy(&from, &tmp).context("Staging the new launcher")?;
        if copied == 0 || copied != from.metadata()?.len() {
            bail!("The staged launcher is incomplete");
        }
        before = activate_payload_dir(&stage, &payload)?;
        published = true;
        if exe.try_exists()? {
            fs::rename(exe, &old).context("Moving the previous launcher aside")?;
            moved = true;
        }
        fs::rename(&tmp, exe).context("Putting the new launcher in place")?;
        replaced = true;
        if let Some(version) = marker {
            write_version_file(dir, version)?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&tmp);
        // Attempt both restorations even if one is prevented by a lock.
        let rollback_exe = (|| -> std::io::Result<()> {
            if replaced {
                fs::remove_file(exe)?;
            }
            if moved {
                fs::rename(&old, exe)?;
            }
            Ok(())
        })();
        let rollback_files = (|| -> std::io::Result<()> {
            if published {
                fs::rename(&payload, &stage)?;
                if let Some(saved) = before {
                    fs::rename(saved, &payload)?;
                }
            }
            Ok(())
        })();
        let _ = fs::remove_dir_all(&stage);
        rollback_exe.context("Could not restore the previous launcher")?;
        rollback_files.context("Could not restore the previous bundled files")?;
        return Err(error);
    }
    // Windows keeps the old executable mapped until this process exits.
    // cleanup_old_exes removes it on the next launch.
    let _ = fs::remove_file(&old);
    if let Some(saved) = before {
        let _ = fs::remove_dir_all(saved);
    }
    Ok(())
}

fn version_from_archive_name(path: &Path) -> Option<String> {
    let full = path.file_name()?.to_string_lossy();
    let name = full.strip_suffix(".zip").or_else(|| full.strip_suffix(".ZIP")).unwrap_or(&full);
    let idx = name.find(|c: char| c.is_ascii_digit())?;
    let start = name[..idx].rfind(['v', 'V', '_', '-']).map(|i| i + 1).unwrap_or(idx);
    let v = Version::parse(&name[start..])?;
    Some(match v.pre {
        Some(pre) => format!("{}.{}.{}-{pre}", v.nums[0], v.nums[1], v.nums[2]),
        None => format!("{}.{}.{}", v.nums[0], v.nums[1], v.nums[2]),
    })
}

/// %LOCALAPPDATA%\Causeway\app: where updates are staged when the installed folder is not
/// writable by the user (the per-machine Program Files installs before the per-user installer).
pub fn staged_app_dir() -> Result<PathBuf> {
    Ok(private_base()?.parent().context("No data folder")?.join("app"))
}

fn write_version_file(app_dir: &Path, version: &str) -> Result<()> {
    let tmp = app_dir.join(format!("version-{}.tmp", random_name()));
    let marker = app_dir.join("version.txt");
    let result = fs::write(&tmp, format!("{version}\n")).and_then(|()| fs::rename(&tmp, &marker));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.with_context(|| format!("Writing {}", marker.display()))
}

/// Removes launcher exes renamed aside by earlier in-place updates (best effort).
pub fn cleanup_old_exes() {
    let Ok(me) = std::env::current_exe() else { return };
    let Some(dir) = me.parent() else { return };
    let stem = me.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_else(|| "causeway.exe".to_owned());
    let prefix = format!("{stem}.old-");
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            if n.starts_with(&prefix) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    let _ = stem;
}

/// When an update was staged in %LOCALAPPDATA%\Causeway\app because the running launcher's own
/// folder was read-only, a launch from the old shortcut hands off to the newer staged launcher.
pub fn handoff_if_newer() {
    let Ok(app) = staged_app_dir() else { return };
    let exe = app.join("causeway.exe");
    let Ok(text) = fs::read_to_string(app.join("version.txt")) else { return };
    let Some(new_v) = Version::parse(text.trim()) else { return };
    let Some(cur_v) = Version::parse(env!("CARGO_PKG_VERSION")) else { return };
    if new_v <= cur_v || !exe.is_file() {
        return;
    }
    if let Ok(me) = std::env::current_exe()
        && let (Ok(a), Ok(b)) = (fs::canonicalize(&me), fs::canonicalize(&exe))
        && a == b
    {
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let script = relaunch_script_with(std::process::id(), &exe, &args);
    let spawned = Command::new(powershell_exe())
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok();
    if spawned {
        std::process::exit(0);
    }
    // the helper did not start: keep running this copy instead of vanishing silently
}

/// Install a fresh, verified ZIP in place or in the per-user directory.
/// Closing normally never starts a helper. An explicit restart uses the
/// existing handoff with the user's launch arguments.
fn install_zip(download: &Verified, restart: bool) -> Result<()> {
    if crate::rig::game_running() || crate::precompile::active() {
        bail!("Close the game first: Causeway never updates while it runs");
    }
    let held = download.check()?;
    let unpack = PrivateDir::new("apply-update")?;
    let root = extract_zip(&download.archive, &unpack.path().join("unpacked"))?;
    drop(held);
    if !root.join("launcher").join("causeway.exe").is_file()
        || !root.join("play").join("bin").join("larp.exe").is_file()
        || !root.join("play").join("bin").join("launch.ps1").is_file()
    {
        bail!("The update archive is incomplete");
    }
    let me = std::env::current_exe().context("Finding Causeway's own exe")?;
    let install_dir = me.parent().context("Finding Causeway's folder")?;
    let writable = dir_writable(install_dir);
    let target_exe = if writable { me.clone() } else { staged_app_dir()?.join("causeway.exe") };
    let redirected = !writable || staged_app_dir().is_ok_and(|p| p == install_dir);
    if redirected && Version::parse(&download.version).is_none() {
        bail!("No launcher version in the download");
    }
    if crate::rig::game_running() || crate::precompile::active() {
        bail!("The game or shader preparation started during the update");
    }
    replace_pair(&root, &target_exe, redirected.then_some(download.version.as_str()))?;
    if !restart {
        return Ok(());
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let script = relaunch_script_with(std::process::id(), &target_exe, &args);
    let spawn = Command::new(powershell_exe())
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if spawn.is_err() {
        bail!("The update is in place, but Causeway could not restart itself; close and open Causeway");
    }
    Ok(())
}

/// Updates the game layer from the release's verified zip: the layer and scripts are laid into
/// the play folder (saves, settings, cache and launcher.json kept) through the payload installer.
/// Refuses to rebuild pipelines without `allow_rebuild`; never replaces a newer layer.
pub fn install_layer(
    paths: &Paths,
    info: &UpdateInfo,
    allow_rebuild: bool,
    progress: impl FnMut(u64, u64),
) -> Result<crate::payload::PayloadReport> {
    let _guard = UPDATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if crate::rig::game_running() || crate::precompile::active() {
        bail!("Close the game first: Causeway never updates while it runs");
    }
    if !layer_updates_supported(paths) {
        bail!("This play folder uses the older launch script; update the layer by hand");
    }
    let layer = &info.layer;
    if !layer.available {
        bail!("{}", layer.note.clone().unwrap_or_else(|| "The game layer is up to date".to_owned()));
    }
    if layer.zip_url.is_empty() || layer.zip_name.is_empty() || !release_url_ok(&layer.zip_url, &info.tag) {
        bail!("The release has no game zip to update the layer from");
    }
    if (layer.rebuild || crate::payload::pipelines_prepared(paths)) && !allow_rebuild {
        bail!("Pipelines have to be rebuilt before updating the layer");
    }
    sweep_private("layer-update");
    let dir = PrivateDir::new("layer-update")?;
    let name = safe_asset_name(&layer.zip_name).context("The layer zip has no usable file name")?;
    let (zip, _hash) = fetch_verified(&info.sums_url, &name, &layer.zip_url, dir.path(), MAX_ZIP, progress, || false)?;
    let root = extract_zip(&zip, &dir.path().join("unpacked"))?;
    if !crate::payload::valid_payload(&root) {
        bail!("The release zip carries no complete game layer");
    }
    let extracted_build = fs::read_to_string(root.join("play").join("bin").join("larp.build"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    if let Some(want) = &layer.build {
        match &extracted_build {
            Some(got) if got == want.trim() => {}
            Some(got) => bail!("The release zip layer ({got}) does not match its layer info ({want}), so it was not used"),
            None => {}
        }
    }
    let current = crate::rig::build_name_cached(paths);
    let cur_ver = layer_version_of(&current);
    let zip_ver = layer_version_of(extracted_build.as_deref().unwrap_or("")).or(layer.version);
    if let (Some(c), Some(z)) = (cur_ver, zip_ver)
        && z <= c
        && extracted_build.as_deref() != Some(current.trim())
    {
        bail!("A newer game layer is already installed ({current})");
    }
    if crate::rig::game_running() || crate::precompile::active() {
        bail!("Close the game first: Causeway never updates while it runs");
    }
    let report = crate::payload::install_payload_from(&root, paths, env!("CARGO_PKG_VERSION"))?;
    if report.status == "payload-older" {
        bail!("A newer launcher already owns these game files");
    }
    if report.status == "deferred-game-running" {
        bail!("Close the game first: Causeway never updates while it runs");
    }
    Ok(report)
}

fn quote_ps(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The Windows PowerShell exe by absolute path (never whatever PATH answers).
fn powershell_exe() -> PathBuf {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let ps = root.join("System32").join("WindowsPowerShell").join("v1.0").join("powershell.exe");
    if ps.is_file() { ps } else { PathBuf::from("powershell.exe") }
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

/// Not elevated: waits (10 minutes at most) for the process to end, then starts causeway with
/// the same arguments (so a `--play` handoff still starts the game straight away).
fn relaunch_script_with(pid: u32, exe: &Path, args: &[String]) -> String {
    let me = quote_ps(&exe.to_string_lossy());
    let extra = if args.is_empty() {
        String::new()
    } else {
        let list = args.iter().map(|a| quote_ps(a)).collect::<Vec<_>>().join(", ");
        format!(" -ArgumentList @({list})")
    };
    format!(
        "$n = 0; while ((Get-Process -Id {pid} -ErrorAction SilentlyContinue) -and $n -lt 1200) {{ Start-Sleep -Milliseconds 500; $n++ }}; if (Test-Path -LiteralPath {me}) {{ Start-Process -FilePath {me}{extra} }}"
    )
}

fn relaunch_script(elevated_pid: u32, me: &Path) -> String {
    relaunch_script_with(elevated_pid, me, &[])
}

/// Asks windows for permission first (one UAC prompt) and only then commits: an elevated
/// powershell waits for this causeway to close and runs the verified setup silently (`/S`), and a
/// plain one starts causeway again when the setup is done. The caller exits right after Ok. When
/// the prompt is refused nothing runs and the error is UPDATE_CANCELLED: causeway keeps running.
/// Never while the game runs.
pub fn install(archive: &Path) -> Result<()> {
    let _guard = UPDATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let download = {
        let mut guard = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
        let d = guard.as_mut().filter(|d| d.archive == archive).context("That is not a downloaded update")?;
        d.on_close = false;
        d.clone()
    };
    if download.zip() { install_zip(&download, true) } else { install_setup(&download) }
}

fn install_setup(download: &Verified) -> Result<()> {
    if crate::rig::game_running() || crate::precompile::active() {
        bail!("Close the game first: Causeway never updates while it runs");
    }
    let setup = &download.archive;
    let _held = download.check()?;
    let dir = setup.parent().context("Finding the downloaded setup folder")?;
    let me = std::env::current_exe().context("Finding Causeway's own exe")?;
    let outer = elevate_script(&install_script(setup, dir, std::process::id()));
    let out = Command::new(powershell_exe())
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
        let _ = Command::new(powershell_exe())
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
    fn layer_metadata_and_offer() {
        assert_eq!(layer_version_of("v37 9e2b24662d032e0c"), Some(37));
        assert_eq!(layer_version_of("no exe"), None);
        assert_eq!(layer_version_of(""), None);
        let m = serde_json::json!({"layer": 38, "build": "v38 0123456789abcdef"});
        assert_eq!(parse_layer_meta(&m), Some((38, "v38 0123456789abcdef".to_owned())));
        assert!(parse_layer_meta(&serde_json::json!({"layer": 38, "build": "v37 x"})).is_none());
        assert!(parse_layer_meta(&serde_json::json!({"layer": 0, "build": "v0 x"})).is_none());
        assert!(parse_layer_meta(&serde_json::json!({"layer": 38, "build": "v38 <script>"})).is_none());
        let r = release(
            "v1.4.30",
            &["Causeway_1.4.30_x64-setup.exe", "Causeway-v1.4.30.zip", "SHA256SUMS", "layer.json"],
        );
        let mut info = read_release(&r, "1.4.29");
        assert_eq!(info.zip_name, "Causeway-v1.4.30.zip");
        assert!(info.zip_url.ends_with("/Causeway-v1.4.30.zip"));
        assert!(info.layer_meta_url.ends_with("/layer.json"));
        apply_layer_info(&mut info, "v37 deadbeefdeadbeef", true, Some((38, "v38 0123456789abcdef".to_owned())), false);
        assert!(info.layer.available && info.layer.rebuild);
        assert_eq!(info.layer.version, Some(38));
        assert_eq!(info.layer.build.as_deref(), Some("v38 0123456789abcdef"));
        // same build: up to date, no prompt
        apply_layer_info(&mut info, "v38 0123456789abcdef", true, Some((38, "v38 0123456789abcdef".to_owned())), false);
        assert!(!info.layer.available && !info.layer.rebuild && info.layer.note.is_some());
        // a newer installed layer is never replaced by an older release
        apply_layer_info(&mut info, "v39 aaaaaaaaaaaaaaaa", false, Some((38, "v38 0123456789abcdef".to_owned())), false);
        assert!(!info.layer.available);
        // unknown label: offered, without a rebuild flag when no pipeline cache exists
        apply_layer_info(&mut info, "", false, Some((38, "v38 0123456789abcdef".to_owned())), false);
        assert!(info.layer.available && !info.layer.rebuild);
        // a release without layer.json: not offered separately
        apply_layer_info(&mut info, "v37 deadbeefdeadbeef", true, None, true);
        assert!(!info.layer.available && info.layer.note.is_some());
        // a release without a zip cannot update the layer
        let mut info = read_release(&release("v1.4.30", &["Causeway_1.4.30_x64-setup.exe", "SHA256SUMS"]), "1.4.29");
        apply_layer_info(&mut info, "v37 deadbeefdeadbeef", true, Some((38, "v38 0123456789abcdef".to_owned())), false);
        assert!(!info.layer.available && info.layer.note.is_some());
    }

    #[test]
    fn auto_prefs_default_on_and_parse() {
        let p: AutoPrefs = serde_json::from_str("{}").unwrap();
        assert!(p.auto_launcher && p.auto_layer);
        let p: AutoPrefs = serde_json::from_str(r#"{"autoLauncher":false}"#).unwrap();
        assert!(!p.auto_launcher && p.auto_layer);
        let p: AutoPrefs = serde_json::from_str(r#"{"autoLayer":false}"#).unwrap();
        assert!(p.auto_launcher && !p.auto_layer);
        assert_eq!(AutoPrefs::default(), AutoPrefs { auto_launcher: true, auto_layer: true });
    }

    #[test]
    fn only_the_private_script_layout_keeps_its_layer_separate() {
        let root = std::env::temp_dir().join(format!("cw-layer-layout-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let paths = Paths::at(root.clone());
        fs::create_dir_all(&paths.bin).unwrap();
        let script = paths.bin.join("launch-200-fix.ps1");
        let layer = paths.bin.join("larp.exe");
        assert!(layer_updates_supported(&paths));
        fs::write(&script, b"").unwrap();
        assert!(!layer_updates_supported(&paths));
        assert!(crate::payload::ensure_payload(&paths).unwrap().is_none());
        assert!(!layer.exists());
        fs::write(&layer, b"").unwrap();
        assert!(layer_updates_supported(&paths));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn release_zips_unpack_safely_with_top_folder_stripped() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("causeway-update-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("Causeway-v1.4.30.zip");
        {
            let mut z = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            z.add_directory("Causeway-v1.4.30/", o).unwrap();
            z.start_file("Causeway-v1.4.30/launcher/causeway.exe", o).unwrap();
            z.write_all(b"exe").unwrap();
            z.start_file("Causeway-v1.4.30/play/bin/larp.exe", o).unwrap();
            z.write_all(b"layer").unwrap();
            z.finish().unwrap();
        }
        let dest = root.join("out");
        let top = extract_zip(&zip_path, &dest).unwrap();
        assert_eq!(fs::read(top.join("launcher/causeway.exe")).unwrap(), b"exe");
        assert_eq!(fs::read(top.join("play/bin/larp.exe")).unwrap(), b"layer");
        assert_eq!(version_from_archive_name(Path::new("Causeway-v1.4.30.zip")).as_deref(), Some("1.4.30"));
        assert_eq!(version_from_archive_name(Path::new("Causeway-v1.4.30-beta.1.zip")).as_deref(), Some("1.4.30-beta.1"));
        let bad = root.join("bad.zip");
        {
            let mut z = zip::ZipWriter::new(fs::File::create(&bad).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("../evil.txt", o).unwrap();
            z.write_all(b"x").unwrap();
            z.finish().unwrap();
        }
        assert!(extract_zip(&bad, &root.join("bad-out")).is_err());
        assert!(!root.join("evil.txt").exists());
        let _ = fs::remove_dir_all(&root);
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
    fn pre_release_identifiers_compare_like_semver() {
        assert!(v("1.4.30-beta.10") > v("1.4.30-beta.2"));
        assert!(v("1.4.30-beta.2") > v("1.4.30-beta.1"));
        assert!(v("1.4.30") > v("1.4.30-beta.10"));
        assert!(v("1.4.30-beta") > v("1.4.30-alpha"));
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
    fn v2_upgrade_is_offered_to_v1_without_reoffering_or_downgrading() {
        let assets = release("v2.0.0", &["Causeway_2.0.0_x64-setup.exe", "Causeway-v2.0.0.zip", "SHA256SUMS", "layer.json"]);
        let offer = read_release(&assets, "1.4.36");
        assert!(offer.available);
        assert_eq!(offer.latest.as_deref(), Some("2.0.0"));
        assert_eq!(offer.zip_name, "Causeway-v2.0.0.zip");
        assert!(!read_release(&assets, "2.0.0").available);
        assert!(!read_release(&assets, "2.0.1").available);
        assert!(!read_release(&release("v1.4.36", &["Causeway_1.4.36_x64-setup.exe", "SHA256SUMS"]), "2.0.0").available);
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
