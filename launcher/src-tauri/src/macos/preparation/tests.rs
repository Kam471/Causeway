use super::*;
use crate::macos::{
    config::{Profile, Selection, TITLE},
    session::Session,
    tests::{Sandbox, wine_profile},
};
use crate::model::PRECOMPILE_FILES;
use std::{
    os::unix::fs::symlink,
    time::{Duration, Instant},
};

const TRANSLATED: &str =
    "precompile: translate only: 2 of 2 shader containers ready in 1 s; no pipelines made";
const BUILT: &str = "precompile: 10 pipelines in 3 s (3/s): 4 compiled, 5 already cached";
const CURRENT: &str = "precompile: up to date (nothing changed since the last precompile)";

#[test]
fn prepares_only_existing_files_with_play_cache_and_no_game_or_mod_arguments() {
    let home = Sandbox::new();
    let dirs = home.desktop().dirs;
    let mut profile = home.profile();
    profile.options.d3d_metal = true;
    profile.options.shared_limits = true;
    let game = profile.validate(Selection::Game).unwrap();
    let drives = Drives::read(profile.validate(Selection::Prefix).unwrap()).unwrap();
    let translate = |card_mib, workers, action| {
        profile
            .command_with_limits(
                &dirs,
                action,
                Some(Limits {
                    card_mib,
                    stream_mib: 1024,
                    workers,
                }),
            )
            .unwrap()
    };
    assert!(
        profile
            .command_with_limits(&dirs, Action::PrepareAll, None)
            .is_err()
    );
    let command = translate(3072, 4, Action::Translate);
    let args: Vec<_> = command
        .get_args()
        .skip(1)
        .map(|a| a.to_str().unwrap())
        .collect();
    let title = drives.path(&game.join(TITLE)).unwrap();
    assert_eq!(
        args,
        [
            "precompile",
            "--progress",
            "--translate-only",
            "--jobs",
            "2",
            &title
        ]
    );
    let env = |name: &str| {
        command
            .get_envs()
            .find(|(k, _)| *k == name)
            .and_then(|(_, v)| v)
            .and_then(|v| v.to_str())
            .unwrap()
            .to_owned()
    };
    assert_eq!(
        env("LARP_CACHE_DIR"),
        drives.path(&dirs.cache.join("d3dmetal")).unwrap()
    );
    assert_eq!(env("LARP_GAME_DIR"), drives.path(game).unwrap());
    for key in ["LARP_D3DMETAL", "LARP_NO_MESSAGEBOX"] {
        assert_eq!(env(key), "1");
    }
    for key in ["LARP_VISE", "LARP_NATIVE_MODS", "LARP_MODS_ONLY"] {
        assert_eq!(env(key), "0");
    }
    for name in PRECOMPILE_FILES {
        if *name != TITLE {
            fs::write(game.join(name), []).unwrap();
        }
    }
    for (mode, card, workers, expected, used) in [
        (Action::PrepareUsed, 6400, 8, "4", true),
        (Action::PrepareAll, 12288, 6, "6", false),
        (Action::PrepareAll, 1024, 4, "1", false),
    ] {
        let command = translate(card, workers, mode);
        let mut args = command.get_args().skip(1).map(|a| a.to_str().unwrap());
        for value in ["precompile", "--progress", "--if-needed"] {
            assert_eq!(args.next(), Some(value));
        }
        if used {
            assert_eq!(args.next(), Some("--used-only"));
        }
        assert_eq!(args.next(), Some("--jobs"));
        assert_eq!(args.next(), Some(expected));
        for name in PRECOMPILE_FILES {
            assert_eq!(args.next().unwrap(), drives.path(&game.join(name)).unwrap());
        }
        assert!(args.next().is_none());
    }
}

#[test]
fn rejects_recursive_scans_and_redirected_files() {
    for directory in [false, true] {
        let home = Sandbox::new();
        let profile = home.profile();
        let game = profile.validate(Selection::Game).unwrap();
        let path = game.join(PRECOMPILE_FILES[0]);
        if directory {
            fs::create_dir(&path).unwrap();
        } else {
            symlink(game.join(TITLE), path).unwrap();
        }
        assert!(
            profile
                .command(&home.desktop().dirs, Action::Translate)
                .is_err()
        );
    }
    let home = Sandbox::new();
    let root = home.0.join("cache");
    let target = home.0.join("elsewhere");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&target).unwrap();
    symlink(&target, root.join("pipelines")).unwrap();
    assert!(create_cache(&root, &root).is_err());
    let link = root.join("pipelines");
    assert!(create_cache(&link, &link.join("d3dmetal")).is_err());
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    create_cache(&target, &target).unwrap();
    create_cache(&target, &target).unwrap();
    for name in ["pipelines", "shaders"] {
        assert!(target.join(name).is_dir());
    }
    symlink(root.join("new"), target.join("pipelines/precompiled.txt")).unwrap();
    assert!(create_cache(&target, &target).is_err());
    assert!(!root.join("new").exists());
}

#[test]
fn only_trusts_complete_progress_and_consistent_results_for_the_selected_mode() {
    assert_eq!(
        progress("progress 0/0 list ?\r\n").unwrap().phase,
        "Reading pipeline list"
    );
    let log = "progress 1/8 shaders ?\r\nprogress 4/9 pipelines 3\r\nother text\nprogress 1/";
    assert_eq!(
        progress(log),
        Some(Progress {
            done: 4,
            total: 9,
            phase: "Building pipelines",
            seconds: Some(3)
        })
    );
    for fragment in [
        "1/0 list ?",
        "1/1 list 5",
        "4/3 shaders ?",
        "3/4 fake ?",
        "3/4 shaders 4294967296",
        "1/2 shaders 3 more",
        "1/+5 shaders 2",
        "0/2 pipelines -1",
    ] {
        assert_eq!(progress(&format!("progress {fragment}")), None);
    }
    assert!(
        summary(
            Action::Translate,
            &format!("{TRANSLATED}\r\n{TRANSLATED}\r\n")
        )
        .unwrap()
        .starts_with("2 of 2")
    );
    assert!(
        summary(Action::PrepareUsed, BUILT)
            .unwrap()
            .starts_with("10 pipeline requests")
    );
    assert_eq!(
        summary(Action::PrepareAll, CURRENT).unwrap(),
        "Cache is up to date."
    );
    assert!(
        summary(
            Action::PrepareAll,
            &format!("precompile: precompiled.txt not written: error\n{BUILT}")
        )
        .unwrap()
        .contains("permissions")
    );
    for bad in [
        String::new(),
        format!("text {TRANSLATED}"),
        TRANSLATED.replace("2 of", "3 of"),
        TRANSLATED.replace("2 of", "4294967296 of"),
        format!("{TRANSLATED}\n{}", TRANSLATED.replace("2 of", "1 of")),
        CURRENT.to_owned(),
        BUILT.to_owned(),
    ] {
        assert!(summary(Action::Translate, &bad).is_err());
    }
    assert!(summary(Action::PrepareUsed, TRANSLATED).is_err());
    assert!(summary(Action::PrepareAll, &format!("{BUILT}\n{CURRENT}")).is_err());
}

fn run(session: &mut Session, home: &Sandbox, profile: &Profile, action: Action) -> String {
    session
        .start(&home.desktop().dirs, profile, action)
        .unwrap();
    let start = Instant::now();
    loop {
        let status = session.status().unwrap();
        assert!(session.test_log().is_none());
        if !status.running {
            assert_eq!(status.progress, None);
            return status.exit.unwrap();
        }
        if start.elapsed() > Duration::from_secs(120) {
            session.stop_test(status.id).unwrap();
            panic!("Preparation timed out");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn waits_for_the_guest_result_and_cancels_only_the_current_preparation() {
    let home = Sandbox::new();
    let profile = home.profile();
    let wine = profile.validate(Selection::Wine).unwrap();
    let mut session = Session::default();
    for (script, passed, expected) in [
        ("exit 0".to_owned(), false, "Could not verify"),
        (
            "echo 'Error: no host device or no cache folder'; exit 1".to_owned(),
            false,
            "D3D12",
        ),
        (format!("echo '{TRANSLATED}'; exit 7"), false, "code 7"),
        (format!("echo '{TRANSLATED}'"), true, "2 of 2"),
    ] {
        fs::write(wine, format!("#!/bin/sh\n{script}\n")).unwrap();
        assert!(run(&mut session, &home, &profile, Action::Translate).contains(expected));
        assert_eq!(session.passed, passed);
    }
    let previous = session.status().unwrap().id;
    fs::write(
        wine,
        "#!/bin/sh\necho 'progress 2/4 shaders ?'\nexec sleep 10\n",
    )
    .unwrap();
    session
        .start(&home.desktop().dirs, &profile, Action::PrepareUsed)
        .unwrap();
    assert!(session.stop_test(previous).is_err());
    let start = Instant::now();
    loop {
        let status = session.status().unwrap();
        assert!(status.running);
        if let Some(p) = status.progress {
            assert_eq!(p.done, 2);
            assert_eq!(p.phase, "Translating shaders");
            assert!(
                session
                    .stop_test(status.id)
                    .unwrap()
                    .exit
                    .unwrap()
                    .contains("stopped")
            );
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!session.passed);
    assert!(!session.active().unwrap());
}

#[test]
#[ignore = "requires Wine, an isolated prefix, a D3D12 guest and two synthetic shader containers"]
fn prepares_synthetic_shaders_in_the_mapped_profile() {
    let home = Sandbox::new();
    let files = home.profile();
    let mut profile = wine_profile();
    profile.choose(Selection::Game, files.slot(Selection::Game).clone());
    profile.options.d3d_metal = true;
    let game = profile.validate(Selection::Game).unwrap();
    let input = game.join(PRECOMPILE_FILES[0]);
    let bytes = fs::read(std::env::var_os("CAUSEWAY_TEST_SYNTHETIC_SHADERS").unwrap()).unwrap();
    fs::write(&input, &bytes).unwrap();
    let stamp = profile
        .cache_dir(&home.desktop().dirs)
        .join("pipelines/precompiled.txt");
    let mut session = Session::default();
    for (action, prefix) in [
        (Action::Translate, "2 of 2"),
        (Action::PrepareUsed, "No pipelines"),
        (Action::PrepareUsed, "Cache is up to date"),
        (Action::PrepareAll, "No pipelines"),
        (Action::PrepareAll, "Cache is up to date"),
    ] {
        let result = run(&mut session, &home, &profile, action);
        assert!(
            session.passed && result.starts_with(prefix),
            "{action:?}: {result}"
        );
        assert_eq!(stamp.is_file(), action != Action::Translate);
        assert_eq!(fs::read(&input).unwrap(), bytes);
    }
}
