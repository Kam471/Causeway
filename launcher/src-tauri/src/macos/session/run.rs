//! A timestamp identifies the launch across webview reloads. Measure elapsed
//! time with a monotonic clock. A zero exit describes the child, not gameplay.
use super::{Action, Profile};
use crate::macos::{
    config::Options,
    hardware::{self, Limits, System},
};
use serde::Serialize;
use std::time::{Instant, SystemTime};

pub(in crate::macos) fn enabled() -> bool {
    larp_core::switch_on("LARP_APPLE_HOME") && larp_core::switch_on("LARP_APPLE_HISTORY")
}

pub(super) struct Run {
    requested: Options,
    crossover: bool,
    at: u64,
    clock: Instant,
    ended: Option<(u64, bool)>,
}

#[derive(Clone, Serialize)]
pub(in crate::macos) struct Completed {
    at: u64,
    seconds: u64,
    clean: bool,
    crossover: bool,
    system: System,
    limits: Option<Limits>,
    version: &'static str,
    checkout: Option<&'static str>,
    modified: Option<bool>,
    requested: Options,
}

impl Run {
    pub(super) fn start(action: Action, profile: &Profile, keep: bool) -> Option<Self> {
        if !keep || action != Action::Play {
            return None;
        }
        Some(Self {
            requested: profile.options.clone(),
            crossover: profile.crossover(),
            at: SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .ok()?
                .as_millis()
                .try_into()
                .ok()?,
            clock: Instant::now(),
            ended: None,
        })
    }

    pub(super) fn finish(&mut self, clean: bool) {
        self.ended
            .get_or_insert((self.clock.elapsed().as_secs(), clean));
    }

    pub(super) fn completed(&self) -> Option<Completed> {
        let (seconds, clean) = self.ended?;
        let (checkout, modified) = hardware::source();
        let mac = hardware::hardware();
        Some(Completed {
            system: mac.system.clone(),
            limits: mac
                .limits
                .filter(|_| self.requested.shared_limits)
                .map(|l| l.for_profile(self.requested.legacy_budget)),
            version: env!("CARGO_PKG_VERSION"),
            checkout,
            modified,
            at: self.at,
            seconds,
            clean,
            crossover: self.crossover,
            requested: self.requested.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_completed_play_returns_the_launch_choices_once_per_timestamp() {
        let mut profile = Profile::default();
        assert!(Run::start(Action::Graphics, &profile, true).is_none());
        assert!(Run::start(Action::Play, &profile, false).is_none());
        profile.options.frame_rate = Some(40);
        let mut run = Run::start(Action::Play, &profile, true).unwrap();
        assert!(run.completed().is_none());
        profile.options.frame_rate = Some(60);
        run.finish(false);
        let first = run.completed().unwrap();
        run.finish(true);
        let last = run.completed().unwrap();
        assert_eq!(last.at, first.at);
        assert_eq!(last.seconds, first.seconds);
        assert!(!last.clean);
        let data = serde_json::to_value(last).unwrap();
        assert_eq!(data["requested"]["frameRate"], 40);
        assert_eq!(data.as_object().unwrap().len(), 10);
        assert!(data["system"].get("chip").is_some());
        assert!(data["limits"].is_null());
        assert!(data.get("profile").is_none());
        assert!(data.get("game").is_none());
    }
}
