//! The graphics driver's shader cache files, mapped into the process, kept
//! out of its working set.
//!
//! NVIDIA's driver maps its disk cache of compiled shaders
//! (`%LOCALAPPDATA%\NVIDIA\DXCache\*.nvph`) whole into the process, and the
//! pages it has read stay in the process's working set: in one run at 1440p,
//! views of 8 and 2 GB with 6.9 GB of them in memory, of a working set of
//! 17.5 GB, while the PC had under 1 GB available and paged the layer's own
//! memory out (hundreds of reads from disk a second). They are pages of a
//! file, shared, so a task manager's private column never shows them.
//!
//! The driver reads its whole cache file in at the start (5 of the 8 GB in
//! the first two minutes, stale entries of earlier shader builds included)
//! and afterwards only the entries of the pipelines it makes. So each view
//! is taken out of the working set once, at the first look that finds it,
//! and never again: what the start-up read and nothing used since leaves,
//! and every page the driver reads after that stays where it is. A thread of
//! its own looks [`LOOKS`] times, [`every`] seconds apart (the driver maps
//! one of its files only once loading is under way), then ends.
//! `VirtualUnlock` on memory that is not locked takes the pages out. They are
//! clean pages of a file, never in the page file: they go to the standby
//! list, still in memory and counted as available, and one read again is a
//! soft fault (or a read of the cache file, if the system has reused it).
//! Pieces of [`PIECE`] bytes with a pause between keep page faults of other
//! threads from waiting on the working set's lock for long.
//!
//! `LARP_DRIVER_CACHE_TRIM`: seconds between looks, 0 for none. Defaults
//! to [`DEFAULT_EVERY`] on Windows and off on Wine, where VirtualUnlock
//! need not evict any pages and D3DMetal has no NVIDIA cache.

use std::time::Duration;

const DEFAULT_EVERY: u64 = 60;
/// Looks for views not yet taken out, then the thread ends.
const LOOKS: u32 = 5;
const PIECE: usize = 64 << 20;

/// Seconds between looks, 0 for none.
fn every() -> u64 {
    let value = std::env::var("LARP_DRIVER_CACHE_TRIM").ok();
    interval(crate::host::on_wine(), value.as_deref())
}

fn interval(wine: bool, value: Option<&str>) -> u64 {
    value
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(if wine { 0 } else { DEFAULT_EVERY })
}

/// Whether a mapped file is the driver's shader cache, by its path as the
/// system gives it (`\Device\HarddiskVolume3\Users\...\NVIDIA\DXCache\x.nvph`).
fn is_driver_cache(path: &str) -> bool {
    path.to_ascii_lowercase().contains("\\nvidia\\dxcache\\")
}

/// Starts the thread once (the frame line's second calls this).
pub(crate) fn second() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let every = every();
        if every == 0 {
            tracing::info!(
                "driver shader cache: working-set trim disabled"
            );
            return;
        }
        let _ = std::thread::Builder::new()
            .name("larp driver cache trim".into())
            .spawn(move || run(every));
    });
}

/// Once the title's render phases are built (`wait_until_all_made`): NVIDIA's
/// driver maps its disk shader cache into the process at its first
/// compilation. With every loading pipeline answered from our own cache on
/// disk nothing is compiled there, and the first new world pipeline would pay
/// the multi-second mapping. If less than [`MAPPED_CACHE`] bytes are mapped,
/// a background thread has the driver compile one tiny compute pipeline,
/// never used, whose code differs every start so it is never in the cache;
/// nothing waits for it. From clancy-larp 36fe69f (ka1qux,
/// GPL-3.0-or-later), adapted.
const MAPPED_CACHE: usize = 1 << 30;

fn decide_warm(asked: Option<&str>, nvidia: bool, wine: bool) -> bool {
    match asked.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => true,
        Some("0" | "off" | "false" | "no") => false,
        _ => nvidia && !wine,
    }
}

fn warm_source(literal: u32) -> String {
    format!("RWByteAddressBuffer u : register(u0); [numthreads(1, 1, 1)] void main() {{ u.Store(0, {literal}u); }}")
}

fn compile_probe() -> windows::core::Result<()> {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_COMPUTE_PIPELINE_STATE_DESC, D3D12_ROOT_PARAMETER_TYPE_UAV, D3D12_SHADER_BYTECODE, ID3D12PipelineState,
    };
    use windows::core::s;
    let device = &crate::host::host().ok_or_else(windows::core::Error::empty)?.device;
    let literal = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_millis() as u32;
    let code = crate::host::compile(&warm_source(literal), s!("main"), s!("cs_5_1"))?;
    let params = [crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)];
    let root = crate::host::root_signature_from_params(device, &params)?;
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        // SAFETY: a borrowed pointer the description never releases; `root` outlives the call.
        pRootSignature: unsafe { std::mem::transmute_copy(&root) },
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
        ..Default::default()
    };
    // SAFETY: the description points at live data.
    unsafe { device.CreateComputePipelineState::<ID3D12PipelineState>(&desc) }.map(drop)
}

fn mapped_bytes() -> usize {
    find().iter().map(|v| v.1).sum()
}

/// `LARP_DRIVER_CACHE_WARM` (default auto: on for NVIDIA on native Windows,
/// off on Wine/other vendors; `1`/`on` forces, `0`/`off` disables): map the
/// driver's shader cache at the end of loading on a background thread.
pub(crate) fn warm_after_phases() {
    static ONCE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| {
        let Some(host) = crate::host::host() else { return };
        let _ = host;
        let asked = std::env::var("LARP_DRIVER_CACHE_WARM").ok();
        let on = decide_warm(
            asked.as_deref(),
            crate::vendor::vendor() == crate::vendor::NVIDIA,
            crate::host::on_wine(),
        );
        tracing::info!(
            on,
            "pipelines: the driver's shader cache is warmed at the end of loading (LARP_DRIVER_CACHE_WARM)"
        );
        if !on {
            return;
        }
        let spawned = std::thread::Builder::new().name("larp driver cache warm".into()).spawn(|| {
            let began = std::time::Instant::now();
            let before = mapped_bytes();
            if before >= MAPPED_CACHE {
                tracing::info!(mapped_mb = before >> 20, "pipelines: the driver's shader cache was mapped already");
                return;
            }
            let made = compile_probe();
            let after = mapped_bytes();
            tracing::info!(
                made = made.is_ok(),
                error = made.err().map(|e| e.to_string()),
                mapped_mb_before = before >> 20,
                mapped_mb = after >> 20,
                ms = began.elapsed().as_millis() as u64,
                "pipelines: the driver's shader cache mapped by a probe pipeline"
            );
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "pipelines: the driver cache warming thread did not start");
        }
    });
}

// `LARP_DRIVER_CACHE_TRIM` docs live at the module top.

fn run(every: u64) {
    let mut done = Vec::new();
    for _ in 0..LOOKS {
        std::thread::sleep(Duration::from_secs(every));
        let views = fresh(find(), &done);
        if views.is_empty() {
            continue;
        }
        let before = working_set();
        for &(base, len) in &views {
            take_out(base, len, Duration::from_millis(2));
        }
        let after = working_set();
        done.extend(views.iter().map(|v| v.0));
        let mb = |b: u64| b >> 20;
        tracing::info!(
            "driver shader cache: {} views of {} MB taken out of the working set once; the working set {} -> {} MB",
            views.len(),
            mb(views.iter().map(|v| v.1 as u64).sum()),
            mb(before),
            mb(after),
        );
    }
}

/// The views of `found` whose base is not among those taken out already.
fn fresh(found: Vec<(usize, usize)>, done: &[usize]) -> Vec<(usize, usize)> {
    found.into_iter().filter(|v| !done.contains(&v.0)).collect()
}

/// Whether the address-space walk jumps over whole allocations
/// (`LARP_VODKA_VAS_SKIP`, default on; `0`/`off` steps through every region, as before).
fn skip_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_VODKA_VAS_SKIP"))
}

const PAGE: usize = 4096;
/// A view of the driver's cache is at least this long; shorter mappings are not asked for a name.
const MIN_CACHE_REGION: usize = 4 << 20;

fn query(at: usize) -> Option<windows_sys::Win32::System::Memory::MEMORY_BASIC_INFORMATION> {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
    // SAFETY: plain data filled in by the query.
    let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    (unsafe { VirtualQuery(at as *const _, &mut m, size_of_val(&m)) } != 0).then_some(m)
}

/// The end of the allocation `alloc_base` that contains `from`, in a number of
/// `VirtualQuery` calls that grows with the log of its regions (doubling steps,
/// then a binary search), where walking region by region takes one a region.
/// (Method after skuza-oss/vodka abd2817.)
fn skip_allocation(alloc_base: usize, from: usize) -> usize {
    let mut lo = from;
    let mut step = 64usize << 10;
    let mut hi: Option<usize> = None;
    while let Some(probe) = lo.checked_add(step) {
        if let Some(m) = query(probe)
            && m.AllocationBase as usize == alloc_base
        {
            lo = (m.BaseAddress as usize).saturating_add(m.RegionSize);
            step = step.saturating_mul(2).min(1usize << 30);
        } else {
            hi = Some(probe);
            break;
        }
    }
    let Some(mut hi) = hi else {
        return lo;
    };
    while lo < hi {
        let aligned = (lo + (hi - lo) / 2) & !(PAGE - 1);
        if aligned <= lo {
            if let Some(m) = query(lo)
                && m.AllocationBase as usize == alloc_base
            {
                lo = (m.BaseAddress as usize).saturating_add(m.RegionSize);
            }
            break;
        }
        if let Some(m) = query(aligned)
            && m.AllocationBase as usize == alloc_base
        {
            lo = (m.BaseAddress as usize).saturating_add(m.RegionSize);
        } else {
            hi = aligned;
        }
    }
    lo
}

/// The views of the driver's shader cache in the process: base and length.
fn find() -> Vec<(usize, usize)> {
    if skip_on() { find_skipping() } else { find_walking() }
}

/// [`find`] stepping over each allocation whole ([`skip_allocation`]), and
/// sleeping 1 ms every 128 steps so the walk does not hold the address-space
/// lock against the title's threads.
fn find_skipping() -> Vec<(usize, usize)> {
    use windows_sys::Win32::System::Memory::MEM_MAPPED;
    use windows_sys::Win32::System::ProcessStatus::K32GetMappedFileNameW;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut views = Vec::new();
    let mut at = 0usize;
    let mut name = [0u16; 1024];
    let mut steps = 0u32;
    while let Some(m) = query(at) {
        let base = m.BaseAddress as usize;
        let alloc = m.AllocationBase as usize;
        let mut next = base.checked_add(m.RegionSize);
        if alloc != 0 {
            let end = skip_allocation(alloc, base.saturating_add(m.RegionSize));
            if m.Type == MEM_MAPPED && alloc == base && end.saturating_sub(base) >= MIN_CACHE_REGION {
                // SAFETY: our own process; `name` holds that many characters.
                let n = unsafe {
                    K32GetMappedFileNameW(GetCurrentProcess(), base as *const _, name.as_mut_ptr(), name.len() as u32)
                };
                if n > 0 && is_driver_cache(&String::from_utf16_lossy(&name[..n as usize])) {
                    views.push((base, end - base));
                }
            }
            if end > base {
                next = Some(end);
            }
        }
        steps = steps.wrapping_add(1);
        if steps.is_multiple_of(128) {
            std::thread::sleep(Duration::from_millis(1));
        }
        match next {
            Some(n) if n > at => at = n,
            _ => break,
        }
    }
    views
}

/// [`find`] as it was: region by region.
fn find_walking() -> Vec<(usize, usize)> {
    use windows_sys::Win32::System::Memory::{MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQuery};
    use windows_sys::Win32::System::ProcessStatus::K32GetMappedFileNameW;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut views = Vec::new();
    let mut at = 0usize;
    let mut name = [0u16; 1024];
    loop {
        // SAFETY: plain data filled in by the query.
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        if unsafe { VirtualQuery(at as *const _, &mut m, size_of_val(&m)) } == 0 {
            break;
        }
        let base = m.BaseAddress as usize;
        // One entry per view: its first region (a view's regions share its allocation base).
        if m.Type == MEM_MAPPED && m.AllocationBase as usize == base {
            // SAFETY: our own process; `name` holds that many characters.
            let n = unsafe {
                K32GetMappedFileNameW(
                    GetCurrentProcess(),
                    base as *const _,
                    name.as_mut_ptr(),
                    name.len() as u32,
                )
            };
            if n > 0 && is_driver_cache(&String::from_utf16_lossy(&name[..n as usize])) {
                views.push((base, view_len(base)));
            }
        }
        match base.checked_add(m.RegionSize) {
            Some(next) if next > at => at = next,
            _ => break,
        }
    }
    views
}

/// The length of the view at `base`: its regions while they share it as
/// their allocation base.
fn view_len(base: usize) -> usize {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
    let mut at = base;
    loop {
        // SAFETY: plain data filled in by the query.
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        if unsafe { VirtualQuery(at as *const _, &mut m, size_of_val(&m)) } == 0
            || m.AllocationBase as usize != base
        {
            return at - base;
        }
        at = m.BaseAddress as usize + m.RegionSize;
    }
}

/// Takes `[base, base + len)` out of the working set, [`PIECE`] bytes at a
/// time with `pause` between.
fn take_out(base: usize, len: usize, pause: Duration) {
    use windows_sys::Win32::System::Memory::VirtualUnlock;
    let mut at = base;
    while at < base + len {
        let n = PIECE.min(base + len - at);
        // SAFETY: a view of the process's own; on memory that is not locked the call
        // fails with ERROR_NOT_LOCKED and has taken the pages out of the working set.
        unsafe { VirtualUnlock(at as *const _, n) };
        at += n;
        std::thread::sleep(pause);
    }
}

/// The process's working set in bytes.
fn working_set() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: our own process and a sized structure.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    c.WorkingSetSize as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_start_the_nvidia_cache_walk_on_wine_when_requested() {
        for value in [None, Some(""), Some("-1"), Some("auto")] {
            assert_eq!(interval(false, value), 60);
            assert_eq!(interval(true, value), 0);
        }
        for wine in [true, false] {
            assert_eq!(interval(wine, Some("0")), 0);
            assert_eq!(interval(wine, Some(" 60 ")), 60);
        }
    }

    #[test]
    fn warming_is_on_for_nvidia_on_windows_unless_asked() {
        assert!(decide_warm(None, true, false));
        assert!(!decide_warm(None, true, true));
        assert!(!decide_warm(None, false, false));
        assert!(!decide_warm(Some("auto"), false, false));
        assert!(decide_warm(Some(" ON "), false, true));
        assert!(!decide_warm(Some("0"), true, false));
        assert!(!decide_warm(Some("no"), true, false));
    }

    #[test]
    fn the_warm_probe_compiles_and_differs_per_start() {
        use windows::core::s;
        assert_ne!(warm_source(1), warm_source(2));
        let a = crate::host::compile(&warm_source(1), s!("main"), s!("cs_5_1")).unwrap();
        let b = crate::host::compile(&warm_source(2), s!("main"), s!("cs_5_1")).unwrap();
        assert_ne!(a, b, "the literal is kept in the code");
    }

    #[test]
    fn a_view_is_taken_out_once() {
        let found = vec![(0x1000_0000, 8 << 30), (0x9000_0000, 2 << 30)];
        assert_eq!(fresh(found.clone(), &[]), found);
        assert_eq!(
            fresh(found.clone(), &[0x1000_0000]),
            vec![(0x9000_0000, 2 << 30)]
        );
        assert!(fresh(found, &[0x1000_0000, 0x9000_0000]).is_empty());
    }

    #[test]
    fn names_the_driver_cache() {
        assert!(is_driver_cache(
            r"\Device\HarddiskVolume3\Users\x\AppData\Local\NVIDIA\DXCache\408da91c99a368bd.nvph"
        ));
        assert!(is_driver_cache(
            r"\Device\HarddiskVolume3\Users\x\AppData\Local\NVIDIA\DxCache\0002a91c.nvph"
        ));
        assert!(!is_driver_cache(
            r"\Device\HarddiskVolume3\Users\x\AppData\Local\D3DSCache\31ef\a.dxcache-shm"
        ));
        assert!(!is_driver_cache(
            r"\Device\HarddiskVolume3\Windows\System32\locale.nls"
        ));
    }

    /// A touched view of a section is in the working set, and out of it
    /// after `take_out`; its bytes stay readable.
    #[test]
    fn takes_a_view_out_of_the_working_set() {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
            PAGE_READWRITE, UnmapViewOfFile,
        };
        use windows_sys::Win32::System::ProcessStatus::K32QueryWorkingSetEx;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        const LEN: usize = 8 << 20;
        let resident = |base: usize| {
            let mut q: Vec<[usize; 2]> = (0..LEN / 4096).map(|i| [base + i * 4096, 0]).collect();
            // SAFETY: our own process; `q` holds that many entries of two words.
            assert!(
                unsafe {
                    K32QueryWorkingSetEx(
                        GetCurrentProcess(),
                        q.as_mut_ptr().cast(),
                        (q.len() * 16) as u32,
                    )
                } != 0
            );
            q.iter().filter(|e| e[1] & 1 != 0).count()
        };
        // SAFETY: a section of ours, mapped, written, read and unmapped here.
        unsafe {
            let section = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                LEN as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            let view = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, LEN).Value as *mut u8;
            assert!(!view.is_null());
            for i in (0..LEN).step_by(4096) {
                view.add(i).write(i as u8 | 1);
            }
            let base = view as usize;
            assert_eq!(resident(base), LEN / 4096);
            assert_eq!(view_len(base), LEN);
            take_out(base, LEN, Duration::ZERO);
            if crate::host::on_wine() {
                // Wine 10 leaves the whole view resident. An explicit
                // request must still preserve its contents, checked below.
                assert_eq!(interval(true, None), 0);
            } else {
                assert!(
                    resident(base) < LEN / 4096 / 8,
                    "{} pages still in the working set",
                    resident(base)
                );
            }
            assert!(
                (0..LEN)
                    .step_by(4096)
                    .all(|i| view.add(i).read() == i as u8 | 1)
            );
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view.cast() });
            CloseHandle(section);
        }
    }
}
