//! Game files and add-ons: a pinned manifest compiled into the launcher. Each entry is downloaded
//! from its own release, checked against its pinned sha256 (an empty pin means "waiting for a
//! verified hash" and nothing is installed), then unpacked into the play folder or run as an
//! installer. Never while the game runs, and never over the daily exe, the daily script or the saves.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::model::{Daily, State};
use crate::net;
use crate::rig::Paths;

mod ultrawide;
pub mod uw_options;
pub mod vise;
mod deploy;
mod receipt;

/// The pinned list. The rig fills in the sha256 values after checking each file itself.
pub const MANIFEST: &str = r#"[
  {
    "id": "vcredist",
    "name": "Microsoft VC++ 2015-2022 x64",
    "why": "Required by the game layer and its add-ons.",
    "url": "https://aka.ms/vs/17/release/vc_redist.x64.exe",
    "sha256": "",
    "signer": "Microsoft Corporation",
    "size": 25000000,
    "required_when": "always",
    "install": { "kind": "installer", "args": ["/install", "/quiet", "/norestart"], "registry": "vcredist_x64" }
  },
  {
    "id": "frame-warp-runtime",
    "name": "NVIDIA Reflex 2 Frame Warp runtime 310.7",
    "why": "Frame Warp for supported NVIDIA GPUs. From the VODKA runtimes release.",
    "url": "https://github.com/skuza-oss/vodka-runtimes/releases/download/latewarp-310.7/nvngx_latewarp.dll",
    "sha256": "4cd075c1602458f731480db39c8c84965fb15c36e77c5ecc3304a6c199a893d2",
    "size": 931952,
    "required_when": "optional",
    "install": { "kind": "file", "target": "bin/dlss/nvngx_latewarp.dll" },
    "uninstall": ["bin/dlss/nvngx_latewarp.dll"]
  },
  {
    "id": "streamline",
    "name": "NVIDIA Streamline 2.14.16",
    "why": "DLSS upscaling, Ray Reconstruction, frame generation and Reflex.",
    "url": "https://github.com/NVIDIA-RTX/Streamline/releases/download/v2.14.16/streamline-sdk-v2.14.16.zip",
    "sha256": "32041e51db0cab709a271b72a352281b690c2abbd669a827809401a5dd23956b",
    "size": 276016170,
    "required_when": "optional",
    "install": { "kind": "unzip", "target": "bin/streamline", "prefix": "bin/x64",
      "present": ["sl.interposer.dll", "nvngx_dlss.dll"],
      "only": ["sl.common.dll", "sl.dlss.dll", "sl.dlss_d.dll", "sl.dlss_g.dll", "sl.interposer.dll", "sl.nis.dll", "sl.nvperf.dll", "sl.pcl.dll", "sl.reflex.dll", "sl.directsr.dll", "nvngx_dlss.dll", "nvngx_dlssd.dll", "nvngx_dlssg.dll", "nvngx_deepdvc.dll"],
      "files": {
        "sl.common.dll": "38eea3b4209afc455636ea372b5933d65fcc13becec6c84d101dcfc4d8648f75",
        "sl.dlss.dll": "18871eea87c90345da97d8109faa81ea7d5840e8d99b51b55b0e46cfa177f84e",
        "sl.dlss_d.dll": "8dff36fd063094eb1f659e8d4dcd52c7423859a9c4a3df3796084c48412d60ac",
        "sl.dlss_g.dll": "3ed9538df724993bea8a050195a6a78b9c8c8a566d5b05ade477aab3c390e90f",
        "sl.interposer.dll": "b1d7395aebd7b9722841d64dcf7433680020b6a8e421f851c16d5ba0c2182edf",
        "sl.nis.dll": "f9f3873c00e2737b22df1bf7605d4fdc7978dbf2955df4e152c5b52aada13b79",
        "sl.nvperf.dll": "dc5a820b97943c4d697a9ddec59b0dcde86ecadc093b401cf55980f7f89be43b",
        "sl.pcl.dll": "5698c38e722318681f215c9fe68e45b9bedd51378acc699d8eee26e961e57770",
        "sl.reflex.dll": "443577e869352436ff7ec8f4d9c90418d3e95368436ce219261e0f4f07a38122",
        "sl.directsr.dll": "e3bbaf3e5eb906a63b3f00413c2d1c4c585ab3a2ee1946fcfa9ee2d804001c8e",
        "nvngx_dlss.dll": "d00b5b0ab29c3ca101b70c3a5ecb3a01b7ef33766a3383a28a18623083e6123e",
        "nvngx_dlssd.dll": "b49435ae346f227feafe7bbe937d88277ea0ee7323975ec06488f377fdb46cee",
        "nvngx_dlssg.dll": "8d59d49b36410dd6b62fef2503a5871d347415bd85d943fa0848563a95dd50c7",
        "nvngx_deepdvc.dll": "306556a9e64b90e9f94a6645c9425980a74a6ee47ae895bc10e3937edfa77419"
      }
    }
  },
  {
    "id": "sdl3",
    "name": "SDL3 3.4.22 (DualSense)",
    "why": "PlayStation controller support from the official SDL release.",
    "url": "https://github.com/libsdl-org/SDL/releases/download/release-3.4.22/SDL3-3.4.22-win32-x64.zip",
    "sha256": "274a51d063f1e66dc4a529af80e52e5f9de382be3f045b84f0560d76b277f417",
    "size": 1168379,
    "required_when": "optional",
    "install": { "kind": "unzip", "target": "bin", "present": ["SDL3.dll"], "only": ["SDL3.dll"],
      "files": { "SDL3.dll": "6cffcf8abea2d0368ac7685e1e9bdf02a4f8d02bc33f623801f5898de70c9aa1" } }
  },
  {
    "id": "vi-ultrawide",
    "name": "VI-Ultrawide 0.1.11",
    "why": "Adds ultrawide display and safe zone controls using dxgi.dll.",
    "url": "https://github.com/outcome/VI-Ultrawide/releases/download/v0.1.11/dxgi.dll",
    "sha256": "51cd1d4b0b2140ff4dd130c1549ba71dad56b3d608a26dc05ec3deebcd61d289",
    "size": 433152,
    "required_when": "optional",
    "install": { "kind": "file", "target": "bin/dxgi.dll" }
  },
  {
    "id": "vise",
    "name": "VISE 0.9.1",
    "why": "Runs the scripts used by in-game menus.",
    "url": "https://github.com/letilav0/VISE/releases/download/v0.9.1/VISE-Runner-Bundle-0.9.1-windows-x64.zip",
    "sha256": "22237d6acde43eb4e04fc2fcad8d23ce2191569620d764fead37f52ffe84a0b9",
    "size": 15568918,
    "required_when": "menu",
    "install": { "kind": "unzip", "target": "bin/vise", "prefix": "VISE-Runner-Bundle-0.9.1-windows-x64", "remove": ["xinput1_4.dll"], "present": ["vise_core.dll"],
      "keep": ["vise.ini", "vise-mnk.ini", "plugins/NativeSettings.xml", "plugins/vise-menu-settings.json", "plugins/vise-mnk.ini", "plugins/locales"],
      "files": { "vise_core.dll": "b461c2d9bac32926d1c7d84f6119f20c34b70f283b6fb844102ea81044ece710" } }
  },
  {
    "id": "native-settings",
    "name": "NativeSettings 0.2.1 (VISE edition)",
    "why": "Adds settings pages to the in-game menu.",
    "url": "https://git.gtahub.st/rdtg/native-settings/releases/download/release3/NativeSettings-vise-v0.2.1.zip",
    "sha256": "a6630a414cac2f0e3dc10c835fbec04f441fb6a98f66c35f52a81aee5c788952",
    "size": 397587,
    "required_when": "menu",
    "after": "vise",
    "install": { "kind": "unzip", "target": "bin/vise/plugins", "present": ["NativeSettings.asi"],
      "files": { "NativeSettings.asi": "14a77f1094c5efa36823d9bf76c02b1b0650347e244d65d9dfe2ac72a9008e75" } }
  },
  {
    "id": "sixm",
    "name": "Multiplayer add-on (FasterMP / sixm)",
    "why": "Build 196. Hosts and guests need the same version. Co-op checks it on launch.",
    "url": "https://github.com/traidy2222/FasterMP/releases/download/p11.201/sixm-mod-p11.zip",
    "sha256": "10090a539220ce4fe82d163e5b7599e10845274868eec575f301d0141d3964c8",
    "size": 13920522,
    "required_when": "multiplayer",
    "install": { "kind": "game", "target": "bin/mods", "present": ["sixm_host.dll", "sixm.dll"] }
  },
  {
    "id": "variable-weather",
    "name": "VarIable Weather Everywhere 0.2.2",
    "why": "More varied storms by Adstar123. Runs in solo play with Variable weather on.",
    "url": "https://github.com/Adstar123/VarIable-Weather-Everywhere/releases/download/v0.2.2/VarIable-Weather-Everywhere-0.2.2.zip",
    "sha256": "227399be54e886dd4c35cc80538c72b5fa0945bb59bdd7e61a9931d707eb2a80",
    "size": 199926,
    "required_when": "weather",
    "install": { "kind": "unzip", "target": "mods-weather", "present": ["VarIableWeather.dll"],
      "only": ["VarIableWeather.dll", "VarIableWeather.ini"], "keep": ["VarIableWeather.ini"],
      "files": { "VarIableWeather.dll": "553ebdde8fcbc2792728445fdda45360d74466e8a03a41b9655c07162f3d2c1a" } },
    "uninstall": ["VarIableWeather.dll", "VarIableWeather.ini", "VarIableWeather.log"]
  }
]"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RequiredWhen {
    Always,
    Multiplayer,
    Menu,
    /// the "Variable weather" choice is on and co-op is off
    Weather,
    /// never required by the switches: listed in settings, fetched only on an explicit click
    Optional,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Install {
    /// unpack into `target` (relative to the play folder), then delete `remove` and empty the
    /// folders in `empty` (both relative to `target`). `present`: the files that show it is there.
    /// `prefix`: when set, only entries under this folder in the zip are unpacked and the
    /// folder is stripped, so `remove`/`empty`/`present`/`files`/`only`/`keep` are all
    /// relative to the stripped root; entries outside `prefix` are never written. Without a
    /// `prefix` a single top folder shared by every entry is dropped, as before.
    Unzip {
        target: String,
        #[serde(default)]
        prefix: Option<String>,
        #[serde(default)]
        remove: Vec<String>,
        #[serde(default)]
        empty: Vec<String>,
        #[serde(default)]
        present: Vec<String>,
        /// sha256 pins of files inside the zip (relative to `target`), checked after unpacking
        /// and before anything is copied. A zip pin (`sha256`) or file pins: one is enough. With
        /// file pins only, every file that would be copied needs a pin: a file the pins do not
        /// cover (other than the ones `remove` or `empty` drop anyway) stops the install
        #[serde(default)]
        files: BTreeMap<String, String>,
        /// when set, only these files of the zip are unpacked; the rest is never written
        #[serde(default)]
        only: Vec<String>,
        /// files (or folders: everything under them) never written over once there (a settings
        /// file the player edits); paths relative to `target` (the stripped root, with a `prefix`)
        #[serde(default)]
        keep: Vec<String>,
    },
    /// the download itself is the file: copied (atomically) to `target`, relative to the play folder
    File {
        target: String,
    },
    /// run the download with `args`; `registry` names the check that says it is installed
    Installer {
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        registry: Option<String>,
    },
    /// the game layer downloads and checks it itself: the launcher only reports it
    Game {
        target: String,
        #[serde(default)]
        present: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Dep {
    pub id: String,
    pub name: String,
    pub why: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub required_when: RequiredWhen,
    /// installed after this one (native settings goes into vise's plugins folder)
    #[serde(default)]
    pub after: Option<String>,
    /// for a moving link (vc++): no sha256 pin, the file must carry a valid Authenticode
    /// signature from this organisation instead
    #[serde(default)]
    pub signer: Option<String>,
    pub install: Install,
    /// files that "remove" deletes (relative to the unzip target, or to the play folder for a
    /// single `File`); empty: no remove button
    #[serde(default)]
    pub uninstall: Vec<String>,
}

pub fn parse_manifest(text: &str) -> Result<Vec<Dep>> {
    let deps: Vec<Dep> = serde_json::from_str(text).context("The add-on list is damaged")?;
    let mut seen = std::collections::BTreeSet::new();
    for d in &deps {
        if !seen.insert(d.id.clone()) {
            bail!("The add-on list has {} twice", d.id);
        }
        if !d.url.starts_with("https://") {
            bail!("{}: downloads are https only", d.id);
        }
        let h = d.sha256.trim();
        if !h.is_empty() && (h.len() != 64 || !h.bytes().all(|b| b.is_ascii_hexdigit())) {
            bail!("{}: the pinned hash is not a sha256", d.id);
        }
        let target = match &d.install {
            Install::Unzip { target, prefix, remove, empty, files, only, keep, .. } => {
                if let Some(pr) = prefix {
                    rel_path(pr).with_context(|| format!("{}: prefix {pr}", d.id))?;
                }
                for (f, h) in files {
                    rel_path(f).with_context(|| format!("{}: {f}", d.id))?;
                    if h.len() != 64 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
                        bail!("{}: the pin of {f} is not a sha256", d.id);
                    }
                }
                for r in remove.iter().chain(empty).chain(only).chain(keep) {
                    rel_path(r).with_context(|| format!("{}: {r}", d.id))?;
                }
                Some(target)
            }
            Install::Game { target, .. } | Install::File { target } => Some(target),
            Install::Installer { .. } => None,
        };
        if let Some(t) = target {
            rel_path(t).with_context(|| format!("{}: {t}", d.id))?;
        }
        if !d.uninstall.is_empty() && !matches!(d.install, Install::Unzip { .. } | Install::File { .. }) {
            bail!("{}: only an unpacked or single-file add-on can be removed", d.id);
        }
        for u in &d.uninstall {
            rel_path(u).with_context(|| format!("{}: {u}", d.id))?;
        }
    }
    Ok(deps)
}

/// What an install is checked against, as one string (also the install record): the zip's
/// sha256, else the file pins. Empty: nothing verified, so nothing is installed.
pub fn pin_of(dep: &Dep) -> String {
    let zip = dep.sha256.trim().to_ascii_lowercase();
    if !zip.is_empty() {
        return zip;
    }
    if let Some(signer) = dep.signer.as_deref().filter(|s| !s.trim().is_empty()) {
        return format!("signed:{}", signer.trim());
    }
    match &dep.install {
        Install::Unzip { files, .. } if !files.is_empty() => {
            files.iter().map(|(f, h)| format!("{f}={}", h.to_ascii_lowercase())).collect::<Vec<_>>().join(";")
        }
        _ => String::new(),
    }
}

pub fn manifest() -> Vec<Dep> {
    parse_manifest(MANIFEST).expect("the built-in add-on list parses")
}

/// A relative path with no `..`, no drive and no root.
fn rel_path(p: &str) -> Result<PathBuf> {
    let path = PathBuf::from(p.replace('/', "\\"));
    if p.is_empty() || path.components().any(|c| !matches!(c, Component::Normal(_))) {
        bail!("Not a plain relative path");
    }
    Ok(path)
}

/// The files an add-on may never write or delete: the daily exe, the daily script and the saves.
pub fn protected(paths: &Paths, path: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let p = norm(path);
    // this install's exe and script, and those of the other layout too (a rig may hold both)
    let mut exact = vec![paths.exe.clone(), paths.src.clone()];
    for (script, exe) in crate::rig::LAYOUTS {
        exact.push(paths.bin.join(script));
        exact.push(paths.bin.join(exe));
    }
    if exact.iter().any(|e| norm(e) == p) {
        return true;
    }
    let data = norm(&paths.play.join("data"));
    p == data || p.starts_with(&(data + "\\"))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Records {
    /// id -> the sha256 that was installed
    installed: BTreeMap<String, String>,
}

fn records_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Causeway").join("addons.json")
}

fn read_records() -> Records {
    fs::read(records_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_record(id: &str, sha: &str) -> Result<()> {
    let mut r = read_records();
    r.installed.insert(id.to_owned(), sha.to_owned());
    save_records(&r)
}

fn forget_record(id: &str) -> Result<()> {
    let mut r = read_records();
    if r.installed.remove(id).is_none() {
        return Ok(());
    }
    save_records(&r)
}

fn save_records(r: &Records) -> Result<()> {
    let path = records_path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&path, serde_json::to_vec_pretty(r)?).context("Writing the add-on record")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Installed,
    Missing,
    Update,
    WaitingForHash,
    /// fetched by the game on its first start
    ByGame,
    DifferentBuild,
    Unverified,
    Disabled,
    DxgiInUse,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DepView {
    pub id: String,
    pub name: String,
    pub why: String,
    pub size: u64,
    pub status: Status,
    /// needed with the switches as they are now (never true for an optional add-on)
    pub needed: bool,
    /// an add-on nothing ever requires: it shows in settings, never in the intro check
    pub optional: bool,
    pub by_game: bool,
    /// it has a remove button (installed, and the manifest lists what to delete)
    pub removable: bool,
    pub package: Option<receipt::PackageInfo>,
}

/// Which `required_when` hold with the current choices: (multiplayer, in-game menu).
pub fn switches_on(daily: Option<&Daily>, state: &State) -> (bool, bool) {
    let Some(daily) = daily else { return (false, true) };
    let set = |name: &str| state.effective(daily, name).filter(|v| v.on).map(|v| v.val.trim_matches('"').to_owned());
    let multiplayer = crate::varweather::multiplayer_on(daily, state);
    // VISE and NativeSettings remain required unless LARP_VISE is turned off,
    // independent of the legacy F10 overlay switch (LARP_MENU).
    let menu = set("LARP_VISE").as_deref() != Some("0");
    (multiplayer, menu)
}

pub fn needed(dep: &Dep, multiplayer: bool, menu: bool, weather: bool) -> bool {
    match dep.required_when {
        RequiredWhen::Always => true,
        RequiredWhen::Multiplayer => multiplayer,
        RequiredWhen::Menu => menu,
        RequiredWhen::Weather => weather,
        RequiredWhen::Optional => false,
    }
}

fn present(paths: &Paths, dep: &Dep) -> bool {
    match &dep.install {
        Install::Unzip { target, present, .. } | Install::Game { target, present } => {
            let dir = paths.play.join(target.replace('/', "\\"));
            if present.is_empty() {
                dir.is_dir()
            } else {
                present.iter().all(|f| dir.join(f).is_file())
            }
        }
        Install::File { target } => match rel_path(target) {
            Ok(rel) => paths.play.join(rel).is_file(),
            Err(_) => false,
        },
        Install::Installer { registry, .. } => registry.as_deref().is_some_and(registry_installed),
    }
}

/// The status of each add-on, from the files and the install record. Pure, for the tests.
pub fn status_of(dep: &Dep, is_present: bool, record: Option<&str>) -> Status {
    if matches!(dep.install, Install::Game { .. }) {
        return if is_present { Status::Installed } else { Status::ByGame };
    }
    let pin = pin_of(dep);
    match (is_present, record) {
        (true, Some(r)) if !pin.is_empty() && r != pin => Status::Update,
        (true, _) => Status::Installed,
        (false, _) if pin.is_empty() => Status::WaitingForHash,
        (false, _) => Status::Missing,
    }
}

/// Whether the pinned files of an unpacked add-on that are there hash to their pins:
/// Some(true/false), or None when there is nothing to check (no file pins). A pinned file
/// that is not there counts as not matching.
fn present_pins_match(paths: &Paths, dep: &Dep) -> Option<bool> {
    let Install::Unzip { target, files, .. } = &dep.install else { return None };
    if files.is_empty() {
        return None;
    }
    let dir = paths.play.join(rel_path(target).ok()?);
    let mut ok = true;
    for (f, want) in files {
        let p = vise::destination(paths, &dir.join(rel_path(f).ok()?)).ok()?;
        if !p.is_file() {
            return Some(false);
        }
        match net::sha256_file(&p, |_| {}, &|| false) {
            Ok(got) if got.eq_ignore_ascii_case(want) => {}
            _ => ok = false,
        }
    }
    Some(ok)
}

/// Status at `paths`: `status_of`, except a present unpacked add-on whose pinned files are
/// on disk and hash wrong reads Update (and right reads Installed) even with no install
/// record, so a manually installed old core (say VISE 0.3.2) is offered its update instead
/// of passing as current.
fn status_at(paths: &Paths, dep: &Dep, is_present: bool, record: Option<&str>) -> Status {
    match (is_present, present_pins_match(paths, dep)) {
        (true, Some(true)) => Status::Installed,
        (true, Some(false)) => Status::Update,
        _ => status_of(dep, is_present, record),
    }
}

/// Keep the Add-ons list consistent with the co-op panel. Two files with the right names
/// can still belong to another build. Only the co-op helper manages this download.
fn multiplayer_status(status: crate::coop_recap::SixmInstallStatus) -> Status {
    use crate::coop_recap::SixmInstallStatus as S;
    match status {
        S::Pinned => Status::Installed,
        S::Missing => Status::ByGame,
        S::OlderOrDifferent => Status::DifferentBuild,
        S::Unknown => Status::Unverified,
    }
}

/// Folder shortcuts only expose existing directories in the bundled layout.
/// Do not follow a link, open an add-on file or create a missing folder.
pub fn addon_folder(play: &Path, id: &str) -> Result<PathBuf> {
    let relative = match id {
        "vise" => "bin/vise",
        "native-settings" => "bin/vise/plugins",
        "streamline" => "bin/streamline",
        "sdl3" | "vi-ultrawide" => "bin",
        "sixm" => "bin/mods",
        "variable-weather" => "mods-weather",
        "frame-warp-runtime" => "bin/dlss",
        _ => bail!("Unknown add-on folder."),
    };
    let dir = play.join(relative);
    if !deploy::plain(play, &dir)?.is_some_and(|m| m.is_dir()) {
        bail!("The bundled folder is missing. Refresh Add-ons and check the installation.");
    }
    Ok(dir)
}

#[test]
fn guide_accepts_only_installed_addon_folders() {
    let root = std::env::temp_dir().join(format!(
        "cw-guide-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    for id in [
        "",
        "bin",
        "vise",
        "streamline",
        "bin/vise",
        "../",
        "vise/../../logs",
        "vise:stream",
    ] {
        assert!(addon_folder(&root, id).is_err());
    }
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    std::fs::create_dir(root.join("bin")).unwrap();
    let plugin = root.join("bin/vise");
    std::fs::write(&plugin, "test").unwrap();
    assert!(addon_folder(&root, "vise").is_err());
    std::fs::remove_file(&plugin).unwrap();
    std::fs::create_dir(&plugin).unwrap();
    assert_eq!(addon_folder(&root, "vise").unwrap(), plugin);
    assert!(addon_folder(&root, "native-settings").is_err());
    std::fs::remove_dir(&plugin).unwrap();
    std::fs::remove_dir(root.join("bin")).unwrap();
    std::fs::remove_dir(root).unwrap();
}

pub fn list(paths: &Paths) -> Vec<DepView> {
    let daily = paths.read_daily().ok();
    let state = daily.as_ref().map(|d| paths.load_state(d)).unwrap_or_default();
    let (multiplayer, menu) = switches_on(daily.as_ref(), &state);
    let weather = daily.as_ref().is_some_and(|d| crate::varweather::chosen(&state) && !crate::varweather::multiplayer_on(d, &state));
    let records = read_records();
    manifest()
        .into_iter()
        .map(|d| {
            let mut is_present = present(paths, &d);
            let native_disabled = d.id == "native-settings" && !is_present &&
                paths.bin.join("vise/plugins/.disabled/NativeSettings.asi").is_file();
            is_present |= native_disabled;
            let status = if d.id == ultrawide::ID {
                ultrawide::status(&paths.bin, &d)
            } else if d.id == "sixm" {
                let mods = daily.as_ref().and_then(|day| state.effective(day, "LARP_MODS"))
                    .filter(|v| v.on).map(|v| v.val.to_owned());
                let dir = crate::coop_recap::resolve_mods_dir(&paths.bin, mods.as_deref());
                multiplayer_status(crate::coop_recap::sixm_install_status(&dir))
            } else {
                status_at(paths, &d, is_present, records.installed.get(&d.id).map(String::as_str))
            };
            DepView {
                package: receipt::describe(&d).ok(),
                needed: !native_disabled && needed(&d, multiplayer, menu, weather),
                optional: d.required_when == RequiredWhen::Optional,
                by_game: matches!(d.install, Install::Game { .. }),
                removable: if d.id == ultrawide::ID { status == Status::Installed } else { is_present && !d.uninstall.is_empty() },
                id: d.id,
                name: d.name,
                why: if status == Status::DxgiInUse {
                    "A different dxgi.dll, a second copy or a loader install is present. Causeway leaves those files alone.".into()
                } else if native_disabled {
                    "Disabled in VISE mods. Updating keeps it off.".into()
                } else { d.why },
                size: d.size,
                status,
            }
        })
        .collect()
}

static FILES: Mutex<()> = Mutex::new(());

/// Serialize add-on changes with each other and game start. Never queue a
/// click behind a long download and then launch after the player has left.
pub fn exclusive() -> Result<MutexGuard<'static, ()>> {
    FILES.try_lock().map_err(|_| anyhow::anyhow!("Finish the current add-on change or game start first."))
}

fn edit_guard() -> Result<MutexGuard<'static, ()>> {
    let guard = exclusive()?;
    if crate::rig::game_running() || crate::precompile::active() {
        bail!("Close the game and finish shader preparation before changing add-ons.");
    }
    Ok(guard)
}

/// Downloads, checks and installs one add-on. `progress(done, total)` while downloading.
/// On any failure what was there stays.
pub fn install(paths: &Paths, id: &str, progress: impl FnMut(u64, u64)) -> Result<String> {
    let _guard = edit_guard()?;
    install_inner(paths, id, progress)
}

fn install_inner(paths: &Paths, id: &str, progress: impl FnMut(u64, u64)) -> Result<String> {
    let dep = manifest().into_iter().find(|d| d.id == id).context("Unknown add-on")?;
    if id == ultrawide::ID {
        match ultrawide::status(&paths.bin, &dep) {
            Status::Disabled => return ultrawide::toggle(&paths.bin, &dep, true),
            Status::Installed => return Ok("VI-Ultrawide is already enabled".into()),
            Status::Missing => {}
            _ => bail!("Check for a different DXGI file or loader before installing VI-Ultrawide"),
        }
    }
    if matches!(dep.install, Install::Game { .. }) {
        bail!("The game fetches {} itself on its first start", dep.name);
    }
    // refused before any download: nothing is installed without a verified hash
    let pin = pin_of(&dep);
    if pin.is_empty() {
        bail!("Waiting for a verified hash");
    }
    if let Some(after) = &dep.after {
        let first = manifest().into_iter().find(|d| &d.id == after).context("The add-on list is damaged")?;
        if !present(paths, &first) {
            bail!("Install {} first", first.name);
        }
    }
    let file = dep.url.rsplit('/').next().filter(|n| !n.is_empty() && !n.contains('\\')).unwrap_or("download.bin");
    // a fresh folder under %LOCALAPPDATA% with an unpredictable name (an installer may run elevated
    // from it); removed with its files when this returns
    crate::update::sweep_private("addons");
    let dir = crate::update::PrivateDir::new("addons")?;
    let dl = dir.path().join(file);
    let actual = net::download(&dep.url, &dl, dep.size.saturating_mul(4).max(1 << 20), progress, || false)?;
    if !dep.sha256.trim().is_empty() {
        if let Err(e) = net::verify_sha256(&dep.sha256, &actual) {
            let _ = fs::remove_file(&dl);
            return Err(e);
        }
    }
    if let Some(signer) = dep.signer.as_deref().filter(|s| !s.trim().is_empty()) {
        if let Err(e) = verify_signer(&dl, signer.trim()) {
            let _ = fs::remove_file(&dl);
            return Err(e);
        }
    }
    // Play might also have been started outside the launcher during a download.
    if crate::rig::game_running() || crate::precompile::active() {
        bail!("The game started. Close it and try the download again.");
    }
    let result = match &dep.install {
        Install::Unzip { target, prefix, remove, empty, files, only, keep, .. } => {
            // the whole zip was checked (its sha256 or its signature): every file in it is known
            let whole = !dep.sha256.trim().is_empty() || dep.signer.as_deref().is_some_and(|s| !s.trim().is_empty());
            unzip_picked(paths, &dl, target, remove, empty, files, whole, only, keep, prefix.as_deref())
        }
        Install::File { .. } if id == ultrawide::ID => ultrawide::install(&paths.bin, &dep, &dl),
        Install::File { target } => copy_verified_file(paths, &dl, target),
        Install::Installer { args, .. } => run_installer(&dl, args),
        Install::Game { .. } => unreachable!(),
    };
    let _ = fs::remove_file(&dl);
    result?;
    write_record(&dep.id, &pin)?;
    Ok(format!("{} installed", dep.name))
}

/// Deletes the files an add-on lists under `uninstall` (and its folder once empty), then its
/// record. Never while the game runs, never a protected file.
pub fn remove(paths: &Paths, id: &str, clear_settings: bool) -> Result<String> {
    let _guard = edit_guard()?;
    remove_inner(paths, id, clear_settings)
}

fn remove_inner(paths: &Paths, id: &str, clear_settings: bool) -> Result<String> {
    let dep = manifest().into_iter().find(|d| d.id == id).context("Unknown add-on")?;
    if id == ultrawide::ID {
        return ultrawide::toggle(&paths.bin, &dep, false);
    }
    if dep.uninstall.is_empty() {
        bail!("{} can't be removed here", dep.name);
    }
    let files = receipt::removal(&dep, clear_settings)?;
    match &dep.install {
        Install::Unzip { target, .. } => delete_listed(paths, target, &files)?,
        // a single-file add-on lists paths relative to the play folder (its one file)
        Install::File { .. } => delete_file_listed(paths, &files)?,
        _ => bail!("{} can't be removed here", dep.name),
    }
    forget_record(&dep.id)?;
    Ok(format!("{} removed", dep.name))
}

/// Use the install transaction for removals too. It checks the entire list,
/// including junctions and file types, before moving even the first file.
fn delete_file_listed(paths: &Paths, files: &[String]) -> Result<()> {
    let mut checked = Vec::new();
    let mut parents = Vec::new();
    for file in files {
        let p = paths.play.join(rel_path(file)?);
        if protected(paths, &p) {
            continue;
        }
        checked.push(file.clone());
        if let Some(dir) = p.parent().filter(|d| *d != paths.play) {
            parents.push(dir.to_path_buf());
        }
    }
    let mut stage = deploy::Stage::new(&paths.play)?;
    deploy::apply(&mut stage, paths, &paths.play, &[], &[], &checked)?;
    for dir in parents {
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

fn delete_listed(paths: &Paths, target: &str, files: &[String]) -> Result<()> {
    let dir = paths.play.join(rel_path(target)?);
    if protected(paths, &dir) {
        bail!("That folder is never written");
    }
    let mut stage = deploy::Stage::new(&paths.play)?;
    deploy::apply(&mut stage, paths, &dir, &[], &[], files)?;
    // An existing settings file or any unlisted file keeps the folder alive.
    let _ = fs::remove_dir(&dir);
    Ok(())
}

/// Windows' own Authenticode check: the signature must be Valid and the signer's organisation
/// (O=) must be exactly `signer`.
fn verify_signer(file: &Path, signer: &str) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let script = "$s = Get-AuthenticodeSignature -LiteralPath $env:CW_SIGNED_FILE; \
                  $o = ''; if ($s.SignerCertificate) { $o = $s.SignerCertificate.GetNameInfo([System.Security.Cryptography.X509Certificates.X509NameType]::SimpleName, $false); \
                  if ($s.SignerCertificate.Subject -match 'O=\"?([^,\"]+)') { $o = $Matches[1] } }; \
                  Write-Output (\"$($s.Status)|$o\")";
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("CW_SIGNED_FILE", file)
        .creation_flags(0x0800_0000)
        .output()
        .context("Could not check the download's signature")?;
    signer_ok(&String::from_utf8_lossy(&out.stdout), signer)
}

/// "Valid|Microsoft Corporation" from the check above
fn signer_ok(line: &str, signer: &str) -> Result<()> {
    let line = line.trim();
    let (status, org) = line.split_once('|').unwrap_or((line, ""));
    if status.trim() != "Valid" {
        bail!("The download is not properly signed ({})", status.trim().to_lowercase());
    }
    if org.trim() != signer {
        bail!("The download is signed by someone else");
    }
    Ok(())
}

/// What an add-on zip may unpack to at most, per file and in all: far above any add-on, far
/// below what a damaged or hostile zip could otherwise make the launcher hold.
#[cfg(not(test))]
const MAX_UNPACKED: u64 = 512 << 20;
/// small in tests, so the too-big case is quick to build
#[cfg(test)]
const MAX_UNPACKED: u64 = 20 << 20; // fits the 16.1 MiB VISE archive fixture

/// Same path, whatever the case and slashes.
fn same_rel(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    n(a) == n(b)
}

/// Does `kept` spare `rel`: the file itself, or anything under a kept folder
/// (so `plugins/locales` spares every locale file under it, present or added later).
fn keep_covers(kept: &Path, rel: &Path) -> bool {
    let n = kept.components().count();
    rel.components().count() >= n
        && same_rel(kept, &rel.iter().take(n).collect::<PathBuf>())
}

/// Unpacks into a fresh folder beside the target first, so a broken zip leaves the target as it
/// was, then copies over. One top folder shared by every entry is dropped. `whole_zip_checked`
/// false (only file pins): a file without a pin that would be copied stops the install.
/// Files already in the target that the zip does not carry are left alone unless `remove` or
/// `empty` names them: unpacking never deletes extra files on its own.
#[cfg(test)]
pub fn unzip_into(
    paths: &Paths,
    zip_path: &Path,
    target: &str,
    remove: &[String],
    empty: &[String],
    pins: &BTreeMap<String, String>,
    whole_zip_checked: bool,
) -> Result<()> {
    unzip_picked(paths, zip_path, target, remove, empty, pins, whole_zip_checked, &[], &[], None)
}

/// `unzip_into`, plus `only` (when not empty, the zip's other files are never unpacked),
/// `keep` (files or folders not written over once the target has them) and `prefix`
/// (only entries under this zip folder are unpacked, with it stripped; the other paths
/// stay relative to the stripped root). `prefix` is a plain relative path: no `..`,
/// drive or root, checked by `rel_path` before anything is staged.
#[allow(clippy::too_many_arguments)]
pub fn unzip_picked(
    paths: &Paths,
    zip_path: &Path,
    target: &str,
    remove: &[String],
    empty: &[String],
    pins: &BTreeMap<String, String>,
    whole_zip_checked: bool,
    only: &[String],
    keep: &[String],
    prefix: Option<&str>,
) -> Result<()> {
    let target_dir = paths.play.join(rel_path(target)?);
    if protected(paths, &target_dir) {
        bail!("That folder is never written");
    }
    let kept: Vec<PathBuf> = keep.iter().map(|k| rel_path(k)).collect::<Result<_>>()?;
    // a plain relative folder inside the zip (no traversal, drive or root), or none
    let prefix_dir: Option<PathBuf> = prefix.map(rel_path).transpose()?;
    let mut transaction = deploy::Stage::new(&paths.play)?;
    let stage = transaction.incoming();
    let managed_vise = target_dir == paths.bin.join("vise");
    let staged = (|| -> Result<Vec<PathBuf>> {
        let f = fs::File::open(zip_path).context("Opening the download")?;
        let mut zip = zip::ZipArchive::new(f).context("The download is not a ZIP")?;
        let mut names = Vec::new();
        for i in 0..zip.len() {
            let entry = zip.by_index(i)?;
            let rel = entry.enclosed_name().context("The ZIP has an unsafe path")?;
            names.push((i, rel, entry.is_dir()));
        }
        // an explicit prefix wins: only what is under it is unpacked, stripped of it.
        // without one, a single top folder shared by every entry is dropped, as before.
        let top = if prefix_dir.is_some() {
            None
        } else {
            common_top(&names.iter().map(|(_, r, _)| r.clone()).collect::<Vec<_>>())
        };
        let pinned: Vec<PathBuf> = pins.keys().map(|k| rel_path(k)).collect::<Result<_>>()?;
        let removed: Vec<PathBuf> = remove.iter().map(|k| rel_path(k)).collect::<Result<_>>()?;
        let emptied: Vec<PathBuf> = empty.iter().map(|k| rel_path(k)).collect::<Result<_>>()?;
        let picked: Vec<PathBuf> = only.iter().map(|k| rel_path(k)).collect::<Result<_>>()?;
        let mut files = Vec::new();
        let mut total = 0u64;
        for (i, rel, is_dir) in names {
            let rel = match &prefix_dir {
                // entries outside the prefix are never unpacked; the prefix folder itself
                // strips to nothing and is skipped below
                Some(pr) => match rel.strip_prefix(pr) {
                    Ok(r) => r.to_path_buf(),
                    Err(_) => continue,
                },
                None => match &top {
                    Some(t) => rel.strip_prefix(t).map(Path::to_path_buf).unwrap_or(rel),
                    None => rel,
                },
            };
            // belt and braces on top of the zip's enclosed names and the checked prefix
            if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
                bail!("The ZIP has an unsafe path, so it was not used");
            }
            if rel.as_os_str().is_empty() {
                continue;
            }
            if managed_vise && !vise::runtime_file(&rel) { continue; }
            if rel.iter().any(|p| {
                let name = p.to_string_lossy();
                name.contains(':') || name.ends_with([' ', '.'])
            }) {
                bail!("The ZIP has an unsafe name.");
            }
            let out = stage.join(&rel);
            if !picked.is_empty() && (is_dir || !picked.iter().any(|p| same_rel(p, &rel))) {
                continue;
            }
            if is_dir {
                fs::create_dir_all(&out)?;
                continue;
            }
            if !whole_zip_checked {
                // dropped after the copy anyway: never copied in the first place
                let dropped = removed.iter().any(|r| same_rel(r, &rel))
                    || emptied.iter().any(|e| rel.components().count() > e.components().count() && same_rel(e, &rel.iter().take(e.components().count()).collect::<PathBuf>()));
                if dropped {
                    continue;
                }
                if !pinned.iter().any(|p| same_rel(p, &rel)) {
                    bail!("The ZIP has {} without a pin, so it was not used", rel.display());
                }
            }
            if let Some(d) = out.parent() {
                fs::create_dir_all(d)?;
            }
            let entry = zip.by_index(i)?;
            let left = MAX_UNPACKED - total;
            if entry.size() > left {
                bail!("The ZIP unpacks to more than expected, so it was not used");
            }
            let mut w = fs::File::create(&out).with_context(|| format!("Writing {}", out.display()))?;
            let n = std::io::copy(&mut entry.take(left + 1), &mut w).context("The ZIP is damaged")?;
            if n > left {
                bail!("The ZIP unpacks to more than expected, so it was not used");
            }
            total += n;
            files.push(rel);
        }
        if files.is_empty() {
            bail!("The ZIP is empty");
        }
        // the pinned files, checked before anything is copied
        for (f, want) in pins {
            let staged = stage.join(rel_path(f)?);
            if !staged.is_file() {
                bail!("The ZIP has no {f}, so it was not used");
            }
            let got = net::sha256_file(&staged, |_| {}, &|| false)?;
            net::verify_sha256(want, &got).map_err(|_| anyhow::anyhow!("{f} does not match its hash, so it was not used"))?;
        }
        Ok(files)
    })();
    let files = staged?;
    deploy::apply(&mut transaction, paths, &target_dir, &files, &kept, remove)?;
    for e in empty {
        let p = target_dir.join(rel_path(e)?);
        if protected(paths, &p) {
            continue;
        }
        deploy::plain(&paths.play, &p)?;
        if p.is_dir() {
            for item in fs::read_dir(&p)?.flatten() {
                let ip = item.path();
                if ip.is_dir() { fs::remove_dir_all(&ip)? } else { fs::remove_file(&ip)? }
            }
        } else {
            fs::create_dir_all(&p)?;
        }
    }
    Ok(())
}

/// The one top folder every entry sits in, when there is one and at least one entry under it.
fn common_top(names: &[PathBuf]) -> Option<PathBuf> {
    let first = names.iter().find_map(|n| n.components().next())?;
    let top = PathBuf::from(first.as_os_str());
    let all_under = names.iter().all(|n| n.starts_with(&top));
    let any_deeper = names.iter().any(|n| n.components().count() > 1);
    (all_under && any_deeper).then_some(top)
}

/// Copies one already-downloaded, already-verified file to target (relative to the play
/// folder) beside itself first: a .part copy is synced, then renamed over the target, so a
/// failure at any point leaves the file that was there untouched. Never a protected file.
pub fn copy_verified_file(paths: &Paths, src: &Path, target: &str) -> Result<()> {
    let dest = paths.play.join(rel_path(target)?);
    if protected(paths, &dest) {
        bail!("That folder is never written");
    }
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).with_context(|| format!("Making {}", dir.display()))?;
    }
    let part = dest.with_file_name(format!(
        "{}.part",
        dest.file_name().and_then(|n| n.to_str()).unwrap_or("file")
    ));
    let copied = (|| -> Result<()> {
        let mut from = fs::File::open(src).with_context(|| format!("Opening {}", src.display()))?;
        let mut to = fs::File::create(&part).with_context(|| format!("Writing {}", part.display()))?;
        std::io::copy(&mut from, &mut to).with_context(|| format!("Writing {}", part.display()))?;
        to.sync_all().with_context(|| format!("Writing {}", part.display()))?;
        drop(to);
        fs::rename(&part, &dest).with_context(|| format!("Writing {}", dest.display()))?;
        Ok(())
    })();
    if copied.is_err() {
        let _ = fs::remove_file(&part);
    }
    copied
}

/// Runs an installer that asks windows for permission itself, and waits for it.
fn run_installer(exe: &Path, args: &[String]) -> Result<()> {
    let quote = |s: &str| s.replace('\'', "''");
    let list = args.iter().map(|a| format!("'{}'", quote(a))).collect::<Vec<_>>().join(",");
    let arg_part = if list.is_empty() { String::new() } else { format!(" -ArgumentList {list}") };
    let script = format!(
        // a refused prompt leaves $p empty, and `exit $null` is 0: it reads as cancelled instead
        "$ErrorActionPreference = 'Stop'; try {{ $p = Start-Process -FilePath '{}'{arg_part} -Verb RunAs -Wait -PassThru }} catch {{ exit 1223 }}; if (-not $p) {{ exit 1223 }}; exit $p.ExitCode",
        quote(&exe.display().to_string())
    );
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .status()
        .context("Starting the installer")?;
    match status.code() {
        // 3010: done, a restart finishes it. 1638: a newer one is already there
        Some(0 | 3010 | 1638) => Ok(()),
        Some(1602 | 1223) => bail!("The install was cancelled"),
        Some(c) => bail!("The installer stopped with code {c}"),
        None => bail!("The installer did not finish"),
    }
}

/// `HKLM\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64`, Installed = 1.
#[cfg(windows)]
fn registry_installed(which: &str) -> bool {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::HSTRING;
    if which != "vcredist_x64" {
        return false;
    }
    let key = HSTRING::from(r"SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64");
    let name = HSTRING::from("Installed");
    let mut value: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &key,
            &name,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size as *mut u32),
        )
    };
    ok.is_ok() && value == 1
}

// ---- sixm's own switches: marker files in its data folder, as sixm reads them ----

/// %LOCALAPPDATA%\larp\mods-data\sixm, where sixm keeps its settings on this layer.
pub fn sixm_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("larp").join("mods-data").join("sixm")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SixmOptions {
    /// no no-update.txt: sixm updates itself from its github release, so friends match
    pub keep_updated: bool,
    /// no no-autojoin.txt: sixm joins the last server once the world is up
    pub rejoin: bool,
}

fn marker(which: &str) -> Result<&'static str> {
    match which {
        "keep-updated" => Ok("no-update.txt"),
        "rejoin" => Ok("no-autojoin.txt"),
        _ => bail!("Unknown sixm switch"),
    }
}

pub fn sixm_options_at(dir: &Path) -> SixmOptions {
    SixmOptions { keep_updated: !dir.join("no-update.txt").exists(), rejoin: !dir.join("no-autojoin.txt").exists() }
}

/// on removes the marker file, off writes an empty one. Nothing else in the folder is touched.
pub fn set_sixm_option_at(dir: &Path, which: &str, on: bool) -> Result<SixmOptions> {
    let file = dir.join(marker(which)?);
    if on {
        if file.exists() {
            fs::remove_file(&file).with_context(|| format!("Deleting {}", file.display()))?;
        }
    } else {
        fs::create_dir_all(dir).with_context(|| format!("Making {}", dir.display()))?;
        fs::write(&file, b"").with_context(|| format!("Writing {}", file.display()))?;
    }
    Ok(sixm_options_at(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_parses() {
        let deps = manifest();
        let ids: Vec<_> = deps.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["vcredist", "frame-warp-runtime", "streamline", "sdl3", "vi-ultrawide", "vise", "native-settings", "sixm", "variable-weather"]);
        let sl = deps.iter().find(|d| d.id == "streamline").unwrap();
        assert_eq!(sl.required_when, RequiredWhen::Optional);
        assert!(matches!(&sl.install, Install::Unzip { target, prefix, only, .. }
            if target == "bin/streamline" && prefix.as_deref() == Some("bin/x64") && only.contains(&"nvngx_dlss.dll".to_owned())));
        assert!(matches!(&deps.iter().find(|d| d.id == "sdl3").unwrap().install, Install::Unzip { target, .. } if target == "bin"));
        let vise = deps.iter().find(|d| d.id == "vise").unwrap();
        assert_eq!(vise.required_when, RequiredWhen::Menu);
        assert!(matches!(&vise.install, Install::Unzip { target, prefix, remove, empty, .. }
            if target == "bin/vise" && prefix.as_deref() == Some("VISE-Runner-Bundle-0.9.1-windows-x64")
                && remove == &["xinput1_4.dll"] && empty.is_empty()));
        assert!(matches!(&deps[0].install, Install::Installer { args, .. } if args == &["/install", "/quiet", "/norestart"]));
        assert!(matches!(deps.iter().find(|d| d.id == "sixm").unwrap().install, Install::Game { .. }));
        assert_eq!(deps.iter().find(|d| d.id == "native-settings").unwrap().after.as_deref(), Some("vise"));
    }

    #[test]
    fn bad_manifests_are_refused() {
        let one = |extra: &str| {
            format!(r#"[{{"id":"a","name":"a","why":"","url":"https://x/a.zip","sha256":"","size":1,"required_when":"always","install":{{"kind":"unzip","target":"{extra}"}}}}]"#)
        };
        assert!(parse_manifest(&one("bin/a")).is_ok());
        assert!(parse_manifest(&one("../a")).is_err());
        assert!(parse_manifest(&one("C:/a")).is_err());
        assert!(parse_manifest(&one("")).is_err());
        assert!(parse_manifest(&one("bin/a").replace("https://", "http://")).is_err());
        assert!(parse_manifest(&one("bin/a").replace(r#""sha256":"""#, r#""sha256":"12""#)).is_err());
        assert!(parse_manifest("not json").is_err());
    }

    #[test]
    fn an_empty_hash_is_never_installed() {
        // vc++ is checked by its microsoft signature, not a pin (aka.ms moves)
        let dep = manifest().into_iter().find(|d| d.id == "vcredist").unwrap();
        assert_eq!(pin_of(&dep), "signed:Microsoft Corporation");
        assert!(signer_ok("Valid|Microsoft Corporation", "Microsoft Corporation").is_ok());
        assert!(signer_ok("NotSigned|", "Microsoft Corporation").is_err());
        assert!(signer_ok("HashMismatch|Microsoft Corporation", "Microsoft Corporation").is_err());
        assert!(signer_ok("Valid|Evil Corp", "Microsoft Corporation").is_err());
        let paths = Paths::at(std::env::temp_dir().join("causeway-deps-none"));
        let e = install_inner(&paths, "sixm", |_, _| {}).unwrap_err().to_string();
        assert!(e.contains("fetches"), "{e}");
    }

    #[test]
    fn multiplayer_badges_use_the_same_checks_as_the_coop_panel() {
        use crate::coop_recap::SixmInstallStatus as S;
        assert_eq!(multiplayer_status(S::Pinned), Status::Installed);
        assert_eq!(multiplayer_status(S::OlderOrDifferent), Status::DifferentBuild);
        assert_eq!(multiplayer_status(S::Missing), Status::ByGame);
        assert_eq!(multiplayer_status(S::Unknown), Status::Unverified);
    }

    #[test]
    fn statuses() {
        let mut dep = manifest().into_iter().find(|d| d.id == "vise").unwrap();
        // pinned by the whole zip (every file in it is then known)
        assert!(pin_of(&dep).starts_with("22237d6a"));
        assert_eq!(status_of(&dep, false, None), Status::Missing);
        assert_eq!(status_of(&dep, true, Some(&pin_of(&dep))), Status::Installed);
        assert_eq!(status_of(&dep, true, Some("vise_core.dll=old")), Status::Update);
        assert_eq!(status_of(&dep, true, Some("b4ca6e45c62f8eab523cbfc78bdc386831e7e908ee271f745964c14f002515ae")), Status::Update);
        // a 0.3.2 install recorded by the old pin (zip hash, or file pin) reads as Update on 0.9.1
        assert_eq!(status_of(&dep, true, Some("0041315ed9634add93ee2ebeb27105f3e9d0e62cf5c114d355ac969be8e21c42")), Status::Update);
        assert_eq!(status_of(&dep, true, Some("vise_core.dll=731b0ae52c22bad6e3ff7e26ab197dabdb270aedfc12dbc8c501d362eeebc274")), Status::Update);
        assert_eq!(status_of(&dep, true, None), Status::Installed);
        dep.sha256 = "a".repeat(64);
        assert_eq!(status_of(&dep, false, None), Status::Missing);
        assert_eq!(status_of(&dep, true, Some(&"a".repeat(64))), Status::Installed);
        assert_eq!(status_of(&dep, true, Some(&"b".repeat(64))), Status::Update);
        let sixm = manifest().into_iter().find(|d| d.id == "sixm").unwrap();
        assert_eq!(status_of(&sixm, false, None), Status::ByGame);
        assert!(needed(&sixm, true, false, false) && !needed(&sixm, false, true, true));
    }

    #[test]
    fn the_daily_exe_script_and_saves_are_protected() {
        let paths = Paths::at(PathBuf::from(r"C:\Rig"));
        assert!(protected(&paths, Path::new(r"C:\Rig\play\bin\larp-200-fix.exe")));
        assert!(protected(&paths, Path::new(r"C:\Rig\play\bin\larp.exe")));
        assert!(protected(&paths, Path::new(r"C:\Rig\play\bin\launch.ps1")));
        assert!(protected(&paths, Path::new(r"c:\rig\play\bin\LAUNCH-200-FIX.ps1")));
        assert!(protected(&paths, Path::new(r"C:\Rig\play\data")));
        assert!(protected(&paths, Path::new(r"C:\Rig\play\data\slot1\save.bin")));
        assert!(!protected(&paths, Path::new(r"C:\Rig\play\database")));
        assert!(!protected(&paths, Path::new(r"C:\Rig\play\bin\vise\vise_core.dll")));
    }

    #[test]
    fn zips_unpack_over_the_target_and_clean_up() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("causeway-deps-zip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::at(root.clone());
        let vise = paths.play.join("bin").join("vise");
        fs::create_dir_all(vise.join("plugins")).unwrap();
        fs::write(vise.join("keep.txt"), "mine").unwrap();
        fs::write(vise.join("plugins").join("old.asi"), "old").unwrap();
        let zip_path = root.join("v.zip");
        {
            let mut z = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            for (n, body) in [("VISE/vise_core.dll", "core"), ("VISE/xinput1_4.dll", "x"), ("VISE/plugins/sample.asi", "s")] {
                z.start_file(n, o).unwrap();
                z.write_all(body.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        let none = BTreeMap::new();
        // a wrong pin: nothing is copied
        let bad = BTreeMap::from([("vise_core.dll".to_owned(), "0".repeat(64))]);
        let e = unzip_into(&paths, &zip_path, "bin/vise", &[], &[], &bad, true).unwrap_err().to_string();
        assert!(e.contains("does not match"), "{e}");
        assert!(!vise.join("vise_core.dll").exists());
        let missing = BTreeMap::from([("other.dll".to_owned(), "0".repeat(64))]);
        assert!(unzip_into(&paths, &zip_path, "bin/vise", &[], &[], &missing, true).is_err());
        // sha256("core")
        let good = BTreeMap::from([("vise_core.dll".to_owned(), net::sha256_file(&{ let p = root.join("core.txt"); fs::write(&p, "core").unwrap(); p }, |_| {}, &|| false).unwrap())]);
        // file pins only: an unpinned file that would be copied stops the install, nothing lands
        let e = unzip_into(&paths, &zip_path, "bin/vise", &[], &[], &good, false).unwrap_err().to_string();
        assert!(e.contains("without a pin"), "{e}");
        assert!(!vise.join("vise_core.dll").exists() && !vise.join("xinput1_4.dll").exists());
        assert!(!paths.play.join("bin").join("vise.causeway-new").exists());
        // the unpinned files are the ones remove/empty drop: they are skipped, not copied
        unzip_into(&paths, &zip_path, "bin/vise", &["xinput1_4.dll".into()], &["plugins".into()], &good, false).unwrap();
        assert_eq!(fs::read_to_string(vise.join("vise_core.dll")).unwrap(), "core");
        assert_eq!(fs::read_to_string(vise.join("keep.txt")).unwrap(), "mine");
        assert!(!vise.join("xinput1_4.dll").exists());
        assert!(vise.join("plugins").is_dir());
        assert_eq!(fs::read_dir(vise.join("plugins")).unwrap().count(), 0);
        assert!(!paths.play.join("bin").join("vise.causeway-new").exists());
        // a broken zip leaves the folder as it was
        fs::write(&zip_path, b"not a zip").unwrap();
        assert!(unzip_into(&paths, &zip_path, "bin/vise", &[], &[], &none, true).is_err());
        assert_eq!(fs::read_to_string(vise.join("vise_core.dll")).unwrap(), "core");
        // the saves folder is never a target
        assert!(unzip_into(&paths, &zip_path, "data", &[], &[], &none, true).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_zip_that_unpacks_too_big_is_refused_before_anything_is_copied() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("causeway-deps-bomb-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::at(root.clone());
        fs::create_dir_all(&paths.play).unwrap();
        let zip_path = root.join("b.zip");
        {
            let mut z = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
            let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            z.start_file("big.bin", o).unwrap();
            let chunk = vec![0u8; 1 << 20];
            for _ in 0..(MAX_UNPACKED >> 20) + 1 {
                z.write_all(&chunk).unwrap();
            }
            z.finish().unwrap();
        }
        let e = unzip_into(&paths, &zip_path, "bin/x", &[], &[], &BTreeMap::new(), true).unwrap_err().to_string();
        assert!(e.contains("more than expected"), "{e}");
        assert!(!paths.play.join("bin").join("x").join("big.bin").exists());
        assert!(!paths.play.join("bin").join("x.causeway-new").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn variable_weather_is_pinned_and_unpacks_only_its_two_files() {
        let d = manifest().into_iter().find(|d| d.id == crate::varweather::ADDON).unwrap();
        // the whole release zip and the DLL inside it, both checked on 2026-12-19
        assert_eq!(d.sha256, "227399be54e886dd4c35cc80538c72b5fa0945bb59bdd7e61a9931d707eb2a80");
        assert_eq!(pin_of(&d), d.sha256);
        assert_eq!(d.url, "https://github.com/Adstar123/VarIable-Weather-Everywhere/releases/download/v0.2.2/VarIable-Weather-Everywhere-0.2.2.zip");
        assert_eq!(d.required_when, RequiredWhen::Weather);
        assert!(needed(&d, false, true, true) && !needed(&d, true, true, false));
        let Install::Unzip { target, files, only, keep, present, .. } = &d.install else { panic!("not an unzip") };
        assert_eq!(target, "mods-weather");
        assert_eq!(files.get("VarIableWeather.dll").map(String::as_str), Some("553ebdde8fcbc2792728445fdda45360d74466e8a03a41b9655c07162f3d2c1a"));
        assert_eq!(only, &["VarIableWeather.dll", "VarIableWeather.ini"]);
        assert_eq!(keep, &["VarIableWeather.ini"]);
        assert_eq!(present, &["VarIableWeather.dll"]);
        assert!(d.uninstall.iter().any(|f| f == "VarIableWeather.log"));
        // never into sixm's folder or the bin folder the daily exe loads mods from
        assert!(!target.starts_with("bin"));
    }

    #[test]
    fn only_and_keep_pick_files_and_spare_the_settings() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("causeway-deps-only-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::at(root.clone());
        let zip_path = root.join("w.zip");
        fs::create_dir_all(&root).unwrap();
        {
            let mut z = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            for (n, body) in [("W/README.md", "r"), ("W/W.dll", "dll"), ("W/W.ini", "fair_share = 40"), ("W/docs/a.jpg", "j")] {
                z.start_file(n, o).unwrap();
                z.write_all(body.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        let only = ["W.dll".to_owned(), "W.ini".to_owned()];
        let keep = ["W.ini".to_owned()];
        let dir = paths.play.join("mods-weather");
        unzip_picked(&paths, &zip_path, "mods-weather", &[], &[], &BTreeMap::new(), true, &only, &keep, None).unwrap();
        assert_eq!(fs::read_to_string(dir.join("W.dll")).unwrap(), "dll");
        assert_eq!(fs::read_to_string(dir.join("W.ini")).unwrap(), "fair_share = 40");
        assert!(!dir.join("README.md").exists() && !dir.join("docs").exists());
        // an update keeps the player's settings
        fs::write(dir.join("W.ini"), "fair_share = 70").unwrap();
        unzip_picked(&paths, &zip_path, "mods-weather", &[], &[], &BTreeMap::new(), true, &only, &keep, None).unwrap();
        assert_eq!(fs::read_to_string(dir.join("W.ini")).unwrap(), "fair_share = 70");
        // remove: the listed files, then the folder once empty; anything else stays
        fs::write(dir.join("W.log"), "log").unwrap();
        fs::write(dir.join("mine.txt"), "mine").unwrap();
        delete_listed(&paths, "mods-weather", &["W.dll".into(), "W.ini".into(), "W.log".into()]).unwrap();
        assert!(!dir.join("W.dll").exists() && !dir.join("W.log").exists() && dir.join("mine.txt").is_file());
        fs::remove_file(dir.join("mine.txt")).unwrap();
        delete_listed(&paths, "mods-weather", &["W.dll".into()]).unwrap();
        assert!(!dir.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "set CAUSEWAY_VISE_TEST_ZIP to the published optional archive"]
    fn published_vise_bundle_upgrades_in_an_isolated_folder() {
        let d = manifest().into_iter().find(|dep| dep.id == "vise").unwrap();
        let archive = PathBuf::from(std::env::var_os("CAUSEWAY_VISE_TEST_ZIP").unwrap());
        assert_eq!(fs::metadata(&archive).unwrap().len(), d.size);
        assert_eq!(net::sha256_file(&archive, |_| {}, &|| false).unwrap(), d.sha256);
        let root = std::env::temp_dir().join(format!("causeway-vise-release-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let paths = Paths::at(root.clone());
        let dir = paths.bin.join("vise");
        fs::create_dir_all(dir.join("plugins")).unwrap();
        fs::write(dir.join("vise.ini"), "keep settings").unwrap();
        fs::write(dir.join("plugins/NativeSettings.asi"), "keep plugin").unwrap();
        fs::create_dir_all(dir.join("plugins/.disabled")).unwrap();
        fs::write(dir.join("plugins/.disabled/vise-mnk.asi"), "old disabled").unwrap();
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join("scripts/own.luau"), "my script").unwrap();
        let Install::Unzip { target, prefix, remove, empty, only, files, keep, .. } = &d.install else { panic!("expected bundle") };
        for _ in 0..2 {
            unzip_picked(&paths, &archive, target, remove, empty, files, true, only, keep, prefix.as_deref()).unwrap();
            assert_eq!(present_pins_match(&paths, &d), Some(true));
            assert!(!dir.join("xinput1_4.dll").exists());
            assert!(dir.join("ViceHook.dll").is_file());
            assert!(dir.join("plugins/vise-menu.asi").is_file());
            assert!(dir.join("plugins/vise-textures.asi").is_file());
            assert!(!dir.join("plugins/vise-mnk.asi").exists());
            assert!(dir.join("plugins/.disabled/vise-mnk.asi").metadata().unwrap().len() > 1000);
            assert_eq!(fs::read_to_string(dir.join("scripts/own.luau")).unwrap(), "my script");
            assert!(!dir.join("optional").exists() && !dir.join("Install-VISE.cmd").exists());
            let shelf = vise::scan(&paths).unwrap();
            assert!(shelf.packages && shelf.version.as_deref() == Some("0.9.1"));
            assert!(shelf.items.iter().any(|m| m.name == "vise-mnk.asi" && !m.enabled));
            assert_eq!(fs::read_to_string(dir.join("vise.ini")).unwrap(), "keep settings");
            assert_eq!(fs::read_to_string(dir.join("plugins/NativeSettings.asi")).unwrap(), "keep plugin");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "set CAUSEWAY_WEATHER_TEST_ZIP to the published optional archive"]
    fn published_weather_keeps_an_edited_ini() {
        let d = manifest().into_iter().find(|dep| dep.id == "variable-weather").unwrap();
        let archive = PathBuf::from(std::env::var_os("CAUSEWAY_WEATHER_TEST_ZIP").unwrap());
        assert_eq!(fs::metadata(&archive).unwrap().len(), d.size);
        assert_eq!(net::sha256_file(&archive, |_| {}, &|| false).unwrap(), d.sha256);
        let root = std::env::temp_dir().join(format!("causeway-weather-release-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let paths = Paths::at(root.clone());
        let Install::Unzip { target, prefix, remove, empty, only, files, keep, .. } = &d.install else { panic!("expected bundle") };
        let ini = paths.play.join("mods-weather/VarIableWeather.ini");
        for i in 0..2 {
            unzip_picked(&paths, &archive, target, remove, empty, files, true, only, keep, prefix.as_deref()).unwrap();
            assert_eq!(present_pins_match(&paths, &d), Some(true));
            let content = fs::read_to_string(&ini).unwrap();
            if i == 0 { assert!(content.contains("fair_share")); }
            else { assert_eq!(content, "own"); }
            fs::write(&ini, "own").unwrap();
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn vise_091_is_pinned_with_a_prefix_and_no_empty() {
        let d = manifest().into_iter().find(|d| d.id == "vise").unwrap();
        // VISE v0.9.1 release bundle and the core inside it, both pinned as published
        assert_eq!(d.name, "VISE 0.9.1");
        assert_eq!(d.url, "https://github.com/letilav0/VISE/releases/download/v0.9.1/VISE-Runner-Bundle-0.9.1-windows-x64.zip");
        assert_eq!(d.sha256, "22237d6acde43eb4e04fc2fcad8d23ce2191569620d764fead37f52ffe84a0b9");
        assert_eq!(d.size, 15568918);
        assert_eq!(d.required_when, RequiredWhen::Menu);
        assert_eq!(pin_of(&d), d.sha256);
        let Install::Unzip { target, prefix, remove, empty, present: present_list, files, keep, .. } = &d.install else { panic!("not an unzip") };
        assert_eq!(target, "bin/vise");
        assert_eq!(prefix.as_deref(), Some("VISE-Runner-Bundle-0.9.1-windows-x64"));
        assert_eq!(remove, &["xinput1_4.dll"]);
        // no empty: an update must not wipe plugins (NativeSettings.asi and the rest stay)
        assert!(empty.is_empty());
        assert_eq!(present_list, &["vise_core.dll"]);
        assert_eq!(files.get("vise_core.dll").map(String::as_str), Some("b461c2d9bac32926d1c7d84f6119f20c34b70f283b6fb844102ea81044ece710"));
        // the user files the bundle would otherwise overwrite are spared on an update
        for k in ["vise.ini", "vise-mnk.ini", "plugins/NativeSettings.xml", "plugins/vise-menu-settings.json", "plugins/vise-mnk.ini", "plugins/locales"] {
            assert!(keep.iter().any(|x| x == k), "keep is missing {k}");
        }
        // native settings still installs after vise, into its plugins folder
        let ns = manifest().into_iter().find(|d| d.id == "native-settings").unwrap();
        assert_eq!(ns.after.as_deref(), Some("vise"));
        // present is the stripped core beside the target, nothing else
        let root = std::env::temp_dir().join(format!("causeway-deps-vise060-present-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::at(root.clone());
        assert!(!present(&paths, &d));
        fs::create_dir_all(paths.play.join("bin").join("vise")).unwrap();
        fs::write(paths.play.join("bin").join("vise").join("vise_core.dll"), "core").unwrap();
        assert!(present(&paths, &d));
        let _ = fs::remove_dir_all(&root);
        // a prefix is a plain relative path: traversal, a drive and empty are refused
        let with_prefix = |pr: &str| {
            format!(r#"[{{"id":"a","name":"a","why":"","url":"https://x/a.zip","sha256":"","size":1,"required_when":"always","install":{{"kind":"unzip","target":"bin/a","prefix":"{pr}"}}}}]"#)
        };
        assert!(parse_manifest(&with_prefix("Bundle-0.6.0")).is_ok());
        assert!(parse_manifest(&with_prefix("a/b")).is_ok());
        assert!(parse_manifest(&with_prefix("../x")).is_err());
        assert!(parse_manifest(&with_prefix("a/../x")).is_err());
        assert!(parse_manifest(&with_prefix("C:/x")).is_err());
        assert!(parse_manifest(&with_prefix("")).is_err());
        assert!(parse_manifest(&with_prefix("/x")).is_err());
    }

    #[test]
    fn a_prefixed_zip_unpacks_under_its_prefix_and_spares_user_files() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("causeway-deps-vise060-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::at(root.clone());
        let vise = paths.play.join("bin").join("vise");
        let plug = vise.join("plugins");
        fs::create_dir_all(plug.join("locales")).unwrap();
        // a 0.3.2 install with its plugins and the player's own files
        for (p, body) in [
            (vise.join("vise_core.dll"), "core032"),
            (vise.join("vise.ini"), "mine-ini"),
            (vise.join("xinput1_4.dll"), "old-proxy"),
            (plug.join("NativeSettings.asi"), "ns-asi"),
            (plug.join("NativeSettings.xml"), "mine-xml"),
            (plug.join("vise-menu-settings.json"), "mine-menu"),
            (plug.join("vise-mnk.ini"), "mine-mnk"),
            (plug.join("mine.asi"), "mine-plugin"),
            (plug.join("locales").join("en.json"), "mine-locale"),
        ] {
            fs::write(&p, body).unwrap();
        }
        let zip_path = root.join("v060.zip");
        fs::create_dir_all(&root).unwrap();
        let top = "VISE-Runner-Bundle-0.9.1-windows-x64";
        {
            let mut z = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            for (n, body) in [
                (format!("{top}/vise_core.dll"), "core060"),
                (format!("{top}/ViceHook.dll"), "hook060"),
                (format!("{top}/xinput1_4.dll"), "proxy060"),
                (format!("{top}/vise.ini"), "upstream-ini"),
                (format!("{top}/plugins/vise-luau.asi"), "luau060"),
                (format!("{top}/plugins/vise-menu-settings.json"), "upstream-menu"),
                (format!("{top}/plugins/vise-mnk.ini"), "upstream-mnk"),
                (format!("{top}/plugins/locales/en.json"), "upstream-locale"),
                ("evil.txt".to_owned(), "evil"),
                ("Other/evil2.txt".to_owned(), "evil2"),
            ] {
                z.start_file(n, o).unwrap();
                z.write_all(body.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        let pins = BTreeMap::from([(
            "vise_core.dll".to_owned(),
            net::sha256_file(&{ let p = root.join("core060.txt"); fs::write(&p, "core060").unwrap(); p }, |_| {}, &|| false).unwrap(),
        )]);
        let remove = ["xinput1_4.dll".to_owned()];
        let keep = [
            "vise.ini".to_owned(),
            "plugins/NativeSettings.xml".to_owned(),
            "plugins/vise-menu-settings.json".to_owned(),
            "plugins/vise-mnk.ini".to_owned(),
            "plugins/locales".to_owned(),
        ];
        unzip_picked(&paths, &zip_path, "bin/vise", &remove, &[], &pins, true, &[], &keep, Some(top)).unwrap();
        // the bundle lands stripped of its prefix; the proxy is dropped; outsiders never land
        assert_eq!(fs::read_to_string(vise.join("vise_core.dll")).unwrap(), "core060");
        assert_eq!(fs::read_to_string(vise.join("ViceHook.dll")).unwrap(), "hook060");
        assert!(!vise.join("xinput1_4.dll").exists());
        assert_eq!(fs::read_to_string(plug.join("vise-luau.asi")).unwrap(), "luau060");
        assert!(!vise.join("evil.txt").exists() && !vise.join("Other").exists());
        // user files and pre-existing plugins are spared (no empty, keep covers files and folders)
        assert_eq!(fs::read_to_string(vise.join("vise.ini")).unwrap(), "mine-ini");
        assert_eq!(fs::read_to_string(plug.join("NativeSettings.asi")).unwrap(), "ns-asi");
        assert_eq!(fs::read_to_string(plug.join("NativeSettings.xml")).unwrap(), "mine-xml");
        assert_eq!(fs::read_to_string(plug.join("vise-menu-settings.json")).unwrap(), "mine-menu");
        assert_eq!(fs::read_to_string(plug.join("vise-mnk.ini")).unwrap(), "mine-mnk");
        assert_eq!(fs::read_to_string(plug.join("mine.asi")).unwrap(), "mine-plugin");
        assert_eq!(fs::read_to_string(plug.join("locales").join("en.json")).unwrap(), "mine-locale");
        assert!(!paths.play.join("bin").join("vise.causeway-new").exists());
        // a prefix the zip does not have unpacks nothing and leaves the target as it was
        assert!(unzip_picked(&paths, &zip_path, "bin/vise", &remove, &[], &pins, true, &[], &keep, Some("NoSuchFolder")).is_err());
        assert_eq!(fs::read_to_string(vise.join("vise_core.dll")).unwrap(), "core060");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pinned_files_on_disk_decide_update_without_a_record() {
        let root = std::env::temp_dir().join(format!("causeway-deps-vise060-status-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::at(root.clone());
        let d = manifest().into_iter().find(|d| d.id == "vise").unwrap();
        let core = paths.play.join("bin").join("vise").join("vise_core.dll");
        // nothing there: Missing, whatever the record says
        assert_eq!(status_at(&paths, &d, false, Some("0041315ed9634add93ee2ebeb27105f3e9d0e62cf5c114d355ac969be8e21c42")), Status::Missing);
        // a 0.3.2 core with no record at all: Update, not the old Installed
        fs::create_dir_all(core.parent().unwrap()).unwrap();
        fs::write(&core, "core032").unwrap();
        assert_eq!(present_pins_match(&paths, &d), Some(false));
        assert_eq!(status_at(&paths, &d, true, None), Status::Update);
        assert_eq!(status_at(&paths, &d, true, Some("0041315ed9634add93ee2ebeb27105f3e9d0e62cf5c114d355ac969be8e21c42")), Status::Update);
        // a core hashing to its pin: Installed, record or not (pin the content we wrote)
        let hash = net::sha256_file(&core, |_| {}, &|| false).unwrap();
        let mut dep = d.clone();
        dep.sha256 = String::new();
        if let Install::Unzip { files, .. } = &mut dep.install {
            files.insert("vise_core.dll".to_owned(), hash);
        }
        assert_eq!(present_pins_match(&paths, &dep), Some(true));
        assert_eq!(status_at(&paths, &dep, true, None), Status::Installed);
        assert_eq!(status_at(&paths, &dep, true, Some("stale")), Status::Installed);
        // the pinned file gone: not matching (status_at still says Missing when not present)
        fs::remove_file(&core).unwrap();
        assert_eq!(present_pins_match(&paths, &dep), Some(false));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn frame_warp_runtime_is_optional_and_never_needed() {
        let d = manifest().into_iter().find(|d| d.id == "frame-warp-runtime").unwrap();
        assert_eq!(d.name, "NVIDIA Reflex 2 Frame Warp runtime 310.7");
        assert_eq!(d.url, "https://github.com/skuza-oss/vodka-runtimes/releases/download/latewarp-310.7/nvngx_latewarp.dll");
        assert_eq!(d.sha256, "4cd075c1602458f731480db39c8c84965fb15c36e77c5ecc3304a6c199a893d2");
        assert_eq!(d.size, 931952);
        assert_eq!(d.required_when, RequiredWhen::Optional);
        assert_eq!(pin_of(&d), d.sha256);
        assert!(matches!(&d.install, Install::File { target } if target == "bin/dlss/nvngx_latewarp.dll"));
        assert_eq!(d.uninstall, ["bin/dlss/nvngx_latewarp.dll"]);
        // no switch combination ever needs it, so the intro check never counts it
        for mp in [false, true] {
            for menu in [false, true] {
                for weather in [false, true] {
                    assert!(!needed(&d, mp, menu, weather));
                }
            }
        }
        assert_eq!(status_of(&d, false, None), Status::Missing);
        assert_eq!(status_of(&d, true, Some(&pin_of(&d))), Status::Installed);
        assert_eq!(status_of(&d, true, Some("old")), Status::Update);
        // an uninstall list is allowed for a File, refused for an Installer
        let file_json = r#"[{"id":"f","name":"f","why":"","url":"https://x/f.dll","sha256":"","size":1,"required_when":"optional","install":{"kind":"file","target":"bin/f.dll"},"uninstall":["bin/f.dll"]}]"#;
        assert!(parse_manifest(file_json).is_ok());
        let inst_json = file_json.replace(r#""kind":"file","target":"bin/f.dll""#, r#""kind":"installer""#);
        assert!(parse_manifest(&inst_json).is_err());
        let bad_target = file_json.replace("bin/f.dll", "../f.dll");
        assert!(parse_manifest(&bad_target).is_err());
        let bad_when = file_json.replace("optional", "sometimes");
        assert!(parse_manifest(&bad_when).is_err());
    }

    #[test]
    fn a_single_file_copies_atomically_and_removes_cleanly() {
        let root = std::env::temp_dir().join(format!("causeway-deps-file-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::at(root.clone());
        let d = manifest().into_iter().find(|d| d.id == "frame-warp-runtime").unwrap();
        assert!(!present(&paths, &d));
        // the verified download arrives in a scratch file; copy_verified_file does the rest
        let src = root.join("download.dll");
        fs::create_dir_all(&root).unwrap();
        fs::write(&src, "new dll").unwrap();
        copy_verified_file(&paths, &src, "bin/dlss/nvngx_latewarp.dll").unwrap();
        let dest = paths.play.join("bin").join("dlss").join("nvngx_latewarp.dll");
        assert_eq!(fs::read_to_string(&dest).unwrap(), "new dll");
        assert!(present(&paths, &d));
        assert!(!dest.with_file_name("nvngx_latewarp.dll.part").exists());
        // updating over the file that is there works
        fs::write(&src, "newer dll").unwrap();
        copy_verified_file(&paths, &src, "bin/dlss/nvngx_latewarp.dll").unwrap();
        assert_eq!(fs::read_to_string(&dest).unwrap(), "newer dll");
        // a failure keeps the file that was there and leaves no .part behind
        assert!(copy_verified_file(&paths, &root.join("gone.dll"), "bin/dlss/nvngx_latewarp.dll").is_err());
        assert_eq!(fs::read_to_string(&dest).unwrap(), "newer dll");
        assert!(!dest.with_file_name("nvngx_latewarp.dll.part").exists());
        // a protected target is refused before anything is written
        assert!(copy_verified_file(&paths, &src, "data/nvngx_latewarp.dll").is_err());
        assert!(!paths.play.join("data").join("nvngx_latewarp.dll").exists());
        assert!(copy_verified_file(&paths, &src, "../nvngx_latewarp.dll").is_err());
        // remove: only the listed file goes; a sibling stays, and the folder goes once empty
        fs::write(paths.play.join("bin").join("dlss").join("sibling.dll"), "mine").unwrap();
        delete_file_listed(&paths, &["bin/dlss/nvngx_latewarp.dll".to_owned()]).unwrap();
        assert!(!dest.exists());
        assert!(paths.play.join("bin").join("dlss").join("sibling.dll").is_file());
        fs::remove_file(paths.play.join("bin").join("dlss").join("sibling.dll")).unwrap();
        delete_file_listed(&paths, &["bin/dlss/nvngx_latewarp.dll".to_owned()]).unwrap();
        assert!(!paths.play.join("bin").join("dlss").exists());
        // protected files are never deleted
        let keep = paths.play.join("data").join("keep.bin");
        fs::create_dir_all(keep.parent().unwrap()).unwrap();
        fs::write(&keep, "mine").unwrap();
        delete_file_listed(&paths, &["data/keep.bin".to_owned()]).unwrap();
        assert!(keep.is_file());
        let _ = fs::remove_dir_all(&root);
    }    #[test]
    fn sixm_switches_are_marker_files() {
        let dir = std::env::temp_dir().join(format!("causeway-sixm-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(sixm_options_at(&dir), SixmOptions { keep_updated: true, rejoin: true });
        let o = set_sixm_option_at(&dir, "keep-updated", false).unwrap();
        assert!(!o.keep_updated && o.rejoin);
        assert!(dir.join("no-update.txt").is_file());
        let o = set_sixm_option_at(&dir, "rejoin", false).unwrap();
        assert!(!o.rejoin && dir.join("no-autojoin.txt").is_file());
        fs::write(dir.join("keys.txt"), "mine").unwrap();
        let o = set_sixm_option_at(&dir, "keep-updated", true).unwrap();
        assert!(o.keep_updated && !dir.join("no-update.txt").exists());
        assert_eq!(fs::read_to_string(dir.join("keys.txt")).unwrap(), "mine");
        assert!(set_sixm_option_at(&dir, "other", true).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn vise_and_native_settings_stay_required_when_f10_menu_is_off() {
        let script = "# $env:LARP_MENU = \"1\"\n# $env:LARP_VISE = \"0\"\n";
        let daily = Daily::parse(script);
        let mut state = State::default();
        assert_eq!(switches_on(Some(&daily), &state).1, true);
        assert!(state.set(&daily, "LARP_MENU", true, Some("\"0\"".into())));
        assert_eq!(switches_on(Some(&daily), &state).1, true);
        assert!(state.set(&daily, "LARP_VISE", true, Some("\"0\"".into())));
        assert_eq!(switches_on(Some(&daily), &state).1, false);
    }
}
