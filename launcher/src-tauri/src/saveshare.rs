//! Story saves sent between friends: one SARC slot folder zipped with a small manifest, and putting
//! a friend's slot into play\data after a backup. The network side is in online.rs; this file only
//! packs, checks, unpacks and copies, so it can be tested on temp folders.
//!
//! The zip holds `causeway-save.json` and `<folder>/...`, the whole slot folder (SARC0015~<id>
//! with its vN folders). Unpacking takes only those names: no "..", no absolute or drive paths,
//! nothing outside the slot.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use crate::rig::{self, Paths, SlotDir};

/// the worker refuses anything bigger
pub const MAX_ZIP: usize = 8 * 1024 * 1024;
/// what the files of one zip may add up to once unpacked (a slot is about 0.5 MB)
const MAX_UNPACKED: u64 = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 2000;
pub const MANIFEST: &str = "causeway-save.json";
/// the backup tag before a friend's slot goes in
pub const BACKUP_TAG: &str = "before-friend-save";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Manifest {
    pub mission: String,
    pub percent: u32,
    /// "SARC0015"
    pub slot: String,
    /// "SARC0015~f3ad35e1a05a7da0"
    pub folder: String,
    /// the user and title folders it came from, used when the receiver has none yet
    pub user: String,
    pub title: String,
    pub causeway_build: String,
    /// local time of the sender, "2026-12-13 12:00"
    pub created: String,
}

/// What the confirm shows before sending.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Preview {
    pub slot: String,
    pub mission: String,
    pub percent: u32,
}

/// The story slot that changed last: the one that is sent.
pub fn newest_slot(data: &Path) -> Option<SlotDir> {
    rig::slot_dirs(data).into_iter().max_by_key(|d| d.modified)
}

pub fn preview(data: &Path) -> Option<Preview> {
    newest_slot(data).map(|d| Preview { slot: d.slot.slot, mission: d.slot.mission, percent: d.slot.percent.min(100) })
}

/// a folder name that is safe as one path part
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && name != "."
        && name != ".."
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '~' | '.'))
}

/// "SARC0015~f3ad..." or "SARC0015"
fn slot_folder_ok(folder: &str) -> bool {
    plain_name(folder) && folder.to_ascii_uppercase().starts_with("SARC") && !folder.contains('.')
}

fn slot_base(folder: &str) -> &str {
    folder.split('~').next().unwrap_or(folder)
}

/// Preview and installation must agree, including when the suffix differs.
pub(crate) fn replaces(folder: &str, existing: &str) -> bool {
    !existing.to_ascii_lowercase().ends_with(".partial") && slot_base(folder).eq_ignore_ascii_case(slot_base(existing))
}

/// Zips one slot folder with its manifest. Deflate only. Refuses a zip over 8 MB.
pub fn pack(slot: &SlotDir, causeway_build: &str) -> Result<(Vec<u8>, Manifest)> {
    let manifest = Manifest {
        // the worker takes plain text only
        mission: slot.slot.mission.chars().filter(|c| !c.is_control() && !"<>\"`\\".contains(*c)).take(64).collect(),
        percent: slot.slot.percent.min(100),
        slot: slot.slot.slot.clone(),
        folder: slot.folder.clone(),
        user: slot.user.clone(),
        title: slot.title.clone(),
        causeway_build: causeway_build.chars().take(64).collect(),
        created: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
    };
    if !slot_folder_ok(&manifest.folder) {
        bail!("That save slot has an odd folder name");
    }
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut zw = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zw.start_file(MANIFEST, opts)?;
    zw.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    let mut total = 0u64;
    add_tree(&mut zw, &slot.dir, &manifest.folder, opts, &mut total)?;
    let bytes = zw.finish()?.into_inner();
    if bytes.len() > MAX_ZIP {
        bail!("The save is over 8 MB");
    }
    Ok((bytes, manifest))
}

fn add_tree(zw: &mut zip::ZipWriter<Cursor<Vec<u8>>>, dir: &Path, prefix: &str, opts: zip::write::SimpleFileOptions, total: &mut u64) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir).with_context(|| format!("Reading {}", dir.display()))?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    zw.add_directory(format!("{prefix}/"), opts)?;
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        if !plain_name(&name) {
            bail!("The save has an odd file name: {name}");
        }
        let kind = e.file_type()?;
        let inner = format!("{prefix}/{name}");
        if kind.is_dir() {
            add_tree(zw, &e.path(), &inner, opts, total)?;
        } else if kind.is_file() {
            let data = fs::read(e.path()).with_context(|| format!("Reading {}", e.path().display()))?;
            *total += data.len() as u64;
            if *total > MAX_UNPACKED {
                bail!("The save is too big to send");
            }
            zw.start_file(inner, opts)?;
            zw.write_all(&data)?;
        }
    }
    Ok(())
}

/// Checks one name inside the zip: only `MANIFEST` and paths under `folder/`, plain parts only.
/// Gives the path parts below the slot folder (empty for the folder itself).
fn check_entry<'a>(name: &'a str, folder: &str) -> Result<Vec<&'a str>> {
    let bad = || anyhow!("The save ZIP has a path that is not allowed: {}", name.chars().take(80).collect::<String>());
    if name.contains('\\') || name.contains(':') || name.starts_with('/') || name.contains('\0') {
        return Err(bad());
    }
    let mut parts: Vec<&str> = name.split('/').collect();
    if parts.last() == Some(&"") {
        parts.pop(); // a directory entry ends in '/'
    }
    if parts.is_empty() || parts[0] != folder || parts.iter().any(|p| !plain_name(p)) {
        return Err(bad());
    }
    Ok(parts[1..].to_vec())
}

/// Unpacks a friend's save into `into` (a fresh temp folder), checking every path.
/// Gives the manifest; the slot ends up in `into/<manifest.folder>`.
pub fn unpack(bytes: &[u8], into: &Path) -> Result<Manifest> {
    if bytes.len() > MAX_ZIP {
        bail!("The save is over 8 MB");
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).context("The save is not a ZIP")?;
    if zip.len() > MAX_ENTRIES {
        bail!("The save ZIP has too many files");
    }
    let manifest: Manifest = {
        let mut f = zip.by_name(MANIFEST).context("The save ZIP has no Causeway manifest")?;
        let mut buf = Vec::new();
        f.by_ref().take(64 * 1024).read_to_end(&mut buf)?;
        serde_json::from_slice(&buf).context("The save manifest is damaged")?
    };
    if !slot_folder_ok(&manifest.folder) || slot_base(&manifest.folder) != manifest.slot {
        bail!("The save manifest names an odd slot");
    }
    if !plain_name(&manifest.user) || !plain_name(&manifest.title) {
        bail!("The save manifest names an odd folder");
    }
    let root = into.join(&manifest.folder);
    fs::create_dir_all(&root).with_context(|| format!("Making {}", root.display()))?;
    let mut total = 0u64;
    let mut files = 0;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        let name = f.name().to_owned();
        if name == MANIFEST {
            continue;
        }
        let parts = check_entry(&name, &manifest.folder)?;
        // the zip crate's own check, too
        if f.enclosed_name().is_none() {
            bail!("The save ZIP has a path that is not allowed");
        }
        let mut dest: PathBuf = root.clone();
        for p in &parts {
            dest.push(p);
        }
        if f.is_dir() {
            fs::create_dir_all(&dest)?;
            continue;
        }
        if parts.is_empty() {
            bail!("The save ZIP has a path that is not allowed");
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::File::create(&dest).with_context(|| format!("Writing {}", dest.display()))?;
        // never trust the sizes in the zip: count what comes out
        let left = MAX_UNPACKED - total;
        let n = std::io::copy(&mut f.by_ref().take(left + 1), &mut out)?;
        total += n;
        if total > MAX_UNPACKED {
            bail!("The save unpacks to too much");
        }
        files += 1;
    }
    if files == 0 {
        bail!("The save ZIP is empty");
    }
    Ok(manifest)
}

/// What "use this save" did: the backup to put back, and the slot that came in.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Installed {
    pub backup: String,
    pub folder: String,
    pub mission: String,
    pub percent: u32,
    /// a slot with the same SARC number was there (it is in the backup)
    pub replaced: bool,
}

/// Puts the unpacked slot (`unpacked/<manifest.folder>`) into play\data. A backup of play\data
/// comes first, always; only a slot with the same SARC number is replaced, never any other.
/// Refuses while the game runs; the backup comes first, always.
pub fn install(paths: &Paths, unpacked: &Path, manifest: &Manifest) -> Result<Installed> {
    install_tagged(paths, unpacked, manifest, BACKUP_TAG, |_| Ok(()))
}

/// install, with the backup named `<tag>-<time>` (the save import uses its own tag).
pub fn install_tagged(
    paths: &Paths,
    unpacked: &Path,
    manifest: &Manifest,
    tag: &str,
    check: impl FnOnce(&[PathBuf]) -> Result<()>,
) -> Result<Installed> {
    let from = unpacked.join(&manifest.folder);
    if !from.is_dir() || !slot_folder_ok(&manifest.folder) {
        bail!("The unpacked save is not there");
    }
    let data = rig::saves_dir(paths);
    fs::create_dir_all(&data).with_context(|| format!("Making {}", data.display()))?;
    // 1. the backup, before anything in play\data changes
    if rig::game_running() {
        bail!("Close the game first");
    }
    let backup = rig::backup_saves(paths, tag)?;

    // 2. where this pc keeps its story slots: the one local profile when there is one; the
    // sender's user and title when this pc has none yet (first save on a fresh PC); refuse when
    // several local profiles exist, since it is not clear which one the save belongs to
    let mut title_dirs: Vec<PathBuf> = rig::slot_dirs(&data)
        .into_iter()
        .filter_map(|d| d.dir.parent().map(Path::to_owned))
        .collect();
    title_dirs.sort();
    title_dirs.dedup();
    if title_dirs.len() > 1 {
        bail!("More than one profile found: it is not clear which one this save belongs to (backup {backup})");
    }
    let title_dir = title_dirs.into_iter().next().unwrap_or_else(|| data.join("7952987A").join("saves").join(&manifest.user).join(&manifest.title));
    fs::create_dir_all(&title_dir).with_context(|| format!("Making {}", title_dir.display()))?;

    // 3. copied in under a temporary name first, so a half copy never looks like a slot
    let staging = title_dir.join(format!("incoming-{}.partial", std::process::id()));
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    if let Err(e) = rig::copy_slot(&from, &staging) {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }

    // 4. only now, with the backup made: the slot with the same number is moved aside (not yet
    // deleted), the new one named in, and only then the old one goes. Any failure puts the old
    // slot back where it was, so play\data is never left without it.
    let mut aside: Vec<(PathBuf, PathBuf)> = Vec::new();
    let swapped = (|| -> Result<()> {
        let mut old = Vec::new();
        for entry in fs::read_dir(&title_dir)? {
            let entry = entry?;
            if replaces(&manifest.folder, &entry.file_name().to_string_lossy()) && entry.file_type()?.is_dir() {
                old.push(entry.path());
            }
        }
        old.sort();
        check(&old)?;
        if rig::game_running() {
            bail!("Close the game first");
        }
        for (i, p) in old.iter().enumerate() {
            let to = title_dir.join(format!("replaced-{}-{i}.partial", std::process::id()));
            fs::rename(p, &to).with_context(|| format!("Moving {} aside", p.display()))?;
            aside.push((p.clone(), to));
        }
        fs::rename(&staging, title_dir.join(&manifest.folder)).context("Naming the new slot")
    })();
    if let Err(e) = swapped {
        for (was, now) in aside.iter().rev() {
            let _ = fs::rename(now, was);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(e.context(format!("Your saves are as they were (backup {backup})")));
    }
    for (_, now) in &aside {
        let _ = fs::remove_dir_all(now);
    }
    Ok(Installed { backup, folder: manifest.folder.clone(), mission: manifest.mission.clone(), percent: manifest.percent, replaced: !aside.is_empty() })
}

/// A fresh folder under the temp folder for one unpack.
pub fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    std::env::temp_dir().join(format!("causeway-{tag}-{}-{nanos}", std::process::id()))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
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

    /// a fake play\data with story slots, under a fresh temp folder
    fn fake_pc(tag: &str, slots: &[(&str, &str, u16, &[u8])]) -> (PathBuf, Paths) {
        let root = temp_dir(tag);
        let paths = Paths::at(root.clone());
        let title = rig::saves_dir(&paths).join("7952987A").join("saves").join("0009000000000001").join(TITLE);
        for (folder, mission, word, body) in slots {
            let v = title.join(folder).join("v3");
            fs::create_dir_all(v.join("blobs")).unwrap();
            fs::write(v.join("1"), header(mission, *word)).unwrap();
            fs::write(v.join("0"), body).unwrap();
            fs::write(v.join("blobs").join("b"), b"blob").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        fs::create_dir_all(title.join("Player~1234")).unwrap();
        fs::write(title.join("Player~1234").join("keep"), b"profile").unwrap();
        (root, paths)
    }

    fn title_dir(paths: &Paths) -> PathBuf {
        rig::saves_dir(paths).join("7952987A").join("saves").join("0009000000000001").join(TITLE)
    }

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zw = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        for (n, b) in entries {
            zw.start_file(*n, o).unwrap();
            zw.write_all(b).unwrap();
        }
        zw.finish().unwrap().into_inner()
    }

    fn manifest_json(folder: &str) -> Vec<u8> {
        serde_json::to_vec(&Manifest {
            mission: "m".into(),
            percent: 10,
            slot: slot_base(folder).into(),
            folder: folder.into(),
            user: "0009000000000001".into(),
            title: TITLE.into(),
            causeway_build: "b".into(),
            created: "now".into(),
        })
        .unwrap()
    }

    #[test]
    fn send_picks_the_newest_slot_and_round_trips() {
        let (root, paths) = fake_pc("share-a", &[("SARC0000~aa", "Car Service", 13107, b"old"), ("SARC0015~bb", "(Autosave) Island Dreams", 32767, b"new")]);
        let data = rig::saves_dir(&paths);
        let p = preview(&data).unwrap();
        assert_eq!(p, Preview { slot: "SARC0015".into(), mission: "Island Dreams".into(), percent: 50 });
        let (bytes, m) = pack(&newest_slot(&data).unwrap(), "ab-1226").unwrap();
        assert_eq!((m.folder.as_str(), m.percent, m.causeway_build.as_str()), ("SARC0015~bb", 50, "ab-1226"));
        assert!(bytes.len() < MAX_ZIP);
        let out = temp_dir("share-a-out");
        let back = unpack(&bytes, &out).unwrap();
        assert_eq!(back, m);
        assert_eq!(fs::read(out.join("SARC0015~bb").join("v3").join("0")).unwrap(), b"new");
        assert_eq!(fs::read(out.join("SARC0015~bb").join("v3").join("blobs").join("b")).unwrap(), b"blob");
        // the sender's saves are only read
        assert_eq!(fs::read(title_dir(&paths).join("SARC0015~bb").join("v3").join("0")).unwrap(), b"new");
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(out);
    }

    #[test]
    fn unpack_refuses_paths_outside_the_slot() {
        let m = manifest_json("SARC0015~bb");
        let bad: &[&str] = &[
            "SARC0015~bb/../evil",
            "../evil",
            "/abs/evil",
            "C:/evil",
            "SARC0015~bb\\..\\evil",
            "OTHER/file",
            "SARC0001~cc/file",
            "SARC0015~bb//x",
            "SARC0015~bb/./x",
        ];
        for name in bad {
            let out = temp_dir("share-bad");
            let z = zip_of(&[(MANIFEST, &m), (name, b"x")]);
            assert!(unpack(&z, &out).is_err(), "{name} was let through");
            assert!(!out.parent().unwrap().join("evil").exists());
            let _ = fs::remove_dir_all(out);
        }
        // a manifest naming an odd folder or user
        for folder in ["..", "SARC/../x", "Player~1", "SARC0015~bb.."] {
            let out = temp_dir("share-bad");
            let mut mm: Manifest = serde_json::from_slice(&m).unwrap();
            mm.folder = folder.into();
            mm.slot = slot_base(folder).into();
            let z = zip_of(&[(MANIFEST, &serde_json::to_vec(&mm).unwrap()), ("SARC0015~bb/x", b"x")]);
            assert!(unpack(&z, &out).is_err(), "folder {folder} was let through");
            let _ = fs::remove_dir_all(out);
        }
        let out = temp_dir("share-bad");
        let mut mm: Manifest = serde_json::from_slice(&m).unwrap();
        mm.user = "..".into();
        assert!(unpack(&zip_of(&[(MANIFEST, &serde_json::to_vec(&mm).unwrap()), ("SARC0015~bb/x", b"x")]), &out).is_err());
        // no manifest, not a zip, empty
        assert!(unpack(&zip_of(&[("SARC0015~bb/x", b"x")]), &out).is_err());
        assert!(unpack(b"PK\x03\x04 not really", &out).is_err());
        assert!(unpack(&zip_of(&[(MANIFEST, &m)]), &out).is_err());
        assert!(unpack(&vec![0u8; MAX_ZIP + 1], &out).is_err());
        let _ = fs::remove_dir_all(out);
    }

    #[test]
    fn use_backs_up_first_adds_a_new_slot_and_keeps_the_others() {
        let (sroot, sender) = fake_pc("share-s", &[("SARC0007~ff", "Chapter 3", 45000, b"friend")]);
        let (bytes, m) = pack(&newest_slot(&rig::saves_dir(&sender)).unwrap(), "b").unwrap();
        let (root, paths) = fake_pc("share-r", &[("SARC0000~aa", "Car Service", 13107, b"mine0"), ("SARC0015~bb", "Island Dreams", 32767, b"mine15")]);
        let out = temp_dir("share-r-out");
        let man = unpack(&bytes, &out).unwrap();
        assert_eq!(man, m);
        let done = install(&paths, &out, &man).unwrap();
        assert!(done.backup.starts_with("before-friend-save-"));
        assert!(!done.replaced);
        let t = title_dir(&paths);
        assert_eq!(fs::read(t.join("SARC0007~ff").join("v3").join("0")).unwrap(), b"friend");
        assert_eq!(fs::read(t.join("SARC0000~aa").join("v3").join("0")).unwrap(), b"mine0");
        assert_eq!(fs::read(t.join("SARC0015~bb").join("v3").join("0")).unwrap(), b"mine15");
        assert_eq!(fs::read(t.join("Player~1234").join("keep")).unwrap(), b"profile");
        assert!(fs::read_dir(&t).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".partial")));
        // the backup holds the saves as they were, without the friend's slot
        let b = rig::backups_dir(&paths).join(&done.backup);
        assert!(rig::save_slots(&b).iter().all(|s| s.slot != "SARC0007"));
        assert_eq!(rig::save_slots(&b).len(), 2);
        // put back my old save: the existing restore, one call
        rig::restore_saves(&paths, &done.backup).unwrap();
        let slots: Vec<String> = rig::save_slots(&rig::saves_dir(&paths)).into_iter().map(|s| s.slot).collect();
        assert_eq!(slots, vec!["SARC0000", "SARC0015"]);
        for d in [sroot, root, out] {
            let _ = fs::remove_dir_all(d);
        }
    }

    #[test]
    fn use_replaces_only_the_same_slot_number_after_the_backup() {
        let (sroot, sender) = fake_pc("share-s2", &[("SARC0015~ff", "Chapter 3", 45000, b"friend")]);
        let (bytes, _) = pack(&newest_slot(&rig::saves_dir(&sender)).unwrap(), "b").unwrap();
        let (root, paths) = fake_pc("share-r2", &[("SARC0000~aa", "Car Service", 13107, b"mine0"), ("SARC0015~bb", "Island Dreams", 32767, b"mine15")]);
        let out = temp_dir("share-r2-out");
        let man = unpack(&bytes, &out).unwrap();
        let done = install(&paths, &out, &man).unwrap();
        assert!(done.replaced);
        let t = title_dir(&paths);
        assert!(!t.join("SARC0015~bb").exists());
        assert_eq!(fs::read(t.join("SARC0015~ff").join("v3").join("0")).unwrap(), b"friend");
        assert_eq!(fs::read(t.join("SARC0000~aa").join("v3").join("0")).unwrap(), b"mine0");
        let b = rig::backups_dir(&paths).join(&done.backup);
        let tb = b.join("7952987A").join("saves").join("0009000000000001").join(TITLE);
        assert_eq!(fs::read(tb.join("SARC0015~bb").join("v3").join("0")).unwrap(), b"mine15");
        for d in [sroot, root, out] {
            let _ = fs::remove_dir_all(d);
        }
    }

    #[test]
    fn use_on_a_pc_with_no_saves_yet() {
        let (sroot, sender) = fake_pc("share-s3", &[("SARC0001~ff", "Chapter 1", 6000, b"friend")]);
        let (bytes, _) = pack(&newest_slot(&rig::saves_dir(&sender)).unwrap(), "b").unwrap();
        let root = temp_dir("share-r3");
        let paths = Paths::at(root.clone());
        let out = temp_dir("share-r3-out");
        let man = unpack(&bytes, &out).unwrap();
        let done = install(&paths, &out, &man).unwrap();
        assert_eq!(fs::read(title_dir(&paths).join("SARC0001~ff").join("v3").join("0")).unwrap(), b"friend");
        assert!(rig::backups_dir(&paths).join(&done.backup).is_dir());
        for d in [sroot, root, out] {
            let _ = fs::remove_dir_all(d);
        }
    }

    #[test]
    fn hash_is_hex_sha256() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
