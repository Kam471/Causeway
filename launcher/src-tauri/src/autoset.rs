//! auto settings: what this pc has, for the "recommended for your pc" card (src/autoset.ts picks
//! the switches). Read only: one hidden powershell asks windows for the graphics cards, the cpu
//! and the memory, and reads the display adapters' memory size from the registry, because the
//! cim AdapterRAM field stops at 4 GB.

use std::os::windows::process::CommandExt;
use std::process::Command;

use serde::Serialize;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// One line per item, fields split by tabs: GPU, CPU, RAM and REG (the adapter class keys).
const SCRIPT: &str = r#"$ErrorActionPreference = 'SilentlyContinue'
foreach ($v in Get-CimInstance Win32_VideoController) { "GPU`t$($v.Name)`t$($v.AdapterCompatibility)`t$($v.AdapterRAM)`t$($v.CurrentHorizontalResolution)`t$($v.CurrentVerticalResolution)`t$($v.CurrentRefreshRate)" }
foreach ($p in Get-CimInstance Win32_Processor) { "CPU`t$($p.Name)`t$($p.NumberOfCores)`t$($p.NumberOfLogicalProcessors)" }
"RAM`t$((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory)"
foreach ($k in Get-ItemProperty 'HKLM:\SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0*') { $m = $k.'HardwareInformation.qwMemorySize'; if ($m -is [array]) { $m = $m -join ' ' }; "REG`t$($k.DriverDesc)`t$m" }
"#;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub name: String,
    /// nvidia, amd, intel or other
    pub vendor: String,
    pub vram_mb: u64,
    /// rtx50, rtx40, rtx30, rtx20, gtx or "" (no geforce)
    pub series: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detected {
    pub gpu: Gpu,
    pub cores: u32,
    pub threads: u32,
    pub ram_mb: u64,
    /// the desktop mode windows reports for the card; the ui prefers the primary monitor's size
    pub width: u32,
    pub height: u32,
    pub refresh: u32,
}

/// `HardwareInformation.qwMemorySize` as powershell or reg.exe prints it: decimal, 0x hex, or a
/// REG_BINARY as its bytes (decimal, little endian, split by spaces).
pub fn parse_qword(text: &str) -> Option<u64> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if t.contains(char::is_whitespace) {
        let bytes: Vec<u8> = t.split_whitespace().map(|b| b.parse::<u8>().ok()).collect::<Option<_>>()?;
        if bytes.is_empty() || bytes.len() > 8 {
            return None;
        }
        return Some(bytes.iter().rev().fold(0u64, |acc, b| (acc << 8) | u64::from(*b)));
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).ok();
    }
    t.parse().ok()
}

pub fn vendor_of(name: &str, maker: &str) -> &'static str {
    let s = format!("{name} {maker}").to_lowercase();
    if s.contains("nvidia") || s.contains("geforce") {
        "nvidia"
    } else if s.contains("amd") || s.contains("radeon") || s.contains("advanced micro") {
        "amd"
    } else if s.contains("intel") {
        "intel"
    } else {
        "other"
    }
}

/// The geforce line from the card's name: "NVIDIA GeForce RTX 5070 Ti" is rtx50.
pub fn series_of(name: &str) -> &'static str {
    let s = name.to_lowercase();
    if let Some(at) = s.find("rtx") {
        let digits: String = s[at + 3..].trim_start().chars().take_while(char::is_ascii_digit).collect();
        if digits.len() == 4 {
            return match &digits[..2] {
                "50" => "rtx50",
                "40" => "rtx40",
                "30" => "rtx30",
                "20" => "rtx20",
                _ => "",
            };
        }
        return "";
    }
    if s.contains("gtx") { "gtx" } else { "" }
}

fn num<T: std::str::FromStr>(field: Option<&&str>) -> Option<T> {
    field.and_then(|f| f.trim().parse().ok())
}

/// Reads the script's output. The card picked is a real one (nvidia, amd or intel) with the most
/// memory; virtual display adapters (parsec, meta, virtual desktop) only win when nothing else is there.
pub fn parse(text: &str) -> Detected {
    let mut gpus: Vec<(Gpu, u32, u32, u32)> = Vec::new();
    let mut reg: Vec<(String, u64)> = Vec::new();
    let mut d = Detected::default();
    for line in text.lines() {
        let f: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
        match f.first().copied() {
            Some("GPU") => {
                let name = f.get(1).map(|s| s.trim()).unwrap_or_default().to_owned();
                if name.is_empty() {
                    continue;
                }
                let maker = f.get(2).copied().unwrap_or_default();
                let gpu = Gpu {
                    vendor: vendor_of(&name, maker).to_owned(),
                    series: series_of(&name).to_owned(),
                    vram_mb: num::<u64>(f.get(3)).unwrap_or(0) / (1024 * 1024),
                    name,
                };
                gpus.push((gpu, num(f.get(4)).unwrap_or(0), num(f.get(5)).unwrap_or(0), num(f.get(6)).unwrap_or(0)));
            }
            Some("CPU") => {
                d.cores += num::<u32>(f.get(2)).unwrap_or(0);
                d.threads += num::<u32>(f.get(3)).unwrap_or(0);
            }
            Some("RAM") => d.ram_mb = num::<u64>(f.get(1)).unwrap_or(0) / (1024 * 1024),
            Some("REG") => {
                if let (Some(name), Some(bytes)) = (f.get(1), f.get(2).and_then(|v| parse_qword(v))) {
                    reg.push((name.trim().to_owned(), bytes));
                }
            }
            _ => {}
        }
    }
    for (gpu, ..) in &mut gpus {
        if let Some((_, bytes)) = reg.iter().find(|(n, _)| n.eq_ignore_ascii_case(&gpu.name)) {
            gpu.vram_mb = gpu.vram_mb.max(bytes / (1024 * 1024));
        }
    }
    let rank = |g: &Gpu| (g.vendor != "other", g.vram_mb);
    if let Some((gpu, w, h, r)) = gpus.into_iter().max_by_key(|(g, ..)| rank(g)) {
        d.gpu = gpu;
        d.width = w;
        d.height = h;
        d.refresh = r;
    }
    d
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Screen {
    width: u32,
    height: u32,
    refresh: u32,
}

/// Query just the primary desktop's current physical mode. This stays cheap
/// on focus changes and never pairs one adapter's Hz with another screen.
#[tauri::command]
pub fn primary_screen() -> Option<Screen> {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    let mut d = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: Windows fills a correctly sized, live structure. A null name
    // selects the primary display. This call does not change any setting.
    let ok = unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut d) }.as_bool();
    (ok && d.dmPelsWidth > 0 && d.dmPelsHeight > 0).then_some(Screen {
        width: d.dmPelsWidth,
        height: d.dmPelsHeight,
        refresh: match d.dmDisplayFrequency { 2..=2000 => d.dmDisplayFrequency, _ => 0 },
    })
}

#[tauri::command(async)]
pub fn autoset_detect() -> Result<Detected, String> {
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Starting PowerShell: {e}"))?;
    let mut d = parse(&String::from_utf8_lossy(&out.stdout));
    if let Some(screen) = primary_screen() {
        d.width = screen.width;
        d.height = screen.height;
        d.refresh = screen.refresh;
    }
    if d.gpu.name.is_empty() && d.cores == 0 {
        return Err("Windows did not say what this PC has".to_owned());
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vram_registry_value_is_read() {
        assert_eq!(parse_qword("17094934528"), Some(17_094_934_528));
        assert_eq!(parse_qword("0x400000000"), Some(16 * 1024 * 1024 * 1024));
        // REG_BINARY: 8 GiB as little-endian bytes
        assert_eq!(parse_qword("0 0 0 0 2 0 0 0"), Some(8 * 1024 * 1024 * 1024));
        assert_eq!(parse_qword(""), None);
        assert_eq!(parse_qword("nope"), None);
    }

    #[test]
    fn cim_output_is_read() {
        let text = "GPU\tVirtual Desktop Monitor\tVirtual Desktop, Inc.\t\t\t\t\r\n\
GPU\tParsec Virtual Display Adapter\tParsec Cloud, Inc.\t\t\t\t\r\n\
GPU\tNVIDIA GeForce RTX 5070 Ti\tNVIDIA\t4293918720\t2560\t1440\t165\r\n\
CPU\tIntel(R) Core(TM) i7-14700KF\t20\t28\r\n\
RAM\t34130407424\r\n\
REG\tVirtual Desktop Monitor\t\r\n\
REG\tNVIDIA GeForce RTX 5070 Ti\t17094934528\r\n";
        let d = parse(text);
        assert_eq!(d.gpu.name, "NVIDIA GeForce RTX 5070 Ti");
        assert_eq!(d.gpu.vendor, "nvidia");
        assert_eq!(d.gpu.series, "rtx50");
        // the registry wins over AdapterRAM's 4 GB cap
        assert_eq!(d.gpu.vram_mb, 16303);
        assert_eq!((d.cores, d.threads), (20, 28));
        assert_eq!(d.ram_mb, 32549);
        assert_eq!((d.width, d.height, d.refresh), (2560, 1440, 165));
    }

    #[test]
    fn series_and_vendor_come_from_the_name() {
        assert_eq!(series_of("NVIDIA GeForce RTX 3060"), "rtx30");
        assert_eq!(series_of("NVIDIA GeForce RTX 4090 Laptop GPU"), "rtx40");
        assert_eq!(series_of("NVIDIA GeForce GTX 1660 SUPER"), "gtx");
        assert_eq!(series_of("AMD Radeon RX 7800 XT"), "");
        assert_eq!(vendor_of("AMD Radeon RX 7800 XT", "Advanced Micro Devices, Inc."), "amd");
        assert_eq!(vendor_of("Intel(R) Arc(TM) A770 Graphics", "Intel Corporation"), "intel");
    }
}
