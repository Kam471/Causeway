//! Save a small, user-edited settings file. Keep the original until the
//! new contents are durable and the caller has rechecked the input.
use anyhow::{Context, Result};
use std::{fs, io::Write, path::Path};

pub fn publish(path: &Path, text: &str, verify: impl FnOnce() -> Result<()>) -> Result<()> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let tmp = path.with_extension(format!("causeway-{}-{nonce}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp).context("Could not stage the settings file")?;
    let result = (|| -> Result<()> {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        if fs::read(&tmp)? != text.as_bytes() {
            anyhow::bail!("The staged settings did not match. Your file is unchanged.");
        }
        verify()?;
        fs::rename(&tmp, path).context("Could not replace the settings file")
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
