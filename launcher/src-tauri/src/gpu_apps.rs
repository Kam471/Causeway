//! Explicit, one-shot Windows GPU estimate. This is never called by startup,
//! the run sampler or support reports. No process control or network access.
//! A driver may account the same allocations against several processes or
//! adapters. Show individual estimates, never a total or "reclaimable" value.
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const MIB: u64 = 1024 * 1024;
const MIN_BYTES: u64 = 128 * MIB;
const LIMIT: usize = 4;
const NO_DATA: &str = "Windows could not read GPU usage. Try Task Manager's Details tab.";

#[derive(Serialize, Debug, PartialEq)]
pub struct AppEstimate {
    name: String,
    mib: u64,
}

fn process_id(instance: &str) -> Option<u32> {
    // PID is part of the instance name, not the executable name. Ignore
    // totals and any unfamiliar provider format.
    let (id, adapter) = instance.strip_prefix("pid_")?.split_once("_luid_")?;
    if !id.bytes().all(|c| c.is_ascii_digit()) || !adapter.contains("_phys_") {
        return None;
    }
    id.parse::<u32>().ok().filter(|n| *n > 4)
}

fn display_name(path: &str) -> Option<String> {
    let name = path.rsplit(['/', '\\']).next()?.trim();
    if name.len() < 5 || !name.to_ascii_lowercase().ends_with(".exe") ||
        name.contains([':', '<', '>', '"', '|', '?', '*']) ||
        name.chars().any(|c| c.is_control() || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
        return None;
    }
    let stem = name.get(..name.len() - 4)?.trim_end();
    let lower = stem.to_ascii_lowercase();
    if lower.is_empty()
        || lower == "causeway"
        || lower == "larp"
        || lower.starts_with("larp-")
        || matches!(lower.as_str(), "gta6" | "gtavi" | "gta_vi")
    {
        return None;
    }
    Some(stem.chars().take(64).collect())
}

fn largest(
    samples: impl IntoIterator<Item = (u32, u64)>,
    me: u32,
    mut resolve: impl FnMut(u32) -> Option<String>,
) -> Vec<AppEstimate> {
    // One row per process. Across adapters, use its single largest estimate.
    let mut peaks = BTreeMap::<u32, u64>::new();
    for (pid, bytes) in samples {
        if pid != me && pid > 4 && bytes >= MIN_BYTES {
            let peak = peaks.entry(pid).or_default();
            *peak = (*peak).max(bytes);
        }
    }
    let mut ranked: Vec<_> = peaks.into_iter().collect();
    ranked.sort_unstable_by_key(|&(pid, b)| (std::cmp::Reverse(b), pid));
    ranked
        .into_iter()
        .take(24)
        .filter_map(|(pid, bytes)| {
            let name = display_name(&resolve(pid)?)?;
            Some(AppEstimate {
                name,
                mib: bytes / MIB,
            })
        })
        .take(LIMIT)
        .collect()
}

static CHECKING: AtomicBool = AtomicBool::new(false);

struct Checking;

impl Drop for Checking {
    fn drop(&mut self) {
        CHECKING.store(false, Ordering::Release);
    }
}

#[tauri::command(async)]
pub fn gpu_apps() -> Result<Vec<AppEstimate>, &'static str> {
    if CHECKING.swap(true, Ordering::Acquire) {
        return Err("Windows is still checking GPU usage. Try again shortly.");
    }
    // PDH is synchronous and third-party counters can stall. Keep the lock
    // on the worker, even if the caller times out. Never pile up queries.
    let guard = Checking;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("gpu-check".into())
        .spawn(move || {
            let result = win::snapshot();
            drop(guard);
            let _ = tx.send(result);
        })
        .map_err(|_| NO_DATA)?;
    rx.recv_timeout(Duration::from_millis(1800))
        .ok()
        .flatten()
        .ok_or(NO_DATA)
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::mem::size_of;
    use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, STILL_ACTIVE};
    use windows::Win32::Security::{
        EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenSessionId, TokenUser,
    };
    use windows::Win32::System::Performance::*;
    use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, OpenProcess, OpenProcessToken,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::core::{PWSTR, w};

    struct Query(PDH_HQUERY);
    impl Drop for Query {
        fn drop(&mut self) {
            // SAFETY: only created after successful PdhOpenQuery. Closing a
            // query also releases the counters added to it.
            unsafe {
                PdhCloseQuery(self.0);
            }
        }
    }

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: each successful OpenProcess[Token] has one owner.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    // The driver-supplied instance name must be a terminated UTF-16 string
    // inside this particular PDH buffer. Never scan beyond the returned data.
    fn instance(buf: &[u64], used: usize, start: usize, name: PWSTR) -> Option<String> {
        let offset = (name.0 as usize).checked_sub(buf.as_ptr() as usize)?;
        if offset < start || offset % 2 != 0 || used > std::mem::size_of_val(buf) {
            return None;
        }
        // SAFETY: u64 storage is also u16-aligned and initialized. Read a
        // slice derived from the allocation, never dereference the PDH pointer.
        let units = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u16>(), used / 2) };
        let tail = units.get(offset / 2..)?;
        let end = tail.iter().take(160).position(|v| *v == 0)?;
        String::from_utf16(&tail[..end]).ok()
    }

    fn samples(h: PDH_HCOUNTER) -> Option<Vec<(u32, u64)>> {
        let mut size: u32 = 128 * 1024;
        for _ in 0..3 {
            if size == 0 || size > 2 * 1024 * 1024 {
                return None;
            }
            let mut data = vec![0u64; (size as usize).div_ceil(8)];
            let capacity = data.len() * 8;
            let mut count = 0;
            // SAFETY: aligned storage for the item array and UTF-16 strings.
            // PDH receives a byte count no larger than the allocation.
            let status = unsafe {
                PdhGetFormattedCounterArrayW(
                    h,
                    PDH_FMT_LARGE,
                    &mut size,
                    &mut count,
                    Some(data.as_mut_ptr().cast()),
                )
            };
            if status == PDH_MORE_DATA {
                size = size.max(2 * capacity as u32);
                continue;
            }
            let used = size as usize;
            let start = (count as usize).checked_mul(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>())?;
            if status != 0 || used > capacity || start > used {
                return None;
            }
            // SAFETY: successful PDH call and validated size for every item.
            let items = unsafe {
                std::slice::from_raw_parts(
                    data.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
                    count as usize,
                )
            };
            let mut values = Vec::new();
            for entry in items {
                let value = entry.FmtValue;
                if !matches!(value.CStatus, PDH_CSTATUS_NEW_DATA | PDH_CSTATUS_VALID_DATA) {
                    continue;
                }
                // SAFETY: requested PDH_FMT_LARGE and the value is valid.
                let bytes = unsafe { value.Anonymous.largeValue };
                if bytes >= 0
                    && let Some(name) = instance(&data, used, start, entry.szName)
                    && let Some(pid) = process_id(&name)
                {
                    values.push((pid, bytes as u64));
                }
            }
            return (!values.is_empty()).then_some(values);
        }
        None
    }

    struct Identity {
        session: u32,
        // A TOKEN_USER points into the same allocation. Keep that
        // allocation alive through the comparison and never serialize it.
        owner: Box<[u64; 16]>,
    }

    fn identity(process: HANDLE) -> Option<Identity> {
        let mut raw = HANDLE::default();
        // SAFETY: all handles are live for the call. The API rejects an
        // undersized buffer. Only use outputs of successful requests.
        unsafe {
            OpenProcessToken(process, TOKEN_QUERY, &mut raw).ok()?;
            let token = Handle(raw);
            let mut used = 0;
            let mut session = 0u32;
            GetTokenInformation(
                token.0,
                TokenSessionId,
                Some((&raw mut session).cast()),
                4,
                &mut used,
            )
            .ok()?;
            if used != 4 {
                return None;
            }
            let mut owner = Box::new([0u64; 16]);
            GetTokenInformation(
                token.0,
                TokenUser,
                Some(owner.as_mut_ptr().cast()),
                size_of::<[u64; 16]>() as u32,
                &mut used,
            )
            .ok()?;
            if (used as usize) < size_of::<TOKEN_USER>() {
                return None;
            }
            Some(Identity { session, owner })
        }
    }

    fn same_user(a: &Identity, b: &Identity) -> bool {
        // SAFETY: both buffers hold TokenUser results with their own live SID.
        a.session == b.session
            && unsafe {
                let first = &*a.owner.as_ptr().cast::<TOKEN_USER>();
                let second = &*b.owner.as_ptr().cast::<TOKEN_USER>();
                EqualSid(first.User.Sid, second.User.Sid).is_ok()
            }
    }

    fn ticks(time: FILETIME) -> u64 {
        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
    }

    fn lookup(pid: u32, me: &Identity, sampled: u64) -> Option<String> {
        // SAFETY: limited read-only access. Query times, token, image and
        // exit status on the same handle. Skip closed, new and inaccessible
        // processes rather than resolving a reused PID to the wrong app.
        unsafe {
            let h = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
            let mut start = FILETIME::default();
            GetProcessTimes(
                h.0,
                &mut start,
                &mut FILETIME::default(),
                &mut FILETIME::default(),
                &mut FILETIME::default(),
            )
            .ok()?;
            if ticks(start) > sampled || !same_user(me, &identity(h.0)?) {
                return None;
            }
            let mut name = [0u16; 1024];
            let mut len = name.len() as u32;
            QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut len)
                .ok()?;
            let mut status = 0;
            GetExitCodeProcess(h.0, &mut status).ok()?;
            if status != STILL_ACTIVE.0 as u32 {
                return None;
            }
            String::from_utf16(name.get(..len as usize)?).ok()
        }
    }

    pub(super) fn snapshot() -> Option<Vec<AppEstimate>> {
        // SAFETY: static, local English counter path (also works on localized
        // systems). The query owns this counter until after samples returns.
        let mut raw = PDH_HQUERY::default();
        let mut counter = PDH_HCOUNTER::default();
        let me = identity(unsafe { GetCurrentProcess() })?;
        if unsafe { PdhOpenQueryW(None, 0, &mut raw) } != 0 {
            return None;
        }
        let query = Query(raw);
        let path = w!(r"\GPU Process Memory(*)\Dedicated Usage");
        if unsafe { PdhAddEnglishCounterW(query.0, path, 0, &mut counter) } != 0 {
            return None;
        }
        let now = ticks(unsafe { GetSystemTimeAsFileTime() });
        if unsafe { PdhCollectQueryData(query.0) } != 0 {
            return None;
        }
        let readings = samples(counter)?;
        drop(query);
        Some(largest(readings, std::process::id(), |pid| {
            lookup(pid, &me, now)
        }))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn name_must_be_terminated_and_inside_the_string_region() {
            let mut buf = [u64::MAX; 4];
            buf[2] = u64::from('a');
            let p = buf.as_mut_ptr().cast::<u16>();
            assert_eq!(
                instance(&buf, 32, 16, PWSTR(p.wrapping_add(8))).as_deref(),
                Some("a")
            );
            for name in [
                PWSTR::null(),
                PWSTR(p),
                PWSTR(p.wrapping_add(12)),
                PWSTR(p.wrapping_add(16)),
                PWSTR(p.wrapping_byte_add(17)),
            ] {
                assert_eq!(instance(&buf, 32, 16, name), None);
            }
            assert_eq!(instance(&buf, 18, 16, PWSTR(p.wrapping_add(8))), None);
        }

        #[test]
        #[ignore = "Requires local Windows GPU counters"]
        fn live_sample_is_read_only_and_returns_only_short_labels() {
            let start = std::time::Instant::now();
            let owner = identity(unsafe { GetCurrentProcess() }).unwrap();
            let now = ticks(unsafe { GetSystemTimeAsFileTime() });
            assert!(lookup(std::process::id(), &owner, now).is_some());
            assert!(lookup(std::process::id(), &owner, 0).is_none());
            let result = gpu_apps().expect("GPU counters");
            assert!(result.len() <= LIMIT);
            assert!(
                result
                    .iter()
                    .all(|app| !app.name.contains(['/', '\\', ':']) && app.mib >= 128)
            );
            eprintln!("{} estimates in {:?}", result.len(), start.elapsed());
        }
    }
}

#[cfg(not(windows))]
mod win {
    pub(super) fn snapshot() -> Option<Vec<super::AppEstimate>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_windows_process_counters() {
        assert_eq!(
            process_id("pid_823_luid_0x00000000_0x0000fade_phys_1"),
            Some(823)
        );
        for name in [
            "_Total",
            "pid_200",
            "pid_4_luid_a_phys_0",
            "pid_-1_luid_0_phys_0",
            "pid_+9_luid_0_phys_0",
            "pid_4294967296_luid_0_phys_0",
            "pid_410_luid_0",
        ] {
            assert_eq!(process_id(name), None);
        }
    }

    #[test]
    fn keeps_only_the_app_stem_and_excludes_the_launcher_and_game() {
        assert_eq!(
            display_name(r"Q:\Private\앱\Player.EXE").as_deref(),
            Some("Player")
        );
        assert_eq!(display_name("sub/例.exe").as_deref(), Some("例"));
        for bad in [
            "Causeway.exe",
            "LaRp.exe",
            "larp-200-fix.exe",
            "gta6.exe",
            ".exe",
            "hidden\u{202e}exe.exe",
            "bad\tname.exe",
            "<img>.exe",
            "ads:data.exe",
            "x.dll",
            "C:\\",
        ] {
            assert_eq!(display_name(bad), None);
        }
        assert_eq!(
            display_name(&format!("{}.exe", "a".repeat(200)))
                .unwrap()
                .len(),
            64
        );
    }

    #[test]
    fn no_double_count_across_adapters_and_only_consult_large_local_candidates() {
        let samples = [
            (10, 1000),
            (100, 99),
            (101, 128),
            (102, 600),
            (102, 700),
            (103, 300),
            (104, 200),
            (105, 180),
            (106, 900),
            (107, 800),
            (4, 5000),
        ];
        let mut seen = Vec::new();
        let apps = largest(samples.map(|(p, n)| (p, n * MIB)), 10, |p| {
            seen.push(p);
            match p {
                106 => None,
                107 => Some("larp.exe".into()),
                _ => Some(format!("Mock{p}.exe")),
            }
        });
        assert_eq!(seen, [106, 107, 102, 103, 104, 105]);
        assert_eq!(
            apps.iter().map(|a| a.mib).collect::<Vec<_>>(),
            [700, 300, 200, 180]
        );
        assert_eq!(apps[0].name, "Mock102");
        let few = largest([(15, MIN_BYTES - 1), (16, MIN_BYTES)], 17, |p| {
            Some(format!("{p}.exe"))
        });
        assert_eq!(
            few,
            [AppEstimate {
                name: "16".into(),
                mib: 128
            }]
        );
    }
}
