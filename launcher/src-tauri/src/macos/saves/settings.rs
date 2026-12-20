//! F10 uses the same guest folders as saves but keeps its own snapshots.
//! Never return file contents, a filesystem path or arbitrary game text.
mod storage;
#[cfg(test)]
mod tests;

use std::{collections::BTreeMap, fs::File, process::Command};

use anyhow::{Context, Result, ensure};
use larp_core::{config::MacDirs, ensure_outside_repo};
use serde::{Deserialize, Serialize};

use super::{profile_lock, tree, valid_slot};
use crate::f10;
use crate::macos::config::Profile;
use storage::{Backup, Document, STALE};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(in crate::macos) enum Request {
    List {},
    Open {
        slot: String,
    },
    Save {
        slot: String,
        revision: String,
        changes: Vec<f10::Change>,
    },
    Undo {
        slot: String,
        revision: String,
    },
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(in crate::macos) enum Reply {
    List {
        slots: Vec<String>,
    },
    File {
        slot: String,
        revision: String,
        rows: Vec<f10::Row>,
        fixed: BTreeMap<String, String>,
    },
    Saved {
        slot: String,
        revision: String,
    },
    Undone,
}

struct Previous {
    slot: String,
    revision: String,
    backup: Backup,
}

#[derive(Default)]
pub(in crate::macos) struct History(Option<Previous>);

fn has_file(folder: &File) -> Result<bool> {
    let mut found = false;
    for name in tree::names(folder)? {
        if name
            .as_encoded_bytes()
            .eq_ignore_ascii_case(b"settings.ini")
        {
            ensure!(
                name == "settings.ini" && !found,
                "Use one settings.ini with its original lowercase name."
            );
            found = true;
        }
    }
    Ok(found)
}

fn list(data: Option<&File>) -> Result<Reply> {
    let mut slots = Vec::new();
    if let Some(data) = data {
        for name in tree::names(data)? {
            if let Some(slot) = name.to_str().filter(|s| valid_slot(s))
                && has_file(&tree::require(data, slot)?)?
            {
                ensure!(slots.len() < 64, "Too many settings folders.");
                slots.push(slot.to_owned());
            }
        }
    }
    Ok(Reply::List { slots })
}

fn current(data: Option<&File>, slot: &str) -> Result<(File, Document)> {
    ensure!(valid_slot(slot), "Unknown settings folder.");
    let data = data.context(STALE)?;
    // macOS volumes can be case insensitive. Require an exact entry.
    ensure!(tree::names(data)?.iter().any(|name| name == slot), STALE);
    let folder = tree::require(data, slot)?;
    ensure!(has_file(&folder)?, STALE);
    let doc = Document::current(&folder)?;
    Ok((folder, doc))
}

fn fixed_values(dirs: &MacDirs, rows: &[f10::Row]) -> Result<BTreeMap<String, String>> {
    // Inspect the curated variables only. No executable, DLL or game files
    // are required to see what the profile will set on the next Play.
    let mut plan = Command::new("larp.exe");
    Profile::load(dirs)?.options.play_choices(&mut plan);
    Ok(plan
        .get_envs()
        .filter_map(|(k, v)| {
            let key = k.to_str()?;
            rows.iter()
                .any(|row| row.variable == Some(key))
                .then_some((key.to_owned(), v?.to_str()?.to_owned()))
        })
        .collect())
}

impl History {
    pub(in crate::macos) fn manage(&mut self, dirs: &MacDirs, request: Request) -> Result<Reply> {
        ensure!(
            larp_core::switch_on("LARP_F10_ORDER"),
            "The F10 editor is disabled."
        );
        let _lock = profile_lock(dirs)?;
        ensure_outside_repo(&dirs.data)?;
        let support = tree::root(&dirs.support)?;
        let data = tree::directory(&support, "data".as_ref())?;
        let slot = match &request {
            Request::List {} => return list(data.as_ref()),
            Request::Open { slot } | Request::Save { slot, .. } | Request::Undo { slot, .. } => {
                slot
            }
        };
        let (folder, doc) = current(data.as_ref(), slot)?;
        if let Request::Undo { slot, revision } = request {
            let previous = self.0.as_ref().context("No recent edit to undo.")?;
            ensure!(
                previous.slot == slot
                    && previous.revision == revision
                    && doc.revision(&slot, &[]) == revision,
                STALE
            );
            let original = previous.backup.read(&folder, &slot)?;
            storage::replace(&folder, &slot, &doc, &original)?;
            self.0 = None;
            return Ok(Reply::Undone);
        }
        let rows = f10::rows(&doc.text);
        let fixed = fixed_values(dirs, &rows)?;
        let reviewed = doc.revision(slot, &serde_json::to_vec(&fixed)?);
        if let Request::Save {
            slot,
            revision,
            changes,
        } = request
        {
            ensure!(revision == reviewed, STALE);
            let next = f10::update(&doc.text, &changes)?;
            let (saved, backup) = storage::replace(&folder, &slot, &doc, &next)?;
            let revision = saved.revision(&slot, &[]);
            self.0 = Some(Previous {
                slot: slot.clone(),
                revision: revision.clone(),
                backup,
            });
            return Ok(Reply::Saved { slot, revision });
        }
        Ok(Reply::File {
            slot: slot.clone(),
            revision: reviewed,
            rows,
            fixed,
        })
    }
}
