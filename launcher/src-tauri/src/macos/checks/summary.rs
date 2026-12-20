//! Import one small, user-selected JSON report. The webview never supplies
//! a filesystem path. The shared comparison module applies the display
//! allowlist again, including for this app's last saved summary.
use anyhow::{Result, ensure};
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const MAX_BYTES: u64 = 128 * 1024;

pub(in crate::macos) fn read(path: &Path) -> Result<String> {
    ensure!(
        path.symlink_metadata()?.is_file(),
        "Expected a regular summary."
    );
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && (1..=MAX_BYTES).contains(&meta.len()),
        "Expected a small summary."
    );
    let mut json = String::new();
    let size = file.take(MAX_BYTES + 1).read_to_string(&mut json)?;
    ensure!(
        size as u64 == meta.len(),
        "Summary size changed during the read."
    );
    let check: serde_json::Value = serde_json::from_str(&json)?;
    let steps = check["steps"].as_object();
    let stopped =
        check["source"] == "launcher" && check["cancelled"] == true && check["ok"] == false;
    ensure!(
        steps.is_some_and(|s| s.is_empty() && stopped
            || matches!(
                s.get("App signature").and_then(|x| x.as_str()),
                Some("pass" | "fail")
            )),
        "Expected a Causeway summary."
    );
    Ok(json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn accept_a_failed_or_stopped_run_and_reject_unrelated_large_or_linked_inputs() {
        let sandbox = tempfile::tempdir().unwrap();
        let path = sandbox.path().join("summary.json");
        let link = sandbox.path().join("alias.json");
        symlink(&path, &link).unwrap();
        for json in [
            r#"{"steps":{"App signature":"pass"}}"#,
            r#"{"steps":{"App signature":"fail"}}"#,
            r#"{"steps":{},"source":"launcher","cancelled":true,"ok":false}"#,
        ] {
            fs::write(&path, json).unwrap();
            assert_eq!(read(&path).unwrap(), json);
            assert!(read(&link).is_err());
        }
        assert!(read(sandbox.path()).is_err());
        for json in [
            "",
            "[",
            "{}",
            r#"{"steps":{"App signature":"other"}}"#,
            r#"{"steps":[]}"#,
        ] {
            fs::write(&path, json).unwrap();
            assert!(read(&path).is_err());
        }
        let mut raw = br#"{"steps":{"App signature":"pass"}}"#.to_vec();
        raw.resize(MAX_BYTES as usize, b' ');
        fs::write(&path, &raw).unwrap();
        assert!(read(&path).is_ok());
        raw.push(b' ');
        fs::write(&path, &raw).unwrap();
        assert!(read(&path).is_err());
    }
}
