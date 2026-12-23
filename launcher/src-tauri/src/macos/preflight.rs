//! Manual, local-only check of a selected installation. Give the mapper
//! disposable data and cache directories. It writes derived images there.
//! Never include a path, module name or game metadata in the summary.
use anyhow::{Context, Result, ensure};
use larp_core::config::MacDirs;
use regex::Regex;
use std::fs::{self, File};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use tempfile::{Builder, TempDir};

use super::config::TITLE;

pub(super) struct Scratch {
    pub dirs: MacDirs,
    dir: File,
    guard: Option<TempDir>,
}

impl Scratch {
    pub fn new(base: &Path, original: &MacDirs) -> Result<Self> {
        larp_core::ensure_outside_repo(base)?;
        fs::create_dir_all(base)?;
        let guard = Builder::new()
            .prefix("preflight-")
            .rand_bytes(16)
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(base)?;
        let dir = File::open(guard.path())?;
        let dirs = MacDirs {
            support: original.support.clone(),
            logs: original.logs.clone(),
            cache: guard.path().join("cache"),
            data: guard.path().join("data"),
        };
        fs::create_dir_all(&dirs.data)?;
        fs::create_dir_all(&dirs.cache)?;
        Ok(Self {
            dirs,
            dir,
            guard: Some(guard),
        })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let Some(guard) = self.guard.take() else {
            return;
        };
        // A replacement or a symlink at the same path is not ours.
        if !matches!((guard.path().symlink_metadata(), self.dir.metadata()),
            (Ok(at), Ok(own)) if at.is_dir() && at.dev() == own.dev() && at.ino() == own.ino())
        {
            let _ = guard.keep();
        }
    }
}

/// Paths confirmed by the native dialog must still be the selected
/// locations. Never use the WebView's paths as command arguments.
pub(super) fn still_selected(
    profile: &super::config::Profile,
    confirmed: Option<&[String]>,
) -> bool {
    use super::config::Selection;
    let Some(paths) = confirmed else { return false };
    paths.len() == Selection::ALL.len()
        && Selection::ALL
            .into_iter()
            .zip(paths)
            .all(|(selection, path)| {
                !path.is_empty() && profile.slot(selection).as_deref() == Some(Path::new(path))
            })
}

const FOOTER: &str = "not executing (pass --execute to start the title)";

pub(super) fn summary(log: &str) -> Result<String> {
    let binding = Regex::new(
        r"^bound +(.+): ([0-9]{1,10}) hle, ([0-9]{1,10}) host, ([0-9]{1,10}) title, ([0-9]{1,10}) missing$",
    )?;
    let mut main = false;
    let mut finished = false;
    let mut modules = 0;
    let mut resolved = 0u64;
    let mut missing = 0u64;
    for line in log.lines() {
        if line == FOOTER {
            ensure!(main && !finished, "Unexpected end of the import check.");
            finished = true;
        } else if line.starts_with("bound ") {
            ensure!(
                !main && !finished,
                "Unexpected additional module after the main image."
            );
            let fields = binding
                .captures(line)
                .context("Unrecognized import counts.")?;
            main = fields[1].eq_ignore_ascii_case(TITLE);
            modules += 1;
            for index in 2..5 {
                resolved += u64::from(fields[index].parse::<u32>()?);
            }
            missing += u64::from(fields[5].parse::<u32>()?);
        }
    }
    ensure!(
        finished && main,
        "Missing executable binding report or stop confirmation."
    );
    let detail = if missing == 0 {
        "All listed imports resolved.".to_string()
    } else {
        let word = if missing == 1 { "import" } else { "imports" };
        format!("{missing} unresolved {word}. Play may fail if used.")
    };
    Ok(format!(
        "Mapped without starting. Modules {modules} · Resolved {resolved}. {detail}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_binding_report_proves_the_guest_stopped_before_execution() {
        let other = "bound          helper.dll: 3 hle, 2 host, 1 title, 0 missing";
        let main = format!("bound          {TITLE}: 20 hle, 5 host, 7 title, 1 missing");
        let good = format!("{other}\r\n{main}\r\n  missing      private\r\n{FOOTER}\r\n");
        let info = summary(&good).unwrap();
        assert!(info.contains("Modules 2") && info.contains("Resolved 38"));
        assert!(info.contains("1 unresolved import."));
        assert!(!info.contains("private") && !info.contains(TITLE) && !info.contains("helper"));
        assert!(
            summary(&good.replace("1 missing", "0 missing"))
                .unwrap()
                .contains("All listed imports")
        );
        for bad in [
            good.replace(FOOTER, ""),
            good.replace(TITLE, "another.exe"),
            good.replace("3 hle", "negative hle"),
            good.replace("7 title", "5000000000 title"),
            format!("{other}\n{FOOTER}\n{main}"),
            format!("{main}\n{main}\n{FOOTER}"),
            format!("{good}{FOOTER}"),
        ] {
            assert!(summary(&bad).is_err());
        }
    }

    #[test]
    fn removes_derived_files_and_preserves_a_replacement_folder() {
        let folder = tempfile::tempdir().unwrap();
        let scratch = Scratch::new(folder.path(), &MacDirs::new(folder.path())).unwrap();
        fs::write(scratch.dirs.data.join("test"), b"check").unwrap();
        drop(scratch);
        assert_eq!(folder.path().read_dir().unwrap().count(), 0);
        let scratch = Scratch::new(folder.path(), &MacDirs::new(folder.path())).unwrap();
        let path = scratch.guard.as_ref().unwrap().path().to_owned();
        fs::rename(&path, folder.path().join("moved")).unwrap();
        fs::create_dir(&path).unwrap();
        let keep = path.join("new");
        fs::write(&keep, b"keep").unwrap();
        drop(scratch);
        assert_eq!(fs::read(&keep).unwrap(), b"keep");
    }
}
