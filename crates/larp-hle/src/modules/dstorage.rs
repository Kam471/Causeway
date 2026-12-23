//! The console's DirectStorage (`XCRDAPI.dll`): a factory that opens files
//! and creates request queues and status arrays the title polls. Its
//! interfaces have grown since 2020 (new interface ids, new slots); the
//! slots here are the ones the title calls, read from its call
//! sites. Slots nobody has needed yet log their offset.
//!
//! Submitted requests of every queue run on one pool of workers, as the
//! console's hardware runs them: in parallel, started in queue order,
//! queues served by weighted round robin over their priorities (about 10x
//! per level, counted in bytes), with at most the staging buffer's worth of
//! compressed source in flight. Each request reads its source (a file or
//! memory), inflates zlib data and/or unpacks BCPack data, and writes the
//! destination, an address (a request whose destination is physical pages
//! fails, [`execute`]). Completion is what stays
//! in order: a status entry is written once every request enqueued before
//! it on its queue has finished, with the first failure (in queue order)
//! since the previous status entry, or success.
//!
//! A BCPack request from a file is served from the decoded-result store
//! when it holds the same request's bytes, and its decoded bytes are kept
//! there when not ([`store`]); every other request is decoded.
//! Diagnostics builds count the requests and their time ([`stats`]).
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::{CStr, c_char, c_void};
use std::os::windows::fs::FileExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

use larp_formats::bcpack::{self, Tables};
use larp_gpu::mips::Destination;

mod destinations;
mod inflate_retry;
mod lowram;
mod prefetch;
mod same; // LARP_DSTORAGE_SAME: a repeat into a destination that holds it completes at once
mod stats;
mod store;

use stats::{Phase, Served, Stamp};

use super::xasync::{E_INVALIDARG, E_NOTIMPL, E_PENDING};
use super::xgameruntime::{Guid, HRESULT, Methods, Object, S_OK, add_ref, missing, put};
use crate::{HleModule, hle_export};

/// The factory interface the title asks for.
const FACTORY: Guid = Guid::new(
    0x6295_9d11,
    0xd45f,
    0x4884,
    [0xa0, 0xa3, 0xf7, 0x86, 0x2e, 0xa2, 0x43, 0xae],
);
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;
const E_FAIL: HRESULT = 0x8000_4005_u32 as i32;
/// `HRESULT_FROM_WIN32(ERROR_HANDLE_EOF)`: the source ends early.
const END_OF_FILE: HRESULT = 0x8007_0026_u32 as i32;
/// `HRESULT_FROM_WIN32(ERROR_INVALID_DATA)`: a bad compressed stream.
const INVALID_DATA: HRESULT = 0x8007_000D_u32 as i32;
/// What a request reports when running it panicked on a worker
/// ([`execute_guarded`], [`landed_guarded`]): the worker fails it with this
/// rather than dying and leaving its lane's staging held, its status
/// unwritten and `close_lane` waiting on its `running` set forever.
/// `E_FAIL`: the panic is a fault on our side, not something wrong with
/// the title's request.
const WORKER_PANICKED: HRESULT = E_FAIL;

type Out = *mut *mut c_void;

static FACTORY_OBJECT: Object = Object::new("dstorage factory", &FACTORY_VTABLE);

pub extern "system" fn DStorageGetFactory(iid: *const Guid, out: Out) -> HRESULT {
    // SAFETY: the title passes a GUID (null tolerated).
    match unsafe { iid.as_ref() } {
        Some(&iid) if iid == FACTORY => {
            put(out, std::ptr::from_ref(&FACTORY_OBJECT).cast_mut().cast())
        }
        iid => {
            tracing::warn!(iid = ?iid.map(Guid::to_string), "DStorageGetFactory: unknown interface");
            E_NOINTERFACE
        }
    }
}

/// One of our objects with state: the runtime's object header (method
/// table first), a reference count, then `T`.
#[repr(C)]
struct Instance<T> {
    base: Object,
    refs: AtomicU32,
    state: T,
}

impl<T> Instance<T> {
    fn create(base: Object, state: T) -> *mut c_void {
        Box::into_raw(Box::new(Instance {
            base,
            refs: AtomicU32::new(1),
            state,
        }))
        .cast()
    }
}

extern "system" fn add_ref_instance<T>(this: *const Instance<T>) -> u32 {
    // SAFETY: an instance we created and the title still holds.
    unsafe { &*this }.refs.fetch_add(1, Ordering::Relaxed) + 1
}

extern "system" fn release<T>(this: *mut Instance<T>) -> u32 {
    // SAFETY: as above.
    let left = unsafe { &*this }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        // SAFETY: the last reference; created by `Instance::create`.
        drop(unsafe { Box::from_raw(this) });
    }
    left
}

fn iid_text(iid: *const Guid) -> String {
    // SAFETY: the title passes a GUID (null tolerated).
    unsafe { iid.as_ref() }.map_or_else(|| "null".into(), Guid::to_string)
}

/// `HRESULT_FROM_WIN32` of a host error.
fn from_win32(error: &std::io::Error) -> HRESULT {
    error
        .raw_os_error()
        .map_or(E_INVALIDARG, |e| (0x8007_0000 | (e as u32 & 0xffff)) as i32)
}

// The factory.

type Factory = *const Object;

/// Opens `path` for reading; the file object owns the handle.
extern "system" fn open_file(_: Factory, path: *const u16, iid: *const Guid, out: Out) -> HRESULT {
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    if path.is_null() {
        return E_INVALIDARG;
    }
    // Goes through `files`, so paths on our virtual drives work too; flags are
    // passed through untouched (DirectStorage handles random worker reads).
    let handle = super::files::open_w_as_given(
        path,
        GENERIC_READ,
        FILE_SHARE_READ,
        std::ptr::null(),
        OPEN_EXISTING,
        0,
        std::ptr::null_mut(),
    );
    // SAFETY: the title passes a NUL-terminated path; bounded to avoid
    // scanning past memory if a guest string is malformed.
    let name = match unsafe { super::files::bounded_wide_len(path, super::files::MAX_GUEST_PATH_UNITS) } {
        Some(len) => {
            // SAFETY: `len` code units are valid and followed by NUL.
            unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(path, len)) }
        }
        None => "<unterminated>".to_string(),
    };
    if handle as isize == -1 {
        let error = std::io::Error::last_os_error();
        tracing::warn!(path = name, %error, "dstorage: opening a file failed");
        return from_win32(&error);
    }
    // SAFETY: a handle we just opened and nobody else owns.
    let file = unsafe { std::fs::File::from_raw_handle(handle) };
    let seeks = seek_penalty(&file);
    tracing::debug!(path = name, iid = iid_text(iid), seek_penalty = ?seeks, "dstorage: file opened");
    let id = store::FileId::of(&name, &file);
    let file = Instance::create(Object::new("dstorage file", &FILE_VTABLE), File::new(file, seeks, id));
    put(out, file)
}

/// `(capacity, name, iid, out)`.
extern "system" fn create_status_array(
    _: Factory,
    capacity: u32,
    name: *const c_char,
    iid: *const Guid,
    out: Out,
) -> HRESULT {
    tracing::debug!(
        capacity,
        name = text(name),
        iid = iid_text(iid),
        "dstorage: status array"
    );
    let entries = (0..capacity).map(|_| AtomicI32::new(S_OK)).collect();
    let array = Instance::create(
        Object::new("dstorage status array", &STATUS_VTABLE),
        StatusArray { entries },
    );
    put(out, array)
}

/// The queue's description: as in 2020 (source type, capacity, priority,
/// name), plus a field the title sets to 1.
#[repr(C)]
struct QueueDesc {
    source_type: u64,
    capacity: u16,
    priority: i8,
    name: *const c_char,
    unknown: u64,
}

extern "system" fn create_queue(
    _: Factory,
    desc: *const QueueDesc,
    iid: *const Guid,
    out: Out,
) -> HRESULT {
    // SAFETY: the title passes its description (null tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    let name = text(desc.name);
    tracing::debug!(
        source = desc.source_type,
        capacity = desc.capacity,
        priority = desc.priority,
        name,
        unknown = desc.unknown,
        iid = iid_text(iid),
        "dstorage: queue"
    );
    let Some(scheduler) = scheduler() else {
        return E_OUTOFMEMORY;
    };
    let mut lanes = scheduler.lock();
    let id = lanes.next_id;
    lanes.next_id += 1;
    let lane = Lane::new(desc.priority, desc.capacity);
    lanes.lanes.insert(id, lane);
    drop(lanes);
    put(
        out,
        Instance::create(Object::new("dstorage queue", &QUEUE_VTABLE), Queue { id }),
    )
}

/// The staging override in MiB clamped to 16..512, parsed at `u128` so a
/// value past `u64` clamps like a huge one instead of falling to the default
/// (`LARP_DSTORAGE_STAGING_CLAMP`, default on). Source: larpcity 2e1e2055
/// (RedactedMule).
fn staging_mb(value: &str, wide: bool) -> Option<u64> {
    let value = value.trim();
    let mb = if wide { value.parse::<u128>().ok()?.min(u128::from(u64::MAX)) as u64 } else { value.parse::<u64>().ok()? };
    Some(mb.clamp(16, 512))
}

fn staging_override() -> Option<u64> {
    static BYTES: OnceLock<Option<u64>> = OnceLock::new();
    *BYTES.get_or_init(|| {
        std::env::var("LARP_DSTORAGE_STAGING_MB")
            .or_else(|_| std::env::var("DARNER_DSTORAGE_STAGING_MB"))
            .ok()
            .and_then(|s| staging_mb(&s, larp_core::switch_on("LARP_DSTORAGE_STAGING_CLAMP")))
            .map(|mb| mb << 20)
    })
}

/// The title asks for 32 MiB and stops if this fails.
extern "system" fn set_staging_buffer_size(_: Factory, size: u32) -> HRESULT {
    let effective = staging_override().unwrap_or_else(|| u64::from(size));
    tracing::debug!(requested = size, effective, "dstorage: staging buffer size");
    if let Some(scheduler) = scheduler() {
        scheduler.lock().staging = effective;
    }
    S_OK
}

fn text(name: *const c_char) -> String {
    if name.is_null() {
        return String::new();
    }
    // SAFETY: a NUL-terminated name from the title.
    unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned()
}

static FACTORY_VTABLE: Methods<16> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),            // 0x18 (2020: queue creation)
    open_file as *const (),               // 0x20
    create_status_array as *const (),     // 0x28
    missing::<6> as *const (),            // 0x30 (2020: CPU affinity)
    missing::<7> as *const (),            // 0x38 (2020: debug flags)
    set_staging_buffer_size as *const (), // 0x40
    missing::<9> as *const (),
    create_queue as *const (), // 0x50
    missing::<11> as *const (),
    missing::<12> as *const (),
    missing::<13> as *const (),
    missing::<14> as *const (),
    missing::<15> as *const (),
]);

// Files.

/// One open file (VODKA PR #2967, adapted: this tree has no in-memory
/// inflate cache, so the disposable decoded bytes a closed file can shed
/// are the decoded-result store's queued entries, at most 256 MiB).
/// Queued reads hold the file reference, so this drops only after every
/// queued read of this open has finished: no request can then queue an
/// entry with this generation again. LARP_DSTORAGE_CLOSE_RELEASE
/// (on; 0/off = old behaviour) gates the shed in the drop.
struct Generation(u64);

impl Generation {
    fn new() -> Self {
        static NEXT_OPEN: AtomicU64 = AtomicU64::new(1);
        Generation(NEXT_OPEN.fetch_add(1, Ordering::Relaxed))
    }
}

impl Drop for Generation {
    fn drop(&mut self) {
        // Handles in File drop before this field (it is declared last),
        // and no queue lock is taken for a store that never opened.
        if close_release_on() {
            store::release_generation(self.0);
        }
    }
}

/// LARP_DSTORAGE_CLOSE_RELEASE, read once: on unless 0/off.
fn close_release_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_DSTORAGE_CLOSE_RELEASE"))
}

// Background streaming I/O priority, from Tequila v0.5.x `dstorage.rs`
// (ae01ee1, 1ba5369; adapted from larp-more-better v0.6.1, GPL-3.0-or-later):
// `LARP_DSTORAGE_LOW_IO_PRIO` (default off, `1`/on opts in) and
// `LARP_DSTORAGE_MIP_NORMAL_PRIO` (default on, `0`/off restores). Causeway's
// file reader pool keeps two reopened handles per pool instead of per-worker
// slots: bulk reads go through an `IoPriorityHintLow` handle, texture mip
// reads (into a mip buffer) and High/Realtime lane reads through one left at
// normal priority. The title's original handle keeps its default priority for
// serial reads.
thread_local! {
    /// The worker's current read is a texture mip (or a High/Realtime lane):
    /// it reads through the normal-priority handle pool.
    static READ_FOREGROUND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `FILE_IO_PRIORITY_HINT_INFO` at an eight-byte-aligned address.
#[repr(C, align(8))]
struct AlignedHint(windows_sys::Win32::Storage::FileSystem::FILE_IO_PRIORITY_HINT_INFO);

/// Wine maps I/O priority hints to nothing useful and some versions reject
/// them; keep its handles as they are.
fn on_wine() -> bool {
    static WINE: OnceLock<bool> = OnceLock::new();
    *WINE.get_or_init(|| {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        // SAFETY: plain lookups in ntdll, always loaded.
        unsafe {
            let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
            !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
        }
    })
}

/// A default-on switch: unset or anything other than `""`/`0`/`off`/`false`/`no` is on.
fn enabled(value: Option<&str>) -> bool {
    value.is_none_or(|v| {
        !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "" | "0" | "off" | "false" | "no"
        )
    })
}

fn default_on(flag: &OnceLock<bool>, name: &str) -> bool {
    *flag.get_or_init(|| enabled(std::env::var(name).ok().as_deref()))
}

/// `LARP_DSTORAGE_LOW_IO_PRIO`: off unless explicitly set to a value other
/// than `0`/`off` (off by default since 0.5 test5: bulk reads at low priority
/// left distant building lights late at speed). Wine keeps normal handles.
fn low_io_priority_enabled_from(setting: Option<&str>, wine: bool) -> bool {
    !wine && setting.is_some_and(|v| enabled(Some(v)))
}

fn low_io_priority_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = low_io_priority_enabled_from(std::env::var("LARP_DSTORAGE_LOW_IO_PRIO").ok().as_deref(), on_wine());
        if on {
            tracing::info!("dstorage: bulk reads use low I/O priority handles (LARP_DSTORAGE_LOW_IO_PRIO)");
        }
        on
    })
}

/// `LARP_DSTORAGE_MIP_NORMAL_PRIO`: default on; `0`/`off` keeps mip reads on
/// the bulk (low-priority) handle too.
fn mip_normal_priority_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    default_on(&ON, "LARP_DSTORAGE_MIP_NORMAL_PRIO")
}

/// Whether a read goes at normal I/O priority: High/Realtime lanes always,
/// and texture mips (into a mip handle's transient buffer) when `mip_normal` is on.
fn read_is_foreground(mip_normal: bool, class: usize, into: Option<&Destination>) -> bool {
    class >= 2 || (mip_normal && matches!(into, Some(Destination::Buffer(_))))
}

/// Which of a file's two reader pools a read uses: 0 bulk (low priority when
/// split), 1 normal/foreground; one pool when the split is off.
fn reader_pool_index(split: bool, foreground: bool) -> usize {
    usize::from(split && foreground)
}

/// Hints a reopened bulk reader `IoPriorityHintLow`; a refusal leaves it at
/// normal priority (counted, said once).
fn hint_low_io_priority(reader: &std::fs::File) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_IO_PRIORITY_HINT_INFO, FileIoPriorityHintInfo, IoPriorityHintLow, SetFileInformationByHandle,
    };
    let hint = AlignedHint(FILE_IO_PRIORITY_HINT_INFO { PriorityHint: IoPriorityHintLow });
    // SAFETY: the reader and the aligned input live through this synchronous call.
    let accepted = unsafe {
        SetFileInformationByHandle(
            reader.as_raw_handle(),
            FileIoPriorityHintInfo,
            (&raw const hint.0).cast(),
            size_of::<FILE_IO_PRIORITY_HINT_INFO>() as u32,
        )
    } != 0;
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| {
        tracing::info!(
            accepted,
            error = (!accepted).then(|| std::io::Error::last_os_error().to_string()),
            "dstorage: LARP_DSTORAGE_LOW_IO_PRIO first background reader"
        );
    });
}

struct File {
    file: std::fs::File,
    /// The read-ahead's mapping of `file`, made at the first hint (`LARP_DSTORAGE_PREFETCH`).
    mapping: prefetch::Mapping,
    /// Handles the workers read through, reopened from `file` and given
    /// back after each read. A synchronous handle runs one read at a time,
    /// so workers sharing `file` would wait for each other's reads. Pool 0 is
    /// bulk (low I/O priority when split), pool 1 foreground; both share pool
    /// 0 when `LARP_DSTORAGE_LOW_IO_PRIO` is off.
    readers: Mutex<[Vec<std::fs::File>; 2]>,
    /// No more handles are opened: `file` is on a drive that seeks (or one
    /// the host can't tell), or the host refused to reopen it. Reads that
    /// find `readers` empty go through `file`, one at a time as before.
    no_readers: AtomicBool,
    /// What the decoded-result store knows it by (`None`: its size and
    /// time could not be read; nothing of it is stored).
    id: Option<store::FileId>,
    /// The file's length, asked of the host once ([`File::len`]).
    len: OnceLock<u64>,
    // Last field: drops after the file's handles, releasing this open's
    // queued decoded blocks (see Generation).
    generation: Generation,
}

impl File {
    /// `seeks`: whether the drive under `file` pays for seeks (`None`: the
    /// host can't tell). Reads go side by side only where it's known not to.
    fn new(file: std::fs::File, seeks: Option<bool>, id: Option<store::FileId>) -> Self {
        File {
            file,
            mapping: prefetch::Mapping::default(),
            readers: Mutex::new([Vec::new(), Vec::new()]),
            no_readers: AtomicBool::new(seeks != Some(false)),
            id,
            len: OnceLock::new(),
            generation: Generation::new(),
        }
    }

    /// The file's length: asked of the host at the first read and kept
    /// (`LARP_DSTORAGE_LEN_ONCE`, on; `0` asks before every read). The
    /// title's files are read-only archives, the same length while open.
    fn len(&self) -> std::io::Result<u64> {
        static ON: OnceLock<bool> = OnceLock::new();
        if !*ON.get_or_init(|| larp_core::switch_on("LARP_DSTORAGE_LEN_ONCE")) {
            return Ok(self.file.metadata()?.len());
        }
        if let Some(&len) = self.len.get() {
            return Ok(len);
        }
        let len = self.file.metadata()?.len();
        Ok(*self.len.get_or_init(|| len))
    }

    /// A handle of its own for one read: a returned one, else `file`
    /// reopened (`None` if the host refuses; read through `file` then).
    /// A reopened bulk handle is hinted low priority when
    /// `LARP_DSTORAGE_LOW_IO_PRIO` splits the pool.
    fn reader(&self) -> Option<std::fs::File> {
        let split = low_io_priority_enabled();
        let foreground = READ_FOREGROUND.get();
        let pool = reader_pool_index(split, foreground);
        if let Some(reader) = self.readers.lock().unwrap_or_else(|e| e.into_inner())[pool].pop() {
            return Some(reader);
        }
        if self.no_readers.load(Ordering::Relaxed) {
            return None;
        }
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, ReOpenFile};
        const GENERIC_READ: u32 = 0x8000_0000;
        // SAFETY: `file` is an open handle; the new one is ours alone.
        let handle = unsafe { ReOpenFile(self.file.as_raw_handle(), GENERIC_READ, FILE_SHARE_READ, 0) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            if !self.no_readers.swap(true, Ordering::Relaxed) {
                tracing::debug!(error = %std::io::Error::last_os_error(), "dstorage: reopening a file failed");
            }
            return None;
        }
        // SAFETY: a handle we just opened and nobody else owns.
        let reader = unsafe { std::fs::File::from_raw_handle(handle) };
        if split && !foreground {
            hint_low_io_priority(&reader);
        }
        Some(reader)
    }
}

/// Whether the drive under `file` pays for seeks (a spinning disk), where
/// reads side by side could cost more seeks than they save. `None` if the
/// host can't tell.
fn seek_penalty(file: &std::fs::File) -> Option<bool> {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFinalPathNameByHandleW, OPEN_EXISTING, VOLUME_NAME_GUID,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{
        DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_PROPERTY_QUERY,
        StorageDeviceSeekPenaltyProperty,
    };
    // `\\?\Volume{...}\the\path`: the volume is the part before the 4th `\`.
    let mut path = vec![0u16; 512];
    loop {
        // SAFETY: `path` holds `path.len()` characters.
        let n = unsafe {
            GetFinalPathNameByHandleW(file.as_raw_handle(), path.as_mut_ptr(), path.len() as u32, VOLUME_NAME_GUID)
        } as usize;
        match n {
            0 => return None,
            n if n >= path.len() => path.resize(n + 1, 0),
            n => break path.truncate(n),
        }
    }
    let end = path.iter().enumerate().filter(|&(_, &c)| c == u16::from(b'\\')).nth(3)?.0;
    path.truncate(end);
    path.push(0);
    // SAFETY: a NUL-terminated path; no access is asked, only queries.
    let handle = unsafe {
        CreateFileW(path.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut())
    };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: a handle we just opened and nobody else owns; closed on drop.
    let volume = unsafe { std::fs::File::from_raw_handle(handle) };
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut answer = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    let mut size = 0u32;
    // SAFETY: both buffers are the sizes passed; the call is synchronous.
    let ok = unsafe {
        DeviceIoControl(
            volume.as_raw_handle(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            size_of_val(&query) as u32,
            (&raw mut answer).cast(),
            size_of_val(&answer) as u32,
            &mut size,
            std::ptr::null_mut(),
        )
    };
    (ok != 0 && size as usize >= size_of_val(&answer)).then_some(answer.IncursSeekPenalty)
}

static FILE_VTABLE: Methods<8> = Methods([
    missing::<0> as *const (),
    add_ref_instance::<File> as *const (),
    release::<File> as *const (),
    missing::<3> as *const (),
    missing::<4> as *const (),
    missing::<5> as *const (),
    missing::<6> as *const (),
    missing::<7> as *const (),
]);

// Status arrays.

struct StatusArray {
    entries: Box<[AtomicI32]>,
}

type Array = *mut Instance<StatusArray>;

/// The result of the requests before entry `index`: pending, the first
/// failure, or success.
extern "system" fn status_result(this: Array, index: u32) -> HRESULT {
    // SAFETY: an array we created and the title still holds.
    let entries = &unsafe { &*this }.state.entries;
    entries
        .get(index as usize)
        .map_or(E_INVALIDARG, |e| e.load(Ordering::Acquire))
}

/// The title polls this (entry 0, a `Sleep(1)` loop) and never
/// reads the result itself.
extern "system" fn is_complete(this: Array, index: u32) -> bool {
    status_result(this, index) != E_PENDING
}

static STATUS_VTABLE: Methods<5> = Methods([
    missing::<0> as *const (),
    add_ref_instance::<StatusArray> as *const (),
    release::<StatusArray> as *const (),
    is_complete as *const (),   // 0x18
    status_result as *const (), // 0x20
]);

// Queues.

/// A queue object: its lane in the scheduler.
struct Queue {
    id: u64,
}

impl Drop for Queue {
    fn drop(&mut self) {
        close_lane(self.id);
    }
}

type QueueRef = *const Instance<Queue>;

/// Every queue's requests, run by a pool of workers.
struct Scheduler {
    lanes: Mutex<Lanes>,
    /// Requests to start, or staging space freed.
    work: Condvar,
    /// A request finished (for full queues and `close`).
    finished: Condvar,
    /// Workers that started; zero when every spawn failed, so
    /// [`scheduler`] reports none instead of queueing work no worker runs.
    workers_started: AtomicUsize,
}

/// Priority weights per class (low, normal, high and real-time), as the
/// console's: about 10x per level, counted against request sizes.
const PRIORITY_CLASSES: usize = 4;
const COST: [u64; PRIORITY_CLASSES] = [1000, 100, 10, 1];
/// The console's default staging buffer.
const STAGING: u64 = 32 << 20;
/// Maximum smaller requests that may bypass a blocked minimum-virtual-time
/// winner before `Lanes::start` pauses bypasses so in-flight staging drains.
const MAX_HOL_BYPASS: usize = 4;

#[derive(Clone, Copy)]
struct BlockedWinner {
    lane: u64,
    seq: u64,
    bypasses: usize,
}

struct Lanes {
    lanes: HashMap<u64, Lane>,
    destinations: destinations::Destinations,
    next_id: u64,
    /// Submission order over all queues.
    next_seq: u64,
    /// Bytes of staging held by running requests, and the limit.
    staged: u64,
    staging: u64,
    /// A start waited for staging space since the last finish.
    starved: bool,
    /// Blocked minimum-virtual-time winner and its bypass count for HoL fairness.
    blocked: Option<BlockedWinner>,
    /// Weighted round robin: each class's virtual time (bytes × cost), and
    /// the time of the last start; within a class, the lane clock of the
    /// last start.
    clock: [u64; PRIORITY_CLASSES],
    now: u64,
    lane_now: [u64; PRIORITY_CLASSES],
}

/// A queue's requests in the scheduler.
struct Lane {
    class: usize,
    capacity: usize,
    /// Bytes started, for round robin among the lanes of a class.
    clock: u64,
    /// Enqueued, not yet submitted.
    unsubmitted: Vec<Command>,
    /// Submitted, by sequence number: reads not started (with when they
    /// were submitted, and their destination: [`Command::Read`]), status
    /// entries not written, reads running, and failures not yet reported.
    reads: VecDeque<(u64, QueuedRequest, Stamp, Option<Destination>)>,
    statuses: VecDeque<(u64, Status)>,
    /// Reads running, each with its destination range if it names an
    /// address ([`Request::address_destination`]).
    running: BTreeMap<u64, Option<(usize, usize)>>,
    failures: BTreeMap<u64, HRESULT>,
    closed: bool,
}

// SAFETY: requests point into title memory and our own objects; file sources
// and status arrays count their references atomically, and title buffers stay
// valid until the title has seen them complete.
unsafe impl Send for Lane {}

/// A read a worker runs.
struct Job {
    lane: u64,
    seq: u64,
    /// The lane's priority class (low, normal, high, real-time).
    class: usize,
    request: QueuedRequest,
    /// Its destination ([`Command::Read`]), taken when it has run.
    into: Option<Destination>,
    staging: u64,
    queued: Stamp,
}

// SAFETY: as for `Lane`.
unsafe impl Send for Job {}

#[cfg(windows)]
fn total_ram_gib() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` is initialized to the struct size and Windows fills the buffer.
    (unsafe { GlobalMemoryStatusEx(&mut mem) } != 0).then_some(mem.ullTotalPhys >> 30)
}

#[cfg(not(windows))]
fn total_ram_gib() -> Option<u64> {
    None
}

/// Physical-RAM worker tiers matching `larp_gpu::pipeline::make::memory_cap`.
///
/// Unset `LARP_DSTORAGE_WORKERS` shares system RAM with concurrent host
/// D3D12 pipeline compilation (~400–600 MiB working set per compile worker,
/// capped by the same tiers) and DirectStorage staging (`STAGING` = 32 MiB
/// default, plus per-worker decode allocations and thread stacks). Bounding
/// default decompression workers to `memory_cap(ram_gib)` (4 at <=16 GiB,
/// 6 at <=24 GiB, 12 at <=32 GiB, 16 at <=64 GiB, 24 above, 8 if unknown;
/// `GlobalMemoryStatusEx` rounds `ullTotalPhys >> 30` down, so 16/24/32/64 GiB
/// hosts typically report 15/23/31/63 GiB) prevents thread/allocator pressure
/// on high-core-count, 16–32 GiB PCs while workers run at
/// `THREAD_PRIORITY_BELOW_NORMAL`. Explicit `LARP_DSTORAGE_WORKERS` /
/// `DARNER_DSTORAGE_WORKERS` stays uncapped by RAM (`clamp(1, 64)`).
fn memory_cap(ram_gib: Option<u64>) -> usize {
    match ram_gib {
        Some(gb) if gb <= 16 => 4,
        Some(gb) if gb <= 24 => 6,
        Some(gb) if gb <= 32 => 12,
        Some(gb) if gb <= 64 => 16,
        Some(_) => 24,
        None => 8,
    }
}

fn dstorage_workers_for(ram_gib: Option<u64>, parallelism: usize) -> usize {
    parallelism.max(1).min(memory_cap(ram_gib))
}

/// The scheduler, with its workers started on first use; `None` if not
/// even one worker could start.
fn scheduler() -> Option<&'static Scheduler> {
    static SCHEDULER: OnceLock<Option<Scheduler>> = OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    let scheduler = SCHEDULER
        .get_or_init(|| {
            Some(Scheduler {
                lanes: Mutex::new(Lanes {
                    lanes: HashMap::new(),
                    destinations: Default::default(),
                    next_id: 0,
                    next_seq: 0,
                    staged: 0,
                    staging: staging_override().unwrap_or(STAGING),
                    starved: false,
                    blocked: None,
                    clock: [0; PRIORITY_CLASSES],
                    now: 0,
                    lane_now: [0; PRIORITY_CLASSES],
                }),
                work: Condvar::new(),
                finished: Condvar::new(),
                workers_started: AtomicUsize::new(0),
            })
        })
        .as_ref()?;
    STARTED.call_once(|| {
        // `LARP_DSTORAGE_WORKERS` wins; else the RAM-capped default by
        // the hardware's parallelism.
        let parallelism = std::thread::available_parallelism().map_or(4, |n| n.get());
        let default_workers = dstorage_workers_for(total_ram_gib(), parallelism);
        let workers = std::env::var("LARP_DSTORAGE_WORKERS")
            .or_else(|_| std::env::var("DARNER_DSTORAGE_WORKERS"))
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .map(|n| n.clamp(1, 64))
            .unwrap_or(default_workers);
        let started = (0..workers)
            .filter(|i| {
                std::thread::Builder::new()
                    .name(format!("dstorage {i}"))
                    .spawn(|| work(scheduler))
                    .is_ok()
            })
            .count();
        scheduler.workers_started.store(started, Ordering::Release);
        tracing::debug!(workers = started, "dstorage: workers");
        #[cfg(feature = "diagnostics")]
        larp_gpu::on_report(stats::report);
    });
    available(scheduler)
}

/// The scheduler itself once a worker runs; none when none started, so
/// requests fail instead of waiting on `finished` for a worker that never ran.
fn available(scheduler: &'static Scheduler) -> Option<&'static Scheduler> {
    // `LARP_DSTORAGE_WORKERS_CHECK=0`: the scheduler is handed out whatever the spawns did.
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| larp_core::switch_on("LARP_DSTORAGE_WORKERS_CHECK")) {
        return Some(scheduler);
    }
    (scheduler.workers_started.load(Ordering::Acquire) > 0).then_some(scheduler)
}

impl Scheduler {
    fn lock(&self) -> MutexGuard<'_, Lanes> {
        self.lanes.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Keeps BCPack requests' decoded bytes in `dir` (a folder of the cache)
/// across runs ([`store`]).
pub fn use_cache(dir: std::path::PathBuf) {
    store::open(dir);
}

/// Requests waiting for a worker and running, over every queue.
#[cfg(feature = "diagnostics")]
fn depth_now() -> (usize, usize) {
    let Some(scheduler) = scheduler() else {
        return (0, 0);
    };
    let lanes = scheduler.lock();
    lanes
        .lanes
        .values()
        .fold((0, 0), |(w, r), l| (w + l.reads.len(), r + l.running.len()))
}

/// `LARP_DSTORAGE_NORMAL` (default on; `0`/`off`/`false`/`no` gives the old below-normal priority):
/// the decompression workers run at normal priority. Below normal, a busy CPU can starve them and
/// world streaming (and audio fed by it) falls behind (vodka v0.5.3, #185).
fn dstorage_normal() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("LARP_DSTORAGE_NORMAL")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        tracing::info!(on, "DirectStorage workers run at normal priority (LARP_DSTORAGE_NORMAL; 0 for below normal)");
        on
    })
}

/// The thread priority of a decompression worker.
#[cfg(windows)]
fn worker_priority(normal: bool) -> i32 {
    use windows_sys::Win32::System::Threading::{THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL};
    if normal { THREAD_PRIORITY_NORMAL } else { THREAD_PRIORITY_BELOW_NORMAL }
}

/// A worker: runs the next read of the most deserving queue.
fn work(scheduler: &'static Scheduler) {
    // `LARP_BG_ECORES` (a no-op where off or the CPU is not hybrid).
    crate::modules::placement::bind_background_ecores(true);
    #[cfg(windows)]
    // SAFETY: pseudo-handle is valid for the current thread; below the title's threads
    // (`LARP_DSTORAGE_NORMAL=0`), or at normal priority (default, vodka v0.5.3, #185).
    unsafe {
        windows_sys::Win32::System::Threading::SetThreadPriority(
            windows_sys::Win32::System::Threading::GetCurrentThread(),
            worker_priority(dstorage_normal()),
        );
    }
    let mut lanes = scheduler.lock();
    loop {
        let Some(job) = lanes.start() else {
            lanes = scheduler.work.wait(lanes).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        let next = if prefetch_on() {
            lanes.lanes.get(&job.lane).and_then(|l| l.reads.front()).map(|r| r.1.request)
        } else {
            None
        };
        drop(lanes);
        if let Some(next) = next {
            job.request.prefetch_next(&next);
        }
        lanes = run_job(scheduler, job, execute, larp_gpu::mips::landed, panic_guard());
    }
}

/// `LARP_DSTORAGE_PREFETCH` (on unless `0` or `off`): a worker hints the next queued read of the
/// same file to the system's file cache before it runs its own. Read once.
fn prefetch_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_DSTORAGE_PREFETCH"))
}

/// `LARP_DSTORAGE_PANIC_GUARD` (on unless `0` or `off`): a request that panics on a
/// worker is failed (`E_FAIL`) and the worker lives on; off, the panic ends the worker
/// as before. Read once.
fn panic_guard() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_DSTORAGE_PANIC_GUARD"))
}

/// Runs one started job to its finish: the request, the early staging
/// release for a buffer destination, the mip landing, then `finish`.
/// With `guard`, a panic in the request or the landing fails the request
/// ([`WORKER_PANICKED`]) instead of killing this worker, after whose
/// death no job of its running ones would finish: their staging would
/// never be freed, their status never written, and their lane never
/// closed. So `finish` runs on every path, and the job's staging is
/// released exactly once on each of them.
///
/// Returns the lock `finish` left held, which `work` takes its next
/// job under.
fn run_job<'a>(
    scheduler: &'a Scheduler,
    mut job: Job,
    execute: fn(&Request, Option<&Destination>) -> Result<Served, HRESULT>,
    landed: fn(Destination, bool),
    guard: bool,
) -> MutexGuard<'a, Lanes> {
    stats::started(job.queued);
    READ_FOREGROUND.set(read_is_foreground(mip_normal_priority_enabled(), job.class, job.into.as_ref()));
    let mut result = if guard { execute_guarded(&job, execute) } else { execute(&job.request, job.into.as_ref()) };
    READ_FOREGROUND.set(false);
    // Release source staging budget before synchronous mip landing so another
    // queued read can enter staging without waiting on GPU upload scheduling.
    if matches!(job.into, Some(Destination::Buffer(_))) && job.staging > 0 {
        let mut lanes = scheduler.lock();
        lanes.release_staging(&mut job);
        if std::mem::take(&mut lanes.starved) {
            scheduler.work.notify_all();
        }
    }
    // A read into a mip handle's transient buffer: its bytes are in
    // (or failed), and the buffer it completes is detiled and its copy
    // queued here, before the status entry after it is written
    // (`Lanes::finish`): a view the title writes after the status never
    // names a level whose copy is not queued. Its hold on the buffer's
    // memory goes with it.
    let landed_panicked = match job.into.take() {
        Some(into) if guard => landed_guarded(&job, into, result.is_ok(), landed),
        Some(into) => {
            landed(into, result.is_ok());
            false
        }
        None => false,
    };
    if landed_panicked && result.is_ok() {
        result = Err(WORKER_PANICKED);
    }
    stats::finished(&job.request, *result.as_ref().unwrap_or(&Served::Failed));
    lowram::check();
    // Release the file handle before taking the scheduler lock and before
    // `Lanes::finish` publishes status completion.
    job.request.release_file();
    let mut lanes = stats::locked(|| scheduler.lock());
    lanes.finish(&job, result.map(drop));
    if std::mem::take(&mut lanes.starved) {
        scheduler.work.notify_all();
    }
    scheduler.finished.notify_all();
    lanes
}

/// `execute` with its panic caught: the request fails
/// ([`WORKER_PANICKED`], said here) and this worker lives to its
/// `finish` in [`run_job`]. The request runs without the scheduler
/// lock held and the job is only read, so unwinding out of it leaves
/// nothing of the scheduler's locked or borrowed.
fn execute_guarded(
    job: &Job,
    execute: fn(&Request, Option<&Destination>) -> Result<Served, HRESULT>,
) -> Result<Served, HRESULT> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| execute(&job.request, job.into.as_ref()))) {
        Ok(result) => result,
        Err(payload) => {
            tracing::error!(
                lane = job.lane,
                seq = job.seq,
                options = format_args!("{:#x}", job.request.options),
                offset = job.request.offset,
                source_size = job.request.source_size,
                destination_size = job.request.destination_size,
                intermediate_size = job.request.intermediate_size,
                tag = job.request.tag,
                name = text(job.request.name),
                panic = panic_text(&*payload),
                hr = format_args!("{:#010x}", WORKER_PANICKED as u32),
                "dstorage: request panicked; failing it and keeping the worker"
            );
            Err(WORKER_PANICKED)
        }
    }
}

/// `larp_gpu::mips::landed` with its panic caught (and said): whether
/// it panicked. As in [`execute_guarded`], no scheduler lock is held.
fn landed_guarded(job: &Job, into: Destination, ok: bool, landed: fn(Destination, bool)) -> bool {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| landed(into, ok))) {
        Ok(()) => false,
        Err(payload) => {
            tracing::error!(
                lane = job.lane,
                seq = job.seq,
                ok,
                destination_size = job.request.destination_size,
                name = text(job.request.name),
                panic = panic_text(&*payload),
                hr = format_args!("{:#010x}", WORKER_PANICKED as u32),
                "dstorage: landing a read panicked; failing the request and keeping the worker"
            );
            true
        }
    }
}

/// A caught panic's message, for the log.
fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown".to_owned()
    }
}

impl Lanes {
    /// Starts the next read of the class with the least virtual time, from
    /// its lane that has started the fewest bytes, if the staging buffer
    /// has room for it (or nothing else holds any). If the winning lane's
    /// front request exceeds remaining staging, allows up to `MAX_HOL_BYPASS`
    /// smaller front requests from other lanes to bypass, then pauses bypasses
    /// until in-flight staging drains enough for the blocked winner (or
    /// `staged == 0` for oversized requests).
    fn start(&mut self) -> Option<Job> {
        static URGENT: OnceLock<bool> = OnceLock::new();
        self.start_ordered(*URGENT.get_or_init(|| larp_core::switch_on("LARP_URGENT_READS")))
    }

    fn start_ordered(&mut self, urgent: bool) -> Option<Job> {
        if let Some(blocked) = self.blocked {
            let still_front = self
                .lanes
                .get(&blocked.lane)
                .and_then(|l| l.reads.front())
                .is_some_and(|(seq, ..)| *seq == blocked.seq);
            if !still_front {
                self.blocked = None;
            }
        }

        let clock = self.clock;
        let staged = self.staged;
        let staging = self.staging;
        // Tequila 93ae8fc6. Resolve ties before a bulk read fills staging.
        // Keep weighted service first and the same order for fitting bypasses.
        let key = |l: &Lane, seq: u64| {
            let rank = if urgent { PRIORITY_CLASSES - 1 - l.class } else { l.class };
            (clock[l.class], rank, l.clock, seq)
        };
        let fits = |bytes: u64| staged == 0 || staged.saturating_add(bytes) <= staging;

        let (_, winner_id, winner_seq, winner_staging) = self
            .lanes
            .iter()
            .filter_map(|(&id, l)| {
                let (seq, req, _, _) = l.reads.front()?;
                Some((key(l, *seq), id, *seq, staging_bytes(req)))
            })
            .min_by_key(|&(k, _, _, _)| k)?;

        let id = if fits(winner_staging) {
            if self.blocked.is_some_and(|b| b.seq == winner_seq) {
                self.blocked = None;
            }
            winner_id
        } else {
            // Preserve accumulated bypasses if another blocked leader takes
            // over while `staged > 0` so alternating leaders cannot starve.
            let bypasses = self.blocked.map_or(0, |b| b.bypasses);
            if self.blocked.is_none_or(|b| b.seq != winner_seq) {
                self.blocked = Some(BlockedWinner {
                    lane: winner_id,
                    seq: winner_seq,
                    bypasses,
                });
            }
            if bypasses >= MAX_HOL_BYPASS {
                self.starved = true;
                stats::refused();
                return None;
            }
            let Some(bypass_id) = self
                .lanes
                .iter()
                .filter_map(|(&id, l)| {
                    let (seq, req, _, _) = l.reads.front()?;
                    fits(staging_bytes(req)).then_some((key(l, *seq), id))
                })
                .min_by_key(|&(k, _)| k)
                .map(|(_, id)| id)
            else {
                self.starved = true;
                stats::refused();
                return None;
            };
            if let Some(blocked) = &mut self.blocked {
                blocked.bypasses += 1;
            }
            bypass_id
        };
        let lane = self.lanes.get_mut(&id)?;
        let class = lane.class;
        let (seq, request, queued, into) = lane.reads.pop_front()?;
        let staging = staging_bytes(&request);
        lane.running.insert(seq, request.address_destination());
        self.staged += staging;
        let size = u64::from(request.destination_size.max(request.source_size)).max(1);
        self.now = self.clock[class];
        self.clock[class] += size * COST[class];
        self.lane_now[class] = lane.clock;
        lane.clock += size;
        Some(Job {
            lane: id,
            seq,
            class,
            request,
            into,
            staging,
            queued,
        })
    }

    fn release_staging(&mut self, job: &mut Job) {
        self.staged -= std::mem::take(&mut job.staging);
    }

    fn finish(&mut self, job: &Job, result: Result<(), HRESULT>) {
        self.staged -= job.staging;
        if let Some(lane) = self.lanes.get_mut(&job.lane) {
            if let Some(dest) = lane.running.remove(&job.seq) { self.destinations.remove(dest); }
            if let Err(hr) = result {
                lane.failures.insert(job.seq, hr);
            }
            lane.flush();
        }
    }

    /// Moves a queue's enqueued commands to the workers (on the title's
    /// Submit, or because the queue fills).
    fn submit(&mut self, id: u64) {
        let Some(class) = self.lanes.get(&id).map(|l| l.class) else {
            return;
        };
        // A class that had nothing waiting starts from now, not from the
        // credit it left behind.
        if !self
            .lanes
            .values()
            .any(|l| l.class == class && !l.reads.is_empty())
        {
            self.clock[class] = self.clock[class].max(self.now);
        }
        let Some(lane) = self.lanes.get_mut(&id) else {
            return;
        };
        if lane.reads.is_empty() {
            lane.clock = lane.clock.max(self.lane_now[class]);
        }
        let now = Stamp::now();
        for command in std::mem::take(&mut lane.unsubmitted) {
            let seq = self.next_seq;
            self.next_seq += 1;
            match command {
                Command::Read(request, into) => lane.reads.push_back((seq, request, now, into)),
                Command::Status(mut status) => {
                    status.submitted = now;
                    lane.statuses.push_back((seq, status));
                }
            }
        }
        lane.flush();
        stats::depth(self.lanes.values().map(|l| l.reads.len()).sum());
    }
}

impl Lane {
    fn new(priority: i8, capacity: u16) -> Lane {
        Lane {
            class: priority.clamp(-1, 2).wrapping_add(1) as usize,
            capacity: usize::from(capacity),
            clock: 0,
            unsubmitted: Vec::new(),
            reads: VecDeque::new(),
            statuses: VecDeque::new(),
            running: BTreeMap::new(),
            failures: BTreeMap::new(),
            closed: false,
        }
    }

    /// Requests and status entries held, submitted or not.
    fn entries(&self) -> usize {
        self.unsubmitted.len() + self.reads.len() + self.statuses.len() + self.running.len()
    }

    /// Writes the status entries whose earlier reads have all finished.
    fn flush(&mut self) {
        while let Some(&(seq, _)) = self.statuses.front() {
            let waiting = self.reads.front().map(|r| r.0);
            if waiting.into_iter().chain(self.running.first_key_value().map(|r| *r.0)).any(|s| s < seq) {
                return;
            }
            let Some((_, status)) = self.statuses.pop_front() else {
                return;
            };
            let later = self.failures.split_off(&seq);
            let first = std::mem::replace(&mut self.failures, later)
                .into_values()
                .next();
            status
                .entry()
                .store(first.unwrap_or(S_OK), Ordering::Release);
            stats::status_written(status.submitted);
        }
    }
}

/// Staging bytes a request holds while it runs: what it buffers between
/// the file and the destination. Plain file reads have a bounce buffer too;
/// zlib before BCPack also holds the inflated source alongside the input,
/// even when the compressed source is borrowed from memory (Tequila 5f62b8b).
fn staging_bytes(request: &Request) -> u64 {
    let file = request.options & MEMORY_SOURCE == 0;
    let two_stages = request.options & ZLIB != 0 && request.options & BCPACK != 0;
    u64::from(file) * u64::from(request.source_size)
        + u64::from(two_stages) * u64::from(request.intermediate_size)
}

/// Ends a queue: what was not started is dropped, and this waits for the
/// reads already running (they write title memory).
fn close_lane(id: u64) {
    let Some(scheduler) = scheduler() else {
        return;
    };
    let mut lanes = scheduler.lock();
    let mut dropped_requests = Vec::new();
    let Lanes { lanes: queues, destinations, .. } = &mut *lanes;
    let Some(lane) = queues.get_mut(&id) else {
        return;
    };
    lane.closed = true;
    for command in lane.unsubmitted.drain(..) {
        if let Command::Read(r, _) = command {
            destinations.remove(r.address_destination());
            dropped_requests.push(r);
        }
    }
    for (_, r, _, _) in lane.reads.drain(..) {
        destinations.remove(r.address_destination());
        dropped_requests.push(r);
    }
    lane.statuses.clear(); // releases their arrays
    while lanes.lanes.get(&id).is_some_and(|l| !l.running.is_empty()) {
        lanes = scheduler
            .finished
            .wait(lanes)
            .unwrap_or_else(|e| e.into_inner());
    }
    lanes.lanes.remove(&id);
    scheduler.finished.notify_all();
    drop(lanes);
    // Their file references go outside the scheduler lock.
    drop(dropped_requests);
}

/// A read request as the title builds it, 0x48 bytes.
#[repr(C)]
#[derive(Clone, Copy)]
struct Request {
    options: u64,
    /// An address, or with `PAGE_DESTINATION` an array of 64 KiB page
    /// numbers (such a request fails, [`execute`]).
    destination: *mut c_void,
    /// With `PAGE_DESTINATION`, the low 16 bits are where in the first page
    /// the destination starts.
    _page_offset: u64,
    destination_size: u32,
    /// Our file object, or with `MEMORY_SOURCE` an address.
    source: *const c_void,
    offset: u64,
    source_size: u32,
    /// Compressed size between two decompression stages; unused here.
    intermediate_size: u32,
    /// Matched by cancellation; the title leaves it 0.
    tag: u64,
    name: *const c_char,
}

impl Request {
    /// The range of title memory the read writes, if it names it by address
    /// (not with `PAGE_DESTINATION`).
    fn address_destination(&self) -> Option<(usize, usize)> {
        (self.options & PAGE_DESTINATION == 0).then_some((self.destination as usize, self.destination_size as usize))
    }

    /// Our file object for a file-backed request (`None` for memory sources,
    /// unsupported options that never dereference `source`, or null).
    fn file_source(&self) -> Option<*mut Instance<File>> {
        (self.options & !(ZLIB | BCPACK) == 0 && !self.source.is_null()).then(|| self.source.cast_mut().cast())
    }
}

/// A queued read request, holding a reference on its file source (if any) so
/// releasing an `IDStorageFile` after enqueueing cannot free it while the
/// request is still queued or running.
struct QueuedRequest {
    request: Request,
}

impl QueuedRequest {
    fn new(request: Request) -> Self {
        if let Some(file) = request.file_source() {
            add_ref_instance(file);
        }
        Self { request }
    }

    /// Hints the file cache to read `next`, the next queued request of this request's own file
    /// (only that file is pinned by this request's reference). Nothing for a request whose
    /// decoded bytes the store may already hold, or whose destination is smaller than its
    /// plain source.
    fn prefetch_next(&self, next: &Request) {
        let Some(file) = self.file_source() else {
            return;
        };
        if next.file_source() != Some(file)
            || next.destination.is_null()
            || (next.options == 0 && next.source_size > next.destination_size)
        {
            return;
        }
        // SAFETY: this queued request holds the file reference until `release_file`.
        let entry = &unsafe { &*file }.state;
        let Some(id) = entry.id.as_ref() else {
            return;
        };
        if store::wanted(next, Some(id), entry.generation.0).is_some_and(|wanted| wanted.may_be_cached()) {
            return;
        }
        entry.mapping.hint(&entry.file, id.size(), next.offset, next.source_size);
    }

    /// Releases the held file reference early (outside the scheduler lock and
    /// before status completion is published).
    fn release_file(&mut self) {
        if let Some(file) = self.request.file_source() {
            self.request.source = std::ptr::null();
            release(file);
        }
    }
}

impl Drop for QueuedRequest {
    fn drop(&mut self) {
        self.release_file();
    }
}

impl std::ops::Deref for QueuedRequest {
    type Target = Request;

    fn deref(&self) -> &Request {
        &self.request
    }
}

/// Whether a read the layer serves, enqueued and not finished or dropped,
/// writes title memory in `[at, at + len)` by address: the streaming
/// allocator's question before it hands a released block out again
/// (`larp_gpu::pager` `install`).
pub fn destination_in_flight(at: usize, len: usize) -> bool {
    let Some(scheduler) = scheduler() else {
        return false;
    };
    scheduler.lock().destinations.meets(at, len)
}

// Request options.
/// Inflate zlib (RFC 1950) data.
const ZLIB: u64 = 1;
/// Bits 1-4: decode BCPack data of this BC format number (0: none).
const BCPACK: u64 = 0xf << 1;
/// The destination is physical pages: the title's streaming pager's pool
/// named its pages so, and it does not run (`larp_gpu::pager`), so every
/// read names its destination by address. A request with it fails, said
/// once ([`execute`]).
const PAGE_DESTINATION: u64 = 1 << 21;
const MEMORY_SOURCE: u64 = 1 << 22;
// Bits 5-20 select a further transform, bit 23 a source in physical pages;
// The title's packages need neither, so requests with them fail.

enum Command {
    /// A read, with where its address destination lies, asked at its
    /// enqueue (`larp_gpu::mips::destination`; none for page
    /// destinations): from then on the request names that memory, and one
    /// in a mip handle's transient buffer holds the buffer's memory until
    /// the request has run (`larp_gpu::mips::landed`) or is dropped
    /// unrun (a queue closed).
    Read(QueuedRequest, Option<Destination>),
    Status(Status),
}


/// A status entry to write, holding a reference on its array.
struct Status {
    array: Array,
    index: u32,
    /// When the title submitted it.
    submitted: Stamp,
}

impl Drop for Status {
    fn drop(&mut self) {
        release(self.array);
    }
}

impl Status {
    fn entry(&self) -> &AtomicI32 {
        // SAFETY: we hold a reference; the index was checked when enqueued.
        &unsafe { &*self.array }.state.entries[self.index as usize]
    }
}

extern "system" fn enqueue_request(this: QueueRef, request: *const Request) {
    // SAFETY: the title passes its request (null tolerated).
    let Some(&request) = (unsafe { request.as_ref() }) else {
        return;
    };
    let into = request
        .address_destination()
        .map(|(at, len)| larp_gpu::mips::destination(at, len));
    queue(this, Command::Read(QueuedRequest::new(request), into));
}

extern "system" fn enqueue_status(this: QueueRef, array: Array, index: u32) {
    // SAFETY: the title passes an array we created (null tolerated).
    let Some(entries) = (unsafe { array.as_ref() }).map(|a| &a.state.entries) else {
        return;
    };
    let Some(entry) = entries.get(index as usize) else {
        tracing::warn!(index, "dstorage: status entry out of range");
        return;
    };
    entry.store(E_PENDING, Ordering::Release);
    add_ref_instance(array);
    queue(
        this,
        Command::Status(Status {
            array,
            index,
            submitted: Stamp::now(),
        }),
    );
}

/// Adds a command to the queue; blocks while the queue is full. A queue's
/// requests start at the title's Submit and not before.
///
/// The title fills a batch of up to 4,095 requests into a queue of 4,159
/// (`g_xmem_stream_batch_request_limit` 4095, set at the pager's setup; the
/// queue line in the log says its capacity) and only at its own Submit
/// (`xmem_pager_submit_vfn`) makes their destinations: first
/// `xmem_pager_flush` maps the batch's pages in its CPU window
/// (`XMemMapPhysicalPagesScatter`) and its GPU window (the page-mapping
/// copies) and writes each mapped page's physical frame into
/// `g_xmem_pager_page_frames` (`xmem_pager_set_page_frame`,
/// called only there), the array a page-destination request names; then
/// it enqueues the status entry and submits. A request started before
/// that reads the page array of the last mapping of those pages (no code
/// clears an entry when a page is unmapped: `xmem_pager_take_page_frame`
/// leaves it) or zeros (`filled`), and an address destination
/// in the CPU window is written before its pages are mapped there: the
/// bytes go to the pages of the range's previous owner, and the pages the
/// title's resource gets keep what they held. The title sees the request
/// complete all the same and places the resource.
///
/// A queue submits on its own only when it is full and the title could
/// otherwise wait for room forever (never with the title's batches, which
/// fit).
fn queue(this: QueueRef, command: Command) {
    // SAFETY: a queue we created and the title still holds.
    let id = unsafe { &*this }.state.id;
    let Some(scheduler) = scheduler() else {
        return;
    };
    let mut lanes = scheduler.lock();
    loop {
        let Some(lane) = lanes.lanes.get(&id).filter(|l| !l.closed) else {
            return; // closed: dropped (a status releases its array)
        };
        // One slot stays free, as the console's count of empty slots says.
        if lane.entries() + 1 < lane.capacity.max(2) {
            break;
        }
        // Full with commands the title has not submitted: nothing would
        // ever make room. They go now.
        if !lane.unsubmitted.is_empty() {
            lanes.submit(id);
            scheduler.work.notify_all();
            continue;
        }
        lanes = scheduler
            .finished
            .wait(lanes)
            .unwrap_or_else(|e| e.into_inner());
    }
    let Lanes { lanes: queues, destinations, .. } = &mut *lanes;
    let Some(lane) = queues.get_mut(&id) else {
        return;
    };
    if let Command::Read(r, _) = &command { destinations.add(r.address_destination()); }
    lane.unsubmitted.push(command);
}

extern "system" fn submit(this: QueueRef) {
    let _zone = larp_tracy::zone!("dstorage: the title submits");
    // SAFETY: as above.
    let id = unsafe { &*this }.state.id;
    let Some(scheduler) = scheduler() else {
        return;
    };
    let mut lanes = scheduler.lock();
    let pending = lanes.lanes.get(&id).map_or(0, |l| l.unsubmitted.len());
    tracing::trace!(commands = pending, "dstorage: submit");
    lanes.submit(id);
    scheduler.work.notify_all();
}

/// Ends the queue whatever its reference count: what was not started never
/// completes, and this returns once the reads already running have
/// finished. The title calls this, not `Release`.
extern "system" fn close(this: QueueRef) {
    // SAFETY: as above.
    close_lane(unsafe { &*this }.state.id);
}

/// Says why a request failed; its result.
fn fail(request: &Request, hr: HRESULT, why: &str) -> HRESULT {
    tracing::warn!(
        options = format_args!("{:#x}", request.options),
        offset = request.offset,
        source_size = request.source_size,
        destination_size = request.destination_size,
        intermediate_size = request.intermediate_size,
        tag = request.tag,
        name = text(request.name),
        hr = format_args!("{:#010x}", hr as u32),
        "dstorage: request failed: {why}"
    );
    hr
}

/// Reads, inflates and/or unpacks, and writes one request; how it was
/// served.
fn execute(request: &Request, into: Option<&Destination>) -> Result<Served, HRESULT> {
    let _zone = larp_tracy::zone!("dstorage: request", "{} B", request.destination_size);
    let options = request.options;
    let fail = |hr: HRESULT, why: &str| fail(request, hr, why);
    if options & PAGE_DESTINATION != 0 {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::error!(
                options = format_args!("{options:#x}"),
                destination_size = request.destination_size,
                name = text(request.name),
                "dstorage: requests that name their destination by physical pages are not supported: they fail \
                 with their destinations unwritten"
            );
        });
        return Err(E_NOTIMPL);
    }
    if options & !(ZLIB | BCPACK | MEMORY_SOURCE) != 0 {
        return Err(fail(E_NOTIMPL, "unsupported options"));
    }
    if request.source.is_null() || request.destination.is_null() {
        return Err(fail(E_INVALIDARG, "no source or destination"));
    }
    let bc = ((options & BCPACK) >> 1) as u8;
    let size = request.destination_size as usize;
    if options & (ZLIB | BCPACK) == 0 {
        if request.source_size > request.destination_size {
            return Err(fail(E_INVALIDARG, "source larger than destination"));
        }
        let size = request.source_size as usize;
        if !matches!(into, Some(Destination::Title | Destination::Buffer(_))) {
            return Err(fail(E_INVALIDARG, "copying"));
        }
        // `LARP_DSTORAGE_DIRECT_MIP` (LMB #219 / VODKA 7971c019 via
        // funk-larp 269de6f): a mip hold pins private, unguarded memory
        // until landed(). Read plain file sources directly into the held
        // mip buffer, skipping a full Vec allocation and copy. Title
        // destinations keep the guarded read-beside-and-copy path below.
        if direct_plain_copy(options, matches!(into, Some(Destination::Buffer(_))), direct_mip()) {
            return stats::timed(Phase::Write, || {
                into_destination(request, into, size, |out| fill_direct_plain(request, size, out))
            })
            .map(|()| Served::Plain);
        }
        // A file read into a title address is the kernel's write, and the
        // kernel does not fault into the GPU side's guard: a block guarded
        // again between `kernel_write_begins` and the read (the guard over all
        // the views of a page protects other views from other threads) made
        // the read fail with ERROR_INVALID_USER_BUFFER, and the title stops
        // at the failed request (runs amd-C and amd-C2, seconds after the
        // world's first frame). It is read beside and copied in: our copy
        // faults into the guard like the title's own writes.
        // Opening title pages before file I/O leaves them exposed throughout
        // the disk wait, and reports a write even if no bytes could be read.
        let bytes = if options & MEMORY_SOURCE == 0 {
            Some(read_file_bytes(request).map_err(|hr| fail(hr, "reading the plain source"))?)
        } else { None };
        return stats::timed(Phase::Write, || {
            into_destination(request, into, size, |out| {
                if let Some(data) = &bytes { out.copy_from_slice(data); }
                else { read_into(request, out)?; }
                Ok(size)
            })
        })
        .map(|()| Served::Plain)
        .map_err(|hr| fail(hr, "copying"));
    }
    let tables = if bc != 0 { Some(bcpack_tables()?) } else { None };
    // (`LARP_DSTORAGE_SAME`) The destination holds it already: done; else
    // noted once written.
    let same = same::key(request, file_id(request));
    if let Some(key) = &same
        && same::holds(request, into, key)
    {
        return Ok(Served::Same);
    }
    let served = compressed(request, into, bc, size, tables)?;
    if let Some(key) = same {
        same::wrote(request, into, key);
    }
    Ok(served)
}

/// [`execute`] for a compressed request that runs: from the store, or
/// decoded.
fn compressed(
    request: &Request,
    into: Option<&Destination>,
    bc: u8,
    size: usize,
    tables: Option<&'static Tables>,
) -> Result<Served, HRESULT> {
    // The store: a BCPack request from a file it holds is written from
    // there, through the same destination path as a decode.
    let wanted = store::wanted(request, file_id(request), generation_of(request));
    let found = wanted.as_ref().and_then(|w| stats::timed(Phase::Store, || w.find()));
    if let (Some(found_in), Some(loc)) = (&wanted, found) {
        // (`LARP_DSTORAGE_HIT_DIRECT`) Into a transient buffer, our own memory,
        // the record is read straight in (a bad one is decoded over). A title
        // address keeps the copy: the kernel's read does not fault into the
        // guards (see the plain reads in `execute`).
        if store::direct() && !store::check() && loc.decoded_len() <= size && matches!(into, Some(Destination::Buffer(_))) {
            let read = stats::timed(Phase::Store, || {
                into_destination(request, into, size, |out| found_in.fetch_into(loc, out).ok_or(INVALID_DATA))
            });
            if read.is_ok() {
                return Ok(Served::Stored);
            }
        } else if let Some(stored) = stats::timed(Phase::Store, || found_in.fetch(loc)) {
            let bytes = stored.bytes();
            if store::check() {
                let mut decoded = vec![0; size];
                let n = unpacked_source(request, bc)
                    .and_then(|source| unpack(request, bc, tables, &source, &mut decoded))
                    .ok();
                found_in.checked(request, bytes, n.map(|n| &decoded[..n]));
            }
            let n = bytes.len().min(size);
            stats::timed(Phase::Write, || {
                into_destination(request, into, size, |out| {
                    out[..n].copy_from_slice(&bytes[..n]);
                    Ok(n)
                })
            })?;
            return Ok(Served::Stored);
        }
    }
    decoded(request, into, bc, size, tables, wanted)
}

/// Inflates and/or unpacks a compressed request into its destination,
/// handing the result to the store when it wants it.
fn decoded(
    request: &Request,
    into: Option<&Destination>,
    bc: u8,
    size: usize,
    tables: Option<&'static Tables>,
    wanted: Option<store::Wanted<'_>>,
) -> Result<Served, HRESULT> {
    let options = request.options;
    let source = unpacked_source(request, bc)?;
    let mut kept = None;
    stats::timed(Phase::Write, || {
        into_destination(request, into, size, |out| {
            let n = unpack(request, bc, tables, &source, out)?;
            if let Some(wanted) = &wanted {
                kept = stats::timed(Phase::Store, || wanted.keep(&out[..n]));
            }
            Ok(n)
        })
    })?;
    if let (Some(wanted), Some(kept)) = (wanted, kept) {
        wanted.put(kept);
    }
    tracing::trace!(
        options = format_args!("{options:#x}"),
        offset = request.offset,
        size,
        "dstorage: request done"
    );
    Ok(Served::Decoded)
}

/// The store's name for a request's file (none for a memory source).
/// The open generation behind a request's file source (0 for a memory
/// source or no file: such requests are never stored, so 0 matches no entry).
fn generation_of(request: &Request) -> u64 {
    match request.file_source() {
        // SAFETY: the caller holds this request's file reference.
        Some(file) => unsafe { &*file }.state.generation.0,
        None => 0,
    }
}

fn file_id(request: &Request) -> Option<&store::FileId> {
    if request.options & MEMORY_SOURCE != 0 {
        return None;
    }
    // SAFETY: a file object we created; `QueuedRequest` holds a reference on
    // it until the request finishes.
    unsafe { &*request.source.cast::<Instance<File>>() }
        .state
        .id
        .as_ref()
}

/// A compressed request's source as the last stage takes it: read, and
/// with zlib before BCPack (the console's order) inflated.
fn unpacked_source(request: &Request, bc: u8) -> Result<Cow<'static, [u8]>, HRESULT> {
    let source = read_source(request).map_err(|hr| fail(request, hr, "reading the source"))?;
    if bc != 0 && request.options & ZLIB != 0 {
        let Some(mut packed) = decode_buffer(request.intermediate_size as usize, inflate_reclaim()) else {
            return Err(fail(request, E_OUTOFMEMORY, "allocating the BCPack intermediate"));
        };
        let n = inflate(&source, &mut packed)
            .or_else(|hr| inflate_retry::recover(request, &source, &mut packed).map_err(|_| hr))
            .map_err(|hr| fail(request, hr, "zlib"))?;
        packed.truncate(n);
        return Ok(Cow::Owned(packed));
    }
    Ok(source)
}

/// The last stage into `out` (the destination's size): BCPack with
/// `tables`, else zlib. Returns the bytes it produced.
fn unpack(request: &Request, bc: u8, tables: Option<&Tables>, source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    match tables {
        Some(tables) => stats::timed(Phase::Unpack, || match fast_bcpack() {
            Some(fast) => {
                let r = larp_formats::bcpack_fast::decode(bc, source, out, fast);
                if r.is_ok() {
                    note_fast_bcpack(out.len());
                }
                r
            }
            None => bcpack::decode(bc, source, out, tables),
        })
            .map(|()| out.len())
            .map_err(|e| fail(request, INVALID_DATA, &e.to_string())),
        None => {
            let n = inflate(source, out)
                .or_else(|hr| inflate_retry::recover(request, source, out).map_err(|_| hr))
                .map_err(|hr| fail(request, hr, "zlib"))?;
            crate::exitgame::patch_inflated(&mut out[..n]);
            Ok(n)
        }
    }
}

/// Inflates a zlib stream into `out`, returning the bytes written. A stream
/// that ends short of `out` passes: the title's chunks fill it exactly, and
/// nothing says that is required.
fn inflate(source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    let _zone = larp_tracy::zone!("dstorage: inflate");
    stats::timed(Phase::Inflate, || inflate_into(source, out))
}

fn inflate_into(source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    inflate_into_classified(source, out, zlib_overflow_prove()).map_err(|why| {
        tracing::debug!(why, "dstorage: zlib stream");
        INVALID_DATA
    })
}

/// 'LARP_ZLIB_OVERFLOW_PROVE' (default on; '0'/'off' restores the old
/// behaviour): a full destination ends in BufError both when the stream
/// expands past it and when an exact fit is missing its checksum, so the
/// old failure said neither. With the switch on, one more byte is decoded
/// into a scratch buffer: only a byte actually produced proves the output
/// exceeds the destination (from VODKA PR 2947, eaa595feb). The HRESULT
/// and the bytes written are the same either way; only the diagnosis
/// (the debug line, and the classified result the tests read) differs.
fn zlib_overflow_prove() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_ZLIB_OVERFLOW_PROVE"))
}

const OUTPUT_TOO_LARGE: &str = "output exceeds destination";
const INCOMPLETE_ZLIB_STREAM: &str = "incomplete zlib stream";
/// The old single message for a BufError, used with the switch off.
const AMBIGUOUS_ZLIB_STREAM: &str = "incomplete stream or insufficient output space";

fn inflate_into_classified(
    source: &[u8],
    out: &mut [u8],
    prove_overflow: bool,
) -> Result<usize, &'static str> {
    thread_local! {
        static INFLATE: std::cell::RefCell<zlib_rs::Inflate> =
            std::cell::RefCell::new(zlib_rs::Inflate::new(true, 15));
    }
    INFLATE.with_borrow_mut(|state| {
        state.reset(true);
        // Inflate::decompress cannot distinguish a valid empty stream from
        // an insufficient buffer when avail_out is 0, so use a 1-byte scratch
        // destination and verify written <= out_len afterward.
        let out_len = out.len();
        let mut scratch = [0u8; 1];
        let dest = if out_len == 0 { &mut scratch[..] } else { out };
        let (mut in_pos, mut out_pos) = (0usize, 0usize);
        let status = loop {
            match state.decompress(
                &source[in_pos..],
                &mut dest[out_pos..],
                zlib_rs::InflateFlush::NoFlush,
            ) {
                Ok(zlib_rs::Status::StreamEnd) => break Ok(zlib_rs::Status::StreamEnd),
                Ok(zlib_rs::Status::Ok) => {
                    let next_in = state.total_in() as usize;
                    let next_out = state.total_out() as usize;
                    if next_in == in_pos && next_out == out_pos {
                        break Ok(zlib_rs::Status::BufError);
                    }
                    in_pos = next_in;
                    out_pos = next_out;
                }
                other => break other,
            }
        };
        let written = state.total_out() as usize;
        match status {
            Ok(zlib_rs::Status::StreamEnd) if written <= out_len => Ok(written),
            Ok(zlib_rs::Status::BufError) if !prove_overflow => Err(AMBIGUOUS_ZLIB_STREAM),
            Ok(zlib_rs::Status::BufError) => {
                // An exact fit with a missing checksum also fills the buffer.
                // Prove overflow by decoding one more byte outside the
                // destination; an empty destination already produced its
                // scratch byte, which is proof on its own.
                if written > out_len {
                    Err(OUTPUT_TOO_LARGE)
                } else if written == out_len {
                    let consumed = state.total_in() as usize;
                    let remaining = source.get(consumed..).unwrap_or(&[]);
                    let probed = state.decompress(remaining, &mut [0u8; 1], zlib_rs::InflateFlush::NoFlush);
                    if state.total_out() as usize > out_len {
                        Err(OUTPUT_TOO_LARGE)
                    } else if probed == Ok(zlib_rs::Status::StreamEnd) {
                        Ok(out_len)
                    } else {
                        Err(state.error_message().unwrap_or(INCOMPLETE_ZLIB_STREAM))
                    }
                } else {
                    Err(state.error_message().unwrap_or(INCOMPLETE_ZLIB_STREAM))
                }
            }
            Ok(zlib_rs::Status::StreamEnd) => Err(if prove_overflow {
                OUTPUT_TOO_LARGE
            } else {
                AMBIGUOUS_ZLIB_STREAM
            }),
            Err(error) => Err(state.error_message().unwrap_or_else(|| error.as_str())),
            Ok(zlib_rs::Status::Ok) => Err(state.error_message().unwrap_or("zlib stream did not end")),
        }
    })
}

/// bandaid (`LARP_BCPACK_AVX2=1`, off by default; credit: bandaid 98502da, whose AVX2 lanes are DropItLikeItsHot
/// e4d8ad75c's, GPL-3.0): BCPack decoded by `larp_formats::bcpack_fast`, a copy of `bcpack`'s decoder whose lanes run
/// on AVX2 where the processor has them (else its scalar lanes), byte for byte `bcpack`'s output (its tests). Its
/// tables are read once; none with the switch off, or, with a warning, if they do not parse (then `bcpack` decodes).
fn fast_bcpack() -> Option<&'static larp_formats::bcpack_fast::Tables> {
    static TABLES: OnceLock<Option<larp_formats::bcpack_fast::Tables>> = OnceLock::new();
    TABLES
        .get_or_init(|| {
            if !std::env::var("LARP_BCPACK_AVX2").is_ok_and(|v| v.trim() == "1") {
                return None;
            }
            match larp_formats::bcpack_fast::Tables::builtin() {
                Ok(t) => {
                    let lanes = if std::is_x86_feature_detected!("avx2") { "avx2" } else { "scalar" };
                    tracing::info!(lanes, "dstorage: BCPack decoded by the fast copy of the decoder (LARP_BCPACK_AVX2=1)");
                    Some(t)
                }
                Err(e) => {
                    tracing::warn!("dstorage: LARP_BCPACK_AVX2=1, but its tables do not parse ({e}): the usual decoder");
                    None
                }
            }
        })
        .as_ref()
}

/// Counts a texture decoded by the fast copy and logs at each power of two.
fn note_fast_bcpack(bytes: usize) {
    static TEXTURES: AtomicU64 = AtomicU64::new(0);
    static BYTES: AtomicU64 = AtomicU64::new(0);
    let total = BYTES.fetch_add(bytes as u64, Ordering::Relaxed) + bytes as u64;
    let n = TEXTURES.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::info!(textures = n, mb = total >> 20, "dstorage: BCPack decoded by the fast copy so far");
    }
}

/// The BCPack format's constant tables, parsed once for the process. If
/// they do not parse every BCPack request fails: one warning, then debug.
fn bcpack_tables() -> Result<&'static Tables, HRESULT> {
    static TABLES: OnceLock<Result<Tables, String>> = OnceLock::new();
    static WARNED: AtomicBool = AtomicBool::new(false);
    match TABLES.get_or_init(load_bcpack_tables) {
        Ok(tables) => Ok(tables),
        Err(why) if !WARNED.swap(true, Ordering::Relaxed) => {
            tracing::warn!("dstorage: BCPack requests fail: {why}");
            Err(E_NOTIMPL)
        }
        Err(_) => {
            tracing::trace!("dstorage: BCPack request failed: no tables");
            Err(E_NOTIMPL)
        }
    }
}

/// The tables larp ships with.
fn load_bcpack_tables() -> Result<Tables, String> {
    Tables::builtin().map_err(|e| format!("the built-in BCPack tables: {e}"))
}

/// A compressed request's source: borrowed from memory, or read from the
/// file.
fn read_source(request: &Request) -> Result<Cow<'static, [u8]>, HRESULT> {
    let _zone = larp_tracy::zone!("dstorage: read the source");
    let size = request.source_size as usize;
    if request.options & MEMORY_SOURCE != 0 {
        // SAFETY: the title's source holds `size` bytes until completion.
        let bytes = unsafe { std::slice::from_raw_parts(request.source.cast(), size) };
        return Ok(Cow::Borrowed(bytes));
    }
    Ok(Cow::Owned(read_file_bytes(request)?))
}

/// Whether `[offset, offset + len)` lies inside a file of `file_len` bytes.
fn range_fits(offset: u64, len: u32, file_len: u64) -> bool {
    offset.checked_add(u64::from(len)).is_some_and(|end| end <= file_len)
}

/// `LARP_DSTORAGE_READ_RANGE` (default on): the range of a file read is
/// checked against the file's length before its size is allocated, so a
/// request past the end fails with END_OF_FILE without spending the size it
/// asked for (up to 4 GiB). Source: larpcity 9344c6e9 (Yahiake).
fn check_read_range(request: &Request) -> Result<(), HRESULT> {
    static ON: OnceLock<bool> = OnceLock::new();
    let size = request.source_size as usize;
    if size != 0 && *ON.get_or_init(|| larp_core::switch_on("LARP_DSTORAGE_READ_RANGE")) {
        // SAFETY: a file object we created; the title keeps it open.
        let state = &unsafe { &*request.source.cast::<Instance<File>>() }.state;
        let file_len = state.len().map_err(|error| from_win32(&error))?;
        if !range_fits(request.offset, request.source_size, file_len) {
            return Err(END_OF_FILE);
        }
    }
    Ok(())
}

/// `LARP_DSTORAGE_INFLATE_RECLAIM` (default on; `0`/`off`/`false`/`no`
/// restores): a decode buffer reservation that fails first sheds optional
/// queued decoded store copies ([`release_caches`]) and retries once.
/// From Tequila v0.5.2 5f62b8b, adapted: Causeway has no scratch pool or
/// in-memory inflate cache, so each decode allocation is its own `Vec` and
/// the store's pending writer queue is the disposable cache.
fn inflate_reclaim_from(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn inflate_reclaim() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = inflate_reclaim_from(std::env::var("LARP_DSTORAGE_INFLATE_RECLAIM").ok().as_deref());
        tracing::info!(
            "dstorage: decode allocations {} (LARP_DSTORAGE_INFLATE_RECLAIM=0 restores the plain allocation path)",
            if on {
                "reclaim queued store copies and retry once on failure: on by default"
            } else {
                "reclaim on failure off"
            }
        );
        on
    })
}

/// Leave active reads, decoded store entries and the writer's current batch
/// alone; only optional queued copies are shed.
#[cold]
fn release_caches() {
    store::release_queued();
}

/// Reserves `len` zeroed bytes. With recovery, a failed reservation releases
/// optional caches once and retries the reservation from an empty `Vec`.
fn zeroed_recovering(
    len: usize,
    mut reserve: impl FnMut(&mut Vec<u8>, usize) -> Result<(), std::collections::TryReserveError>,
    release: impl FnOnce(),
) -> Result<Vec<u8>, std::collections::TryReserveError> {
    let mut buffer = Vec::new();
    if reserve(&mut buffer, len).is_err() {
        drop(buffer);
        release();
        let mut retry = Vec::new();
        reserve(&mut retry, len)?;
        retry.resize(len, 0);
        return Ok(retry);
    }
    buffer.resize(len, 0);
    Ok(buffer)
}

/// A zeroed decode buffer; `None` when memory is still unavailable after one
/// reclaim retry. With `reclaim` off this is the old infallible allocation.
fn decode_buffer(len: usize, reclaim: bool) -> Option<Vec<u8>> {
    if !reclaim {
        return Some(vec![0; len]);
    }
    zeroed_recovering(len, Vec::try_reserve_exact, release_caches).ok()
}

fn read_file_bytes(request: &Request) -> Result<Vec<u8>, HRESULT> {
    let size = request.source_size as usize;
    check_read_range(request)?;
    let mut bytes = decode_buffer(size, inflate_reclaim()).ok_or(E_OUTOFMEMORY)?;
    read_into(request, &mut bytes)?;
    Ok(bytes)
}

/// Fills `out` (the source size) from the request's file or memory.
fn read_into(request: &Request, out: &mut [u8]) -> Result<(), HRESULT> {
    let _zone = larp_tracy::zone!("dstorage: read");
    stats::timed(Phase::Read, || read_from(request, out))
}

/// `LARP_DSTORAGE_DIRECT_MIP` (default on; `0`/`off`/`false`/`no` restores):
/// a plain file read into a mip handle's private, unguarded buffer reads
/// straight into that buffer instead of allocating and copying a temporary
/// `Vec`. From LMB #219 / VODKA 7971c019 via funk-larp 269de6f
/// (GPL-3.0-or-later).
fn direct_mip_from(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn direct_mip() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = direct_mip_from(std::env::var("LARP_DSTORAGE_DIRECT_MIP").ok().as_deref());
        tracing::info!(
            "dstorage: {} (LARP_DSTORAGE_DIRECT_MIP=0 turns off direct plain file reads into mip buffers)",
            if on {
                "plain file reads into mip buffers read directly into the held buffer: on by default"
            } else {
                "direct plain file reads into mip buffers off"
            }
        );
        on
    })
}

/// Whether a plain-copy request may read straight into its destination: a
/// file source, an unguarded mip buffer destination, and the switch on.
/// Title destinations keep the read-beside-and-copy path for the guards.
fn direct_plain_copy(options: u64, buffer_destination: bool, enabled: bool) -> bool {
    enabled && options & MEMORY_SOURCE == 0 && buffer_destination
}

/// Fills `out` from a plain file source under the read-range guard, through
/// [`read_into`] so the 1450 split/backoff applies. Returns `size` for
/// `into_destination` (which zeroes any remaining pooled-buffer bytes).
fn fill_direct_plain(request: &Request, size: usize, out: &mut [u8]) -> Result<usize, HRESULT> {
    if !out.is_empty() {
        check_read_range(request).map_err(|hr| fail(request, hr, "reading the plain source"))?;
        read_into(request, out).map_err(|hr| fail(request, hr, "reading the plain source"))?;
    }
    Ok(size)
}

/// Windows refuses reads for want of memory with these codes (act-mandy
/// f02ca7f2c, VODKA #4657): 8, 14, 1450 to 1453 and 1455.
fn short_of_memory(error: &std::io::Error) -> bool {
    error.raw_os_error().is_some_and(|code| {
        [8, 14, 1450, 1451, 1452, 1453, 1455].contains(&code)
    })
}

/// `LARP_DSTORAGE_PRESSURE_RETRY` (on unless `0` or `off`): a file read that
/// fails with 1450 sheds the decoded-result store's queued writer entries
/// once (at most 256 MiB of pending decoded bytes, [`store::release_queued`])
/// and resumes the unread suffix once; a second failure, EOF or any other
/// error propagates exactly as before. Off passes no release, which disables
/// the 1450 arm entirely, so the old single-pass loop is restored verbatim.
/// The same switch guards the store's startup header read (see `store`), so
/// a transient read error there fails the store open instead of truncating
/// both store files. Failure-path only: the success path is unchanged.
fn pressure_retry() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_DSTORAGE_PRESSURE_RETRY"))
}

/// Reads exactly `out.len()` bytes at `offset`, resuming at the first unread
/// byte after a one-shot `release`. `Err` carries the bytes read before the
/// failure and the `HRESULT` the old loop would have returned for it.
fn read_exact_with<F, R>(
    out: &mut [u8],
    offset: u64,
    mut read: F,
    mut release: Option<R>,
) -> Result<(), (usize, HRESULT)>
where
    F: FnMut(&mut [u8], u64) -> std::io::Result<usize>,
    R: FnOnce(),
{
    let mut done = 0;
    loop {
        if done == out.len() {
            return Ok(());
        }
        match read(&mut out[done..], offset + done as u64) {
            Ok(0) => return Err((done, END_OF_FILE)),
            Ok(n) => done += n,
            Err(error) if short_of_memory(&error) && release.is_some() => {
                // Cold arm: reached only on a memory refusal, at most once.
                release.take().unwrap()();
            }
            Err(error) => return Err((done, from_win32(&error))),
        }
    }
}

/// Smallest chunk the 1450 read split shrinks to, and the bounded backoff at
/// or below it (260 ms of sleeps, 500 ms cumulative retry deadline).
const MIN_READ_CHUNK: usize = 64 << 10;
const SPLIT_RETRY_BACKOFFS: [std::time::Duration; 3] = [
    std::time::Duration::from_millis(10),
    std::time::Duration::from_millis(50),
    std::time::Duration::from_millis(200),
];
const SPLIT_RETRY_DEADLINE: std::time::Duration = std::time::Duration::from_millis(500);

/// `LARP_DSTORAGE_SPLIT_RETRY` (default on; `0`/`off`/`false`/`no` restores
/// the old single-pass/one-release path): a file read that fails with
/// `ERROR_NO_SYSTEM_RESOURCES` (1450) first sheds queued decoded store
/// entries when [`pressure_retry`] is on, then reads above [`MIN_READ_CHUNK`]
/// halve their chunk limit and resume at the first unread byte, while chunks
/// at or below it retry with bounded backoff under a 500 ms deadline. From
/// larpcity/larp #255 (40614d5e, GPL-3.0-or-later), adapted to this tree's
/// one-shot store release.
fn split_retry_from(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn split_retry() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = split_retry_from(std::env::var("LARP_DSTORAGE_SPLIT_RETRY").ok().as_deref());
        tracing::info!(
            "dstorage: {} (LARP_DSTORAGE_SPLIT_RETRY=0 turns off the 1450 read split and bounded backoff)",
            if on {
                "a 1450 read above 64 KiB halves its chunk and at or below it retries with bounded backoff: on by default"
            } else {
                "1450 read split/backoff off"
            }
        );
        on
    })
}

#[allow(clippy::too_many_arguments)]
fn read_whole_with<F, R, W, N>(
    out: &mut [u8],
    offset: u64,
    mut read: F,
    mut release: Option<R>,
    mut wait: W,
    mut now: N,
) -> Result<(), (usize, HRESULT)>
where
    F: FnMut(&mut [u8], u64) -> std::io::Result<usize>,
    R: FnOnce(),
    W: FnMut(std::time::Duration),
    N: FnMut() -> std::time::Instant,
{
    let mut done = 0usize;
    let mut chunk_cap = out.len();
    let mut backoffs = SPLIT_RETRY_BACKOFFS.into_iter();
    let mut retry_spent = std::time::Duration::ZERO;
    let mut in_retry = false;
    let mut splits = 0u32;
    let mut retries = 0u32;
    while done < out.len() {
        let Some(at) = u64::try_from(done).ok().and_then(|n| offset.checked_add(n)) else {
            return Err((done, END_OF_FILE));
        };
        let want = (out.len() - done).min(chunk_cap);
        let attempt_start = in_retry.then(&mut now);
        match read(&mut out[done..done + want], at) {
            Ok(0) => return Err((done, END_OF_FILE)),
            Ok(n) => {
                if n > want {
                    return Err((done, E_FAIL));
                }
                done += n;
                in_retry = false;
            }
            Err(error) => {
                if !short_of_memory(&error) {
                    return Err((done, from_win32(&error)));
                }
                if let Some(start) = attempt_start {
                    retry_spent = retry_spent.saturating_add(now().saturating_duration_since(start));
                }
                if retry_spent >= SPLIT_RETRY_DEADLINE {
                    return Err((done, from_win32(&error)));
                }
                if let Some(rel) = release.take() {
                    rel();
                }
                in_retry = true;
                if want > MIN_READ_CHUNK {
                    chunk_cap = (want / 2).max(MIN_READ_CHUNK);
                    splits += 1;
                    continue;
                }
                let Some(delay) = backoffs.next() else {
                    return Err((done, from_win32(&error)));
                };
                let remaining = SPLIT_RETRY_DEADLINE.saturating_sub(retry_spent);
                let sleep_for = delay.min(remaining);
                let sleep_start = now();
                wait(sleep_for);
                let waited = now().saturating_duration_since(sleep_start).max(sleep_for);
                retry_spent = retry_spent.saturating_add(waited);
                retries += 1;
            }
        }
    }
    if splits > 0 || retries > 0 {
        tracing::debug!(
            offset,
            size_bytes = out.len(),
            chunk_bytes = chunk_cap,
            splits,
            retries,
            "dstorage: recovered file read after ERROR_NO_SYSTEM_RESOURCES"
        );
    }
    Ok(())
}

fn read_from(request: &Request, out: &mut [u8]) -> Result<(), HRESULT> {
    if request.options & MEMORY_SOURCE != 0 {
        // SAFETY: the title's source holds `out.len()` bytes until completion.
        out.copy_from_slice(unsafe { std::slice::from_raw_parts(request.source.cast(), out.len()) });
        return Ok(());
    }
    // SAFETY: a file object we created; `QueuedRequest` holds a reference on
    // it until the request finishes.
    let state = &unsafe { &*request.source.cast::<Instance<File>>() }.state;
    let reader = state.reader();
    let file = reader.as_ref().unwrap_or(&state.file);
    let read = if split_retry() {
        read_whole_with(
            out,
            request.offset,
            |buf, at| file.seek_read(buf, at),
            pressure_retry().then_some(release_caches),
            std::thread::sleep,
            std::time::Instant::now,
        )
    } else if pressure_retry() {
        read_exact_with(out, request.offset, |buf, at| file.seek_read(buf, at), Some(release_caches))
    } else {
        read_exact_with(out, request.offset, |buf, at| file.seek_read(buf, at), None::<fn()>)
    }
    .map_err(|(_, error)| error);
    if let Some(reader) = reader {
        let pool = reader_pool_index(low_io_priority_enabled(), READ_FOREGROUND.get());
        state.readers.lock().unwrap_or_else(|e| e.into_inner())[pool].push(reader);
    }
    read
}

/// Runs `fill` on the destination's first `len` bytes; `fill` returns how
/// many it produced. GPU-visible destinations are host memory like the
/// rest (GPU address = CPU address), so the address is written in place.
/// `into` is where the destination lies, asked at the request's enqueue
/// ([`Command::Read`]). One inside a mip handle's transient buffer
/// (`larp_gpu::mips::read_into`) is the layer's own memory: written
/// there, with nothing announced. One that is a handle, or that runs past
/// such a buffer, is no memory to write: the request fails.
fn into_destination(
    request: &Request,
    into: Option<&Destination>,
    len: usize,
    fill: impl FnOnce(&mut [u8]) -> Result<usize, HRESULT>,
) -> Result<(), HRESULT> {
    let _zone = larp_tracy::zone!("dstorage: into the destination");
    match into {
        Some(Destination::Title) => {}
        Some(Destination::Buffer(_)) => {
            // SAFETY: the buffer holds the request's `destination_size`
            // bytes, at least `len`, and the request's hold keeps them until
            // it has run.
            // `LARP_MIPS_READ_POOL`: the buffer's bytes are not zeroed when it is
            // made (a pooled one holds an earlier read's), and its detiling
            // reads every byte, so a pooled buffer is written whole: what the
            // request does not bring is zeros.
            if larp_gpu::mips::read_pool() {
                let whole = request.destination_size as usize;
                // SAFETY: as above, for the whole destination.
                let out = unsafe { std::slice::from_raw_parts_mut(request.destination.cast::<u8>(), whole.max(len)) };
                let written = fill(&mut out[..len])?;
                zero_rest(out, written);
                return Ok(());
            }
            let out = unsafe { std::slice::from_raw_parts_mut(request.destination.cast::<u8>(), len) };
            return fill(out).map(drop);
        }
        // (None: a page destination, which `execute` fails before.)
        Some(Destination::Refused) | None => return Err(E_INVALIDARG),
    }
    // Opens the guarded blocks. `fill` writes from user mode (a file read is
    // read beside first, see `execute`), so a block guarded again meanwhile
    // faults into the guard instead of failing the write.
    larp_gpu::kernel_write_begins(request.destination as usize, len);
    // SAFETY: the title's destination holds `destination_size` bytes, at
    // least `len`, and nothing else writes it until completion.
    let out = unsafe { std::slice::from_raw_parts_mut(request.destination.cast::<u8>(), len) };
    let done = fill(out);
    // The GPU side is told the bytes changed once they are in: `fill` reads
    // the file and decodes, and told before it a submission or a texture
    // drain that began meanwhile took the destination half written, with
    // nothing to tell it again. (After a failure too: part may be written.)
    larp_gpu::kernel_wrote(request.destination as usize, len);
    done.map(drop)
}

/// Zeroes `out` from `written` on (nothing when the bytes written fill it).
fn zero_rest(out: &mut [u8], written: usize) {
    if let Some(rest) = out.get_mut(written..) {
        rest.fill(0);
    }
}

/// Slots by the 2020 order, which the argument shapes at
/// the title's call sites match (0x18, 0x20, 0x30 and 0x40 are called).
/// Spare slots follow, as on the factory: a method a newer interface adds
/// logs its offset instead of jumping into whatever lies past the table.
static QUEUE_VTABLE: Methods<16> = Methods([
    missing::<0> as *const (),
    add_ref_instance::<Queue> as *const (),
    release::<Queue> as *const (),
    enqueue_request as *const (), // 0x18
    enqueue_status as *const (),  // 0x20
    missing::<5> as *const (),    // 0x28 (2020: fence signal)
    submit as *const (),          // 0x30
    missing::<7> as *const (),    // 0x38 (2020: cancel by tag)
    close as *const (),           // 0x40
    missing::<9> as *const (),    // 0x48 (2020: error event)
    missing::<10> as *const (),   // 0x50 (2020: error record)
    missing::<11> as *const (),   // 0x58 (2020: queue info)
    missing::<12> as *const (),
    missing::<13> as *const (),
    missing::<14> as *const (),
    missing::<15> as *const (),
]);

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "dstorage",
        dlls: &["xcrdapi.dll"],
        exports: vec![hle_export!(DStorageGetFactory)],
    }
}

#[cfg(test)]
mod queue_tests {
    /// A mip buffer's destination is written whole: what the request does
    /// not bring is zeros, whatever the buffer held before.
    #[test]
    fn the_rest_of_a_buffer_destination_is_zeroed() {
        let mut out = [0xA5u8; 16];
        super::zero_rest(&mut out, 10);
        assert_eq!(out[..10], [0xA5; 10]);
        assert_eq!(out[10..], [0; 6]);
        let mut full = [0xA5u8; 4];
        super::zero_rest(&mut full, 4);
        assert_eq!(full, [0xA5; 4]);
        super::zero_rest(&mut full, 9);
        assert_eq!(full, [0xA5; 4]);
    }

    #[test]
    fn io_priority_settings_and_foreground_classification() {
        use super::{
            Destination, enabled, low_io_priority_enabled_from, read_is_foreground, reader_pool_index,
        };
        // Default-on parser (LARP_DSTORAGE_MIP_NORMAL_PRIO): unset/truthy is on.
        for on in [None, Some("1"), Some("on"), Some(" yes ")] {
            assert!(enabled(on), "{on:?}");
        }
        for off in [Some(""), Some("0"), Some("off"), Some(" OFF "), Some("false"), Some(" no ")] {
            assert!(!enabled(off), "{off:?}");
        }
        // LARP_DSTORAGE_LOW_IO_PRIO is off unless explicitly set; Wine keeps normal handles.
        assert!(!low_io_priority_enabled_from(None, false));
        assert!(!low_io_priority_enabled_from(Some("0"), false));
        assert!(!low_io_priority_enabled_from(Some(""), false));
        assert!(!low_io_priority_enabled_from(Some("false"), false));
        assert!(!low_io_priority_enabled_from(Some("1"), true));
        assert!(low_io_priority_enabled_from(Some("1"), false));
        assert!(low_io_priority_enabled_from(Some(" ON "), false));
        // Mip (transient buffer) when mip_normal is on, and High/Realtime lane reads always.
        assert!(!read_is_foreground(true, 1, None));
        assert!(!read_is_foreground(true, 0, Some(&Destination::Title)));
        assert!(read_is_foreground(true, 2, None));
        assert!(read_is_foreground(true, 3, Some(&Destination::Title)));
        assert!(read_is_foreground(false, 3, None));
        assert!(!read_is_foreground(false, 1, None));
        // Split: pool 0 bulk (low), pool 1 foreground (normal); off: one pool.
        assert_eq!(reader_pool_index(false, false), 0);
        assert_eq!(reader_pool_index(false, true), 0);
        assert_eq!(reader_pool_index(true, false), 0);
        assert_eq!(reader_pool_index(true, true), 1);
    }

    enum FakeStep {
        Fill(&'static [u8]),
        Fail(i32),
        Eof,
    }

    /// Runs `read_exact_with` at offset 100 over a four-byte buffer against
    /// scripted reads, recording every read offset and release in order.
    fn run_fake(steps: Vec<FakeStep>, with_release: bool) -> (Result<(), (usize, HRESULT)>, Vec<String>, [u8; 4]) {
        use std::cell::RefCell;
        use std::rc::Rc;
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut steps: VecDeque<FakeStep> = steps.into();
        let read_events = events.clone();
        let read = move |buf: &mut [u8], at: u64| {
            read_events.borrow_mut().push(format!("read@{at}"));
            match steps.pop_front().unwrap() {
                FakeStep::Fill(bytes) => {
                    buf[..bytes.len()].copy_from_slice(bytes);
                    Ok(bytes.len())
                }
                FakeStep::Fail(code) => Err(std::io::Error::from_raw_os_error(code)),
                FakeStep::Eof => Ok(0),
            }
        };
        let release_events = events.clone();
        let release = move || release_events.borrow_mut().push("release".to_string());
        let mut out = [0u8; 4];
        let result = read_exact_with(&mut out, 100, read, with_release.then_some(release));
        let events = events.borrow().clone();
        (result, events, out)
    }

    #[test]
    fn a_1450_read_resumes_the_unread_suffix_after_one_release() {
        let (result, events, out) = run_fake(
            vec![FakeStep::Fill(&[1, 2]), FakeStep::Fail(1450), FakeStep::Fill(&[3, 4])],
            true,
        );
        assert_eq!(result, Ok(()));
        assert_eq!(out, [1, 2, 3, 4]);
        assert_eq!(events, ["read@100", "read@102", "release", "read@102"]);
    }

    #[test]
    fn only_a_first_1450_releases_and_retries() {
        // A non-1450 first error passes through with no release and no retry.
        let (result, events, _) = run_fake(vec![FakeStep::Fail(5)], true);
        assert_eq!(result, Err((0, 0x8007_0005_u32 as i32)));
        assert_eq!(events, ["read@100"]);
        // 1450 twice: one release, the second 1450 propagates with progress.
        let (result, events, _) = run_fake(
            vec![FakeStep::Fill(&[9]), FakeStep::Fail(1450), FakeStep::Fail(1450)],
            true,
        );
        assert_eq!(result, Err((1, 0x8007_05aa_u32 as i32)));
        assert_eq!(events, ["read@100", "read@101", "release", "read@101"]);
        // 1450 then another error: that error passes through after one release.
        let (result, events, _) = run_fake(vec![FakeStep::Fail(1450), FakeStep::Fail(5)], true);
        assert_eq!(result, Err((0, 0x8007_0005_u32 as i32)));
        assert_eq!(events, ["read@100", "release", "read@100"]);
        // 1450 then EOF: EOF propagates after one release.
        let (result, events, _) = run_fake(vec![FakeStep::Fail(1450), FakeStep::Eof], true);
        assert_eq!(result, Err((0, END_OF_FILE)));
        assert_eq!(events, ["read@100", "release", "read@100"]);
        // Switch off (no release armed): 1450 propagates at once, no retry.
        let (result, events, _) = run_fake(vec![FakeStep::Fail(1450)], false);
        assert_eq!(result, Err((0, 0x8007_05aa_u32 as i32)));
        assert_eq!(events, ["read@100"]);
    }

    #[test]
    fn a_file_range_past_the_end_does_not_fit() {
        assert!(range_fits(1, 4, 5));
        assert!(!range_fits(2, u32::MAX, 5));
        assert!(!range_fits(u64::MAX, 1, u64::MAX));
    }

    const RETRY_1450: i32 = 1450;
    const RETRY_HR: HRESULT = 0x8007_05aa_u32 as i32;

    fn pattern(at: u64) -> u8 {
        (at.wrapping_mul(31) ^ (at >> 8)) as u8
    }

    #[test]
    fn a_1450_read_splits_large_chunks_and_preserves_every_byte() {
        use std::cell::{Cell, RefCell};
        let mut out = vec![0u8; 512 << 10];
        let calls = RefCell::new(Vec::new());
        let waits = RefCell::new(Vec::new());
        let clock = Cell::new(std::time::Instant::now());
        let result = read_whole_with(
            &mut out,
            0x10_0000,
            |buf, at| {
                calls.borrow_mut().push((at, buf.len()));
                if buf.len() > (128 << 10) {
                    return Err(std::io::Error::from_raw_os_error(RETRY_1450));
                }
                for (i, b) in buf.iter_mut().enumerate() {
                    *b = pattern(at + i as u64);
                }
                Ok(buf.len())
            },
            None::<fn()>,
            |d| {
                waits.borrow_mut().push(d);
                clock.set(clock.get() + d);
            },
            || clock.get(),
        );
        assert_eq!(result, Ok(()));
        assert!(waits.borrow().is_empty());
        assert_eq!(
            *calls.borrow(),
            vec![
                (0x10_0000, 512 << 10),
                (0x10_0000, 256 << 10),
                (0x10_0000, 128 << 10),
                (0x12_0000, 128 << 10),
                (0x14_0000, 128 << 10),
                (0x16_0000, 128 << 10),
            ]
        );
        assert!(out.iter().enumerate().all(|(i, &b)| b == pattern(0x10_0000 + i as u64)));
    }

    #[test]
    fn a_small_1450_read_backs_off_bounded_and_releases_once() {
        use std::cell::{Cell, RefCell};
        let mut out = [0u8; 4];
        let waits = RefCell::new(Vec::new());
        let releases = Cell::new(0);
        let clock = Cell::new(std::time::Instant::now());
        let steps = RefCell::new(VecDeque::from([
            FakeStep::Fill(&[1, 2]),
            FakeStep::Fail(RETRY_1450),
            FakeStep::Fail(RETRY_1450),
            FakeStep::Fill(&[3, 4]),
        ]));
        let result = read_whole_with(
            &mut out,
            100,
            |buf, _at| match steps.borrow_mut().pop_front().unwrap() {
                FakeStep::Fill(bytes) => {
                    buf[..bytes.len()].copy_from_slice(bytes);
                    Ok(bytes.len())
                }
                FakeStep::Fail(code) => Err(std::io::Error::from_raw_os_error(code)),
                FakeStep::Eof => Ok(0),
            },
            Some(|| releases.set(releases.get() + 1)),
            |d| {
                waits.borrow_mut().push(d);
                clock.set(clock.get() + d);
            },
            || clock.get(),
        );
        assert_eq!(result, Ok(()));
        assert_eq!(out, [1, 2, 3, 4]);
        assert_eq!(releases.get(), 1);
        assert_eq!(
            *waits.borrow(),
            vec![std::time::Duration::from_millis(10), std::time::Duration::from_millis(50)]
        );
    }

    #[test]
    fn a_persistent_1450_read_exhausts_backoff_and_fails_closed() {
        use std::cell::Cell;
        let mut out = [0u8; 128];
        let clock = Cell::new(std::time::Instant::now());
        let mut sleeps = 0usize;
        let result = read_whole_with(
            &mut out,
            0,
            |_, _| Err(std::io::Error::from_raw_os_error(RETRY_1450)),
            None::<fn()>,
            |d| {
                sleeps += 1;
                clock.set(clock.get() + d);
            },
            || clock.get(),
        );
        assert_eq!(result, Err((0, RETRY_HR)));
        // 128 bytes is above one 64 KiB chunk? No: below, so three sleeps.
        assert_eq!(sleeps, 3);
        // Non-1450 and EOF still fail immediately with no retry.
        let mut sleeps = 0usize;
        let result = read_whole_with(
            &mut out,
            0,
            |_, _| Err(std::io::Error::from_raw_os_error(5)),
            None::<fn()>,
            |_| sleeps += 1,
            std::time::Instant::now,
        );
        assert_eq!(result, Err((0, 0x8007_0005_u32 as i32)));
        assert_eq!(sleeps, 0);
        let result = read_whole_with(
            &mut out,
            0,
            |_, _| Ok(0),
            None::<fn()>,
            |_| sleeps += 1,
            std::time::Instant::now,
        );
        assert_eq!(result, Err((0, END_OF_FILE)));
        assert_eq!(sleeps, 0);
    }

    #[test]
    fn a_read_refused_for_memory_is_retried_after_release() {
        let error = std::io::Error::from_raw_os_error;
        assert!([8, 14, 1450, 1451, 1452, 1453, 1455].into_iter().all(|code| short_of_memory(&error(code))));
        assert!([2, 5, 38, 1454].into_iter().all(|code| !short_of_memory(&error(code))));
        use std::cell::{Cell, RefCell};
        let mut out = [0u8; 4];
        let waits = RefCell::new(Vec::new());
        let releases = Cell::new(0);
        let clock = Cell::new(std::time::Instant::now());
        let steps = RefCell::new(VecDeque::from([
            FakeStep::Fail(1455),
            FakeStep::Fail(8),
            FakeStep::Fill(b"wxyz"),
        ]));
        let result = read_whole_with(
            &mut out,
            100,
            |buf, _| match steps.borrow_mut().pop_front().unwrap() {
                FakeStep::Fill(bytes) => {
                    buf[..bytes.len()].copy_from_slice(bytes);
                    Ok(bytes.len())
                }
                FakeStep::Fail(code) => Err(std::io::Error::from_raw_os_error(code)),
                FakeStep::Eof => Ok(0),
            },
            Some(|| releases.set(releases.get() + 1)),
            |d| {
                waits.borrow_mut().push(d);
                clock.set(clock.get() + d);
            },
            || clock.get(),
        );
        assert_eq!(result, Ok(()));
        assert_eq!(&out, b"wxyz");
        assert_eq!(releases.get(), 1);
        assert_eq!(
            *waits.borrow(),
            vec![std::time::Duration::from_millis(10), std::time::Duration::from_millis(50)]
        );
    }

    #[test]
    fn split_retry_is_on_by_default_and_switchable() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes"), Some("junk")] {
            assert!(split_retry_from(on), "{on:?} is on");
        }
        for off in [Some("0"), Some(" off "), Some("OFF"), Some("false"), Some("no"), Some("No")] {
            assert!(!split_retry_from(off), "{off:?} is off");
        }
    }

    #[test]
    fn direct_mip_is_on_by_default_and_switchable() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes"), Some("junk")] {
            assert!(direct_mip_from(on), "{on:?} is on");
        }
        for off in [Some("0"), Some(" off "), Some("OFF"), Some("false"), Some("no"), Some("No")] {
            assert!(!direct_mip_from(off), "{off:?} is off");
        }
    }

    #[test]
    fn plain_copy_reads_directly_only_for_file_sources_into_a_buffer() {
        assert!(direct_plain_copy(0, true, true));
        assert!(!direct_plain_copy(MEMORY_SOURCE, true, true));
        assert!(!direct_plain_copy(0, false, true), "title and guarded destinations keep the old path");
        assert!(!direct_plain_copy(0, true, false), "switch off restores the old path");
    }

    #[test]
    fn direct_plain_fill_writes_the_file_bytes_to_a_buffer_destination() {
        let path = std::env::temp_dir().join(format!("larp-dstorage-direct-mip-{}", std::process::id()));
        let bytes: Vec<u8> = (0..64u8).map(|b| b.wrapping_mul(5).wrapping_add(3)).collect();
        std::fs::write(&path, &bytes).unwrap();
        let file = open_file_for_test(&path);
        let req = Request {
            options: 0, destination: std::ptr::null_mut(), _page_offset: 0, destination_size: 16,
            source: file.cast(), offset: 8, source_size: 16, intermediate_size: 0, tag: 0,
            name: std::ptr::null(),
        };
        let mut out = [0xAAu8; 16];
        assert_eq!(fill_direct_plain(&req, 16, &mut out), Ok(16));
        assert_eq!(out[..], bytes[8..24]);
        // `LARP_DSTORAGE_READ_RANGE` still refuses a range past the file end
        // before reading or writing any bytes.
        let past = Request { offset: 60, ..req };
        let mut untouched = [0xBBu8; 16];
        assert_eq!(fill_direct_plain(&past, 16, &mut untouched), Err(END_OF_FILE));
        assert_eq!(untouched, [0xBBu8; 16]);
        let mut empty = [];
        assert_eq!(fill_direct_plain(&past, 0, &mut empty), Ok(0));
        assert_eq!(release::<File>(file), 0);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn title_plain_copy_path_reads_beside_and_writes_the_destination() {
        let path = std::env::temp_dir().join(format!("larp-dstorage-title-plain-{}", std::process::id()));
        let bytes: Vec<u8> = (0..64u8).map(|b| b.wrapping_mul(7).wrapping_add(1)).collect();
        std::fs::write(&path, &bytes).unwrap();
        let file = open_file_for_test(&path);
        let mut out = [0u8; 32];
        let req = Request {
            options: 0, destination: out.as_mut_ptr().cast(), _page_offset: 0, destination_size: 32,
            source: file.cast(), offset: 16, source_size: 32, intermediate_size: 0, tag: 0,
            name: std::ptr::null(),
        };
        assert!(matches!(execute(&req, Some(&Destination::Title)), Ok(Served::Plain)));
        assert_eq!(out[..], bytes[16..48]);
        // A title destination keeps the old range guard and leaves the
        // destination untouched when the range is past the end.
        let mut untouched = [0xCCu8; 32];
        let past = Request { offset: 48, destination: untouched.as_mut_ptr().cast(), ..req };
        assert!(matches!(execute(&past, Some(&Destination::Title)), Err(e) if e == END_OF_FILE));
        assert_eq!(untouched, [0xCCu8; 32]);
        assert_eq!(release::<File>(file), 0);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_staging_size_past_u64_clamps() {
        assert_eq!(staging_mb(" 100 ", true), Some(100));
        assert_eq!(staging_mb("15", true), Some(16));
        assert_eq!(staging_mb("18446744073709551616", true), Some(512));
        assert_eq!(staging_mb("18446744073709551616", false), None);
        assert_eq!(staging_mb("-5", true), None);
    }

    fn compressed_zlib(decoded_len: usize) -> Vec<u8> {
        let plain = vec![0x33u8; decoded_len];
        let mut buffer = vec![0u8; zlib_rs::compress_bound(plain.len())];
        let (packed, status) =
            zlib_rs::compress_slice(&mut buffer, &plain, zlib_rs::DeflateConfig::new(6));
        assert_eq!(status, zlib_rs::ReturnCode::Ok);
        packed.to_vec()
    }

    #[test]
    fn inflate_distinguishes_overflow_from_a_missing_checksum() {
        // Upstream regression shape (VODKA PR 2947): 334,052 decoded bytes
        // for a 327,680-byte destination read the same as an exact fit
        // missing its checksum. Only decode past the destination proves
        // the first; the second stays incomplete.
        let data = compressed_zlib(334_052);
        let no_checksum = &data[..data.len() - 4];
        for (input, size, reason) in [
            (&data[..], 327_680, OUTPUT_TOO_LARGE),
            (&data[..], 334_051, OUTPUT_TOO_LARGE),
            (&data[..], 0, OUTPUT_TOO_LARGE),
            (no_checksum, 334_052, INCOMPLETE_ZLIB_STREAM),
            (&data[..2], 334_052, INCOMPLETE_ZLIB_STREAM),
        ] {
            let mut out = vec![0u8; size];
            assert_eq!(inflate_into_classified(input, &mut out, true), Err(reason));
        }
        let mut exact = vec![0u8; 334_052];
        assert_eq!(inflate_into_classified(&data, &mut exact, true), Ok(334_052));
        assert!(exact.iter().all(|&b| b == 0x33));
    }

    #[test]
    fn proven_overflow_stands_when_the_checksum_is_missing() {
        // The extra decoded byte is produced before the trailer is ever
        // needed, so a stream cut at the trailer still proves overflow
        // instead of looking truncated.
        let data = compressed_zlib(65_537);
        let no_checksum = &data[..data.len() - 4];
        let mut out = vec![0u8; 65_536];
        assert_eq!(
            inflate_into_classified(no_checksum, &mut out, true),
            Err(OUTPUT_TOO_LARGE)
        );
    }

    #[test]
    fn the_old_ambiguous_message_stands_with_the_switch_off() {
        let data = compressed_zlib(334_052);
        let no_checksum = &data[..data.len() - 4];
        for (input, size) in [(&data[..], 327_680), (no_checksum, 334_052)] {
            let mut out = vec![0u8; size];
            assert_eq!(
                inflate_into_classified(input, &mut out, false),
                Err(AMBIGUOUS_ZLIB_STREAM)
            );
        }
    }

    use super::*;

    #[test]
    fn worker_priority_is_normal_unless_asked_otherwise() {
        use windows_sys::Win32::System::Threading::{THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL};
        assert_eq!(worker_priority(true), THREAD_PRIORITY_NORMAL);
        assert_eq!(worker_priority(false), THREAD_PRIORITY_BELOW_NORMAL);
    }

    /// The queue's table has spare slots past the 2020 ones, each its own
    /// logging stub, so a newer method never jumps past the table.
    #[test]
    fn the_queue_table_has_room_after_its_last_method() {
        let table = &QUEUE_VTABLE.0;
        assert!(table.len() >= 16, "{} slots", table.len());
        let spares = &table[12..];
        // Fat LTO folds identical logging stubs into one: the label in the
        // warning may name a representative slot, but every spare must still
        // be callable so a newer method never jumps past the table.
        assert!(spares.iter().all(|f| !f.is_null()));
    }

    #[test]
    fn the_staging_gate_charges_plain_files_and_the_overlapping_decode_buffers() {
        let base = Request {
            options: 0, destination: std::ptr::null_mut(), _page_offset: 0, destination_size: 64 << 20,
            source: std::ptr::null(), offset: 0, source_size: 8 << 20, intermediate_size: 24 << 20,
            tag: 0, name: std::ptr::null(),
        };
        let size = |options| staging_bytes(&Request { options, ..base });
        assert_eq!(size(0) * 4, STAGING);
        assert_eq!(size(MEMORY_SOURCE), 0);
        assert_eq!(size(ZLIB), 8 << 20);
        assert_eq!(size(ZLIB | 2), STAGING);
        assert_eq!(size(MEMORY_SOURCE | ZLIB | 2), 24 << 20);
    }

    #[test]
    fn oversized_two_stage_inflates_share_staging_even_for_borrowed_sources() {
        let request = Request { intermediate_size: 12 << 20, ..test_req(1 << 20, ZLIB | 2) };
        assert_eq!(staging_bytes(&request), 13 << 20);
        assert_eq!(staging_bytes(&Request { options: ZLIB, ..request }), 1 << 20);
        assert_eq!(staging_bytes(&Request { options: 2, ..request }), 1 << 20);
        let borrowed = Request { options: request.options | MEMORY_SOURCE, ..request };
        assert_eq!(staging_bytes(&borrowed), 12 << 20);
        let mut lanes = test_lanes(8 << 20);
        lanes.lanes.insert(1, Lane::new(0, 8));
        for req in [borrowed, request] {
            lanes.lanes.get_mut(&1).unwrap().unsubmitted.push(Command::Read(QueuedRequest::new(req), None));
        }
        lanes.submit(1);
        let first = lanes.start().unwrap();
        assert_eq!(first.staging, 12 << 20);
        assert!(lanes.start().is_none());
        lanes.finish(&first, Err(E_OUTOFMEMORY));
        let next = lanes.start().unwrap();
        assert_eq!(next.staging, 13 << 20);
        lanes.finish(&next, Ok(()));
        assert_eq!(lanes.staged, 0);
    }

    #[test]
    fn inflate_reclaim_defaults_on_and_turns_off_only_explicitly() {
        for off in ["0", "off", " OFF ", "false", "no", "No"] {
            assert!(!inflate_reclaim_from(Some(off)), "{off:?} stays off");
        }
        for on in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes"), Some("junk")] {
            assert!(inflate_reclaim_from(on), "{on:?} is on");
        }
    }

    #[test]
    fn decode_allocation_reclaims_once_and_preserves_live_source() {
        for succeed in [true, false] {
            let mut source = vec![42u8; 16];
            let before = source.clone();
            let mut attempts = 0;
            let mut releases = 0;
            let result = zeroed_recovering(
                4096,
                |v, extra| {
                    attempts += 1;
                    v.try_reserve_exact(if succeed && attempts == 2 { extra } else { usize::MAX })
                },
                || releases += 1,
            );
            assert_eq!(result.is_ok(), succeed);
            assert_eq!((attempts, releases), (2, 1));
            assert_eq!(source, before);
            if let Ok(buffer) = result {
                assert_eq!(buffer.len(), 4096);
                assert!(buffer.iter().all(|&b| b == 0));
            }
            source.fill(7);
        }
    }

    fn queue_for_test() -> *mut Instance<Queue> {
        let desc = QueueDesc { source_type: 0, capacity: 8, priority: 0, name: std::ptr::null(), unknown: 1 };
        let mut raw = std::ptr::null_mut();
        assert_eq!(create_queue(std::ptr::null(), &desc, std::ptr::null(), &mut raw), S_OK);
        raw.cast()
    }

    #[test]
    fn cancelling_a_queue_leaves_an_overlapping_running_read_protected() {
        let (a, b) = (queue_for_test(), queue_for_test());
        let mut bytes = [0u8; 96];
        let source = [1u8; 32];
        let at = bytes.as_ptr() as usize;
        let r = Request {
            options: MEMORY_SOURCE, destination: bytes.as_mut_ptr().cast(), _page_offset: 0, destination_size: 32,
            source: source.as_ptr().cast(), offset: 0, source_size: 32, intermediate_size: 0, tag: 0, name: std::ptr::null(),
        };
        enqueue_request(a, &r);
        enqueue_request(b, &r);
        enqueue_request(b, &Request { destination: bytes[64..].as_mut_ptr().cast(), ..r });
        assert!(destination_in_flight(at + 64, 32));

        let scheduler = scheduler().unwrap();
        let job = {
            let mut lanes = scheduler.lock();
            // SAFETY: the test holds its newly created queue until `release`.
            let id = unsafe { (*a).state.id };
            lanes.submit(id);
            assert!(lanes.destinations.meets(at, 32));
            let job = lanes.start().expect("the submitted read");
            assert_eq!(job.lane, id);
            job
        };
        close(b);
        assert!(!destination_in_flight(at + 64, 32));
        assert!(destination_in_flight(at + 31, 1));
        scheduler.lock().finish(&job, Err(E_INVALIDARG));
        assert!(!destination_in_flight(at, 32));
        release(a);
        release(b);
    }

    #[test]
    fn dstorage_workers_are_capped_by_installed_memory() {
        assert_eq!(dstorage_workers_for(Some(15), 16), 4);
        assert_eq!(dstorage_workers_for(Some(16), 16), 4);
        assert_eq!(dstorage_workers_for(Some(17), 16), 6);
        assert_eq!(dstorage_workers_for(Some(23), 16), 6);
        assert_eq!(dstorage_workers_for(Some(24), 16), 6);
        assert_eq!(dstorage_workers_for(Some(25), 16), 12);
        assert_eq!(dstorage_workers_for(Some(31), 24), 12);
        assert_eq!(dstorage_workers_for(Some(32), 16), 12);
        assert_eq!(dstorage_workers_for(Some(33), 32), 16);
        assert_eq!(dstorage_workers_for(Some(63), 32), 16);
        assert_eq!(dstorage_workers_for(Some(64), 32), 16);
        assert_eq!(dstorage_workers_for(Some(65), 32), 24);
        assert_eq!(dstorage_workers_for(Some(128), 32), 24);
        assert_eq!(dstorage_workers_for(None, 12), 8);
        assert_eq!(dstorage_workers_for(Some(32), 4), 4);
        assert_eq!(dstorage_workers_for(Some(16), 0), 1);
    }

    #[test]
    fn scheduler_is_none_when_no_worker_started() {
        // Pure construction: the started count is a field, so no spawn
        // failure needs staging; `available` is the decision `scheduler` makes.
        let with_workers = |started| {
            Box::leak(Box::new(Scheduler {
                lanes: Mutex::new(test_lanes(32 << 20)),
                work: Condvar::new(),
                finished: Condvar::new(),
                workers_started: AtomicUsize::new(started),
            }))
        };
        let none: &'static Scheduler = with_workers(0);
        assert!(available(none).is_none());
        let some: &'static Scheduler = with_workers(1);
        assert!(std::ptr::eq(
            available(some).expect("a worker started"),
            some
        ));
    }

    fn test_lanes(staging: u64) -> Lanes {
        Lanes {
            lanes: HashMap::new(),
            destinations: Default::default(),
            next_id: 0,
            next_seq: 0,
            staged: 0,
            staging,
            starved: false,
            blocked: None,
            clock: [0; PRIORITY_CLASSES],
            now: 0,
            lane_now: [0; PRIORITY_CLASSES],
        }
    }

    fn test_req(source_size: u32, options: u64) -> Request {
        Request {
            options,
            destination: std::ptr::null_mut(),
            _page_offset: 0,
            destination_size: source_size,
            source: std::ptr::null(),
            offset: 0,
            source_size,
            intermediate_size: 0,
            tag: 0,
            name: std::ptr::null(),
        }
    }

    fn push_read(lanes: &mut Lanes, id: u64, source_size: u32) {
        lanes
            .lanes
            .get_mut(&id)
            .unwrap()
            .unsubmitted
            .push(Command::Read(QueuedRequest::new(test_req(source_size, 0)), None));
        lanes.submit(id);
    }

    #[test]
    fn queue_priority_preserves_all_four_console_classes() {
        let classes = [-1, 0, 1, 2].map(|priority| Lane::new(priority, 8).class);
        assert_eq!(classes, [0, 1, 2, 3]);
        assert_eq!(Lane::new(i8::MIN, 8).class, 0);
        assert_eq!(Lane::new(i8::MAX, 8).class, 3);
    }

    #[test]
    fn fresh_classes_start_in_priority_order_and_the_weighted_clock_still_wins() {
        let mut lanes = test_lanes(32 << 20);
        for priority in -1..=2 {
            let id = (priority + 2) as u64;
            lanes.lanes.insert(id, Lane::new(priority, 8));
            push_read(&mut lanes, id, 1 << 20);
            push_read(&mut lanes, id, 1 << 20);
        }
        // The second real-time read owes one unit of service, so even an
        // untouched low lane goes first. Class cost still wins after the tie.
        for id in [4, 3, 2, 1, 4, 3, 2, 1] {
            let job = lanes.start_ordered(true).unwrap();
            assert_eq!(job.lane, id);
            lanes.finish(&job, Ok(()));
        }
        assert_eq!(lanes.staged, 0);
    }

    #[test]
    fn equal_clock_tiebreak_applies_to_fitting_bypasses_too() {
        let mut lanes = test_lanes(16 << 20);
        for (id, priority) in [(1, -1), (2, 0), (3, 1), (4, 2)] {
            lanes.lanes.insert(id, Lane::new(priority, 8));
        }
        push_read(&mut lanes, 1, 12 << 20);
        let old = lanes.start_ordered(true).unwrap();
        push_read(&mut lanes, 2, 2 << 20);
        push_read(&mut lanes, 3, 2 << 20);
        push_read(&mut lanes, 4, 8 << 20);
        let first = lanes.start_ordered(true).unwrap();
        assert_eq!(first.lane, 3);
        assert_eq!(lanes.blocked.unwrap().bypasses, 1);
        lanes.finish(&old, Ok(()));
        let unblocked = lanes.start_ordered(true).unwrap();
        assert_eq!(unblocked.lane, 4);
        lanes.finish(&first, Ok(()));
        lanes.finish(&unblocked, Ok(()));
        let last = lanes.start_ordered(true).unwrap();
        assert_eq!(last.lane, 2);
        lanes.finish(&last, Ok(()));
        assert_eq!(lanes.staged, 0);
    }

    #[test]
    fn realtime_lane_has_its_own_virtual_clock_after_high_starts() {
        let mut lanes = test_lanes(32 << 20);
        lanes.lanes.insert(1, Lane::new(1, 8));
        lanes.lanes.insert(2, Lane::new(1, 8));
        lanes.lanes.insert(3, Lane::new(2, 8));
        push_read(&mut lanes, 1, 1 << 20);
        push_read(&mut lanes, 2, 1 << 20);
        push_read(&mut lanes, 3, 1 << 20);

        // The first high-priority request ties at virtual time zero and starts
        // before real-time. Once high advances its class clock, real-time must
        // win before another high lane; a three-class clamp merged them.
        let high = lanes.start_ordered(false).expect("legacy high-priority request starts");
        assert_eq!(high.lane, 1);
        lanes.finish(&high, Ok(()));

        let realtime = lanes.start_ordered(false).expect("real-time request starts next");
        assert_eq!(realtime.lane, 3);
        lanes.finish(&realtime, Ok(()));
    }

    #[test]
    fn start_bypasses_head_of_line_blocking_across_lanes_and_allows_first_large_request() {
        let mut lanes = test_lanes(16 << 20);
        lanes.lanes.insert(1, Lane::new(1, 8));
        lanes.lanes.insert(2, Lane::new(0, 8));

        // First large request (> staging) is still allowed when staged == 0.
        push_read(&mut lanes, 1, 20 << 20);
        let mut large = lanes.start().expect("first large request allowed");
        assert_eq!(large.lane, 1);
        assert_eq!(lanes.staged, 20 << 20);
        lanes.release_staging(&mut large);
        assert_eq!(lanes.staged, 0);
        assert_eq!(large.staging, 0);
        lanes.finish(&large, Ok(()));
        assert_eq!(lanes.staged, 0);

        // Hold 10 MiB in flight; high-priority lane 1 wants 12 MiB (doesn't fit),
        // normal-priority lane 2 wants 4 MiB (fits) -> lane 2 starts instead of HoL blocking.
        push_read(&mut lanes, 2, 10 << 20);
        let hold = lanes.start().expect("10 MiB request fits");
        assert_eq!(lanes.staged, 10 << 20);

        push_read(&mut lanes, 1, 12 << 20);
        push_read(&mut lanes, 2, 4 << 20);

        let small = lanes.start().expect("smaller lane 2 request bypasses HoL");
        assert_eq!(small.lane, 2);
        assert_eq!(lanes.staged, 14 << 20);
        assert!(!lanes.starved);

        // Now only lane 1's 12 MiB remains and doesn't fit -> starved.
        assert!(lanes.start().is_none());
        assert!(lanes.starved);

        lanes.finish(&hold, Ok(()));
        lanes.finish(&small, Ok(()));
        assert_eq!(lanes.staged, 0);
        let now_fits = lanes.start().expect("lane 1 fits once staging freed");
        assert_eq!(now_fits.lane, 1);
        lanes.finish(&now_fits, Ok(()));
    }

    #[test]
    fn start_prevents_hol_starvation_under_sustained_small_requests() {
        // 1. Sustained stream of small requests while a holding job keeps staging > 0.
        let mut lanes = test_lanes(16 << 20);
        lanes.lanes.insert(1, Lane::new(1, 32));
        lanes.lanes.insert(2, Lane::new(0, 64));

        push_read(&mut lanes, 2, 10 << 20);
        let hold = lanes.start().expect("10 MiB hold starts");
        assert_eq!(lanes.staged, 10 << 20);

        push_read(&mut lanes, 1, 12 << 20);
        for _ in 0..8 {
            push_read(&mut lanes, 2, 2 << 20);
        }

        let mut bypasses = 0usize;
        for _ in 0..(MAX_HOL_BYPASS + 4) {
            if let Some(job) = lanes.start() {
                assert_eq!(job.lane, 2, "only small fitting requests may bypass hold");
                bypasses += 1;
                lanes.finish(&job, Ok(()));
                push_read(&mut lanes, 2, 2 << 20);
            } else {
                assert!(lanes.starved);
                break;
            }
        }
        assert_eq!(bypasses, MAX_HOL_BYPASS);

        lanes.finish(&hold, Ok(()));
        assert_eq!(lanes.staged, 0);
        let large = lanes
            .start()
            .expect("blocked large winner starts immediately after drain");
        assert_eq!(large.lane, 1);
        assert_eq!(large.staging, 12 << 20);
        lanes.finish(&large, Ok(()));

        // 2. Partial drain where hold finishes while a 6 MiB bypass stays in flight:
        //    subsequent 6 MiB requests cannot keep staged >= 6 MiB forever.
        let mut lanes = test_lanes(16 << 20);
        lanes.lanes.insert(1, Lane::new(1, 32));
        lanes.lanes.insert(2, Lane::new(0, 64));

        push_read(&mut lanes, 2, 8 << 20);
        let hold = lanes.start().expect("8 MiB hold starts");
        push_read(&mut lanes, 1, 12 << 20);
        push_read(&mut lanes, 2, 6 << 20);
        push_read(&mut lanes, 2, 6 << 20);

        let mut in_flight = lanes.start().expect("first 6 MiB bypasses hold");
        assert_eq!(in_flight.lane, 2);
        lanes.finish(&hold, Ok(()));
        assert_eq!(lanes.staged, 6 << 20);

        let mut total_bypasses = 1usize;
        for _ in 0..MAX_HOL_BYPASS {
            push_read(&mut lanes, 2, 6 << 20);
            if let Some(next) = lanes.start() {
                assert_eq!(next.lane, 2);
                total_bypasses += 1;
                lanes.finish(&in_flight, Ok(()));
                in_flight = next;
            } else {
                assert!(lanes.starved);
                break;
            }
        }
        assert_eq!(total_bypasses, MAX_HOL_BYPASS);
        assert!(lanes.start().is_none());
        assert!(lanes.starved);

        lanes.finish(&in_flight, Ok(()));
        assert_eq!(lanes.staged, 0);
        let large = lanes
            .start()
            .expect("12 MiB winner starts once remaining bypass drains");
        assert_eq!(large.lane, 1);
        lanes.finish(&large, Ok(()));

        // 3. Oversized winner (> staging) still starts at staged == 0 even with small stream.
        let mut lanes = test_lanes(16 << 20);
        lanes.lanes.insert(1, Lane::new(1, 32));
        lanes.lanes.insert(2, Lane::new(0, 64));

        push_read(&mut lanes, 2, 10 << 20);
        let hold = lanes.start().expect("10 MiB hold starts");
        push_read(&mut lanes, 1, 20 << 20);
        for _ in 0..8 {
            push_read(&mut lanes, 2, 2 << 20);
        }

        for _ in 0..MAX_HOL_BYPASS {
            let job = lanes.start().expect("bypass within budget");
            assert_eq!(job.lane, 2);
            lanes.finish(&job, Ok(()));
            push_read(&mut lanes, 2, 2 << 20);
        }
        assert!(lanes.start().is_none());
        assert!(lanes.starved);

        lanes.finish(&hold, Ok(()));
        assert_eq!(lanes.staged, 0);
        let oversized = lanes
            .start()
            .expect("oversized request starts when staged == 0");
        assert_eq!(oversized.lane, 1);
        assert_eq!(lanes.staged, 20 << 20);
        lanes.finish(&oversized, Ok(()));

        let resumed = lanes
            .start()
            .expect("small stream resumes once oversized finishes");
        assert_eq!(resumed.lane, 2);
        lanes.finish(&resumed, Ok(()));
    }

    /// Workers reading one file at once each read through a handle of
    /// their own, which is kept for the next read.
    #[test]
    fn concurrent_reads_of_a_file_take_handles_of_their_own() {
        let path = std::env::temp_dir().join(format!("larp-dstorage-readers-{}", std::process::id()));
        let bytes: Vec<u8> = (0..64u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let state = File {
            file: std::fs::File::open(&path).unwrap(),
            mapping: prefetch::Mapping::default(),
            readers: Mutex::new([Vec::new(), Vec::new()]),
            no_readers: AtomicBool::new(false),
            len: OnceLock::new(),
            id: None,
            generation: Generation::new(),
        };
        let (mut a, mut b) = (state.reader().unwrap(), state.reader().unwrap());
        let handles = [state.file.as_raw_handle(), a.as_raw_handle(), b.as_raw_handle()];
        assert!(handles[0] != handles[1] && handles[0] != handles[2] && handles[1] != handles[2]);
        // Each its own file object (a duplicated handle would share one, and
        // its reads would still wait for each other): positions are apart.
        use std::io::Seek;
        a.seek(std::io::SeekFrom::Start(9)).unwrap();
        assert_eq!(b.stream_position().unwrap(), 0);
        state.readers.lock().unwrap()[0].extend([a, b]);

        let file = Instance::create(Object::new("dstorage file", &FILE_VTABLE), state);
        let request = Request {
            options: 0, destination: std::ptr::null_mut(), _page_offset: 0, destination_size: 16,
            source: file.cast_const(), offset: 40, source_size: 16, intermediate_size: 0, tag: 0,
            name: std::ptr::null(),
        };
        let mut out = [0u8; 16];
        assert_eq!(read_from(&request, &mut out), Ok(()));
        assert_eq!(out[..], bytes[40..56]);
        let mut past = [0u8; 32];
        assert_eq!(read_from(&request, &mut past), Err(END_OF_FILE));
        // SAFETY: created above and not shared.
        assert_eq!(unsafe { &*file.cast::<Instance<File>>() }.state.readers.lock().unwrap()[0].len(), 2);
        release::<File>(file.cast());
        std::fs::remove_file(&path).unwrap();
    }

    /// Only a drive known not to seek reads side by side: one that seeks,
    /// or one the host can't tell, keeps reading through its one handle.
    #[test]
    fn only_a_drive_known_not_to_seek_reads_side_by_side() {
        let path = std::env::temp_dir().join(format!("larp-dstorage-seeks-{}", std::process::id()));
        let bytes: Vec<u8> = (0..64u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        for (seeks, side_by_side) in [(Some(false), true), (Some(true), false), (None, false)] {
            let state = File::new(std::fs::File::open(&path).unwrap(), seeks, None);
            assert_eq!(state.reader().is_some(), side_by_side, "{seeks:?}");
            let file = Instance::create(Object::new("dstorage file", &FILE_VTABLE), state);
            let request = Request {
                options: 0, destination: std::ptr::null_mut(), _page_offset: 0, destination_size: 16,
                source: file.cast_const(), offset: 8, source_size: 16, intermediate_size: 0, tag: 0,
                name: std::ptr::null(),
            };
            let mut out = [0u8; 16];
            assert_eq!(read_from(&request, &mut out), Ok(()));
            assert_eq!(out[..], bytes[8..24]);
            // A reopened handle is kept for the next read; none is opened otherwise.
            // SAFETY: created above and not shared.
            let kept: usize = unsafe { &*file.cast::<Instance<File>>() }
                .state
                .readers
                .lock()
                .unwrap()
                .iter()
                .map(Vec::len)
                .sum();
            assert_eq!(kept, usize::from(side_by_side), "{seeks:?}");
            release::<File>(file.cast());
        }

        // The real query, through `open_file`: the file starts the way
        // `File::new` says for whatever this drive answers.
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut raw = std::ptr::null_mut();
        assert_eq!(open_file(std::ptr::null(), wide.as_ptr(), std::ptr::null(), &mut raw), 0);
        // SAFETY: just created and not shared.
        let state = &unsafe { &*raw.cast::<Instance<File>>() }.state;
        assert_eq!(state.no_readers.load(Ordering::Relaxed), seek_penalty(&state.file) != Some(false));
        release::<File>(raw.cast());
        std::fs::remove_file(&path).unwrap();
    }

    fn status_array_for_test(capacity: u32) -> Array {
        let mut raw = std::ptr::null_mut();
        assert_eq!(
            create_status_array(std::ptr::null(), capacity, std::ptr::null(), std::ptr::null(), &mut raw),
            S_OK
        );
        raw.cast()
    }

    fn open_file_for_test(path: &std::path::Path) -> *mut Instance<File> {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut raw = std::ptr::null_mut();
        assert_eq!(open_file(std::ptr::null(), wide.as_ptr(), std::ptr::null(), &mut raw), S_OK);
        raw.cast()
    }

    #[test]
    fn file_read_completes_after_title_releases_file_handle() {
        let path = std::env::temp_dir().join(format!("larp-dstorage-file-addref-{}", std::process::id()));
        let expected: Vec<u8> = (0..64u8).map(|b| b.wrapping_mul(3).wrapping_add(7)).collect();
        std::fs::write(&path, &expected).unwrap();

        let file = open_file_for_test(&path);
        // SAFETY: newly created file with refcount 1.
        assert_eq!(unsafe { &*file }.refs.load(Ordering::Acquire), 1);

        let q = queue_for_test();
        let array = status_array_for_test(1);
        let mut out = [0u8; 32];
        let req = Request {
            options: 0,
            destination: out.as_mut_ptr().cast(),
            _page_offset: 0,
            destination_size: out.len() as u32,
            source: file.cast(),
            offset: 16,
            source_size: out.len() as u32,
            intermediate_size: 0,
            tag: 0,
            name: std::ptr::null(),
        };
        enqueue_request(q, &req);
        // SAFETY: queue now holds a second reference on `file`.
        assert_eq!(unsafe { &*file }.refs.load(Ordering::Acquire), 2);

        // Title drops its own reference immediately after enqueueing, before Submit.
        assert_eq!(release::<File>(file), 1);

        enqueue_status(q, array, 0);
        submit(q);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !is_complete(array, 0) {
            assert!(std::time::Instant::now() < deadline, "file read did not complete in time");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        assert_eq!(status_result(array, 0), S_OK);
        assert_eq!(&out[..], &expected[16..48]);
        // `open_file` opens without `FILE_SHARE_DELETE`; immediate removal proves
        // the worker released the last `IDStorageFile` reference and closed its
        // OS handles before publishing status completion.
        std::fs::remove_file(&path).unwrap();

        release(array);
        release(q);
    }

    #[test]
    fn closing_queue_and_closed_enqueue_release_file_reference() {
        let path = std::env::temp_dir().join(format!("larp-dstorage-file-close-{}", std::process::id()));
        std::fs::write(&path, [0x5Au8; 64]).unwrap();
        let file = open_file_for_test(&path);

        let make_req = |options: u64, source_size: u32| Request {
            options,
            destination: std::ptr::null_mut(),
            _page_offset: 0,
            destination_size: source_size,
            source: file.cast(),
            offset: 0,
            source_size,
            intermediate_size: 0,
            tag: 0,
            name: std::ptr::null(),
        };

        // 1. Unsubmitted file read dropped by `close(q)` releases its reference.
        let q1 = queue_for_test();
        enqueue_request(q1, &make_req(0, 16));
        assert_eq!(unsafe { &*file }.refs.load(Ordering::Acquire), 2);
        close(q1);
        assert_eq!(unsafe { &*file }.refs.load(Ordering::Acquire), 1);
        release(q1);

        // 2. Submitted-but-unstarted file read dropped by `close(q)` releases its reference.
        let q2 = queue_for_test();
        let scheduler = scheduler().unwrap();
        let source_size = {
            let mut lanes = scheduler.lock();
            lanes.staged += 1;
            u32::try_from(lanes.staging.max(1)).unwrap_or(u32::MAX)
        };
        enqueue_request(q2, &make_req(0, source_size));
        assert_eq!(unsafe { &*file }.refs.load(Ordering::Acquire), 2);
        {
            let mut lanes = scheduler.lock();
            // SAFETY: test holds `q2` until `release(q2)`.
            let q_id = unsafe { (*q2).state.id };
            lanes.submit(q_id);
            assert_eq!(lanes.lanes[&q_id].reads.len(), 1);
        }
        close(q2);
        {
            let mut lanes = scheduler.lock();
            lanes.staged -= 1;
            scheduler.work.notify_all();
        }
        assert_eq!(unsafe { &*file }.refs.load(Ordering::Acquire), 1);
        release(q2);

        // 3. Enqueueing onto an already-closed queue releases its reference immediately.
        let q3 = queue_for_test();
        close(q3);
        enqueue_request(q3, &make_req(0, 16));
        assert_eq!(unsafe { &*file }.refs.load(Ordering::Acquire), 1);

        // 4. Memory-source and unsupported-option requests do not touch `file`'s refcount.
        let q4 = queue_for_test();
        enqueue_request(q4, &make_req(MEMORY_SOURCE, 16));
        enqueue_request(q4, &make_req(PAGE_DESTINATION, 16));
        enqueue_request(q4, &make_req(1 << 23, 16));
        assert_eq!(unsafe { &*file }.refs.load(Ordering::Acquire), 1);
        close(q4);
        release(q3);
        release(q4);

        assert_eq!(release::<File>(file), 0);
        std::fs::remove_file(&path).unwrap();
    }
}

#[cfg(test)]
mod panic_guard_tests {
    use super::*;

    #[test]
    fn a_caught_panics_message_is_read_whatever_its_kind() {
        let text = |f: fn()| panic_text(&*std::panic::catch_unwind(f).unwrap_err());
        assert_eq!(text(|| panic!("a str")), "a str");
        assert_eq!(text(|| panic!("{}", String::from("a string"))), "a string");
        assert_eq!(text(|| std::panic::panic_any(7u32)), "unknown");
    }

    #[test]
    fn a_worker_panic_is_the_hosts_fault_not_the_titles() {
        assert_eq!(WORKER_PANICKED, E_FAIL);
    }
}
