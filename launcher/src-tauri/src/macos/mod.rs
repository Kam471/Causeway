//! Mac desktop entry point and the native operations available to macos.html.
mod config;
mod drives;
mod hardware;
mod probe;
mod session;
#[cfg(test)]
mod tests;

#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
pub use app::run;

use std::sync::Mutex;

use anyhow::Result;
use larp_core::{config::MacDirs, i18n};
use serde::Serialize;

use config::{Location, Options, Profile};
use session::Session;

struct Desktop {
    dirs: MacDirs,
    session: Mutex<Session>,
}

#[derive(Serialize)]
struct Overview {
    version: &'static str,
    architecture: &'static str,
    hardware: &'static hardware::Hardware,
    languages: Vec<(&'static str, &'static str)>,
    locations: Vec<Location>,
    options: Options,
}

impl Desktop {
    fn busy(&self) -> bool {
        self.session.lock().unwrap().active().unwrap_or(true)
    }

    fn overview(&self) -> Result<Overview> {
        let profile = Profile::load(&self.dirs)?;
        Ok(Overview {
            version: env!("CARGO_PKG_VERSION"),
            architecture: std::env::consts::ARCH,
            hardware: hardware::hardware(),
            languages: i18n::languages().collect(),
            locations: profile.locations(&self.dirs),
            options: profile.options,
        })
    }

    fn edit(&self, change: impl FnOnce(&mut Profile)) -> Result<Overview> {
        let _lock = self.session.lock().unwrap();
        let mut profile = Profile::load(&self.dirs)?;
        change(&mut profile);
        profile.save(&self.dirs)?;
        self.overview()
    }
}
