//! Self-update without signing keys: the latest release of Kam471/Causeway on GitHub carries the
//! setup exe and a SHA256SUMS file. The setup is used only when its sha256 is the one SHA256SUMS
//! names. Unauthenticated, user agent "causeway-launcher", no user data in the request.

use std::cmp::Ordering;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::net;

pub const LATEST_URL: &str = "https://api.github.com/repos/Kam471/Causeway/releases/latest";
const MAX_SETUP: u64 = 200 * 1024 * 1024;
const MAX_SUMS: u64 = 64 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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
        info.note = Some("the latest release has no launcher setup".to_owned());
        return info;
    };
    info.setup_name = name_of(setup);
    info.setup_url = setup["browser_download_url"].as_str().unwrap_or("").to_owned();
    info.setup_size = setup["size"].as_u64().unwrap_or(0);
    info.sums_url = sums.and_then(|s| s["browser_download_url"].as_str()).unwrap_or("").to_owned();
    let (Some(offered), Some(have)) = (offered_version(&tag, &info.setup_name), Version::parse(current)) else {
        info.note = Some("the latest release has no version number".to_owned());
        return info;
    };
    info.latest = Some(format!("{}.{}.{}", offered.nums[0], offered.nums[1], offered.nums[2]));
    if offered <= have {
        info.note = Some("causeway is up to date".to_owned());
    } else if info.sums_url.is_empty() {
        info.note = Some("an update is out but has no SHA256SUMS, so it is not offered".to_owned());
    } else if !info.setup_url.starts_with("https://github.com/") {
        info.note = Some("an update is out but not on github, so it is not offered".to_owned());
    } else {
        info.available = true;
    }
    info
}

pub fn check(current: &str) -> Result<UpdateInfo> {
    let json = net::get_json(LATEST_URL)?;
    Ok(read_release(&json, current))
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

pub fn update_dir() -> PathBuf {
    std::env::temp_dir().join("causeway-update")
}

/// Downloads the setup and SHA256SUMS to %TEMP%\causeway-update\ and checks the setup against
/// it. Returns the verified setup's path; on a mismatch the setup is deleted and the reason given.
pub fn download(info: &UpdateInfo, progress: impl FnMut(u64, u64)) -> Result<PathBuf> {
    if !info.available {
        bail!("no update to download");
    }
    let name = Path::new(&info.setup_name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty() && !n.contains(['/', '\\']))
        .context("the setup has no usable file name")?
        .to_owned();
    let dir = update_dir();
    let sums_path = dir.join("SHA256SUMS");
    net::download(&info.sums_url, &sums_path, MAX_SUMS, |_, _| {}, || false).context("downloading SHA256SUMS")?;
    let sums = fs::read_to_string(&sums_path).context("reading SHA256SUMS")?;
    let expected = sum_for(&sums, &name).context("SHA256SUMS does not list the setup, so it was not used")?;
    let setup = dir.join(&name);
    let actual = net::download(&info.setup_url, &setup, MAX_SETUP, progress, || false).context("downloading the setup")?;
    if let Err(e) = net::verify_sha256(&expected, &actual) {
        let _ = fs::remove_file(&setup);
        return Err(e);
    }
    Ok(setup)
}

/// Runs the verified setup silently (`/S`, windows asks for permission), then starts causeway
/// again. The caller exits right after. Never while the game runs.
pub fn install(setup: &Path) -> Result<()> {
    if crate::rig::game_running() {
        bail!("close the game first: causeway never updates while it runs");
    }
    let dir = update_dir();
    if setup.parent() != Some(dir.as_path()) || !setup.is_file() {
        bail!("that is not a downloaded update");
    }
    let me = std::env::current_exe().context("finding causeway's own exe")?;
    let quote = |p: &Path| p.display().to_string().replace('\'', "''");
    let script = format!(
        "Start-Sleep -Seconds 2; $p = Start-Process -FilePath '{}' -ArgumentList '/S' -Verb RunAs -Wait -PassThru; if (Test-Path -LiteralPath '{}') {{ Start-Process -FilePath '{}' }}",
        quote(setup),
        quote(&me),
        quote(&me)
    );
    Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .context("starting the setup")?;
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
