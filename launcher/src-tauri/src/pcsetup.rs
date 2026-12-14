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
    /// a page the row offers instead of a fix, a key of PAGES (opened in the browser)
    pub link: Option<&'static str>,
}

impl Check {
    fn new(id: &'static str, title: &'static str, tone: Tone, detail: impl Into<String>) -> Check {
        Check { id, title, tone, detail: detail.into(), fix: None, admin: false, reboot: false, link: None }
    }
    fn fix(mut self, label: &'static str, admin: bool, reboot: bool) -> Check {
        self.fix = Some(label);
        self.admin = admin;
        self.reboot = reboot;
        self
    }
    fn link(mut self, key: &'static str) -> Check {
        self.link = Some(key);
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

/// Windows' ERROR_CANCELLED: the outer powershell exits with it when the UAC prompt was refused.
const ERROR_CANCELLED: i32 = 1223;

/// The non-elevated powershell that asks for the elevated one: a refused UAC prompt makes
/// Start-Process fail (or return nothing), which exits 1223 instead of a false 0.
fn elevated_outer(script: &str) -> String {
    format!(
        "$ErrorActionPreference = 'Stop'; try {{ $p = Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList '-NoProfile','-NonInteractive','-Command',{} }} catch {{ exit {ERROR_CANCELLED} }}; if (-not $p) {{ exit {ERROR_CANCELLED} }}; exit $p.ExitCode",
        quote_ps(script)
    )
}

/// Runs `script` in an elevated, hidden powershell (one UAC prompt) and returns its exit code.
fn elevated(script: &str) -> Result<i32> {
    let outer = elevated_outer(script);
    let status = hidden("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &outer])
        .status()
        .context("Starting PowerShell")?;
    match status.code() {
        Some(ERROR_CANCELLED) => bail!("The change was not made: the administrator prompt was cancelled"),
        Some(code) if status.success() || code > 0 => Ok(code),
        _ => bail!("The change was not made: the administrator prompt was cancelled"),
    }
}

/* ---- the checks ---- */

/// The vendor name when the NVIDIA shader heap setting does not apply (AMD/Intel cards); None for
/// NVIDIA and when the log names no vendor.
pub fn nvprofile_skip(vendor: Option<u32>) -> Option<&'static str> {
    match vendor {
        Some(VENDOR_AMD) => Some("AMD"),
        Some(VENDOR_INTEL) => Some("Intel"),
        _ => None,
    }
}

/// `larp-200-fix.exe nvprofile`: exit 0 the heap is set, 2 needs administrator rights, 3 no nvidia card.
fn check_nvprofile(paths: &Paths) -> Check {
    let title = "NVIDIA shader heap";
    if !paths.exe.is_file() {
        return Check::new("nvprofile", title, Tone::Info, format!("{} is not there.", paths.exe_name()));
    }
    if rig::game_running() {
        return Check::new("nvprofile", title, Tone::Info, "Checked when the game is closed.");
    }
    if let Some(name) = nvprofile_skip(gpu_vendor(paths)) {
        return Check::new("nvprofile", title, Tone::Info, format!("{name} card: the NVIDIA shader heap setting does not apply."));
    }
    let code = hidden(&paths.exe.to_string_lossy()).arg("nvprofile").current_dir(&paths.play).status().ok().and_then(|s| s.code());
    match code {
        Some(0) => Check::new("nvprofile", title, Tone::Ok, format!("Raised for {} in the driver: fewer GPU resets on big scenes.", paths.exe_name())),
        Some(2) => Check::new(
            "nvprofile",
            title,
            Tone::Warn,
            "The driver's shader heap is at its default. Cards can hit GPU resets (0x887a0005) on big scenes.",
        )
        .fix("Raise it", true, false),
        Some(3) => Check::new("nvprofile", title, Tone::Info, "Not an NVIDIA card: the NVIDIA shader heap setting does not apply."),
        _ => Check::new("nvprofile", title, Tone::Info, "This build can not check it."),
    }
}

const DEFENDER_MARKER: &str = ".causeway-defender-excluded";

fn check_defender(paths: &Paths) -> Check {
    let title = "Defender and the shader cache";
    match rig::cache_dir(paths) {
        Some(dir) if dir.join(DEFENDER_MARKER).is_file() => Check::new(
            "defender",
            title,
            Tone::Ok,
            format!("Excluded from Windows Defender scans (set from this launcher): {}.", dir.display()),
        ),
        Some(dir) => Check::new(
            "defender",
            title,
            Tone::Info,
            format!(
                "Defender scans each of the cache's tens of thousands of small files, which costs a little CPU while shaders build. Excluding only {} stops that. It holds compiled shader data, no programs. Windows only shows the exclusion list to an administrator.",
                dir.display()
            ),
        )
        .fix("Exclude the cache", true, false),
        None => Check::new("defender", title, Tone::Info, "The daily script names no cache folder."),
    }
}

/// The hardware GPU scheduling row's words for this card: the frame generator named belongs to
/// the vendor the log names (NVIDIA DLSS, AMD FSR, Intel XeFG; brand-free when unknown).
pub fn hags_detail(vendor: Option<u32>, mode: Option<u32>) -> String {
    match mode {
        Some(2) => "On. Frame generation needs it.".to_owned(),
        // no value: windows decides, and that is the default for this card
        None => "Left to Windows (the default for this card).".to_owned(),
        Some(_) => match vendor {
            Some(VENDOR_NVIDIA) => "Off: DLSS frame generation can not run without it.".to_owned(),
            Some(VENDOR_AMD) => "Off: AMD frame generation (FSR) works better with it on.".to_owned(),
            Some(VENDOR_INTEL) => "Off: Intel frame generation (XeFG) works better with it on.".to_owned(),
            _ => "Off: frame generation works better with it on.".to_owned(),
        },
    }
}

fn check_hags(paths: &Paths) -> Check {
    let title = "Hardware GPU scheduling";
    let mode = reg_value(GRAPHICS_KEY, "HwSchMode").and_then(|d| dword(&d));
    let detail = hags_detail(gpu_vendor(paths), mode);
    match mode {
        Some(2) | None => Check::new("hags", title, Tone::Ok, detail),
        _ => Check::new("hags", title, Tone::Warn, detail).fix("Turn it on", true, true),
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
    let title = "Windows pagefile";
    match reg_value(MEMORY_KEY, "PagingFiles").map(|d| parse_pagefile(&d)) {
        Some(Pagefile::Managed) => Check::new("pagefile", title, Tone::Ok, "System managed: Windows grows it when the game needs more."),
        Some(Pagefile::Custom(mb)) if mb >= 16384 => Check::new("pagefile", title, Tone::Ok, format!("Custom, up to {} GB.", mb / 1024)),
        Some(Pagefile::Custom(mb)) => Check::new(
            "pagefile",
            title,
            Tone::Bad,
            format!("Custom and small (up to {} GB). Shader builds and the game can crash when it runs out.", mb / 1024),
        )
        .fix("Make it system managed", true, true),
        Some(Pagefile::None) => Check::new("pagefile", title, Tone::Bad, "Off. The game needs one: crashes are likely.").fix("Make it system managed", true, true),
        None => Check::new("pagefile", title, Tone::Info, "Could not be read."),
    }
}

const REMAPPERS: &[(&str, &str)] = &[
    ("ds4windows.exe", "DS4Windows"),
    ("dsx.exe", "DSX"),
    ("rewasd.exe", "reWASD"),
    ("rewasdengine.exe", "reWASD"),
    ("x360ce.exe", "x360ce"),
    ("joytokey.exe", "JoyToKey"),
    ("antimicrox.exe", "AntiMicroX"),
];
const OVERLAYS: &[(&str, &str)] = &[("rtss.exe", "RivaTuner"), ("msiafterburner.exe", "MSI Afterburner")];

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
    let title = "Apps that get in the way";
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
        Check::new("apps", title, Tone::Ok, "No controller remapper or overlay running.")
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
    let title = "Free disk space";
    let dir = rig::cache_dir(paths).unwrap_or_else(|| paths.play.clone());
    match free_gb(&dir) {
        Some(free) if free < 20.0 => {
            Check::new("disk", title, Tone::Warn, format!("{free:.0} GB free where the shader cache lives. Keep 20 GB or more free."))
        }
        Some(free) => Check::new("disk", title, Tone::Ok, format!("{free:.0} GB free where the shader cache lives.")),
        None => Check::new("disk", title, Tone::Info, "Could not be read."),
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

/** exe the firewall rule must name: the hosted server (play/coop-server/sixm-server.exe,
 * started by multiplayer.ps1 when hosting) when that file exists, else the game exe */
fn firewall_exe(paths: &Paths) -> String {
    let server = paths.play.join("coop-server").join("sixm-server.exe");
    let exe = if server.is_file() { server } else { paths.exe.clone() };
    exe.to_string_lossy().into_owned()
}

/// The file name shown in the firewall row: the hosted server's when that is what is allowed.
fn firewall_name(paths: &Paths) -> String {
    std::path::Path::new(&firewall_exe(paths))
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| paths.exe_name())
}

/// Only while multiplayer or co-op hosting is chosen: friends can reach a hosted game.
fn check_firewall(paths: &Paths) -> Option<Check> {
    let (wanted, host) = coop_wanted(paths);
    let exe = firewall_exe(paths);
    if !wanted || !std::path::Path::new(&exe).is_file() {
        return None;
    }
    let title = "Co-op hosting through the Windows firewall";
    let name = firewall_name(paths);
    let count = run("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", &firewall_query(&exe)])
        .and_then(|t| t.trim().parse::<u32>().ok());
    Some(match count {
        Some(n) if n > 0 => Check::new("firewall", title, Tone::Ok, format!("Allowed for {name}: friends can join a game you host.")),
        Some(_) => Check::new(
            "firewall",
            title,
            if host { Tone::Warn } else { Tone::Info },
            format!("No rule lets friends reach a game you host. The fix allows {name} only, on private and public networks. No port is opened for anything else."),
        )
        .fix("Allow co-op hosting", true, false),
        None => Check::new("firewall", title, Tone::Info, "The firewall rules could not be read."),
    })
}

/* ---- the graphics driver ---- */

/// PCI vendor ids as the layer's start banner prints them.
pub const VENDOR_NVIDIA: u32 = 0x10de;
pub const VENDOR_AMD: u32 = 0x1002;
pub const VENDOR_INTEL: u32 = 0x8086;

/// The oldest driver each vendor's row calls fine: (vendor, name, minimum as (major, minor), page key).
/// Kept conservative on purpose: only a driver that is clearly too old for this build gets a warning.
/// NVIDIA: the rig and its testers play on the 580 branch and newer (the owner's pc runs a 62x
/// driver); nothing older is tested with the game layer, its ray tracing or DLSS frame generation.
/// So below 580 is a warning with a link to the driver page, never a block.
/// AMD and Intel print driver numbers in other schemes and the layer is not tested on them, so they
/// get no minimum: their row only names the driver and links the vendor page.
pub const DRIVER_MIN: &[(u32, &str, Option<(u32, u32)>, &str)] = &[
    (VENDOR_NVIDIA, "NVIDIA", Some((580, 0)), "driver-nvidia"),
    (VENDOR_AMD, "AMD", None, "driver-amd"),
    (VENDOR_INTEL, "Intel", None, "driver-intel"),
];

/// The only pages causeway opens in the browser: key, address. Nothing from the page picks an address.
pub const PAGES: &[(&str, &str)] = &[
    ("driver-nvidia", "https://www.nvidia.com/en-us/drivers/"),
    ("driver-amd", "https://www.amd.com/en/support/download/drivers.html"),
    ("driver-intel", "https://www.intel.com/content/www/us/en/download-center/home.html"),
];

pub fn page_url(key: &str) -> Option<&'static str> {
    PAGES.iter().find(|(k, _)| *k == key).map(|(_, url)| *url)
}

/// Opens one of PAGES in the default browser.
pub fn open_page(key: &str) -> Result<()> {
    let Some(url) = page_url(key) else { bail!("Unknown page") };
    let explorer = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\Windows".into()).join("explorer.exe");
    Command::new(explorer).arg(url).spawn().context("Opening the browser")?;
    Ok(())
}

/// The graphics card vendor from the game's log (VENDOR_*), when it names one.
pub fn gpu_vendor(paths: &Paths) -> Option<u32> {
    log_gpu(paths).map(|(v, _)| v)
}

/// `gpu   NVIDIA ... (vendor 0x10de, device 0x2c05), driver 621.24; ...`: (vendor, driver).
pub fn gpu_driver_of(line: &str) -> Option<(u32, String)> {
    let line = line.trim_start();
    if !line.starts_with("gpu") {
        return None;
    }
    let at = line.find("(vendor ")? + "(vendor ".len();
    let rest = &line[at..];
    let id = rest.split([',', ')', ' ']).next()?.trim();
    let vendor = u32::from_str_radix(id.trim_start_matches("0x").trim_start_matches("0X"), 16).ok()?;
    let after = &rest[rest.find("), driver ")? + "), driver ".len()..];
    let driver: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.').collect();
    (!driver.is_empty()).then_some((vendor, driver))
}

/// "621.24" as (621, 24); "580" as (580, 0). None when it does not start with a number.
pub fn driver_number(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.trim().split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().map(|m| m.chars().take_while(char::is_ascii_digit).collect::<String>()).filter(|m| !m.is_empty()).map_or(Some(0), |m| m.parse().ok())?;
    Some((major, minor))
}

#[derive(Debug, PartialEq)]
pub enum DriverVerdict {
    /// at or above the vendor's minimum
    Fine,
    /// below it: (the minimum's major number)
    Old(u32),
    /// no minimum for this vendor, or a number that can not be read
    Unknown,
}

pub fn driver_verdict(vendor: u32, driver: &str) -> DriverVerdict {
    let Some((_, _, Some(min), _)) = DRIVER_MIN.iter().find(|(v, ..)| *v == vendor) else { return DriverVerdict::Unknown };
    match driver_number(driver) {
        Some(have) if have >= *min => DriverVerdict::Fine,
        Some(_) => DriverVerdict::Old(min.0),
        None => DriverVerdict::Unknown,
    }
}

/// The gpu line of the newest log: the layer prints it at every start.
fn log_gpu(paths: &Paths) -> Option<(u32, String)> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(&paths.log).ok()?.take(256 * 1024).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    text.lines().find_map(|l| gpu_driver_of(&crate::model::strip_ansi(l)))
}

fn check_driver(paths: &Paths) -> Check {
    let title = "Graphics driver";
    let Some((vendor, driver)) = log_gpu(paths) else {
        return Check::new("driver", title, Tone::Info, "Read from the game's log: it shows after the first start.");
    };
    let entry = DRIVER_MIN.iter().find(|(v, ..)| *v == vendor);
    let name = entry.map_or("Your", |e| e.1);
    let page = entry.map(|e| e.3);
    let check = match driver_verdict(vendor, &driver) {
        DriverVerdict::Fine => Check::new("driver", title, Tone::Ok, format!("{name} driver {driver}.")),
        DriverVerdict::Old(min) => Check::new(
            "driver",
            title,
            Tone::Warn,
            format!("{name} driver {driver} is older than {min}. Old drivers are the most common cause of GPU resets and frame generation trouble."),
        ),
        DriverVerdict::Unknown => Check::new("driver", title, Tone::Info, format!("{name} driver {driver}. No minimum is known for this card.")),
    };
    match page {
        Some(key) => check.link(key),
        None => check,
    }
}

/* ---- the windows gpu timeout (TDR) ---- */

/// Windows' own wait when TdrDelay is not set, in seconds.
pub const TDR_DEFAULT: u32 = 2;
/// Below this the row recommends raising it.
pub const TDR_MIN: u32 = 8;
/// What the fix sets.
pub const TDR_SET: u32 = 10;

/// TdrDelay as `reg query` gives it (None: not set, so windows waits TDR_DEFAULT seconds):
/// Some(seconds) when it is high enough, Err(seconds now) when it is worth raising.
pub fn tdr_state(value: Option<u32>) -> std::result::Result<u32, u32> {
    match value {
        Some(s) if s >= TDR_MIN => Ok(s),
        Some(s) => Err(s),
        None => Err(TDR_DEFAULT),
    }
}

fn check_tdr() -> Check {
    let title = "GPU timeout (TDR)";
    let raw = reg_value(GRAPHICS_KEY, "TdrDelay");
    let value = raw.as_deref().and_then(dword);
    match tdr_state(value) {
        Ok(s) => Check::new("tdr", title, Tone::Ok, format!("Windows waits {s} s before it resets a busy graphics card.")),
        Err(s) => Check::new(
            "tdr",
            title,
            Tone::Warn,
            format!(
                "Windows resets the graphics card after {s} s{}. Long shader builds and ray tracing at high resolution can hit that and crash with device removed. {TDR_SET} s is recommended. Needs a restart of Windows.",
                if value.is_none() { " (the Windows default)" } else { "" }
            ),
        )
        .fix("Raise to 10 s", true, true),
    }
}

fn tdr_fix() -> String {
    format!("Set-ItemProperty -Path 'Registry::{GRAPHICS_KEY}' -Name TdrDelay -Type DWord -Value {TDR_SET} -ErrorAction Stop")
}

/// The game layer is built for x86-64-v3 (AVX2, BMI2, FMA). A CPU without them can not run it,
/// so say so here instead of letting the game exit with an illegal instruction.
fn check_cpu_instructions() -> Check {
    let title = "CPU instructions";
    let ok = is_x86_feature_detected!("avx2") && is_x86_feature_detected!("bmi2") && is_x86_feature_detected!("fma");
    if ok {
        Check::new("cpu", title, Tone::Ok, "AVX2, BMI2 and FMA are present: the game layer needs them.")
    } else {
        Check::new("cpu", title, Tone::Bad, "This CPU lacks AVX2, BMI2 or FMA (x86-64-v3). Causeway needs a Haswell or Ryzen class CPU or newer.")
    }
}

pub fn run_checks(paths: &Paths) -> Vec<Check> {
    let procs = processes();
    let firewall = check_firewall(paths);
    let mut checks = vec![
        check_cpu_instructions(),
        check_driver(paths),
        check_nvprofile(paths),
        check_tdr(),
        check_hags(paths),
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
                bail!("Close the game first");
            }
            if let Some(name) = nvprofile_skip(gpu_vendor(paths)) {
                return Ok(format!("{name} card: the NVIDIA shader heap setting does not apply."));
            }
            let script = format!(
                "$p = Start-Process -FilePath {} -ArgumentList 'nvprofile' -WorkingDirectory {} -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode",
                quote_ps(&paths.exe.to_string_lossy()),
                quote_ps(&paths.play.to_string_lossy())
            );
            match elevated(&script)? {
                0 => Ok(format!("The NVIDIA shader heap is raised for {}.", paths.exe_name())),
                3 => Ok("Not an NVIDIA card: the NVIDIA shader heap setting does not apply.".into()),
                code => bail!("The NVIDIA profile was not set (exit {code})"),
            }
        }
        "defender" => {
            let Some(dir) = rig::cache_dir(paths) else { bail!("The daily script names no cache folder") };
            let code = elevated(&format!("Add-MpPreference -ExclusionPath {}", quote_ps(&dir.to_string_lossy())))?;
            if code != 0 {
                bail!("Defender refused the exclusion (exit {code})");
            }
            // Windows only lets an administrator read the exclusion list back, so remember the successful
            // fix beside the cache folder; the next check shows Fine from this marker.
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(DEFENDER_MARKER), b"excluded from Windows Defender by Causeway PC setup\n");
            Ok(format!("Defender now skips {}.", dir.display()))
        }
        "hags" => {
            let code = elevated(&format!("Set-ItemProperty -Path 'Registry::{GRAPHICS_KEY}' -Name HwSchMode -Type DWord -Value 2"))?;
            if code != 0 {
                bail!("Windows refused the change (exit {code})");
            }
            Ok("Hardware GPU scheduling is on. Restart Windows to use it.".into())
        }
        "pagefile" => {
            let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
            let code = elevated(&format!(
                "Set-ItemProperty -Path 'Registry::{MEMORY_KEY}' -Name PagingFiles -Type MultiString -Value '{drive}\\pagefile.sys 0 0'"
            ))?;
            if code != 0 {
                bail!("Windows refused the change (exit {code})");
            }
            Ok("The pagefile is system managed. Restart Windows to use it.".into())
        }
        "tdr" => {
            let code = elevated(&tdr_fix())?;
            if code != 0 {
                bail!("Windows refused the change (exit {code})");
            }
            Ok(format!("The GPU timeout is {TDR_SET} s. Restart Windows to use it."))
        }
        "firewall" => {
            let code = elevated(&firewall_fix(&firewall_exe(paths)))?;
            if code != 0 {
                bail!("Windows refused the rule (exit {code})");
            }
            Ok("Friends can join a game you host now.".into())
        }
        other => bail!("Nothing to fix for {other}"),
    }
}

/// One step of "fix all": the powershell that makes the change inside the one elevated script,
/// throwing when it fails, and the line shown when it worked.
fn fix_step(paths: &Paths, id: &str) -> Result<(String, String)> {
    Ok(match id {
        "nvprofile" => {
            if rig::game_running() {
                bail!("Close the game first");
            }
            if let Some(name) = nvprofile_skip(gpu_vendor(paths)) {
                // not an NVIDIA card: never start the fix exe, the step is only a note
                (
                    format!("Write-Verbose {}", quote_ps(&format!("{name} card: the NVIDIA shader heap setting does not apply"))),
                    format!("{name} card: the NVIDIA shader heap setting does not apply."),
                )
            } else {
                (
                    format!(
                        "$p = Start-Process -FilePath {} -ArgumentList 'nvprofile' -WorkingDirectory {} -WindowStyle Hidden -Wait -PassThru; if ($p.ExitCode -ne 0 -and $p.ExitCode -ne 3) {{ throw 'nvprofile' }}",
                        quote_ps(&paths.exe.to_string_lossy()),
                        quote_ps(&paths.play.to_string_lossy())
                    ),
                    "The NVIDIA shader heap is raised.".into(),
                )
            }
        }
        "defender" => {
            let Some(dir) = rig::cache_dir(paths) else { bail!("The daily script names no cache folder") };
            (
                format!("Add-MpPreference -ExclusionPath {} -ErrorAction Stop", quote_ps(&dir.to_string_lossy())),
                "Defender skips the shader cache.".into(),
            )
        }
        "hags" => (
            format!("Set-ItemProperty -Path 'Registry::{GRAPHICS_KEY}' -Name HwSchMode -Type DWord -Value 2 -ErrorAction Stop"),
            "Hardware GPU scheduling is on.".into(),
        ),
        "pagefile" => {
            let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
            (
                format!(
                    "Set-ItemProperty -Path 'Registry::{MEMORY_KEY}' -Name PagingFiles -Type MultiString -Value '{drive}\\pagefile.sys 0 0' -ErrorAction Stop"
                ),
                "The pagefile is system managed.".into(),
            )
        }
        "tdr" => (tdr_fix(), format!("The GPU timeout is {TDR_SET} s.")),
        "firewall" => (firewall_fix(&firewall_exe(paths)), format!("Co-op hosting is allowed for {}.", firewall_name(paths))),
        other => bail!("Nothing to fix for {other}"),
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
        out.push(FixResult { ok: !failed, text: if failed { "Windows refused the change".into() } else { done }, id });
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
    fn a_refused_prompt_exits_cancelled() {
        let outer = elevated_outer("exit 0");
        assert!(outer.starts_with("$ErrorActionPreference = 'Stop'; try { $p = Start-Process powershell.exe -Verb RunAs"));
        assert!(outer.contains("'-Command','exit 0' } catch { exit 1223 }"));
        assert!(outer.ends_with("if (-not $p) { exit 1223 }; exit $p.ExitCode"));
    }

    #[test]
    fn the_driver_is_read_from_the_gpu_line() {
        let line = "gpu            ACME ACME Pixel 9000 (vendor 0x10de, device 0x2c05), driver 621.24; SM 6.8, 15995 MiB own memory";
        assert_eq!(gpu_driver_of(line), Some((VENDOR_NVIDIA, "621.24".into())));
        assert_eq!(gpu_driver_of("gpu  Card (vendor 0x1002, device 0x1), driver 32.0.21001.9024; x"), Some((VENDOR_AMD, "32.0.21001.9024".into())));
        assert_eq!(gpu_driver_of("settings  nothing"), None);
        assert_eq!(gpu_driver_of("gpu  Card (vendor 0x10de)"), None);
    }

    #[test]
    fn drivers_compare_against_the_vendor_minimum() {
        assert_eq!(driver_number("621.24"), Some((621, 24)));
        assert_eq!(driver_number("580"), Some((580, 0)));
        assert_eq!(driver_number("x.1"), None);
        assert_eq!(driver_verdict(VENDOR_NVIDIA, "621.24"), DriverVerdict::Fine);
        assert_eq!(driver_verdict(VENDOR_NVIDIA, "580.00"), DriverVerdict::Fine);
        assert_eq!(driver_verdict(VENDOR_NVIDIA, "579.99"), DriverVerdict::Old(580));
        assert_eq!(driver_verdict(VENDOR_NVIDIA, "566.36"), DriverVerdict::Old(580));
        assert_eq!(driver_verdict(VENDOR_NVIDIA, "beta"), DriverVerdict::Unknown);
        // no minimum for these: never a warning
        assert_eq!(driver_verdict(VENDOR_AMD, "1.0"), DriverVerdict::Unknown);
        assert_eq!(driver_verdict(0x1234, "1.0"), DriverVerdict::Unknown);
    }

    #[test]
    fn every_driver_row_has_a_known_page() {
        for (_, _, _, key) in DRIVER_MIN {
            assert!(page_url(key).is_some_and(|u| u.starts_with("https://")), "{key}");
        }
        assert_eq!(page_url("https://example.com"), None);
    }

    #[test]
    fn the_tdr_delay_is_read() {
        assert_eq!(tdr_state(None), Err(2));
        assert_eq!(tdr_state(Some(2)), Err(2));
        assert_eq!(tdr_state(Some(7)), Err(7));
        assert_eq!(tdr_state(Some(8)), Ok(8));
        assert_eq!(tdr_state(Some(60)), Ok(60));
        let text = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers\r\n    TdrDelay    REG_DWORD    0xa\r\n";
        assert_eq!(parse_reg_value(text, "TdrDelay").as_deref().and_then(dword), Some(10));
        assert!(tdr_fix().contains("-Name TdrDelay -Type DWord -Value 10"));
    }

    #[test]
    fn hags_wording_names_the_right_frame_generator() {
        let nv = hags_detail(Some(VENDOR_NVIDIA), Some(1));
        assert!(nv.contains("DLSS"), "{nv}");
        let amd = hags_detail(Some(VENDOR_AMD), Some(1));
        assert!(amd.contains("FSR") && !amd.contains("DLSS"), "{amd}");
        let intel = hags_detail(Some(VENDOR_INTEL), Some(1));
        assert!(intel.contains("XeFG") && !intel.contains("DLSS"), "{intel}");
        let unknown = hags_detail(None, Some(1));
        assert!(!unknown.contains("DLSS") && !unknown.contains("FSR") && !unknown.contains("XeFG"), "{unknown}");
        assert!(unknown.starts_with("Off:"));
        for v in [None, Some(VENDOR_NVIDIA), Some(VENDOR_AMD), Some(VENDOR_INTEL)] {
            assert!(hags_detail(v, None).contains("Left to Windows"), "{v:?}");
        }
        assert!(hags_detail(Some(VENDOR_AMD), Some(2)).starts_with("On."));
    }

    #[test]
    fn nvprofile_skip_only_for_non_nvidia() {
        assert_eq!(nvprofile_skip(Some(VENDOR_AMD)), Some("AMD"));
        assert_eq!(nvprofile_skip(Some(VENDOR_INTEL)), Some("Intel"));
        assert_eq!(nvprofile_skip(Some(VENDOR_NVIDIA)), None);
        assert_eq!(nvprofile_skip(None), None);
        assert_eq!(nvprofile_skip(Some(0x1234)), None);
    }

    #[test]
    fn powershell_quotes_are_doubled() {
        assert_eq!(quote_ps(r"C:\it's"), r"'C:\it''s'");
    }
}
