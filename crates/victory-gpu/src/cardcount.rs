//! What is asked of the card's memory through D3D12, by kind and by the program
//! file that asked (`VICTORY_CARD_COUNT=1`; off by default).
//!
//! The memory line (`crate::cardbudget`) names what our own code counts. In the
//! player's session of 2026-12-03 that left 5 to 6 GB without a name. Streamline
//! and NGX (DLSS, frame generation) make their memory with our device too: with
//! this switch the device object gets a copy of its method table ([`install`]),
//! in which the methods that make memory count what they made, until its last
//! reference goes. The line ([`line`], every 15 s) says the MB by kind for each
//! program file (`victory.exe`, `nvngx_dlssg.dll`, `sl.dlss_g.dll` and so on),
//! and what is left of the card's use: what DXGI made for the swap chain,
//! pipelines, the driver's own and what overlays hold.
//!
//! What is made is the same as without the switch; only a private data object
//! is added to it. The device's other methods are its own.
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CARD_COUNT").is_some_and(|v| v == "1"))
}

const KINDS: usize = 9;
const NAMES: [&str; KINDS] = [
    "render targets and depth",
    "textures shaders write",
    "other textures",
    "buffers",
    "acceleration structures",
    "heaps of buffers",
    "other heaps",
    "descriptor heaps shaders see",
    "in the PC's memory",
];
const TARGETS: usize = 0;
const WRITTEN: usize = 1;
const TEXTURES: usize = 2;
const BUFFERS: usize = 3;
const STRUCTURES: usize = 4;
const BUFFER_HEAPS: usize = 5;
const HEAPS: usize = 6;
const DESCRIPTORS: usize = 7;
const PC: usize = 8;

/// Whether memory of `kind` in `pool` is the card's own.
fn on_card(kind: D3D12_HEAP_TYPE, pool: D3D12_MEMORY_POOL) -> bool {
    const GPU_UPLOAD: i32 = 5;
    kind == D3D12_HEAP_TYPE_DEFAULT || kind.0 == GPU_UPLOAD || (kind == D3D12_HEAP_TYPE_CUSTOM && pool == D3D12_MEMORY_POOL_L1)
}

/// The kind of a resource of its own (index into [`NAMES`]).
fn kind_of(on_card: bool, buffer: bool, flags: D3D12_RESOURCE_FLAGS, structure: bool) -> usize {
    let has = |f: D3D12_RESOURCE_FLAGS| (flags & f).0 != 0;
    if !on_card {
        PC
    } else if structure {
        STRUCTURES
    } else if buffer {
        BUFFERS
    } else if has(D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET) || has(D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL) {
        TARGETS
    } else if has(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS) {
        WRITTEN
    } else {
        TEXTURES
    }
}

/// The kind of a heap.
fn heap_kind(on_card: bool, flags: D3D12_HEAP_FLAGS) -> usize {
    if !on_card {
        PC
    } else if flags.0 & D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS.0 == D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS.0 {
        BUFFER_HEAPS
    } else {
        HEAPS
    }
}

/// Program files told apart; the rest are counted together in the first place.
const FILES: usize = 24;
static LIVE: [[AtomicU64; KINDS]; FILES] = [const { [const { AtomicU64::new(0) }; KINDS] }; FILES];
/// How many objects were made in all, by program file.
static MADE: [AtomicU64; FILES] = [const { AtomicU64::new(0) }; FILES];
/// The program files by their place in memory, from place 1 of [`LIVE`] on.
static FOUND: Mutex<Vec<(usize, String)>> = Mutex::new(Vec::new());

/// The place of the program file `at` lies in (0: not known, or too many).
fn file_of(at: usize) -> usize {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW,
    };
    let mut module: windows_sys::Win32::Foundation::HMODULE = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: an address is asked about; our own variable is filled.
    if at == 0 || unsafe { GetModuleHandleExW(flags, at as *const u16, &mut module) } == 0 || module.is_null() {
        return 0;
    }
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = found.iter().position(|f| f.0 == module as usize) {
        return i + 1;
    }
    if found.len() + 1 >= FILES {
        return 0;
    }
    found.push((module as usize, file_name(module)));
    found.len()
}

fn file_name(module: windows_sys::Win32::Foundation::HMODULE) -> String {
    let mut path = [0u16; 512];
    // SAFETY: a loaded program file and a buffer of the length given.
    let n = unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) };
    let path = String::from_utf16_lossy(&path[..(n as usize).min(path.len())]);
    path.rsplit(['\\', '/']).next().unwrap_or_default().to_owned()
}

/// The place of the program file that called the method this is called from.
/// (Not inlined: the frames are this, the method, its caller.)
#[inline(never)]
fn caller() -> usize {
    let mut frames = [std::ptr::null_mut::<c_void>(); 3];
    // SAFETY: room for the three frames asked for.
    let n = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace(0, 3, frames.as_mut_ptr(), std::ptr::null_mut())
    };
    if n < 3 { 0 } else { file_of(frames[2] as usize) }
}

thread_local! {
    /// A method of the device that is counted runs on this thread: what it
    /// calls itself is not counted again.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

struct Inside(bool);

impl Inside {
    fn enter() -> Inside {
        Inside(INSIDE.with(|i| i.replace(true)))
    }

    /// Whether this is the first of them.
    fn first(&self) -> bool {
        !self.0
    }
}

impl Drop for Inside {
    fn drop(&mut self) {
        INSIDE.with(|i| i.set(self.0));
    }
}

/// `out`, just made by `hr`, is counted as `bytes` of `kind` until it goes.
///
/// # Safety
/// `out` is a method's out pointer after the method returned `hr`.
unsafe fn made(hr: HRESULT, out: *mut *mut c_void, file: usize, kind: usize, bytes: u64) {
    const KEY: GUID = GUID::from_u128(0x7c03a1f2_5d0e_4b63_8a1c_f9d2b6440e15);
    if hr.is_err() || out.is_null() || bytes == 0 {
        return;
    }
    // SAFETY: the method filled it with an object of D3D12's.
    let object = unsafe { *out };
    // SAFETY: as above; borrowed only.
    let Some(Ok(object)) = unsafe { IUnknown::from_raw_borrowed(&object) }.map(|o| o.cast::<ID3D12Object>()) else {
        return;
    };
    MADE[file].fetch_add(1, Relaxed);
    crate::cardbudget::watch(&object, &KEY, bytes, &LIVE[file][kind]);
}

/// The device's own methods.
static OWN: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

/// The device's own method table, as an interface's.
///
/// # Safety
/// [`install`] has been called, and the device has that interface.
unsafe fn own<T>() -> &'static T {
    // SAFETY: the caller's; the runtime's table stays while the program runs.
    unsafe { &*(OWN.get().copied().unwrap_or_default() as *const T) }
}

/// The bytes the device gives a resource like `desc`.
///
/// # Safety
/// `this` is the device and `desc` a valid description (or null).
unsafe fn bytes_of(this: *mut c_void, desc: *const D3D12_RESOURCE_DESC) -> u64 {
    // SAFETY: the caller's.
    let (Some(desc), Some(device)) = (unsafe { desc.as_ref() }, unsafe { ID3D12Device::from_raw_borrowed(&this) }) else {
        return 0;
    };
    // SAFETY: a plain query.
    let bytes = unsafe { device.GetResourceAllocationInfo(0, &[*desc]) }.SizeInBytes;
    if bytes == u64::MAX { 0 } else { bytes }
}

/// The kind and bytes of a resource of its own.
///
/// # Safety
/// The method's arguments.
unsafe fn committed(this: *mut c_void, props: *const D3D12_HEAP_PROPERTIES, desc: *const D3D12_RESOURCE_DESC, structure: bool) -> (usize, u64) {
    // SAFETY: the caller's.
    let (Some(p), Some(d)) = (unsafe { props.as_ref() }, unsafe { desc.as_ref() }) else {
        return (PC, 0);
    };
    let structure = structure || d.Flags.0 & D3D12_RESOURCE_FLAG_RAYTRACING_ACCELERATION_STRUCTURE.0 != 0;
    let kind = kind_of(on_card(p.Type, p.MemoryPoolPreference), d.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER, d.Flags, structure);
    // SAFETY: the caller's.
    (kind, unsafe { bytes_of(this, desc) })
}

fn structure(state: D3D12_RESOURCE_STATES) -> bool {
    state == D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn create_committed(
    this: *mut c_void,
    props: *const D3D12_HEAP_PROPERTIES,
    flags: D3D12_HEAP_FLAGS,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
    clear: *const D3D12_CLEAR_VALUE,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    let inside = Inside::enter();
    // SAFETY: the method's own arguments go on to it.
    unsafe {
        let hr = (own::<ID3D12Device_Vtbl>().CreateCommittedResource)(this, props, flags, desc, state, clear, iid, out);
        if inside.first() && hr.is_ok() {
            let file = caller();
            let (kind, bytes) = committed(this, props, desc, structure(state));
            made(hr, out, file, kind, bytes);
        }
        hr
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn create_committed1(
    this: *mut c_void,
    props: *const D3D12_HEAP_PROPERTIES,
    flags: D3D12_HEAP_FLAGS,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
    clear: *const D3D12_CLEAR_VALUE,
    session: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    let inside = Inside::enter();
    // SAFETY: as above.
    unsafe {
        let hr = (own::<ID3D12Device4_Vtbl>().CreateCommittedResource1)(this, props, flags, desc, state, clear, session, iid, out);
        if inside.first() && hr.is_ok() {
            let file = caller();
            let (kind, bytes) = committed(this, props, desc, structure(state));
            made(hr, out, file, kind, bytes);
        }
        hr
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn create_committed2(
    this: *mut c_void,
    props: *const D3D12_HEAP_PROPERTIES,
    flags: D3D12_HEAP_FLAGS,
    desc: *const D3D12_RESOURCE_DESC1,
    state: D3D12_RESOURCE_STATES,
    clear: *const D3D12_CLEAR_VALUE,
    session: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    let inside = Inside::enter();
    // SAFETY: as above; the newer description begins as the older one.
    unsafe {
        let hr = (own::<ID3D12Device8_Vtbl>().CreateCommittedResource2)(this, props, flags, desc, state, clear, session, iid, out);
        if inside.first() && hr.is_ok() {
            let file = caller();
            let (kind, bytes) = committed(this, props, desc.cast(), structure(state));
            made(hr, out, file, kind, bytes);
        }
        hr
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn create_committed3(
    this: *mut c_void,
    props: *const D3D12_HEAP_PROPERTIES,
    flags: D3D12_HEAP_FLAGS,
    desc: *const D3D12_RESOURCE_DESC1,
    layout: D3D12_BARRIER_LAYOUT,
    clear: *const D3D12_CLEAR_VALUE,
    session: *mut c_void,
    casts: u32,
    formats: *const windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    let inside = Inside::enter();
    // SAFETY: as above.
    unsafe {
        let hr = (own::<ID3D12Device10_Vtbl>().CreateCommittedResource3)(
            this, props, flags, desc, layout, clear, session, casts, formats, iid, out,
        );
        if inside.first() && hr.is_ok() {
            let file = caller();
            let (kind, bytes) = committed(this, props, desc.cast(), false);
            made(hr, out, file, kind, bytes);
        }
        hr
    }
}

/// The kind and bytes of a heap.
///
/// # Safety
/// `desc` is a valid description or null.
unsafe fn heap(desc: *const D3D12_HEAP_DESC) -> (usize, u64) {
    // SAFETY: the caller's.
    unsafe { desc.as_ref() }.map_or((PC, 0), |d| {
        (heap_kind(on_card(d.Properties.Type, d.Properties.MemoryPoolPreference), d.Flags), d.SizeInBytes)
    })
}

unsafe extern "system" fn create_heap(this: *mut c_void, desc: *const D3D12_HEAP_DESC, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let inside = Inside::enter();
    // SAFETY: as above.
    unsafe {
        let hr = (own::<ID3D12Device_Vtbl>().CreateHeap)(this, desc, iid, out);
        if inside.first() && hr.is_ok() {
            let file = caller();
            let (kind, bytes) = heap(desc);
            made(hr, out, file, kind, bytes);
        }
        hr
    }
}

unsafe extern "system" fn create_heap1(
    this: *mut c_void,
    desc: *const D3D12_HEAP_DESC,
    session: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    let inside = Inside::enter();
    // SAFETY: as above.
    unsafe {
        let hr = (own::<ID3D12Device4_Vtbl>().CreateHeap1)(this, desc, session, iid, out);
        if inside.first() && hr.is_ok() {
            let file = caller();
            let (kind, bytes) = heap(desc);
            made(hr, out, file, kind, bytes);
        }
        hr
    }
}

unsafe extern "system" fn create_descriptors(
    this: *mut c_void,
    desc: *const D3D12_DESCRIPTOR_HEAP_DESC,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    let inside = Inside::enter();
    // SAFETY: as above.
    unsafe {
        let hr = (own::<ID3D12Device_Vtbl>().CreateDescriptorHeap)(this, desc, iid, out);
        if inside.first()
            && hr.is_ok()
            && let (Some(d), Some(device)) = (desc.as_ref(), ID3D12Device::from_raw_borrowed(&this))
        {
            let file = caller();
            let seen = d.Flags.0 & D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE.0 != 0;
            let bytes = u64::from(d.NumDescriptors) * u64::from(device.GetDescriptorHandleIncrementSize(d.Type));
            made(hr, out, file, if seen { DESCRIPTORS } else { PC }, bytes);
        }
        hr
    }
}

/// Methods in a copied table: more than any D3D12 interface has.
const SLOTS: usize = 512;

/// The device's method table, copied, with the methods that make memory
/// changed. Never freed: the device may be used while the program ends.
#[repr(C)]
struct Table {
    /// Entries from before the table (type information).
    before: [usize; 4],
    methods: [usize; SLOTS],
}

/// How many of the `most` words from `at` on can be read without leaving the
/// memory `at` lies in: what is copied of a table must not run past its
/// program file's data.
fn readable_words(at: usize, most: usize) -> usize {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};
    // SAFETY: a plain query into our own structure.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    let n = unsafe { VirtualQuery(at as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) };
    if n == 0 || info.State != MEM_COMMIT || info.Protect & (PAGE_GUARD | PAGE_NOACCESS) != 0 {
        return 0;
    }
    ((info.BaseAddress as usize + info.RegionSize - at) / 8).min(most)
}

macro_rules! put {
    ($table:ident, $vtbl:ident . $name:ident = $f:expr) => {{
        // The compiler checks the function's type here.
        let _ = |v: &mut $vtbl| v.$name = $f;
        $table.methods[std::mem::offset_of!($vtbl, $name) / 8] = $f as *const () as usize;
    }};
}

/// Counts what `device` makes from now on (`VICTORY_CARD_COUNT=1`; once, and
/// before any other thread uses the device). Not with `VICTORY_RECORD`, which
/// changes the same object's table.
pub(crate) fn install(device: &ID3D12Device) {
    if !on() || std::env::var_os("VICTORY_RECORD").is_some() || OWN.get().is_some() {
        return;
    }
    let this = device.as_raw();
    // The newer interfaces' methods follow in the same object's table (a
    // runtime where they do not leaves those uncounted).
    let same = |raw: Option<*mut c_void>| raw == Some(this);
    let four = same(device.cast::<ID3D12Device4>().ok().map(|d| d.as_raw()));
    let eight = same(device.cast::<ID3D12Device8>().ok().map(|d| d.as_raw()));
    let ten = same(device.cast::<ID3D12Device10>().ok().map(|d| d.as_raw()));
    // SAFETY: a live COM object starts with its table's address.
    let at = unsafe { *this.cast::<usize>() };
    let have = readable_words(at, SLOTS);
    let least = size_of::<ID3D12Device_Vtbl>() / 8;
    if have < least || readable_words(at - 32, 4) < 4 {
        tracing::warn!("the card's memory is not counted (VICTORY_CARD_COUNT=1): the device's methods could not be read");
        return;
    }
    let mut table = Box::new(Table { before: [0; 4], methods: [0; SLOTS] });
    // SAFETY: `have` words from the table on and 4 before it can be read.
    unsafe {
        std::ptr::copy_nonoverlapping(at as *const usize, table.methods.as_mut_ptr(), have);
        std::ptr::copy_nonoverlapping((at as *const usize).sub(4), table.before.as_mut_ptr(), 4);
    }
    put!(table, ID3D12Device_Vtbl.CreateCommittedResource = create_committed);
    put!(table, ID3D12Device_Vtbl.CreateHeap = create_heap);
    put!(table, ID3D12Device_Vtbl.CreateDescriptorHeap = create_descriptors);
    if four {
        put!(table, ID3D12Device4_Vtbl.CreateCommittedResource1 = create_committed1);
        put!(table, ID3D12Device4_Vtbl.CreateHeap1 = create_heap1);
    }
    if eight {
        put!(table, ID3D12Device8_Vtbl.CreateCommittedResource2 = create_committed2);
    }
    if ten {
        put!(table, ID3D12Device10_Vtbl.CreateCommittedResource3 = create_committed3);
    }
    if OWN.set(at).is_err() {
        return;
    }
    let table: &'static Table = Box::leak(table);
    // SAFETY: the object's first word, its table's address; the new table has
    // every method the old one had.
    unsafe { this.cast::<*const usize>().write(table.methods.as_ptr()) };
    tracing::info!(four, eight, ten, "the card's memory is counted by who asked for it (VICTORY_CARD_COUNT=1)");
}

/// A program file's part of the line: what it holds on the card, with the
/// kinds of 1 MB and more.
fn part(name: &str, bytes: &[u64; KINDS], made: u64) -> Option<String> {
    let mb = |b: u64| b >> 20;
    let card: u64 = bytes[..PC].iter().sum();
    if card >> 20 == 0 && bytes[PC] >> 20 == 0 {
        return None;
    }
    let kinds: Vec<String> =
        NAMES[..PC].iter().zip(bytes).filter(|(_, b)| **b >> 20 != 0).map(|(n, b)| format!("{n} {} MB", mb(*b))).collect();
    Some(format!("{name} {} MB on the card [{}], {} MB in the PC's memory, {made} made", mb(card), kinds.join(", "), mb(bytes[PC])))
}

/// The line (the caller's every 5 s; said every 15 s). `used`: the card's
/// memory in use.
pub(crate) fn line(used: u64) {
    if !on() || OWN.get().is_none() {
        return;
    }
    static ASKED: AtomicU64 = AtomicU64::new(0);
    if !ASKED.fetch_add(1, Relaxed).is_multiple_of(3) {
        return;
    }
    let names: Vec<String> = FOUND.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|f| f.1.clone()).collect();
    let mut all = 0;
    let mut parts: Vec<(u64, String)> = Vec::new();
    for (i, live) in LIVE.iter().enumerate() {
        let bytes: [u64; KINDS] = std::array::from_fn(|k| live[k].load(Relaxed));
        let card: u64 = bytes[..PC].iter().sum();
        all += card;
        let name = if i == 0 { "others" } else { names.get(i - 1).map_or("?", String::as_str) };
        parts.extend(part(name, &bytes, MADE[i].load(Relaxed)).map(|p| (card, p)));
    }
    parts.sort_by_key(|p| std::cmp::Reverse(p.0));
    let parts: Vec<String> = parts.into_iter().map(|p| p.1).collect();
    tracing::info!(
        "card memory asked for through D3D12, by program file (VICTORY_CARD_COUNT=1): {}; {} MB in all of {} MB in use; {} MB in use were \
         not asked for there (the swap chain, pipelines, command memory, the driver, overlays){}",
        parts.join("; "),
        all >> 20,
        used >> 20,
        used.saturating_sub(all) >> 20,
        if all > used { format!("; {} MB asked for are not on the card now", (all - used) >> 20) } else { String::new() }
    );
}

/// Program files that draw over, record or change what a game shows, as they
/// are named in its process.
const OVERLAYS: [&str; 11] = [
    "nvspcap64.dll",
    "NvCamera64.dll",
    "nvngx_truehdr.dll",
    "NvTelemetryAPI64.dll",
    "DiscordHook64.dll",
    "GameOverlayRenderer64.dll",
    "RTSSHooks64.dll",
    "graphics-hook64.dll",
    "IGO64.dll",
    "EOSOVH-Win64-Shipping.dll",
    "overlay64.dll",
];

/// Those of [`OVERLAYS`] that are loaded in this process now.
pub(crate) fn overlays() -> Vec<&'static str> {
    OVERLAYS
        .iter()
        .copied()
        .filter(|name| {
            let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
            // SAFETY: a name with its end; the answer is not kept.
            !unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(wide.as_ptr()) }.is_null()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_card_holds_is_told_from_the_pcs() {
        let none = D3D12_MEMORY_POOL_UNKNOWN;
        assert!(on_card(D3D12_HEAP_TYPE_DEFAULT, none));
        assert!(on_card(D3D12_HEAP_TYPE(5), none));
        assert!(on_card(D3D12_HEAP_TYPE_CUSTOM, D3D12_MEMORY_POOL_L1));
        assert!(!on_card(D3D12_HEAP_TYPE_CUSTOM, D3D12_MEMORY_POOL_L0));
        assert!(!on_card(D3D12_HEAP_TYPE_UPLOAD, none));
        assert!(!on_card(D3D12_HEAP_TYPE_READBACK, none));
    }

    #[test]
    fn resources_have_one_kind_each() {
        let none = D3D12_RESOURCE_FLAG_NONE;
        let (target, depth) = (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL);
        let write = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        assert_eq!(kind_of(true, false, none, false), TEXTURES);
        assert_eq!(kind_of(true, false, target | write, false), TARGETS);
        assert_eq!(kind_of(true, false, depth, false), TARGETS);
        assert_eq!(kind_of(true, false, write, false), WRITTEN);
        assert_eq!(kind_of(true, true, write, false), BUFFERS);
        assert_eq!(kind_of(true, true, write, true), STRUCTURES);
        assert_eq!(kind_of(false, true, write, false), PC);
        assert_eq!(heap_kind(true, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS), BUFFER_HEAPS);
        assert_eq!(heap_kind(true, D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES), HEAPS);
        assert_eq!(heap_kind(true, D3D12_HEAP_FLAG_NONE), HEAPS);
        assert_eq!(heap_kind(false, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS), PC);
    }

    #[test]
    fn a_file_that_holds_nothing_has_no_part() {
        let mut bytes = [0u64; KINDS];
        assert_eq!(part("a.dll", &bytes, 7), None);
        bytes[TARGETS] = 5 << 20;
        bytes[BUFFERS] = 100;
        bytes[PC] = 3 << 20;
        assert_eq!(
            part("a.dll", &bytes, 7).as_deref(),
            Some("a.dll 5 MB on the card [render targets and depth 5 MB], 3 MB in the PC's memory, 7 made")
        );
    }

    /// A call inside a counted one is not counted again.
    #[test]
    fn only_the_outermost_call_is_first() {
        let outer = Inside::enter();
        assert!(outer.first());
        {
            let inner = Inside::enter();
            assert!(!inner.first());
        }
        assert!(INSIDE.with(Cell::get));
        drop(outer);
        assert!(!INSIDE.with(Cell::get));
    }
}
