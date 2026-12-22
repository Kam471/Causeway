//! The graphics driver's shader cache files, mapped into the process, kept
//! out of its working set, and warmed under a bounded startup hold.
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
//!
//! `LARP_DRIVER_CACHE_WARM` (default auto: on for NVIDIA on native Windows,
//! off on Wine/other vendors; `1`/`on`/`true`/`yes` forces, `0`/`off`/`false`/`no`
//! disables): at loading end, hold the title while a worker warms the
//! indirect-draw clamp pipeline (and, when the driver's cache is not mapped
//! yet, a tiny probe pipeline), with stalls bounded by a deadline and the
//! watchdog fed throughout. A large mapped DXCache view can be only the first
//! of several files; warming the clamp under the same hold and trim guard as
//! the probe keeps a secondary cache file's CRC walk from freezing the first
//! 3D scene (vodka 0a38d9b1/e55a8b27, #4984, credit @fromthemoonx;
//! clancy-larp 36fe69f, GPL-3.0-or-later).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Memory::WIN32_MEMORY_REGION_INFORMATION;

const DEFAULT_EVERY: u64 = 60;
/// Looks for views not yet taken out, then the thread ends.
const LOOKS: u32 = 5;
const PIECE: usize = 64 << 20;
const PAGE: usize = 4096;
const LARGE_VIEW: usize = 1 << 30;
/// A view of the driver's cache is at least this long; shorter mappings are
/// not asked for a name.
const MIN_CACHE_REGION: usize = 4 << 20;
const RAM_MARGIN: u64 = 512 << 20;

// Advisory only. The startup hold has its own deadline and never waits for
// this idle thread to finish or assumes a trim freed any RAM.
static PROBING: AtomicBool = AtomicBool::new(false);
static WARM_MAPPED: AtomicBool = AtomicBool::new(false);
static LAST_MAPPED_MB: AtomicU64 = AtomicU64::new(0);

pub(crate) fn is_probing() -> bool {
    PROBING.load(Ordering::Acquire)
}

fn warm_mapped() -> bool {
    WARM_MAPPED.load(Ordering::Acquire) && !is_probing()
}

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

/// Whether the address-space walk jumps over whole allocations
/// (`LARP_VODKA_VAS_SKIP`, default on; `0`/`off` steps through every region, as before).
fn skip_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_VODKA_VAS_SKIP"))
}

/// Starts the thread once (the frame line's second calls this).
pub(crate) fn second() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let every = every();
        if every == 0 {
            tracing::info!(
                "driver shader cache: working-set trim disabled"
            );
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("larp driver cache trim".into())
            .spawn(move || run(every));
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "driver shader cache: trim thread did not start");
        }
    });
    pressure_second();
}

/// Whether physical RAM pressure onset and sustained pressure ask the driver cache to give
/// its mappings back (`LARP_DRIVER_CACHE_PRESSURE_TRIM`, default on; `0` or `off` disables).
fn parse_pressure_trim(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some(v) if v == "0" || v.eq_ignore_ascii_case("off"))
}

fn pressure_trim_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_pressure_trim(std::env::var("LARP_DRIVER_CACHE_PRESSURE_TRIM").ok().as_deref());
        tracing::info!(
            on,
            "driver shader cache: trim mappings at the onset of physical RAM pressure and every 30 s while it lasts (LARP_DRIVER_CACHE_PRESSURE_TRIM)"
        );
        on
    })
}

/// Whether RAM pressure holds with `headroom` `(commit, physical)` bytes:
/// either side under 2 GiB on entry, 3 GiB while it lasts (Tequila 0.5.0
/// `heaps::ram_pressure`), so one sample near the line does not flap the
/// onset edge.
fn ram_pressure(previous: bool, headroom: Option<(u64, u64)>) -> bool {
    let Some((commit, physical)) = headroom else {
        return previous;
    };
    commit.min(physical) < if previous { 3 << 30 } else { 2 << 30 }
}

/// Seconds [`second`] has seen physical RAM pressure without a break.
static PRESSURE_SECONDS: AtomicU32 = AtomicU32::new(0);
/// While physical RAM pressure lasts, the driver cache is asked again this
/// often. The first request can be refused (preloads still being made), and
/// the driver faults trimmed pages back in at its next compiles: one request
/// at the onset left a 16 GiB DXCache view resident for a whole drive at
/// 187 MB free RAM (Tequila 0.5 test5, 2026-12-19; `23e524a`).
const RETRIM_EVERY_S: u32 = 30;

/// Whether RAM pressure with physical RAM the short side asks the driver
/// cache to trim its mappings: at its onset (`was` to `now`), then every
/// [`RETRIM_EVERY_S`] seconds it lasts (`seconds`, counted from the onset).
/// Commit pressure alone is not relieved by unmapping pages (Tequila 0.5.0
/// `049a896`, re-trim `23e524a`).
fn retrims_on_pressure(was: bool, now: bool, headroom: Option<(u64, u64)>, seconds: u32) -> bool {
    now && (!was || (seconds != 0 && seconds.is_multiple_of(RETRIM_EVERY_S)))
        && headroom.is_some_and(|(commit, physical)| physical <= commit)
}

/// Last [`ram_pressure`] answer, for its hysteresis.
static LOW_RAM: AtomicBool = AtomicBool::new(false);
/// A pressure-triggered trim thread is in flight.
static PRESSURE_TRIM_RUNNING: AtomicBool = AtomicBool::new(false);

/// Samples physical RAM headroom once a second (the frame line) and asks
/// the driver cache to trim once on the onset of physical RAM pressure.
fn pressure_second() {
    if every() == 0 || !pressure_trim_enabled() {
        return;
    }
    let headroom = crate::pipeline::avail_memory_headroom();
    let was = LOW_RAM.load(Ordering::Relaxed);
    let now = ram_pressure(was, headroom);
    LOW_RAM.store(now, Ordering::Relaxed);
    let seconds = if now && was {
        PRESSURE_SECONDS.fetch_add(1, Ordering::Relaxed).saturating_add(1)
    } else {
        PRESSURE_SECONDS.store(0, Ordering::Relaxed);
        0
    };
    if retrims_on_pressure(was, now, headroom, seconds) {
        retrim_under_pressure();
    }
}

/// Takes every mapped driver-cache view out of the working set once, on the
/// onset of physical RAM pressure; one thread at a time.
fn retrim_under_pressure() {
    if PRESSURE_TRIM_RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("larp driver cache pressure trim".into())
        .spawn(|| {
            retrim_all();
            PRESSURE_TRIM_RUNNING.store(false, Ordering::Release);
        });
    if let Err(e) = spawned {
        PRESSURE_TRIM_RUNNING.store(false, Ordering::Release);
        tracing::warn!(error = %e, "driver shader cache: pressure trim thread did not start");
    }
}

/// Takes all driver-cache views `find` returns out of the working set once.
fn retrim_all() {
    let views = find();
    if views.is_empty() {
        return;
    }
    let before = working_set();
    let mapped: u64 = views.iter().map(|v| v.len as u64).sum();
    for view in &views {
        take_out(view, || {});
    }
    let after = working_set();
    let mb = |b: u64| b >> 20;
    tracing::info!(
        "driver shader cache: physical RAM low, {} views of {} MB taken out of the working set once; the working set {} -> {} MB",
        views.len(),
        mb(mapped),
        mb(before),
        mb(after),
    );
}

/// Whether a mapped file is the driver's shader cache, by its path as the
/// system gives it (`\Device\HarddiskVolumeN\...\NVIDIA\DXCache\x.nvph`).
///
/// @HombaGay420 (#3816): a relocated cache (`%LOCALAPPDATA%\NVIDIA\DXCache` as a junction or
/// symlink to another folder, #3815) maps under its target's path instead, so
/// views under the resolved cache folder count as well.
fn is_driver_cache(path: &str) -> bool {
    in_driver_cache(path, resolved_cache_dir())
}

fn in_driver_cache(path: &str, resolved: Option<&str>) -> bool {
    let path = path.to_ascii_lowercase();
    path.contains("\\nvidia\\dxcache\\") || resolved.is_some_and(|dir| path.starts_with(dir))
}

fn cache_dir() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("NVIDIA").join("DXCache"))
}

// read_dir follows the same directory junction as final_nt_path. Its NT
// device name is for matching mapped views, not a Win32 directory path.
// Count only top-level files, without opening their contents.
fn cache_inventory(dir: &std::path::Path) -> Option<Vec<(String, u64)>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut files = Vec::new();
    for (i, entry) in entries.enumerate() {
        if i >= 65_536 {
            return None;
        }
        let entry = entry.ok()?;
        let metadata = entry.metadata().ok()?;
        if metadata.is_file() {
            files.push((entry.file_name().into_string().ok()?, metadata.len()));
        }
    }
    Some(files)
}

fn cache_bytes(dir: &std::path::Path) -> Option<u64> {
    cache_inventory(dir)?.into_iter().try_fold(0u64, |sum, (_, size)| sum.checked_add(size))
}

// A junction changes the NT path prefix (#3816). Match each disk file
// against the leaf names of all its mappings, including partial views.
fn unmapped_large_bytes(files: &[(String, u64)], views: &[CacheView]) -> u64 {
    files.iter()
        .filter(|(name, size)| {
            *size >= LARGE_VIEW as u64 && !views.iter().any(|view| {
                view.path.rsplit('\\').next().unwrap_or_default().eq_ignore_ascii_case(name)
            })
        })
        .fold(0u64, |sum, (_, size)| sum.saturating_add(*size))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WarmMode {
    Off,
    On,
    Auto,
}

impl WarmMode {
    fn parse(value: Option<&str>) -> Self {
        match value.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "false" | "no" => Self::Off,
            "1" | "on" | "true" | "yes" => Self::On,
            _ => Self::Auto,
        }
    }
}

fn decide_warm(asked: Option<&str>, nvidia: bool, wine: bool) -> bool {
    match asked.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => true,
        Some("0" | "off" | "false" | "no") => false,
        _ => nvidia && !wine,
    }
}

/// The active startup warm mode, or `None` when `LARP_DRIVER_CACHE_WARM`
/// leaves the old startup path (off explicitly, or auto on another vendor or
/// under Wine).
fn effective_warm_mode(asked: Option<&str>, nvidia: bool, wine: bool) -> Option<WarmMode> {
    decide_warm(asked, nvidia, wine).then(|| WarmMode::parse(asked))
}

fn fits_in_ram(available: Option<u64>, cache: Option<u64>) -> bool {
    let required = cache.and_then(|n| n.checked_add(RAM_MARGIN));
    matches!((available, required), (Some(avail), Some(needed)) if avail >= needed)
}

/// `\Device\HarddiskVolumeN\...\` (lowercase, trailing backslash) of the
/// folder `%LOCALAPPDATA%\NVIDIA\DXCache` finally resolves to, once. The
/// system follows junctions and symlinks while opening (a reparse loop just
/// fails to open), and this only widens which mapped views count. It never
/// deletes or writes anything there; a trim only drops pages from our working set.
fn resolved_cache_dir() -> Option<&'static str> {
    static DIR: OnceLock<Option<String>> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = cache_dir()?;
        let resolved = final_nt_path(&dir)?;
        tracing::debug!(dir = %dir.display(), %resolved, "driver shader cache folder");
        Some(resolved)
    })
    .as_deref()
}

fn final_nt_path(dir: &std::path::Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, GetFinalPathNameByHandleW, OPEN_EXISTING, VOLUME_NAME_NT,
    };
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated path; no access rights, only to name the folder.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut name = [0u16; 1024];
    // SAFETY: a valid handle; writes at most name.len() words.
    let n = unsafe {
        GetFinalPathNameByHandleW(handle, name.as_mut_ptr(), name.len() as u32, VOLUME_NAME_NT)
    };
    // SAFETY: the handle opened above.
    unsafe { CloseHandle(handle) };
    let n = n as usize;
    (n > 0 && n < name.len()).then(|| cache_prefix(&String::from_utf16_lossy(&name[..n])))?
}

/// Lowercase with one trailing backslash, so `...\DXCache2` never matches.
/// Refuses a bare volume root, which would accept every mapped file on it.
fn cache_prefix(nt: &str) -> Option<String> {
    let trimmed = nt.trim_end_matches('\\');
    let rest = trimmed.strip_prefix("\\Device\\")?;
    // At least volume plus one folder.
    (rest.matches('\\').count() >= 1).then(|| format!("{}\\", trimmed.to_ascii_lowercase()))
}

#[derive(Clone, PartialEq, Eq)]
struct CacheView {
    base: usize,
    len: usize,
    path: String,
}

// Serialize scans and trims so a stale snapshot cannot forget a mapping the
// other thread just trimmed. Never hold this lock across a driver compile.
struct TrimState {
    done: Vec<CacheView>,
    // Only a successful startup check permits later trims to open the
    // inline compilation gate. A skipped probe keeps bounded worker waits.
    allow_inline: bool,
}

static STATE: Mutex<TrimState> = Mutex::new(TrimState { done: Vec::new(), allow_inline: false });

#[derive(Debug, PartialEq, Eq)]
enum WarmAction {
    Skip,
    Probe,
    ProbeMapped,
    Clamp,
    ClampOnWorkers,
    Trim,
}

impl TrimState {
    fn begin_warm(
        &mut self,
        mode: WarmMode,
        views: &[CacheView],
        unmapped: Option<u64>,
        has_headroom: impl FnOnce(Option<u64>) -> bool,
    ) -> WarmAction {
        // Off still permits trimming existing views. Do not enable inline
        // compiles until all requested startup work has succeeded.
        self.allow_inline = false;
        match mode {
            WarmMode::On => WarmAction::Probe,
            WarmMode::Off if !needs_probe(views) => WarmAction::Trim,
            WarmMode::Off => WarmAction::Skip,
            WarmMode::Auto if needs_probe(views) => {
                if has_headroom(None) { WarmAction::Probe } else { WarmAction::Skip }
            }
            WarmMode::Auto => match unmapped {
                Some(0) => WarmAction::Clamp,
                None => WarmAction::ProbeMapped,
                Some(bytes) => {
                    if has_headroom(Some(bytes)) { WarmAction::ProbeMapped } else { WarmAction::ClampOnWorkers }
                }
            },
        }
    }

    fn publish_warm(&self) -> bool {
        let mapped = self.allow_inline && !is_probing() && !needs_probe(&self.done);
        WARM_MAPPED.store(mapped, Ordering::Release);
        mapped
    }
}

// The startup thread sets PROBING under STATE before releasing it to
// compile. Check under the same lock and keep it through every take_out.
fn lock_for_trim() -> Option<std::sync::MutexGuard<'static, TrimState>> {
    let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    (!is_probing()).then_some(state)
}

struct ProbeGuard<'a>(&'a AtomicBool);

impl<'a> ProbeGuard<'a> {
    fn begin(flag: &'a AtomicBool) -> Self {
        flag.store(true, Ordering::Release);
        Self(flag)
    }
}

impl Drop for ProbeGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn needs_probe(views: &[CacheView]) -> bool {
    !views.iter().any(|v| v.len >= LARGE_VIEW)
}

fn trim_views(
    done: &mut Vec<CacheView>,
    fresh: &[&CacheView],
    retrim: bool,
    mut trim: impl FnMut(&CacheView) -> u64,
) -> u64 {
    let earlier = done.len();
    let mut skipped = 0;
    for &view in fresh {
        let missed = trim(view);
        skipped += missed;
        if missed == 0 {
            done.push(view.clone());
        }
    }
    if retrim {
        for view in &done[..earlier] {
            skipped += trim(view);
        }
    }
    skipped
}

/// An internal, never dispatched PSO. Its literal changes on every launch
/// and survives optimization because the shader writes it to the UAV.
fn warm_source(literal: u32) -> String {
    format!("RWByteAddressBuffer u : register(u0); [numthreads(1, 1, 1)] void main() {{ u.Store(0, {literal}u); }}")
}

fn compile_probe() -> windows::core::Result<()> {
    use crate::host;
    use std::mem::ManuallyDrop;
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_COMPUTE_PIPELINE_STATE_DESC, D3D12_ROOT_PARAMETER_TYPE_UAV,
        D3D12_SHADER_BYTECODE, ID3D12PipelineState,
    };
    use windows::core::s;

    let device = &host::host().ok_or_else(windows::core::Error::empty)?.device;
    let literal = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_millis() as u32;
    let source = warm_source(literal);
    let code = host::compile(&source, s!("main"), s!("cs_5_1"))?;
    let params = [host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)];
    let root = host::root_signature_from_params(device, &params)?;
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: ManuallyDrop::new(Some(root)),
        CS: D3D12_SHADER_BYTECODE {
            pShaderBytecode: code.as_ptr().cast(),
            BytecodeLength: code.len(),
        },
        ..Default::default()
    };
    // SAFETY: the signature and shader bytes live through creation.
    let result = unsafe { device.CreateComputePipelineState::<ID3D12PipelineState>(&desc) };
    drop(ManuallyDrop::into_inner(desc.pRootSignature));
    result.map(drop)
}

fn wait_for_probe(
    recv: &std::sync::mpsc::Receiver<bool>,
    interval: Duration,
    limit: Duration,
    mut progress: impl FnMut(Duration),
) -> Result<bool, std::sync::mpsc::RecvTimeoutError> {
    use std::sync::mpsc::RecvTimeoutError;
    let start = Instant::now();
    loop {
        let remaining = limit.saturating_sub(start.elapsed());
        match recv.recv_timeout(interval.min(remaining)) {
            Err(RecvTimeoutError::Timeout) if start.elapsed() < limit => progress(start.elapsed()),
            result => return result,
        }
    }
}

fn probe(
    guard: ProbeGuard<'static>,
    warm: impl FnOnce() -> bool + Send + 'static,
) -> Result<(), &'static str> {
    use std::sync::mpsc::RecvTimeoutError;
    let (send, recv) = std::sync::mpsc::channel();
    let worker = std::thread::Builder::new().name("larp-cache-probe".into()).spawn(move || {
        // @fromthemoonx (#4984): keep both driver calls under one deadline
        // and trim guard.
        let ok = warm();
        drop(guard);
        let _ = send.send(ok);
    });
    let worker = worker.map_err(|_| "spawn failed")?;
    // Mapping the file precedes the driver's CRC walk. Keep the render
    // phase held and the watchdog fed until the driver actually returns.
    let result = wait_for_probe(&recv, Duration::from_secs(15), Duration::from_secs(600), |elapsed| {
        tracing::info!(elapsed_s = elapsed.as_secs(), "driver shader cache: waiting for startup probe");
    });
    if result == Err(RecvTimeoutError::Timeout) {
        // Never release the title into the driver's global lock.
        crate::host::fail_without_device(
            "NVIDIA driver cache probe exceeded 600 s. Retry with LARP_DRIVER_CACHE_WARM=0.",
        );
    }
    worker.join().map_err(|_| "thread exited")?;
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err("compile failed"),
        Err(_) => Err("thread exited"),
    }
}

/// Whether the cache warm's effective gate is open on this host and setting:
/// NVIDIA on native Windows unless `LARP_DRIVER_CACHE_WARM` disables it, or
/// forced on by `1`/`on`.
pub(crate) fn adaptive() -> bool {
    if crate::host::host().is_none() {
        return false;
    }
    let asked = std::env::var("LARP_DRIVER_CACHE_WARM").ok();
    let nvidia = crate::vendor::vendor() == crate::vendor::NVIDIA;
    let wine = crate::host::on_wine();
    effective_warm_mode(asked.as_deref(), nvidia, wine).is_some()
}

// @fromthemoonx (15df36d1): after the first launch the cached clamp
// may no longer trigger the driver's mapping of a second cache file.
fn startup_shaders(probe: impl FnOnce() -> bool, clamp: impl FnOnce() -> bool) -> bool {
    let probe_ok = probe();
    let clamp_ok = clamp();
    clamp_ok && probe_ok
}

/// `LARP_DRIVER_CACHE_WARM` (default auto: on for NVIDIA on native Windows,
/// off on Wine/other vendors; `1`/`on` forces, `0`/`off` disables): hold the
/// title at the end of loading while the indirect clamp (and a probe, when
/// the cache is not mapped yet) is warmed on a worker under a bounded
/// deadline. `0`/`off` (or auto on another vendor/Wine) returns before the
/// scan, restoring the old no-hold startup path.
pub(crate) fn warm_at_startup(warm_clamp: impl FnOnce() -> bool + Send + 'static) {
    if crate::host::host().is_none() {
        return;
    }
    let asked = std::env::var("LARP_DRIVER_CACHE_WARM").ok();
    let nvidia = crate::vendor::vendor() == crate::vendor::NVIDIA;
    let wine = crate::host::on_wine();
    let Some(mode) = effective_warm_mode(asked.as_deref(), nvidia, wine) else {
        tracing::info!(
            on = false,
            "pipelines: the driver's shader cache is warmed at the end of loading (LARP_DRIVER_CACHE_WARM)"
        );
        return;
    };
    tracing::info!(
        on = true,
        mode = ?mode,
        "pipelines: the driver's shader cache is warmed at the end of loading (LARP_DRIVER_CACHE_WARM)"
    );
    let _ = warm_views(
        mode,
        find,
        || cache_inventory(&cache_dir()?),
        startup_headroom,
        || compile_probe().is_ok(),
        warm_clamp,
        |view| take_out(view, || {}),
    );
}

fn startup_headroom(bytes_override: Option<u64>) -> bool {
    let cache = bytes_override.or_else(|| cache_dir().and_then(|dir| cache_bytes(&dir)));
    let available = crate::host::available_physical_ram();
    if fits_in_ram(available, cache) {
        return true;
    }
    let mb = |n: Option<u64>| n.map_or_else(|| "unknown".to_owned(), |n| (n >> 20).to_string());
    tracing::info!(
        status = if bytes_override.is_some() { "second_file_low_ram" } else { "skipped_low_ram" },
        avail_phys_mb = %mb(available), cache_mb = %mb(cache), unmapped_mb = bytes_override.map(|n| n >> 20),
        margin_mb = RAM_MARGIN >> 20,
        "driver shader cache: insufficient or unknown RAM headroom, keeping compiles on workers"
    );
    false
}

// Returns whether the caller should wake pipeline workers after releasing STATE.
fn warm_views(
    mode: WarmMode,
    mut scan: impl FnMut() -> Vec<CacheView>,
    inventory: impl FnOnce() -> Option<Vec<(String, u64)>>,
    has_headroom: impl FnOnce(Option<u64>) -> bool,
    compile: impl FnOnce() -> bool + Send + 'static,
    warm_clamp: impl FnOnce() -> bool + Send + 'static,
    trim: impl FnMut(&CacheView) -> u64,
) -> bool {
    let started = Instant::now();
    if mode == WarmMode::Off {
        tracing::info!(status = "disabled", "driver shader cache: startup warm-map disabled");
    }
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let mut views = scan();
    let unmapped = if mode == WarmMode::Auto && !needs_probe(&views) {
        let files = inventory();
        if files.is_none() {
            tracing::info!(inventory = "unknown", "driver shader cache: probing with a view mapped");
        }
        files.map(|files| unmapped_large_bytes(&files, &views))
    } else {
        None
    };
    let action = state.begin_warm(mode, &views, unmapped, has_headroom);
    if action == WarmAction::Skip {
        return false;
    }
    let run_probe = matches!(action, WarmAction::Probe | WarmAction::ProbeMapped);
    let status = if action == WarmAction::Trim {
        "already mapped"
    } else {
        let guard = ProbeGuard::begin(&PROBING);
        drop(state);
        let before = Instant::now();
        let result = probe(guard, move || startup_shaders(|| !run_probe || compile(), warm_clamp));
        let elapsed = before.elapsed();
        state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let previous = views;
        views = scan();
        if run_probe && elapsed > Duration::from_secs(10) && views.iter().any(|v| !previous.contains(v)) {
            tracing::info!(
                elapsed_ms = elapsed.as_millis(),
                "driver shader cache: mapping new views can cost this time on every launch. Clearing NVIDIA's shader cache removes duplicate files."
            );
        }
        state.allow_inline = result.is_ok() && action != WarmAction::ClampOnWorkers;
        result.err().unwrap_or(if run_probe { "compiled" } else { "clamp warmed" })
    };
    let done = &mut state.done;
    done.retain(|view| views.contains(view));
    let fresh: Vec<_> = views.iter().filter(|v| !done.contains(v)).collect();
    let skipped = trim_views(done, &fresh, false, trim);
    let mapped = state.publish_warm();
    debug_assert_eq!(mapped, warm_mapped());
    tracing::info!(
        probe = run_probe, unmapped_mb = unmapped.map(|n| n >> 20), status,
        views = views.len(), mapped_mb = LAST_MAPPED_MB.load(Ordering::Relaxed), warm_mapped = mapped,
        skipped, elapsed_ms = started.elapsed().as_millis(),
        "driver shader cache: startup warm-map"
    );
    !fresh.is_empty()
}

/// Shiraz 2.6, for the low RAM guard (`larp_hle` dstorage `lowram`): one
/// pass that takes the driver's shader cache views out of the process's
/// working set now, whatever `LARP_DRIVER_CACHE_TRIM` says. With "use spare
/// RAM" it is 0, so the trimmer never runs and the views stay in the working
/// set however low the PC's free RAM gets. The pages stay in the system's
/// file cache and come back when the driver reads them. On its own idle
/// thread; returns at once, and a pass already running is not doubled.
/// Shiraz 2.8: once the title's render phases are built with every queued
/// pipeline made, one pass takes the driver's shader cache out of the
/// process's working set before the world's streaming burst. The pages stay
/// in Windows' file cache and return on a soft fault if the driver reads
/// them. `LARP_DRIVER_CACHE_TRIM=0` keeps them in, restoring the old
/// use-spare-RAM path exactly.
pub(crate) fn settle_after_pipelines() {
    if every() == 0 || crate::host::on_wine() || crate::vendor::vendor() != crate::vendor::NVIDIA {
        return;
    }
    let free_mb = crate::host::available_physical_ram().map_or(0, |b| b >> 20);
    trim_for(free_mb, "once every pipeline is made (Shiraz 2.8; LARP_DRIVER_CACHE_TRIM=0 keeps it in)");
}

pub(crate) fn trim_now(free_mb: u64) {
    trim_for(free_mb, "for low free RAM (low RAM guard)");
}

fn trim_for(free_mb: u64, why: &'static str) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if crate::host::on_wine() || RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let started = std::thread::Builder::new().name("larp-driver-cache-trim".into()).spawn(move || {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_IDLE};
        // SAFETY: this thread's own priority.
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_IDLE);
        }
        let t0 = std::time::Instant::now();
        let views = find();
        let mapped: u64 = views.iter().map(|v| v.len as u64).sum();
        for view in &views {
            take_out(view, || {});
        }
        let free_after_mb = crate::host::available_physical_ram().map(|b| b >> 20);
        tracing::info!(
            pc_ram_free_mb = free_mb,
            pc_ram_free_after_mb = free_after_mb,
            views = views.len(),
            mapped_mb = mapped >> 20,
            elapsed_ms = t0.elapsed().as_millis(),
            "driver shader cache: taken out of the working set {why}"
        );
        RUNNING.store(false, Ordering::Release);
    });
    if started.is_err() {
        RUNNING.store(false, Ordering::Release);
    }
}

fn run(every: u64) {
    for look in 1..=LOOKS {
        std::thread::sleep(Duration::from_secs(every));
        let Some(mut state) = lock_for_trim() else {
            tracing::debug!(look, "driver shader cache: skipping trim while startup probe is active");
            continue;
        };
        let views = find();
        let done = &mut state.done;
        done.retain(|view| views.contains(view));
        let fresh: Vec<_> = views.iter().filter(|v| !done.contains(v)).collect();
        if fresh.is_empty() {
            state.publish_warm();
            continue;
        }
        let before = working_set();
        let skipped = trim_views(done, &fresh, false, |view| take_out(view, || {}));
        state.publish_warm();
        let after = working_set();
        let mb = |b: u64| b >> 20;
        tracing::info!(
            "driver shader cache (LARP_DRIVER_CACHE_TRIM), look {look} of {LOOKS}: {} views of {} MB mapped; \
             new views {} trimmed from the working set ({skipped} pieces skipped as the range was no longer that view, must be 0); \
             the working set {} -> {} MB",
            views.len(),
            views.iter().map(|v| v.len as u64).sum::<u64>() >> 20,
            fresh.len(),
            mb(before),
            mb(after),
        );
    }
}

fn query(at: usize) -> Option<windows_sys::Win32::System::Memory::MEMORY_BASIC_INFORMATION> {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
    // SAFETY: plain data filled in by the query.
    let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    (unsafe { VirtualQuery(at as *const _, &mut m, size_of_val(&m)) } != 0).then_some(m)
}

fn mapped_path(at: usize) -> Option<String> {
    use windows_sys::Win32::System::ProcessStatus::K32GetMappedFileNameW;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut name = [0u16; 1024];
    // SAFETY: queries a mapping in this process and writes at most name.len() words.
    let n = unsafe {
        K32GetMappedFileNameW(
            GetCurrentProcess(),
            at as *const _,
            name.as_mut_ptr(),
            name.len() as u32,
        )
    };
    (n > 0 && (n as usize) < name.len()).then(|| String::from_utf16_lossy(&name[..n as usize]))
}

/// Query the whole allocation containing `at`, even across protection changes.
/// Cache only the API address. The mapping can change between pieces.
fn allocation_info(at: usize) -> Option<WIN32_MEMORY_REGION_INFORMATION> {
    use std::ffi::c_void;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows_sys::Win32::System::Memory::MemoryRegionInfo;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    type Query = unsafe extern "system" fn(*mut c_void, *const c_void, i32, *mut c_void, usize, *mut usize) -> i32;
    static API: std::sync::OnceLock<Option<Query>> = std::sync::OnceLock::new();
    let query = API.get_or_init(|| {
        if crate::host::on_wine() {
            return None;
        }
        // SAFETY: the memory API set resolves to an already loaded system
        // module. The signature matches QueryVirtualMemoryInformation.
        unsafe {
            let module = GetModuleHandleA(c"api-ms-win-core-memory-l1-1-4.dll".as_ptr().cast());
            if module.is_null() {
                return None;
            }
            let proc = GetProcAddress(module, c"QueryVirtualMemoryInformation".as_ptr().cast())?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(proc))
        }
    });
    let query = query.as_ref()?;

    let mut info = WIN32_MEMORY_REGION_INFORMATION::default();
    // SAFETY: the query inspects our own address space and fills the
    // supplied structure. The allocation can disappear between queries.
    let ok = unsafe {
        query(
            GetCurrentProcess(),
            at as *const _,
            MemoryRegionInfo,
            std::ptr::from_mut(&mut info).cast(),
            size_of_val(&info),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(info)
}

fn allocation_end(base: usize, from: usize) -> Option<usize> {
    let info = allocation_info(base)?;
    let end = base.checked_add(info.RegionSize)?;
    (info.AllocationBase as usize == base && end >= from && end.is_multiple_of(PAGE)).then_some(end)
}

/// Skip the allocation in one query where possible, falling back to
/// galloping and binary search with `VirtualQuery` from `from`.
/// Avoids walking tens of thousands of 4KB/64KB sub-regions inside fragmented
/// `MEM_PRIVATE` game arenas or 16 GB DXCache `MEM_MAPPED` views (cut `find()`
/// from ~80,000 ms / 35% kernel CPU down to <50 ms).
fn skip_allocation(alloc_base: usize, from: usize) -> usize {
    allocation_end(alloc_base, from).unwrap_or_else(|| walk_allocation(alloc_base, from))
}

fn walk_allocation(alloc_base: usize, from: usize) -> usize {
    let mut lo = from;
    let mut step = 64usize << 10; // start at 64 KiB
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
        let mid = lo + ((hi - lo) / 2);
        let aligned = mid & !(PAGE - 1);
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

// memoryapi.h: MappedDataFile is the second bit, independent of other attributes.
const MAPPED_DATA_FILE: u32 = 1 << 1;

/// At an allocation boundary the region query gives us its complete extent
/// without first walking the page table of a potentially multi-GiB region.
/// A hole, an interior address after a concurrent remap, or unavailable
/// metadata goes through the original VirtualQuery walk.
fn allocation_span(at: usize, info: &WIN32_MEMORY_REGION_INFORMATION) -> Option<(usize, bool)> {
    let end = at.checked_add(info.RegionSize)?;
    if at == 0 || info.AllocationBase as usize != at || end <= at || !end.is_multiple_of(PAGE) {
        return None;
    }
    // SAFETY: the query initializes this union. All bit patterns are valid u32s.
    let flags = unsafe { info.Anonymous.Flags };
    Some((end, flags & MAPPED_DATA_FILE != 0))
}

fn scan_region(at: usize) -> Option<(usize, bool)> {
    use windows_sys::Win32::System::Memory::MEM_MAPPED;
    if let Some(span) = allocation_info(at).and_then(|info| allocation_span(at, &info)) {
        return Some(span);
    }
    let m = query(at)?;
    let base = m.BaseAddress as usize;
    let alloc = m.AllocationBase as usize;
    let next = base.checked_add(m.RegionSize)?;
    if alloc == 0 {
        return Some((next, false));
    }
    if m.Type == MEM_MAPPED && alloc == base && base == at {
        let len = view_len(base);
        return if len == 0 { Some((next, false)) } else { Some((base.checked_add(len)?, true)) };
    }
    Some((skip_allocation(alloc, next), false))
}

/// The views of the driver's shader cache in the process: base, length and
/// mapped path.
fn find() -> Vec<CacheView> {
    let views = if skip_on() { find_skipping() } else { find_walking() };
    let mapped: u64 = views.iter().map(|v| v.len as u64).sum();
    LAST_MAPPED_MB.store(mapped >> 20, Ordering::Relaxed);
    views
}

/// [`find`] stepping over each allocation whole ([`skip_allocation`]), and
/// sleeping 1 ms every 128 steps so the walk does not hold the address-space
/// lock against the title's threads.
fn find_skipping() -> Vec<CacheView> {
    let mut views = Vec::new();
    let mut at = 0usize;
    let mut steps = 0u32;
    while let Some((end, file)) = scan_region(at) {
        if end <= at {
            break;
        }
        let len = end - at;
        if file && len >= MIN_CACHE_REGION
            && let Some(path) = mapped_path(at).filter(|p| is_driver_cache(p))
        {
            views.push(CacheView { base: at, len, path });
        }
        at = end;
        steps = steps.wrapping_add(1);
        if steps.is_multiple_of(128) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    views
}

/// [`find`] as it was with `LARP_VODKA_VAS_SKIP=0`: region by region.
fn find_walking() -> Vec<CacheView> {
    use windows_sys::Win32::System::Memory::{MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQuery};
    let mut views = Vec::new();
    let mut at = 0usize;
    loop {
        // SAFETY: plain data filled in by the query.
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        if unsafe { VirtualQuery(at as *const _, &mut m, size_of_val(&m)) } == 0 {
            break;
        }
        let base = m.BaseAddress as usize;
        // One entry per view: its first region (a view's regions share its allocation base).
        if m.Type == MEM_MAPPED && m.AllocationBase as usize == base
            && let Some(path) = mapped_path(base).filter(|p| is_driver_cache(p))
        {
            views.push(CacheView { base, len: view_len(base), path });
        }
        match base.checked_add(m.RegionSize) {
            Some(next) if next > at => at = next,
            _ => break,
        }
    }
    views
}

/// The length of the view at `base`: its regions while they share it as
/// their allocation base (O(log N) via [`skip_allocation`]).
fn view_len(base: usize) -> usize {
    let Some(m) = query(base) else {
        return 0;
    };
    if m.AllocationBase as usize != base {
        return 0;
    }
    let end = skip_allocation(base, (m.BaseAddress as usize).saturating_add(m.RegionSize));
    end.saturating_sub(base)
}

/// A single allocation snapshot must cover both endpoints of `[at, last]`.
fn covers_piece(
    view: &CacheView,
    at: usize,
    last: usize,
    info: &WIN32_MEMORY_REGION_INFORMATION,
) -> bool {
    // SAFETY: the query initialized the union; all bit patterns are valid u32s.
    let flags = unsafe { info.Anonymous.Flags };
    flags & MAPPED_DATA_FILE != 0
        && info.AllocationBase as usize == view.base
        && info.RegionSize == view.len
        && view.base <= at
        && at <= last
        && view
            .base
            .checked_add(info.RegionSize)
            .is_some_and(|end| last < end)
}

fn still_view(view: &CacheView, at: usize, last: usize) -> bool {
    // VirtualQuery can scan the whole remaining run of identical pages
    // at each endpoint, repeatedly walking the tail of a multi-GiB view.
    if let Some(info) = allocation_info(at) {
        return covers_piece(view, at, last, &info);
    }
    // Wine, older Windows, or a failed query. Never retry a known mismatch.
    [at, last].into_iter().all(|addr| {
        query(addr).is_some_and(|m| {
            m.Type == windows_sys::Win32::System::Memory::MEM_MAPPED
                && m.AllocationBase as usize == view.base
        })
    })
}

/// Takes `[base, base + len)` out of the working set, [`PIECE`] bytes at a
/// time with 2 ms between, each piece only while the range is still that
/// view. Returns the pieces skipped (must be 0). `piece` runs before each.
fn take_out(view: &CacheView, piece: impl Fn()) -> u64 {
    use windows_sys::Win32::System::Memory::VirtualUnlock;
    let mut at = view.base;
    let Some(end) = view.base.checked_add(view.len) else {
        return view.len.div_ceil(PIECE) as u64;
    };
    let mut skipped = 0;
    while at < end {
        piece();
        let n = PIECE.min(end - at);
        if !still_view(view, at, at + n - 1)
            || mapped_path(at).as_deref() != Some(view.path.as_str())
        {
            skipped += (end - at).div_ceil(PIECE) as u64;
            break;
        }
        // SAFETY: a view of the process's own, checked just above; on memory
        // that is not locked the call fails with ERROR_NOT_LOCKED and has
        // taken the pages out of the working set.
        unsafe { VirtualUnlock(at as *const _, n) };
        at += n;
        std::thread::sleep(Duration::from_millis(2));
    }
    skipped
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

    // Only tests exercising the real startup guard share STATE and PROBING.
    static STARTUP_TEST: Mutex<()> = Mutex::new(());

    fn cache_view(len: usize) -> CacheView {
        CacheView { base: PAGE, len, path: String::new() }
    }

    fn named_view(base: usize, len: usize) -> CacheView {
        CacheView { base, len, path: String::new() }
    }

    #[test]
    fn startup_warm_modes_default_to_auto() {
        for value in ["0", " off ", "FALSE", "no"] {
            assert_eq!(WarmMode::parse(Some(value)), WarmMode::Off);
        }
        for value in ["1", "ON", " true ", "yes"] {
            assert_eq!(WarmMode::parse(Some(value)), WarmMode::On);
        }
        for value in [None, Some("auto"), Some(""), Some("2"), Some("invalid")] {
            assert_eq!(WarmMode::parse(value), WarmMode::Auto);
        }
    }

    #[test]
    fn pressure_trims_at_the_onset_with_physical_ram_the_short_side() {
        let gib = 1u64 << 30;
        // Onset with physical at or below commit: one pass.
        assert!(retrims_on_pressure(false, true, Some((8 * gib, gib)), 0));
        assert!(retrims_on_pressure(false, true, Some((gib, gib)), 0));
        // Commit-only pressure, no pressure, or no sample: no pass.
        assert!(!retrims_on_pressure(false, true, Some((gib, 8 * gib)), 0));
        assert!(!retrims_on_pressure(false, false, Some((8 * gib, gib)), 0));
        assert!(!retrims_on_pressure(false, true, None, 0));
        // Hysteresis: 2 GiB to enter, 3 GiB while it lasts, unknown keeps the last answer.
        assert!(ram_pressure(false, Some((2 * gib - 1, 16 * gib))));
        assert!(!ram_pressure(false, Some((2 * gib, 16 * gib))));
        assert!(ram_pressure(true, Some((3 * gib - 1, 16 * gib))));
        assert!(!ram_pressure(true, Some((3 * gib, 16 * gib))));
        assert!(ram_pressure(true, None));
        assert!(!ram_pressure(false, None));
    }

    #[test]
    fn sustained_physical_pressure_retrims_again_periodically() {
        let gib = 1u64 << 30;
        let short = Some((8 * gib, gib));
        // Staying under pressure: only every RETRIM_EVERY_S seconds.
        for s in 1..RETRIM_EVERY_S {
            assert!(!retrims_on_pressure(true, true, short, s), "{s}");
        }
        assert!(retrims_on_pressure(true, true, short, RETRIM_EVERY_S));
        assert!(retrims_on_pressure(true, true, short, 2 * RETRIM_EVERY_S));
        assert!(!retrims_on_pressure(true, true, short, RETRIM_EVERY_S + 1));
        // Commit the short side, or pressure gone: still nothing.
        assert!(!retrims_on_pressure(true, true, Some((gib, 8 * gib)), RETRIM_EVERY_S));
        assert!(!retrims_on_pressure(true, false, short, RETRIM_EVERY_S));
    }

    #[test]
    fn pressure_trim_is_on_unless_explicitly_off() {
        for off in ["0", "off", "OFF", " Off "] {
            assert!(!parse_pressure_trim(Some(off)), "{off:?}");
        }
        for on in [None, Some(""), Some("1"), Some("on"), Some("true")] {
            assert!(parse_pressure_trim(on), "{on:?}");
        }
    }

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
        assert_eq!(effective_warm_mode(None, true, false), Some(WarmMode::Auto));
        assert_eq!(effective_warm_mode(None, true, true), None);
        assert_eq!(effective_warm_mode(None, false, false), None);
        assert_eq!(effective_warm_mode(Some("auto"), false, false), None);
        assert_eq!(effective_warm_mode(Some(" ON "), false, true), Some(WarmMode::On));
        assert_eq!(effective_warm_mode(Some("0"), true, false), None);
        assert_eq!(effective_warm_mode(Some("no"), true, false), None);
        assert_eq!(effective_warm_mode(Some("2"), true, false), Some(WarmMode::Auto));
    }

    #[test]
    fn unmapped_large_files_match_nt_leaf_names_across_junctions() {
        let large = LARGE_VIEW as u64;
        let files = vec![
            ("a.NVPH".to_owned(), large),
            ("B.nvph".to_owned(), 2 * large),
            ("c.nvph".to_owned(), large - 1),
        ];
        let first = CacheView {
            path: r"\Device\HarddiskVolume1\NVIDIA\DXCache\A.nvph".into(),
            ..cache_view(LARGE_VIEW)
        };
        let duplicate = CacheView { base: 2 * LARGE_VIEW, ..first.clone() };
        let relocated = CacheView {
            path: r"\Device\HarddiskVolume2\relocated\b.NVPH".into(),
            ..cache_view(LARGE_VIEW)
        };
        assert_eq!(unmapped_large_bytes(&files, &[]), 3 * large);
        assert_eq!(unmapped_large_bytes(&files, &[first.clone(), duplicate]), 2 * large);
        assert_eq!(unmapped_large_bytes(&files, &[first, relocated]), 0);
    }

    #[test]
    fn startup_actions_check_only_the_ram_needed_for_the_probe() {
        let mut state = TrimState { done: Vec::new(), allow_inline: true };
        let views = [cache_view(LARGE_VIEW)];
        let no_check = |_| panic!("unexpected RAM check");
        let remaining = Some(2u64 << 30);
        assert_eq!(state.begin_warm(WarmMode::Auto, &views, Some(0), no_check), WarmAction::Clamp);
        assert!(!state.allow_inline);
        assert_eq!(state.begin_warm(WarmMode::Off, &views, None, no_check), WarmAction::Trim);
        assert_eq!(state.begin_warm(WarmMode::Off, &[], None, no_check), WarmAction::Skip);
        assert_eq!(state.begin_warm(WarmMode::On, &views, remaining, no_check), WarmAction::Probe);
        assert_eq!(state.begin_warm(WarmMode::On, &[], None, no_check), WarmAction::Probe);
        assert_eq!(state.begin_warm(WarmMode::Auto, &views, None, no_check), WarmAction::ProbeMapped);
        for fits in [false, true] {
            let action = state.begin_warm(WarmMode::Auto, &[], remaining, |bytes| {
                assert_eq!(bytes, None);
                fits
            });
            assert_eq!(action, if fits { WarmAction::Probe } else { WarmAction::Skip });
            let action = state.begin_warm(WarmMode::Auto, &views, remaining, |bytes| {
                assert_eq!(bytes, remaining);
                fits
            });
            assert_eq!(action, if fits { WarmAction::ProbeMapped } else { WarmAction::ClampOnWorkers });
            assert!(!state.allow_inline);
        }
    }

    #[test]
    fn auto_requires_known_physical_headroom_including_the_margin() {
        let cache = 12u64 << 30;
        let needed = cache + RAM_MARGIN;
        assert!(!fits_in_ram(Some(4 << 30), Some(cache)));
        assert!(!fits_in_ram(Some(needed - 1), Some(cache)));
        assert!(fits_in_ram(Some(needed), Some(cache)));
        assert!(fits_in_ram(Some(16 << 30), Some(cache)));
        assert!(!fits_in_ram(None, Some(0)));
        assert!(!fits_in_ram(Some(u64::MAX), None));
        assert!(!fits_in_ram(Some(u64::MAX), Some(u64::MAX)));
    }

    #[test]
    fn probe_guard_clears_on_error_and_unwind() {
        let flag = AtomicBool::new(false);
        let failure = || -> Result<(), ()> {
            let _guard = ProbeGuard::begin(&flag);
            assert!(flag.load(Ordering::Acquire));
            Err(())
        };
        assert_eq!(failure(), Err(()));
        assert!(!flag.load(Ordering::Acquire));
        assert!(std::panic::catch_unwind(|| {
            let _guard = ProbeGuard::begin(&flag);
            panic!("synthetic probe failure");
        }).is_err());
        assert!(!flag.load(Ordering::Acquire));
    }

    #[test]
    fn live_probe_blocks_trimming_and_skipped_probe_keeps_workers() {
        let _serial = STARTUP_TEST.lock().unwrap();
        let mut state = STATE.lock().unwrap();
        let guard = ProbeGuard::begin(&PROBING);
        state.done.push(cache_view(1 << 30));
        state.allow_inline = true;
        assert!(!state.publish_warm());
        assert!(!warm_mapped());
        drop(state);
        assert!(lock_for_trim().is_none(), "no take_out during CRC walk");
        drop(guard);
        let mut state = lock_for_trim().unwrap();
        assert!(state.publish_warm());
        assert!(warm_mapped());
        state.allow_inline = false;
        assert!(!state.publish_warm(), "a later trim cannot override a skipped probe");
        assert!(!warm_mapped());
        state.done.clear();
    }

    #[test]
    fn disabled_and_low_ram_starts_leave_the_clamp_to_the_startup_hold() {
        let _serial = STARTUP_TEST.lock().unwrap();
        let off = WarmMode::parse(Some("0"));
        // A panic on the probe worker would be reported as a failed compile.
        // Observe any unexpected call on the test thread instead.
        static CALLED: AtomicBool = AtomicBool::new(false);
        let unexpected = || CALLED.swap(true, Ordering::Relaxed);
        let no_trim = |_: &CacheView| panic!("unexpected trim");
        let no_files = || panic!("unexpected inventory");
        assert!(!warm_views(off, Vec::new, no_files, |_| panic!(), unexpected, unexpected, no_trim));
        assert!(!warm_views(WarmMode::Auto, Vec::new, no_files, |_| false, unexpected, unexpected, no_trim));
        // Off still trims existing mappings without opening the inline gate.
        assert!(warm_views(
            off,
            || vec![cache_view(LARGE_VIEW)],
            no_files,
            |_| panic!(),
            unexpected,
            unexpected,
            |_| 0,
        ));
        assert!(!CALLED.load(Ordering::Relaxed));
        assert!(!warm_mapped());
        lock_for_trim().unwrap().done.clear();
    }

    #[test]
    fn startup_compiles_a_new_shader_and_the_clamp() {
        use std::cell::Cell;
        for (probe, clamp) in [(true, true), (true, false), (false, true), (false, false)] {
            let ran = Cell::new((0, 0));
            let ok = startup_shaders(
                || { ran.set((ran.get().0 + 1, ran.get().1)); probe },
                || { ran.set((ran.get().0, ran.get().1 + 1)); clamp },
            );
            assert_eq!(ran.get(), (1, 1), "a failed probe must not leave the clamp to the world");
            assert_eq!(ok, probe && clamp);
        }
    }

    #[test]
    fn mapped_auto_holds_trims_on_the_probe_worker_and_rescans_after_the_clamp() {
        let _serial = STARTUP_TEST.lock().unwrap();
        let caller = std::thread::current().id();
        let second = std::sync::Arc::new(AtomicBool::new(false));
        let mapped = second.clone();
        let mut scans = 0;
        let mut trimmed = Vec::new();
        let first = cache_view(8 << 30);
        lock_for_trim().unwrap().done.push(first.clone());
        let changed = warm_views(
            WarmMode::Auto,
            || {
                scans += 1;
                if second.load(Ordering::Acquire) {
                    assert!(!is_probing());
                    vec![first.clone(), cache_view(16 << 30)]
                } else {
                    vec![first.clone()]
                }
            },
            || Some(Vec::new()),
            |_| panic!("already mapped"),
            || panic!("all files mapped"),
            move || {
                assert_ne!(std::thread::current().id(), caller);
                assert!(STATE.try_lock().is_ok(), "no trim lock across driver calls");
                assert!(lock_for_trim().is_none(), "no take_out while the clamp maps DXCache");
                assert!(!warm_mapped());
                mapped.store(true, Ordering::Release);
                true
            },
            |view| {
                trimmed.push(view.len);
                0
            },
        );
        assert!(changed);
        assert_eq!(scans, 2);
        assert_eq!(trimmed, [16 << 30]);
        assert!(warm_mapped());
        let mut state = lock_for_trim().unwrap();
        state.done.clear();
        state.allow_inline = false;
        assert!(!state.publish_warm());
    }

    #[test]
    fn mapped_auto_probes_a_second_file_only_with_headroom_and_keeps_low_ram_on_workers() {
        let _serial = STARTUP_TEST.lock().unwrap();
        for fits in [false, true] {
            let probed = std::sync::Arc::new(AtomicBool::new(false));
            let compiled = probed.clone();
            let clamped = std::sync::Arc::new(AtomicBool::new(false));
            let warmed = clamped.clone();
            let mut scans = 0;
            let mut trimmed = Vec::new();
            let changed = warm_views(
                WarmMode::Auto,
                || {
                    scans += 1;
                    let mut views = vec![cache_view(LARGE_VIEW)];
                    if clamped.load(Ordering::Acquire) {
                        views.push(cache_view(2 * LARGE_VIEW));
                    }
                    views
                },
                || Some(vec![("other.nvph".into(), 2 << 30)]),
                |bytes| {
                    assert_eq!(bytes, Some(2 << 30));
                    fits
                },
                move || {
                    compiled.store(true, Ordering::Release);
                    true
                },
                move || {
                    assert!(is_probing());
                    assert!(lock_for_trim().is_none());
                    warmed.store(true, Ordering::Release);
                    true
                },
                |view| {
                    assert!(!is_probing());
                    trimmed.push(view.len);
                    0
                },
            );
            assert!(changed);
            assert_eq!(scans, 2);
            assert!(clamped.load(Ordering::Acquire));
            assert_eq!(probed.load(Ordering::Acquire), fits);
            assert!(!is_probing());
            assert_eq!(trimmed, [LARGE_VIEW, 2 * LARGE_VIEW]);
            let mut state = lock_for_trim().unwrap();
            assert_eq!(state.allow_inline, fits);
            assert_eq!(state.publish_warm(), fits);
            state.done.clear();
            state.allow_inline = false;
            assert!(!state.publish_warm());
        }
    }

    #[test]
    fn failed_clamp_restores_trims_and_keeps_inline_compiles_disabled() {
        let _serial = STARTUP_TEST.lock().unwrap();
        assert!(warm_views(
            WarmMode::Auto,
            || vec![cache_view(LARGE_VIEW)],
            || Some(Vec::new()),
            |_| panic!(),
            || panic!(),
            || false,
            |_| 0,
        ));
        let mut state = lock_for_trim().unwrap();
        assert!(!state.publish_warm());
        state.done.clear();
    }

    #[test]
    fn progress_timeouts_keep_waiting_for_the_probe() {
        use std::sync::mpsc::{channel, RecvTimeoutError};
        let (send, recv) = channel();
        let mut ticks = 0;
        let result = wait_for_probe(&recv, Duration::ZERO, Duration::from_secs(60), |_| {
            ticks += 1;
            if ticks == 3 {
                send.send(true).unwrap();
            }
        });
        assert_eq!(result, Ok(true));
        assert_eq!(ticks, 3);
        // A live but blocked clamp must time out even before the next progress tick.
        let expired = wait_for_probe(&recv, Duration::from_secs(15), Duration::ZERO, |_| panic!());
        assert_eq!(expired, Err(RecvTimeoutError::Timeout));
        drop(send);
        assert_eq!(wait_for_probe(&recv, Duration::ZERO, Duration::ZERO, |_| panic!()), Err(RecvTimeoutError::Disconnected));
    }

    #[test]
    fn needs_probe() {
        let small = cache_view(16 << 20);
        assert!(super::needs_probe(&[]));
        assert!(super::needs_probe(std::slice::from_ref(&small)));
        assert!(super::needs_probe(&[small.clone(), cache_view((1 << 30) - PAGE)]));
        assert!(!super::needs_probe(&[small, cache_view(1 << 30)]));
        assert!(!super::needs_probe(&[cache_view((1 << 30) + PAGE)]));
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
        let mut done = Vec::new();
        let first = named_view(0x1000_0000, 8 << 30);
        let second = named_view(0x9000_0000, 2 << 30);
        let fresh = [&first, &second];
        let mut seen = Vec::new();
        assert_eq!(trim_views(&mut done, &fresh, false, |v| {
            seen.push(v.base);
            0
        }), 0);
        assert_eq!(seen, [0x1000_0000, 0x9000_0000]);
        assert_eq!(done.len(), 2);
        // Already done views are filtered out by the caller.
        assert!(done.contains(&first) && done.contains(&second));
        let skipped = trim_views(&mut done, &[], false, |_| panic!("already taken out"));
        assert_eq!(skipped, 0);
    }

    #[test]
    fn retrim_visits_earlier_views_after_the_fresh_ones() {
        let mut done = vec![named_view(0x1000_0000, 8 << 30)];
        let fresh = named_view(0x9000_0000, 2 << 30);
        let mut seen = Vec::new();
        let skipped = trim_views(&mut done, &[&fresh], true, |v| {
            seen.push(v.len);
            0
        });
        assert_eq!(skipped, 0);
        assert_eq!(seen, [2 << 30, 8 << 30]);
        assert_eq!(done.len(), 2);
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

    #[test]
    fn names_a_relocated_driver_cache() {
        let dir = cache_prefix(r"\Device\HarddiskVolume7\Shaders\DXCache").unwrap();
        assert_eq!(dir, r"\device\harddiskvolume7\shaders\dxcache\");
        let dir = Some(dir.as_str());
        assert!(in_driver_cache(r"\Device\HarddiskVolume7\Shaders\DXCache\408da91c.nvph", dir));
        assert!(in_driver_cache(
            r"\Device\HarddiskVolume3\Users\x\AppData\Local\NVIDIA\DXCache\a.nvph",
            dir
        ));
        assert!(!in_driver_cache(r"\Device\HarddiskVolume7\Shaders\DXCache2\a.nvph", dir));
        assert!(!in_driver_cache(r"\Device\HarddiskVolume7\Shaders\other.bin", dir));
        assert!(!in_driver_cache(r"\Device\HarddiskVolume7\Shaders\DXCache\a.nvph", None));
    }

    #[test]
    fn refuses_a_volume_root_as_the_cache_folder() {
        assert_eq!(cache_prefix(r"\Device\HarddiskVolume7\"), None);
        assert_eq!(cache_prefix(r"\Device\HarddiskVolume7"), None);
        assert_eq!(cache_prefix(r"C:\Shaders\DXCache"), None);
        assert_eq!(
            cache_prefix(r"\Device\HarddiskVolume7\DXCache\").as_deref(),
            Some(r"\device\harddiskvolume7\dxcache\")
        );
    }

    #[test]
    fn skips_all_pieces_if_the_view_end_overflows() {
        let view = CacheView {
            base: usize::MAX - PAGE + 1,
            len: PIECE + PAGE,
            path: String::new(),
        };
        assert_eq!(take_out(&view, || {}), 2);
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn checks_both_endpoints_and_identity_of_large_file_views() {
        // Synthetic metadata only. No large mapping or working-set changes.
        let base = 1usize << 36;
        let len = 16usize << 30;
        let end = base + len;
        let view = CacheView {
            base,
            len,
            path: String::new(),
        };
        let mut info = WIN32_MEMORY_REGION_INFORMATION {
            AllocationBase: base as *mut _,
            RegionSize: len,
            ..Default::default()
        };
        info.Anonymous.Flags = 0b10; // MappedDataFile
        assert!(covers_piece(&view, base, end - 1, &info));
        info.Anonymous.Flags = 0b10000010; // Also carries an unrelated attribute.
        assert_eq!(allocation_span(base, &info), Some((end, true)));
        assert_eq!(allocation_span(base + PAGE, &info), None);
        let mut fake = info;
        fake.RegionSize = 0;
        assert_eq!(allocation_span(base, &fake), None);
        fake.RegionSize = usize::MAX;
        assert_eq!(allocation_span(base, &fake), None);
        fake.RegionSize = len;
        fake.Anonymous.Flags = 1;
        assert_eq!(allocation_span(base, &fake), Some((end, false)));
        assert_eq!(len / PIECE, 256);
        for at in (base..end).step_by(PIECE) {
            assert!(covers_piece(&view, at, at + PIECE - 1, &info));
        }
        assert!(covers_piece(&view, end - PAGE, end - 1, &info));
        assert!(!covers_piece(&view, base - PAGE, base, &info));
        assert!(!covers_piece(&view, end - PAGE, end, &info));
        assert!(!covers_piece(&view, end, end - 1, &info));

        // Even if the current piece still fits, a replacement is not this view.
        let at = base + PIECE;
        let last = at + PIECE - 1;
        info.AllocationBase = (base + PAGE) as *mut _;
        assert!(!covers_piece(&view, at, last, &info));
        info.AllocationBase = base as *mut _;
        for size in [len - PAGE, len + PAGE] {
            info.RegionSize = size;
            assert!(!covers_piece(&view, at, last, &info));
        }
        info.RegionSize = len;
        // Unknown, private, image, pagefile and physical mappings.
        for flags in [0, 1, 4, 8, 16] {
            info.Anonymous.Flags = flags;
            assert!(!covers_piece(&view, at, last, &info));
        }
    }

    #[test]
    fn skips_a_partly_committed_reservation_without_crossing_its_end() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };

        let size = 32 * PAGE;
        // SAFETY: reserve private pages and commit only the first one.
        let ptr = unsafe { VirtualAlloc(std::ptr::null_mut(), size, MEM_RESERVE, PAGE_READWRITE) };
        assert!(!ptr.is_null());
        let base = ptr as usize;
        // SAFETY: the first page lies in our reservation.
        let committed = unsafe { VirtualAlloc(ptr, PAGE, MEM_COMMIT, PAGE_READWRITE) };
        let from = base + PAGE;
        let direct = allocation_end(base, from);
        let walked = walk_allocation(base, from);
        let skipped = skip_allocation(base, from);
        let scanned = scan_region(base);
        let interior = allocation_end(from, from + PAGE);
        let too_short = allocation_end(base, base + size + PAGE);
        let private = CacheView {
            base,
            len: size,
            path: String::new(),
        };
        let mistaken_for_file = still_view(&private, from, base + size - 1);
        // SAFETY: release the whole reservation by its original base.
        unsafe { VirtualFree(ptr, 0, MEM_RELEASE) };
        assert_eq!(committed, ptr);
        assert_eq!(walked, base + size);
        assert_eq!(skipped, walked);
        assert_eq!(scanned, Some((walked, false)));
        assert!(direct.is_none_or(|end| end == walked));
        assert_eq!(interior, None);
        assert_eq!(too_short, None);
        assert!(!mistaken_for_file);
    }

    /// A touched file view is in the working set, and out of it after
    /// `take_out`; its bytes stay readable.
    #[test]
    fn takes_a_view_out_of_the_working_set() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MapViewOfFile, PAGE_READWRITE,
            UnmapViewOfFile,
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
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let path = std::env::temp_dir().join(format!(
            "larp-drivercache-test-{}-{}.bin",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _cleanup = Cleanup(path.clone());
        let file = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        file.set_len(LEN as u64).unwrap();
        // SAFETY: a temporary file of ours, mapped, written, read and unmapped here.
        unsafe {
            let section = CreateFileMappingW(
                file.as_raw_handle(),
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                LEN as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            let mapped = MapViewOfFile(section, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, LEN);
            CloseHandle(section);
            let view = mapped.Value as *mut u8;
            assert!(!view.is_null());
            for i in (0..LEN).step_by(4096) {
                view.add(i).write(i as u8 | 1);
            }
            let base = view as usize;
            assert_eq!(resident(base), LEN / 4096);
            let path = mapped_path(base).expect("a named file view");
            let cache = CacheView { base, len: view_len(base), path };
            assert_eq!(cache.len, LEN);
            assert_eq!(take_out(&cache, || {}), 0);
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
            UnmapViewOfFile(mapped);
        }
        drop(file);
    }
}
