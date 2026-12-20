//! A verified download is a single change. Move the old files aside on the
//! same volume until every replacement has landed. Leave unrelated files alone.
use super::{Paths, keep_covers, protected, rel_path, ultrawide::move_new, vise};
use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

pub(super) struct Stage {
    root: PathBuf,
    keep: bool,
}

impl Stage {
    pub(super) fn new(play: &Path) -> Result<Self> {
        fs::create_dir_all(play)?;
        // Never adopt or empty a leftover directory, even after a power cut.
        for i in 0..64 {
            let root = play.join(format!(".causeway-stage-{}-{i}", std::process::id()));
            match fs::create_dir(&root) {
                Ok(()) => return Ok(Self { root, keep: false }),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        bail!("Could not reserve a fresh staging folder in play.")
    }

    pub(super) fn incoming(&self) -> PathBuf {
        self.root.join("incoming")
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT, including junctions
    }
    #[cfg(not(windows))]
    {
        m.file_type().is_symlink()
    }
}

/// Check every component below the selected install. Never follow links,
/// including a dangling final link, on the way to a mod or replacement.
pub(super) fn plain(play: &Path, dest: &Path) -> Result<Option<fs::Metadata>> {
    let mut path = play.to_path_buf();
    let mut last = None;
    for part in dest.strip_prefix(play)?.components() {
        let Component::Normal(name) = part else { bail!("Invalid add-on location.") };
        let text = name.to_string_lossy();
        if text.contains(':') || text.ends_with([' ', '.']) {
            bail!("Invalid add-on filename.");
        }
        path.push(name);
        last = match path.symlink_metadata() {
            Ok(m) if linked(&m) => bail!("A link or junction is in the way. The files were left alone."),
            Ok(m) => Some(m),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
    }
    Ok(last)
}

struct Change {
    dest: PathBuf,
    incoming: Option<PathBuf>,
    existing: bool,
}

/// Plan the whole set before touching any installed file. An existing
/// disabled plug-in gets its new bytes in the disabled folder.
pub(super) fn apply(
    stage: &mut Stage,
    paths: &Paths,
    target: &Path,
    files: &[PathBuf],
    kept: &[PathBuf],
    remove: &[String],
) -> Result<()> {
    let removed = remove.iter().map(|r| rel_path(r)).collect::<Result<Vec<_>>>()?;
    let mut plan = Vec::new();
    let mut seen = BTreeSet::new();
    for (rel, installing) in files.iter().map(|r| (r, true)).chain(removed.iter().map(|r| (r, false))) {
        if installing && removed.iter().any(|r| super::same_rel(rel, r)) {
            continue;
        }
        let dest = vise::destination(paths, &target.join(rel))?;
        if protected(paths, &dest) {
            bail!("The ZIP has a file Causeway never writes");
        }
        if !seen.insert(dest.to_string_lossy().to_lowercase()) {
            bail!("Two add-on files have the same destination.");
        }
        let existing = plain(&paths.play, &dest)?;
        if existing.as_ref().is_some_and(|m| !m.is_file()) {
            bail!("An add-on file would replace a folder. The files were left alone.");
        }
        if existing.is_some() && kept.iter().any(|k| keep_covers(k, rel)) {
            continue;
        }
        if installing || existing.is_some() {
            plan.push(Change {
                dest,
                incoming: installing.then(|| stage.incoming().join(rel)),
                existing: existing.is_some(),
            });
        }
    }
    commit(stage, &plan)
}

fn commit(stage: &mut Stage, plan: &[Change]) -> Result<()> {
    let old = |i: usize| stage.root.join(format!("old-{i}"));
    let mut moved = 0;
    let mut placed = 0;
    let result = (|| -> Result<()> {
        for (i, c) in plan.iter().enumerate() {
            if let Some(parent) = c.dest.parent() {
                fs::create_dir_all(parent)?;
            }
            if c.existing {
                move_new(&c.dest, &old(i)).context("Close programs using this add-on and try again.")?;
            }
            moved = i + 1;
            if let Some(new) = &c.incoming {
                move_new(new, &c.dest).context("Could not put an updated file in place.")?;
            }
            placed = i + 1;
        }
        Ok(())
    })();
    if let Err(error) = result {
        let mut incomplete = false;
        for (i, c) in plan[..moved].iter().enumerate().rev() {
            if i < placed && c.incoming.is_some() {
                incomplete |= move_new(&c.dest, &stage.root.join(format!("new-{i}"))).is_err();
            }
            if c.existing {
                incomplete |= move_new(&old(i), &c.dest).is_err();
            }
        }
        if incomplete {
            stage.keep = true;
            let mut map = String::new();
            for (i, c) in plan.iter().enumerate() {
                map.push_str(&format!("old-{i}\t{}\n", c.dest.display()));
            }
            let _ = fs::write(stage.root.join("restore.txt"), map);
            bail!("Some files could not be restored. Recovery copies are in {}. {error:#}", stage.root.display());
        }
        return Err(error.context("Add-on change cancelled. Your previous files are in place."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_second_file_undoes_both_changes_and_a_deletion() {
        let play = std::env::temp_dir().join(format!("cw-undo-{}", std::process::id()));
        fs::create_dir(&play).unwrap();
        let mut stage = Stage::new(&play).unwrap();
        let incoming = stage.root.join("one");
        fs::write(&incoming, "new").unwrap();
        let mut plan = Vec::new();
        for name in ["one", "gone", "two"] {
            let dest = play.join(name);
            fs::write(&dest, name).unwrap();
            plan.push(Change { dest, incoming: (name != "gone").then(|| stage.root.join(name)), existing: true });
        }
        assert!(commit(&mut stage, &plan).is_err());
        assert!(!stage.keep);
        for name in ["one", "gone", "two"] {
            assert_eq!(fs::read_to_string(play.join(name)).unwrap(), name);
        }
        drop(stage);
        fs::remove_dir_all(play).unwrap();
    }
}
