//! The launcher's only network code: plain https GETs for the self-update check and the add-on
//! downloads. No user data goes out: no cookies, no query strings of ours, a fixed user agent.

use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

pub const USER_AGENT: &str = "causeway-launcher";

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(USER_AGENT)
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .redirects(5)
        .https_only(true)
        .build()
}

/// A small json answer (the release list). At most 4 MB is read.
pub fn get_json(url: &str) -> Result<serde_json::Value> {
    let resp = agent()
        .get(url)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(403 | 429, _) => anyhow::anyhow!("GitHub says too many checks, try again in an hour"),
            ureq::Error::Status(404, _) => anyhow::anyhow!("No release found"),
            ureq::Error::Status(code, _) => anyhow::anyhow!("The server answered {code}"),
            ureq::Error::Transport(t) => anyhow::anyhow!("No connection: {t}"),
        })?;
    let mut body = Vec::new();
    resp.into_reader().take(4 << 20).read_to_end(&mut body).context("Reading the answer")?;
    serde_json::from_slice(&body).context("The answer is not JSON")
}

/// A bounded https GET held in memory (the MFG Unlocker ZIP, at most 64 MiB). No
/// cookies, query strings or user data; same fixed agent as the other downloads.
pub fn get_bytes(url: &str, max: usize) -> Result<Vec<u8>> {
    let resp = agent().get(url).call().map_err(|e| match e {
        ureq::Error::Status(403 | 429, _) => anyhow::anyhow!("GitHub says too many checks, try again in an hour"),
        ureq::Error::Status(404, _) => anyhow::anyhow!("No file found at that address"),
        ureq::Error::Status(code, _) => anyhow::anyhow!("The download server answered {code}"),
        ureq::Error::Transport(t) => anyhow::anyhow!("No connection: {t}"),
    })?;
    if let Some(total) = resp.header("Content-Length").and_then(|v| v.parse::<u64>().ok())
        && total > max as u64
    {
        bail!("The download is bigger than expected ({total} bytes)");
    }
    let mut body = Vec::new();
    resp.into_reader()
        .take(max as u64 + 1)
        .read_to_end(&mut body)
        .context("Reading the download")?;
    if body.len() > max {
        bail!("The download is bigger than expected");
    }
    Ok(body)
}

/// Downloads `url` to `dest` through `dest.part`, calling `progress(done, total)` now and then.
/// `max` caps the size; `cancel` is asked between chunks. Returns the sha256 (hex, lowercase).
pub fn download(
    url: &str,
    dest: &Path,
    max: u64,
    mut progress: impl FnMut(u64, u64),
    cancel: impl Fn() -> bool,
) -> Result<String> {
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).with_context(|| format!("Making {}", dir.display()))?;
    }
    let resp = agent().get(url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => anyhow::anyhow!("The download server answered {code}"),
        ureq::Error::Transport(t) => anyhow::anyhow!("No connection: {t}"),
    })?;
    let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    if total > max {
        bail!("The file is bigger than expected ({total} bytes)");
    }
    let part = dest.with_extension("part");
    let result = (|| -> Result<String> {
        let mut out = fs::File::create(&part).with_context(|| format!("Writing {}", part.display()))?;
        let mut reader = resp.into_reader();
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut done = 0u64;
        let mut last = 0u64;
        loop {
            if cancel() {
                bail!("Stopped");
            }
            let n = reader.read(&mut buf).context("The download broke off")?;
            if n == 0 {
                break;
            }
            done += n as u64;
            if done > max {
                bail!("The file is bigger than expected");
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).context("Writing the download")?;
            if done - last >= 512 * 1024 {
                last = done;
                progress(done, total);
            }
        }
        out.flush()?;
        progress(done, total.max(done));
        Ok(hex(&hash.finalize()))
    })();
    match result {
        Ok(sum) => {
            let _ = fs::remove_file(dest);
            fs::rename(&part, dest).with_context(|| format!("Moving {}", dest.display()))?;
            Ok(sum)
        }
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// sha256 of a file, hex lowercase; `cancel` is asked between chunks, `progress` gets bytes read.
pub fn sha256_file(path: &Path, mut progress: impl FnMut(u64), cancel: &dyn Fn() -> bool) -> Result<String> {
    let mut f = fs::File::open(path).with_context(|| format!("Opening {}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel() {
            bail!("Stopped");
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        progress(n as u64);
    }
    Ok(hex(&h.finalize()))
}

/// Ok when `actual` is the pinned `expected` sha256. An empty pin is never a match: nothing is
/// installed without a verified hash.
pub fn verify_sha256(expected: &str, actual: &str) -> Result<()> {
    let want = expected.trim().to_ascii_lowercase();
    if want.is_empty() {
        bail!("Waiting for a verified hash");
    }
    if want.len() != 64 || !want.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("The pinned hash is not a SHA256");
    }
    if want != actual.trim().to_ascii_lowercase() {
        bail!("The download does not match its hash, so it was not used");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_verification() {
        let path = std::env::temp_dir().join(format!("causeway-net-test-{}.bin", std::process::id()));
        fs::write(&path, b"abc").unwrap();
        let sum = sha256_file(&path, |_| {}, &|| false).unwrap();
        let _ = fs::remove_file(&path);
        // the sha256 of "abc" (FIPS 180-2 test vector)
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sum, abc);
        assert!(verify_sha256(abc, &sum).is_ok());
        assert!(verify_sha256(&abc.to_uppercase(), &sum).is_ok());
        let wrong = verify_sha256(&"0".repeat(64), &sum).unwrap_err().to_string();
        assert!(wrong.contains("does not match"), "{wrong}");
        assert!(verify_sha256("abc", &sum).is_err());
    }

    #[test]
    fn empty_hash_is_refused() {
        let e = verify_sha256("", "anything").unwrap_err().to_string();
        assert_eq!(e, "Waiting for a verified hash");
        assert!(verify_sha256("   ", "").is_err());
    }
}
