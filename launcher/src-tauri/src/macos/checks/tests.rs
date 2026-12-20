use super::*;
use crate::macos::tests::Sandbox;
use serde_json::json;
use std::{
    ffi::OsString,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    time::Instant,
};

#[test]
fn distinguish_the_selected_profile_from_the_reported_graphics_libraries() {
    let graphics = Stage::Guest(Action::Graphics);
    let runtime = Stage::Guest(Action::Runtime);
    assert!(graphics.runtime_note(&Value::Null).is_none());
    assert!(
        graphics
            .runtime_note(&json!({"profile":"Default","d3d12Provider":"vkd3d"}))
            .is_none()
    );
    assert!(
        graphics
            .runtime_note(&json!({"profile":"D3DMetal","dxgiProvider":"DXVK"}))
            .is_none()
    );
    for key in ["d3d12Provider", "d3d12CoreProvider"] {
        let facts = json!({"profile":"D3DMetal", (key):"vkd3d"});
        assert!(graphics.runtime_note(&facts).unwrap().contains("vkd3d"));
        assert!(graphics.failure(&facts).contains("vkd3d"));
    }
    assert!(
        runtime
            .runtime_note(&json!({"translationHint":"CrossArch"}))
            .unwrap()
            .contains("CrossArch")
    );
    assert!(
        runtime
            .runtime_note(&json!({"translationHint":"unknown"}))
            .is_none()
    );
}

fn pass() -> Result<Trial> {
    Ok(Trial {
        end: End::Passed,
        facts: Value::Null,
    })
}

fn sample(options: Options) -> (Sandbox, Desktop) {
    let home = Sandbox::new();
    let desktop = home.desktop();
    if options.wine {
        let profile = home.profile();
        profile.save(&desktop.dirs).unwrap();
    }
    (home, desktop)
}

fn read(c: &Controller, view: &View) -> Value {
    let path = c.report(view.id).unwrap();
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(
        path.parent()
            .unwrap()
            .metadata()
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn every_combination_is_title_free_and_requires_explicit_wine() {
    for mask in 0..32 {
        let args: Vec<OsString> = ["--rosetta", "--wine", "--audio", "--loader", "--graphics"]
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, s)| OsString::from(s))
            .collect();
        let parsed = Options::parse(&args);
        if mask & 2 == 0 && mask & 28 != 0 {
            assert!(parsed.is_err());
            continue;
        }
        let opt = parsed.unwrap();
        let plan = opt.plan().unwrap();
        let mut names = std::collections::HashSet::new();
        for &stage in &plan {
            assert!(!matches!(stage,Stage::Guest(action) if action.needs_game()));
            assert!(names.insert(stage.key()));
            assert!(!stage.label().is_empty());
            if matches!(stage, Stage::Guest(_)) {
                assert!(opt.wine);
            }
        }
        assert!(names.contains("UI composition"));
        assert_eq!(names.contains("Wine loader"), opt.loader);
        assert_eq!(names.contains("Wine audio"), opt.audio);
        assert_eq!(names.contains("Wine spatial"), opt.audio);
        assert_eq!(names.contains("Wine graphics"), opt.graphics);
        assert_eq!(names.contains("Rosetta arithmetic"), opt.rosetta);
    }
    for arg in [
        "play",
        "--execute",
        "--game",
        "--imports",
        "--test-layer",
        "--wine",
    ] {
        assert!(Options::parse(&["--wine".into(), arg.into()]).is_err());
    }
    let mut bad = serde_json::to_value(Options::default()).unwrap();
    bad["action"] = json!("play");
    assert!(serde_json::from_value::<Options>(bad).is_err());
}

#[test]
fn a_failed_stage_retains_only_facts_and_keeps_testing() {
    let options = Options {
        wine: true,
        graphics: true,
        ..Default::default()
    };
    let (home, desktop) = sample(options);
    let c = Controller::default();
    let view = c
        .run_with(&desktop, options, None, |stage, _, _, report| {
            assert!(desktop.busy());
            assert!(c.status().running);
            assert!(
                desktop
                    .edit(|_| panic!("batch must hold the lock"))
                    .is_err()
            );
            assert!(c.run_with(&desktop, options, None, |_, _, _, _| pass()).is_err());
            match stage {
                Stage::Draw => anyhow::bail!("private failure {}", home.0.display()),
                Stage::Indexed => report
                    .native_count(stage, "12 indexed render cases matched on private device.")?,
                Stage::Generated => report.native_count(
                    stage,
                    "4 GPU-generated indexed render cases matched on private device.",
                )?,
                Stage::Sampling => {
                    for incomplete in [
                        "416 sample offset values matched across 12 cases.",
                        "384 sample offset values matched across 13 cases.",
                        "416 sample offset values matched across 13 cases.",
                        "416 sample offset values matched across 13 cases. 384 gradient values matched across 11 cases.",
                    ] {
                        assert!(report.native_count(stage, incomplete).is_err());
                    }
                    report
                        .native_count(stage, "416 sample offset values matched across 13 cases. 384 gradient values matched across 12 cases.")?;
                }
                Stage::Planes => {
                    for incomplete in [
                        "20992 composited pixels matched across 6 passes.",
                        "11776 composited pixels matched across 7 passes.",
                    ] {
                        assert!(report.native_count(stage, incomplete).is_err());
                    }
                    report
                        .native_count(stage, "20992 composited pixels matched across 7 passes.")?;
                }
                Stage::Guest(action @ Action::Devices) => {
                    let log = "private name\nXInput: 0 connected slots.\n";
                    return Ok(Trial {
                        end: End::Failed,
                        facts: crate::macos::facts::extract(action, log),
                    });
                }
                Stage::Guest(Action::Memory) => {
                    return Ok(Trial {
                        end: End::Timeout,
                        facts: Value::Null,
                    });
                }
                _ => {}
            }
            pass()
        })
        .unwrap();
    let data = read(&c, &view);
    assert!(!desktop.busy() && !view.running && !view.cancelled && view.saved);
    assert!(!view.passed());
    assert_eq!(data["steps"]["Draw"], "fail");
    assert_eq!(data["steps"]["GPU-generated draws"], "fail");
    assert_eq!(data["steps"]["Wine memory"], "fail");
    assert_eq!(data["steps"]["Wine devices"], "fail");
    assert_eq!(data["steps"]["Wine graphics"], "pass");
    assert_eq!(data["guest"]["devices"]["controllers"], 0);
    assert_eq!(data["indexedCases"], 12);
    assert_eq!(data["compositedPixels"], 20992);
    assert_eq!(data["sampleValues"], 416);
    assert_eq!(data["gradientValues"], 384);
    assert_eq!(data["steps"]["UI composition"], "pass");
    assert_eq!(data["generatedCases"], 4);
    assert_eq!(data["ok"], false);
    for text in [data.to_string(), serde_json::to_string(&view).unwrap()] {
        assert!(!text.contains("private failure"));
        assert!(!text.contains("private name"));
        assert!(!text.contains("private device"));
        assert!(!text.contains(home.0.to_str().unwrap()));
        assert!(!text.contains("play/bin"));
    }
}

#[test]
fn cancelling_native_work_keeps_previous_reports_and_rejects_stale_commands() {
    let options = Options::default();
    let (_home, desktop) = sample(options);
    let c = Controller::default();
    let one = c
        .run_with(&desktop, options, None, |_, _, _, _| pass())
        .unwrap();
    let old = c.report(one.id).unwrap();
    let original = fs::read(&old).unwrap();
    assert!(one.passed());
    let two = c
        .run_with(&desktop, options, None, |step, _, _, _| {
            assert!(c.stop(one.id).is_err());
            assert!(c.report(one.id).is_err());
            if step == Stage::Transfer {
                c.stop(c.status().id).unwrap();
            }
            pass()
        })
        .unwrap();
    assert!(two.cancelled && !two.passed());
    assert_eq!(two.rows.iter().filter(|r| r.status == "pass").count(), 3);
    assert_eq!(two.rows.last().unwrap().status, "skipped");
    let summary = read(&c, &two);
    assert_eq!(summary["cancelled"], true);
    assert_eq!(summary["steps"]["Draw"], Value::Null);
    assert!(c.report(one.id).is_err());
    assert_eq!(fs::read(&old).unwrap(), original);
    let current = c.report(two.id).unwrap();
    fs::remove_file(&current).unwrap();
    symlink(&old, current).unwrap();
    assert!(c.report(two.id).is_err());
}

#[test]
fn failed_export_releases_the_lock_and_never_follows_a_log_symlink() {
    let options = Options::default();
    let (home, desktop) = sample(options);
    fs::create_dir_all(desktop.dirs.logs.parent().unwrap()).unwrap();
    let elsewhere = home.0.join("unrelated");
    fs::create_dir(&elsewhere).unwrap();
    symlink(&elsewhere, &desktop.dirs.logs).unwrap();
    let c = Controller::default();
    assert!(
        c.run_with(&desktop, options, None, |_, _, _, _| pass())
            .is_err()
    );
    assert!(!desktop.busy());
    assert!(!c.status().running && !c.status().saved);
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    fs::remove_file(&desktop.dirs.logs).unwrap();
    assert!(
        c.run_with(&desktop, options, None, |_, _, _, _| pass())
            .unwrap()
            .passed()
    );
}

#[test]
fn cancellation_stops_the_current_helper_without_launching_the_next_one() {
    let options = Options {
        wine: true,
        ..Default::default()
    };
    let (home, desktop) = sample(options);
    let c = Controller::default();
    let marker = home.0.join("prefix/ready");
    let script = r#"#!/bin/sh
printf '%s\n' "$@" > "$WINEPREFIX/ready"
exec sleep 10
"#;
    fs::write(home.0.join("wine64"), script).unwrap();
    let view = std::thread::scope(|scope| {
        scope.spawn(|| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !marker.is_file() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            let stop = c.stop(c.status().id).unwrap();
            assert!(stop.stopping && marker.is_file());
        });
        c.run_with(&desktop, options, None, |stage, session, profile, _| {
            if let Stage::Guest(action) = stage {
                assert_eq!(action, Action::Check);
                c.guest(session, &desktop.dirs, profile, action)
            } else {
                pass()
            }
        })
        .unwrap()
    });
    assert!(view.cancelled && view.saved && !view.passed());
    assert!(view.rows.iter().any(|r| r.status == "stopped"));
    assert!(!desktop.busy());
    let index = view
        .rows
        .iter()
        .position(|r| r.status == "stopped")
        .unwrap();
    let log = c.file(view.id, Some(index)).unwrap();
    assert!(view.options.wine && view.rows[index].log);
    assert!(log.is_file() && log.starts_with(&desktop.dirs.logs));
    assert!(c.file(view.id, Some(0)).is_err());
    assert!(c.file(view.id, Some(index + 1)).is_err());
    assert!(c.file(view.id, Some(usize::MAX)).is_err());
    assert!(
        !serde_json::to_string(&view)
            .unwrap()
            .contains(log.to_str().unwrap())
    );
    assert!(!read(&c, &view).to_string().contains(log.to_str().unwrap()));
    fs::remove_file(&log).unwrap();
    symlink(&marker, log).unwrap();
    assert!(c.file(view.id, Some(index)).is_err());
    let args = fs::read_to_string(marker).unwrap();
    assert!(args.contains("config") && !args.contains("--execute"));
    assert!(read(&c, &view)["guest"].as_object().unwrap().is_empty());
}

#[test]
fn timed_out_helper_and_forbidden_actions_leave_no_live_process() {
    let (home, desktop) = sample(Options {
        wine: true,
        ..Default::default()
    });
    let profile = Profile::load(&desktop.dirs).unwrap();
    let mut s = desktop.session.lock().unwrap();
    for action in [
        Action::Play,
        Action::Preflight,
        Action::Translate,
        Action::PrepareUsed,
        Action::PrepareAll,
    ] {
        assert!(
            probe::measure(
                &mut s,
                &desktop.dirs,
                &profile,
                action,
                Duration::ZERO,
                || false
            )
            .is_err()
        );
    }
    assert!(!desktop.dirs.logs.exists());
    assert!(!home.0.join("prefix/done").exists());
    let test = probe::measure(
        &mut s,
        &desktop.dirs,
        &profile,
        Action::Runtime,
        Duration::ZERO,
        || false,
    )
    .unwrap();
    assert_eq!(test.end, End::Timeout);
    assert!(!s.active().unwrap());
}

#[test]
#[ignore = "requires an isolated Wine prefix and a guest built with the loader probe"]
fn wine_batch_uses_a_private_summary() {
    let home = Sandbox::new();
    let desktop = home.desktop();
    let mut profile = crate::macos::tests::wine_profile();
    profile.options.stereo_mix = std::env::var("CAUSEWAY_TEST_STEREO").as_deref() == Ok("1");
    profile.save(&desktop.dirs).unwrap();
    let options = Options {
        wine: true,
        loader: true,
        audio: std::env::var("CAUSEWAY_TEST_AUDIO").as_deref() == Ok("1"),
        ..Default::default()
    };
    let c = Controller::default();
    let view = c
        .run_with(&desktop, options, None, |stage, session, profile, _| {
            if let Stage::Guest(action) = stage {
                c.guest(session, &desktop.dirs, profile, action)
            } else {
                // Metal and signatures run in the signed macOS app on CI.
                pass()
            }
        })
        .unwrap();
    for row in &view.rows {
        assert_eq!(row.status, "pass", "{}: {}", row.label, row.note);
    }
    let summary = read(&c, &view);
    assert!(view.passed() && !desktop.busy());
    assert_eq!(summary["ok"], true);
    assert_eq!(summary["guest"]["loader"]["reportPairs"], 256);
    assert_eq!(summary["guest"]["devices"]["shortcutCases"], 30);
    assert_eq!(summary["guest"]["devices"]["wheelCases"], 240);
    for probe in ["files", "gamepads"] {
        assert_eq!(summary["guest"][probe]["hostVerified"], true);
    }
    assert!(!summary.to_string().contains(home.0.to_str().unwrap()));
    assert!(!summary.to_string().contains("play/bin"));
}

#[test]
fn a_second_launcher_cannot_change_the_guest_setup_in_a_report() {
    let options = Options {
        wine: true,
        ..Default::default()
    };
    let (_home, desktop) = sample(options);
    let c = Controller::default();
    assert!(
        c.run_with(&desktop, options, Some("stale"), |_, _, _, _| {
            panic!("A stale request must not start checks")
        })
        .is_err()
    );
    assert_eq!(c.status().id, 0);
    let revision = Profile::load(&desktop.dirs).unwrap().review().unwrap();
    let mut guests = 0;
    let view = c
        .run_with(
            &desktop,
            options,
            revision.as_deref(),
            |stage, session, profile, _| {
                if let Stage::Guest(action) = stage {
                    guests += 1;
                    if guests == 2 {
                        let _lock = super::super::session::profile_lock(&desktop.dirs)?;
                        let mut changed = profile.clone();
                        changed.options.d3d_metal = !profile.options.d3d_metal;
                        changed.save(&desktop.dirs)?;
                        drop(_lock);
                        return c.guest(session, &desktop.dirs, profile, action);
                    }
                }
                pass()
            },
        )
        .unwrap();
    assert!(view.cancelled && !view.passed());
    assert_eq!(guests, 2);
    let row = view
        .rows
        .iter()
        .find(|row| row.status == "stopped")
        .unwrap();
    assert!(row.note.contains("setup changed") && !row.log);
    assert!(view.rows.iter().any(|row| row.status == "skipped"));
    let summary = read(&c, &view);
    assert_eq!(summary["ok"], false);
    assert!(summary["steps"]["Wine runtime"].is_null());
    assert!(!desktop.busy());
}

#[test]
fn spatial_completion_distinguishes_recovered_updates_from_remaining_deferrals() {
    let stage = Stage::Guest(Action::Spatial);
    let mut facts = json!({"stereoMix":false,"fullBufferEvents":6,"longestDeferralRun":1});
    assert!(stage.passed_note(&facts).contains("6 events, up to 1"));
    facts["retryAttempts"] = json!(4);
    facts["retrySuccesses"] = json!(3);
    assert!(stage.passed_note(&facts).contains("3 of 4"));
    facts["stereoMix"] = json!(true);
    assert!(stage.passed_note(&facts).is_empty());
    let invalid = json!({"stereoMix":false,"fullBufferEvents":0,"longestDeferralRun":1,"retryAttempts":1,"retrySuccesses":2});
    assert!(stage.passed_note(&invalid).is_empty());
    assert!(
        stage
            .failure(&json!({"stopStage":"room"}))
            .contains("in time")
    );
}
