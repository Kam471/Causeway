//! A warning in the log and on the screen when Windows is almost out of
//! commit.
//!
//! When commit runs out, allocations fail in the whole process: larp's own
//! report comes only at the failure (`larp-hle` `xmem`, the commit limit
//! reached), and a failure elsewhere ends the run with no word of it. A
//! thread reads the PC's figures every 5 s; under the floor
//! (`LARP_LOW_COMMIT_MB`, default 2048; `0` off) it says so once a run, with
//! what to do, and ends.
//!
//! The figure is what the PC can still promise: `GlobalMemoryStatusEx`'s
//! `ullAvailPageFile`, plus what a page file may still grow by
//! ([`commit_growth`], `LARP_COMMIT_GROWTH=0` for the limit of the moment
//! alone, as before). Windows grows a system-managed page file when commit
//! reaches the limit, up to three times the RAM (at least 4 GB) and an
//! eighth of its volume, and a fixed one up to its maximum; counting only
//! the limit of the moment warns early, before Windows has grown it.
//!
//! Ported from Causeway `host/low_commit.rs` (from Darner, GPL-3.0); the
//! page file growth is Darner's `residency::commit_growth` (GPL-3.0), and
//! the notice on the screen is Darner's `host/low_commit.rs`.

use std::time::Duration;

/// How often the figures are read.
const EVERY: Duration = Duration::from_secs(5);
/// How long the on-screen notice stays (the warning is said once a run).
const NOTICE: Duration = Duration::from_secs(30);
/// The notice's lines, as wide as the panel's grid.
const LINES: [&str; 4] = [
    "Windows is almost out of memory (commit)",
    "the game may crash, or menus and the map break",
    "make the page file larger (48-64 GB) or",
    "lower texture detail in the F10 menu",
];
/// The notice's width in characters: the widest line.
const COLUMNS: u16 = 52;
/// The floor, when no switch names one.
const FLOOR_MB: u64 = 2048;
const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// The notice's panel. Pure.
fn notice() -> crate::overlay::Panel {
    use crate::overlay::{Band, Panel, Row, Span, Tone};
    Panel {
        columns: COLUMNS,
        rows: LINES
            .iter()
            .enumerate()
            .map(|(i, line)| Row {
                band: Band::Plain,
                spans: vec![Span {
                    column: 0,
                    text: (*line).to_owned(),
                    tone: if i == 0 { Tone::Heading } else { Tone::Text },
                }],
            })
            .collect(),
    }
}

/// Shows the notice for [`NOTICE`], if the pipeline progress shown after it
/// has not replaced it.
fn announce() {
    crate::overlay::show_notice(notice());
    let hide = || {
        std::thread::sleep(NOTICE);
        crate::overlay::hide_notice();
    };
    if let Err(e) = std::thread::Builder::new().name("larp-low-commit-notice".into()).spawn(hide) {
        tracing::debug!(error = %e, "low commit notice: no thread");
    }
}

/// The floor a switch's value names, in bytes; not a number: the default. Pure.
fn floor_of(mb: Option<&str>) -> u64 {
    mb.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(FLOOR_MB).saturating_mul(MIB)
}

/// Whether `free_commit` is under `floor` (a floor of 0 is never reached). Pure.
fn low(free_commit: u64, floor: u64) -> bool {
    floor > 0 && free_commit < floor
}

/// A page file of the system's: its volume (`C:\`) and its largest size in
/// MB (`None`: system-managed).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pagefile {
    root: String,
    max_mb: Option<u64>,
}

/// One `PagingFiles` entry: `<path> [<initial MB> <max MB>]`. No sizes, or a
/// maximum of 0: system-managed; `?:\pagefile.sys`: managed automatically,
/// on the system drive. Pure.
fn parse_pagefile(entry: &str, system_drive: &str) -> Option<Pagefile> {
    let mut parts = entry.split_whitespace();
    let path = parts.next()?;
    let drive = path.get(..2).filter(|d| d.ends_with(':'))?;
    let drive = if drive.starts_with('?') { system_drive.get(..2)? } else { drive };
    let sizes: Vec<u64> = parts.filter_map(|p| p.parse().ok()).collect();
    let max_mb = match sizes.as_slice() {
        [_, max] if *max > 0 => Some(*max),
        _ => None,
    };
    Some(Pagefile { root: format!(r"{}\", drive.to_ascii_uppercase()), max_mb })
}

/// The system's page files, from the registry (empty if it cannot be read).
fn pagefiles() -> Vec<Pagefile> {
    use windows_sys::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ, RegGetValueW,
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let key = wide(r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management");
    let value = wide("PagingFiles");
    let types = RRF_RT_REG_MULTI_SZ | RRF_RT_REG_SZ;
    let mut bytes = 0u32;
    // SAFETY: a size query, then the read into a buffer of that size.
    let sized = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            types,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut bytes,
        )
    };
    if sized != 0 || bytes == 0 {
        return Vec::new();
    }
    let mut buffer = vec![0u16; (bytes as usize).div_ceil(2)];
    // SAFETY: as above; the buffer holds `bytes` bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            types,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if read != 0 {
        return Vec::new();
    }
    let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let len = (bytes as usize / 2).min(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
        .split('\0')
        .filter_map(|entry| parse_pagefile(entry, &system_drive))
        .collect()
}

/// A volume's size and its free space, in bytes.
fn volume_space(root: &str) -> Option<(u64, u64)> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
    let (mut free, mut total, mut total_free) = (0u64, 0u64, 0u64);
    // SAFETY: a path and three out-values of ours.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut total_free) } != 0;
    ok.then_some((total, free))
}

/// How much more the system's commit limit can grow: a system-managed page
/// file up to three times the RAM (at least 4 GB) and an eighth of its
/// volume, a fixed one up to its maximum, and all of it held to the free
/// space of its volume less 8 GB. `0` with `LARP_COMMIT_GROWTH=0`.
fn commit_growth(
    total_phys: u64,
    total_pagefile: u64,
    files: &[Pagefile],
    space: impl Fn(&str) -> Option<(u64, u64)>,
) -> u64 {
    if files.is_empty() {
        return 0;
    }
    // The page files' size now: the commit limit less the RAM (near enough).
    let size_now = total_pagefile.saturating_sub(total_phys);
    let mut most = 0u64;
    let mut room = 0u64;
    let mut roots: Vec<&str> = Vec::new();
    for file in files {
        let Some((total, free)) = space(&file.root) else {
            continue;
        };
        most += match file.max_mb {
            Some(mb) => mb * MIB,
            None => (3 * total_phys).max(4 * GIB).min(total / 8),
        };
        if !roots.contains(&file.root.as_str()) {
            roots.push(&file.root);
            room += free.saturating_sub(8 * GIB);
        }
    }
    most.saturating_sub(size_now).min(room)
}

/// Physical memory free and what is left to commit (the limit of the moment
/// plus what its page files may still grow by), in bytes.
fn figures() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain data the call fills in.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: a sized structure.
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return None;
    }
    Some((m.ullAvailPhys, m.ullAvailPageFile.saturating_add(growth_of(&m))))
}

/// Whether `LARP_COMMIT_GROWTH=0` asks for the limit of the moment alone.
fn growth_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("LARP_COMMIT_GROWTH").is_some_and(|v| v == "0"))
}

/// The page files, read once, with the line that says what can grow.
fn pagefiles_once() -> &'static [Pagefile] {
    static FILES: std::sync::OnceLock<Vec<Pagefile>> = std::sync::OnceLock::new();
    FILES.get_or_init(|| {
        let files = pagefiles();
        let said: Vec<String> = files
            .iter()
            .map(|f| match f.max_mb {
                Some(mb) => format!("{} up to {mb} MB", f.root),
                None => format!("{} system-managed", f.root),
            })
            .collect();
        tracing::info!(
            pagefiles = ?said,
            "pagefiles: commit can grow beyond the limit of the moment (LARP_COMMIT_GROWTH=0: not counted)"
        );
        files
    })
}

/// [`commit_growth`] for the system's own page files.
fn growth_of(m: &windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX) -> u64 {
    if growth_off() {
        return 0;
    }
    commit_growth(m.ullTotalPhys, m.ullTotalPageFile, pagefiles_once(), volume_space)
}

/// Starts the watch once (nothing with `LARP_LOW_COMMIT_MB=0`).
pub(crate) fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let floor = floor_of(std::env::var("LARP_LOW_COMMIT_MB").ok().as_deref());
        if floor == 0 {
            return;
        }
        let watch = move || {
            loop {
                if let Some((free_physical, free_commit)) = figures()
                    && low(free_commit, floor)
                {
                    tracing::warn!(
                        free_commit_mb = free_commit >> 20,
                        free_physical_mb = free_physical >> 20,
                        floor_mb = floor >> 20,
                        "Windows is almost out of commit: allocations may fail and the run end; make the page file larger (48-64 GB) or lower texture quality (LARP_LOW_COMMIT_MB; 0 off)"
                    );
                    // On the screen too, as Darner does, for half a minute:
                    // the log is not where a player looks. With
                    // `LARP_COMMIT_GROWTH=0` the run is as it was before
                    // this port: the log line alone.
                    if !growth_off() {
                        announce();
                    }
                    return;
                }
                std::thread::sleep(EVERY);
            }
        };
        if let Err(e) = std::thread::Builder::new().name("larp-low-commit".into()).spawn(watch) {
            tracing::debug!(error = %e, "low commit watch: no thread");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{FLOOR_MB, GIB, LINES, MIB, Pagefile, commit_growth, floor_of, low, parse_pagefile};

    #[test]
    fn the_floor_is_the_switch_or_the_default() {
        assert_eq!(floor_of(None), FLOOR_MB << 20);
        assert_eq!(floor_of(Some("x")), FLOOR_MB << 20);
        assert_eq!(floor_of(Some(" 512 ")), 512 << 20);
        assert_eq!(floor_of(Some("0")), 0);
    }

    #[test]
    fn under_the_floor_is_low_and_zero_is_off() {
        assert!(low(1 << 30, 2 << 30));
        assert!(!low(3 << 30, 2 << 30));
        assert!(!low(0, 0));
    }

    #[test]
    fn pagefile_entries_say_their_volume_and_largest_size() {
        let f = parse_pagefile(r"?:\pagefile.sys", "C:").unwrap();
        assert_eq!(f, Pagefile { root: r"C:\".to_owned(), max_mb: None });
        let f = parse_pagefile(r"D:\pagefile.sys 4096 65536", "C:").unwrap();
        assert_eq!(f, Pagefile { root: r"D:\".to_owned(), max_mb: Some(65536) });
        // A maximum of 0 is system-managed, as no sizes are.
        assert_eq!(parse_pagefile(r"E:\pagefile.sys 1024 0", "C:").unwrap().max_mb, None);
        assert_eq!(parse_pagefile("", "C:"), None);
        assert_eq!(parse_pagefile(r"pagefile.sys 1024 2048", "C:"), None);
    }

    /// A fixed page file can grow to its maximum, less the volume's 8 GB
    /// kept free; a system-managed one to three times the RAM (or 4 GB), or
    /// an eighth of its volume.
    #[test]
    fn what_a_pagefile_can_still_grow_by_follows_its_kind() {
        // 16 GB of RAM, a 2 GB page file, a 1 TB volume with 100 GB free.
        let space = |_: &str| Some((1000 * GIB, 100 * GIB));
        let fixed = [Pagefile { root: r"D:\".to_owned(), max_mb: Some(32 * 1024) }];
        // 32 GB at most, 2 GB now.
        assert_eq!(commit_growth(16 * GIB, 18 * GIB, &fixed, space), 30 * GIB);
        let managed = [Pagefile { root: r"C:\".to_owned(), max_mb: None }];
        // 3 x 16 GB = 48 GB at most, 2 GB now.
        assert_eq!(commit_growth(16 * GIB, 18 * GIB, &managed, space), 46 * GIB);
        // A full volume keeps no room for growth.
        let full = |_: &str| Some((1000 * GIB, 5 * GIB));
        assert_eq!(commit_growth(16 * GIB, 18 * GIB, &managed, full), 0);
        // No page files at all, or a volume that cannot be read.
        assert_eq!(commit_growth(16 * GIB, 16 * GIB, &[], space), 0);
        assert_eq!(commit_growth(16 * GIB, 18 * GIB, &managed, |_| None), 0);
    }

    #[test]
    fn a_limit_already_above_the_largest_pagefile_grows_no_more() {
        let files = [Pagefile { root: r"D:\".to_owned(), max_mb: Some(4096) }];
        // 4 GB now (the limit less the 16 GB of RAM is 4 GB): its maximum.
        assert_eq!(commit_growth(16 * GIB, 20 * GIB, &files, |_| Some((GIB, GIB))), 0);
        // The free space is counted once per volume, not once per page file.
        let two = [
            Pagefile { root: r"D:\".to_owned(), max_mb: Some(8192) },
            Pagefile { root: r"D:\".to_owned(), max_mb: Some(8192) },
        ];
        assert_eq!(commit_growth(16 * GIB, 16 * GIB, &two, |_| Some((GIB, 10 * GIB))), 2 * GIB);
        let _ = MIB;
    }

    /// The notice's lines fit its 52 columns (the panel cuts what is past).
    #[test]
    fn the_notice_lines_fit() {
        assert!(LINES.iter().all(|line| line.len() <= 52), "{LINES:?}");
    }
}
