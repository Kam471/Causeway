//! A baseline Intel helper lives inside a signed Apple Silicon app. Only a
//! direct user action may run it, since macOS can offer to install Rosetta.
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Outcome {
    pub passed: bool,
    pub summary: String,
}

struct Helper {
    app: PathBuf,
    tool: PathBuf,
}

fn locate(exe: &Path) -> Option<Helper> {
    let bin = exe.parent()?;
    let contents = bin.parent()?;
    let app = contents.parent()?;
    if bin.file_name()? != "MacOS"
        || contents.file_name()? != "Contents"
        || app.extension()? != "app"
    {
        return None;
    }
    let helpers = contents.join("Helpers");
    if !helpers.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let tool = helpers.join("causeway-rosetta");
    let meta = tool.symlink_metadata().ok()?;
    (meta.is_file() && meta.permissions().mode() & 0o111 != 0).then(|| Helper {
        app: app.to_owned(),
        tool,
    })
}

pub(super) fn available() -> bool {
    std::env::current_exe().is_ok_and(|exe| locate(&exe).is_some())
}

fn classify(status: Option<i32>, stdout: &str, stderr: &str) -> Result<Outcome> {
    let confirmed = stdout
        .lines()
        .any(|line| line == "Rosetta: translated x86_64 process confirmed.");
    if !confirmed {
        bail!("Rosetta did not confirm translation. Check the installation and try again.");
    }
    if status == Some(0)
        && stdout
            .lines()
            .any(|line| line == "CPU: x86-64-v3 arithmetic matched.")
    {
        return Ok(Outcome {
            passed: true,
            summary:
                "Rosetta ran the x64 arithmetic correctly. Check CPU and threads in Wine next."
                    .into(),
        });
    }
    if status == Some(2) {
        if stderr
            .lines()
            .any(|line| line == "Rosetta: isolated vector check did not pass.")
        {
            return Ok(Outcome {
                passed: false,
                summary: "Rosetta advertised the instructions, but its separate vector check failed. Verify macOS and Rosetta before starting the guest.".into(),
            });
        }
        let missing = stderr
            .lines()
            .find_map(|s| s.strip_prefix("CPU: x86-64-v3 features missing: "))
            .context("The Rosetta helper did not list the missing features.")?;
        ensure!(
            missing.len() <= 64
                && missing.split(", ").all(|s| matches!(
                    s,
                    "avx2" | "bmi1" | "bmi2" | "fma" | "f16c" | "lzcnt" | "popcnt" | "movbe"
                )),
            "Unexpected CPU feature report."
        );
        return Ok(Outcome {
            passed: false,
            summary: format!(
                "Rosetta started but did not expose {}. The x64 guest requires these features. Native Metal checks remain available.",
                missing.to_ascii_uppercase()
            ),
        });
    }
    bail!(
        "Rosetta could not complete the x64 arithmetic test. Check macOS and Rosetta before testing Wine."
    )
}

pub(super) fn signature(app: &Path) -> Result<()> {
    let signature = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(app)
        .stdin(Stdio::null())
        .output()
        .context("Cannot verify the app signature")?;
    ensure!(
        signature.status.success(),
        "The app signature check failed. Use a freshly built copy."
    );
    Ok(())
}

pub(super) fn run() -> Result<Outcome> {
    let helper = locate(&std::env::current_exe()?)
        .context("This app was built without the Rosetta test.")?;
    // Check the enclosing seal too. Verifying a stand-alone ad hoc
    // signature alone cannot establish that the two files go together.
    signature(&helper.app)?;
    let output = Command::new(helper.tool)
        .env_clear()
        .env("ROSETTA_ADVERTISE_AVX", "1")
        .stdin(Stdio::null())
        .output()
        .context("macOS could not start the Intel helper. Check that Rosetta is installed")?;
    classify(
        output.status.code(),
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn only_the_embedded_executable_is_eligible() {
        let dir = tempfile::tempdir().unwrap();
        let contents = dir.path().join("Test App.app/Contents");
        let exe = contents.join("MacOS/causeway");
        let helpers = contents.join("Helpers");
        let path = helpers.join("causeway-rosetta");
        fs::create_dir_all(&helpers).unwrap();
        assert!(locate(&exe).is_none());
        fs::write(&path, "fixture").unwrap();
        assert!(locate(&exe).is_none());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(locate(&exe).unwrap().tool, path);
        assert!(locate(&contents.join("elsewhere/causeway")).is_none());
        let other = dir.path().join("external");
        fs::rename(&path, &other).unwrap();
        symlink(&other, &path).unwrap();
        assert!(locate(&exe).is_none());
        fs::remove_file(&path).unwrap();
        fs::rename(&other, &path).unwrap();
        fs::rename(&helpers, &other).unwrap();
        symlink(&other, &helpers).unwrap();
        assert!(locate(&exe).is_none());
    }

    #[test]
    fn translation_and_correct_math_are_separate_requirements() {
        let translated = "Rosetta: translated x86_64 process confirmed.\n";
        let math = "CPU: x86-64-v3 arithmetic matched.\n";
        let output = format!("{translated}{math}");
        assert!(classify(Some(0), &output, "").unwrap().passed);
        let isolated = classify(
            Some(2),
            translated,
            "Rosetta: isolated vector check did not pass.",
        )
        .unwrap();
        assert!(!isolated.passed && isolated.summary.contains("separate vector check"));
        assert!(classify(Some(0), translated, "").is_err());
        assert!(classify(Some(0), math, "").is_err());
        assert!(classify(None, &output, "").is_err());
        assert!(classify(Some(1), &output, "").is_err());
        let result = classify(
            Some(2),
            translated,
            "CPU: x86-64-v3 features missing: avx2, fma, f16c",
        )
        .unwrap();
        assert!(!result.passed && result.summary.contains("AVX2, FMA, F16C"));
        assert!(
            classify(
                Some(2),
                translated,
                "CPU: x86-64-v3 features missing: private path"
            )
            .is_err()
        );
    }
}
