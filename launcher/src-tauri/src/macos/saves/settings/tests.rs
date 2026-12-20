use super::*;
use crate::macos::{Desktop, tests::Sandbox};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

fn slot() -> String {
    format!("{:08X}", 7)
}

fn prepare(desk: &Desktop, text: &str) -> PathBuf {
    let dir = desk.dirs.data.join(slot());
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.ini");
    fs::write(&path, text).unwrap();
    path
}

fn open(desk: &Desktop) -> Value {
    serde_json::to_value(desk.f10(Request::Open { slot: slot() }).unwrap()).unwrap()
}

fn save(view: &Value, value: &str) -> Request {
    serde_json::from_value(json!({
        "kind":"save", "slot":slot(), "revision":view["revision"],
        "changes":[{"key":"frame_rate","value":value}]
    }))
    .unwrap()
}

fn undo(receipt: &Value) -> Request {
    Request::Undo {
        slot: slot(),
        revision: receipt["revision"].as_str().unwrap().into(),
    }
}

fn backups(path: &Path) -> Vec<PathBuf> {
    fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|item| item.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "bak"))
        .collect()
}

#[test]
fn catalog_is_empty_before_play_and_lists_only_existing_guest_settings() {
    let home = Sandbox::new();
    let desk = home.desktop();
    let list = || serde_json::to_value(desk.f10(Request::List {}).unwrap()).unwrap();
    assert_eq!(list(), json!({"kind":"list","slots":[]}));
    prepare(&desk, "frame_rate = 30");
    for name in [
        "unrelated".to_owned(),
        format!("{:08X}", 9),
        format!("{:08X}", 10),
    ] {
        let dir = desk.dirs.data.join(&name);
        fs::create_dir(&dir).unwrap();
        if name != format!("{:08X}", 9) {
            fs::write(dir.join("settings.ini"), "other").unwrap();
        }
    }
    assert_eq!(list()["slots"], json!([slot(), format!("{:08X}", 10)]));
    for name in [
        "../other".into(),
        "unrelated".into(),
        format!("{:08x}", 10),
        format!("{:08X}", 9),
    ] {
        assert!(desk.f10(Request::Open { slot: name }).is_err());
    }
    assert!(serde_json::from_value::<Request>(json!({"kind":"list","path":"unexpected"})).is_err());
}

#[test]
fn edit_and_undo_preserve_bytes_and_never_send_private_lines_or_paths() {
    let home = Sandbox::new();
    let desk = home.desktop();
    let raw = "\u{feff}[picture]\r\nframe_rate=30\r\nFrAme_RATE = '40'  ; keep me\r\n[custom]\r\nother=private text\r\n";
    let path = prepare(&desk, raw);
    let view = open(&desk);
    assert_eq!(view["rows"].as_array().unwrap().len(), 35);
    assert_eq!(view["fixed"], json!({}));
    let row = view["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == "frame_rate")
        .unwrap();
    assert_eq!(row["repeated"], true);
    assert_eq!(row["selected"], "40");
    for private in ["keep me", "private text", path.to_str().unwrap()] {
        assert!(!view.to_string().contains(private));
    }
    assert!(backups(&path).is_empty());
    assert!(desk.f10(save(&view, "invalid")).is_err());
    assert!(desk.f10(save(&view, "40")).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), raw);
    let saved = serde_json::to_value(desk.f10(save(&view, "60")).unwrap()).unwrap();
    assert_eq!(saved["kind"], "saved");
    let next = raw.replace("'40'", "'60'");
    assert_eq!(fs::read_to_string(&path).unwrap(), next);
    assert_eq!(backups(&path).len(), 1);
    assert_eq!(fs::read_to_string(&backups(&path)[0]).unwrap(), raw);
    assert!(desk.f10(save(&view, "30")).is_err());
    assert!(matches!(desk.f10(undo(&saved)), Ok(Reply::Undone)));
    assert_eq!(fs::read_to_string(&path).unwrap(), raw);
    assert_eq!(backups(&path).len(), 2);
    assert!(
        backups(&path)
            .iter()
            .any(|p| fs::read_to_string(p).unwrap() == next)
    );
    assert!(desk.f10(undo(&saved)).is_err());
}

#[test]
fn an_external_edit_replacement_or_changed_backup_cannot_be_lost() {
    for early in [false, true] {
        let home = Sandbox::new();
        let desk = home.desktop();
        let path = prepare(&desk, "frame_rate = 30\n");
        let view = open(&desk);
        let saved =
            (!early).then(|| serde_json::to_value(desk.f10(save(&view, "60")).unwrap()).unwrap());
        fs::write(&path, "frame_rate = 40").unwrap();
        let action = saved
            .as_ref()
            .map(undo)
            .unwrap_or_else(|| save(&view, "60"));
        assert!(desk.f10(action).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "frame_rate = 40");
        assert_eq!(backups(&path).len(), usize::from(!early));
    }
    let home = Sandbox::new();
    let desk = home.desktop();
    let path = prepare(&desk, "frame_rate=30");
    let view = open(&desk);
    fs::rename(&path, path.with_extension("old")).unwrap();
    fs::write(&path, "frame_rate=30").unwrap();
    assert!(desk.f10(save(&view, "40")).is_err());
    let receipt = serde_json::to_value(desk.f10(save(&open(&desk), "40")).unwrap()).unwrap();
    fs::write(&backups(&path)[0], "external").unwrap();
    assert!(desk.f10(undo(&receipt)).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "frame_rate=40");
}

#[test]
fn refused_links_special_files_and_large_or_malformed_inputs_are_untouched() {
    for kind in [
        "file",
        "hardlink",
        "directory",
        "pipe",
        "encoding",
        "nul",
        "large",
        "case",
    ] {
        let home = Sandbox::new();
        let desk = home.desktop();
        let path = prepare(&desk, "");
        let target = home.0.join("outside");
        fs::write(&target, "external data").unwrap();
        fs::remove_file(&path).unwrap();
        match kind {
            "file" => symlink(&target, &path).unwrap(),
            "hardlink" => fs::hard_link(&target, &path).unwrap(),
            "directory" => fs::create_dir(&path).unwrap(),
            "pipe" => {
                use std::os::unix::ffi::OsStrExt;
                let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
                // SAFETY: NUL-terminated file name in the private test folder.
                assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            }
            "encoding" => fs::write(&path, [0xff, 0xfe]).unwrap(),
            "nul" => fs::write(&path, "key\0=value").unwrap(),
            "large" => fs::File::create(&path)
                .unwrap()
                .set_len(512 * 1024 + 1)
                .unwrap(),
            "case" => fs::write(path.with_file_name("Settings.INI"), "other").unwrap(),
            _ => unreachable!(),
        }
        assert!(desk.f10(Request::Open { slot: slot() }).is_err(), "{kind}");
        assert_eq!(fs::read_to_string(target).unwrap(), "external data");
        assert!(backups(&path).is_empty());
    }
}

#[test]
fn the_editor_shares_the_session_lock_and_never_follows_a_slot_symlink() {
    let home = Sandbox::new();
    let desk = home.desktop();
    let path = prepare(&desk, "");
    let guard = profile_lock(&desk.dirs).unwrap();
    assert!(desk.f10(Request::List {}).is_err());
    drop(guard);
    let session = desk.session.lock().unwrap();
    assert!(desk.f10(Request::List {}).is_err());
    drop(session);
    let folder = path.parent().unwrap();
    let other = home.0.join("other");
    fs::rename(folder, &other).unwrap();
    symlink(&other, folder).unwrap();
    assert!(desk.f10(Request::List {}).is_err());
    assert!(desk.f10(Request::Open { slot: slot() }).is_err());
}

#[test]
fn review_respects_explicit_play_choices_and_rejects_a_stale_launcher_override() {
    let home = Sandbox::new();
    let desk = home.desktop();
    let path = prepare(&desk, "[picture]\nframe_rate=30");
    let original = open(&desk);
    let profile: Profile = serde_json::from_value(json!({
        "options":{"frameRate":60,"borderless":false,"rayTracing":"off","upscaler":"fsrBalanced",
            "controls":{"hidePointer":true, "padPoll":4}}
    }))
    .unwrap();
    profile.save(&desk.dirs).unwrap();
    let view = open(&desk);
    assert_eq!(
        view["fixed"],
        json!({
            "LARP_FRAME_RATE":"60","LARP_FULLSCREEN":"off","LARP_RAY_TRACING":"off",
            "LARP_UPSCALER":"fsr","LARP_UPSCALER_SCALE":"balanced","LARP_PAD_HIDES_CURSOR":"1"
        })
    );
    assert!(desk.f10(save(&original, "40")).is_err());
    assert!(backups(&path).is_empty());
    desk.f10(save(&view, "40")).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "[picture]\nframe_rate=40"
    );
    assert_eq!(Profile::load(&desk.dirs).unwrap(), profile);
}
