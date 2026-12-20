//! The VISE launcher contract uses .disabled/ next to the active items.
//! Only an exact item from a fresh scan can be moved. No arbitrary frontend
//! paths, recursive package walks, deletions or execution.
use super::{Paths, deploy::plain, edit_guard, ultrawide::move_new};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Plugin,
    Script,
    Package,
}

impl Kind {
    fn dir(self) -> &'static str {
        match self {
            Self::Plugin => "plugins",
            Self::Script => "scripts",
            Self::Package => "packages",
        }
    }
    fn matches(self, name: &str) -> bool {
        if name.starts_with('.') || name.is_empty() || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control) {
            return false;
        }
        let lower = name.to_ascii_lowercase();
        match self {
            Self::Plugin => lower.ends_with(".asi"),
            Self::Script => lower.ends_with(".luau"),
            Self::Package => {
                !matches!(lower.as_str(), "lib" | "examples")
                    && name.len() <= 64
                    && name.as_bytes()[0].is_ascii_alphanumeric()
                    && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                    && !name.ends_with('.') && !name.contains("..")
            }
        }
    }
}

#[derive(Serialize, Debug)]
pub struct Item {
    kind: Kind,
    pub(super) name: String,
    pub(super) enabled: bool,
    conflict: bool,
}

#[derive(Default, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Shelf {
    pub(super) version: Option<String>,
    pub(super) packages: bool,
    custom_layout: bool,
    pub(super) items: Vec<Item>,
}

fn small(paths: &Paths, p: &Path) -> Result<Option<String>> {
    let Some(m) = plain(&paths.play, p)? else { return Ok(None) };
    if !m.is_file() || m.len() > 65536 {
        bail!("An unexpected VISE config file prevented a safe scan.");
    }
    let mut text = String::new();
    fs::File::open(p)?.take(65537).read_to_string(&mut text)?;
    if text.len() > 65536 { bail!("This VISE config file is too large."); }
    Ok(Some(text.trim_start_matches('\u{feff}').to_string()))
}

fn custom(ini: &str) -> bool {
    ini.lines().any(|s| {
        let Some((key, value)) = s.split([';', '#']).next().unwrap_or_default().split_once('=') else {
            return false;
        };
        let folder = value.trim().trim_matches('"').trim_end_matches(['/', '\\']);
        match key.trim().to_ascii_lowercase().as_str() {
            "plugins_dir" => !folder.eq_ignore_ascii_case("plugins"),
            "scripts_dir" => !folder.eq_ignore_ascii_case("scripts"),
            _ => false,
        }
    })
}

pub fn scan(paths: &Paths) -> Result<Shelf> {
    let root = paths.bin.join("vise");
    let mut shelf = Shelf::default();
    if let Some(text) = small(paths, &root.join("vise-bundle.json"))? {
        let bundle: serde_json::Value = serde_json::from_str(&text).context("Cannot read the VISE bundle description.")?;
        if bundle["schema"] == "vise.bundle_manifest.v1" {
            shelf.version = bundle["version"].as_str().filter(|s| s.len() <= 40).map(str::to_owned);
            shelf.packages = bundle["features"].as_array().is_some_and(|v| v.iter().any(|f| f == "packages"));
        }
    }
    if small(paths, &root.join("vise.ini"))?.is_some_and(|ini| custom(&ini)) {
        shelf.custom_layout = true;
        return Ok(shelf);
    }
    let mut items = BTreeMap::<_, Item>::new();
    for kind in [Kind::Plugin, Kind::Script, Kind::Package] {
        if kind == Kind::Package && !shelf.packages { continue; }
        let dir = root.join(kind.dir());
        for (folder, enabled) in [(&dir, true), (&dir.join(".disabled"), false)] {
            if plain(&paths.play, folder)?.is_none() { continue; }
            for (index, entry) in fs::read_dir(folder)?.enumerate() {
                if index >= 2048 { bail!("Too many items to manage this VISE folder safely."); }
                let entry = entry?;
                let Ok(name) = entry.file_name().into_string() else { continue };
                if !kind.matches(&name) { continue; }
                let Some(meta) = plain(&paths.play, &entry.path())? else { continue };
                if kind == Kind::Package {
                    if !meta.is_dir() { continue; }
                    let Some(manifest) = small(paths, &entry.path().join("vise.mod.json"))? else { continue };
                    let Ok(data) = serde_json::from_str::<serde_json::Value>(&manifest) else { continue };
                    if data["schema"] != "vise.mod.v1" || data["id"].as_str() != Some(name.as_str()) { continue; }
                } else if !meta.is_file() { continue; }
                items.entry((kind, name.to_lowercase()))
                    .and_modify(|i| i.conflict = true)
                    .or_insert(Item { kind, name, enabled, conflict: false });
            }
        }
    }
    shelf.items = items.into_values().collect();
    Ok(shelf)
}

pub fn toggle(paths: &Paths, kind: Kind, name: &str, enabled: bool) -> Result<Shelf> {
    let _guard = edit_guard()?;
    change(paths, kind, name, enabled)?;
    scan(paths)
}

fn change(paths: &Paths, kind: Kind, name: &str, enabled: bool) -> Result<()> {
    let items = scan(paths)?.items;
    let item = items.iter().find(|i| i.kind == kind && i.name == name)
        .context("This item changed. Refresh the mod list.")?;
    if item.conflict { bail!("Both copies exist. Move one copy out of VISE before changing this item."); }
    if item.enabled == enabled { return Ok(()); }
    let dir = paths.bin.join("vise").join(kind.dir());
    let disabled = dir.join(".disabled");
    let (src, dst) = if enabled { (disabled.join(name), dir.join(name)) } else { (dir.join(name), disabled.join(name)) };
    plain(&paths.play, &src)?.context("This item moved. Refresh the mod list.")?;
    if plain(&paths.play, &dst)?.is_some() { bail!("A file is already there. Neither copy was changed."); }
    if !enabled { fs::create_dir_all(&disabled)?; }
    move_new(&src, &dst).context("Could not move this item. Close apps using it and refresh the list.")
}

/// Only the runtime files, profiles, bundled plugins, Luau library and
/// applicable notices. Never deploy the proxy, installers, examples, optional
/// archives, developer tools or anything under the player's mod roots.
pub(super) fn runtime_file(rel: &Path) -> bool {
    let p = rel.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    matches!(p.as_str(), "vise_core.dll" | "vicehook.dll" | "vise.ini" | "vise-bundle.json" | "vise-mnk.ini")
        || ["profiles/", "licenses/", "plugins/", "scripts/lib/"].iter().any(|prefix| p.starts_with(prefix))
}

/// Preserve *both* directions: updating an enabled example supplied turned
/// off must not create a disabled duplicate either.
pub(super) fn destination(paths: &Paths, requested: &Path) -> Result<PathBuf> {
    let plugins = paths.bin.join("vise/plugins");
    let scripts = paths.bin.join("vise/scripts");
    for (kind, root) in [(Kind::Plugin, plugins), (Kind::Script, scripts)] {
        if requested.parent() != Some(&root) && requested.parent() != Some(&root.join(".disabled")) { continue; }
        let Some(name) = requested.file_name().and_then(|n| n.to_str()) else { break };
        if !kind.matches(name) { break; }
        let active = root.join(name);
        let inactive = root.join(".disabled").join(name);
        let a = plain(&paths.play, &active)?.is_some();
        let b = plain(&paths.play, &inactive)?.is_some();
        if a && b { bail!("Two copies of {name} exist. Keep one copy before updating."); }
        if a { return Ok(active); }
        if b { return Ok(inactive); }
        break;
    }
    Ok(requested.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_groups_and_refuses_duplicates_paths_and_wrong_layouts() {
        let root = std::env::temp_dir().join(format!("cw-shelf-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let paths = Paths::at(root.clone());
        let v = paths.bin.join("vise");
        for dir in ["plugins", "scripts/lib", "packages/example/scripts", "packages/ignored"] {
            fs::create_dir_all(v.join(dir)).unwrap();
        }
        for f in ["plugins/Corner.ASI", "plugins/Corner.ini", "scripts/road.luau", "scripts/lib/hidden.luau", "packages/example/scripts/main.luau"] {
            fs::write(v.join(f), "mine").unwrap();
        }
        fs::write(v.join("packages/example/vise.mod.json"), r#"{"id":"example","schema":"vise.mod.v1","entry":"scripts/main.luau"}"#).unwrap();
        assert_eq!(scan(&paths).unwrap().items.len(), 2);
        fs::write(v.join("vise-bundle.json"), r#"{"schema":"vise.bundle_manifest.v1","features":["unknown","packages"]}"#).unwrap();
        let shelf = scan(&paths).unwrap();
        assert_eq!(shelf.items.len(), 3);
        assert!(change(&paths, Kind::Plugin, "../Corner.ASI", false).is_err());
        assert!(change(&paths, Kind::Script, "lib/hidden.luau", false).is_err());
        for item in shelf.items {
            let dir = v.join(item.kind.dir());
            let off = dir.join(".disabled").join(&item.name);
            change(&paths, item.kind, &item.name, false).unwrap();
            assert!(off.exists());
            assert!(!dir.join(&item.name).exists());
            if item.kind == Kind::Package { assert!(off.join("scripts/main.luau").is_file()); }
            change(&paths, item.kind, &item.name, true).unwrap();
            assert!(!off.exists());
        }
        let duplicate = v.join("plugins/.disabled/Corner.ASI");
        fs::write(&duplicate, "other").unwrap();
        assert!(scan(&paths).unwrap().items[0].conflict);
        assert!(change(&paths, Kind::Plugin, "Corner.ASI", false).is_err());
        assert!(destination(&paths, &duplicate).is_err());
        assert_eq!(fs::read_to_string(&duplicate).unwrap(), "other");
        assert_eq!(fs::read_to_string(v.join("plugins/Corner.ini")).unwrap(), "mine");
        fs::write(v.join("vise.ini"), "[vise]\nscripts_dir=custom/scripts").unwrap();
        assert!(scan(&paths).unwrap().custom_layout);
        assert!(change(&paths, Kind::Script, "road.luau", false).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
