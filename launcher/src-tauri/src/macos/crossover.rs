//! The Wine wrapper in the CrossOver app selects its prefix by bottle name.
//! A plain WINEPREFIX can leave a wrapper pointing at its default bottle.
//! Never search the user's bottles, initialize a bottle or edit its config.
use anyhow::{Context, Result, ensure};
use larp_core::{config::MacDirs, ensure_outside_repo};
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) const WRAPPER: &str = "Contents/SharedSupport/CrossOver/bin/wine";

/// Launcher-only escape hatch for a custom wrapper with Wine semantics.
/// The Windows guest never selects a bottle.
pub(super) fn enabled() -> bool {
    !std::env::var("LARP_CROSSOVER_BOTTLE")
        .is_ok_and(|s| s.trim() == "0" || s.trim().eq_ignore_ascii_case("off"))
}

fn wrapper(path: &Path) -> bool {
    path.ends_with(WRAPPER)
        && path
            .ancestors()
            .nth(5)
            .and_then(Path::extension)
            .is_some_and(|ext| ext == "app")
}

pub(super) fn selected(wine: &Path) -> bool {
    enabled() && (wrapper(wine) || wine.canonicalize().is_ok_and(|actual| wrapper(&actual)))
}

pub(super) fn bottles(dirs: &MacDirs) -> Option<PathBuf> {
    Some(dirs.support.parent()?.join("CrossOver/Bottles"))
}

pub(super) fn bottle<'a>(dirs: &MacDirs, prefix: &'a Path) -> Result<&'a str> {
    let invalid = "Choose an existing bottle in Library/Application Support/CrossOver/Bottles.";
    let folder = bottles(dirs).context(invalid)?;
    ensure_outside_repo(&folder)?;
    let base = folder.canonicalize().context(invalid)?;
    ensure!(
        prefix
            .parent()
            .is_some_and(|path| path.canonicalize().is_ok_and(|p| p == base)),
        "{invalid}"
    );
    let name = prefix
        .file_name()
        .and_then(|s| s.to_str())
        .context(invalid)?;
    ensure!(
        !name.is_empty()
            && !name.starts_with('-')
            && !name.contains(['/', '\\', ':'])
            && !name.chars().any(char::is_control)
            && name.trim() == name,
        "Choose a bottle with a plain folder name."
    );
    // Resolve exactly the entry the wrapper will use, allowing the whole
    // Bottles directory to live on another volume.
    ensure!(
        base.join(name).canonicalize()? == prefix.canonicalize()?,
        "{invalid}"
    );
    let marker = prefix.join("cxbottle.conf");
    ensure_outside_repo(&marker)?;
    ensure!(
        marker.symlink_metadata().is_ok_and(|m| m.is_file()),
        "Missing cxbottle.conf. Choose an existing CrossOver bottle."
    );
    Ok(name)
}

pub(super) fn configure(
    command: &mut Command,
    dirs: &MacDirs,
    wine: &Path,
    prefix: &Path,
) -> Result<()> {
    if selected(wine) {
        let name = bottle(dirs, prefix)?;
        // CodeWeavers' launcher owns the prefix, loader and server. Do
        // not inherit a different Wine installation from a parent shell.
        for key in [
            "WINEPREFIX",
            "WINEARCH",
            "WINESERVER",
            "WINELOADER",
            "WINEDLLPATH",
            "CX_ROOT",
            "CX_BOTTLE_PATH",
        ] {
            command.env_remove(key);
        }
        command.arg("--bottle").arg(name).env("CX_BOTTLE", name);
    } else {
        command.env("WINEPREFIX", prefix);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_recognizes_the_cross_over_app_wrapper() {
        assert!(wrapper(&Path::new("/Apps/CrossOver.app").join(WRAPPER)));
        assert!(wrapper(&Path::new("/Apps/Preview 26.app").join(WRAPPER)));
        assert!(!wrapper(Path::new(
            "/Apps/CrossOver.app/Contents/Resources/wine/bin/wine"
        )));
        assert!(!wrapper(&Path::new("/not-an-app").join(WRAPPER)));
        assert!(!wrapper(
            &Path::new("/Apps/CrossOver.app").join(format!("{WRAPPER}64"))
        ));
    }
}
