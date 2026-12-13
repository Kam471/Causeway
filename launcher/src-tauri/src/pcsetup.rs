//! pc setup: checks of this pc that crashes and stutter often come from, each with a one-click
//! fix where windows allows one. The idea and the list of checks come from the vodka launcher's
//! `pcsetup.rs` (skuza and contributors, GPL-3.0-or-later) and larpcity's `docs/launchers/*.bat`
//! (GPL-3.0-or-later); this code is written anew for causeway.
//!
//! Checks only read. A fix runs only when the owner clicks its button, and a fix that needs
//! administrator rights asks windows for them (one UAC prompt).

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::rig::{self, Paths};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const GRAPHICS_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
const MEMORY_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Ok,
    Warn,
    Bad,
    Info,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: &'static str,
    pub title: &'static str,
    pub tone: Tone,
    pub detail: String,
    /// the fix button's label, when there is one
    pub fix: Option<&'static str>,
    /// the fix asks for administrator rights
    pub admin: bool,
    /// the fix needs a restart of windows
    pub reboot: bool,
}

impl Check {
    fn new(id: &'static str, title: &'static str, tone: Tone, detail: impl Into<String>) -> Check {
        Check { id, title, tone, detail: detail.into(), fix: None, admin: false, reboot: false }
    }
    fn fix(mut self, label: &'static str, admin: bool, reboot: bool) -> Check {
        self.fix = Some(label);
        self.admin = admin;
        self.reboot = reboot;
        self
    }
}

fn hidden(program: &str) -> Command {
    let mut c = Command::new(program);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let out = hidden(program).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The data of `name` under `key`, as `reg query` prints it.
fn reg_value(key: &str, name: &str) -> Option<String> {
    parse_reg_value(&run("reg.exe", &["query", key, "/v", name])?, name)
}

fn parse_reg_value(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.trim_start().strip_prefix(name)?;
        let rest = rest.trim_start();
        let (_kind, data) = rest.split_once(char::is_whitespace)?;
        Some(data.trim().to_owned())
    })
}

fn dword(data: &str) -> Option<u32> {
    u32::from_str_radix(data.trim().trim_start_matches("0x"), 16).ok()
}

fn quote_ps(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Runs `script` in an elevated, hidden powershell (one UAC prompt) and returns its exit code.
fn elevated(script: &str) -> Result<i32> {
    let outer = format!(
        "$p = Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList '-NoProfile','-NonInteractive','-Command',{}; exit $p.ExitCode",
        quote_ps(script)
    );
    let status = hidden("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &outer])
        .status()
        .context("starting powershell")?;
    match status.code() {
        Some(code) if status.success() || code > 0 => Ok(code),
        _ => bail!("the change was not made: the administrator prompt was cancelled"),
    }
}

/* ---- the checks ---- */

/// `larp-200-fix.exe nvprofile`: exit 0 the heap is set, 2 needs administrator rights, 3 no nvidia card.
fn check_nvprofile(paths: &Paths) -> Check {
    let title = "nvidia shader heap";
    if !paths.exe.is_file() {
        return Check::new("nvprofile", title, Tone::Info, "larp-200-fix.exe is not there.");
    }
    if rig::game_running() {
        return Check::new("nvprofile", title, Tone::Info, "checked when the game is closed.");
    }
    let code = hidden(&paths.exe.to_string_lossy()).arg("nvprofile").current_dir(&paths.play).status().ok().and_then(|s| s.code());
    match code {
        Some(0) => Check::new("nvprofile", title, Tone::Ok, "raised for larp-200-fix.exe in the driver: fewer gpu resets on big scenes."),
        Some(2) => Check::new(
            "nvprofile",
            title,
            Tone::Warn,
            "the driver's shader heap is at its default. cards can hit gpu resets (0x887a0005) on big scenes.",
        )
        .fix("raise it", true, false),
        Some(3) => Check::new("nvprofile", title, Tone::Info, "not an nvidia card: nothing to do."),
        _ => Check::new("nvprofile", title, Tone::Info, "this build can not check it."),
    }
}

fn check_defender(paths: &Paths) -> Check {
    let title = "defender and the shader cache";
    match rig::cache_dir(paths) {
        Some(dir) => Check::new(
            "defender",
            title,
            Tone::Info,
            format!(
                "defender scans each of the cache's tens of thousands of small files, which costs a little cpu while shaders build. excluding only {} stops that. it holds compiled shader data, no programs. windows only shows the exclusion list to an administrator.",
                dir.display()
            ),
        )
        .fix("exclude the cache", true, false),
        None => Check::new("defender", title, Tone::Info, "the daily script names no cache folder."),
    }
}

fn check_hags() -> Check {
    let title = "hardware gpu scheduling";
    match reg_value(GRAPHICS_KEY, "HwSchMode").and_then(|d| dword(&d)) {
        Some(2) => Check::new("hags", title, Tone::Ok, "on. frame generation needs it."),
        // no value: windows decides, and on this kind of card that is on (frame generation runs)
        None => Check::new("hags", title, Tone::Ok, "left to windows, which turns it on for this card."),
        _ => Check::new("hags", title, Tone::Warn, "off: dlss frame generation can not run without it.").fix("turn it on", true, true),
    }
}

#[derive(Debug, PartialEq)]
enum Pagefile {
    Managed,
    Custom(u64),
    None,
}

/// `PagingFiles` as REG_MULTI_SZ: "?:\pagefile.sys" or "C:\pagefile.sys 0 0" is system managed,
/// "C:\pagefile.sys 4096 8192" is a custom size in MB, nothing is none.
fn parse_pagefile(data: &str) -> Pagefile {
    let entries: Vec<&str> = data.split("\\0").map(str::trim).filter(|e| !e.is_empty()).collect();
    if entries.is_empty() {
        return Pagefile::None;
    }
    let mut largest = 0;
    for entry in entries {
        let sizes: Vec<u64> = entry.split_whitespace().skip(1).filter_map(|p| p.parse().ok()).collect();
        if entry.starts_with('?') || sizes.is_empty() || sizes.iter().all(|&s| s == 0) {
            return Pagefile::Managed;
        }
        largest = largest.max(*sizes.last().unwrap_or(&0));
    }
    Pagefile::Custom(largest)
}

fn check_pagefile() -> Check {
    let title = "windows pagefile";
    match reg_value(MEMORY_KEY, "PagingFiles").map(|d| parse_pagefile(&d)) {
        Some(Pagefile::Managed) => Check::new("pagefile", title, Tone::Ok, "system managed: windows grows it when the game needs more."),
        Some(Pagefile::Custom(mb)) if mb >= 16384 => Check::new("pagefile", title, Tone::Ok, format!("custom, up to {} gb.", mb / 1024)),
        Some(Pagefile::Custom(mb)) => Check::new(
            "pagefile",
            title,
            Tone::Bad,
            format!("custom and small (up to {} gb). shader builds and the game can crash when it runs out.", mb / 1024),
        )
        .fix("make it system managed", true, true),
        Some(Pagefile::None) => Check::new("pagefile", title, Tone::Bad, "off. the game needs one: crashes are likely.").fix("make it system managed", true, true),
        None => Check::new("pagefile", title, Tone::Info, "could not be read."),
    }
}

const REMAPPERS: &[(&str, &str)] = &[
    ("ds4windows.exe", "ds4windows"),
    ("dsx.exe", "dsx"),
    ("rewasd.exe", "rewasd"),
    ("rewasdengine.exe", "rewasd"),
    ("x360ce.exe", "x360ce"),
    ("joytokey.exe", "joytokey"),
    ("antimicrox.exe", "antimicrox"),
];
const OVERLAYS: &[(&str, &str)] = &[("rtss.exe", "rivatuner"), ("msiafterburner.exe", "msi afterburner")];

fn processes() -> Vec<String> {
    run("tasklist.exe", &["/FO", "CSV", "/NH"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim().strip_prefix('"')?.split('"').next().map(str::to_ascii_lowercase))
        .collect()
}

fn found(list: &[(&str, &'static str)], procs: &[String]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = list.iter().filter(|(exe, _)| procs.iter().any(|p| p == exe)).map(|(_, n)| *n).collect();
    out.dedup();
    out
}

fn check_apps(procs: &[String]) -> Check {
    let title = "apps that get in the way";
    let mut notes = Vec::new();
    let remap = found(REMAPPERS, procs);
    if !remap.is_empty() {
        notes.push(format!("{} can swap buttons or press them twice: close it while playing.", remap.join(", ")));
    }
    let over = found(OVERLAYS, procs);
    if !over.is_empty() {
        notes.push(format!("{}'s overlay can crash frame generation or cost frames.", over.join(", ")));
    }
    if notes.is_empty() {
        Check::new("apps", title, Tone::Ok, "no controller remapper or overlay running.")
    } else {
        Check::new("apps", title, Tone::Warn, notes.join(" "))
    }
}

fn free_gb(dir: &Path) -> Option<f64> {
    let drive = dir.components().next()?.as_os_str().to_string_lossy().trim_end_matches(':').to_owned();
    if drive.len() != 1 || !drive.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let text = run("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", &format!("(Get-PSDrive {drive}).Free")])?;
    text.trim().parse::<f64>().ok().map(|b| b / (1u64 << 30) as f64)
}

fn check_disk(paths: &Paths) -> Check {
    let title = "free disk space";
    let dir = rig::cache_dir(paths).unwrap_or_else(|| paths.play.clone());
    match free_gb(&dir) {
        Some(free) if free < 20.0 => {
            Check::new("disk", title, Tone::Warn, format!("{free:.0} gb free where the shader cache lives. keep 20 gb or more free."))
        }
        Some(free) => Check::new("disk", title, Tone::Ok, format!("{free:.0} gb free where the shader cache lives.")),
        None => Check::new("disk", title, Tone::Info, "could not be read."),
    }
}

/// The co-op choice of the run copy: (multiplayer on, hosting).
fn coop_wanted(paths: &Paths) -> (bool, bool) {
    let Ok(daily) = paths.read_daily() else { return (false, false) };
    let state = paths.load_state(&daily);
    let val = |name: &str| state.effective(&daily, name).filter(|v| v.on).map(|v| v.val.trim().trim_matches(['"', '\'']).trim().to_lowercase());
    let mods = val("LARP_NATIVE_MODS").is_some_and(|v| !v.is_empty() && v != "0" && v != "off");
    let host = val("LARP_COOP").is_some_and(|v| v == "host");
    (mods || host, host)
}

pub const FIREWALL_RULE: &str = "Causeway co-op (sixm)";

/// The powershell that counts enabled inbound allow rules bound to `exe`.
fn firewall_query(exe: &str) -> String {
    format!(
        "@(Get-NetFirewallApplicationFilter -Program {} -ErrorAction SilentlyContinue | Get-NetFirewallRule -ErrorAction SilentlyContinue | Where-Object {{ $_.Direction -eq 'Inbound' -and $_.Action -eq 'Allow' -and $_.Enabled -eq 'True' }}).Count",
        quote_ps(exe)
    )
}

/// The one rule the fix adds: inbound, allow, for the game layer's exe only (sixm runs inside it).
/// No port is opened for anything else.
fn firewall_fix(exe: &str) -> String {
    format!(
        "New-NetFirewallRule -DisplayName {} -Direction Inbound -Program {} -Action Allow -Profile Private,Public -ErrorAction Stop | Out-Null",
        quote_ps(FIREWALL_RULE),
        quote_ps(exe)
    )
}

/// Only while multiplayer or co-op hosting is chosen: friends can reach a hosted game.
fn check_firewall(paths: &Paths) -> Option<Check> {
    let (wanted, host) = coop_wanted(paths);
    if !wanted || !paths.exe.is_file() {
        return None;
    }
    let title = "co-op hosting through the windows firewall";
    let exe = paths.exe.to_string_lossy();
    let count = run("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", &firewall_query(&exe)])
        .and_then(|t| t.trim().parse::<u32>().ok());
    Some(match count {
        Some(n) if n > 0 => Check::new("firewall", title, Tone::Ok, "allowed for larp-200-fix.exe: friends can join a game you host."),
        Some(_) => Check::new(
            "firewall",
            title,
            if host { Tone::Warn } else { Tone::Info },
            "no rule lets friends reach a game you host. the fix allows larp-200-fix.exe only, on private and public networks. no port is opened for anything else.",
        )
        .fix("allow co-op hosting", true, false),
        None => Check::new("firewall", title, Tone::Info, "the firewall rules could not be read."),
    })
}

pub fn run_checks(paths: &Paths) -> Vec<Check> {
    let procs = processes();
    let firewall = check_firewall(paths);
    let mut checks = vec![
        check_nvprofile(paths),
        check_hags(),
        check_pagefile(),
        check_defender(paths),
        check_apps(&procs),
        check_disk(paths),
    ];
    checks.extend(firewall);
    checks
}

/// Runs the fix of check `id`. Only ever called from the fix button.
pub fn apply(paths: &Paths, id: &str) -> Result<String> {
    match id {
        "nvprofile" => {
            if rig::game_running() {
                bail!("close the game first");
            }
            let script = format!(
                "$p = Start-Process -FilePath {} -ArgumentList 'nvprofile' -WorkingDirectory {} -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode",
                quote_ps(&paths.exe.to_string_lossy()),
                quote_ps(&paths.play.to_string_lossy())
            );
            match elevated(&script)? {
                0 => Ok("the nvidia shader heap is raised for larp-200-fix.exe.".into()),
                3 => Ok("not an nvidia card: nothing to do.".into()),
                code => bail!("the nvidia profile was not set (exit {code})"),
            }
        }
        "defender" => {
            let Some(dir) = rig::cache_dir(paths) else { bail!("the daily script names no cache folder") };
            let code = elevated(&format!("Add-MpPreference -ExclusionPath {}", quote_ps(&dir.to_string_lossy())))?;
            if code != 0 {
                bail!("defender refused the exclusion (exit {code})");
            }
            Ok(format!("defender now skips {}.", dir.display()))
        }
        "hags" => {
            let code = elevated(&format!("Set-ItemProperty -Path 'Registry::{GRAPHICS_KEY}' -Name HwSchMode -Type DWord -Value 2"))?;
            if code != 0 {
                bail!("windows refused the change (exit {code})");
            }
            Ok("hardware gpu scheduling is on. restart windows to use it.".into())
        }
        "pagefile" => {
            let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
            let code = elevated(&format!(
                "Set-ItemProperty -Path 'Registry::{MEMORY_KEY}' -Name PagingFiles -Type MultiString -Value '{drive}\\pagefile.sys 0 0'"
            ))?;
            if code != 0 {
                bail!("windows refused the change (exit {code})");
            }
            Ok("the pagefile is system managed. restart windows to use it.".into())
        }
        "firewall" => {
            let code = elevated(&firewall_fix(&paths.exe.to_string_lossy()))?;
            if code != 0 {
                bail!("windows refused the rule (exit {code})");
            }
            Ok("friends can join a game you host now.".into())
        }
        other => bail!("nothing to fix for {other}"),
    }
}

/// One step of "fix all": the powershell that makes the change inside the one elevated script,
/// throwing when it fails, and the line shown when it worked.
fn fix_step(paths: &Paths, id: &str) -> Result<(String, String)> {
    Ok(match id {
        "nvprofile" => {
            if rig::game_running() {
                bail!("close the game first");
            }
            (
                format!(
                    "$p = Start-Process -FilePath {} -ArgumentList 'nvprofile' -WorkingDirectory {} -WindowStyle Hidden -Wait -PassThru; if ($p.ExitCode -ne 0 -and $p.ExitCode -ne 3) {{ throw 'nvprofile' }}",
                    quote_ps(&paths.exe.to_string_lossy()),
                    quote_ps(&paths.play.to_string_lossy())
                ),
                "the nvidia shader heap is raised.".into(),
            )
        }
        "defender" => {
            let Some(dir) = rig::cache_dir(paths) else { bail!("the daily script names no cache folder") };
            (
                format!("Add-MpPreference -ExclusionPath {} -ErrorAction Stop", quote_ps(&dir.to_string_lossy())),
                "defender skips the shader cache.".into(),
            )
        }
        "hags" => (
            format!("Set-ItemProperty -Path 'Registry::{GRAPHICS_KEY}' -Name HwSchMode -Type DWord -Value 2 -ErrorAction Stop"),
            "hardware gpu scheduling is on.".into(),
        ),
        "pagefile" => {
            let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
            (
                format!(
                    "Set-ItemProperty -Path 'Registry::{MEMORY_KEY}' -Name PagingFiles -Type MultiString -Value '{drive}\\pagefile.sys 0 0' -ErrorAction Stop"
                ),
                "the pagefile is system managed.".into(),
            )
        }
        "firewall" => (firewall_fix(&paths.exe.to_string_lossy()), "co-op hosting is allowed for larp-200-fix.exe.".into()),
        other => bail!("nothing to fix for {other}"),
    })
}

/// The one elevated script of "fix all": each step in its own try, a failed step sets its bit in
/// the exit code (step 0 is bit 1, step 1 bit 2 and so on), so one step failing does not stop the rest.
pub fn batch_script(steps: &[String]) -> String {
    let mut s = String::from("$fail = 0");
    for (i, step) in steps.iter().enumerate() {
        s.push_str(&format!("; try {{ {step} }} catch {{ $fail = $fail -bor {} }}", 1u32 << i));
    }
    s.push_str("; exit $fail");
    s
}

#[derive(Debug, Serialize)]
pub struct FixResult {
    pub id: String,
    pub ok: bool,
    pub text: String,
}

/// "fix all": every fix in `ids`, in that order, through ONE administrator prompt.
pub fn apply_all(paths: &Paths, ids: &[String]) -> Result<Vec<FixResult>> {
    let mut out = Vec::new();
    let mut steps = Vec::new();
    let mut ran: Vec<(String, String)> = Vec::new();
    for id in ids.iter().take(16) {
        match fix_step(paths, id) {
            Ok((script, done)) => {
                steps.push(script);
                ran.push((id.clone(), done));
            }
            Err(e) => out.push(FixResult { id: id.clone(), ok: false, text: format!("{e:#}") }),
        }
    }
    if steps.is_empty() {
        return Ok(out);
    }
    let code = elevated(&batch_script(&steps))?;
    for (i, (id, done)) in ran.into_iter().enumerate() {
        let failed = code < 0 || (code as u32) & (1 << i) != 0;
        out.push(FixResult { ok: !failed, text: if failed { "windows refused the change".into() } else { done }, id });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reg_query_output_is_read() {
        let text = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers\r\n    HwSchMode    REG_DWORD    0x2\r\n\r\n";
        assert_eq!(parse_reg_value(text, "HwSchMode").as_deref(), Some("0x2"));
        assert_eq!(dword("0x2"), Some(2));
        assert_eq!(parse_reg_value(text, "Other"), None);
    }

    #[test]
    fn pagefile_values_are_read() {
        assert_eq!(parse_pagefile(r"?:\pagefile.sys"), Pagefile::Managed);
        assert_eq!(parse_pagefile(r"C:\pagefile.sys 0 0"), Pagefile::Managed);
        assert_eq!(parse_pagefile(r"C:\pagefile.sys 4096 8192"), Pagefile::Custom(8192));
        assert_eq!(parse_pagefile(""), Pagefile::None);
    }

    #[test]
    fn the_batch_sets_one_bit_per_step() {
        let s = batch_script(&["a".into(), "b".into()]);
        assert_eq!(s, "$fail = 0; try { a } catch { $fail = $fail -bor 1 }; try { b } catch { $fail = $fail -bor 2 }; exit $fail");
    }

    #[test]
    fn the_firewall_rule_is_bound_to_the_program() {
        let fix = firewall_fix(r"C:\GTA6\play\bin\larp-200-fix.exe");
        assert!(fix.contains(r"-Program 'C:\GTA6\play\bin\larp-200-fix.exe'"));
        assert!(fix.contains("-Direction Inbound") && fix.contains("-Profile Private,Public"));
        assert!(!fix.contains("LocalPort"));
        assert!(firewall_query("x").contains("-Program 'x'"));
    }

    #[test]
    fn powershell_quotes_are_doubled() {
        assert_eq!(quote_ps(r"C:\it's"), r"'C:\it''s'");
    }
}
