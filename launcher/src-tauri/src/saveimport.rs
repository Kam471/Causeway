//! Save import from another install: the player picks a folder (another Causeway or larp
//! `play\data`, a backup, or a saves folder), causeway lists the story slots it finds there with
//! mission and progress from their headers, and puts ONE slot into play\data.
//!
//! The import goes through the same backup-first path as a friend's save (saveshare::install):
//! play\data is backed up first, the slot is copied into a staging folder, and only a slot with the
//! same SARC number is replaced. The idea follows vodka 0.7.1 (save_import.rs) and clancy-larp's
//! save copy offer; written anew.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::rig::{self, Paths, SlotDir};
use crate::saveshare::{self, Installed, Manifest};

/// the backup tag before an imported slot goes in
pub const BACKUP_TAG: &str = "before-import";
/// how deep under the picked folder slots are looked for (data\7952987A\saves\<user>\<title>\SARC* is 6)
const MAX_DEPTH: usize = 8;
/// folders looked at, at most: a whole drive picked by mistake ends quickly
const MAX_DIRS: usize = 20_000;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Found {
    /// the slot folder name, "SARC0015~f3ad35e1a05a7da0": what the import names
    pub folder: String,
    pub slot: String,
    pub mission: String,
    pub percent: u32,
    pub autosave: bool,
    /// local "2026-12-13 21:58" of its newest version
    pub when: String,
}

/// Every story slot under `pick`: a data folder holds `7952987A\saves\<user>\<title>\SARC*`, a
/// saves or title folder holds part of that path. Found by the same reader as the saves page.
pub fn find_slots(pick: &Path) -> Vec<SlotDir> {
    // the folders that hold SARC* folders, found breadth first within the limits
    let mut homes: Vec<PathBuf> = Vec::new();
    let mut todo = vec![(pick.to_path_buf(), 0usize)];
    let mut seen = 0usize;
    while let Some((dir, depth)) = todo.pop() {
        seen += 1;
        if seen > MAX_DIRS {
            break;
        }
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        let mut holds_slot = false;
        for e in entries.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            if !kind.is_dir() || kind.is_symlink() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_ascii_uppercase();
            if name.starts_with("SARC") {
                holds_slot = true;
            } else if depth < MAX_DEPTH && !name.ends_with(".PARTIAL") {
                todo.push((e.path(), depth + 1));
            }
        }
        if holds_slot && !homes.contains(&dir) {
            homes.push(dir);
        }
    }
    let mut out = Vec::new();
    for home in homes {
        // slot_dirs wants <data>\7952987A\saves\<user>\<title>\SARC*: home is the title folder
        let Some(saves) = home.parent().and_then(Path::parent) else { continue };
        if saves.file_name().is_some_and(|n| n.eq_ignore_ascii_case("saves")) {
            if let Some(data) = saves.parent().and_then(Path::parent) {
                for d in rig::slot_dirs(data) {
                    if d.dir.parent() == Some(home.as_path()) && !out.iter().any(|o: &SlotDir| o.dir == d.dir) {
                        out.push(d);
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    out
}

fn found_of(d: &SlotDir) -> Found {
    Found {
        folder: d.folder.clone(),
        slot: d.slot.slot.clone(),
        mission: d.slot.mission.clone(),
        percent: d.slot.percent.min(100),
        autosave: d.slot.autosave,
        when: chrono::DateTime::<chrono::Local>::from(d.modified).format("%Y-%m-%d %H:%M").to_string(),
    }
}

/// `pick` may not be this install's own saves or backups: that is not another install.
fn refuse_own(paths: &Paths, pick: &Path) -> Result<()> {
    let pick = pick.canonicalize().with_context(|| format!("{} is not there", pick.display()))?;
    for own in [rig::saves_dir(paths), rig::backups_dir(paths)] {
        if let Ok(own) = own.canonicalize() {
            if pick.starts_with(&own) || own.starts_with(&pick) {
                bail!("Pick another install's folder, not this one's saves");
            }
        }
    }
    Ok(())
}

/// The slots the picked folder holds, newest first. Reads only.
pub fn scan(paths: &Paths, pick: &Path) -> Result<Vec<Found>> {
    if !pick.is_dir() {
        bail!("{} is not a folder", pick.display());
    }
    refuse_own(paths, pick)?;
    Ok(find_slots(pick).iter().map(found_of).collect())
}

/// Imports the slot `folder` from `pick`: refused while the game runs; the slot is copied into a
/// staging folder first, then saveshare::install backs up play\data and puts it in.
pub fn import(paths: &Paths, pick: &Path, folder: &str) -> Result<Installed> {
    if rig::game_running() {
        bail!("Close the game first");
    }
    refuse_own(paths, pick)?;
    let slot = find_slots(pick).into_iter().find(|d| d.folder == folder).context("That slot is not in the folder any more")?;
    let staging = saveshare::temp_dir("import");
    let result = (|| {
        rig::copy_tree(&slot.dir, &staging.join(&slot.folder)).context("Copying the slot")?;
        // the copy must read the same as the slot that was picked
        let newest = fs::read_dir(&slot.dir)?
            .flatten()
            .filter_map(|v| Some((v.metadata().ok()?.modified().ok()?, v.file_name())))
            .max()
            .map(|(_, n)| n)
            .context("The slot has no version folder")?;
        let head = |root: &Path| fs::read(root.join(&newest).join("1")).ok();
        if head(&slot.dir).is_none() || head(&slot.dir) != head(&staging.join(&slot.folder)) {
            bail!("The copied slot does not read the same, so it was not used");
        }
        let manifest = Manifest {
            mission: slot.slot.mission.clone(),
            percent: slot.slot.percent.min(100),
            slot: slot.slot.slot.clone(),
            folder: slot.folder.clone(),
            user: slot.user.clone(),
            title: slot.title.clone(),
            causeway_build: String::new(),
            created: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        };
        saveshare::install_tagged(paths, &staging, &manifest, BACKUP_TAG)
    })();
    let _ = fs::remove_dir_all(&staging);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    const TITLE: &str = "00000000-0000-0000-0000-00007952987a";

    fn header(mission: &str, percent_word: u16) -> Vec<u8> {
        let mut b = vec![0u8; 296];
        b[..4].copy_from_slice(&[6, 0, 0, 0]);
        b[26..28].copy_from_slice(&percent_word.to_le_bytes());
        for (i, u) in mission.encode_utf16().enumerate() {
            b[36 + i * 2..38 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        b
    }

    fn title_of(data: &Path) -> PathBuf {
        data.join("7952987A").join("saves").join("0009000000000001").join(TITLE)
    }

    fn put_slot(data: &Path, folder: &str, mission: &str, word: u16, body: &[u8]) {
        let v = title_of(data).join(folder).join("v2");
        fs::create_dir_all(&v).unwrap();
        fs::write(v.join("1"), header(mission, word)).unwrap();
        fs::write(v.join("0"), body).unwrap();
    }

    #[test]
    fn slots_are_found_from_any_level() {
        let other = saveshare::temp_dir("import-find");
        let data = other.join("play").join("data");
        put_slot(&data, "SARC0003~aa", "Chapter 2", 30000, b"theirs");
        put_slot(&data, "SARC0004~bb", "(Autosave) Chapter 2", 31000, b"auto");
        for pick in [other.clone(), other.join("play"), data.clone(), data.join("7952987A").join("saves"), title_of(&data)] {
            let mut got: Vec<String> = find_slots(&pick).into_iter().map(|d| d.folder).collect();
            got.sort();
            assert_eq!(got, vec!["SARC0003~aa", "SARC0004~bb"], "{}", pick.display());
        }
        assert!(find_slots(&other.join("nothing")).is_empty());
        let _ = fs::remove_dir_all(other);
    }

    #[test]
    fn import_backs_up_first_and_takes_one_slot() {
        let other = saveshare::temp_dir("import-from");
        let theirs = other.join("play").join("data");
        put_slot(&theirs, "SARC0003~aa", "Chapter 2", 30000, b"theirs3");
        put_slot(&theirs, "SARC0009~cc", "Chapter 5", 50000, b"theirs9");
        let root = saveshare::temp_dir("import-to");
        let paths = Paths::at(root.clone());
        let mine = rig::saves_dir(&paths);
        put_slot(&mine, "SARC0003~zz", "Car Service", 10000, b"mine3");
        put_slot(&mine, "SARC0001~yy", "Island", 5000, b"mine1");

        let list = scan(&paths, &other).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|f| f.mission == "Chapter 2" && f.slot == "SARC0003"));

        let done = import(&paths, &other, "SARC0003~aa").unwrap();
        assert!(done.backup.starts_with("before-import-"));
        assert!(done.replaced);
        let t = title_of(&mine);
        assert_eq!(fs::read(t.join("SARC0003~aa").join("v2").join("0")).unwrap(), b"theirs3");
        assert_eq!(fs::read(t.join("SARC0001~yy").join("v2").join("0")).unwrap(), b"mine1");
        assert!(!t.join("SARC0003~zz").exists());
        assert!(!t.join("SARC0009~cc").exists());
        // the backup holds my slot 3 as it was
        let b = title_of(&rig::backups_dir(&paths).join(&done.backup));
        assert_eq!(fs::read(b.join("SARC0003~zz").join("v2").join("0")).unwrap(), b"mine3");
        // the other install is untouched
        assert_eq!(fs::read(title_of(&theirs).join("SARC0003~aa").join("v2").join("0")).unwrap(), b"theirs3");
        // own saves are refused, and an unknown slot too
        assert!(scan(&paths, &mine).is_err());
        assert!(import(&paths, &other, "SARC0042~no").is_err());
        let _ = fs::remove_dir_all(other);
        let _ = fs::remove_dir_all(root);
    }
}
