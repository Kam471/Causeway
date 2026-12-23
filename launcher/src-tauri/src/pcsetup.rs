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

/* ---- one bounded background system probe (OS, GPU, CPU, RAM) ---- */

/// How long a caller may wait for the background probe. A slow or missing CIM provider
/// costs at most this wait once; after that the result stays empty for the session.
pub const PROBE_BUDGET: std::time::Duration = std::time::Duration::from_secs(2);

const SYSTEM_PROBE_SCRIPT: &str = r#"$ErrorActionPreference = 'SilentlyContinue'
foreach ($o in Get-CimInstance Win32_OperatingSystem) { "OS`t$($o.Version)`t$($o.BuildNumber)" }
foreach ($v in Get-CimInstance Win32_VideoController) { $d = ''; try { $d = ([datetime]$v.DriverDate).ToString('yyyy-MM-dd') } catch { }; "GPU`t$($v.Name)`t$($v.DriverVersion)`t$d" }
foreach ($p in Get-CimInstance Win32_Processor) { "CPU`t$($p.Name)`t$($p.NumberOfCores)`t$($p.NumberOfLogicalProcessors)" }
"RAM`t$((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory)"
foreach ($m in Get-CimInstance Win32_PhysicalMemory) { "DIMM`t$($m.Capacity)`t$($m.Speed)`t$($m.ConfiguredClockSpeed)`t$($m.SMBIOSMemoryType)`t$($m.FormFactor)" }
"#;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DimmInfo {
    pub capacity_bytes: u64,
    /// rated speed, MT/s (Win32_PhysicalMemory Speed)
    pub speed: u32,
    /// the speed it actually runs at now, MT/s (ConfiguredClockSpeed)
    pub configured: u32,
    /// raw SMBIOS memory type: 26 = DDR4, 34 = DDR5
    pub smbios_type: u32,
    /// Win32_PhysicalMemory FormFactor: 8 = DIMM, 12 = SODIMM, else not a socketed stick
    pub form_factor: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuProbe {
    pub name: String,
    pub driver_version: String,
    /// driver date as yyyy-MM-dd, empty when windows did not say
    pub driver_date: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemProbe {
    /// windows version and build, e.g. 10.0.22631 (never a user or machine name)
    pub os_build: String,
    pub cpu_name: String,
    pub cores: u32,
    pub logical: u32,
    pub ram_bytes: u64,
    pub gpus: Vec<GpuProbe>,
    pub dimms: Vec<DimmInfo>,
}

fn probe_u32(f: &[&str], i: usize) -> u32 { f.get(i).and_then(|s| s.trim().parse().ok()).unwrap_or(0) }
fn probe_u64(f: &[&str], i: usize) -> u64 { f.get(i).and_then(|s| s.trim().parse().ok()).unwrap_or(0) }

/// One tabbed line per item from SYSTEM_PROBE_SCRIPT. Pure, so tests feed it synthetic text.
pub fn parse_system_probe(text: &str) -> SystemProbe {
    let mut p = SystemProbe::default();
    for line in text.lines() {
        let f: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
        match f.first().copied() {
            Some("OS") => {
                let v = f.get(1).map(|s| s.trim()).unwrap_or("");
                let b = f.get(2).map(|s| s.trim()).unwrap_or("");
                p.os_build = if !v.is_empty() { v.to_owned() } else { b.to_owned() };
            }
            Some("GPU") => p.gpus.push(GpuProbe {
                name: f.get(1).map(|s| s.trim()).unwrap_or("").to_owned(),
                driver_version: f.get(2).map(|s| s.trim()).unwrap_or("").to_owned(),
                driver_date: f.get(3).map(|s| s.trim()).unwrap_or("").to_owned(),
            }),
            Some("CPU") => {
                if p.cpu_name.is_empty() { p.cpu_name = f.get(1).map(|s| s.trim()).unwrap_or("").to_owned(); }
                p.cores += probe_u32(&f, 2);
                p.logical += probe_u32(&f, 3);
            }
            Some("RAM") => p.ram_bytes = probe_u64(&f, 1),
            Some("DIMM") => p.dimms.push(DimmInfo {
                capacity_bytes: probe_u64(&f, 1),
                speed: probe_u32(&f, 2),
                configured: probe_u32(&f, 3),
                smbios_type: probe_u32(&f, 4),
                form_factor: probe_u32(&f, 5),
            }),
            _ => {}
        }
    }
    p
}

/// The card the log should name: a real discrete-looking card over a virtual adapter.
pub fn primary_gpu(p: &SystemProbe) -> Option<&GpuProbe> {
    fn rank(g: &GpuProbe) -> (bool, bool) {
        let n = g.name.to_lowercase();
        let virtual_adapter = n.contains("virtual") || n.contains("parsec") || n.contains("remote display");
        (!virtual_adapter && crate::autoset::vendor_of(&g.name, "") != "other", is_discrete_gpu(&g.name))
    }
    p.gpus.iter().filter(|g| !g.name.is_empty()).max_by_key(|g| rank(g))
}

struct ProbeState {
    started: bool,
    done: bool,
    rx: Option<std::sync::mpsc::Receiver<SystemProbe>>,
    result: Option<SystemProbe>,
}

static SYSTEM_PROBE: std::sync::OnceLock<std::sync::Mutex<ProbeState>> = std::sync::OnceLock::new();

fn probe_state() -> &'static std::sync::Mutex<ProbeState> {
    SYSTEM_PROBE.get_or_init(|| std::sync::Mutex::new(ProbeState { started: false, done: false, rx: None, result: None }))
}

fn ensure_probe_started(state: &mut ProbeState) {
    if state.started { return; }
    state.started = true;
    let (tx, rx) = std::sync::mpsc::channel();
    state.rx = Some(rx);
    std::thread::spawn(move || {
        let text = run("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", SYSTEM_PROBE_SCRIPT]).unwrap_or_default();
        let _ = tx.send(parse_system_probe(&text));
    });
}

fn poll_probe(state: &mut ProbeState, budget: Option<std::time::Duration>) -> Option<SystemProbe> {
    if state.done { return state.result.clone(); }
    ensure_probe_started(state);
    let rx = state.rx.take()?;
    match budget {
        None => match rx.try_recv() {
            Ok(found) => { state.done = true; state.result = Some(found); }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.rx = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => state.done = true,
        },
        Some(limit) => match rx.recv_timeout(limit) {
            Ok(found) => { state.done = true; state.result = Some(found); }
            // the budget is spent (or the worker died): skip silently from now on
            Err(_) => state.done = true,
        },
    }
    state.result.clone()
}

/// Starts the probe in the background (once). Never waits for it.
pub fn warm_system_probe() {
    if let Ok(mut state) = probe_state().lock() { ensure_probe_started(&mut state); }
}

/// The probe result when it is already here; None while it runs or after it timed out.
/// This is the call the Play path makes: try_lock plus try_recv can never block a launch.
pub fn cached_system_probe() -> Option<SystemProbe> {
    let mut state = probe_state().try_lock().ok()?;
    poll_probe(&mut state, None)
}

/// Waits up to `budget` for the probe (the PC setup page only, budget 2 s).
pub fn system_probe_wait(budget: std::time::Duration) -> Option<SystemProbe> {
    let mut state = probe_state().lock().ok()?;
    poll_probe(&mut state, Some(budget))
}

/* ---- memory speed verdict ---- */

pub const SMBIOS_DDR4: u32 = 26;
pub const SMBIOS_DDR5: u32 = 34;
pub const FORM_FACTOR_DIMM: u32 = 8;
pub const FORM_FACTOR_SODIMM: u32 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemorySpeed {
    pub configured: u32,
    pub rated: u32,
    pub total_bytes: u64,
    pub warn: bool,
}

/// The verdict for the socketed sticks: None means say nothing (soldered, unknown,
/// or windows never reported a configured speed). Warns when the running speed is
/// clearly below the rated one (< 90%), or at the slow baseline for the generation
/// (DDR5 at or under 4800, DDR4 at or under 2400 MT/s).
pub fn memory_speed(dimms: &[DimmInfo]) -> Option<MemorySpeed> {
    let eligible: Vec<&DimmInfo> = dimms
        .iter()
        .filter(|d| d.configured > 0 && (d.form_factor == FORM_FACTOR_DIMM || d.form_factor == FORM_FACTOR_SODIMM))
        .collect();
    let slowest = eligible.iter().min_by_key(|d| (d.configured, d.speed)).copied()?;
    let configured = slowest.configured;
    let rated = slowest.speed;
    let warn = (slowest.smbios_type == SMBIOS_DDR5 && configured <= 4800)
        || (slowest.smbios_type == SMBIOS_DDR4 && configured <= 2400)
        || (rated > 0 && configured * 100 < rated * 90);
    Some(MemorySpeed { configured, rated, total_bytes: eligible.iter().map(|d| d.capacity_bytes).sum(), warn })
}

pub fn memory_speed_detail(m: &MemorySpeed) -> String {
    let gb = (m.total_bytes + (1u64 << 29)) >> 30;
    let rated = if m.rated > 0 { format!(" (rated {} MT/s)", m.rated) } else { String::new() };
    if m.warn {
        format!("RAM ({gb} GB in socketed sticks) runs at {} MT/s{rated}. Faster memory helps CPU-limited scenes. To try it: restart the PC, enter BIOS setup (usually Del or F2 while it starts), look for XMP on Intel boards or EXPO on AMD boards, enable that memory profile, then save and exit. Windows and Causeway can not change that setting for you.", m.configured)
    } else {
        format!("RAM ({gb} GB in socketed sticks) runs at {} MT/s{rated}.", m.configured)
    }
}

/* ---- driver age verdict (AMD / Intel discrete only) ---- */

pub const DRIVER_AGE_WARN_DAYS: i64 = 180;

pub fn parse_driver_date(text: &str) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").ok()
}

/// A discrete card, not integrated graphics: AMD Radeon RX/Pro/HD, Intel Arc.
pub fn is_discrete_gpu(name: &str) -> bool {
    let n = name.to_lowercase();
    if n.contains("radeon") {
        return n.contains("radeon rx") || n.contains("radeon pro") || n.contains("radeon hd") || n.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t == "rx");
    }
    // Intel Arc laptop graphics (130T/140T class) is integrated, not a discrete card
    n.contains("arc") && !n.contains("130t") && !n.contains("140t")
}

/// Days since the driver date, when this is an AMD or Intel discrete card older than
/// DRIVER_AGE_WARN_DAYS. NVIDIA keeps its own minimum logic in driver_verdict; an
/// unparseable or future date is never a warning.
pub fn driver_age_days(vendor: u32, gpu_name: &str, driver_date: Option<chrono::NaiveDate>, today: chrono::NaiveDate) -> Option<i64> {
    if vendor != VENDOR_AMD && vendor != VENDOR_INTEL { return None; }
    if !is_discrete_gpu(gpu_name) { return None; }
    let days = (today - driver_date?).num_days();
    (days > DRIVER_AGE_WARN_DAYS).then_some(days)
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
const DEFENDER_PROCESS_MARKER: &str = ".causeway-defender-process-excluded";

/// Whether the marker file names `exe` as the game layer path already excluded from Defender's
/// process scans (adapted from larp-rtx `c5d6ac55`: a process exclusion skips the files that
/// program opens, while other programs' access to them is still scanned).
fn defender_process_marked(exe: &Path, marker: &Path) -> bool {
    std::fs::read_to_string(marker)
        .ok()
        .is_some_and(|text| text.lines().next().is_some_and(|line| line.trim() == exe.to_string_lossy()))
}

fn defender_process_check(paths: &Paths, cache: Option<&Path>) -> Check {
    let title = "Defender and the game process";
    if !paths.found || !paths.exe.is_file() {
        return Check::new("defender-process", title, Tone::Info, "The game layer executable was not found.");
    }
    let Some(dir) = cache else {
        return Check::new("defender-process", title, Tone::Info, "The daily script names no cache folder.");
    };
    if defender_process_marked(&paths.exe, &dir.join(DEFENDER_PROCESS_MARKER)) {
        return Check::new(
            "defender-process",
            title,
            Tone::Ok,
            format!("Excluded from Windows Defender process scans (set from this launcher): {}.", paths.exe_name()),
        );
    }
    Check::new(
        "defender-process",
        title,
        Tone::Info,
        format!(
            "Defender scans the game files {} reads and the shader cache it writes. A process exclusion makes Defender skip the files {} itself opens; other programs' access is still scanned. Windows asks for administrator rights once.",
            paths.exe_name(),
            paths.exe_name()
        ),
    )
    .fix("Exclude the game", true, false)
}

fn check_defender_process(paths: &Paths) -> Check {
    defender_process_check(paths, rig::cache_dir(paths).as_deref())
}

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

/// Commit limit recommended for shader compilation (RAM plus pagefile), in MiB.
pub const MIN_PAGEFILE_MIB: u64 = 24_576;
const PAGEFILE_SMALLEST_MIB: u64 = 16_384;
const PAGEFILE_LARGEST_MIB: u64 = 32_768;
const PAGEFILE_FREE_MARGIN_MIB: u64 = 8_192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagefilePlan {
    pub drive: char,
    pub initial_mib: u64,
    pub max_mib: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagefileLowDisk {
    pub drive: char,
    pub free_mib: u64,
    pub needed_mib: u64,
}

fn pagefile_gb(mib: u64) -> String {
    if mib % 1024 == 0 {
        (mib / 1024).to_string()
    } else {
        format!("{:.1}", mib as f64 / 1024.0)
    }
}

/// Initial and maximum size of a fixed paging file, in MiB: RAM plus the initial
/// size reaches 32 GB, never below 16 GB, and the maximum stays at least 32 GB.
pub fn pagefile_size_for(ram_mib: u64) -> (u64, u64) {
    let initial_mib = PAGEFILE_LARGEST_MIB
        .saturating_sub(ram_mib)
        .clamp(PAGEFILE_SMALLEST_MIB, PAGEFILE_LARGEST_MIB);
    (initial_mib, initial_mib.max(PAGEFILE_LARGEST_MIB))
}

/// Plans a fixed-size pagefile for `drive`, refusing when it would leave under 8 GB free.
pub fn pagefile_plan(
    drive: char,
    ram_mib: u64,
    free_mib: u64,
) -> std::result::Result<PagefilePlan, PagefileLowDisk> {
    let (initial_mib, max_mib) = pagefile_size_for(ram_mib);
    let drive = drive.to_ascii_uppercase();
    let needed_mib = max_mib + PAGEFILE_FREE_MARGIN_MIB;
    if free_mib < needed_mib {
        return Err(PagefileLowDisk {
            drive,
            free_mib,
            needed_mib,
        });
    }
    Ok(PagefilePlan {
        drive,
        initial_mib,
        max_mib,
    })
}

impl PagefilePlan {
    pub fn summary(&self) -> String {
        format!(
            "Pagefile set to {}-{} GB on {}: - reboot Windows once to apply",
            pagefile_gb(self.initial_mib),
            pagefile_gb(self.max_mib),
            self.drive
        )
    }
}

impl PagefileLowDisk {
    pub fn summary(&self) -> String {
        format!(
            "Pagefile not changed: {}: has {} GB free and the fix needs {} GB. Free up space, or set the pagefile yourself in Windows.",
            self.drive,
            pagefile_gb(self.free_mib),
            pagefile_gb(self.needed_mib)
        )
    }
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

/// A fixed-size entry already written for `drive`, if `PagingFiles` holds one.
fn parse_fixed_pagefile(data: &str, drive: char) -> Option<PagefilePlan> {
    let want = drive.to_ascii_uppercase();
    for entry in data
        .split("\\0")
        .flat_map(|part| part.split('\0'))
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
    {
        let path = entry.strip_prefix(r"\??\").unwrap_or(entry);
        let mut chars = path.chars();
        let Some(d) = chars.next() else { continue };
        if chars.next() != Some(':') || !d.eq_ignore_ascii_case(&want) {
            continue;
        }
        let fields: Vec<&str> = path.split_whitespace().collect();
        if fields.len() < 3 {
            continue;
        }
        let Ok(initial_mib) = fields[fields.len() - 2].parse::<u64>() else { continue };
        let Ok(max_mib) = fields[fields.len() - 1].parse::<u64>() else { continue };
        if initial_mib > 0 && max_mib >= initial_mib {
            return Some(PagefilePlan {
                drive: d.to_ascii_uppercase(),
                initial_mib,
                max_mib,
            });
        }
    }
    None
}

fn pagefile_entry(plan: PagefilePlan) -> String {
    format!("{}:\\pagefile.sys {} {}", plan.drive, plan.initial_mib, plan.max_mib)
}

fn pagefile_script(plan: PagefilePlan) -> String {
    format!(
        "Set-ItemProperty -Path 'Registry::{MEMORY_KEY}' -Name PagingFiles -Type MultiString -Value '{}' -ErrorAction Stop",
        pagefile_entry(plan)
    )
}

fn system_drive() -> char {
    std::env::var("SystemDrive")
        .ok()
        .and_then(|s| s.trim().chars().next())
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or('C')
}

fn memory_status_mib() -> Option<(u64, u64)> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some((status.ullTotalPageFile >> 20, status.ullTotalPhys >> 20))
}

fn disk_free_mib(drive: char) -> Option<u64> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let root = HSTRING::from(format!("{drive}:\\"));
    let mut free = 0u64;
    unsafe { GetDiskFreeSpaceExW(&root, None, None, Some(&mut free)) }.ok()?;
    Some(free >> 20)
}

fn pagefile_plan_now() -> Result<PagefilePlan> {
    let (_, ram_mib) = memory_status_mib().context("Could not read this PC's memory size")?;
    let drive = system_drive();
    let free_mib = disk_free_mib(drive).context("Could not read free space on the system drive")?;
    pagefile_plan(drive, ram_mib, free_mib).map_err(|low| anyhow::anyhow!(low.summary()))
}

/// Rates the Windows commit limit (RAM plus pagefile) against the 24 GB shader
/// compilation need. A fixed pagefile already written for the system drive turns
/// the warning into a reboot reminder.
pub fn pagefile_check(commit_mib: u64, ram_mib: u64, configured: Option<PagefilePlan>) -> Check {
    let title = "Windows pagefile";
    let gb = |mib: u64| format!("{:.1}", mib as f64 / 1024.0);
    if commit_mib >= MIN_PAGEFILE_MIB {
        return Check::new(
            "pagefile",
            title,
            Tone::Ok,
            format!("Total commit limit ({commit_mib} MiB) meets the 24 GB recommendation for shader compilation."),
        );
    }
    if let Some(plan) = configured.filter(|plan| ram_mib + plan.initial_mib >= MIN_PAGEFILE_MIB) {
        return Check::new(
            "pagefile",
            title,
            Tone::Info,
            format!(
                "{} The commit limit is still {} GB. After the restart it is at least {} GB, enough for shader compilation. Reboot Windows once to apply.",
                plan.summary(),
                gb(commit_mib),
                gb(ram_mib + plan.initial_mib)
            ),
        );
    }
    Check::new(
        "pagefile",
        title,
        Tone::Warn,
        format!(
            "Low commit limit ({} GB): Windows can hand out only RAM + pagefile ({commit_mib} MiB here, the commit limit). Compiling the game's shaders needs about 24 GB; below that the game can crash with out-of-memory. Set pagefile sets a 16-32 GB pagefile on the system drive and keeps 8 GB of disk free; reboot once afterwards.",
            gb(commit_mib)
        ),
    )
    .fix("Set pagefile (16-32 GB)", true, true)
}

fn check_pagefile() -> Check {
    let title = "Windows pagefile";
    let data = reg_value(MEMORY_KEY, "PagingFiles");
    if let Some((commit_mib, ram_mib)) = memory_status_mib() {
        let drive = system_drive();
        let configured = data.as_deref().and_then(|d| parse_fixed_pagefile(d, drive));
        return pagefile_check(commit_mib, ram_mib, configured);
    }
    match data.map(|d| parse_pagefile(&d)) {
        Some(Pagefile::Managed) => Check::new("pagefile", title, Tone::Info, "System managed, but the Windows commit limit could not be read."),
        Some(Pagefile::Custom(mb)) if mb >= 16384 => Check::new("pagefile", title, Tone::Info, format!("Custom, up to {} GB; the Windows commit limit could not be read.", mb / 1024)),
        Some(Pagefile::Custom(mb)) => Check::new(
            "pagefile",
            title,
            Tone::Bad,
            format!("Custom and small (up to {} GB). Shader builds and the game can crash when it runs out.", mb / 1024),
        )
        .fix("Set pagefile (16-32 GB)", true, true),
        Some(Pagefile::None) => Check::new("pagefile", title, Tone::Bad, "Off. The game needs one: crashes are likely.").fix("Set pagefile (16-32 GB)", true, true),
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
const OVERLAYS: &[(&str, &str)] = &[
    ("rtss.exe", "RivaTuner"),
    ("msiafterburner.exe", "MSI Afterburner"),
    ("discord.exe", "Discord"),
    ("gameoverlayui.exe", "Steam"),
    ("obs64.exe", "OBS"),
    ("nvidia overlay.exe", "NVIDIA"),
    ("nvcontainer.exe", "NVIDIA"),
];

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

fn proxy_check(exists: impl Fn(&str) -> bool) -> Option<Check> {
    // Report only the names in this fixed list. A file being present
    // neither proves that it was loaded nor identifies the mod behind it.
    let proxies = [
        "dxgi.dll", "dinput8.dll", "winmm.dll", "version.dll", "xinput1_3.dll", "xinput1_4.dll", "dsound.dll",
    ];
    let present: Vec<_> = proxies.into_iter().filter(|name| exists(name)).collect();
    if present.is_empty() {
        return None;
    }
    Some(Check::new(
        "proxy-libraries",
        "Game libraries",
        Tone::Info,
        format!(
            "Files beside the game include {}. Solo play skips VISE and native mods but leaves these files in place. VI-Ultrawide uses dxgi.dll.",
            present.join(", ")
        ),
    ))
}

fn foreign_check(paths: &Paths) -> Option<Check> {
    let scan = crate::foreign::scan(&paths.play);
    if scan.is_empty() {
        return None;
    }
    Some(Check::new("foreign-files", "Files not part of Causeway", Tone::Warn, crate::foreign::describe(&scan)).fix("Move them aside", false, false))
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
pub fn log_gpu(paths: &Paths) -> Option<(u32, String)> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(&paths.log).ok()?.take(256 * 1024).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    text.lines().find_map(|l| gpu_driver_of(&crate::model::strip_ansi(l)))
}

/// Intel Arc A750 / A770 driver 32.0.101.9261 has a known graphics regression (clancy-larp 56905c6d).
pub fn intel_arc_known_bad_driver(vendor: u32, gpu_name: &str, driver: &str) -> bool {
    if vendor != VENDOR_INTEL {
        return false;
    }
    let n = gpu_name.to_ascii_lowercase();
    let is_alchemist_a7 = n.contains("arc") && (n.contains("a750") || n.contains("a770"));
    is_alchemist_a7 && driver.trim().starts_with("32.0.101.9261")
}

fn check_driver(paths: &Paths) -> Check {
    let title = "Graphics driver";
    let Some((vendor, driver)) = log_gpu(paths) else {
        return Check::new("driver", title, Tone::Info, "Read from the game's log: it shows after the first start.");
    };
    let entry = DRIVER_MIN.iter().find(|(v, ..)| *v == vendor);
    let name = entry.map_or("Your", |e| e.1);
    let page = entry.map(|e| e.3);
    if let Some(probe) = cached_system_probe()
        && let Some(gpu) = probe.gpus.iter().find(|g| intel_arc_known_bad_driver(vendor, &g.name, &driver))
    {
        let check = Check::new(
            "driver",
            title,
            Tone::Warn,
            format!("{} driver {driver} has a known issue on Intel Arc A750/A770. Roll back or update to a newer driver from Intel.", gpu.name),
        );
        return match page { Some(key) => check.link(key), None => check };
    }
    // AMD/Intel discrete only: a driver date over 180 days old warns (never blocks).
    // NVIDIA keeps driver_verdict below as its only line; no second hard minimum is added.
    let aged = cached_system_probe().and_then(|probe| {
        let gpu = probe.gpus.iter().find(|g| crate::autoset::vendor_of(&g.name, "") == name.to_lowercase());
        let gpu = gpu?;
        let date = parse_driver_date(&gpu.driver_date)?;
        driver_age_days(vendor, &gpu.name, Some(date), chrono::Local::now().date_naive()).map(|days| (gpu.driver_date.clone(), days))
    });
    if let Some((date, days)) = aged {
        let check = Check::new(
            "driver",
            title,
            Tone::Warn,
            format!("{name} driver {driver} is from {date} ({days} days old). A newer driver from the vendor page often fixes crashes and frame generation trouble."),
        );
        return match page { Some(key) => check.link(key), None => check };
    }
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

/// Memory speed from the cached probe: no row at all when the probe is missing, timed
/// out, or the sticks are soldered/unknown (memory_speed decides). Advisory only.
fn check_memory_speed() -> Option<Check> {
    let probe = cached_system_probe()?;
    let speed = memory_speed(&probe.dimms)?;
    let title = "Memory speed (XMP/EXPO)";
    Some(if speed.warn {
        Check::new("memory-speed", title, Tone::Warn, memory_speed_detail(&speed))
    } else {
        Check::new("memory-speed", title, Tone::Ok, memory_speed_detail(&speed))
    })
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
    // the one bounded wait (2 s, once; the result is cached for the session)
    warm_system_probe();
    let _ = system_probe_wait(PROBE_BUDGET);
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
        check_defender_process(paths),
        check_apps(&procs),
        check_disk(paths),
    ];
    if let Some(memory) = check_memory_speed() {
        checks.insert(2, memory);
    }
    checks.extend(firewall);
    if paths.found && let Some(check) = proxy_check(|name| paths.bin.join(name).is_file()) {
        checks.push(check);
    }
    if paths.found && let Some(check) = foreign_check(paths) {
        checks.push(check);
    }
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
        "defender-process" => {
            let Some(dir) = rig::cache_dir(paths) else { bail!("The daily script names no cache folder") };
            if !paths.exe.is_file() {
                bail!("The game layer executable was not found");
            }
            let exe = paths.exe.to_string_lossy();
            let code = elevated(&format!("Add-MpPreference -ExclusionProcess {}", quote_ps(&exe)))?;
            if code != 0 {
                bail!("Defender refused the exclusion (exit {code})");
            }
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(DEFENDER_PROCESS_MARKER), format!("{exe}\n"));
            Ok(format!("Defender now skips files {} opens.", paths.exe_name()))
        }
        "hags" => {
            let code = elevated(&format!("Set-ItemProperty -Path 'Registry::{GRAPHICS_KEY}' -Name HwSchMode -Type DWord -Value 2"))?;
            if code != 0 {
                bail!("Windows refused the change (exit {code})");
            }
            Ok("Hardware GPU scheduling is on. Restart Windows to use it.".into())
        }
        "pagefile" => {
            let plan = pagefile_plan_now()?;
            let code = elevated(&pagefile_script(plan))?;
            if code != 0 {
                bail!("Windows refused the change (exit {code})");
            }
            Ok(format!("{} Restart Windows to use it.", plan.summary()))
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
        "foreign-files" => return crate::foreign::move_aside(paths),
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
        "defender-process" => {
            let Some(_dir) = rig::cache_dir(paths) else { bail!("The daily script names no cache folder") };
            if !paths.exe.is_file() {
                bail!("The game layer executable was not found");
            }
            (
                format!("Add-MpPreference -ExclusionProcess {} -ErrorAction Stop", quote_ps(&paths.exe.to_string_lossy())),
                format!("Defender skips files {} opens.", paths.exe_name()),
            )
        }
        "hags" => (
            format!("Set-ItemProperty -Path 'Registry::{GRAPHICS_KEY}' -Name HwSchMode -Type DWord -Value 2 -ErrorAction Stop"),
            "Hardware GPU scheduling is on.".into(),
        ),
        "pagefile" => {
            let plan = pagefile_plan_now()?;
            (
                pagefile_script(plan),
                format!(
                    "Pagefile set to {}-{} GB on {}:.",
                    pagefile_gb(plan.initial_mib),
                    pagefile_gb(plan.max_mib),
                    plan.drive
                ),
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
        // Moving foreign files aside is a plain reversible move; never part of
        // the elevated script.
        if id == "foreign-files" {
            out.push(match crate::foreign::move_aside(paths) {
                Ok(text) => FixResult { id: id.clone(), ok: true, text },
                Err(e) => FixResult { id: id.clone(), ok: false, text: format!("{e:#}") },
            });
            continue;
        }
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
    fn game_library_list_is_fixed_optional_and_read_only() {
        assert!(proxy_check(|_| false).is_none());
        let check = proxy_check(|name| matches!(name, "dxgi.dll" | "winmm.dll")).unwrap();
        assert_eq!(check.tone, Tone::Info);
        assert!(check.detail.contains("dxgi.dll, winmm.dll"));
        assert!(check.fix.is_none() && !check.admin && !check.reboot);
    }

    #[test]
    fn foreign_files_row_is_a_warning_with_a_reversible_fix() {
        let root = std::env::temp_dir().join(format!("causeway-foreign-pcsetup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let play = root.join("play");
        std::fs::create_dir_all(play.join("bin")).unwrap();
        let paths = Paths::at(root.clone());
        assert!(foreign_check(&paths).is_none());
        std::fs::write(play.join("bin").join("OptiScaler.ini"), b"").unwrap();
        let check = foreign_check(&paths).expect("foreign row");
        assert_eq!(check.id, "foreign-files");
        assert_eq!(check.tone, Tone::Warn);
        assert!(check.detail.contains("OptiScaler") && check.detail.contains("bin\\OptiScaler.ini"), "{}", check.detail);
        assert_eq!(check.fix, Some("Move them aside"));
        assert!(!check.admin && !check.reboot);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn defender_process_row_is_optional_and_tracks_the_excluded_exe() {
        let root = std::env::temp_dir().join(format!("causeway-defender-pcsetup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("play").join("bin");
        let cache = root.join("cache");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(bin.join("launch-200-fix.ps1"), b"").unwrap();
        std::fs::write(bin.join("larp-200-fix.exe"), b"").unwrap();
        let paths = Paths::at(root.clone());
        let fresh = defender_process_check(&paths, Some(&cache));
        assert_eq!(fresh.id, "defender-process");
        assert_eq!(fresh.tone, Tone::Info);
        assert_eq!(fresh.fix, Some("Exclude the game"));
        assert!(fresh.admin && !fresh.reboot);
        assert!(fresh.detail.contains("larp-200-fix.exe"), "{}", fresh.detail);
        // A marker naming another path (a moved folder) asks again.
        let marker = cache.join(DEFENDER_PROCESS_MARKER);
        std::fs::write(&marker, "D:\\Old\\play\\bin\\larp-200-fix.exe\n").unwrap();
        assert_eq!(defender_process_check(&paths, Some(&cache)).tone, Tone::Info);
        std::fs::write(&marker, format!("{}\n", paths.exe.display())).unwrap();
        let done = defender_process_check(&paths, Some(&cache));
        assert_eq!(done.tone, Tone::Ok);
        assert!(done.fix.is_none() && done.detail.contains("larp-200-fix.exe"));
        assert_eq!(defender_process_check(&paths, None).tone, Tone::Info);
        std::fs::remove_file(paths.exe.as_path()).unwrap();
        assert_eq!(defender_process_check(&paths, Some(&cache)).tone, Tone::Info);
        let _ = std::fs::remove_dir_all(&root);
    }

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
        let fixed = parse_fixed_pagefile(r"C:\pagefile.sys 24576 32768", 'c').unwrap();
        assert_eq!(fixed, PagefilePlan { drive: 'C', initial_mib: 24_576, max_mib: 32_768 });
        assert_eq!(parse_fixed_pagefile(r"?:\pagefile.sys", 'C'), None);
        assert_eq!(parse_fixed_pagefile(r"C:\pagefile.sys 0 0", 'C'), None);
        assert_eq!(parse_fixed_pagefile(r"\??\C:\pagefile.sys 2048 4096", 'C').unwrap().initial_mib, 2048);
        assert_eq!(parse_fixed_pagefile(r"D:\pagefile.sys 16384 32768", 'C'), None);
        let multi = parse_fixed_pagefile(r"D:\pagefile.sys 0 0\0C:\pagefile.sys 16384 32768", 'C').unwrap();
        assert_eq!(multi, PagefilePlan { drive: 'C', initial_mib: 16_384, max_mib: 32_768 });
    }

    #[test]
    fn pagefile_sizes_top_ram_up_to_32_gb_and_never_go_below_16_gb() {
        for (ram_mib, initial_mib) in [
            (0, 32_768),
            (3_950, 28_818),
            (8_192, 24_576),
            (7_990, 24_778),
            (16_384, 16_384),
            (16_300, 16_468),
            (16_385, 16_384),
            (32_768, 16_384),
            (65_536, 16_384),
            (u64::MAX, 16_384),
        ] {
            assert_eq!(
                pagefile_size_for(ram_mib),
                (initial_mib, 32_768),
                "{ram_mib}"
            );
        }
        for ram_mib in (0..=70_000).step_by(37) {
            let (initial, max) = pagefile_size_for(ram_mib);
            assert!((16_384..=32_768).contains(&initial), "{ram_mib}");
            assert_eq!(max, 32_768, "{ram_mib}");
            assert!(ram_mib.saturating_add(initial) >= 32_768, "{ram_mib}");
        }
    }

    #[test]
    fn pagefile_plan_refuses_when_the_drive_would_keep_less_than_8_gb_free() {
        let needed_mib = 32_768 + 8_192;
        for free_mib in [0, 1, 20_000, 32_768, needed_mib - 1] {
            assert_eq!(
                pagefile_plan('c', 16_384, free_mib),
                Err(PagefileLowDisk { drive: 'C', free_mib, needed_mib }),
                "{free_mib}"
            );
        }
        for free_mib in [needed_mib, needed_mib + 1, 500_000] {
            assert_eq!(
                pagefile_plan('c', 16_384, free_mib),
                Ok(PagefilePlan { drive: 'C', initial_mib: 16_384, max_mib: 32_768 }),
                "{free_mib}"
            );
        }
        assert_eq!(
            pagefile_plan('D', 8_192, needed_mib),
            Ok(PagefilePlan { drive: 'D', initial_mib: 24_576, max_mib: 32_768 })
        );
        assert_eq!(
            PagefileLowDisk { drive: 'C', free_mib: 21_504, needed_mib }.summary(),
            "Pagefile not changed: C: has 21 GB free and the fix needs 40 GB. Free up space, or set the pagefile yourself in Windows."
        );
        assert_eq!(
            PagefilePlan { drive: 'C', initial_mib: 16_384, max_mib: 32_768 }.summary(),
            "Pagefile set to 16-32 GB on C: - reboot Windows once to apply"
        );
    }

    #[test]
    fn pagefile_check_warns_explains_and_turns_into_a_reboot_reminder_once_fixed() {
        let low = pagefile_check(18_432, 16_384, None);
        assert_eq!(low.id, "pagefile");
        assert_eq!(low.title, "Windows pagefile");
        assert_eq!(low.tone, Tone::Warn);
        assert_eq!(low.fix, Some("Set pagefile (16-32 GB)"));
        assert!(low.admin && low.reboot);
        for part in [
            "Low commit limit (18.0 GB)",
            "RAM + pagefile (18432 MiB here, the commit limit)",
            "shaders needs about 24 GB",
            "crash with out-of-memory",
            "16-32 GB pagefile on the system drive",
            "keeps 8 GB of disk free",
            "reboot once",
        ] {
            assert!(low.detail.contains(part), "{}", low.detail);
        }

        let planned = pagefile_plan('C', 16_384, 500_000).ok();
        let pending = pagefile_check(18_432, 16_384, planned);
        assert_eq!(pending.id, "pagefile");
        assert_eq!(pending.tone, Tone::Info);
        assert!(pending.fix.is_none());
        assert!(pending.detail.contains("Pagefile set to 16-32 GB on C:"), "{}", pending.detail);
        assert!(pending.detail.contains("still 18.0 GB"), "{}", pending.detail);
        assert!(pending.detail.contains("at least 32.0 GB"), "{}", pending.detail);
        assert!(pending.detail.contains("Reboot Windows once to apply"), "{}", pending.detail);

        let too_small = Some(PagefilePlan { drive: 'C', initial_mib: 2048, max_mib: 4096 });
        assert_eq!(pagefile_check(18_432, 16_384, too_small).tone, Tone::Warn);
        assert_eq!(pagefile_check(18_432, 0, planned).tone, Tone::Warn);

        let fine = pagefile_check(24_576, 16_384, planned);
        assert_eq!(fine.tone, Tone::Ok);
        assert!(fine.detail.contains("Total commit limit (24576 MiB) meets the 24 GB"), "{}", fine.detail);
        assert!(pagefile_check(32_768, 16_384, None).tone == Tone::Ok);
        assert!(pagefile_script(PagefilePlan { drive: 'C', initial_mib: 16_384, max_mib: 32_768 })
            .contains("Value 'C:\\pagefile.sys 16384 32768'"));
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

    fn dimm(speed: u32, configured: u32, smbios: u32, form: u32) -> DimmInfo {
        DimmInfo { capacity_bytes: 8 * 1024 * 1024 * 1024, speed, configured, smbios_type: smbios, form_factor: form }
    }

    #[test]
    fn memory_speed_warns_only_below_rated_or_baseline() {
        // at rated speed: fine
        let fine = memory_speed(&[dimm(6000, 6000, SMBIOS_DDR5, FORM_FACTOR_DIMM)]).unwrap();
        assert!(!fine.warn && fine.configured == 6000);
        // clearly below rated (4800 of 6000 = 80%): warn, also the DDR5 baseline
        assert!(memory_speed(&[dimm(6000, 4800, SMBIOS_DDR5, FORM_FACTOR_DIMM)]).unwrap().warn);
        // just above 90% with a rated of 6400: fine
        assert!(!memory_speed(&[dimm(6400, 6000, SMBIOS_DDR5, FORM_FACTOR_DIMM)]).unwrap().warn);
        // DDR4 at its 2400 baseline warns; 2666 of a 3200 rating (83%) warns too
        assert!(memory_speed(&[dimm(3200, 2400, SMBIOS_DDR4, FORM_FACTOR_SODIMM)]).unwrap().warn);
        assert!(memory_speed(&[dimm(3200, 2666, SMBIOS_DDR4, FORM_FACTOR_DIMM)]).unwrap().warn);
        // the slowest stick decides
        let mixed = memory_speed(&[dimm(6000, 6000, SMBIOS_DDR5, FORM_FACTOR_DIMM), dimm(6000, 4800, SMBIOS_DDR5, FORM_FACTOR_DIMM)]).unwrap();
        assert!(mixed.warn && mixed.total_bytes == 16 * 1024 * 1024 * 1024);
    }

    #[test]
    fn memory_speed_skips_soldered_unknown_and_missing() {
        assert_eq!(memory_speed(&[]), None);
        // unknown form factor (0): no verdict, however slow
        assert_eq!(memory_speed(&[dimm(6000, 4800, SMBIOS_DDR5, 0)]), None);
        // soldered-style form factor (BGA 22): skipped
        assert_eq!(memory_speed(&[dimm(6000, 4800, SMBIOS_DDR5, 22)]), None);
        // LPDDR type on a DIMM-shaped report does not take the DDR5 baseline rule
        let lp = memory_speed(&[dimm(8533, 8533, 35, FORM_FACTOR_DIMM)]).unwrap();
        assert!(!lp.warn);
        // no configured speed reported: nothing to judge
        assert_eq!(memory_speed(&[dimm(6000, 0, SMBIOS_DDR5, FORM_FACTOR_DIMM)]), None);
    }

    #[test]
    fn memory_speed_words_name_xmp_and_expo() {
        let m = memory_speed(&[dimm(6000, 4800, SMBIOS_DDR5, FORM_FACTOR_DIMM)]).unwrap();
        let detail = memory_speed_detail(&m);
        assert!(detail.contains("4800") && detail.contains("6000"), "{detail}");
        assert!(detail.contains("XMP") && detail.contains("EXPO"), "{detail}");
        assert!(detail.contains("BIOS"), "{detail}");
    }

    #[test]
    fn driver_age_warns_only_for_old_discrete_amd_and_intel() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let old = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let recent = chrono::NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let edge = chrono::NaiveDate::from_ymd_opt(2026, 6, 16).unwrap(); // 182 days before Dec 15
        // AMD discrete, old: warns with the day count
        assert_eq!(driver_age_days(VENDOR_AMD, "AMD Radeon RX 7800 XT", Some(old), today), Some(348));
        // Intel Arc, old: warns
        assert!(driver_age_days(VENDOR_INTEL, "Intel(R) Arc(TM) A770 Graphics", Some(old), today).is_some());
        // recent or just over the line: recent no, 182 days yes
        assert_eq!(driver_age_days(VENDOR_AMD, "AMD Radeon RX 7800 XT", Some(recent), today), None);
        assert_eq!(driver_age_days(VENDOR_INTEL, "Intel Arc B580 Graphics", Some(edge), today), Some(182));
        // NVIDIA keeps its own logic: the age rule never fires for it
        assert_eq!(driver_age_days(VENDOR_NVIDIA, "NVIDIA GeForce RTX 4070", Some(old), today), None);
        // integrated graphics are not discrete cards
        assert_eq!(driver_age_days(VENDOR_INTEL, "Intel(R) UHD Graphics 770", Some(old), today), None);
        assert_eq!(driver_age_days(VENDOR_AMD, "AMD Radeon(TM) Graphics", Some(old), today), None);
        assert_eq!(driver_age_days(VENDOR_INTEL, "Intel(R) Arc(TM) 140T Graphics", Some(old), today), None);
        // no date, or a date in the future: never a warning
        assert_eq!(driver_age_days(VENDOR_AMD, "AMD Radeon RX 7800 XT", None, today), None);
        assert_eq!(driver_age_days(VENDOR_AMD, "AMD Radeon RX 7800 XT", Some(today + chrono::Duration::days(3)), today), None);
        assert_eq!(parse_driver_date("2026-01-02"), chrono::NaiveDate::from_ymd_opt(2026, 1, 2));
        assert_eq!(parse_driver_date("not a date"), None);
    }

    #[test]
    fn intel_arc_a750_a770_broken_driver_is_flagged() {
        assert!(intel_arc_known_bad_driver(VENDOR_INTEL, "Intel(R) Arc(TM) A750 Graphics", "32.0.101.9261"));
        assert!(intel_arc_known_bad_driver(VENDOR_INTEL, "Intel(R) Arc(TM) A770 Graphics", "32.0.101.9261"));
        assert!(!intel_arc_known_bad_driver(VENDOR_INTEL, "Intel(R) Arc(TM) A770 Graphics", "32.0.101.9262"));
        assert!(!intel_arc_known_bad_driver(VENDOR_INTEL, "Intel(R) Arc(TM) B580 Graphics", "32.0.101.9261"));
        assert!(!intel_arc_known_bad_driver(VENDOR_NVIDIA, "Intel(R) Arc(TM) A770 Graphics", "32.0.101.9261"));
    }

    #[test]
    fn the_system_probe_output_is_read() {
        let text = "OS\t10.0.22631\t22631\r\nGPU\tNVIDIA GeForce RTX 4070\t566.36\t2024-10-01\r\nGPU\tAMD Radeon RX 7800 XT\t32.0.21001.9024\t2025-02-03\r\nCPU\tIntel(R) Core(TM) i7-14700KF\t20\t28\r\nRAM\t34130407424\r\nDIMM\t8589934592\t6000\t4800\t34\t8\r\nDIMM\t8589934592\t6000\t4800\t34\t8\r\n";
        let p = parse_system_probe(text);
        assert_eq!(p.os_build, "10.0.22631");
        assert_eq!(p.cpu_name, "Intel(R) Core(TM) i7-14700KF");
        assert_eq!((p.cores, p.logical), (20, 28));
        assert_eq!(p.ram_bytes, 34130407424);
        assert_eq!(p.gpus.len(), 2);
        assert_eq!(p.gpus[1].driver_date, "2025-02-03");
        assert_eq!(p.dimms.len(), 2);
        assert_eq!(p.dimms[0].configured, 4800);
        // the discrete card wins over a virtual adapter
        let with_virtual = parse_system_probe("GPU\tParsec Virtual Display Adapter\t\t\r\nGPU\tAMD Radeon RX 7800 XT\t32.0\t2025-02-03\r\n");
        assert_eq!(primary_gpu(&with_virtual).unwrap().name, "AMD Radeon RX 7800 XT");
        assert_eq!(parse_system_probe(""), SystemProbe::default());
    }
}
