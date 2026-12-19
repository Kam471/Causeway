//! Translate host paths using the selected prefix's existing Wine mappings.
//! A dedicated prefix can expose just the test folders, without a Z: drive.
use anyhow::{Context, Result, bail, ensure};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub(super) struct Drives(Vec<(char, PathBuf)>);

impl Drives {
    pub fn read(prefix: &Path) -> Result<Self> {
        let devices = prefix.join("dosdevices");
        let mut drives = Vec::new();
        for letter in 'a'..='z' {
            let link = devices.join(format!("{letter}:"));
            if let Ok(root) = link.canonicalize()
                && root.is_dir()
            {
                drives.push((letter.to_ascii_uppercase(), root));
            }
        }
        ensure!(
            !drives.is_empty(),
            "The prefix has no accessible Wine drive mappings in dosdevices."
        );
        // A drive for a single volume wins over one for the whole Mac.
        // Stable sorting keeps the first drive letter for identical roots.
        drives.sort_by_key(|(_, p)| std::cmp::Reverse(p.components().count()));
        Ok(Self(drives))
    }

    pub fn path(&self, path: &Path) -> Result<String> {
        let canonical = resolve(path)?;
        for (letter, root) in &self.0 {
            if let Ok(relative) = canonical.strip_prefix(root) {
                let suffix = relative
                    .to_str()
                    .context("Wine paths must be valid UTF-8.")?;
                ensure!(
                    suffix.is_empty() || suffix.split('/').all(valid_component),
                    "Choose a path that Windows can represent."
                );
                let guest = format!("{letter}:\\{}", suffix.replace('/', "\\"));
                ensure!(
                    guest.encode_utf16().count() < 32767,
                    "Wine path is too long."
                );
                return Ok(guest);
            }
        }
        bail!(
            "No drive in this Wine prefix maps the folder. Check the prefix's dosdevices directory."
        )
    }
}

// The launcher validates a fresh Mac profile before it creates any files.
// Resolve aliases such as /var -> /private/var even for a future cache.
fn resolve(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.is_absolute() && !path.components().any(|part| part == Component::ParentDir),
        "Choose an absolute path without parent components."
    );
    for parent in path.ancestors() {
        match fs::symlink_metadata(parent) {
            Ok(_) => {
                let mut resolved = parent
                    .canonicalize()
                    .context("Cannot resolve a Wine path.")?;
                let remainder = path.strip_prefix(parent)?;
                if !remainder.as_os_str().is_empty() {
                    ensure!(
                        resolved.is_dir(),
                        "A parent of the Wine path is not a folder."
                    );
                    resolved.push(remainder);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        }
    }
    bail!("Cannot resolve the Wine path.")
}

fn valid_component(name: &str) -> bool {
    if name.is_empty()
        || name.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
        || name.contains(char::is_control)
        || name.ends_with(['.', ' '])
        || name.encode_utf16().count() > 255
    {
        return false;
    }
    // Win32 recognizes device names even with a file extension.
    let stem = name
        .split('.')
        .next()
        .unwrap()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    !["COM", "LPT"].iter().any(|prefix| {
        matches!(
            stem.strip_prefix(prefix),
            Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
        )
    })
}

#[test]
fn refuses_ambiguous_dos_names_but_keeps_unicode_and_spaces() {
    for bad in [
        "",
        "..",
        "a\\b",
        "ads:x",
        "bad?name",
        "file.",
        "folder ",
        "A\nB",
        "aux",
        "Nul.txt",
        "con .gif",
        "COM7",
        "Lpt².txt",
        "conout$",
    ] {
        assert!(!valid_component(bad), "{bad:?}");
    }
    for good in [
        "🎮 my game",
        ".hidden",
        "Contents",
        "COM10",
        "Lpt",
        "lpt0",
        "config",
    ] {
        assert!(valid_component(good), "{good:?}");
    }
    assert!(valid_component(&"x".repeat(255)));
    assert!(!valid_component(&"🎮".repeat(128)));
}
