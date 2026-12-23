//! A sequential, cancellable group of title-free checks. The desktop
//! session lock spans the whole batch. Progress and stop requests use a
//! separate short-lived lock so the window stays responsive.
use super::{
    Desktop, MacDirs, Profile, Session,
    config::Action,
    probe::{self, End, Trial},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{path::PathBuf, sync::Mutex, time::Duration};

#[cfg(target_os = "macos")]
mod native;
mod plan;
mod report;
pub(super) mod summary;
#[cfg(test)]
mod tests;
pub(super) use plan::{Options, Stage};
use report::Report;
#[cfg(target_os = "macos")]
pub(super) use {native::metal_stage, plan::METAL};

const LIMIT: Duration = Duration::from_secs(150);

#[derive(Clone, Serialize)]
struct Row {
    label: &'static str,
    guest: bool,
    log: bool,
    #[serde(skip)]
    path: Option<PathBuf>,
    status: &'static str,
    note: String,
}

#[derive(Clone, Default, Serialize)]
pub(super) struct View {
    pub id: u32,
    pub options: Options,
    pub running: bool,
    pub stopping: bool,
    pub cancelled: bool,
    pub saved: bool,
    rows: Vec<Row>,
}

impl View {
    pub fn passed(&self) -> bool {
        !self.cancelled && !self.rows.is_empty() && self.rows.iter().all(|r| r.status == "pass")
    }
}

#[derive(Default)]
struct State {
    view: View,
    report: Option<PathBuf>,
}

#[derive(Default)]
pub(super) struct Controller(Mutex<State>);

impl Controller {
    pub fn status(&self) -> View {
        self.0.lock().unwrap().view.clone()
    }

    pub fn stop(&self, id: u32) -> Result<View> {
        let mut state = self.0.lock().unwrap();
        ensure!(state.view.id == id, "This batch is no longer current.");
        if state.view.running {
            state.view.stopping = true;
        }
        Ok(state.view.clone())
    }

    pub fn report(&self, id: u32) -> Result<PathBuf> {
        self.file(id, None)
    }

    pub fn file(&self, id: u32, step: Option<usize>) -> Result<PathBuf> {
        let state = self.0.lock().unwrap();
        ensure!(state.view.id == id, "This batch is no longer current.");
        let path = match step {
            None => state.report.as_ref(),
            Some(index) => state.view.rows.get(index).and_then(|row| row.path.as_ref()),
        }
        .ok_or_else(|| anyhow::anyhow!("No saved file for this check."))?;
        larp_core::ensure_outside_repo(path)?;
        ensure!(
            path.symlink_metadata()?.is_file(),
            "This item is no longer a regular file."
        );
        Ok(path.clone())
    }

    fn stopping(&self) -> bool {
        self.0.lock().unwrap().view.stopping
    }

    fn begin(&self, plan: &[Stage], options: Options) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        ensure!(!state.view.running, "Checks are already running.");
        state.report = None;
        state.view = View {
            id: state.view.id.wrapping_add(1).max(1),
            running: true,
            options,
            rows: plan
                .iter()
                .map(|s| Row {
                    label: s.label(),
                    guest: matches!(s, Stage::Guest(_)),
                    log: false,
                    path: None,
                    status: "waiting",
                    note: String::new(),
                })
                .collect(),
            ..View::default()
        };
        Ok(())
    }

    fn finish(&self, dirs: &MacDirs, report: Report) -> Result<View> {
        let view = {
            let mut state = self.0.lock().unwrap();
            let view = &mut state.view;
            for row in &mut view.rows {
                if matches!(row.status, "waiting" | "running") {
                    row.status = "skipped";
                    view.cancelled = true;
                }
                view.cancelled |= row.status == "stopped";
            }
            view.clone()
        };
        let saved = report.save(dirs, &view);
        let mut state = self.0.lock().unwrap();
        state.view.running = false;
        state.view.stopping = false;
        state.report = Some(saved?);
        state.view.saved = true;
        Ok(state.view.clone())
    }

    /// The injectable runner keeps the schedule and export tests usable on
    /// a Linux build host. Only native code selects the stage implementation.
    fn run_with(
        &self,
        desktop: &Desktop,
        options: Options,
        expected: Option<&str>,
        mut execute: impl FnMut(Stage, &mut Session, &Profile, &mut Report) -> Result<Trial>,
    ) -> Result<View> {
        let plan = options.plan()?;
        let mut session = desktop
            .session
            .try_lock()
            .map_err(|_| anyhow::anyhow!("Wait for the current operation to finish."))?;
        ensure!(
            !session.active()?,
            "Close the game or finish the layer test first."
        );
        let profile = if options.wine {
            let p = Profile::load(&desktop.dirs)?;
            if let (Some(expected), Some(current)) = (expected, p.review()?) {
                ensure!(
                    expected == current,
                    "The setup changed. Refresh before running Wine checks."
                );
            }
            // Validate guest paths up front. The batch never runs the game.
            p.command(&desktop.dirs, Action::Check)?;
            p
        } else {
            Profile::default()
        };
        self.begin(&plan, options)?;
        let mut report = Report::new(options);
        for (index, stage) in plan.iter().copied().enumerate() {
            {
                let mut state = self.0.lock().unwrap();
                if state.view.stopping {
                    break;
                }
                state.view.rows[index].status = "running";
            }
            // Keep errors local. An independent check may still succeed
            // after Wine or the driver rejected an earlier one.
            let previous = session.test_log().map(PathBuf::from);
            let trial = execute(stage, &mut session, &profile, &mut report).unwrap_or(Trial {
                end: End::Failed,
                facts: Value::Null,
            });
            report.record(stage, &trial);
            let (status, note) = match trial.end {
                End::Passed => ("pass", stage.passed_note(&trial.facts)),
                End::Failed => ("fail", stage.failure(&trial.facts).to_owned()),
                End::Timeout => ("fail", "Timed out. Repeat this check from Play.".into()),
                End::Changed => (
                    "stopped",
                    "The setup changed. Refresh and run the checks again.".into(),
                ),
                End::Cancelled => ("stopped", String::new()),
            };
            {
                let mut state = self.0.lock().unwrap();
                let row = &mut state.view.rows[index];
                row.status = status;
                row.note = note;
                if row.guest && session.test_log() != previous.as_deref() {
                    row.path = session.test_log().map(PathBuf::from);
                    row.log = row.path.is_some();
                }
            }
            // A failed wait or stop must never orphan a test or replace
            // the active child. Leave it available in the ordinary console.
            if matches!(trial.end, End::Changed | End::Cancelled)
                || session.active().unwrap_or(true)
            {
                break;
            }
        }
        self.finish(&desktop.dirs, report)
    }

    fn guest(
        &self,
        session: &mut Session,
        dirs: &MacDirs,
        profile: &Profile,
        action: Action,
    ) -> Result<Trial> {
        probe::measure(session, dirs, profile, action, LIMIT, || self.stopping())
    }
}
