//! Mac desktop entry point and the native operations available to macos.html.
mod cache;
mod checks;
mod config;
mod crossover;
mod display;
mod drives;
mod facts;
mod feedback;
mod files;
mod gamepads;
mod hardware;
mod power;
mod prefix;
mod preflight;
mod preparation;
mod pressure;
mod probe;
mod profiles;
mod rosetta;
mod saves;
mod session;
mod support;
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
    hardware: hardware::Hardware,
    rosetta: bool,
    crossover: bool,
    backup_override: Option<bool>,
    fsr_available: bool,
    f10_enabled: bool,
    shared_home: bool,
    history_enabled: bool,
    profiles_enabled: bool,
    active_profile: Option<String>,
    launch_revision: Option<String>,
    resolutions: Vec<&'static str>,
    languages: Vec<(&'static str, &'static str)>,
    locations: Vec<Location>,
    options: Options,
}

impl Desktop {
    fn busy(&self) -> bool {
        // A file operation holds the mutex on a worker. Never block the
        // window event loop on a copy or allow quitting during a restore.
        self.session
            .try_lock()
            .map_or(true, |mut session| session.active().unwrap_or(true))
    }

    fn idle(&self) -> Result<std::sync::MutexGuard<'_, Session>> {
        let mut session = self
            .session
            .try_lock()
            .map_err(|_| anyhow::anyhow!("Wait for the current operation to finish."))?;
        anyhow::ensure!(
            !session.active()?,
            "Close the game or finish the layer test first."
        );
        Ok(session)
    }

    fn saves(&self, request: saves::Request) -> Result<saves::Catalog> {
        let _session = self.idle()?;
        saves::manage(&self.dirs, request)
    }

    fn cache_info(&self) -> Result<cache::Info> {
        let profile = Profile::load(&self.dirs)?;
        cache::info(&self.dirs, &profile)
    }

    fn cache_clear(&self) -> Result<cache::Cleared> {
        let _session = self.idle()?;
        let _lock = session::profile_lock(&self.dirs)?;
        let profile = Profile::load(&self.dirs)?;
        cache::clear(&self.dirs, &profile)
    }

    fn f10(&self, request: saves::settings::Request) -> Result<saves::settings::Reply> {
        self.idle()?.f10.manage(&self.dirs, request)
    }

    fn new_prefix(&self, expected_wine: Option<&std::path::Path>) -> Result<()> {
        let _session = self.idle()?;
        prefix::create(&self.dirs, expected_wine, prefix::TIMEOUT)
    }

    fn overview(&self) -> Result<Overview> {
        let profile = Profile::load(&self.dirs)?;
        Ok(Overview {
            version: env!("CARGO_PKG_VERSION"),
            architecture: std::env::consts::ARCH,
            hardware: hardware::hardware().for_profile(profile.options.legacy_budget),
            rosetta: rosetta::available(),
            crossover: profile.crossover(),
            backup_override: saves::backup_override(),
            fsr_available: profile.fsr_available(),
            f10_enabled: larp_core::switch_on("LARP_F10_ORDER"),
            shared_home: larp_core::switch_on("LARP_APPLE_HOME"),
            profiles_enabled: profiles::enabled(),
            history_enabled: session::run::enabled(),
            launch_revision: profile.review()?,
            active_profile: profiles::matching(&self.dirs, &profile.options),
            resolutions: larp_core::display::OUTPUTS
                .iter()
                .map(|mode| mode.name)
                .collect(),
            languages: i18n::languages().collect(),
            locations: profile.locations(&self.dirs),
            options: profile.options,
        })
    }

    fn edit(&self, change: impl FnOnce(&mut Profile)) -> Result<Overview> {
        self.edit_checked(|profile| {
            change(profile);
            Ok(())
        })
    }

    /// Compare the selection *under* the file lock. A stale window must not
    /// restore permission for FSR after a package change in another window.
    fn options(
        &self,
        expected_package: Option<&std::path::Path>,
        previous: Options,
        options: Options,
    ) -> Result<Overview> {
        self.edit_checked(|profile| {
            anyhow::ensure!(
                profile.slot(config::Selection::Package).as_deref() == expected_package
                    && profile.options == previous,
                "The package or settings changed in another window. Refresh and try again."
            );
            profile.options = options;
            Ok(())
        })
    }

    fn edit_checked(&self, change: impl FnOnce(&mut Profile) -> Result<()>) -> Result<Overview> {
        let _lock = self
            .session
            .try_lock()
            .map_err(|_| anyhow::anyhow!("Wait for the current operation to finish."))?;
        let _guard = session::profile_lock(&self.dirs)?;
        let mut profile = Profile::load(&self.dirs)?;
        change(&mut profile)?;
        profile.save(&self.dirs)?;
        self.overview()
    }
}
