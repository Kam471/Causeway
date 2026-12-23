//! An opaque, local cache discriminator for the Windows guest. D3DMetal
//! can keep reporting the same DXGI driver version across host upgrades.
use super::Action;
use sha2::{Digest, Sha256};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub(super) fn uses_pipelines(action: Action) -> bool {
    matches!(
        action,
        Action::Graphics | Action::PrepareUsed | Action::PrepareAll | Action::Play
    )
}

pub(super) fn stamp(wine: &Path, prefix: &Path) -> String {
    #[cfg(target_os = "macos")]
    let version = objc2_foundation::NSProcessInfo::processInfo()
        .operatingSystemVersionString()
        .to_string();
    #[cfg(not(target_os = "macos"))]
    let version = "test".to_owned();
    stamp_for(&version, wine, prefix)
}

fn stamp_for(version: &str, wine: &Path, prefix: &Path) -> String {
    let mut hash = Sha256::new();
    hash.update(b"Causeway Metal runtime 1\0");
    hash.update(version.as_bytes());
    // Do not launch a second Wine process to inspect the installation.
    // Include the wrapper's bundle version and prefix DLL metadata when
    // available. Never add user paths or identifiers to the guest value.
    let executable = wine.canonicalize().unwrap_or_else(|_| wine.to_owned());
    let info = executable
        .ancestors()
        .find(|dir| dir.extension().is_some_and(|ext| ext == "app"))
        .map(|dir| dir.join("Contents/Info.plist"));
    let system = prefix.join("drive_c/windows/system32");
    let files = [
        Some(executable),
        info,
        Some(system.join("d3d12.dll")),
        Some(system.join("d3d12core.dll")),
    ];
    for file in files {
        if let Some(meta) = file
            .and_then(|path| path.metadata().ok())
            .filter(|m| m.is_file())
        {
            hash.update([1]);
            hash.update(meta.len().to_le_bytes());
            hash.update(meta.mtime().to_le_bytes());
            hash.update(meta.mtime_nsec().to_le_bytes());
        } else {
            hash.update([0]);
        }
    }
    format!("{:x}", hash.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_graphics_and_pipeline_commands_select_a_library_folder() {
        for action in [
            Action::Graphics,
            Action::Play,
            Action::PrepareUsed,
            Action::PrepareAll,
        ] {
            assert!(uses_pipelines(action));
        }
        for action in [
            Action::Runtime,
            Action::Preflight,
            Action::Translate,
            Action::Memory,
            Action::Audio,
        ] {
            assert!(!uses_pipelines(action));
        }
    }

    #[test]
    fn os_and_installed_runtime_changes_start_a_new_scope() {
        let dir = tempfile::tempdir().unwrap();
        let wine = dir.path().join("Test.app/Contents/MacOS/wine");
        let info = dir.path().join("Test.app/Contents/Info.plist");
        std::fs::create_dir_all(wine.parent().unwrap()).unwrap();
        std::fs::write(&wine, b"test").unwrap();
        let stamp = |version| stamp_for(version, &wine, dir.path());
        let first = stamp("A");
        assert_eq!(first.len(), 64);
        assert_eq!(stamp("A"), first);
        assert_ne!(stamp("B"), first);
        std::fs::write(info, b"update").unwrap();
        let second = stamp("A");
        assert_ne!(second, first);
        std::fs::write(wine.as_path(), b"new runtime").unwrap();
        assert_ne!(stamp("A"), second);
    }
}
