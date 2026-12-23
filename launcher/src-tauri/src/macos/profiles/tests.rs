use super::*;
use crate::macos::{config::Selection, tests::Sandbox};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

impl Catalog {
    fn edit(&self, desktop: &Desktop, operation: Edit) -> Result<Self> {
        desktop.profiles(Request::Change {
            expected: self.revision.clone(),
            operation,
        })
    }
}

fn save(name: &str) -> Edit {
    Edit::Save { name: name.into() }
}

fn apply(name: &str) -> Edit {
    Edit::Apply { name: name.into() }
}

#[test]
fn profiles_never_carry_paths_runtime_permission_or_backup_changes() {
    let sandbox = Sandbox::new();
    let desktop = sandbox.desktop();
    let dirs = &desktop.dirs;
    let mut profile = sandbox.profile();
    profile.options.frame_rate = Some(40);
    profile.options.resolution = Some("1280x720".into());
    profile.options.controls.menu_f6 = true;
    profile.options.d3d_metal = true;
    profile.options.upscaler = serde_json::from_str(r#""fsrQuality""#).unwrap();
    profile.options.backup_before_play = true;
    profile.save(dirs).unwrap();
    let active = dirs.support.join("macos.json");
    let original = fs::read(&active).unwrap();
    let list = desktop.profiles(Request::List).unwrap();
    assert!(list.entries.is_empty());
    let one = list.edit(&desktop, save("Quiet")).unwrap();
    assert_eq!(one.overview.active_profile.as_deref(), Some("Quiet"));
    assert_eq!(fs::read(&active).unwrap(), original);
    let path = dirs.support.join(FILE);
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let text = fs::read_to_string(path).unwrap();
    for private in ["Windows install", "wine64", "prefix", "fsrQuality", "Gäme"] {
        assert!(!text.contains(private));
    }
    assert!(!one.entries[0].options.backup_before_play);

    profile.choose(Selection::Package, None);
    profile.options = Options::default();
    profile.save(dirs).unwrap();
    assert!(one.edit(&desktop, apply("Quiet")).is_err());
    let mut next = desktop.profiles(Request::List).unwrap();
    assert!(next.overview.active_profile.is_none());
    next = next.edit(&desktop, apply("Quiet")).unwrap();
    assert_eq!(next.overview.options.frame_rate, Some(40));
    assert!(next.overview.options.controls.menu_f6);
    assert!(next.overview.options.d3d_metal);
    let mut expected = profile.clone();
    expected.options = one.entries[0].options.clone();
    assert_eq!(Profile::load(dirs).unwrap(), expected);
    // Applying the same settings must keep backups and the current runtime too.
    expected.options.backup_before_play = true;
    expected.options.upscaler = serde_json::from_str(r#""game""#).unwrap();
    expected.save(dirs).unwrap();
    let before = desktop.profiles(Request::List).unwrap();
    before.edit(&desktop, apply("Quiet")).unwrap();
    assert_eq!(Profile::load(dirs).unwrap(), expected);
}

#[test]
fn edits_are_reviewed_against_the_catalog_and_active_settings_under_lock() {
    let sandbox = Sandbox::new();
    let a = sandbox.desktop();
    let b = sandbox.desktop();
    let initial = a.profiles(Request::List).unwrap();
    let first = initial.edit(&b, save("Tests")).unwrap();
    assert!(initial.edit(&a, save("Stale")).is_err());
    let lock = session::profile_lock(&a.dirs).unwrap();
    assert!(first.edit(&b, save("Busy")).is_err());
    drop(lock);
    let second = first
        .edit(
            &a,
            Edit::Duplicate {
                name: "Tests".into(),
                to: "Copy".into(),
            },
        )
        .unwrap();
    assert_eq!(second.entries.len(), 2);
    let renamed = second
        .edit(
            &b,
            Edit::Rename {
                name: "Copy".into(),
                to: "Daily".into(),
            },
        )
        .unwrap();
    let mut profile = Profile::load(&a.dirs).unwrap();
    profile.options.series_s = true;
    profile.save(&a.dirs).unwrap();
    assert!(
        renamed
            .edit(
                &b,
                Edit::Replace {
                    name: "Daily".into()
                }
            )
            .is_err()
    );
    let current = b.profiles(Request::List).unwrap();
    let replaced = current
        .edit(
            &b,
            Edit::Replace {
                name: "Daily".into(),
            },
        )
        .unwrap();
    assert_eq!(replaced.overview.active_profile.as_deref(), Some("Daily"));
    let last = replaced
        .edit(
            &b,
            Edit::Delete {
                name: "Daily".into(),
            },
        )
        .unwrap();
    assert!(last.edit(&a, apply("Daily")).is_err());
    assert_eq!(last.entries.len(), 1);
    assert!(!last.entries[0].options.series_s);
    assert_eq!(Profile::load(&b.dirs).unwrap(), profile);
}

#[test]
fn profile_exports_round_trip_without_paths_and_import_merges_safely() {
    let sandbox = Sandbox::new();
    let desktop = sandbox.desktop();
    let mut profile = sandbox.profile();
    profile.options.frame_rate = Some(40);
    profile.save(&desktop.dirs).unwrap();
    let first = desktop
        .profiles(Request::List)
        .unwrap()
        .edit(&desktop, save("Daily"))
        .unwrap();
    let mut updated = Profile::load(&desktop.dirs).unwrap();
    updated.options.frame_rate = Some(60);
    updated.save(&desktop.dirs).unwrap();
    let second = desktop
        .profiles(Request::List)
        .unwrap()
        .edit(&desktop, save("Fast"))
        .unwrap();
    assert_eq!(first.entries[0].name, second.entries[0].name);
    let active_before = fs::read(desktop.dirs.support.join("macos.json")).unwrap();
    let (text, count) = desktop.export_profiles().unwrap();
    assert_eq!(count, 2);
    assert!(text.starts_with("{\n  \"format\": \"causeway-macos-profiles\",\n  \"version\": 1,"));
    for private in ["Windows install", "wine64", "prefix", "macos.json"] {
        assert!(!text.contains(private));
    }
    assert_eq!(fs::read(desktop.dirs.support.join("macos.json")).unwrap(), active_before);

    let fresh = Sandbox::new();
    let other = fresh.desktop();
    let mut other_profile = Profile::default();
    other_profile.options.frame_rate = Some(40);
    other_profile.save(&other.dirs).unwrap();
    let base = other.profiles(Request::List).unwrap();
    assert!(other.export_profiles().is_err());
    let base = base.edit(&other, save("Daily")).unwrap();
    let imported = other.import_profiles(&base.revision, text.as_bytes()).unwrap();
    assert_eq!((imported.added, imported.skipped), (1, 1));
    let names: Vec<_> = imported
        .catalog
        .entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, ["Daily", "Fast"]);
    assert_eq!(imported.catalog.entries[0].options.frame_rate, Some(40));
    assert_eq!(imported.catalog.entries[1].options.frame_rate, Some(60));
    assert_eq!(Profile::load(&other.dirs).unwrap(), other_profile);
    assert_eq!(
        imported.catalog.overview.active_profile.as_deref(),
        Some("Daily")
    );
    assert_eq!(
        fs::read(other.dirs.support.join(FILE)).unwrap(),
        fs::read(desktop.dirs.support.join(FILE)).unwrap()
    );
    let again = other
        .import_profiles(&imported.catalog.revision, text.as_bytes())
        .unwrap();
    assert_eq!((again.added, again.skipped), (0, 2));
    assert_eq!(again.catalog.revision, imported.catalog.revision);
    assert!(other.import_profiles(&base.revision, text.as_bytes()).is_err());

    let stored = fs::read(other.dirs.support.join(FILE)).unwrap();
    let conflict = bundle(&[Entry {
        name: "fast".into(),
        options: Options::default(),
    }])
    .unwrap();
    assert!(
        other
            .import_profiles(&again.catalog.revision, &conflict)
            .is_err()
    );
    assert_eq!(fs::read(other.dirs.support.join(FILE)).unwrap(), stored);

    for bad in [
        b"not json".as_slice(),
        &br#"{"format":"other","version":1,"profiles":[]}"#[..],
        &br#"{"format":"causeway-macos-profiles","version":2,"profiles":[]}"#[..],
        &br#"{"format":"causeway-macos-profiles","version":1,"profiles":[]}"#[..],
        &br#"{"format":"causeway-macos-profiles","version":1,"profiles":[{"name":"Bad","options":{"backupBeforePlay":true}}]}"#[..],
        &br#"{"format":"causeway-macos-profiles","version":1,"profiles":[{"name":"Bad","options":{"upscaler":"fsrNative"}}]}"#[..],
        &br#"{"format":"causeway-macos-profiles","version":1,"profiles":[{"name":"Bad","options":{},"path":"/tmp"}]}"#[..],
        &br#"{"format":"causeway-macos-profiles","version":1,"profiles":[{"name":"Bad","options":{"unknown":true}}]}"#[..],
    ] {
        assert!(
            other
                .import_profiles(&again.catalog.revision, bad)
                .is_err()
        );
    }
    assert!(
        other
            .import_profiles(&again.catalog.revision, &vec![b' '; MAX_BYTES as usize + 1])
            .is_err()
    );
    assert_eq!(fs::read(other.dirs.support.join(FILE)).unwrap(), stored);
    assert_eq!(Profile::load(&other.dirs).unwrap(), other_profile);

    let existing: Vec<Entry> = (0..MAX_ENTRIES - 1)
        .map(|i| Entry {
            name: format!("Slot {i}"),
            options: Options::default(),
        })
        .collect();
    let extra = vec![
        Entry {
            name: "Extra".into(),
            options: Options::default(),
        },
        Entry {
            name: "One more".into(),
            options: Options::default(),
        },
    ];
    assert!(merge(&existing, extra).is_err());
    assert_eq!(merge(&existing, existing[..1].to_vec()).unwrap().2, 1);
}

#[test]
fn malformed_or_redirected_catalog_cannot_break_startup_or_be_clobbered() {
    let sandbox = Sandbox::new();
    let desktop = sandbox.desktop();
    let initial = desktop.profiles(Request::List).unwrap();
    let file = desktop.dirs.support.join(FILE);
    for content in [
        r#"[{"name":"One","options":{"frameRate":15}}]"#,
        r#"[{"name":"One","options":{"upscaler":"fsrNative"}}]"#,
        r#"[{"name":"One","options":{"backupBeforePlay":true}}]"#,
        r#"[{"name":"A","options":{}},{"name":"a","options":{}}]"#,
        r#"[{"name":"One","options":{"wine":"external"}}]"#,
        "not a catalog",
        &format!("[]{}", " ".repeat(MAX_BYTES as usize)),
    ] {
        fs::write(&file, content).unwrap();
        assert!(initial.edit(&desktop, save("Test")).is_err());
        assert!(desktop.overview().unwrap().active_profile.is_none());
        assert_eq!(fs::read_to_string(&file).unwrap(), content);
    }
    let target = desktop.dirs.support.join("other.json");
    fs::rename(&file, &target).unwrap();
    fs::write(&target, "[]").unwrap();
    symlink(&target, &file).unwrap();
    assert!(initial.edit(&desktop, save("Test")).is_err());
    assert!(file.is_symlink());
    assert_eq!(fs::read_to_string(target).unwrap(), "[]");
}

#[test]
fn names_capacity_and_unknown_fields_are_bounded() {
    let sandbox = Sandbox::new();
    let desktop = sandbox.desktop();
    let mut current = desktop.profiles(Request::List).unwrap();
    for invalid in [
        "",
        " ",
        " Name",
        "New\nName",
        "Name\u{202e}",
        &"界".repeat(33),
    ] {
        assert!(current.edit(&desktop, save(invalid)).is_err());
    }
    for i in 0..MAX_ENTRIES {
        let name = format!("Été {i}");
        current = current.edit(&desktop, save(&name)).unwrap();
        assert!(current.edit(&desktop, save(&name.to_lowercase())).is_err());
    }
    assert!(current.edit(&desktop, save("Extra")).is_err());
    assert_eq!(
        desktop.profiles(Request::List).unwrap().entries.len(),
        MAX_ENTRIES
    );
    assert!(serde_json::from_str::<Edit>(r#"{"kind":"save","name":"bad","options":{}}"#).is_err());
}

#[test]
fn a_trial_launch_checks_both_revisions_and_never_changes_saved_choices() {
    use crate::macos::config::Action;
    use std::time::{Duration, Instant};

    let sandbox = Sandbox::new();
    let desktop = sandbox.desktop();
    let dirs = &desktop.dirs;
    let mut profile = sandbox.profile();
    profile.options.series_s = true;
    profile.options.legacy_monitor = true;
    profile.save(dirs).unwrap();
    let list = desktop.profiles(Request::List).unwrap();
    let saved = list.edit(&desktop, save("Small")).unwrap();
    let stale = profile.review().unwrap();
    profile.options.series_s = false;
    profile.options.legacy_monitor = false;
    profile.save(dirs).unwrap();

    let current = desktop.profiles(Request::List).unwrap();
    let expected = current.overview.launch_revision.as_deref();
    let trial = |catalog: &Catalog| {
        Some(Trial {
            name: "Small".into(),
            expected: catalog.revision.clone(),
        })
    };
    let mut session = desktop.session.lock().unwrap();
    for action in [
        Action::Play,
        Action::Check,
        Action::Preflight,
        Action::Translate,
    ] {
        assert!(
            session
                .start_reviewed(dirs, action, None, stale.as_deref(), None)
                .is_err()
        );
    }
    assert!(
        session
            .start_reviewed(dirs, Action::Play, None, None, None)
            .is_err()
    );
    assert!(
        session
            .start_reviewed(dirs, Action::Play, None, expected, trial(&saved))
            .is_err()
    );
    assert!(
        session
            .start_reviewed(dirs, Action::Check, None, expected, trial(&current))
            .is_err()
    );
    assert!(!dirs.logs.is_dir());

    let active = dirs.support.join("macos.json");
    let catalog = dirs.support.join(FILE);
    let original = (fs::read(&active).unwrap(), fs::read(&catalog).unwrap());
    session
        .start_reviewed(dirs, Action::Play, None, expected, trial(&current))
        .unwrap();
    assert!(session::profile_lock(dirs).is_err());
    fs::write(sandbox.0.join("prefix/done"), "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    for once in [true, false] {
        if !once {
            session
                .start_reviewed(dirs, Action::Play, None, expected, None)
                .unwrap();
        }
        let report = loop {
            let status = session.status().unwrap();
            if !status.running {
                break status;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(report.trial, once);
        assert_eq!(report.monitoring, !once);
        assert_eq!(report.output.lines().any(|line| line == "series-s"), once);
        assert_eq!(
            (fs::read(&active).unwrap(), fs::read(&catalog).unwrap()),
            original
        );
    }
}
