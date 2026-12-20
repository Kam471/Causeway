//! Edit only a regular, existing settings file in a guest data slot.
//! Keep both generations on disk even if interrupted during an exchange.
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;

use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use rustix::fs::{RenameFlags, renameat_with};
use sha2::{Digest, Sha256};

use super::super::tree;

const NAME: &str = "settings.ini";
const LIMIT: usize = 512 * 1024;
pub(super) const STALE: &str =
    "The file or Mac settings changed. Close the editor and review the latest choices.";

#[derive(PartialEq)]
pub(super) struct Document {
    pub text: String,
    identity: (u64, u64),
}

impl Document {
    fn read(folder: &File, name: &str) -> Result<Self> {
        let file = tree::read_file(folder, name.as_ref())
            .context("Use a regular settings file without links.")?;
        let info = file.metadata()?;
        ensure!(info.nlink() == 1, "Cannot edit a linked settings file.");
        ensure!(info.len() <= LIMIT as u64, "Settings exceed 512 KiB.");
        let mut text = String::new();
        file.take(LIMIT as u64 + 1)
            .read_to_string(&mut text)
            .context("Expected a UTF-8 settings file.")?;
        ensure!(
            text.len() <= LIMIT && !text.contains('\0'),
            "Invalid settings file."
        );
        Ok(Self {
            text,
            identity: (info.dev(), info.ino()),
        })
    }

    pub(super) fn current(folder: &File) -> Result<Self> {
        Self::read(folder, NAME)
    }

    // A revision covers the slot, file replacement and contents. For an
    // editor window, also bind the visible Mac launcher overrides.
    pub(super) fn revision(&self, slot: &str, choices: &[u8]) -> String {
        let mut digest = Sha256::new();
        digest.update(slot);
        digest.update(self.identity.0.to_le_bytes());
        digest.update(self.identity.1.to_le_bytes());
        digest.update((choices.len() as u64).to_le_bytes());
        digest.update(choices);
        digest.update(self.text.as_bytes());
        format!("{:x}", digest.finalize())
    }
}

pub(super) struct Backup {
    name: String,
    revision: String,
}

impl Backup {
    pub(super) fn read(&self, folder: &File, slot: &str) -> Result<String> {
        let doc = Document::read(folder, &self.name)?;
        ensure!(
            doc.revision(slot, &[]) == self.revision,
            "The backup has changed. Undo cancelled."
        );
        Ok(doc.text)
    }
}

/// Write one candidate in the same directory as the original. Check both
/// sides of the swap. A concurrent writer cannot be overwritten by rename.
pub(super) fn replace(
    folder: &File,
    slot: &str,
    original: &Document,
    next: &str,
) -> Result<(Document, Backup)> {
    ensure!(next.len() <= LIMIT, "Edited settings exceed 512 KiB.");
    ensure!(next != original.text, "No settings changed.");
    ensure!(Document::current(folder)? == *original, STALE);
    let stamp = Utc::now().format("%Y%m%d-%H%M%S-%9f").to_string();
    let pending = format!(".settings-{stamp}.pending");
    let name = format!("settings.ini.causeway-{stamp}.bak");
    let mut stage = tree::new_file(folder, pending.as_ref())?;
    stage.write_all(next.as_bytes())?;
    stage.sync_all()?;
    folder.sync_all()?;
    let candidate = Document::read(folder, &pending)?;
    let meta = stage.metadata()?;
    ensure!(
        candidate.identity == (meta.dev(), meta.ino()) && candidate.text == next,
        STALE
    );
    ensure!(Document::current(folder)? == *original, STALE);
    exchange(folder, original, &candidate, &pending, &name)?;
    Ok((
        candidate,
        Backup {
            name,
            revision: original.revision(slot, &[]),
        },
    ))
}

fn exchange(
    folder: &File,
    original: &Document,
    candidate: &Document,
    pending: &str,
    name: &str,
) -> Result<()> {
    renameat_with(folder, pending, folder, NAME, RenameFlags::EXCHANGE)
        .context("This volume could not exchange the settings files. The original is unchanged.")?;
    // From this point the pending name can contain the only copy of the
    // old settings. Never auto-delete it, even when verification fails.
    let prior = Document::read(folder, pending)
        .context("The original is in a pending copy. Check the data folder.")?;
    ensure!(
        Document::current(folder)? == *candidate,
        "A second writer changed the settings. Check the pending copy in the data folder."
    );
    if prior != *original {
        renameat_with(folder, pending, folder, NAME, RenameFlags::EXCHANGE).context(
            "The file changed during the exchange. Check the pending copy in the data folder.",
        )?;
        folder.sync_all()?;
        bail!(STALE)
    }
    renameat_with(folder, pending, folder, name, RenameFlags::NOREPLACE)
        .context("Settings saved. The previous file remains in a pending copy.")?;
    folder
        .sync_all()
        .context("Settings saved. Could not sync the backup folder.")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn an_edit_between_the_final_check_and_exchange_is_restored() {
        let home = tempfile::tempdir().unwrap();
        let folder = tree::root(home.path()).unwrap();
        let file = home.path().join(NAME);
        let staged = home.path().join("staged");
        fs::write(&file, "before").unwrap();
        fs::write(&staged, "candidate").unwrap();
        let before = Document::current(&folder).unwrap();
        let new = Document::read(&folder, "staged").unwrap();
        fs::write(&file, "external writer").unwrap();
        assert!(exchange(&folder, &before, &new, "staged", "backup").is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "external writer");
        assert_eq!(fs::read_to_string(staged).unwrap(), "candidate");
        assert!(!home.path().join("backup").exists());
    }

    #[test]
    fn a_backup_name_collision_keeps_both_generations_and_the_unrelated_file() {
        let home = tempfile::tempdir().unwrap();
        let folder = tree::root(home.path()).unwrap();
        for (name, value) in [
            (NAME, "before"),
            ("staged", "candidate"),
            ("backup", "other"),
        ] {
            fs::write(home.path().join(name), value).unwrap();
        }
        let before = Document::current(&folder).unwrap();
        let new = Document::read(&folder, "staged").unwrap();
        let error = exchange(&folder, &before, &new, "staged", "backup").unwrap_err();
        assert!(error.to_string().contains("pending"));
        assert_eq!(Document::current(&folder).unwrap().text, "candidate");
        assert_eq!(Document::read(&folder, "staged").unwrap().text, "before");
        assert_eq!(Document::read(&folder, "backup").unwrap().text, "other");
    }
}
