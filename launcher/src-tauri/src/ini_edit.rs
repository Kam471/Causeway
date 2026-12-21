//! Selective handoff of in-game settings. The frontend can ask to
//! release known rows only. File names, original values and the exact
//! one-step undo stay here.
use crate::{
    local_edit,
    rig::{self, Paths},
};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

const LIMIT: u64 = 512 * 1024;
const STALE: &str = "settings.ini changed since this was shown. Refresh and review the rows again.";

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub enum Change {
    Reset { rows: Vec<String> },
    Set { changes: Vec<crate::f10::Change> },
    Undo,
}

struct Previous {
    path: PathBuf,
    after: String,
    original: String,
}

#[derive(Default)]
pub struct History(Option<Previous>);

pub fn plain(path: &Path) -> Option<fs::Metadata> {
    let m = fs::symlink_metadata(path).ok()?;
    (m.file_attributes() & 0x400 == 0).then_some(m)
}

fn revision(path: &Path, text: &str) -> String {
    let mut h = Sha256::new();
    h.update(path.as_os_str().as_encoded_bytes());
    h.update([0]);
    h.update(text.as_bytes());
    format!("{:x}", h.finalize())
}

pub struct Document {
    pub path: PathBuf,
    pub stamp: String,
    pub text: String,
}

pub fn current(paths: &Paths) -> Result<Document> {
    let path = rig::game_settings_ini(paths).context("No settings.ini to review yet.")?;
    let meta = plain(&path).context("Cannot review a linked settings file.")?;
    if !meta.is_file() || meta.len() > LIMIT {
        bail!("Expected a small settings.ini file.");
    }
    let mut text = String::new();
    fs::File::open(&path)?
        .take(LIMIT + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 != meta.len() {
        bail!("{STALE}");
    }
    Ok(Document {
        stamp: revision(&path, &text),
        path,
        text,
    })
}

// Never truncate an older backup, even with two resets in the same second.
pub(crate) fn save_backup(doc: &Document) -> Result<PathBuf> {
    let base = format!(
        "settings.ini.causeway-bak-{}",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    );
    for i in 0..1000 {
        let backup = doc.path.with_file_name(if i == 0 {
            base.clone()
        } else {
            format!("{base}-{i}")
        });
        let mut file = match fs::File::create_new(&backup) {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        };
        let result = (|| -> Result<()> {
            file.write_all(doc.text.as_bytes())?;
            file.sync_all()?;
            drop(file);
            if fs::read(&backup)? != doc.text.as_bytes() {
                bail!("The backup did not match settings.ini. Nothing was changed.");
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&backup);
        }
        result?;
        return Ok(backup);
    }
    bail!("Could not reserve a new backup name.")
}

fn reset(text: &str, rows: &[String]) -> Result<String> {
    // A rollback may still show an override hidden by a later default
    // in newer builds. Reset all copies on that script as before.
    let found = rig::ini_shadows_with(text, false);
    let mut selected = Vec::new();
    if rows.is_empty() || rows.len() > found.len() {
        bail!("Choose at least one current in-game override.");
    }
    for row in rows {
        if selected.contains(&row.as_str()) || !found.iter().any(|(r, _)| r == row) {
            bail!("Review the current in-game overrides before applying.");
        }
        selected.push(row.as_str());
    }
    Ok(rig::with_rows_default(text, &selected))
}

impl History {
    pub fn can_undo(&self, stamp: &str) -> bool {
        self.0.as_ref().is_some_and(|p| p.after == stamp)
    }

    pub fn edit(&mut self, paths: &Paths, stamp: &str, change: Change) -> Result<PathBuf> {
        if rig::game_running() || crate::precompile::active() {
            bail!("Close the game or finish shader preparation before editing in-game settings.");
        }
        let doc = current(paths)?;
        if doc.stamp != stamp {
            bail!("{STALE}");
        }
        let undo = matches!(change, Change::Undo);
        let next = match change {
            Change::Reset { rows } => reset(&doc.text, &rows)?,
            Change::Set { changes } => crate::f10::update(&doc.text, &changes)?,
            Change::Undo => self
                .0
                .as_ref()
                .filter(|p| p.path == doc.path && p.after == stamp)
                .context("There is no matching settings change to undo.")?
                .original
                .clone(),
        };
        if next == doc.text {
            bail!("No matching overrides to change.");
        }
        let backup = save_backup(&doc).context("Saving a copy of settings.ini")?;
        local_edit::publish(&doc.path, &next, || {
            if rig::game_running() || crate::precompile::active() {
                bail!("The game or shader preparation started. Try again when it finishes.");
            }
            let latest = current(paths)?;
            if latest.path != doc.path || latest.text != doc.text {
                bail!("{STALE}");
            }
            Ok(())
        })?;
        self.0 = (!undo).then(|| Previous {
            after: revision(&doc.path, &next),
            path: doc.path,
            original: doc.text,
        });
        Ok(backup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_edits_have_no_raw_file_or_unknown_fields() {
        let change = serde_json::json!({"op":"set","changes":[{"key":"frame_rate","value":"40"}]});
        assert!(serde_json::from_value::<Change>(change.clone()).is_ok());
        let mut unknown = change;
        unknown["changes"][0]["path"] = serde_json::json!("settings.ini");
        assert!(serde_json::from_value::<Change>(unknown).is_err());
    }

    #[test]
    fn review_only_accepts_current_distinct_overrides() {
        let text = "\u{feff}Frame_Rate = 45 ; keep\r\nframe_rate='40'\r\nhdr=1\r\nresolution=default\r\nupscaler=dlss";
        assert_eq!(
            reset(text, &["frame_rate".into()]).unwrap(),
            "\u{feff}Frame_Rate = default ; keep\r\nframe_rate=default\r\nhdr=1\r\nresolution=default\r\nupscaler=dlss"
        );
        for rows in [
            vec![],
            vec!["frame_rate", "frame_rate"],
            vec!["unknown"],
            vec!["resolution"],
            vec!["frame_rate", "unknown"],
        ] {
            assert!(
                reset(
                    text,
                    &rows.into_iter().map(String::from).collect::<Vec<_>>()
                )
                .is_err()
            );
        }
    }

    #[test]
    fn edited_picture_choices_make_an_exact_backup_and_round_trip() {
        let root = std::env::temp_dir().join(format!("causeway-f10-save-{}", std::process::id()));
        let paths = Paths::at(root.clone());
        let name = paths.play.join("data").join("Test").join("settings.ini");
        fs::create_dir_all(name.parent().unwrap()).unwrap();
        let text = "\u{feff}[picture]\r\nframe_rate = 30\r\nFrame_Rate = '40' ; keep\r\n[custom]\r\nprint=hello\r\n";
        fs::write(&name, text).unwrap();
        let mut history = History::default();
        let set = || {
            serde_json::from_value::<Change>(serde_json::json!({
            "op":"set","changes":[{"key":"frame_rate","value":"60"},{"key":"mouse_speed","value":"50%"}]
        })).unwrap()
        };
        let before = current(&paths).unwrap().stamp;
        let backup = history.edit(&paths, &before, set()).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), text.as_bytes());
        let after = current(&paths).unwrap();
        assert_eq!(
            after.text,
            text.replace("'40'", "'60'")
                .replace("[custom]", "mouse_speed = 50%\r\n[custom]")
        );
        assert!(history.edit(&paths, &before, set()).is_err());
        assert!(history.edit(&paths, &after.stamp, set()).is_err());
        assert!(history.can_undo(&after.stamp));
        history.edit(&paths, &after.stamp, Change::Undo).unwrap();
        assert_eq!(fs::read(&name).unwrap(), text.as_bytes());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exact_undo_is_bound_to_the_file_and_rejects_same_length_edits() {
        let root = std::env::temp_dir().join(format!("causeway-ini-undo-{}", std::process::id()));
        let paths = Paths::at(root.clone());
        let name = paths.play.join("data").join("Test").join("settings.ini");
        fs::create_dir_all(name.parent().unwrap()).unwrap();
        let text = "\u{feff}[Picture]\r\nframe_rate = 40 ; cap\r\nupscaler=dlss\r\n";
        fs::write(&name, text).unwrap();
        let mut history = History::default();
        let before = current(&paths).unwrap().stamp;
        let select = || Change::Reset {
            rows: vec!["frame_rate".into()],
        };
        let backup = history.edit(&paths, &before, select()).unwrap();
        let after = current(&paths).unwrap();
        assert_eq!(after.text, text.replace("40 ;", "default ;"));
        assert_eq!(fs::read_to_string(&backup).unwrap(), text);
        assert!(history.can_undo(&after.stamp));
        assert!(!history.can_undo(&before));
        let second = history.edit(&paths, &after.stamp, Change::Undo).unwrap();
        assert_ne!(backup, second);
        assert_eq!(fs::read_to_string(&second).unwrap(), after.text);
        assert_eq!(fs::read_to_string(&name).unwrap(), text);
        assert!(!history.can_undo(&after.stamp));
        history.edit(&paths, &before, select()).unwrap();
        let altered = after.text.replace("dlss", "fsr3");
        fs::write(&name, &altered).unwrap();
        assert!(history.edit(&paths, &after.stamp, Change::Undo).is_err());
        assert!(
            history
                .edit(&paths, &current(&paths).unwrap().stamp, Change::Undo)
                .is_err()
        );
        assert_eq!(fs::read_to_string(&name).unwrap(), altered);
        fs::remove_dir_all(root).unwrap();
    }
}
