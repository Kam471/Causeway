//! Display the built-in package plan without contacting a publisher. Use the
//! same keep list for the removal preview and the actual transaction.
use super::{Dep, Install, keep_covers, rel_path};
use anyhow::Result;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageInfo {
    source: String,
    target: String,
    signer: Option<String>,
    sha256: String,
    selected: Vec<String>,
    preserved: Vec<String>,
    removable: Vec<String>,
    settings: Vec<String>,
}

pub(super) fn describe(dep: &Dep) -> Result<PackageInfo> {
    let mut plan = PackageInfo {
        source: dep.url.clone(),
        target: String::new(),
        signer: dep.signer.clone(),
        sha256: dep.sha256.clone(),
        selected: Vec::new(),
        preserved: Vec::new(),
        removable: Vec::new(),
        settings: Vec::new(),
    };
    match &dep.install {
        Install::File { target } => plan.target.clone_from(target),
        Install::Unzip {
            target, keep, only, ..
        } => {
            plan.target.clone_from(target);
            plan.preserved.clone_from(keep);
            plan.selected.clone_from(only);
        }
        // A custom mods path is possible. The co-op page resolves it.
        Install::Game { .. } | Install::Installer { .. } => {}
    }
    let kept = plan
        .preserved
        .iter()
        .map(|k| rel_path(k))
        .collect::<Result<Vec<_>>>()?;
    for file in &dep.uninstall {
        let path = rel_path(file)?;
        if kept.iter().any(|k| keep_covers(k, &path)) {
            plan.settings.push(file.clone());
        } else {
            plan.removable.push(file.clone());
        }
    }
    Ok(plan)
}

pub(super) fn removal(dep: &Dep, clear_settings: bool) -> Result<Vec<String>> {
    let plan = describe(dep)?;
    Ok(if clear_settings {
        dep.uninstall.clone()
    } else {
        plan.removable
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deps::{delete_listed, manifest};
    use crate::rig::Paths;
    use std::fs;

    #[test]
    fn package_plan_matches_manifest_and_keeps_settings_on_remove() {
        let catalog = manifest();
        for dep in &catalog {
            let view = describe(dep).unwrap();
            assert!(view.source.starts_with("https://"));
            assert!(view.signer.is_some() || !view.sha256.is_empty());
            assert_eq!(
                view.settings.len() + view.removable.len(),
                dep.uninstall.len()
            );
            assert_eq!(removal(dep, true).unwrap(), dep.uninstall);
            assert_eq!(removal(dep, false).unwrap(), view.removable);
        }
        let weather = catalog.iter().find(|d| d.id == "variable-weather").unwrap();
        let plan = describe(weather).unwrap();
        assert_eq!(plan.settings, ["VarIableWeather.ini"]);
        assert_eq!(
            plan.removable,
            ["VarIableWeather.dll", "VarIableWeather.log"]
        );
        let root = std::env::temp_dir().join(format!("cw-keep-weather-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let paths = Paths::at(root.clone());
        let folder = paths.play.join(&plan.target);
        fs::create_dir_all(&folder).unwrap();
        let dll = folder.join(&plan.removable[0]);
        let ini = folder.join(&plan.settings[0]);
        let log = folder.join(&plan.removable[1]);
        fs::write(&dll, "test").unwrap();
        fs::write(&ini, "mine").unwrap();
        fs::create_dir(&log).unwrap();
        // A wrong type late in the list must not leave a half removal.
        assert!(delete_listed(&paths, &plan.target, &plan.removable).is_err());
        assert!(dll.is_file());
        fs::remove_dir(&log).unwrap();
        fs::write(&log, "test").unwrap();
        delete_listed(&paths, &plan.target, &plan.removable).unwrap();
        assert!(!dll.exists() && !log.exists());
        assert_eq!(fs::read_to_string(&ini).unwrap(), "mine");
        delete_listed(&paths, &plan.target, &removal(weather, true).unwrap()).unwrap();
        assert!(!folder.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
