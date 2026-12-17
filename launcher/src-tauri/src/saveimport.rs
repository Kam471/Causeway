//! Save import from another install: the player picks a folder (another Causeway or larp
//! `play\data`, a backup, or a saves folder), causeway lists the story slots it finds there with
//! mission and progress from their headers, and puts ONE slot into play\data.
//!
//! The import goes through the same backup-first path as a friend's save (saveshare::install):
//! play\data is backed up first, the slot is copied into a staging folder, and only a slot with the
//! same SARC number is replaced. The idea follows vodka 0.7.1 (save_import.rs) and clancy-larp's
//! save copy offer; written anew.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};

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
    /// The specific copy shown by the scan, even across two backups of one slot.
    pub selection: String,
    pub source: String,
    pub slot: String,
    pub mission: String,
    pub percent: u32,
    pub autosave: bool,
    /// local "2026-12-13 21:58" of its newest version
    pub when: String,
    pub local: Option<Replacement>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Replacement {
    pub when: String,
    pub percent: u32,
    pub mission: String,
    pub older: bool,
    pub count: usize,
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

// A directory's mtime need not change when the body of an existing
// save is overwritten. Read names and bytes in stable order. A link
// inside a slot must never bring in a second tree.
fn hash_contents(hash: &mut Sha256, root: &Path, depth: usize) -> Result<()> {
    if depth > MAX_DEPTH {
        bail!("Too many folders inside a save");
    }
    let mut entries = fs::read_dir(root)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let kind = entry.file_type()?;
        if kind.is_symlink() || !(kind.is_file() || kind.is_dir()) {
            bail!("A save contains a linked or unsupported file");
        }
        hash.update([u8::from(kind.is_dir())]);
        hash.update(entry.file_name().as_encoded_bytes());
        hash.update([0]);
        if kind.is_dir() {
            hash_contents(hash, &entry.path(), depth + 1)?;
        } else {
            let mut file = fs::File::open(entry.path())?;
            let len = file.metadata()?.len();
            hash.update(len.to_le_bytes());
            if std::io::copy(&mut file, hash)? != len {
                bail!("A save changed while reading it");
            }
        }
    }
    hash.update([2]);
    Ok(())
}

fn selection(d: &SlotDir, contents: &Path) -> Result<String> {
    // Local identity only. Bind a click to the physical slot and the
    // version shown, never to its index in a time-sorted result list.
    let mut hash = Sha256::new();
    hash.update(d.dir.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(d.version.as_encoded_bytes());
    hash.update([0]);
    hash.update(d.slot.mission.as_bytes());
    hash.update(d.slot.percent.to_le_bytes());
    hash.update([d.slot.autosave as u8]);
    hash_contents(&mut hash, contents, 0)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn when(d: &SlotDir) -> String {
    chrono::DateTime::<chrono::Local>::from(d.modified).format("%Y-%m-%d %H:%M").to_string()
}

// Bind the review to the contents on both sides. Different backups often
// share a number, so read each relevant local copy once per scan.
struct Destinations(BTreeMap<PathBuf, (SlotDir, String)>);

impl Destinations {
    fn read(paths: &Paths, slots: &[SlotDir]) -> Result<Self> {
        let current = rig::slot_dirs(&rig::saves_dir(paths));
        if current.iter().filter_map(|d| d.dir.parent()).collect::<HashSet<_>>().len() > 1 {
            bail!("More than one local profile found. Causeway cannot choose which one to replace.");
        }
        let mut out = BTreeMap::new();
        for d in current {
            if slots.iter().any(|s| saveshare::replaces(&s.folder, &d.folder)) {
                let key = selection(&d, &d.dir)?;
                out.insert(d.dir.clone(), (d, key));
            }
        }
        Ok(Self(out))
    }

    fn reviewed(&self, d: &SlotDir, contents: &Path) -> Result<(String, Option<Replacement>)> {
        let mut hash = Sha256::new();
        hash.update(selection(d, contents)?);
        let mut count = 0;
        let mut newest: Option<&SlotDir> = None;
        for (local, id) in self.0.values().filter(|(s, _)| saveshare::replaces(&d.folder, &s.folder)) {
            hash.update(id);
            count += 1;
            if newest.is_none_or(|s| s.modified < local.modified) {
                newest = Some(local);
            }
        }
        let local = newest.map(|s| Replacement {
            when: when(s),
            percent: s.slot.percent.min(100),
            mission: s.slot.mission.clone(),
            older: d.modified < s.modified,
            count,
        });
        if let Some(r) = &local {
            hash.update(r.when.as_bytes());
            hash.update([r.older as u8]);
        }
        Ok((format!("{:x}", hash.finalize()), local))
    }
}

fn found_of(d: &SlotDir, pick: &Path, dest: &Destinations) -> Result<Found> {
    let source = d.dir.parent().and_then(|p| p.strip_prefix(pick).ok()).unwrap_or(Path::new(""));
    let (selection, local) = dest.reviewed(d, &d.dir)?;
    Ok(Found {
        selection,
        local,
        source: source.to_string_lossy().into_owned(),
        slot: d.slot.slot.clone(),
        mission: d.slot.mission.clone(),
        percent: d.slot.percent.min(100),
        autosave: d.slot.autosave,
        when: when(d),
    })
}

/// Check both the selected root and each physical slot. A different
/// install can share its data folder through a junction (LMB PR #12).
fn candidates(paths: &Paths, pick: &Path) -> Result<(PathBuf, Vec<SlotDir>)> {
    let pick = pick.canonicalize().with_context(|| format!("{} is not there", pick.display()))?;
    let mut own = Vec::new();
    for dir in [rig::saves_dir(paths), rig::backups_dir(paths)] {
        if dir.try_exists()? {
            own.push(dir.canonicalize()?);
        }
    }
    let overlaps = |dir: &Path| own.iter().any(|root| dir.starts_with(root) || root.starts_with(dir));
    if overlaps(&pick) {
        bail!("Pick another install's folder, not this one's saves");
    }
    let mut seen = HashSet::new();
    let mut slots = Vec::new();
    for mut d in find_slots(&pick) {
        let Ok(real) = d.dir.canonicalize() else { continue };
        if !real.starts_with(&pick) || overlaps(&real) || !seen.insert(real.clone()) {
            continue;
        }
        d.dir = real;
        slots.push(d);
    }
    Ok((pick, slots))
}

/// The slots the picked folder holds, newest first. Reads only.
pub fn scan(paths: &Paths, pick: &Path) -> Result<Vec<Found>> {
    if !pick.is_dir() {
        bail!("{} is not a folder", pick.display());
    }
    let (pick, slots) = candidates(paths, pick)?;
    let dest = Destinations::read(paths, &slots)?;
    slots.iter().map(|d| found_of(d, &pick, &dest)).collect()
}

/// Imports the selected copy from `pick`: refused while the game runs; the slot is copied into a
/// staging folder first, then saveshare::install backs up play\data and puts it in.
pub fn import(paths: &Paths, pick: &Path, selected: &str) -> Result<Installed> {
    if rig::game_running() {
        bail!("Close the game first");
    }
    let (_, slots) = candidates(paths, pick)?;
    let dest = Destinations::read(paths, &slots)?;
    let slot = slots.into_iter().find(|d| dest.reviewed(d, &d.dir).is_ok_and(|(key, _)| key == selected))
        .context("The selected save or its local copy changed. Pick the folder again to refresh the list.")?;
    let staging = saveshare::temp_dir("import");
    let result = (|| {
        rig::copy_slot(&slot.dir, &staging.join(&slot.folder)).context("Copying the slot")?;
        if dest.reviewed(&slot, &staging.join(&slot.folder))?.0 != selected {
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
        saveshare::install_tagged(paths, &staging, &manifest, BACKUP_TAG, |old| {
            let final_dest = Destinations::read(paths, std::slice::from_ref(&slot))?;
            if final_dest.0.keys().ne(old.iter()) || final_dest.reviewed(&slot, &staging.join(&slot.folder))?.0 != selected {
                bail!("The local slot changed or could not be read. Review the saves again.");
            }
            Ok(())
        })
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
    fn identical_folder_names_are_distinct_and_a_stale_click_never_imports_the_other_copy() {
        let other = saveshare::temp_dir("import-copies");
        let first = other.join("a");
        let second = other.join("b");
        let root = saveshare::temp_dir("import-selection");
        let paths = Paths::at(root.clone());
        let folder = "SARC0003~aa";
        put_slot(&first, folder, "Earlier", 12000, b"first");
        put_slot(&second, folder, "Later", 30000, b"second");
        let list = scan(&paths, &other).unwrap();
        assert_eq!(list.len(), 2);
        assert_ne!(list[0].selection, list[1].selection);
        assert_ne!(list[0].source, list[1].source);
        let earlier = &list.iter().find(|f| f.mission == "Earlier").unwrap().selection;
        let later = &list.iter().find(|f| f.mission == "Later").unwrap().selection;
        // Even when the header, timestamps on the version folder and
        // payload length stay the same, the old click must fail.
        fs::write(title_of(&first).join(folder).join("v2").join("0"), b"other").unwrap();
        assert!(import(&paths, &other, earlier).is_err());
        assert!(!rig::saves_dir(&paths).exists());
        assert!(import(&paths, &first, later).is_err());
        // A timestamp-only change on the same active version is safe.
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_650_000_000);
        rig::version_time(&title_of(&second).join(folder).join("v2"), time).unwrap();
        let mine = rig::saves_dir(&paths);
        put_slot(&mine, "SARC0001~bb", "Mine", 3000, b"mine");
        import(&paths, &other, later).unwrap();
        assert_eq!(fs::read(title_of(&mine).join(folder).join("v2").join("0")).unwrap(), b"second");
        let _ = fs::remove_dir_all(other);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn local_backups_are_excluded_even_if_picked_from_above() {
        let root = saveshare::temp_dir("import-paths");
        let paths = Paths::at(root.clone());
        let backups = rig::backups_dir(&paths);
        let snapshot = backups.join("older");
        put_slot(&snapshot, "SARC0002~aa", "Archived", 10000, b"backup");
        for pick in [&root, &backups, &snapshot, &title_of(&snapshot)] {
            assert!(scan(&paths, pick).is_err());
        }
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_cannot_offer_our_own_data_or_an_outside_copy() {
        use std::process::Command;
        let root = saveshare::temp_dir("junction");
        let paths = Paths::at(root.clone());
        let mine = rig::saves_dir(&paths);
        let other = root.join("other");
        let folder = "SARC0002~aa";
        put_slot(&mine, folder, "Mine", 3000, b"mine");
        put_slot(&other, "SARC0003~bb", "Other", 5000, b"other");
        let alias = other.join("linked");
        let nested = title_of(&other).join(folder);
        let inside = title_of(&other).join("SARC0003~bb").join("v2").join("link");
        for (link, target) in [(&alias, mine.clone()), (&nested, title_of(&mine).join(folder)), (&inside, mine.clone())] {
            // NTFS junctions work on stock Windows without developer mode.
            let status = Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command",
                    "$ErrorActionPreference = 'Stop'; New-Item -ItemType Junction -Path $env:CW_LINK -Target $env:CW_TARGET | Out-Null"])
                .env("CW_LINK", link)
                .env("CW_TARGET", target)
                .status().unwrap();
            assert!(status.success());
        }
        let ours = scan(&paths, &alias);
        let linked = scan(&paths, &other);
        fs::remove_dir(&inside).unwrap();
        let remaining = scan(&paths, &other);
        fs::remove_dir(&nested).unwrap();
        fs::remove_dir(&alias).unwrap();
        assert!(ours.is_err());
        assert!(linked.is_err());
        let list = remaining.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].mission, "Other");
        assert_eq!(fs::read(title_of(&mine).join(folder).join("v2").join("0")).unwrap(), b"mine");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn copied_versions_keep_the_newest_directory_even_when_it_sorts_first() {
        let other = saveshare::temp_dir("import-many-versions");
        let root = saveshare::temp_dir("import-version-to");
        let paths = Paths::at(root.clone());
        let folder = "SARC0003~aa";
        let slot = title_of(&other).join(folder);
        put_slot(&other, folder, "Older", 3000, b"old");
        fs::rename(slot.join("v2"), slot.join("v8")).unwrap();
        rig::version_time(&slot.join("v8"), std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000)).unwrap();
        put_slot(&other, folder, "Newer", 6000, b"new");
        let list = scan(&paths, &other).unwrap();
        assert_eq!(list[0].mission, "Newer");
        let mine = rig::saves_dir(&paths);
        put_slot(&mine, "SARC0001~bb", "Mine", 1000, b"mine");
        import(&paths, &other, &list[0].selection).unwrap();
        let dest = title_of(&mine).join(folder);
        for name in ["v2", "v8"] {
            let modified = |p: &Path| p.join(name).metadata().unwrap().modified().unwrap();
            assert_eq!(modified(&dest), modified(&slot));
        }
        let got = rig::slot_dirs(&mine).into_iter().find(|s| s.folder == folder).unwrap();
        assert_eq!(got.slot.mission, "Newer");
        let _ = fs::remove_dir_all(other);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn compares_the_same_number_and_requires_a_fresh_review_after_local_changes() {
        let other = saveshare::temp_dir("import-older");
        let root = saveshare::temp_dir("import-newer");
        let paths = Paths::at(root.clone());
        let mine = rig::saves_dir(&paths);
        let version = |data: &Path, name: &str| title_of(data).join(name).join("v2");
        let early = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_646_543_210);
        put_slot(&other, "SARC0003~aa", "Earlier", 60000, b"ab");
        put_slot(&other, "SARC0006~aa", "Unused", 500, b"cd");
        rig::version_time(&version(&other, "SARC0003~aa"), early).unwrap();
        let first = scan(&paths, &other).unwrap().into_iter().find(|s| s.mission == "Earlier").unwrap();
        assert!(first.local.is_none());
        put_slot(&mine, "sarc0003~zz", "Later", 1000, b"yz");
        put_slot(&mine, "SARC0001~ff", "Unrelated", 5000, b"xx");
        assert!(import(&paths, &other, &first.selection).is_err());
        let slots = scan(&paths, &other).unwrap();
        assert!(slots.iter().find(|s| s.mission == "Unused").unwrap().local.is_none());
        let same = slots.iter().find(|s| s.mission == "Earlier").unwrap();
        let local = same.local.as_ref().unwrap();
        assert!(local.older && local.percent < same.percent);
        assert_eq!(local.mission, "Later");
        assert_eq!(local.count, 1);
        let local_body = version(&mine, "sarc0003~zz").join("0");
        fs::write(&local_body, b"YY").unwrap();
        assert!(import(&paths, &other, &same.selection).is_err());
        assert_eq!(fs::read(&local_body).unwrap(), b"YY");
        let fresh = scan(&paths, &other).unwrap().into_iter().find(|s| s.mission == "Earlier").unwrap();
        let done = import(&paths, &other, &fresh.selection).unwrap();
        assert_eq!(fs::read(version(&rig::backups_dir(&paths).join(done.backup), "sarc0003~zz").join("0")).unwrap(), b"YY");
        assert_eq!(version(&mine, "SARC0003~aa").metadata().unwrap().modified().unwrap(), early);
        let after = scan(&paths, &other).unwrap().into_iter().find(|s| s.mission == "Earlier").unwrap();
        assert!(!after.local.unwrap().older);
        let _ = fs::remove_dir_all(other);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn multiple_matching_copies_must_all_be_reviewed_and_readable() {
        let other = saveshare::temp_dir("import-duplicates-from");
        let root = saveshare::temp_dir("import-duplicates-to");
        let paths = Paths::at(root.clone());
        let mine = rig::saves_dir(&paths);
        put_slot(&other, "SARC0003~a", "Source", 5000, b"x");
        put_slot(&mine, "SARC0003~b", "Older", 7000, b"b");
        put_slot(&mine, "SARC0003~c", "Newer", 6000, b"c");
        let first = &scan(&paths, &other).unwrap()[0];
        assert_eq!(first.local.as_ref().unwrap().count, 2);
        let orphan = title_of(&mine).join("SARC0003~z");
        fs::create_dir_all(&orphan).unwrap();
        fs::write(orphan.join("keep"), b"z").unwrap();
        assert!(import(&paths, &other, &first.selection).is_err());
        assert_eq!(fs::read(orphan.join("keep")).unwrap(), b"z");
        assert_eq!(rig::slot_dirs(&mine).len(), 2);
        assert!(!title_of(&mine).join("SARC0003~a").exists());
        let _ = fs::remove_dir_all(other);
        let _ = fs::remove_dir_all(root);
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

        let selected = &list.iter().find(|f| f.slot == "SARC0003").unwrap().selection;
        let done = import(&paths, &other, selected).unwrap();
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
