use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::Path;
use tempfile::TempDir;

use super::Request::*;
use super::*;

struct Home {
    home: TempDir,
    dirs: MacDirs,
    slot: String,
    live: PathBuf,
}

impl Home {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let dirs = MacDirs::new(home.path());
        let slot = format!("{:08X}", 7);
        let live = dirs.data.join(&slot).join(SAVES);
        Self {
            home,
            dirs,
            slot,
            live,
        }
    }

    fn put(&self, path: &str, bytes: &[u8]) {
        let file = self.live.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }

    fn backup(&self) -> Result<Catalog> {
        manage(
            &self.dirs,
            Backup {
                slot: self.slot.clone(),
            },
        )
    }

    fn snapshot(&self) -> String {
        self.backup().unwrap().copies[0].id.clone()
    }

    fn copy_dir(&self, id: &str) -> PathBuf {
        folder(&self.dirs).join(id)
    }

    fn restore(&self, id: &str) -> Result<Catalog> {
        manage(&self.dirs, Restore { id: id.into() })
    }

    fn verify(&self, id: &str) -> Result<Catalog> {
        manage(&self.dirs, Verify { id: id.into() })
    }
}

fn contents(path: &Path, file: &str) -> Vec<u8> {
    fs::read(path.join(file)).unwrap()
}

#[test]
fn snapshot_round_trip_preserves_the_displaced_saves_and_only_changes_the_selected_tree() {
    let h = Home::new();
    assert!(manage(&h.dirs, List).unwrap().slots.is_empty());
    let private = prepare_folder(&h.dirs).unwrap();
    assert_eq!(private.metadata().unwrap().mode() & 0o777, 0o700);
    h.put("résumé/new", b"saved");
    h.put("empty", b"");
    fs::create_dir(h.live.join("directory")).unwrap();
    let sibling = h.live.with_file_name("storage");
    fs::create_dir(&sibling).unwrap();
    fs::write(sibling.join("settings"), b"untouched").unwrap();
    let saved = h.backup().unwrap();
    assert_eq!((saved.copies[0].files, saved.copies[0].bytes), (2, 5));
    let id = &saved.copies[0].id;
    let backup = h.copy_dir(id).join(SAVES);
    assert_eq!(backup.metadata().unwrap().mode() & 0o777, 0o700);
    assert_eq!(
        backup.join("empty").metadata().unwrap().mode() & 0o777,
        0o600
    );
    assert!(!backup.join("storage").exists());
    fs::write(backup.join(".DS_Store"), b"view").unwrap();
    h.verify(id).unwrap();

    h.put("résumé/new", b"played");
    h.put("other", b"another");
    let original = h.live.metadata().unwrap().ino();
    let restored = h.restore(id).unwrap();
    assert_eq!(restored.copies.len(), 2);
    let previous = restored.copies.iter().find(|item| item.previous).unwrap();
    let old = h.copy_dir(&previous.id).join(SAVES);
    assert_eq!(old.metadata().unwrap().ino(), original);
    assert_eq!(contents(&old, "other"), b"another");
    assert_eq!(contents(&h.live, "résumé/new"), b"saved");
    assert!(!h.live.join("other").exists());
    assert!(h.live.join("directory").is_dir());
    assert_eq!(contents(&sibling, "settings"), b"untouched");
    h.verify(id).unwrap();
    h.restore(&previous.id).unwrap();
    assert_eq!(contents(&h.live, "résumé/new"), b"played");
    assert_eq!(contents(&h.live, "other"), b"another");
}

#[test]
fn a_missing_live_tree_can_be_recreated_and_duplicate_backups_are_independent() {
    let h = Home::new();
    h.put("large", &[8; 131073]);
    let id = h.snapshot();
    let id2 = h.snapshot();
    assert_ne!(id, id2);
    fs::rename(&h.dirs.data, h.home.path().join("moved")).unwrap();
    let result = h.restore(&id).unwrap();
    assert_eq!(result.copies.len(), 2);
    assert_eq!(contents(&h.live, "large"), vec![8; 131073]);
    h.put("large", b"new");
    h.verify(&id).unwrap();
    h.verify(&id2).unwrap();
}

#[test]
fn same_size_corruption_renames_and_missing_files_block_restore_without_touching_live_saves() {
    let h = Home::new();
    h.put("one", b"there");
    let id = h.snapshot();
    h.put("one", b"current");
    let root = h.copy_dir(&id).join(SAVES);
    fs::write(root.join("one"), b"other").unwrap();
    assert!(h.verify(&id).is_err() && h.restore(&id).is_err());
    fs::rename(root.join("one"), root.join("two")).unwrap();
    fs::write(root.join("two"), b"there").unwrap();
    assert!(h.restore(&id).is_err());
    fs::remove_file(root.join("two")).unwrap();
    assert!(h.restore(&id).is_err());
    assert_eq!(contents(&h.live, "one"), b"current");
    let state = manage(&h.dirs, List).unwrap();
    assert_eq!((state.copies.len(), state.incomplete), (1, 0));
}

#[test]
fn rejects_untrusted_identifiers_corrupt_records_and_unfinished_directories() {
    let h = Home::new();
    h.put("one", b"untouched");
    let id = h.snapshot();
    for path in [
        "",
        "..",
        "../other",
        "/tmp",
        "abcdefgh",
        "test/dir",
        "x\0y",
        ".pending-",
    ] {
        assert!(manage(&h.dirs, Backup { slot: path.into() }).is_err());
        assert!(h.restore(path).is_err());
        assert!(h.verify(path).is_err());
    }
    assert!(h.restore(&format!("../{id}")).is_err());
    let record = h.copy_dir(&id).join(RECORD);
    let mut meta: Record = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    meta.slot = "../other".into();
    fs::write(&record, serde_json::to_vec(&meta).unwrap()).unwrap();
    fs::create_dir(h.copy_dir(".pending-crash")).unwrap();
    assert!(h.restore(&id).is_err());
    assert_eq!(contents(&h.live, "one"), b"untouched");
    let list = manage(&h.dirs, List).unwrap();
    assert_eq!((list.copies.len(), list.incomplete), (0, 2));
}

#[test]
fn links_and_sockets_are_rejected_and_in_tree_hard_links_are_copied_as_independent_files() {
    let h = Home::new();
    h.put("one", b"original");
    let link = h.live.join("two");
    symlink(h.home.path(), &link).unwrap();
    assert!(h.backup().is_err());
    fs::remove_file(&link).unwrap();
    // Keep the socket path short enough for macOS sun_path even when
    // TMPDIR contains the per-user folder hierarchy.
    let socket_name = h.home.path().join("s");
    let socket = UnixListener::bind(&socket_name).unwrap();
    fs::rename(socket_name, &link).unwrap();
    assert!(h.backup().is_err());
    drop(socket);
    fs::remove_file(&link).unwrap();
    fs::hard_link(h.live.join("one"), &link).unwrap();
    let id = h.snapshot();
    let backup = h.copy_dir(&id).join(SAVES);
    assert_eq!(backup.join("one").metadata().unwrap().nlink(), 1);
    fs::hard_link(&link, h.home.path().join("external")).unwrap();
    assert!(h.backup().is_err() && h.restore(&id).is_err());
    assert_eq!(contents(&h.live, "one"), b"original");
}

#[test]
fn cannot_follow_a_link_in_any_selected_save_or_backup_root() {
    let h = Home::new();
    h.put("one", b"safe");
    let id = h.snapshot();
    let moved = h.home.path().join("moved");
    for path in [
        h.copy_dir(&id).join(SAVES),
        h.copy_dir(&id),
        folder(&h.dirs),
        h.live.clone(),
        h.dirs.data.join(&h.slot),
        h.dirs.data.clone(),
    ] {
        fs::rename(&path, &moved).unwrap();
        symlink(&moved, &path).unwrap();
        assert!(h.restore(&id).is_err());
        fs::remove_file(&path).unwrap();
        fs::rename(&moved, &path).unwrap();
    }
    h.verify(&id).unwrap();
}

#[test]
fn cross_process_profile_lock_excludes_save_operations_and_empty_saves_are_refused() {
    let h = Home::new();
    fs::create_dir_all(&h.live).unwrap();
    assert!(h.backup().is_err());
    h.put("one", b"first");
    let id = h.snapshot();
    let lock = profile_lock(&h.dirs).unwrap();
    assert!(h.backup().is_err() && h.restore(&id).is_err());
    drop(lock);
    h.verify(&id).unwrap();
}

impl Home {
    fn protect(&self) -> Result<Protection> {
        let lock = profile_lock(&self.dirs)?;
        before_play(&self.dirs, &lock)
    }
}

#[test]
fn play_reuses_only_verified_copies_and_handles_all_live_folders() {
    let h = Home::new();
    assert_eq!(h.protect().unwrap(), Protection::default());
    assert!(!folder(&h.dirs).exists());
    h.put(".DS_Store", b"finder");
    assert_eq!(h.protect().unwrap(), Protection::default());
    assert!(!folder(&h.dirs).exists());
    h.put("save/start", b"first");
    let manual = h.snapshot();
    let other = h.dirs.data.join(format!("{:08X}", 8)).join(SAVES);
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("entry"), b"second").unwrap();
    assert_eq!(
        h.protect().unwrap(),
        Protection {
            created: 1,
            reused: 1
        }
    );
    assert_eq!(
        h.protect().unwrap(),
        Protection {
            created: 0,
            reused: 2
        }
    );
    let copies = manage(&h.dirs, List).unwrap().copies;
    assert_eq!(copies.len(), 2);
    let previous = copies.iter().find(|item| item.automatic).unwrap();
    assert!(!previous.previous);
    assert_ne!(previous.slot, h.slot);
    let path = h.copy_dir(&previous.id).join(SAVES).join("entry");
    fs::write(&path, b"broken").unwrap();
    assert!(h.verify(&previous.id).is_err());
    h.put("save/start", b"later");
    assert_eq!(
        h.protect().unwrap(),
        Protection {
            created: 2,
            reused: 0
        }
    );
    assert_eq!(fs::read(&path).unwrap(), b"broken");
    assert_eq!(
        h.protect().unwrap(),
        Protection {
            created: 0,
            reused: 2
        }
    );
    h.verify(&manual).unwrap();
    let copies = manage(&h.dirs, List).unwrap().copies;
    assert_eq!(copies.len(), 4);
    let automatic = copies.iter().find(|item| item.slot == h.slot).unwrap();
    assert!(automatic.automatic);
    h.put("save/start", b"other");
    h.restore(&automatic.id).unwrap();
    assert_eq!(contents(&h.live, "save/start"), b"later");
    assert_eq!(contents(&other, "entry"), b"second");
}

#[test]
fn deleting_a_backup_removes_only_that_copy_and_keeps_live_saves() {
    let h = Home::new();
    h.put("one", b"live");
    let first = h.snapshot();
    h.put("two", b"more");
    let second = h.snapshot();
    assert_ne!(first, second);
    let result = manage(&h.dirs, Delete { id: first.clone() }).unwrap();
    assert_eq!(result.copies.len(), 1);
    assert_eq!(result.copies[0].id, second);
    assert!(result.message.contains("Deleted the backup copy"));
    assert!(!h.copy_dir(&first).exists());
    assert!(h.copy_dir(&second).exists());
    assert_eq!(contents(&h.live, "one"), b"live");
    assert_eq!(contents(&h.live, "two"), b"more");
    assert!(h.verify(&first).is_err());
    h.verify(&second).unwrap();
}

#[test]
fn delete_refuses_unknown_ids_pending_directories_and_symlinks() {
    let h = Home::new();
    h.put("one", b"live");
    let id = h.snapshot();
    for path in ["", "..", "../other", ".pending-crash", "not-a-backup"] {
        assert!(manage(&h.dirs, Delete { id: path.into() }).is_err());
    }
    let pending = h.copy_dir(".pending-crash");
    fs::create_dir(&pending).unwrap();
    assert!(manage(&h.dirs, Delete { id: ".pending-crash".into() }).is_err());
    let outside = h.home.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep"), b"safe").unwrap();
    symlink(&outside, h.copy_dir(&id).join(SAVES).join("link")).unwrap();
    assert!(manage(&h.dirs, Delete { id: id.clone() }).is_err());
    assert!(outside.join("keep").exists());
    assert!(h.copy_dir(&id).join(RECORD).exists());
    fs::remove_file(h.copy_dir(&id).join(SAVES).join("link")).unwrap();
    let listed = manage(&h.dirs, List).unwrap();
    assert_eq!((listed.copies.len(), listed.incomplete), (1, 1));
    let removed = manage(&h.dirs, Delete { id: id.clone() }).unwrap();
    assert_eq!((removed.copies.len(), removed.incomplete), (0, 1));
    assert!(!h.copy_dir(&id).exists());
    assert!(pending.exists());
    assert_eq!(contents(&h.live, "one"), b"live");
}

#[test]
fn an_unsafe_live_folder_stops_protection_and_keeps_the_last_copy() {
    let h = Home::new();
    h.put("entry", b"good");
    let id = h.snapshot();
    symlink(h.home.path(), h.live.join("nested")).unwrap();
    assert!(h.protect().is_err());
    h.verify(&id).unwrap();
    assert_eq!(manage(&h.dirs, List).unwrap().copies.len(), 1);
    assert_eq!(contents(&h.live, "entry"), b"good");
}
