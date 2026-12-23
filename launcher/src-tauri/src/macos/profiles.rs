//! Local named configurations. Each command works on the latest files
//! under the same lock that protects Wine and the active Mac profile.
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;

use anyhow::{Context, Result, ensure};
use larp_core::{config::MacDirs, ensure_outside_repo};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::config::{Options, Profile};
use super::{Desktop, Overview, session};

const FILE: &str = "macos-profiles.json";
const MAX_BYTES: u64 = 128 * 1024;
const MAX_ENTRIES: usize = 24;
const BUNDLE_FORMAT: &str = "causeway-macos-profiles";
const BUNDLE_VERSION: u32 = 1;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    options: Options,
}

#[derive(Serialize)]
pub(super) struct Catalog {
    revision: String,
    entries: Vec<Entry>,
    overview: Overview,
}

#[derive(Serialize)]
pub(super) struct Exported {
    pub saved: bool,
    pub count: usize,
}

#[derive(Serialize)]
pub(super) struct Imported {
    pub catalog: Catalog,
    pub added: usize,
    pub skipped: usize,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    format: String,
    version: u32,
    profiles: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Request {
    List,
    Change { expected: String, operation: Edit },
}

// Never accept paths, option values, or indices from the profile editor.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Edit {
    Save { name: String },
    Apply { name: String },
    Replace { name: String },
    Rename { name: String, to: String },
    Duplicate { name: String, to: String },
    Delete { name: String },
}

pub(super) fn enabled() -> bool {
    larp_core::switch_on("LARP_APPLE_HOME") && larp_core::switch_on("LARP_APPLE_PROFILES")
}

// A named configuration cannot authorize loading DLLs after a package
// change, disable a backup or point at a different Wine installation.
fn snapshot(options: &Options) -> Options {
    Options {
        upscaler: Default::default(),
        backup_before_play: false,
        ..options.clone()
    }
}

fn validate(entries: &[Entry]) -> Result<()> {
    ensure!(
        entries.len() <= MAX_ENTRIES,
        "Keep up to {MAX_ENTRIES} profiles on this Mac."
    );
    let mut names = std::collections::HashSet::new();
    for entry in entries {
        let name = &entry.name;
        ensure!(
            !name.is_empty()
                && name.trim() == name
                && name.encode_utf16().count() <= 32
                && !name.chars().any(|c| c.is_control()
                    || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')),
            "Use a profile name of 1 to 32 characters without line breaks or outer spaces."
        );
        ensure!(
            names.insert(name.to_lowercase()),
            "A profile already has that name."
        );
        entry.options.validate()?;
        ensure!(
            entry.options == snapshot(&entry.options),
            "A profile contains a protected setting."
        );
    }
    Ok(())
}

fn load(dirs: &MacDirs) -> Result<Vec<Entry>> {
    let path = dirs.support.join(FILE);
    ensure_outside_repo(&path)?;
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        other => other.context("Cannot open macos-profiles.json.")?,
    };
    ensure!(
        file.metadata()?.is_file(),
        "Expected a regular profiles file."
    );
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "Named profiles exceed 128 KiB."
    );
    let entries: Vec<Entry> = serde_json::from_slice(&bytes)
        .context("Cannot read macos-profiles.json. Check the file in your settings folder.")?;
    validate(&entries)?;
    Ok(entries)
}

fn store(dirs: &MacDirs, entries: &[Entry]) -> Result<()> {
    validate(entries)?;
    let bytes = serde_json::to_vec_pretty(entries)?;
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "Named profiles would exceed 128 KiB."
    );
    ensure_outside_repo(&dirs.support)?;
    let mut file = tempfile::NamedTempFile::new_in(&dirs.support)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist(dirs.support.join(FILE))?;
    Ok(())
}

pub(super) fn export_file_name() -> String {
    format!(
        "causeway-profiles-{}.json",
        chrono::Utc::now().format("%Y%m%d-%H%M%S")
    )
}

fn bundle(entries: &[Entry]) -> Result<Vec<u8>> {
    validate(entries)?;
    ensure!(
        !entries.is_empty(),
        "Save at least one profile before exporting."
    );
    let mut bytes = serde_json::to_vec_pretty(&Bundle {
        format: BUNDLE_FORMAT.to_owned(),
        version: BUNDLE_VERSION,
        profiles: entries.to_vec(),
    })?;
    bytes.push(b'\n');
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "This profile export would exceed 128 KiB."
    );
    Ok(bytes)
}

fn parse_bundle(bytes: &[u8]) -> Result<Vec<Entry>> {
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "Profile exports must be 128 KiB or smaller."
    );
    let bundle: Bundle = serde_json::from_slice(bytes)
        .context("This file is not a Causeway profile export.")?;
    ensure!(
        bundle.format == BUNDLE_FORMAT,
        "This file is not a Causeway profile export."
    );
    ensure!(
        bundle.version == BUNDLE_VERSION,
        "This profile export needs a different Causeway version."
    );
    ensure!(
        !bundle.profiles.is_empty(),
        "This profile export has no profiles."
    );
    validate(&bundle.profiles)?;
    Ok(bundle.profiles)
}

fn merge(existing: &[Entry], incoming: Vec<Entry>) -> Result<(Vec<Entry>, usize, usize)> {
    validate(&incoming)?;
    let mut entries = existing.to_vec();
    let mut added = 0;
    let mut skipped = 0;
    for entry in incoming {
        let found = entries
            .iter()
            .position(|known| known.name.to_lowercase() == entry.name.to_lowercase());
        match found {
            Some(i) if entries[i].name == entry.name && entries[i].options == entry.options => {
                skipped += 1;
            }
            Some(_) => anyhow::bail!(
                "A profile named \"{}\" already exists. Rename or delete it first, or remove it from the export.",
                entry.name
            ),
            None => {
                entries.push(entry);
                added += 1;
            }
        }
    }
    ensure!(
        entries.len() <= MAX_ENTRIES,
        "Keep up to {MAX_ENTRIES} profiles on this Mac. Delete some before importing."
    );
    validate(&entries)?;
    Ok((entries, added, skipped))
}

pub(super) fn read_export(path: &std::path::Path) -> Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .context("Cannot open the selected profile export.")?;
    ensure!(
        file.metadata()?.is_file(),
        "Choose a regular profile export file."
    );
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "Profile exports must be 128 KiB or smaller."
    );
    Ok(bytes)
}

impl Desktop {
    pub(super) fn export_profiles(&self) -> Result<(String, usize)> {
        ensure!(enabled(), "Named profiles are turned off.");
        let entries = load(&self.dirs)?;
        let count = entries.len();
        let bytes = bundle(&entries)?;
        let text = String::from_utf8(bytes).context("Could not encode the profile export.")?;
        Ok((text, count))
    }

    pub(super) fn import_profiles(&self, expected: &str, bytes: &[u8]) -> Result<Imported> {
        ensure!(enabled(), "Named profiles are turned off.");
        let _session = self.idle()?;
        let dirs = &self.dirs;
        let _guard = session::profile_lock(dirs)?;
        let profile = Profile::load(dirs)?;
        let entries = load(dirs)?;
        ensure!(
            expected == revision(&profile, &entries)?,
            "The setup or profiles changed. Reload Profiles and review the changes again."
        );
        let incoming = parse_bundle(bytes)?;
        let (merged, added, skipped) = merge(&entries, incoming)?;
        if added > 0 {
            store(dirs, &merged)?;
        }
        Ok(Imported {
            catalog: Catalog {
                revision: revision(&profile, &merged)?,
                entries: merged,
                overview: self.overview()?,
            },
            added,
            skipped,
        })
    }
}

pub(super) fn matching(dirs: &MacDirs, options: &Options) -> Option<String> {
    // A damaged optional catalog should never block access to the rest
    // of the launcher. Opening Profiles reports the specific read error.
    if !enabled() {
        return None;
    }
    let selected = snapshot(options);
    load(dirs)
        .ok()?
        .into_iter()
        .find(|entry| entry.options == selected)
        .map(|entry| entry.name)
}

fn revision(profile: &Profile, entries: &[Entry]) -> Result<String> {
    let state = serde_json::to_vec(&(profile, entries))?;
    Ok(format!("{:x}", Sha256::digest(state)))
}

fn find(entries: &[Entry], name: &str) -> Result<usize> {
    entries
        .iter()
        .position(|p| p.name == name)
        .context("The profile is no longer available.")
}

fn select(profile: &mut Profile, entries: &[Entry], name: &str) -> Result<()> {
    let i = find(entries, name)?;
    profile.options = Options {
        upscaler: profile.options.upscaler,
        backup_before_play: profile.options.backup_before_play,
        ..entries[i].options.clone()
    };
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Trial {
    name: String,
    expected: String,
}

impl Trial {
    pub(super) fn prepare(self, dirs: &MacDirs, profile: &mut Profile) -> Result<()> {
        ensure!(enabled(), "Named profiles are turned off.");
        let entries = load(dirs)?;
        ensure!(
            self.expected == revision(profile, &entries)?,
            "The setup or profiles changed. Reload Profiles before trying this configuration."
        );
        select(profile, &entries, &self.name)
    }
}

impl Desktop {
    pub(super) fn profiles(&self, request: Request) -> Result<Catalog> {
        ensure!(enabled(), "Named profiles are turned off.");
        let _session = self.idle()?;
        let dirs = &self.dirs;
        let _guard = session::profile_lock(dirs)?;
        let mut profile = Profile::load(dirs)?;
        let mut entries = load(dirs)?;
        if let Request::Change {
            expected,
            operation,
        } = request
        {
            ensure!(
                expected == revision(&profile, &entries)?,
                "The setup or profiles changed. Reload Profiles and review the changes again."
            );
            let apply = matches!(operation, Edit::Apply { .. });
            match operation {
                Edit::Save { name } => entries.push(Entry {
                    name,
                    options: snapshot(&profile.options),
                }),
                Edit::Apply { name } => select(&mut profile, &entries, &name)?,
                Edit::Replace { name } => {
                    let i = find(&entries, &name)?;
                    entries[i].options = snapshot(&profile.options);
                }
                Edit::Rename { name, to } => {
                    let i = find(&entries, &name)?;
                    entries[i].name = to;
                }
                Edit::Duplicate { name, to } => {
                    let i = find(&entries, &name)?;
                    entries.push(Entry {
                        name: to,
                        options: entries[i].options.clone(),
                    });
                }
                Edit::Delete { name } => {
                    let i = find(&entries, &name)?;
                    entries.remove(i);
                }
            }
            if apply {
                profile.save(dirs)?
            } else {
                store(dirs, &entries)?
            }
        }
        Ok(Catalog {
            revision: revision(&profile, &entries)?,
            entries,
            overview: self.overview()?,
        })
    }
}

#[cfg(test)]
mod tests;
