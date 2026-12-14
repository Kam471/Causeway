//! Desktop Quick Play shortcut: "Causeway Quick Play.lnk" on the real Desktop.
//! A pragmatic port of VODKA's shortcut.rs and platform/windows/shortcut.rs: PowerShell and
//! WScript.Shell write and inspect the .lnk instead of IShellLinkW. Paths go through environment
//! variables, never into the script text, so quotes and apostrophes cannot inject code.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Serialize;

use crate::{Reply, reply};

pub(crate) const ARG: &str = "--play";
pub(crate) const NAME: &str = "Causeway Quick Play.lnk";
const DESCRIPTION: &str = "Causeway Quick Play";
const TARGET_ENV: &str = "CAUSEWAY_QP_TARGET";
const LNK_ENV: &str = "CAUSEWAY_QP_LNK";
#[cfg_attr(not(windows), allow(dead_code))]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Created,
    Updated,
    Removed,
    Absent,
}

impl Outcome {
    fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "created" => Some(Self::Created),
            "updated" => Some(Self::Updated),
            "removed" => Some(Self::Removed),
            "absent" => Some(Self::Absent),
            _ => None,
        }
    }
}

/// Adds the desktop shortcut, or reports Updated when this launcher's shortcut is already there.
#[tauri::command(async)]
pub fn create_desktop_shortcut() -> Reply<Outcome> {
    reply(change(false))
}

/// Removes this launcher's desktop shortcut; Absent when there is none.
#[tauri::command(async)]
pub fn remove_desktop_shortcut() -> Reply<Outcome> {
    reply(change(true))
}

fn change(remove: bool) -> Result<Outcome> {
    let exe = std::env::current_exe().context("Could not locate the launcher exe")?;
    ensure!(exe.is_absolute() && exe.is_file(), "Could not locate the launcher exe.");
    let desktop = desktop_dir()?;
    apply(&desktop, &exe, remove)
}

/// Creates, keeps or removes the shortcut in `desktop`. The exe path is the identity: only a
/// shortcut that targets this exe with `--play` and the launcher's own properties counts as ours.
fn apply(desktop: &Path, exe: &Path, remove: bool) -> Result<Outcome> {
    ensure!(desktop.is_dir(), "The desktop folder does not exist: {}", desktop.display());
    ensure!(exe.is_absolute() && exe.is_file(), "Could not locate the launcher exe.");
    let lnk = shortcut_path(desktop);
    let script = if remove { script_remove() } else { script_create() };
    let out = powershell(&script)
        .env(TARGET_ENV, &exe)
        .env(LNK_ENV, &lnk)
        .output()
        .context("Could not start PowerShell for the desktop shortcut")?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let token = stdout.trim().trim_start_matches('﻿').trim().to_ascii_lowercase();
    let outcome = if let Some(outcome) = Outcome::parse(&token) {
        ensure!(out.status.success(), "The shortcut script reported {token} but did not exit cleanly.");
        outcome
    } else if let Some(message) = refusal(&token, &lnk) {
        return Err(anyhow!(message));
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let detail = stderr.trim().trim_start_matches('﻿').trim();
        if detail.is_empty() {
            bail!("Could not change the desktop shortcut (PowerShell exited with {}).", out.status);
        }
        bail!("Could not change the desktop shortcut: {detail}");
    };
    verify_after(remove, outcome, &lnk)
}

/// The real Desktop folder, including a OneDrive-redirected one.
fn desktop_dir() -> Result<PathBuf> {
    let out = powershell(DESKTOP_SCRIPT)
        .output()
        .context("Could not start PowerShell to find the desktop folder")?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    ensure!(
        out.status.success(),
        "Could not find the desktop folder: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    let text = stdout
        .lines()
        .map(|line| line.trim().trim_start_matches('﻿').trim())
        .find(|line| !line.is_empty())
        .unwrap_or("");
    ensure!(!text.is_empty(), "Could not find the desktop folder.");
    let path = PathBuf::from(text);
    ensure!(path.is_dir(), "The desktop folder does not exist: {}", path.display());
    Ok(path)
}

fn shortcut_path(desktop: &Path) -> PathBuf {
    desktop.join(NAME)
}

/// A refusal token from the script in plain words, with the path from Rust rather than PowerShell.
fn refusal(token: &str, lnk: &Path) -> Option<String> {
    match token {
        "err:customized" => Some(format!(
            "The desktop shortcut \"{}\" was customized. Rename or remove it first.",
            lnk.display()
        )),
        "err:other" => Some(format!(
            "Another file or shortcut already exists at \"{}\". Rename it first.",
            lnk.display()
        )),
        "err:occupied" => Some(format!("A folder already exists at \"{}\". Rename it first.", lnk.display())),
        _ => None,
    }
}

/// Checks the filesystem after the script ran: created/updated must exist, removed/absent must not.
fn verify_after(remove: bool, outcome: Outcome, lnk: &Path) -> Result<Outcome> {
    match (remove, outcome) {
        (false, Outcome::Created | Outcome::Updated) => {
            ensure!(lnk.is_file(), "The desktop shortcut was not written: {}", lnk.display());
            Ok(outcome)
        }
        (true, Outcome::Removed | Outcome::Absent) => {
            let gone = matches!(fs::symlink_metadata(lnk), Err(e) if e.kind() == io::ErrorKind::NotFound);
            ensure!(gone, "The desktop shortcut still exists: {}", lnk.display());
            Ok(outcome)
        }
        _ => bail!("The shortcut script returned an unexpected result."),
    }
}

fn powershell(script: &str) -> Command {
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-EncodedCommand",
        &encoded_command(script),
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

const DESKTOP_SCRIPT: &str = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
[Environment]::GetFolderPath('Desktop')
";

/// PowerShell single-quoted string literal: apostrophes are doubled, nothing else is special.
fn ps_literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

/// Windows PowerShell -EncodedCommand takes the script as UTF-16LE base64.
fn encoded_command(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(|unit| unit.to_le_bytes()).collect();
    base64(&bytes)
}

const PRELUDE: &str = r#"$ErrorActionPreference = 'Stop'
function Norm([string]$p) {
  if ([string]::IsNullOrWhiteSpace($p)) { return '' }
  try { return [IO.Path]::GetFullPath($p.Trim()).TrimEnd([char]'\') } catch { return $p.Trim().TrimEnd([char]'\') }
}
try {
  $targetEnv = $env:CAUSEWAY_QP_TARGET
  $lnkEnv = $env:CAUSEWAY_QP_LNK
  if ([string]::IsNullOrWhiteSpace($targetEnv) -or [string]::IsNullOrWhiteSpace($lnkEnv)) { throw 'Shortcut paths were not provided.' }
  $target = [IO.Path]::GetFullPath($targetEnv)
  $lnk = [IO.Path]::GetFullPath($lnkEnv)
  $exeDir = [IO.Path]::GetDirectoryName($target)
  if (-not [IO.File]::Exists($target)) { throw 'The launcher exe was not found.' }
  $shell = New-Object -ComObject WScript.Shell
  if ([IO.Directory]::Exists($lnk)) { [Console]::Out.WriteLine('err:occupied'); exit 2 }
  $state = 'none'
  if ([IO.File]::Exists($lnk)) {
    $state = 'other'
    try {
      $old = $shell.CreateShortcut($lnk)
      $oldTarget = [string]$old.TargetPath
      $oldArgs = [string]$old.Arguments
      $oldWork = [string]$old.WorkingDirectory
      $oldIcon = [string]$old.IconLocation
      $oldDesc = [string]$old.Description
      if ([string]::Equals((Norm $oldTarget), $target, [StringComparison]::OrdinalIgnoreCase) -and $oldArgs.Trim() -eq @ARG@) {
        $sameWork = [string]::Equals((Norm $oldWork), $exeDir, [StringComparison]::OrdinalIgnoreCase)
        $sameIcon = [string]::Equals($oldIcon.Trim(), ($target + ',0'), [StringComparison]::OrdinalIgnoreCase)
        if ($sameWork -and $sameIcon -and $oldDesc -eq @DESC@) { $state = 'ours' } else { $state = 'customized' }
      }
    } catch { $state = 'other' }
  }
@BODY@
} catch {
  [Console]::Error.WriteLine($_.Exception.Message)
  exit 1
}
"#;

fn script_with_body(body: &str) -> String {
    PRELUDE
        .replace("@BODY@", body)
        .replace("@ARG@", &ps_literal(ARG))
        .replace("@DESC@", &ps_literal(DESCRIPTION))
}

fn script_create() -> String {
    script_with_body(
        r#"  if ($state -eq 'customized') { [Console]::Out.WriteLine('err:customized'); exit 2 }
  if ($state -eq 'ours') { [Console]::Out.WriteLine('updated'); exit 0 }
  if ($state -eq 'other') { [Console]::Out.WriteLine('err:other'); exit 2 }
  $new = $shell.CreateShortcut($lnk)
  $new.TargetPath = $target
  $new.Arguments = @ARG@
  $new.WorkingDirectory = $exeDir
  $new.IconLocation = ($target + ',0')
  $new.Description = @DESC@
  $new.Save()
  [Console]::Out.WriteLine('created')
"#,
    )
}

fn script_remove() -> String {
    script_with_body(
        r#"  if ($state -eq 'customized') { [Console]::Out.WriteLine('err:customized'); exit 2 }
  if ($state -eq 'none') { [Console]::Out.WriteLine('absent'); exit 0 }
  if ($state -ne 'ours') { [Console]::Out.WriteLine('err:other'); exit 2 }
  [IO.File]::SetAttributes($lnk, [IO.FileAttributes]::Normal)
  [IO.File]::Delete($lnk)
  [Console]::Out.WriteLine('removed')
"#,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcome_round_trips_tokens_and_serializes_camel_case() {
        for (token, outcome, json) in [
            ("created", Outcome::Created, "\"created\""),
            ("updated", Outcome::Updated, "\"updated\""),
            ("removed", Outcome::Removed, "\"removed\""),
            ("absent", Outcome::Absent, "\"absent\""),
            ("  REMOVED\r\n", Outcome::Removed, ""),
        ] {
            assert_eq!(Outcome::parse(token), Some(outcome));
            if !json.is_empty() {
                assert_eq!(serde_json::to_string(&outcome).unwrap(), json);
            }
        }
        assert_eq!(Outcome::parse("err:other"), None);
        assert_eq!(Outcome::parse(""), None);
    }

    #[test]
    fn powershell_literals_double_apostrophes() {
        assert_eq!(ps_literal("--play"), "'--play'");
        assert_eq!(ps_literal("Causeway Quick Play"), "'Causeway Quick Play'");
        assert_eq!(ps_literal("it's"), "'it''s'");
        assert_eq!(ps_literal("'"), "''''");
    }

    #[test]
    fn encoded_command_is_utf16le_base64() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(b""), "");
        assert_eq!(encoded_command("A"), "QQA=");
        assert!(!encoded_command(&script_create()).is_empty());
    }

    #[test]
    fn scripts_keep_paths_in_environment_variables_and_use_static_literals() {
        let create = script_create();
        let remove = script_remove();
        for script in [&create, &remove] {
            assert!(script.contains("$env:CAUSEWAY_QP_TARGET"));
            assert!(script.contains("$env:CAUSEWAY_QP_LNK"));
            assert!(script.contains("$oldArgs.Trim() -eq '--play'"));
            assert!(script.contains("$oldDesc -eq 'Causeway Quick Play'"));
            assert!(script.contains("'err:customized'"));
            assert!(script.contains("'err:other'"));
            assert!(script.contains("'err:occupied'"));
            assert!(!script.contains("@ARG@") && !script.contains("@DESC@") && !script.contains("@BODY@"));
            // The script is fixed text: paths are never pasted into it.
            assert!(!script.contains("$target = '") && !script.contains("$lnk = '"));
        }
        assert!(create.contains("$new.Arguments = '--play'"));
        assert!(create.contains("$new.Description = 'Causeway Quick Play'"));
        assert!(create.contains("'created'") && create.contains("'updated'"));
        assert!(remove.contains("[IO.File]::Delete($lnk)"));
        assert!(remove.contains("'removed'") && remove.contains("'absent'"));
        assert!(DESKTOP_SCRIPT.contains("[Environment]::GetFolderPath('Desktop')"));
    }

    #[test]
    fn shortcut_lives_on_the_desktop_under_its_fixed_name() {
        let path = shortcut_path(Path::new(r"C:\Users\someone\OneDrive\Desktop"));
        assert_eq!(
            path,
            PathBuf::from(r"C:\Users\someone\OneDrive\Desktop\Causeway Quick Play.lnk")
        );
        assert_eq!(NAME, "Causeway Quick Play.lnk");
        assert_eq!(ARG, "--play");
    }

    #[test]
    fn refusals_explain_why_a_foreign_shortcut_is_left_alone() {
        let lnk = Path::new(r"C:\Users\someone\Desktop\Causeway Quick Play.lnk");
        let customized = refusal("err:customized", lnk).unwrap();
        assert!(customized.contains("Causeway Quick Play.lnk") && customized.contains("customized"));
        let other = refusal("err:other", lnk).unwrap();
        assert!(other.contains("Causeway Quick Play.lnk") && other.contains("Rename it first."));
        let occupied = refusal("err:occupied", lnk).unwrap();
        assert!(occupied.contains("folder") && occupied.contains("Rename it first."));
        assert!(refusal("created", lnk).is_none());
        assert!(refusal("", lnk).is_none());
    }

    #[test]
    fn verification_requires_the_file_after_create_and_its_absence_after_remove() {
        let dir = std::env::temp_dir().join(format!("causeway-shortcut-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let lnk = shortcut_path(&dir);

        assert!(verify_after(false, Outcome::Created, &lnk).is_err());
        assert!(verify_after(false, Outcome::Removed, &lnk).is_err());
        fs::write(&lnk, b"fixture").unwrap();
        assert_eq!(verify_after(false, Outcome::Created, &lnk).unwrap(), Outcome::Created);
        assert_eq!(verify_after(false, Outcome::Updated, &lnk).unwrap(), Outcome::Updated);
        assert!(verify_after(true, Outcome::Removed, &lnk).is_err());
        assert!(verify_after(true, Outcome::Absent, &lnk).is_err());
        fs::remove_file(&lnk).unwrap();
        assert_eq!(verify_after(true, Outcome::Removed, &lnk).unwrap(), Outcome::Removed);
        assert_eq!(verify_after(true, Outcome::Absent, &lnk).unwrap(), Outcome::Absent);
        assert!(verify_after(false, Outcome::Created, &lnk).is_err());

        fs::remove_dir_all(&dir).unwrap();
    }
}
