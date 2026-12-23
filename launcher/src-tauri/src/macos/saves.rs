//! Local, opt-in copies of the guest's XGameSave folders. Cache, temporary
//! storage, settings and Wine files are deliberately outside this tree.
pub(super) mod settings;
#[cfg(test)]
mod tests;
mod tree;

use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result, ensure};
use chrono::Utc;
use larp_core::{config::MacDirs, ensure_outside_repo};
use rustix::fs::{RenameFlags, renameat_with};
use serde::{Deserialize, Serialize};

use super::session::{ProfileLock, profile_lock};
use tree::{Contents, create, directory, names, require, scan};

const COPIES: &str = "save-backups";
const SAVES: &str = "saves";
const RECORD: &str = "backup.json";

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Request {
    List,
    Backup { slot: String },
    Verify { id: String },
    Restore { id: String },
    Delete { id: String },
}

#[derive(Serialize, Deserialize)]
struct Record {
    version: u32,
    id: String,
    slot: String,
    contents: Contents,
}

#[derive(Serialize)]
pub(super) struct Item {
    pub id: String,
    pub slot: String,
    pub time: i64,
    pub previous: bool,
    pub automatic: bool,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Serialize)]
pub(super) struct Catalog {
    pub slots: Vec<String>,
    pub copies: Vec<Item>,
    pub message: &'static str,
    pub incomplete: usize,
}

pub(super) fn folder(dirs: &MacDirs) -> PathBuf {
    dirs.support.join(COPIES)
}

pub(super) fn prepare_folder(dirs: &MacDirs) -> Result<PathBuf> {
    let _lock = profile_lock(dirs)?;
    let path = folder(dirs);
    ensure_outside_repo(&path)?;
    get_or_create(&tree::root(&dirs.support)?, COPIES)?;
    Ok(path)
}

// Guest directories come from the layer's fixed-width uppercase formatter.
// Never accept an arbitrary path from a webview or a backup record.
fn valid_slot(slot: &str) -> bool {
    slot.len() == 8
        && slot
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase())
}

fn timestamp(id: &str) -> Option<i64> {
    let (time, tag) = id.split_once('-')?;
    (time.len() == 19
        && time.bytes().all(|v| v.is_ascii_digit())
        && matches!(tag, "manual" | "previous" | "play"))
    .then_some(())?;
    Some(time.parse::<i64>().ok()? / 1_000_000)
}

fn load(copies: &File, id: &str) -> Result<(Record, File)> {
    ensure!(timestamp(id).is_some(), "Choose a backup from the list.");
    let backup = require(copies, id)?;
    let file = tree::read_file(&backup, RECORD.as_ref())?;
    let meta = file.metadata()?;
    ensure!(meta.len() <= 4096, "Backup record is too large.");
    let record: Record = serde_json::from_reader(file.take(4097))?;
    ensure!(
        record.version == 1 && record.id == id && valid_slot(&record.slot),
        "This backup record is invalid."
    );
    Ok((record, require(&backup, SAVES)?))
}

fn catalog(support: &File, message: &'static str) -> Result<Catalog> {
    let mut slots = Vec::new();
    let mut copies = Vec::new();
    let mut incomplete = 0;
    if let Some(data) = directory(support, "data".as_ref())? {
        for name in names(&data)? {
            if let Some(slot) = name.to_str().filter(|s| valid_slot(s)) {
                let title = require(&data, slot)?;
                if directory(&title, SAVES.as_ref())?.is_some() {
                    slots.push(slot.to_owned());
                }
            }
        }
    }
    if let Some(root) = directory(support, COPIES.as_ref())? {
        for name in names(&root)?.into_iter().rev() {
            let Some(id) = name.to_str() else { continue };
            if id.starts_with(".pending-") {
                incomplete += 1;
                continue;
            }
            let Some(time) = timestamp(id) else { continue };
            let Ok((info, _)) = load(&root, id) else {
                incomplete += 1;
                continue;
            };
            copies.push(Item {
                id: info.id,
                slot: info.slot,
                time,
                previous: id.ends_with("-previous"),
                automatic: id.ends_with("-play"),
                files: info.contents.files,
                bytes: info.contents.bytes,
            });
        }
    }
    Ok(Catalog {
        slots,
        copies,
        message,
        incomplete,
    })
}

fn get_or_create(parent: &File, name: &str) -> Result<File> {
    match directory(parent, name.as_ref())? {
        Some(dir) => Ok(dir),
        None => create(parent, name.as_ref()),
    }
}

fn record(stage: &File, slot: &str, contents: Contents, tag: &str) -> Result<String> {
    let time = Utc::now()
        .timestamp_nanos_opt()
        .context("Check your Mac clock")?;
    let id = format!("{time:019}-{tag}");
    ensure!(timestamp(&id).is_some(), "Check your Mac clock.");
    let info = Record {
        version: 1,
        id: id.clone(),
        slot: slot.to_owned(),
        contents,
    };
    let mut file = tree::new_file(stage, RECORD.as_ref())?;
    file.write_all(&serde_json::to_vec(&info)?)?;
    file.sync_all()?;
    stage.sync_all()?;
    Ok(id)
}

fn check(source: &File, info: &Record) -> Result<()> {
    ensure!(
        scan(source, None, &info.slot)? == info.contents,
        "Backup verification failed. The files or folder names have changed."
    );
    Ok(())
}

fn copy(source: &File, stage: &File, slot: &str) -> Result<Contents> {
    let target = create(stage, SAVES.as_ref())?;
    let saved = scan(source, Some(&target), slot)?;
    ensure!(
        saved.files > 0,
        "There are no save files in this folder yet."
    );
    ensure!(
        scan(&target, None, slot)? == saved,
        "Could not verify the new copy."
    );
    ensure!(
        scan(source, None, slot)? == saved,
        "The source changed while copying."
    );
    Ok(saved)
}

enum Change<'a> {
    Backup { slot: &'a str, automatic: bool },
    Restore { id: &'a str },
}

fn change(dirs: &MacDirs, support: &File, request: Change<'_>) -> Result<&'static str> {
    let copies = get_or_create(support, COPIES)?;
    let temp = tempfile::Builder::new()
        .prefix(".pending-")
        .tempdir_in(folder(dirs))?;
    let name = temp.path().file_name().unwrap().to_owned();
    let stage = directory(&copies, &name)?.context("Cannot open the staging folder")?;
    let (id, message) = match request {
        Change::Backup { slot, automatic } => {
            ensure!(valid_slot(slot), "Choose an existing save folder.");
            let title = require(&require(support, "data")?, slot)?;
            let saved = copy(&require(&title, SAVES)?, &stage, slot)?;
            let id = record(
                &stage,
                slot,
                saved,
                if automatic { "play" } else { "manual" },
            )?;
            (
                id,
                "Backed up and verified all files in the selected save folder.",
            )
        }
        Change::Restore { id } => {
            let (info, source) = load(&copies, id)?;
            let saved = copy(&source, &stage, &info.slot)?;
            ensure!(
                saved == info.contents,
                "Backup verification failed. No saves were replaced."
            );
            let data = get_or_create(support, "data")?;
            let title = get_or_create(&data, &info.slot)?;
            if let Some(current) = directory(&title, SAVES.as_ref())? {
                let old = scan(&current, None, &info.slot)?;
                let id = record(&stage, &info.slot, old, "previous")?;
                ensure!(
                    directory(&copies, id.as_ref())?.is_none(),
                    "Backup name already exists."
                );
                // Stop automatic cleanup BEFORE swapping. If interrupted after
                // the single atomic exchange, the original directory survives
                // under .pending- with its own recovery record. No copy/delete
                // fallback on filesystems that cannot exchange directories.
                let pending = temp.keep();
                if let Err(error) =
                    renameat_with(&stage, SAVES, &title, SAVES, RenameFlags::EXCHANGE)
                {
                    let _ = std::fs::remove_dir_all(pending);
                    return Err(error).context(
                        "Cannot swap save folders on this volume. Original saves are unchanged",
                    );
                }
                title
                    .sync_all()
                    .context("Restored. The previous saves remain in a pending backup")?;
                stage
                    .sync_all()
                    .context("Restored. The previous saves remain in a pending backup")?;
                renameat_with(&copies, &name, &copies, id, RenameFlags::NOREPLACE)
                    .context("Restored. The previous saves remain in a pending backup")?;
                copies.sync_all()?;
                return Ok(
                    "Restored the verified copy. Your previous saves are in Before restore.",
                );
            }
            // A folder created concurrently must never be replaced.
            renameat_with(&stage, SAVES, &title, SAVES, RenameFlags::NOREPLACE)?;
            title.sync_all()?;
            return Ok("Restored the verified copy to its original save folder.");
        }
    };
    renameat_with(&copies, &name, &copies, id, RenameFlags::NOREPLACE)?;
    let _ = temp.keep();
    copies.sync_all()?;
    Ok(message)
}

pub(super) fn manage(dirs: &MacDirs, request: Request) -> Result<Catalog> {
    let _lock = profile_lock(dirs)?;
    ensure_outside_repo(&dirs.data)?;
    ensure_outside_repo(&folder(dirs))?;
    let support = tree::root(&dirs.support)?;
    let message = match request {
        Request::List => "",
        Request::Verify { id } => {
            let (info, source) = load(&require(&support, COPIES)?, &id)?;
            check(&source, &info)?;
            "Verified the backup. File names, sizes and contents match."
        }
        Request::Backup { slot } => change(
            dirs,
            &support,
            Change::Backup {
                slot: &slot,
                automatic: false,
            },
        )?,
        Request::Restore { id } => change(dirs, &support, Change::Restore { id: &id })?,
        Request::Delete { id } => {
            let copies = require(&support, COPIES)?;
            let _ = load(&copies, &id)?;
            tree::remove_all(&copies, std::ffi::OsStr::new(&id))?;
            "Deleted the backup copy. Your live saves are unchanged."
        }
    };
    catalog(&support, message)
}

/// A launch override is displayed separately so editing another setting
/// cannot silently write a one-time choice into the user's profile.
pub(super) fn backup_override() -> Option<bool> {
    match std::env::var("LARP_APPLE_BACKUP").ok()?.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Protection {
    pub created: usize,
    pub reused: usize,
}

fn matches_saved(support: &File, item: &Item, contents: &Contents) -> Result<bool> {
    let (record, source) = load(&require(support, COPIES)?, &item.id)?;
    if record.slot != item.slot || record.contents != *contents {
        return Ok(false);
    }
    check(&source, &record)?;
    Ok(true)
}

/// The caller keeps the same profile lock from before this check until
/// Wine exits. No new user data is written on a first launch. Keep each
/// successful copy if another folder cannot be protected.
pub(super) fn before_play(dirs: &MacDirs, _lock: &ProfileLock) -> Result<Protection> {
    ensure_outside_repo(&dirs.data)?;
    ensure_outside_repo(&folder(dirs))?;
    let support = tree::root(&dirs.support)?;
    let mut result = Protection::default();
    let catalog = catalog(&support, "")?;
    for slot in &catalog.slots {
        let title = require(&require(&support, "data")?, slot)?;
        let from = require(&title, SAVES)?;
        let current = scan(&from, None, slot)?;
        if current.files == 0 {
            continue;
        }
        // Newest per slot. Never reuse from record metadata alone, even
        // if lengths match. Preserve an unreadable copy for recovery.
        if let Some(item) = catalog.copies.iter().find(|item| item.slot == *slot)
            && matches_saved(&support, item, &current).unwrap_or(false)
        {
            ensure!(
                scan(&require(&title, SAVES)?, None, slot)? == current,
                "Saves changed during verification. Close other writers and retry."
            );
            result.reused += 1;
        } else {
            change(
                dirs,
                &support,
                Change::Backup {
                    slot,
                    automatic: true,
                },
            )?;
            result.created += 1;
        }
    }
    Ok(result)
}
