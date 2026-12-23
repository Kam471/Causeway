//! `xmem.dll`: console memory, served from host memory. The GPU side works
//! from CPU addresses (unified memory), so memory types and bandwidth
//! classes change nothing here; what constrains addresses (alignment,
//! 2 MiB pages, address-bit limits) is honoured.
#![allow(non_snake_case)]
// Title code calls these through its import table, passing pointers the real
// API would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::alloc::{Layout, alloc, dealloc};
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::ops::Range;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};

use windows_sys::Win32::Foundation::{
    ERROR_COMMITMENT_LIMIT, ERROR_INVALID_ADDRESS, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, SetLastError,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, GetWriteWatch, MEM_ADDRESS_REQUIREMENTS, MEM_COMMIT, MEM_DECOMMIT,
    MEM_EXTENDED_PARAMETER, MEM_MAPPED, MEM_PRESERVE_PLACEHOLDER, MEM_PRIVATE, MEM_RELEASE,
    MEM_REPLACE_PLACEHOLDER, MEM_RESERVE, MEM_RESERVE_PLACEHOLDER, MEMORY_BASIC_INFORMATION,
    MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile3, MemExtendedParameterAddressRequirements,
    PAGE_NOACCESS, PAGE_READWRITE, SEC_COMMIT, SEC_RESERVE, UnmapViewOfFile2, VirtualAlloc,
    VirtualAlloc2, VirtualFree, VirtualProtect, VirtualQueryEx, WIN32_MEMORY_REGION_INFORMATION,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetPerformanceInfo, K32GetProcessMemoryInfo, PERFORMANCE_INFORMATION,
    PROCESS_MEMORY_COUNTERS,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::core::BOOL;

use crate::{HleModule, hle_export};

mod probe;
pub use probe::check_memory;

#[cfg(not(test))]
use larp_gpu::regions::reserved;
#[cfg(test)]
use tests::reserved;

const MIB: usize = 1 << 20;

// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later.
#[repr(align(64))]
struct CacheLine<T>(T);

/// Standard memory the title has handed to the system.
static TRANSFERRED: CacheLine<AtomicUsize> = CacheLine(AtomicUsize::new(0));

// Console additions to the host's flags.
/// 2 MiB pages; the host reads this bit as large pages, which need a
/// privilege.
const PAGES_2M: u32 = 0x2000_0000;
/// With `PAGES_2M`: 64 KiB pages; the host reads it as AWE memory.
const PAGES_64K_BIT: u32 = 0x40_0000;
const PAGES_64K: u32 = PAGES_2M | PAGES_64K_BIT;
/// The host's protection constants and `PAGE_GUARD`. Above them the console
/// adds GPU access bits (0x800-0x40000). Write-combining and uncached are
/// dropped too: our GPU side reads this memory through the CPU.
const HOST_PROTECTION: u32 = 0x1ff;
/// XMem flags of memory both processors reach: all of ours.
const GRAPHICS: u64 = 3;
/// XMem flag bit of 32-bit graphics memory.
const ADDRESS_32BIT: u64 = 4;
/// The host's write watching (not in windows-sys' memory module).
const MEM_WRITE_WATCH: u32 = 0x20_0000;
/// With `MEM_RELEASE`: joins placeholders that lie side by side (not in
/// windows-sys' memory module).
const MEM_COALESCE_PLACEHOLDERS: u32 = 0x1;

/// The addresses XMem `flags` allow, first and last: the low 4 GiB for
/// 32-bit memory; else from 4 GiB (kept for 32-bit requests, which the
/// title's big pools would otherwise crowd out) up to 46 down to 40 bits
/// from the field at bit 12, or 40 bits without one: the console keeps
/// title memory there, and its ray-tracing structures must be (
/// the title's BVH builder refuses one above; the title asks for its GPU heap
/// with no field). Decision 0001.
fn address_range(flags: u64) -> (usize, usize) {
    let bits = match (flags & ADDRESS_32BIT, flags >> 12 & 7) {
        (0, 0) => 40,
        (0, field) => 47 - field,
        _ => return (0, u32::MAX as usize),
    };
    (1 << 32, (1 << bits) - 1)
}

/// Counts a commit-limit refusal at one site and reports `(count, say)`, where
/// `say` is `true` only on powers of two (`1, 2, 4, 8, ...`) so a title retry
/// loop at os error 1455 cannot flood the log.
fn commit_limit_hit(counter: &std::sync::atomic::AtomicU64) -> (u64, bool) {
    let count = counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed).saturating_add(1);
    (count, count.is_power_of_two())
}

static VALLOC_COMMIT_LIMIT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PHYS_WHOLE_COMMIT_LIMIT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PHYS_ALLOC_COMMIT_LIMIT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Whether a refusal at the commit limit was said with the title's output
/// (`XMemAllocatePhysicalPages`, `commit`).
static PHYS_COMMIT_LIMIT_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static COMMIT_LIMIT_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub extern "system" fn XMemVirtualAlloc(
    base: *mut c_void,
    size: usize,
    kind: u32,
    flags: u64,
    protect: u32,
) -> *mut c_void {
    virtual_alloc_with(base, size, kind, flags, protect, commit_private)
}

/// Allocates or commits title virtual memory, parameterized by 'commit_span'
/// so tests can inject host commit failures without altering production calls.
fn virtual_alloc_with(
    base: *mut c_void,
    size: usize,
    kind: u32,
    flags: u64,
    protect: u32,
    commit_span: impl FnMut(&Range<usize>, u32, u32) -> Result<(), u32>,
) -> *mut c_void {
    let (asked_kind, asked_protect) = (kind, protect);
    let (lowest, highest) = address_range(flags);
    let mut requirements = MEM_ADDRESS_REQUIREMENTS {
        LowestStartingAddress: lowest as *mut c_void,
        HighestEndingAddress: highest as *mut c_void,
        Alignment: if kind & (PAGES_2M | PAGES_64K_BIT) == PAGES_2M {
            2 * MIB
        } else {
            0
        },
    };
    let mut protect = match protect & HOST_PROTECTION {
        0 => PAGE_NOACCESS,
        p => p,
    };
    // A reservation of 64 KiB pages takes physical pages later
    // (`XMemMapPhysicalPages`); on the host only a placeholder can.
    // A later commit replaces only the placeholders between physical views.
    let placeholder = kind & PAGES_64K == PAGES_64K && kind & MEM_COMMIT == 0;
    if placeholder {
        if kind & MEM_REPLACE_PLACEHOLDER != 0 {
            // Part of a placeholder the title split: it stays one.
            larp_gpu::regions::reserved(base as usize, size, asked_kind, flags, asked_protect, true);
            return base;
        }
        protect = PAGE_NOACCESS;
    }
    let mut kind = kind & !(PAGES_2M | PAGES_64K_BIT);
    // The write-combined heap is committed as the title allocates from it
    // (`larp_gpu::wcdemand`), where its allocator's entries are hooked.
    let on_demand = base.is_null() && larp_gpu::wcdemand::on_demand(asked_kind, flags, asked_protect);
    if on_demand {
        kind &= !MEM_COMMIT;
    }
    if placeholder {
        kind |= MEM_RESERVE | MEM_RESERVE_PLACEHOLDER;
    }
    let mut parameter = MEM_EXTENDED_PARAMETER::default();
    parameter.Anonymous1._bitfield = MemExtendedParameterAddressRequirements as u64;
    parameter.Anonymous2.Pointer = (&raw mut requirements).cast();
    // Address requirements apply to reservations at an address of our choice.
    let constrained = base.is_null();
    if constrained {
        kind |= MEM_RESERVE;
        // The GPU side copies only the pages the title wrote since its last
        // copy (`larp_gpu`, decision 0007); placeholders cannot be
        // watched (their physical-page views are copied whole).
        if kind & MEM_RESERVE_PLACEHOLDER == 0 {
            kind |= MEM_WRITE_WATCH;
        }
    }
    if !late_commit_on() {
        // The pre-port path, verbatim: one host call, the old bookkeeping.
        // SAFETY: the title's own arguments, cleaned of console bits; the
        // parameter points at 'requirements', which outlives the call.
        let at = unsafe {
            VirtualAlloc2(
                GetCurrentProcess(),
                base,
                size,
                kind,
                protect,
                if constrained {
                    &mut parameter
                } else {
                    std::ptr::null_mut()
                },
                constrained.into(),
            )
        };
        if at.is_null() && larp_core::commit::survive_on() {
            // Read before anything else can set the thread's last error.
            let error = std::io::Error::last_os_error();
            if larp_core::commit::is_commitment_limit(&error) {
                let (refused, say) = commit_limit_hit(&VALLOC_COMMIT_LIMIT);
                if refused == 1 {
                    larp_loader::log_crash(&larp_core::commit::format_limit_message(
                        "XMemVirtualAlloc",
                        size,
                        &error,
                        larp_core::commit::system_commit_mib(),
                    ));
                }
                if say {
                    tracing::warn!(size, %error, refused, "XMemVirtualAlloc: refused at the commit limit (said at each power of two)");
                }
            }
        }
        if base.is_null() {
            tracing::debug!(
                size,
                kind = format_args!("{kind:#x}"),
                flags = format_args!("{flags:#x}"),
                at = format_args!("{at:p}"),
                "XMemVirtualAlloc: placed by the host"
            );
        }
        if !at.is_null() {
            larp_gpu::regions::reserved(
                at as usize,
                size,
                asked_kind,
                flags,
                asked_protect,
                !base.is_null(),
            );
        }
        if on_demand && !at.is_null() {
            larp_gpu::wcdemand::reserved(at as usize, size, protect);
        }
        // What physical pages are mapped into, for their places
        // ('Physical::wanted').
        if kind & MEM_RESERVE_PLACEHOLDER != 0 && !at.is_null() {
            physical().insert_reservation(at as usize, size);
        }
        return at;
    }
    let mut allocate = || {
        // SAFETY: the title's own arguments, cleaned of console bits; the
        // parameter points at 'requirements', which outlives the call.
        unsafe {
            let at = VirtualAlloc2(
                GetCurrentProcess(),
                base,
                size,
                kind,
                protect,
                if constrained {
                    &mut parameter
                } else {
                    std::ptr::null_mut()
                },
                constrained.into(),
            );
            if at.is_null() {
                Err(GetLastError())
            } else {
                Ok(at)
            }
        }
    };
    let mut placeholder_commit = false;
    // Implicit placeholder replacement is limited to commit-only requests
    // ('kind == MEM_COMMIT' after the console page-size bits are masked
    // above): a fixed MEM_RESERVE | MEM_COMMIT, or an explicit
    // MEM_REPLACE_PLACEHOLDER, keeps VirtualAlloc2's collision and
    // exact-placeholder semantics against placeholders and private pages.
    let result = if !constrained
        && kind == MEM_COMMIT
        && let Some(done) =
            commit_placeholders_with(base as usize, size, protect, commit_span)
    {
        placeholder_commit = true;
        done.map(|()| base)
    } else {
        allocate()
    };
    let (at, code) = match result {
        Ok(at) => (at, 0),
        Err(code) => (std::ptr::null_mut(), code),
    };
    if at.is_null() {
        let error = std::io::Error::from_raw_os_error(code as i32);
        if larp_core::commit::survive_on() && larp_core::commit::is_commitment_limit(&error) {
            let (refused, say) = commit_limit_hit(&VALLOC_COMMIT_LIMIT);
            if refused == 1 {
                larp_loader::log_crash(&larp_core::commit::format_limit_message(
                    "XMemVirtualAlloc",
                    size,
                    &error,
                    larp_core::commit::system_commit_mib(),
                ));
            }
            if say {
                tracing::warn!(
                    base = format_args!("{base:p}"),
                    size,
                    size_mb = size / MIB,
                    asked_kind = format_args!("{asked_kind:#x}"),
                    kind = format_args!("{kind:#x}"),
                    flags = format_args!("{flags:#x}"),
                    lowest = format_args!("{lowest:#x}"),
                    highest = format_args!("{highest:#x}"),
                    %error,
                    refused,
                    "XMemVirtualAlloc: refused at the commit limit (said at each power of two)"
                );
            }
        } else {
            tracing::warn!(
                base = format_args!("{base:p}"),
                size,
                kind = format_args!("{asked_kind:#x}"),
                protect = format_args!("{asked_protect:#x}"),
                flags = format_args!("{flags:#x}"),
                lowest = format_args!("{lowest:#x}"),
                highest = format_args!("{highest:#x}"),
                error = %std::io::Error::from_raw_os_error(code as i32),
                "XMemVirtualAlloc: failed"
            );
        }
        // SAFETY: diagnostics may have overwritten the calling thread's error.
        unsafe { SetLastError(code) };
        return at;
    }
    if base.is_null() {
        tracing::debug!(
            size,
            kind = format_args!("{kind:#x}"),
            flags = format_args!("{flags:#x}"),
            at = format_args!("{at:p}"),
            "XMemVirtualAlloc: placed by the host"
        );
    }
    // Remappable views need safecopy's mapping guard, even in a coherent
    // reservation. Only a heap committed at reservation may bypass it.
    if !placeholder_commit
        && !constrained
        && kind & (MEM_COMMIT | MEM_RESERVE) == MEM_COMMIT
        && (!(base as usize).is_multiple_of(PAGE) || !size.is_multiple_of(PAGE))
    {
        // An unaligned commit inside a view goes through the host directly.
        placeholder_commit = physical().wanted(at as usize).is_some();
    }
    let regions_kind = if placeholder_commit {
        asked_kind & !MEM_COMMIT
    } else {
        asked_kind
    };
    reserved(
        at as usize,
        size,
        regions_kind,
        flags,
        asked_protect,
        !base.is_null(),
    );
    if on_demand {
        larp_gpu::wcdemand::reserved(at as usize, size, protect);
    }
    // What physical pages are mapped into, for their places
    // ('Physical::wanted').
    if kind & MEM_RESERVE != 0 {
        let mut physical = physical();
        let start = at as usize;
        if kind & MEM_REPLACE_PLACEHOLDER != 0
            && !physical.reports_placeholders
            && wine_regions()
            && start.is_multiple_of(PAGE)
            && size.is_multiple_of(PAGE)
        {
            // An explicit replacement proves the caller split out this exact
            // range. Wine 10 doesn't report the placeholder flag. Remember the
            // untouched neighbours of a known reservation before forgetting
            // the replaced part. Host checks still guard every subsequent use.
            physical.placeholders.split(start, size);
        }
        physical.forget_range(start, size);
        if kind & MEM_RESERVE_PLACEHOLDER != 0 {
            // Some hosts expose only the older region flags. Check support on
            // a known placeholder before using the bit to reject stale entries.
            if !physical.reports_placeholders {
                physical.reports_placeholders = allocation_region(start)
                    .as_ref()
                    .is_some_and(is_placeholder);
            }
            physical.insert_reservation(start, size);
            physical.placeholders.one(start, size);
        }
    }
    at
}

/// `MEMORY_BASIC_INFORMATION` (the console's first 0x30 bytes are the
/// same), then the XMem flags and tag.
#[repr(C)]
pub struct BasicInformation {
    host: MEMORY_BASIC_INFORMATION,
    flags: u64,
    tag_code: u32,
    tag: [u8; 4],
}

// shortcut: every committed page reports graphics memory and no tag, since
// all of it is GPU-reachable here (the title's BVH builder, the
// only caller, wants graphics memory); remember the flags of
// `XMemVirtualAlloc` regions if a title tells CPU-only memory apart.
pub extern "system" fn XMemVirtualQuery(
    process: HANDLE,
    address: *const c_void,
    out: *mut BasicInformation,
) -> BOOL {
    let size = size_of::<MEMORY_BASIC_INFORMATION>();
    // SAFETY: the title passes room for the whole structure; the host
    // fails on a null one.
    unsafe {
        if VirtualQueryEx(process, address, out.cast(), size) == 0 {
            return 0;
        }
        let info = &mut *out;
        info.flags = if info.host.State == MEM_COMMIT {
            GRAPHICS
        } else {
            0
        };
        info.tag_code = 0;
        info.tag = [0; 4];
    }
    1
}

// `XMemAlloc` attributes: alignment as log2 (5 bits at 24, 4 bytes and up
// from 2), then the memory type, then bit 33: a 32-bit address.
const ALIGNMENT_SHIFT: u64 = 24;
const ALLOC_32BIT: u64 = 1 << 33;
/// Our block header: the block's size and alignment, just below the
/// pointer handed out.
const HEADER: usize = 2 * size_of::<usize>();

fn layout(size: usize, attributes: u64) -> Option<Layout> {
    // An alignment of at least 16 leaves room for the header.
    let align = 1usize << (attributes >> ALIGNMENT_SHIFT & 0x1f).max(4);
    Layout::from_size_align(size.checked_add(align)?, align).ok()
}

type AllocRoutine = extern "system" fn(usize, u64) -> *mut c_void;
type FreeRoutine = extern "system" fn(*mut c_void, u64);

/// The allocation and free routines the title's exe exports as
/// `__XMemAllocationHooks__` (the title does): `XMemAlloc` and
/// `XMemFree` call them, for the title's own calls and its middleware's;
/// the `…Default` exports do not.
fn hooks() -> [usize; 2] {
    static AT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let at = match AT.get() {
        Some(&at) => at,
        // Looked up once the title is mapped, which is before it runs.
        None => match crate::runtime::main_image() {
            Some(base) => *AT.get_or_init(|| {
                use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
                // SAFETY: a mapped image and a NUL-terminated name.
                let at = unsafe {
                    GetProcAddress(base as _, c"__XMemAllocationHooks__".as_ptr().cast())
                }
                .map_or(0, |f| f as usize);
                tracing::debug!(found = at != 0, "xmem allocation hooks: looked up");
                at
            }),
            None => 0,
        },
    };
    if at == 0 {
        return [0; 2];
    }
    // SAFETY: the export is two routine pointers.
    unsafe { (at as *const [usize; 2]).read() }
}

/// The title's general allocator, for middleware too: its hook if it has
/// one, else [`XMemAllocDefault`].
pub extern "system" fn XMemAlloc(size: usize, attributes: u64) -> *mut c_void {
    match hooks()[0] {
        0 => XMemAllocDefault(size, attributes),
        hook => {
            // SAFETY: the title's own routine of this type.
            let alloc: AllocRoutine = unsafe { std::mem::transmute(hook) };
            alloc(size, attributes)
        }
    }
}

/// See [`XMemAlloc`].
pub extern "system" fn XMemFree(address: *mut c_void, attributes: u64) {
    match hooks()[1] {
        0 => XMemFreeDefault(address, attributes),
        hook => {
            // SAFETY: the title's own routine of this type.
            let free: FreeRoutine = unsafe { std::mem::transmute(hook) };
            free(address, attributes)
        }
    }
}

/// The system allocator behind [`XMemAlloc`].
pub extern "system" fn XMemAllocDefault(size: usize, attributes: u64) -> *mut c_void {
    if attributes & ALLOC_32BIT != 0 {
        return XMemVirtualAlloc(
            std::ptr::null_mut(),
            size,
            MEM_RESERVE | MEM_COMMIT,
            GRAPHICS | ADDRESS_32BIT,
            PAGE_READWRITE,
        );
    }
    let Some(layout) = layout(size, attributes) else {
        return std::ptr::null_mut();
    };
    // shortcut: the host heap's addresses lie above 2^40, unlike the
    // console's; nothing seen builds ray-tracing structures in this memory
    // (the title uses its GPU heap). Sub-allocate from a
    // reservation below 2^40 if one does.
    // SAFETY: the layout has a non-zero size.
    let block = unsafe { alloc(layout) };
    if block.is_null() {
        return block.cast();
    }
    // SAFETY: the block holds the alignment (at least the header) and then
    // `size` bytes.
    unsafe {
        let user = block.add(layout.align());
        user.sub(HEADER)
            .cast::<[usize; 2]>()
            .write([layout.size(), layout.align()]);
        user.cast()
    }
}

/// Frees what [`XMemAllocDefault`] returned, given the same attributes.
pub extern "system" fn XMemFreeDefault(address: *mut c_void, attributes: u64) {
    if address.is_null() {
        return;
    }
    // SAFETY: the address came from `XMemAlloc` with these attributes: a
    // whole reservation, or a header-prefixed block.
    unsafe {
        if attributes & ALLOC_32BIT != 0 {
            // `LARP_XMEM_STALE_RESERVATIONS` (default on; `0`/`off` restores
            // the old bookkeeping): keep release serialized with registration
            // and forget the exact reservation only after the release lands.
            if stale_reservations_on() {
                physical().release_reservation(address as usize, || {
                    VirtualFree(address, 0, MEM_RELEASE) != 0
                });
            } else {
                VirtualFree(address, 0, MEM_RELEASE);
            }
            return;
        }
        let user = address.cast::<u8>();
        let [size, align] = user.sub(HEADER).cast::<[usize; 2]>().read();
        dealloc(
            user.sub(align),
            Layout::from_size_align_unchecked(size, align),
        );
    }
}

/// A retail console has no tools memory.
pub extern "system" fn XMemIsToolsMemAvailable() -> BOOL {
    0
}

// Physical pages: on the console, 64 KiB frames a title maps into its own
// reservations, at more than one address if it likes. Here each allocation
// is a pagefile-backed section, its pages are 64 KiB slices of it, and a
// mapping is a view of consecutive slices in place of a host placeholder.

const PAGE: usize = 64 << 10;

/// `LARP_XMEM_MAP_OVERFLOW` (default on): a physical mapping whose page count
/// times the page size, or whose end, overflows is refused (null) instead of
/// wrapping. Source: larpcity 6d3cdb61 (Assaf112).
fn physical_mapping_end(base: usize, n: usize) -> Option<usize> {
    n.checked_mul(PAGE).and_then(|size| base.checked_add(size))
}

fn map_overflow_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_XMEM_MAP_OVERFLOW"))
}

/// 'LARP_XMEM_LATE_COMMIT' (default on): a later MEM_COMMIT inside a
/// 64 KiB-page placeholder reservation replaces the placeholder gaps it
/// spans (leaving mapped views and already-committed private pages in
/// place) instead of failing. Source: larpcity pull request 6901
/// (ExzoTikStyle). Off restores the plain host call exactly.
fn late_commit_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_XMEM_LATE_COMMIT"))
}

/// Wine 10 reports a run of equal protection from the queried address
/// instead of the full private allocation in MemoryRegionInfo.
fn wine_regions() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        larp_gpu::on_wine() && larp_core::switch_on("LARP_WINE_XMEM")
    });
    *ON
}

/// A section, and which of its pages are committed (a bit each, in order;
/// `commit`; all of them from the start in a section committed whole): once
/// committed through any view, a page is committed for all.
/// Then its bytes, which of its places hold a page, and whether it is the
/// alias pool's ([`alias_pool_pages`]): a view of such a section is not
/// committed when it is mapped.
struct Section(OwnedHandle, Box<[std::sync::atomic::AtomicU64]>, usize, Mutex<Places>, bool);

/// The count of pages the title asks for its alias pool, 0 when not known
/// ([`alias_pool_pages`]).
static ALIAS_POOL_PAGES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Pages of the alias pool committed for an access of title memory there.
static ALIAS_POOL_TOUCHED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The title's alias pool is the allocation of `count` physical pages (the
/// count the build's hooks gave the title in place of the console's). The
/// pool's targets and buffers live on the card only and neither the title
/// nor the layer reads or writes their bytes in title memory
/// (`larp_gpu::regions`), so its pages are a reserved section whose
/// views stay uncommitted: addresses for the title to place resources at,
/// and no memory. An access there all the same commits its page, with a
/// warning that counts them. Call before the title runs.
pub fn alias_pool_pages(count: usize) {
    // Read the switch here, in ordinary code, so its fault handler only loads it.
    let _ = larp_core::commit::survive_on();
    ALIAS_POOL_PAGES.store(count, std::sync::atomic::Ordering::Relaxed);
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn touched(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes the exception being dispatched.
        let r = unsafe { &*(*info).ExceptionRecord };
        if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS || r.NumberParameters < 2 || r.ExceptionInformation[0] > 1 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let at = r.ExceptionInformation[1];
        // Whether the page is the pool's is read from the host's own record
        // of it, with no lock: the mapping table is held across a whole
        // change of mapping, a wait for readers included, and a fault passed
        // on while it is held is one no later handler serves: the process
        // dies. A reserved page of a mapped view, outside a change of
        // mapping, is a page of the pool:
        // - only this module of the layer makes sections
        //   (`XMemAllocatePhysicalPages`), so a mapped view of ours is a
        //   view of physical pages (a reserved page of a mapped view made
        //   by another library in the process is committed as well, and
        //   warned of below as the pool's: the address it names tells);
        // - a section committed whole has no reserved page;
        // - a section made reserved because it could not be committed whole
        //   has every page of a view committed (`commit`) before the change
        //   that maps it ends, or the view is taken away again;
        // - during a change, a fault inside it is waited out by
        //   `larp_gpu::title_memory_remapping`'s handler, which is registered
        //   after this one (at the first change; this one before the title
        //   runs) and so is called first.
        // The state test also keeps a committed page, whatever protection
        // another part of the layer set on it, from being committed again
        // read-write: its fault is not this handler's.
        use windows_sys::Win32::System::Memory::{MEM_MAPPED, VirtualQuery};
        let page = at & !0xFFF;
        // SAFETY: MEMORY_BASIC_INFORMATION is plain data.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: queries the process's own address space into `info`.
        let known = unsafe { VirtualQuery(page as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } != 0;
        if !known || info.Type != MEM_MAPPED || info.State != MEM_RESERVE {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        // SAFETY: a reserved page of a view of the pool's reserved section.
        // The pool's pages are never marked in `Section`'s committed bits
        // (`commit` returns at once for the pool), so none is left unset here
        // for a later `commit` to trust.
        let commit_page = || unsafe { VirtualAlloc(page as *const c_void, 0x1000, MEM_COMMIT, PAGE_READWRITE) };
        let mut done = commit_page();
        if larp_core::commit::survive_on() {
            // Refused (the commit limit): again after a yield, a few times,
            // with no lock held and nothing allocated; then recorded for
            // the crash report, which this fault, passed on, ends in.
            for _ in 0..3 {
                if !done.is_null() {
                    break;
                }
                std::thread::yield_now();
                done = commit_page();
            }
            if done.is_null() {
                let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                larp_core::commit::record_failure(larp_core::commit::Subsystem::AliasPoolFault, page, 0x1000, code);
            }
        }
        if done.is_null() {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let n = ALIAS_POOL_TOUCHED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n <= 8 || n.is_power_of_two() {
            tracing::warn!(
                n,
                at = format_args!("{at:#x}"),
                code = format_args!("{:#x}", r.ExceptionAddress as usize),
                write = r.ExceptionInformation[0] == 1,
                "alias pool: the title accessed its memory, the page committed"
            );
        }
        EXCEPTION_CONTINUE_EXECUTION
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: a handler that reads the record it is given and commits
    // memory of a view of ours.
    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(touched));
    });
}


/// Which places of a section (64 KiB each, in order) hold a page, a bit
/// each, and where the search for a free one starts.
#[derive(Default)]
struct Places {
    taken: Vec<u64>,
    next: usize,
}

impl Section {
    /// Takes a place for a page: `wanted` if it is in the section and
    /// free, else the first free one. There is one for every page of the
    /// allocation, and none is given back.
    fn take(&self, wanted: Option<usize>) -> usize {
        let n = self.2 / PAGE;
        let mut places = self.3.lock().unwrap_or_else(|e| e.into_inner());
        if places.taken.is_empty() {
            places.taken = vec![0; n.div_ceil(64)];
        }
        let free = |places: &Places, i: usize| places.taken[i / 64] >> (i % 64) & 1 == 0;
        let at = match wanted.filter(|&i| i < n && free(&places, i)) {
            Some(i) => i,
            None => {
                while places.next < n && !free(&places, places.next) {
                    places.next += 1;
                }
                places.next.min(n.saturating_sub(1))
            }
        };
        places.taken[at / 64] |= 1 << (at % 64);
        at
    }
}

/// Where a page lives, or what a view starts with: a section and a page
/// index in it.
#[derive(Clone)]
struct Slice {
    section: Arc<Section>,
    index: usize,
}

/// A page the title holds: its section, and its place in it once it has
/// one ([`Physical::slice`]).
struct Page {
    section: Arc<Section>,
    place: Option<usize>,
}

#[derive(Default)]
struct Physical {
    next_page: usize,
    pages: HashMap<usize, Page>,
    /// The title's reservations that take physical pages, by base: their
    /// length ([`Physical::wanted`]).
    reservations: BTreeMap<usize, usize>,
    /// Full write-watched allocations made by replacing placeholders
    /// ('LARP_XMEM_LATE_COMMIT').
    private_commits: BTreeMap<usize, usize>,
    /// Whether the host reports placeholder reservations in region flags.
    reports_placeholders: bool,
    /// Mapped views by address: their length and what they show.
    views: BTreeMap<usize, (usize, Slice)>,
    /// The placeholders known to cover exactly a range (`map` needs no
    /// split there).
    placeholders: Placeholders,
}

/// Placeholders known to cover exactly `[start, start + len)`, by start:
/// what our own calls left behind. A view taken away with its placeholder
/// kept leaves one of exactly its range, and a split one of exactly the
/// range split out (and, if the placeholder split was known, one of exactly
/// each part left over on either side). The system never joins
/// placeholders on its own, and we never ask it to. A mapping, or anything
/// that makes a belief doubtful, forgets every placeholder it touches.
/// Belief is never trusted: a view mapped where a placeholder is believed
/// to be, and failing, is mapped again after the split the belief spared.
#[derive(Default)]
struct Placeholders(BTreeMap<usize, usize>);

/// Both maps contain disjoint allocations. Any overlap invalidates an
/// exact allocation record, including one starting before the new range.
fn forget_allocations(map: &mut BTreeMap<usize, usize>, base: usize, end: usize) {
    while let Some((&at, &size)) = map.range(..end).next_back() {
        if at < base && base - at >= size {
            break;
        }
        map.remove(&at);
    }
}


impl Placeholders {
    /// Whether `[base, base + len)` is known to be exactly one placeholder.
    fn exact(&self, base: usize, len: usize) -> bool {
        self.0.get(&base) == Some(&len)
    }

    /// Whether a placeholder is known to start at 'base'.
    fn starts(&self, base: usize) -> bool {
        self.0.contains_key(&base)
    }

    fn forget(&mut self, base: usize, len: usize) {
        forget_allocations(&mut self.0, base, base + len);
    }

    /// `[base, base + len)` is now exactly one placeholder: a view of it
    /// taken away with its placeholder kept.
    fn one(&mut self, base: usize, len: usize) {
        self.forget(base, len);
        self.0.insert(base, len);
    }

    /// `[base, base + len)` was split out of the placeholder holding it.
    fn split(&mut self, base: usize, len: usize) {
        let end = base + len;
        let holder = self
            .0
            .range(..=base)
            .next_back()
            .map(|(&at, &size)| (at, at + size))
            .filter(|&(_, past)| past >= end);
        self.one(base, len);
        if let Some((at, past)) = holder {
            if at < base {
                self.0.insert(at, base - at);
            }
            if past > end {
                self.0.insert(end, past - end);
            }
        }
    }
}

/// Whether stale reservation entries are pruned on reuse and successful
/// 32-bit release (`LARP_XMEM_STALE_RESERVATIONS`, default on; `0`/`off`
/// restores the old bookkeeping). Adapted from VODKA 3d4510e6 (which adapted
/// larp-more-better v0.8.0).
fn stale_reservations_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch_on("LARP_XMEM_STALE_RESERVATIONS");
        tracing::info!(
            on,
            "xmem: stale reservation entries are pruned on reuse and successful release (LARP_XMEM_STALE_RESERVATIONS)"
        );
        on
    })
}

/// Removes every entry overlapping `[base, end)` and reports it. Both maps
/// hold disjoint allocations, so only the predecessor can straddle `base`.
fn forget_overlaps(
    map: &mut BTreeMap<usize, usize>,
    base: usize,
    end: usize,
    mut removed: impl FnMut(usize, usize),
) {
    while let Some((&at, &size)) = map.range(..end).next_back() {
        if at < base && base - at >= size {
            break;
        }
        map.remove(&at);
        removed(at, size);
    }
}

impl Physical {
    /// The title can release placeholders directly through VirtualFree. A new
    /// reservation is proof that any overlapping predecessor is stale; also
    /// forget cached splits overlapping the new range (Tequila v0.5.x).
    fn insert_reservation(&mut self, base: usize, size: usize) {
        if stale_reservations_on()
            && let Some(end) = base.checked_add(size)
        {
            let mut removed = Vec::new();
            forget_overlaps(&mut self.reservations, base, end, |at, len| removed.push((at, len)));
            for (at, len) in removed {
                self.placeholders.forget(at, len);
            }
            self.placeholders.forget(base, size);
        }
        self.reservations.insert(base, size);
    }

    /// Remove the exact reservation once its host release succeeds, while the
    /// physical lock keeps reuse from registering the same address first.
    fn release_reservation(&mut self, base: usize, release: impl FnOnce() -> bool) {
        if release()
            && let Some(size) = self.reservations.remove(&base)
        {
            if stale_reservations_on() {
                self.placeholders.forget(base, size);
            }
        }
    }

    /// A release may cover just one piece of a reservation split by a
    /// mapping or private commit. Keep both surviving pieces usable.
    fn forget_range(&mut self, base: usize, len: usize) {
        let Some(end) = base.checked_add(len) else {
            return;
        };
        let first = self
            .reservations
            .range(..=base)
            .next_back()
            .filter(|&(&at, &size)| base - at < size)
            .map_or(base, |(&at, _)| at);
        while let Some((&at, &size)) = self.reservations.range(first..end).next_back() {
            self.reservations.remove(&at);
            if let Some(past) = at.checked_add(size)
                && past > end
            {
                self.reservations.insert(end, past - end);
            }
            if at < base {
                self.reservations.insert(at, base - at);
                break;
            }
        }
        self.placeholders.forget(base, len);
        forget_allocations(&mut self.private_commits, base, end);
    }

    /// Where `page` lives. A page gets its place in its section the first
    /// time it is asked for: `wanted` if that place is free, else the
    /// first free one. The title chooses which of an allocation's pages go
    /// where, and maps one allocation over a whole reservation in an order
    /// of its own (its graphics heap: the fourth region first); with the
    /// place taken from the address ([`Physical::wanted`]) the section
    /// follows the addresses, and memory that is consecutive for the
    /// title is consecutive in the section.
    fn slice(&mut self, page: usize, wanted: Option<usize>) -> Option<Slice> {
        let p = self.pages.get_mut(&page)?;
        let index = match p.place {
            Some(index) => index,
            None => {
                let index = p.section.take(wanted);
                p.place = Some(index);
                index
            }
        };
        Some(Slice { section: p.section.clone(), index })
    }

    /// Where `page` lives, if it has a place yet.
    fn placed(&self, page: usize) -> Option<Slice> {
        let p = self.pages.get(&page)?;
        Some(Slice { section: p.section.clone(), index: p.place? })
    }

    /// The place that keeps a page mapped at `address` in the order of
    /// the addresses: its distance in pages from the start of the
    /// reservation it is mapped into.
    fn wanted(&self, address: usize) -> Option<usize> {
        let (&base, &len) = self.reservations.range(..=address).next_back()?;
        (address - base < len).then(|| (address - base) / PAGE)
    }
}

static PHYSICAL: LazyLock<Mutex<Physical>> = LazyLock::new(|| {
    Mutex::new(Physical {
        // Page numbers are opaque to titles; 0 stays unused.
        next_page: 0x10_0000,
        ..Default::default()
    })
});

fn physical() -> MutexGuard<'static, Physical> {
    PHYSICAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// `count` is in and out (pages wanted, pages given); all or nothing here.
pub extern "system" fn XMemAllocatePhysicalPages(
    flags: u64,
    count: *mut usize,
    pages: *mut usize,
) -> BOOL {
    if count.is_null() || pages.is_null() {
        return 0;
    }
    // SAFETY: checked non-null.
    let n = unsafe { *count };
    let Some(size) = n.checked_mul(PAGE).filter(|&s| s > 0) else {
        return 0;
    };
    // A pagefile-backed section of `size` bytes, committed whole. Under
    // Wine it is a sparse file, free until touched; on Windows it is
    // charged to the commit limit at once, and the title asks for 6.1 GiB
    // at a time, which a busy host may not have (errors 1450, 1455): then a
    // reserved section, its pages committed when first mapped or written
    // (`commit`).
    let make = |kind| {
        // SAFETY: plain section creation.
        unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE | kind,
                (size as u64 >> 32) as u32,
                size as u32,
                std::ptr::null(),
            )
        }
    };
    let pool = n == ALIAS_POOL_PAGES.load(std::sync::atomic::Ordering::Relaxed);
    let mut handle = if pool { make(SEC_RESERVE) } else { make(SEC_COMMIT) };
    let whole = !pool && !handle.is_null();
    if !whole && !pool {
        let error = std::io::Error::last_os_error();
        if larp_core::commit::survive_on() && larp_core::commit::is_commitment_limit(&error) {
            let (refused, say) = commit_limit_hit(&PHYS_WHOLE_COMMIT_LIMIT);
            if say {
                tracing::warn!(
                    n,
                    %error,
                    refused,
                    "physical pages: a section could not be committed whole at the commit limit, made reserved with its pages committed as they are mapped (said at each power of two)"
                );
            }
        } else {
            tracing::warn!(
                n,
                %error,
                "physical pages: a section could not be committed whole, made reserved with its pages committed as they are mapped"
            );
        }
        handle = make(SEC_RESERVE);
    }
    if handle.is_null() {
        let error = std::io::Error::last_os_error();
        if larp_core::commit::survive_on() && larp_core::commit::is_commitment_limit(&error) {
            larp_core::commit::record_failure(
                larp_core::commit::Subsystem::PhysicalPages,
                0,
                size,
                larp_core::commit::ERROR_COMMITMENT_LIMIT,
            );
            let (refused, say) = commit_limit_hit(&PHYS_ALLOC_COMMIT_LIMIT);
            if !PHYS_COMMIT_LIMIT_SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                larp_loader::log_crash(&larp_core::commit::format_limit_message(
                    "physical pages",
                    size,
                    &error,
                    larp_core::commit::system_commit_mib(),
                ));
            } else if say {
                tracing::warn!(n, size, %error, refused, "XMemAllocatePhysicalPages: refused at the commit limit (said at each power of two)");
            }
        } else {
            tracing::warn!(n, %error, "XMemAllocatePhysicalPages: failed");
        }
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
        return 0;
    }
    tracing::debug!(
        n,
        flags = format_args!("{flags:#x}"),
        "XMemAllocatePhysicalPages: allocated"
    );
    // Every page of a section committed whole is committed.
    let committed = (0..n.div_ceil(64)).map(|_| std::sync::atomic::AtomicU64::new(if whole { u64::MAX } else { 0 })).collect();
    // SAFETY: CreateFileMappingW returned a fresh, non-null handle; the last
    // page or mapped view to release its Arc closes it.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    let section = Arc::new(Section(handle, committed, size, Mutex::default(), pool));
    let mut physical = physical();
    let first = physical.next_page;
    physical.next_page += n * FRAMES;
    for index in 0..n {
        let number = first + index * FRAMES;
        physical.pages.insert(number, Page { section: section.clone(), place: None });
        // SAFETY: the title passes room for `n` page numbers.
        unsafe { pages.add(index).write(number) };
    }
    1
}

/// Page numbers count 4 KiB frames, so a 64 KiB page's is a multiple of
/// 16: the title keeps them as 21-bit `number >> 4` and rebuilds
/// them with `<< 4` (128 GiB of pages at most).
const FRAMES: usize = PAGE >> 12;

/// Pages still mapped stay readable through their views until unmapped.
pub extern "system" fn XMemFreePhysicalPages(n: usize, pages: *const usize) -> BOOL {
    if pages.is_null() {
        return 0;
    }
    let mut physical = physical();
    for i in 0..n {
        // SAFETY: the title passes `n` page numbers.
        physical.pages.remove(&unsafe { *pages.add(i) });
    }
    1
}

/// Maps `n` pages at `address`, in place of what is mapped there; null
/// `pages` unmaps. Returns `address`, or null if a page or the host fails.
pub extern "system" fn XMemMapPhysicalPages(
    address: *mut c_void,
    n: usize,
    pages: *const usize,
) -> *mut c_void {
    let base = address as usize;
    if map_overflow_check() && physical_mapping_end(base, n).is_none() {
        return std::ptr::null_mut();
    }
    #[cfg(feature = "diagnostics")]
    count_change(n, !pages.is_null());
    let mut physical = physical();
    // Pages already shown where the title maps them are left as they are.
    // Each change of mapping takes whole views away and maps them again,
    // and under Wine each of those holds the lock over the process's memory
    // map across wineserver requests, which every write-watch asking and
    // protection change of ours waits for. Pages that stay where they are
    // show the same bytes: nothing is told to the GPU side either.
    if !pages.is_null() && n > 0 {
        // SAFETY: the title passes `n` page numbers.
        let wanted = unsafe { std::slice::from_raw_parts(pages, n) };
        if shown_already(&physical, base, wanted) {
            larp_gpu::mapping_note(3, n as u64);
            return address;
        }
    }
    // Until the pages are mapped again: `unmap` takes whole views away and
    // maps what stays of them again, and a mapped view is a reservation
    // until it is committed. A read of title memory in place must not fall
    // into that gap (`larp_gpu::title_memory_remapping`); reads of other
    // bytes go on.
    //
    // The table is held across that wait, so a change that waits for a
    // reader in place stops every other mapping call (and `mapped_pages`
    // gives nothing) until the read ends. What that costs is the log's
    // "ms of them waiting for reads in place" on the line of changes of
    // title memory's mapping. No exception handler needs the table
    // (`alias_pool_pages`), so a fault never waits on it. When
    // that figure is no longer zero, the steps that lift it: under the table,
    // compute the range and whether it is shown already; let the table go;
    // wait for the readers holding nothing; take the table again and compute
    // the range again; go on if it lies inside the range waited for, else
    // wait again over the union of the two. The lock order is then the
    // spans' wait before the table, never the table and then the wait.
    let (from, to) = reach(&physical, base, n * PAGE);
    let (from, to) = if pages.is_null() { (from, to) } else { joins(&physical, from, to) };
    let _changing = larp_gpu::title_memory_remapping(from, to - from);
    unmap(&mut physical, base, n * PAGE);
    if pages.is_null() {
        return address;
    }
    // SAFETY: the title passes `n` page numbers.
    let pages = unsafe { std::slice::from_raw_parts(pages, n) };
    // Pages mapped for the first time take their places by their
    // addresses (`Physical::slice`).
    let wanted = physical.wanted(base);
    for (k, page) in pages.iter().enumerate() {
        physical.slice(*page, wanted.map(|w| w + k));
    }
    let mut i = 0;
    while i < n {
        let Some(first) = physical.placed(pages[i]) else {
            tracing::warn!(page = pages[i], "XMemMapPhysicalPages: unknown page");
            return std::ptr::null_mut();
        };
        // One view per run of consecutive slices of one section.
        let run = 1 + pages[i + 1..]
            .iter()
            .zip(1..)
            .take_while(|&(page, k)| {
                physical.placed(*page).is_some_and(|s| {
                    Arc::ptr_eq(&s.section, &first.section) && s.index == first.index + k
                })
            })
            .count();
        if let Some(next) = pages.get(i + run).and_then(|page| physical.placed(*page)) {
            let why = if Arc::ptr_eq(&next.section, &first.section) {
                larp_gpu::ViewShort::Place
            } else {
                larp_gpu::ViewShort::Section
            };
            larp_gpu::title_memory_view_short(why, 1);
        }
        if !map_joined(&mut physical, base + i * PAGE, run * PAGE, first) {
            return std::ptr::null_mut();
        }
        i += run;
    }
    address
}

#[cfg(feature = "diagnostics")]
thread_local! {
    /// Whether the thread is in `XMemMapPhysicalPagesScatter`.
    static IN_SCATTER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Diagnostics: an `XMemMapPhysicalPages` call of `n` pages, mapping them
/// (`map`) or clearing them, counted by who called: the scattered mapping,
/// or the title from where it returns to (taken from the stack; first frame
/// skipped is this function, the second `XMemMapPhysicalPages`).
#[cfg(feature = "diagnostics")]
#[inline(never)]
fn count_change(n: usize, map: bool) {
    let origin = if IN_SCATTER.get() {
        larp_gpu::MappingOrigin::Scatter
    } else {
        use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
        let mut frame = std::ptr::null_mut();
        // SAFETY: room for one frame.
        let found = unsafe { RtlCaptureStackBackTrace(2, 1, &mut frame, std::ptr::null_mut()) } == 1;
        larp_gpu::MappingOrigin::Title {
            at: if found { frame as usize } else { 0 },
            image: crate::runtime::main_image().unwrap_or(0),
        }
    };
    larp_gpu::mapping_change(origin, map, n as u64);
}

/// For the alias pool's layout on the host and its diagnostics line
/// (`larp_gpu::regions::pool_pages`, `log_pool`): each 64 KiB page of `[from, to)` a view shows now, as its address and
/// the physical page it shows, named by its section and its place there
/// ([`Physical::slice`]: one place for each page, kept while the page
/// lives). The views are what is mapped, so nothing more is kept for it.
/// `false`, with nothing listed, while a mapping call holds the table: the
/// askers hold locks of `larp_gpu`'s and do not wait for one (a mapping
/// call waits for the title memory's readers under the table's lock).
fn mapped_pages(from: usize, to: usize, out: &mut Vec<(usize, [usize; 2])>) -> bool {
    let physical = match PHYSICAL.try_lock() {
        Ok(physical) => physical,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return false,
    };
    let first = physical
        .views
        .range(..=from)
        .next_back()
        .filter(|(base, (len, _))| **base + len > from)
        .map_or(from, |(&base, _)| base);
    for (&base, (len, slice)) in physical.views.range(first..to) {
        let section = Arc::as_ptr(&slice.section) as usize;
        let mut at = if base < from { base + (from - base).next_multiple_of(PAGE) } else { base };
        while at < (base + len).min(to) {
            out.push((at, [section, slice.index + (at - base) / PAGE]));
            at += PAGE;
        }
    }
    true
}

/// Whether every page of `pages` is shown at `base` on, page after page, by
/// the views mapped now: mapping them there again changes nothing.
fn shown_already(physical: &Physical, base: usize, pages: &[usize]) -> bool {
    pages.iter().enumerate().all(|(k, page)| {
        let at = base + k * PAGE;
        let Some(want) = physical.placed(*page) else {
            return false;
        };
        physical
            .views
            .range(..=at)
            .next_back()
            .filter(|(start, (size, _))| at < *start + size)
            .is_some_and(|(start, (_, slice))| {
                Arc::ptr_eq(&slice.section, &want.section) && slice.index + (at - start) / PAGE == want.index
            })
    })
}

// Reuse the per-call `shown` snapshot instead of allocating a Vec for every
// scatter mapping call (larpcity #655). Keep scratch only for requests up to
// this limit so an unusually large batch does not pin a large buffer for the
// thread lifetime.
const SCATTER_SHOWN_RETAIN_LIMIT: usize = 1 << 17;
thread_local! {
    static SCATTER_SHOWN: std::cell::RefCell<Vec<bool>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Runs `f` with reusable per-thread storage for the scatter `shown` snapshot.
/// A nested call falls back to temporary storage rather than panicking or
/// overwriting the outer call's snapshot.
fn with_scatter_shown<R>(n: usize, f: impl FnOnce(&mut Vec<bool>) -> R) -> R {
    if n > SCATTER_SHOWN_RETAIN_LIMIT {
        let mut shown = vec![false; n];
        return f(&mut shown);
    }
    SCATTER_SHOWN.with(|scratch| match scratch.try_borrow_mut() {
        Ok(mut shown) => {
            shown.clear();
            shown.resize(n, false);
            f(&mut shown)
        }
        Err(_) => {
            let mut shown = vec![false; n];
            f(&mut shown)
        }
    })
}

/// One page at each address; null `pages`, or a page number 0, unmaps
/// (the title passes 0 for addresses to clear).
pub extern "system" fn XMemMapPhysicalPagesScatter(
    addresses: *const *mut c_void,
    n: usize,
    pages: *const usize,
) -> BOOL {
    if addresses.is_null() {
        return 0;
    }
    // Addresses that follow one another and are all mapped or all cleared
    // go to `XMemMapPhysicalPages` as one run: one view for the pages that
    // also follow one another in their section, one call to take a run
    // away. A view per page made tens of thousands of views, and under
    // Wine every view mapped or taken away costs a walk of the server's
    // list of them all, under the lock over the process's memory map (0.3
    // to 0.4 ms each with the world loaded). Windows cannot cut
    // a mapped view, so a later change of one page of a run takes its view
    // away whole and maps the rest again; a title thread touching the rest
    // in that moment faults, waits and goes on
    // (`larp_gpu::title_memory_remapping`'s handler).
    #[cfg(feature = "diagnostics")]
    {
        // SAFETY: the title passes `n` addresses and, unless null, `n` pages.
        let (addresses, pages) = unsafe {
            (std::slice::from_raw_parts(addresses, n), (!pages.is_null()).then(|| std::slice::from_raw_parts(pages, n)))
        };
        let clear = |i: usize| pages.is_none_or(|p| p[i] == 0);
        let runs = (0..n)
            .filter(|&i| i == 0 || addresses[i] as usize != addresses[i - 1] as usize + PAGE || clear(i) != clear(i - 1))
            .count();
        larp_gpu::mapping_note(0, 1);
        larp_gpu::mapping_note(1, n as u64);
        larp_gpu::mapping_note(2, runs as u64);
    }
    // The runs' calls below are counted as the scattered mapping's.
    #[cfg(feature = "diagnostics")]
    let _scattering = {
        struct Scattering;
        impl Drop for Scattering {
            fn drop(&mut self) {
                IN_SCATTER.set(false);
            }
        }
        IN_SCATTER.set(true);
        Scattering
    };
    // SAFETY: the title passes `n` addresses and, unless null, `n` pages.
    let address = |i: usize| unsafe { *addresses.add(i) };
    // SAFETY: as above.
    let clear = |i: usize| pages.is_null() || unsafe { *pages.add(i) } == 0;
    // Pages shown already where the title maps them stay out of the runs
    // (a run with one of them inside would be taken away and mapped again
    // whole, a gap over a page that does not change).
    with_scatter_shown(n, |shown| {
        {
            let physical = physical();
            for i in 0..n {
                // SAFETY: inside the title's `n` pages.
                shown[i] = !clear(i)
                    && shown_already(&physical, address(i) as usize, unsafe { std::slice::from_raw_parts(pages.add(i), 1) });
            }
        }
        let mut i = 0;
        while i < n {
            if shown[i] {
                larp_gpu::mapping_note(3, 1);
                i += 1;
                continue;
            }
            let mut run = 1;
            while i + run < n
                && !shown[i + run]
                && address(i + run) as usize == address(i) as usize + run * PAGE
                && clear(i + run) == clear(i)
            {
                run += 1;
            }
            // SAFETY: inside the title's `n` pages.
            let page = if clear(i) { std::ptr::null() } else { unsafe { pages.add(i) } };
            if XMemMapPhysicalPages(address(i), run, page).is_null() {
                return 0;
            }
            i += run;
        }
        1
    })
}

/// The most a view grows to by joining its neighbours ([`map_joined`]). A
/// view is taken away and mapped again whole for every page that joins it
/// and for every page of it the title changes, and for that moment none of
/// it is mapped.
const VIEW_MOST: usize = 64 * PAGE;

/// Whether a mapping joins the live views beside it ([`map_joined`]), from
/// `LARP_VIEW_JOIN` and whether the host is Apple Wine: as asked, else
/// disabled on Apple Wine and enabled on every other host. From `mathiash98/vodka-macos`
/// `d36398fe` (after `zzoko/larp-macos` patch
/// `0010-view-join-off-loading-crash.patch`).
fn join_policy(macos: bool, setting: Option<&str>) -> bool {
    match setting {
        Some("0") => false,
        Some("1") => true,
        _ => !macos,
    }
}

fn join_live_views() -> bool {
    static JOIN: OnceLock<bool> = OnceLock::new();
    *JOIN.get_or_init(|| {
        let macos = larp_core::virtual_cpu::process().apple_wine();
        let enabled = join_policy(macos, std::env::var("LARP_VIEW_JOIN").ok().as_deref());
        tracing::info!(macos, enabled, "joining live views (LARP_VIEW_JOIN)");
        enabled
    })
}

/// [`map`], after joining the view to its neighbours: where the view that
/// ends at `base` shows the places just before `slice`'s in the same
/// section, or the view that starts at the range's end those just after,
/// that view is taken away and one view is mapped over both, up to
/// [`VIEW_MOST`]. So the views follow the places whatever the order the
/// title maps its pages in: its pool at start-up goes page by page, 47,380
/// calls, and one view a page left as many views for the system to keep,
/// which under Wine every later change of mapping walks (the server's list
/// of a process's views: 0.3 to 0.4 ms a call with 50,000 of them,
/// in two runs). The caller's change of mapping holds the neighbours
/// too ([`joins`]).
fn map_joined(physical: &mut Physical, mut base: usize, mut len: usize, mut slice: Slice) -> bool {
    let fresh = (base, base + len);
    if !join_live_views() {
        return map(physical, base, len, slice, fresh);
    }
    let mut joined = 0;
    if let Some((&at, (size, s))) = physical.views.range(..base).next_back()
        && at + size == base
        && size + len <= VIEW_MOST
        && Arc::ptr_eq(&s.section, &slice.section)
        && s.index + size / PAGE == slice.index
    {
        let (size, s) = (*size, s.clone());
        lift(physical, at);
        (base, len, slice) = (at, len + size, s);
        joined += 1;
    }
    if let Some((size, s)) = physical.views.get(&(base + len))
        && size + len <= VIEW_MOST
        && Arc::ptr_eq(&s.section, &slice.section)
        && s.index == slice.index + len / PAGE
    {
        let size = *size;
        lift(physical, base + len);
        len += size;
        joined += 1;
    }
    if joined > 0 {
        larp_gpu::title_memory_view_short(larp_gpu::ViewShort::Joined, joined);
        // One placeholder under the view to be: `map` then maps at once.
        join(physical, base, len);
    }
    map(physical, base, len, slice, fresh)
}

/// The bytes a mapping of `[from, to)` changes with the neighbours
/// [`map_joined`] may join: the view ending at `from` and the one starting
/// at `to`, where they could still grow.
fn joins(physical: &Physical, from: usize, to: usize) -> (usize, usize) {
    let mut reach = (from, to);
    if let Some((&at, &(size, _))) = physical.views.range(..from).next_back()
        && at + size == from
        && size < VIEW_MOST
    {
        reach.0 = at;
    }
    if let Some(&(size, _)) = physical.views.get(&to)
        && size < VIEW_MOST
    {
        reach.1 = to + size;
    }
    reach
}

/// Takes the whole view at `at` away, to be mapped again at once as part
/// of a longer one: what it shows does not change, and the GPU side is
/// told so (`larp_gpu::title_memory_view_again`: as for what stays of a
/// view `unmap` cuts).
fn lift(physical: &mut Physical, at: usize) {
    let Some((size, _)) = physical.views.remove(&at) else {
        return;
    };
    larp_gpu::title_memory_view_again(at, size);
    // SAFETY: a view we mapped; it becomes a placeholder again.
    let unmapped = larp_gpu::mapping_call(true, || unsafe {
        UnmapViewOfFile2(GetCurrentProcess(), MEMORY_MAPPED_VIEW_ADDRESS { Value: at as *mut c_void }, MEM_PRESERVE_PLACEHOLDER)
    });
    if unmapped != 0 {
        physical.placeholders.one(at, size);
    }
    larp_gpu::title_memory_view_call(false, size / PAGE, physical.views.len());
}

/// Joins the placeholders `[base, base + len)` lies over into one of
/// exactly that range: its first and last page are split out of the
/// placeholders that hold them, which makes the range's ends placeholder
/// ends, and those between are joined. Whether it is one now. None of that
/// asks the server anything under Wine.
fn join(physical: &mut Physical, base: usize, len: usize) -> bool {
    if physical.placeholders.exact(base, len) {
        return true;
    }
    for edge in [base, base + len - PAGE] {
        // SAFETY: splits a placeholder around one page (failing harmlessly
        // when the page is the whole placeholder); acts only on
        // placeholders.
        let split = larp_gpu::mapping_call_of(
            larp_gpu::MappingCall::Split,
            || unsafe { VirtualFree(edge as *mut c_void, PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) != 0 },
            |&split| split,
        );
        if split {
            physical.placeholders.split(edge, PAGE);
        }
    }
    // SAFETY: joins placeholders that lie side by side over exactly the
    // range; fails and changes nothing otherwise.
    let joined = larp_gpu::mapping_call_of(
        larp_gpu::MappingCall::Split,
        || unsafe { VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS) != 0 },
        |&joined| joined,
    );
    if joined {
        physical.placeholders.one(base, len);
    }
    joined
}

fn query_region(at: usize) -> Option<MEMORY_BASIC_INFORMATION> {
    use windows_sys::Win32::System::Memory::VirtualQuery;
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: queries our own address space into 'info'.
    let known = unsafe {
        VirtualQuery(
            at as *const c_void,
            &mut info,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    } != 0;
    known.then_some(info)
}

/// The full allocation, even if its pages have different protections or
/// commitment states. VirtualQuery alone cannot identify a placeholder.
fn allocation_region(at: usize) -> Option<WIN32_MEMORY_REGION_INFORMATION> {
    use windows_sys::Win32::System::Memory::{MemoryRegionInfo, QueryVirtualMemoryInformation};
    let mut region = WIN32_MEMORY_REGION_INFORMATION::default();
    // SAFETY: query this process into the matching, fully sized region buffer.
    let ok = unsafe {
        QueryVirtualMemoryInformation(
            GetCurrentProcess(),
            at as *const c_void,
            MemoryRegionInfo,
            (&raw mut region).cast(),
            size_of::<WIN32_MEMORY_REGION_INFORMATION>(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(region)
}

fn is_placeholder(region: &WIN32_MEMORY_REGION_INFORMATION) -> bool {
    // MemoryRegionInformation.PlaceholderReservation, unnamed in the Win32 binding.
    const PLACEHOLDER_RESERVATION: u32 = 1 << 8;
    // SAFETY: Flags is the integer representation of the region's bit field.
    unsafe { region.Anonymous.Flags & PLACEHOLDER_RESERVATION != 0 }
}

fn region_bytes(info: &MEMORY_BASIC_INFORMATION, at: usize, end: usize) -> Option<usize> {
    let past = (info.BaseAddress as usize).checked_add(info.RegionSize)?;
    past.min(end).checked_sub(at)
}

/// A Windows allocation is contiguous and every part has the same
/// AllocationBase. On Wine verify its last byte and the next boundary, even
/// if one run happens to match the old size. Never trust the table alone.
fn exact_private_extent(
    base: usize,
    tracked: usize,
    reported: usize,
    wine: bool,
    mut owner: impl FnMut(usize) -> Option<usize>,
) -> bool {
    if !wine {
        return tracked == reported;
    }
    let Some(end) = base.checked_add(tracked) else {
        return false;
    };
    reported > 0
        && reported <= tracked
        && owner(end - 1) == Some(base)
        && owner(end).is_some_and(|next| next != base)
}

/// Capture the allocation error here: splitting, joining and rolling back
/// placeholders all call VirtualFree and can change the thread's last error.
fn commit_private(span: &Range<usize>, kind: u32, protect: u32) -> Result<(), u32> {
    // SAFETY: fixed addresses only. Windows checks the reservation and,
    // for a replacement, requires an exact placeholder.
    unsafe {
        let at = VirtualAlloc2(
            GetCurrentProcess(),
            span.start as *const c_void,
            span.len(),
            kind | MEM_COMMIT,
            protect,
            std::ptr::null_mut(),
            0,
        );
        if at.is_null() {
            Err(GetLastError())
        } else {
            Ok(())
        }
    }
}

/// An unhooked release can leave an ordinary allocation at precisely the
/// old base and size. Probe one byte without resetting the GPU's dirty bits.
fn write_watched(allocation: usize) -> bool {
    let mut page = std::ptr::null_mut();
    let mut count = 1;
    let mut granularity = 0;
    // SAFETY: the kernel validates the address. One byte can report at most
    // one dirty page, and the remaining outputs are local to this call.
    unsafe {
        GetWriteWatch(
            0,
            allocation as *const c_void,
            1,
            &mut page,
            &mut count,
            &mut granularity,
        ) == 0
    }
}

/// Prior host state of an already-private subspan before a late commit walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PriorState {
    Decommitted,
    Committed { protect: u32 },
}

/// Private subspan within a placeholder reservation and the state to restore
/// if a later step in 'commit_ranges_with' fails.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PrivateSpan {
    range: Range<usize>,
    prior: PriorState,
}

/// A fixed-address commit inside a physical reservation. None leaves
/// ordinary reservations to VirtualAlloc2.
#[cfg(test)]
fn commit_placeholders(base: usize, len: usize, protect: u32) -> Option<Result<(), u32>> {
    commit_placeholders_with(base, len, protect, commit_private)
}

/// 'commit_placeholders' with an injectable private-span commit operation.
fn commit_placeholders_with(
    base: usize,
    len: usize,
    protect: u32,
    commit_span: impl FnMut(&Range<usize>, u32, u32) -> Result<(), u32>,
) -> Option<Result<(), u32>> {
    let mut physical = physical();
    let (&start, &size) = physical.reservations.range(..=base).next_back()?;
    if base - start >= size {
        return None;
    }
    let invalid = || Some(Err(ERROR_INVALID_ADDRESS));
    let Some(end) = base.checked_add(len) else {
        return invalid();
    };
    if len == 0 {
        return invalid();
    }

    let aligned = base.is_multiple_of(PAGE) && len.is_multiple_of(PAGE) && end - start <= size;
    // Keep mappings in place, including a view starting before the request.
    // A previous commit may already have filled part of a gap with private
    // pages. Never split or release those, even on a failed retry.
    let mut gaps: Vec<Range<usize>> = Vec::new();
    let mut private = Vec::new();
    let mut views = Vec::new();
    let mut at = base;
    while at < end {
        let Some(info) = query_region(at) else {
            return invalid();
        };
        let allocation = info.AllocationBase as usize;
        if info.Type != MEM_PRIVATE
            && (info.Type != MEM_MAPPED || !physical.views.contains_key(&allocation))
        {
            // The unhooked release path can leave a hole or an unrelated mapping.
            if let Some((&old, &len)) = physical.private_commits.range(..=at).next_back()
                && at - old < len
            {
                physical.forget_range(old, len);
            }
            return if at == base { None } else { invalid() };
        }
        let mut placeholder = false;
        if info.Type == MEM_PRIVATE {
            let Some(region) = allocation_region(at) else {
                return invalid();
            };
            if region.AllocationBase != info.AllocationBase {
                // The allocation changed between the two host queries.
                return invalid();
            }
            placeholder = info.State == MEM_RESERVE
                && info.AllocationProtect == PAGE_NOACCESS
                && if physical.reports_placeholders {
                    is_placeholder(&region)
                } else {
                    physical.placeholders.starts(allocation)
                };
            if placeholder {
                physical.private_commits.remove(&allocation);
            } else if !physical.private_commits.get(&allocation).is_some_and(|&len| {
                exact_private_extent(allocation, len, region.RegionSize, wine_regions(), |address| {
                    query_region(address).map(|info| info.AllocationBase as usize)
                })
            })
                || !write_watched(allocation)
            {
                // Only an ordinary host call starting here may commit this
                // allocation. A walk from a neighbour must leave it untouched.
                physical.forget_range(allocation, region.RegionSize);
                return if at == base { None } else { invalid() };
            }
            // Without the host flag, a successful plain commit proves reuse.
            // A real placeholder rejects it without changing its state.
            if placeholder
                && at == base
                && !physical.reports_placeholders
                && end - allocation <= region.RegionSize
                && commit_private(&(base..end), 0, protect).is_ok()
            {
                physical.forget_range(allocation, region.RegionSize);
                return Some(Ok(()));
            }
        }
        if !aligned {
            return if at == base && !placeholder {
                None
            } else {
                invalid()
            };
        }
        // A guard on a system page can split VirtualQuery's report inside
        // one view. The section still spans the entire mapping.
        if info.Type == MEM_MAPPED
            && let Some((size, slice)) = physical.views.get(&allocation)
            && at - allocation < *size
        {
            let bytes = (size - (at - allocation)).min(end - at);
            let Some(index) = slice.index.checked_add((at - allocation) / PAGE) else {
                return invalid();
            };
            let part = Slice {
                section: slice.section.clone(),
                index,
            };
            views.push((at..at + bytes, part));
            at += bytes;
            continue;
        }
        let Some(bytes) = region_bytes(&info, at, end) else {
            return invalid();
        };
        if info.Type != MEM_PRIVATE || bytes == 0 {
            return invalid();
        }
        if placeholder {
            if !at.is_multiple_of(PAGE) || !bytes.is_multiple_of(PAGE) {
                return invalid();
            }
            if let Some(last) = gaps.last_mut()
                && last.end == at
            {
                last.end += bytes;
            } else {
                gaps.push(at..at + bytes);
            }
        } else if info.State == MEM_RESERVE {
            // A protection change or decommit can split a private allocation
            // at a system page inside a console page.
            private.push(PrivateSpan {
                range: at..at + bytes,
                prior: PriorState::Decommitted,
            });
        } else if info.State == MEM_COMMIT {
            private.push(PrivateSpan {
                range: at..at + bytes,
                prior: PriorState::Committed {
                    protect: info.Protect,
                },
            });
        } else {
            return invalid();
        }
        at += bytes;
    }
    let done = commit_ranges_with(
        &mut physical,
        &gaps,
        &private,
        &views,
        protect,
        commit_span,
        commit,
    );
    Some(done)
}

/// Commit views last: section commits are shared by all aliases and cannot
/// be undone. Only this call's replacements can be returned to placeholders.
#[cfg(test)]
fn commit_ranges(
    physical: &mut Physical,
    gaps: &[Range<usize>],
    private: &[PrivateSpan],
    views: &[(Range<usize>, Slice)],
    protect: u32,
) -> Result<(), u32> {
    commit_ranges_with(physical, gaps, private, views, protect, commit_private, commit)
}

/// 'commit_ranges' with injectable span and view commit operations; rolls
/// back any committed/reprotected private spans and newly replaced placeholder
/// gaps in reverse order while preserving the failing Win32 error code.
fn commit_ranges_with(
    physical: &mut Physical,
    gaps: &[Range<usize>],
    private: &[PrivateSpan],
    views: &[(Range<usize>, Slice)],
    protect: u32,
    mut commit_span: impl FnMut(&Range<usize>, u32, u32) -> Result<(), u32>,
    mut commit_view: impl FnMut(usize, usize, &Slice) -> bool,
) -> Result<(), u32> {
    let mut made = 0;
    let mut result = Ok(());
    for gap in gaps {
        let replaced = replace_placeholder(physical, gap.start, gap.len(), || {
            result = commit_span(gap, MEM_RESERVE | MEM_REPLACE_PLACEHOLDER | MEM_WRITE_WATCH, protect);
            result.is_ok()
        });
        if !replaced {
            break;
        }
        physical.private_commits.insert(gap.start, gap.len());
        made += 1;
    }
    let mut committed_private = 0;
    if result.is_ok() {
        for span in private {
            if let Err(err) = commit_span(&span.range, 0, protect) {
                result = Err(err);
                break;
            }
            committed_private += 1;
        }
    }
    if result.is_ok() {
        for (span, slice) in views {
            if !commit_view(span.start, span.len(), slice) {
                // SAFETY: the section commit restored this thread's error.
                result = Err(unsafe { GetLastError() });
                break;
            }
        }
    }
    let Err(error) = result else { return Ok(()) };
    for span in private[..committed_private].iter().rev() {
        match span.prior {
            PriorState::Decommitted => {
                // SAFETY: 'span.range' was in MEM_RESERVE (decommitted) inside a
                // tracked private allocation and was committed above; re-decommitting
                // restores its prior uncommitted state.
                if unsafe { VirtualFree(span.range.start as *mut c_void, span.range.len(), MEM_DECOMMIT) } == 0 {
                    let error = std::io::Error::last_os_error();
                    static WARN: std::sync::Once = std::sync::Once::new();
                    WARN.call_once(|| tracing::warn!(%error, "XMemVirtualAlloc: decommitting a rolled-back span failed (said once)"));
                }
            }
            PriorState::Committed { protect: prior_protect } if prior_protect != protect => {
                let mut unused = 0;
                // SAFETY: 'span.range' is committed private memory whose protection was
                // changed to 'protect' above; restoring 'prior_protect' reverts it.
                if unsafe { VirtualProtect(span.range.start as *const c_void, span.range.len(), prior_protect, &mut unused) } == 0 {
                    let error = std::io::Error::last_os_error();
                    static WARN: std::sync::Once = std::sync::Once::new();
                    WARN.call_once(|| tracing::warn!(%error, "XMemVirtualAlloc: restoring protection on rollback failed (said once)"));
                }
            }
            PriorState::Committed { .. } => {}
        }
    }
    for old in gaps[..made].iter().rev() {
        // SAFETY: our private allocation, still held in full. Preserving
        // its placeholder requires the exact size, unlike a plain release.
        if unsafe { VirtualFree(old.start as *mut c_void, old.len(), MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) } != 0 {
            physical.private_commits.remove(&old.start);
            physical.placeholders.one(old.start, old.len());
        } else {
            let error = std::io::Error::last_os_error();
            static WARN: std::sync::Once = std::sync::Once::new();
            WARN.call_once(|| tracing::warn!(%error, "XMemVirtualAlloc: restoring a placeholder failed (said once)"));
        }
    }
    // SAFETY: rollback calls above may overwrite the calling thread's error.
    unsafe { SetLastError(error) };
    Err(error)
}

/// Replaces exactly one placeholder with a view or private memory, splitting
/// or joining as needed.
fn replace_placeholder(
    physical: &mut Physical,
    base: usize,
    len: usize,
    mut replace: impl FnMut() -> bool,
) -> bool {
    // Where the range is known to be exactly one placeholder (a page mapped
    // before and taken away since: every mapping of it after the first), a
    // split would fail and change nothing: the view is mapped without one.
    // If that fails the belief was wrong; it is forgotten and the mapping
    // goes on as it would have: split, map.
    let was_exact = physical.placeholders.exact(base, len);
    if was_exact {
        larp_gpu::mapping_note(4, 1);
        if replace() {
            physical.placeholders.forget(base, len);
            return true;
        }
        larp_gpu::mapping_note(5, 1);
        physical.placeholders.forget(base, len);
    }
    // SAFETY: split out the requested range. A split can fail harmlessly
    // when the range is the whole placeholder or lies over several.
    let split = larp_gpu::mapping_call_of(
        larp_gpu::MappingCall::Split,
        || unsafe {
            VirtualFree(
                base as *mut c_void,
                len,
                MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER,
            ) != 0
        },
        |&split| split,
    );
    if split {
        physical.placeholders.split(base, len);
    }
    // A range of several pages may lie over several placeholders (pages
    // taken away one by one leave one each, and the split above only works
    // inside one): they are joined into one, which the view replaces.
    let done = replace() || (len > PAGE && join(physical, base, len) && replace());
    if done {
        physical.placeholders.forget(base, len);
    } else if !split && was_exact {
        // SAFETY: preserve the calling thread's mapping error across the query.
        let error = unsafe { GetLastError() };
        if query_region(base).is_some_and(|info| {
            info.AllocationBase as usize == base
                && info.RegionSize == len
                && info.Type == MEM_PRIVATE
                && info.State == MEM_RESERVE
                && info.AllocationProtect == PAGE_NOACCESS
        }) {
            // Hosts without the placeholder bit need this record on retry.
            physical.placeholders.one(base, len);
        }
        // SAFETY: restore only this thread's error.
        unsafe { SetLastError(error) };
    }
    done
}

/// The 'LARP_XMEM_LATE_COMMIT' form of 'map': the placeholder replace is
/// factored through 'replace_placeholder'.
fn map_replaced(
    physical: &mut Physical,
    base: usize,
    len: usize,
    slice: Slice,
    fresh: (usize, usize),
) -> bool {
    // SAFETY: maps the section in place of the placeholder that is exactly
    // the range; changes nothing where there is none.
    let mapped = replace_placeholder(physical, base, len, || {
        larp_gpu::mapping_call(false, || unsafe {
            MapViewOfFile3(
                slice.section.0.as_raw_handle(),
                GetCurrentProcess(),
                base as *const c_void,
                (slice.index * PAGE) as u64,
                len,
                MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                std::ptr::null_mut(),
                0,
            )
        })
        .Value as usize
            == base
    });
    // Still not: page by page, each inside the placeholder that holds it.
    if !mapped && len > PAGE {
        larp_gpu::title_memory_view_short(larp_gpu::ViewShort::Placeholders, len / PAGE);
        return (0..len / PAGE).all(|k| {
            let slice = Slice {
                index: slice.index + k,
                section: slice.section.clone(),
            };
            map(physical, base + k * PAGE, PAGE, slice, fresh)
        });
    }
    if !mapped {
        tracing::warn!(
            address = format_args!("{base:#x}"),
            len,
            error = %std::io::Error::last_os_error(),
            "physical pages: mapping failed"
        );
        return false;
    }
    if !commit(base, len, &slice) {
        let view = MEMORY_MAPPED_VIEW_ADDRESS {
            Value: base as *mut c_void,
        };
        // SAFETY: the view just mapped, back to a placeholder.
        if unsafe { UnmapViewOfFile2(GetCurrentProcess(), view, MEM_PRESERVE_PLACEHOLDER) } != 0 {
            physical.placeholders.one(base, len);
        }
        return false;
    }
    let (from, to) = (
        fresh.0.clamp(base, base + len),
        fresh.1.clamp(base, base + len),
    );
    if from < to {
        larp_gpu::title_memory_remapped(from, to - from);
    }
    larp_gpu::title_memory_view(
        base,
        len,
        slice.section.0.as_raw_handle() as usize,
        (slice.index * PAGE) as u64,
    );
    physical.views.insert(base, (len, slice));
    larp_gpu::title_memory_view_call(true, len / PAGE, physical.views.len());
    true
}
/// Maps `slice` and the slices after it over `[base, base + len)`, which
/// must lie in one placeholder. `fresh` (start, end) is the part of the
/// range that shows the title something new; the rest showed the same
/// pages a moment ago in a view taken away for this one (what stays of a
/// view cut, a neighbour joined), and the GPU side is told nothing of it
/// but the view.
fn map(physical: &mut Physical, base: usize, len: usize, slice: Slice, fresh: (usize, usize)) -> bool {
    if late_commit_on() {
        return map_replaced(physical, base, len, slice, fresh);
    }
    // SAFETY: maps the section in place of the placeholder that is exactly
    // the range; changes nothing where there is none.
    // (Timed with larp_gpu's memory-map calls in diagnostics builds.)
    let replace = || {
        larp_gpu::mapping_call(false, || unsafe {
            MapViewOfFile3(
                slice.section.0.as_raw_handle(),
                GetCurrentProcess(),
                base as *const c_void,
                (slice.index * PAGE) as u64,
                len,
                MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                std::ptr::null_mut(),
                0,
            )
        })
    };
    // Where the range is known to be exactly one placeholder (a page mapped
    // before and taken away since: every mapping of it after the first), a
    // split would fail and change nothing: the view is mapped without one.
    // If that fails the belief was wrong; it is forgotten and the mapping
    // goes on as it would have: split, map.
    let mut view = MEMORY_MAPPED_VIEW_ADDRESS { Value: std::ptr::null_mut() };
    if physical.placeholders.exact(base, len) {
        larp_gpu::mapping_note(4, 1);
        view = replace();
        if view.Value as usize != base {
            larp_gpu::mapping_note(5, 1);
            physical.placeholders.forget(base, len);
        }
    }
    if view.Value as usize != base {
        // SAFETY: splits the placeholder around the range (failing
        // harmlessly when the range is the whole placeholder or lies over
        // several); acts only on placeholders.
        let split = larp_gpu::mapping_call_of(
            larp_gpu::MappingCall::Split,
            || unsafe { VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) != 0 },
            |&split| split,
        );
        if split {
            physical.placeholders.split(base, len);
        }
        view = replace();
    }
    // A range of several pages may lie over several placeholders (pages
    // taken away one by one leave one each, and the split above only works
    // inside one): they are joined into one, which the view replaces.
    if view.Value as usize != base && len > PAGE && join(physical, base, len) {
        view = replace();
    }
    // Still not: page by page, each inside the placeholder that holds it.
    if view.Value as usize != base && len > PAGE {
        larp_gpu::title_memory_view_short(larp_gpu::ViewShort::Placeholders, len / PAGE);
        return (0..len / PAGE).all(|k| {
            let slice = Slice { index: slice.index + k, section: slice.section.clone() };
            map(physical, base + k * PAGE, PAGE, slice, fresh)
        });
    }
    if view.Value as usize != base {
        tracing::warn!(
            address = format_args!("{base:#x}"),
            len,
            error = %std::io::Error::last_os_error(),
            "physical pages: mapping failed"
        );
        return false;
    }
    // A view now: no placeholder there.
    physical.placeholders.forget(base, len);
    if !commit(base, len, &slice) {
        // SAFETY: the view just mapped, back to a placeholder.
        if unsafe { UnmapViewOfFile2(GetCurrentProcess(), view, MEM_PRESERVE_PLACEHOLDER) } != 0 {
            physical.placeholders.one(base, len);
        }
        return false;
    }
    // New contents, read-write: the GPU side's copies no longer guard it.
    let (from, to) = (fresh.0.clamp(base, base + len), fresh.1.clamp(base, base + len));
    if from < to {
        larp_gpu::title_memory_remapped(from, to - from);
    }
    // What the range shows now: what the GPU side reads in place, and the
    // addresses that show the same bytes (`larp_gpu` `titleviews`).
    larp_gpu::title_memory_view(base, len, slice.section.0.as_raw_handle() as usize, (slice.index * PAGE) as u64);
    physical.views.insert(base, (len, slice));
    larp_gpu::title_memory_view_call(true, len / PAGE, physical.views.len());
    true
}

/// Commits the section pages a view shows, `slice` and those after it (once
/// per page, whichever view: a page committed through one view is committed
/// in the section, for all).
fn commit(base: usize, len: usize, slice: &Slice) -> bool {
    use std::sync::atomic::Ordering::{Acquire, Release};
    let pages = slice.index..slice.index + len.div_ceil(PAGE);
    if slice.section.4 {
        return true;
    }
    let committed = &slice.section.1;
    if pages.clone().all(|i| committed[i / 64].load(Acquire) >> (i % 64) & 1 != 0) {
        return true;
    }
    // SAFETY: `[base, base + len)` is a view of a reserved section.
    if !unsafe { VirtualAlloc(base as *const c_void, len, MEM_COMMIT, PAGE_READWRITE) }.is_null() {
        for i in pages {
            committed[i / 64].fetch_or(1 << (i % 64), Release);
        }
        return true;
    }
    // SAFETY: preserve the thread's allocation error across diagnostics.
    let code = unsafe { GetLastError() };
    let error = std::io::Error::from_raw_os_error(code as i32);
    if larp_core::commit::survive_on() && larp_core::commit::is_commitment_limit(&error) {
        let n = larp_core::commit::record_failure(
            larp_core::commit::Subsystem::PhysicalPages,
            base,
            len,
            larp_core::commit::ERROR_COMMITMENT_LIMIT,
        );
        // With the title's output once (`log_crash` repeats it each time);
        // the rest counted, the count in the crash report.
        if !COMMIT_LIMIT_SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
            larp_loader::log_crash(&larp_core::commit::format_limit_message(
                "physical pages",
                len,
                &error,
                larp_core::commit::system_commit_mib(),
            ));
        } else if n.is_power_of_two() {
            tracing::warn!(len, %error, refused = n, "physical pages: committing refused at the commit limit again (said at each power of two)");
        }
    } else if code == ERROR_COMMITMENT_LIMIT {
        let mut info = PERFORMANCE_INFORMATION {
            cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        // SAFETY: the buffer and size describe a writable PERFORMANCE_INFORMATION.
        let queried = unsafe { K32GetPerformanceInfo(&mut info, info.cb) } != 0;
        larp_loader::log_crash(&commit_limit_message(len, &error, queried.then_some(&info)));
    } else {
        tracing::warn!(len, %error, "physical pages: committing failed");
    }
    if late_commit_on() {
        // SAFETY: restore only this thread's error for the caller.
        unsafe { SetLastError(code) };
    }
    false
}

fn commit_limit_message(
    len: usize,
    error: &std::io::Error,
    info: Option<&PERFORMANCE_INFORMATION>,
) -> String {
    let mut message = format!(
        "larp: Windows commit limit reached while committing {len} bytes of physical pages: {error}.\n"
    );
    if let Some(info) = info {
        use std::fmt::Write;

        let committed = info.CommitTotal * info.PageSize / MIB;
        let limit = info.CommitLimit * info.PageSize / MIB;
        let _ = writeln!(
            message,
            "System commit: {committed} MiB of {limit} MiB in use."
        );
    }
    message.push_str(
        "Close other applications or increase the Windows paging file size, then retry.\n",
    );
    message
}

/// Start and end of the bytes whose mapping `unmap(physical, base, len)`
/// and mapping `[base, base + len)` again change: the range, and the whole
/// of the views reaching out of it (`unmap` takes them away and maps what
/// stays of them again).
fn reach(physical: &Physical, base: usize, len: usize) -> (usize, usize) {
    let end = base.saturating_add(len);
    if len == 0 {
        return (base, end); // `unmap` changes nothing
    }
    let mut reach = (base, end);
    // As `unmap` finds them: the view holding `base`, the last starting
    // inside (views do not overlap).
    if let Some((&at, &(size, _))) = physical.views.range(..=base).next_back()
        && at + size > base
    {
        reach = (at, end.max(at + size));
    }
    if let Some((&at, &(size, _))) = physical.views.range(base + 1..end).next_back() {
        reach.1 = reach.1.max(at + size);
    }
    reach
}

/// Returns `[base, base + len)` to placeholders; views reaching past it
/// are mapped again outside it.
fn unmap(physical: &mut Physical, base: usize, len: usize) {
    // No bytes: no view to return. The search below would still find the
    // view holding `base` and cut it in two there, and its range of views
    // starting inside would run backwards (which `BTreeMap` panics on).
    if len == 0 {
        return;
    }
    let end = base + len;
    // Views do not overlap: the one holding `base`, then those starting
    // inside.
    let first = physical
        .views
        .range(..=base)
        .next_back()
        .filter(|(at, (size, _))| *at + size > base)
        .map(|(at, _)| *at);
    let hit: Vec<usize> = first
        .into_iter()
        .chain(physical.views.range(base + 1..end).map(|(at, _)| *at))
        .collect();
    for at in hit {
        let Some((size, slice)) = physical.views.remove(&at) else {
            continue;
        };
        // The part that goes shows nothing from here on; the rest is mapped
        // again below at the same addresses and shows what it showed: the
        // GPU side gives up its guards there (the new views are read-write)
        // and is told nothing else, so that no page the title still uses
        // reads as gone for a moment (a placed texture looked at again).
        let (gone, gone_end) = (at.max(base), (at + size).min(end));
        larp_gpu::title_memory_remapped(gone, gone_end - gone);
        if at < gone {
            larp_gpu::title_memory_view_again(at, gone - at);
        }
        if gone_end < at + size {
            larp_gpu::title_memory_view_again(gone_end, at + size - gone_end);
        }
        // SAFETY: a view we mapped; it becomes a placeholder again.
        let unmapped = larp_gpu::mapping_call(true, || unsafe {
            UnmapViewOfFile2(
                GetCurrentProcess(),
                MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: at as *mut c_void,
                },
                MEM_PRESERVE_PLACEHOLDER,
            )
        });
        // A placeholder of exactly the view's range (what is mapped again
        // of it below splits it).
        if unmapped != 0 {
            physical.placeholders.one(at, size);
        }
        larp_gpu::title_memory_view_call(false, size / PAGE, physical.views.len());
        let again = base.saturating_sub(at) + (at + size).saturating_sub(end);
        if again > 0 {
            larp_gpu::title_memory_view_cut(again / PAGE);
        }
        if at < base {
            map(physical, at, base - at, slice.clone(), (at, at));
        }
        if at + size > end {
            let index = slice.index + (end - at) / PAGE;
            map(physical, end, at + size - end, Slice { index, ..slice }, (end, end));
        }
    }
}

/// The oldest layout we know; newer titles pass other flag values (Minecraft
/// 0x20000001) and read the same leading fields.
#[repr(C)]
#[derive(Debug, Default)]
pub struct WorkingSet {
    pub title_limit: usize,
    pub title_used: usize,
    pub tools_limit: usize,
    pub tools_used: usize,
    pub stack_used: u32,
    pub physical_pages: u32,
    pub gpu_optimal_limit: usize,
    pub gpu_optimal_used: usize,
    pub tools_gpu_optimal_limit: usize,
    pub tools_gpu_optimal_used: usize,
    pub kernel_pool_used: u32,
    pub kernel_pool_limit: u32,
}

/// The title's budget and our process's commit as what it uses. No tools
/// memory: a retail console.
// shortcut: all fields are filled whatever the flags ask for, and use is
// not split by bandwidth class (GPU-optimal use reads 0); track
// allocations per class if a title budgets from that field.
pub extern "system" fn XMemGetWorkingSetStatistics(_which: u32, out: *mut WorkingSet) -> BOOL {
    if out.is_null() {
        return 0;
    }
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: our own process and a sized structure.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    let (gpu_optimal, standard) = larp_gpu::console::current().title_memory();
    let stats = WorkingSet {
        title_limit: gpu_optimal + standard - TRANSFERRED.0.load(Ordering::Relaxed),
        title_used: counters.PagefileUsage,
        gpu_optimal_limit: gpu_optimal,
        ..Default::default()
    };
    // What the title is told, logged at the first asking and at every
    // 1,024th: "used" is all the process has committed, the layer's own
    // memory and the card's included (27 GB in one run's gameplay against a
    // limit of 13.5 GB). A title that budgets its streaming from these two
    // figures believes it is far over its limit.
    // shortcut: the figure is not yet the title's own memory alone (its
    // heaps and the pages it mapped); count those if this line shows the
    // title asking.
    static ASKED: CacheLine<std::sync::atomic::AtomicU64> = CacheLine(std::sync::atomic::AtomicU64::new(0));
    let asked = ASKED.0.fetch_add(1, Ordering::Relaxed);
    if asked.is_multiple_of(1024) {
        tracing::debug!(
            asked = asked + 1,
            which = _which,
            limit_mb = stats.title_limit >> 20,
            used_mb = stats.title_used >> 20,
            "title memory: the title asked how much it uses"
        );
    }
    // SAFETY: checked non-null; the title passes room for the structure.
    unsafe { out.write(stats) };
    1
}

/// Hands title memory (standard, in 2 MiB pages) to the system. The other
/// transfers involve tools memory, which a retail console has none of.
pub extern "system" fn XMemTransferMemory(kind: u32, size: usize) -> BOOL {
    const TITLE_TO_SYSTEM: u32 = 0;
    tracing::debug!(kind, size, "XMemTransferMemory: called");
    if size == 0 {
        return 1;
    }
    let Some(size) = size.checked_next_multiple_of(2 * MIB) else {
        return 0;
    };
    let standard = larp_gpu::console::current().title_memory().1;
    let moved = kind == TITLE_TO_SYSTEM
        && TRANSFERRED
            .0
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |t| {
                t.checked_add(size).filter(|&t| t <= standard)
            })
            .is_ok();
    moved.into()
}

pub(crate) fn module() -> HleModule {
    larp_gpu::regions::mapped_pages_from(mapped_pages);
    HleModule {
        name: "xmem",
        dlls: &["xmem.dll"],
        exports: vec![
            hle_export!(XMemAlloc),
            hle_export!(XMemFree),
            hle_export!(XMemAllocDefault),
            hle_export!(XMemFreeDefault),
            hle_export!(XMemIsToolsMemAvailable),
            hle_export!(XMemAllocatePhysicalPages),
            hle_export!(XMemFreePhysicalPages),
            hle_export!(XMemMapPhysicalPages),
            hle_export!(XMemMapPhysicalPagesScatter),
            hle_export!(XMemVirtualAlloc),
            hle_export!(XMemVirtualQuery),
            hle_export!(XMemGetWorkingSetStatistics),
            hle_export!(XMemTransferMemory),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scatter_shown_scratch_reuses_capacity_after_warmup() {
        let first_capacity = with_scatter_shown(32, |shown| {
            assert_eq!(shown.len(), 32);
            shown[0] = true;
            shown.capacity()
        });
        let second_capacity = with_scatter_shown(16, |shown| {
            assert_eq!(shown.len(), 16);
            assert!(!shown[0], "a reused snapshot is cleared");
            shown.capacity()
        });
        assert_eq!(first_capacity, second_capacity, "steady-size calls reuse storage");
    }

    #[test]
    fn scatter_shown_scratch_reentrant_call_uses_temporary_storage() {
        with_scatter_shown(4, |outer| {
            outer[0] = true;
            with_scatter_shown(2, |inner| {
                assert_eq!(inner.len(), 2);
                assert!(!inner[0]);
                inner[0] = true;
            });
            assert!(outer[0], "a nested call must not overwrite the outer snapshot");
        });
    }

    #[test]
    fn scatter_shown_scratch_does_not_retain_oversized_requests() {
        let before = SCATTER_SHOWN.with(|scratch| scratch.borrow().capacity());
        with_scatter_shown(SCATTER_SHOWN_RETAIN_LIMIT + 1, |shown| {
            assert_eq!(shown.len(), SCATTER_SHOWN_RETAIN_LIMIT + 1);
        });
        let after = SCATTER_SHOWN.with(|scratch| scratch.borrow().capacity());
        assert_eq!(after, before, "large requests use temporary storage");
    }

    #[test]
    fn physical_mapping_end_rejects_overflow_and_accepts_the_top() {
        assert_eq!(physical_mapping_end(0, usize::MAX), None);
        assert_eq!(physical_mapping_end(usize::MAX - PAGE + 1, 2), None);
        let base = usize::MAX - 2 * PAGE;
        assert_eq!(physical_mapping_end(base, 2), Some(usize::MAX));
        assert_eq!(physical_mapping_end(base, 3), None);
    }

    #[test]
    fn join_policy_defaults_off_on_apple_wine_and_accepts_overrides() {
        assert!(!join_policy(true, None));
        assert!(!join_policy(true, Some("0")));
        assert!(!join_policy(true, Some("invalid")));
        assert!(join_policy(true, Some("1")));
        assert!(join_policy(false, None));
        assert!(join_policy(false, Some("1")));
        assert!(!join_policy(false, Some("0")));
    }

    #[test]
    fn commit_limit_hits_are_said_only_on_powers_of_two() {
        let counter = std::sync::atomic::AtomicU64::new(0);
        let said: Vec<u64> = (1..=16).filter(|_| commit_limit_hit(&counter).1).map(|_| counter.load(std::sync::atomic::Ordering::Relaxed)).collect();
        assert_eq!(said, vec![1, 2, 4, 8, 16]);
        assert_eq!(commit_limit_hit(&counter), (17, false));
    }

    /// Serialize the real-address tests: an address freed by one test may be
    /// reused by the next, and the walk must not see the gap between a
    /// direct VirtualFree and a fixed-address allocation.
    static PHYSICAL_BYTES_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn physical_bytes_guard() -> MutexGuard<'static, ()> {
        PHYSICAL_BYTES_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn reserve_pages(count: usize) -> *mut c_void {
        let base = XMemVirtualAlloc(
            std::ptr::null_mut(),
            count * PAGE,
            MEM_RESERVE | PAGES_64K,
            GRAPHICS,
            PAGE_READWRITE,
        );
        assert!(!base.is_null());
        base
    }

    fn release_parts(parts: &[*mut c_void]) {
        for &ptr in parts {
            // SAFETY: each part is an allocation base this test made.
            assert_ne!(unsafe { VirtualFree(ptr, 0, MEM_RELEASE) }, 0);
        }
    }

    fn commit_at(at: *mut c_void, len: usize) -> *mut c_void {
        XMemVirtualAlloc(at, len, MEM_COMMIT, GRAPHICS, PAGE_READWRITE)
    }

    #[test]
    fn late_commit_walk_counts_only_bytes_after_the_cursor() {
        let info = MEMORY_BASIC_INFORMATION {
            BaseAddress: PAGE as *mut c_void,
            RegionSize: 3 * PAGE,
            ..Default::default()
        };
        assert_eq!(region_bytes(&info, 2 * PAGE, 6 * PAGE), Some(2 * PAGE));
        assert_eq!(region_bytes(&info, 2 * PAGE, 3 * PAGE), Some(PAGE));
        assert_eq!(region_bytes(&info, 4 * PAGE, 6 * PAGE), Some(0));
    }

    #[test]
    fn guest_probe_can_repeat_after_releasing_aliases() {
        let _guard = physical_bytes_guard();
        for _ in 0..2 {
            check_memory().unwrap();
        }
    }

    #[test]
    fn wine_short_regions_need_two_verified_allocation_boundaries() {
        let base = PAGE;
        let owns = |len| move |at| Some(if at < base + len { base } else { 0 });
        let check = |reported, actual| {
            exact_private_extent(base, PAGE, reported, true, owns(actual))
        };
        assert!(check(4096, PAGE));
        assert!(check(PAGE, PAGE));
        assert!(!check(0, PAGE));
        assert!(!check(4096, PAGE / 2));
        assert!(!check(PAGE, 2 * PAGE));
        assert!(!check(2 * PAGE, PAGE));
        assert!(!exact_private_extent(base, PAGE, 4096, true, |_| None));
        assert!(!exact_private_extent(base, PAGE, PAGE, true, |at| (at < 2 * PAGE).then_some(base)));
        assert!(!exact_private_extent(usize::MAX, PAGE, PAGE, true, |_| unreachable!()));
        assert!(exact_private_extent(base, PAGE, PAGE, false, |_| unreachable!()));
        assert!(!exact_private_extent(base, PAGE, 4096, false, |_| unreachable!()));
    }

    #[test]
    fn forget_range_keeps_both_neighbours_of_a_released_piece() {
        let base = 0x1_0000usize;
        let mut p = Physical::default();
        p.reservations.insert(base, 4 * PAGE);
        p.private_commits.insert(base + PAGE, 2 * PAGE);
        p.placeholders.one(base + 3 * PAGE, PAGE);
        p.forget_range(base + PAGE, PAGE);
        assert_eq!(p.reservations.get(&base), Some(&PAGE));
        assert_eq!(p.reservations.get(&(base + 2 * PAGE)), Some(&(2 * PAGE)));
        assert!(!p.reservations.contains_key(&(base + PAGE)));
        assert!(
            p.private_commits.is_empty(),
            "an overlapped exact allocation is forgotten whole"
        );
        assert!(
            p.placeholders.exact(base + 3 * PAGE, PAGE),
            "the neighbour placeholder survives"
        );
    }

    #[test]
    fn reservation_reuse_and_release_prune_overlapping_placeholders() {
        let base = 0x4_0000usize;
        let mut phys = Physical::default();
        phys.placeholders.one(base + 3 * PAGE, PAGE);
        phys.placeholders.one(base + 5 * PAGE, PAGE);
        phys.insert_reservation(base, 4 * PAGE);
        assert!(!phys.placeholders.starts(base + 3 * PAGE));
        assert!(phys.placeholders.exact(base + 5 * PAGE, PAGE));
        phys.placeholders.one(base + 2 * PAGE, PAGE);
        phys.release_reservation(base, || true);
        assert!(!phys.placeholders.starts(base + 2 * PAGE));
        assert!(phys.placeholders.exact(base + 5 * PAGE, PAGE));
        assert!(phys.wanted(base).is_none());
    }

    #[test]
    fn reused_reservation_prunes_both_edges_and_preserves_neighbors() {
        let mut phys = Physical::default();
        for (base, pages) in [(1, 1), (2, 3), (5, 1), (6, 3), (9, 1)] {
            phys.insert_reservation(base * PAGE, pages * PAGE);
        }
        phys.insert_reservation(3 * PAGE, 5 * PAGE);
        assert_eq!(phys.reservations.len(), 3);
        assert_eq!(phys.wanted(PAGE), Some(0));
        assert_eq!(phys.wanted(2 * PAGE), None);
        assert_eq!(phys.wanted(7 * PAGE), Some(4));
        assert_eq!(phys.wanted(8 * PAGE), None);
        assert_eq!(phys.wanted(9 * PAGE), Some(0));
        phys.insert_reservation(3 * PAGE, PAGE);
        assert_eq!(phys.wanted(4 * PAGE), None);
    }

    #[test]
    fn only_successful_release_removes_the_exact_reservation() {
        let mut phys = Physical::default();
        phys.insert_reservation(PAGE, 2 * PAGE);
        phys.insert_reservation(3 * PAGE, PAGE);
        phys.release_reservation(PAGE, || false);
        assert_eq!(phys.wanted(2 * PAGE), Some(1));
        phys.release_reservation(PAGE, || true);
        assert_eq!(phys.wanted(PAGE), None);
        assert_eq!(phys.wanted(3 * PAGE), Some(0));
        phys.insert_reservation(PAGE, PAGE);
        assert_eq!(phys.wanted(PAGE), Some(0));
        assert_eq!(phys.wanted(2 * PAGE), None);
    }

    #[test]
    fn placeholders_forget_invalidates_a_predecessor_overlapping_the_start() {
        let base = 0x2_0000usize;
        let mut ph = Placeholders::default();
        ph.one(base, 4 * PAGE);
        ph.forget(base + PAGE, PAGE);
        assert!(
            ph.0.is_empty(),
            "a placeholder starting before the range but meeting it is no longer exact"
        );
    }

    // The GPU crate keeps its heap tables private. Observe the actual inputs
    // to its committed_heap and coherent classifiers on this thread.
    thread_local! {
        static LAST_REGION: std::cell::Cell<(usize, usize, u32, u32)> = const { std::cell::Cell::new((0, 0, 0, 0)) };
    }

    /// Forward the real notification and remember its heap classification inputs.
    pub(super) fn reserved(
        base: usize,
        len: usize,
        kind: u32,
        flags: u64,
        protect: u32,
        placed: bool,
    ) {
        larp_gpu::regions::reserved(base, len, kind, flags, protect, placed);
        LAST_REGION.set((base, len, kind, protect));
    }

    #[test]
    fn late_commit_keeps_the_physical_page_and_the_remaining_placeholders() {
        let _guard = physical_bytes_guard();
        let base = reserve_pages(4);
        let mut pages = [0usize; 2];
        let mut count = pages.len();
        assert_eq!(
            XMemAllocatePhysicalPages(0, &mut count, pages.as_mut_ptr()),
            1
        );
        assert_eq!(XMemMapPhysicalPages(base, 1, pages.as_ptr()), base);
        // SAFETY: the first page is our writable physical mapping.
        unsafe { base.cast::<u32>().write_volatile(0x1234_abcd) };

        let second = base.wrapping_byte_add(PAGE);
        let at = XMemVirtualAlloc(
            second,
            PAGE,
            MEM_COMMIT | PAGES_64K,
            GRAPHICS,
            PAGE_READWRITE,
        );
        assert_eq!(
            at,
            second,
            "late commit failed: {}",
            std::io::Error::last_os_error()
        );
        // SAFETY: the second page was committed read-write above.
        unsafe { second.cast::<u32>().write_volatile(0x5678_ef01) };
        let tail = base.wrapping_byte_add(2 * PAGE);
        assert_eq!(XMemMapPhysicalPages(tail, 2, pages.as_ptr()), tail);
        // SAFETY: the tail maps the first physical page again and another
        // writable page. Writes through either alias must reach the other.
        unsafe {
            assert_eq!(tail.cast::<u32>().read_volatile(), 0x1234_abcd);
            tail.cast::<u32>().write_volatile(42);
            assert_eq!(base.cast::<u32>().read_volatile(), 42);
            assert_eq!(second.cast::<u32>().read_volatile(), 0x5678_ef01);
        }
        assert_eq!(XMemMapPhysicalPages(base, 4, std::ptr::null()), base);
        assert_eq!(XMemFreePhysicalPages(pages.len(), pages.as_ptr()), 1);
        release_parts(&[base, second, tail]);
    }

    #[test]
    fn late_commit_overlaps_private_pages_and_updates_protection() {
        use windows_sys::Win32::System::Memory::PAGE_READONLY;
        let _guard = physical_bytes_guard();
        let base = reserve_pages(3);
        let second = base.wrapping_byte_add(PAGE);
        let third = base.wrapping_byte_add(2 * PAGE);
        assert_eq!(
            XMemVirtualAlloc(base, 2 * PAGE, MEM_COMMIT, GRAPHICS, PAGE_READONLY),
            base
        );
        assert_eq!(query_region(third as usize).unwrap().State, MEM_RESERVE);
        assert_eq!(commit_at(second, 2 * PAGE), second);
        assert_eq!(query_region(base as usize).unwrap().Protect, PAGE_READONLY);
        for ptr in [third, second] {
            let info = query_region(ptr as usize).unwrap();
            assert_eq!((info.State, info.Protect), (MEM_COMMIT, PAGE_READWRITE));
            // SAFETY: checked the page is committed and writable above.
            unsafe { ptr.cast::<u32>().write_volatile(19) };
        }
        release_parts(&[base, third]);
    }

    #[test]
    fn late_commit_recommits_part_of_a_decommitted_private_allocation() {
        use windows_sys::Win32::System::Memory::MEM_DECOMMIT;
        let _guard = physical_bytes_guard();
        let base = reserve_pages(2);
        let second = base.wrapping_byte_add(PAGE);
        assert_eq!(commit_at(base, 2 * PAGE), base);
        // SAFETY: decommitting our own committed private allocation.
        assert_ne!(unsafe { VirtualFree(base, 2 * PAGE, MEM_DECOMMIT) }, 0);
        assert_eq!(query_region(second as usize).unwrap().State, MEM_RESERVE);
        assert_eq!(commit_at(second, PAGE), second);
        let info = query_region(second as usize).unwrap();
        assert_eq!(
            (info.AllocationBase, info.State, info.Protect),
            (base, MEM_COMMIT, PAGE_READWRITE)
        );
        assert_eq!(query_region(base as usize).unwrap().State, MEM_RESERVE);
        release_parts(&[base]);
    }

    #[test]
    fn late_commit_recommits_system_pages_inside_a_private_page() {
        use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, PAGE_READONLY, VirtualProtect};
        let _guard = physical_bytes_guard();
        let base = reserve_pages(2);
        let next = base.wrapping_byte_add(PAGE);
        assert_eq!(commit_at(base, PAGE), base);
        let guarded = base.wrapping_byte_add(4096);
        let hole = base.wrapping_byte_add(8192);
        // SAFETY: both system pages are within the committed first page.
        assert_ne!(
            unsafe { VirtualProtect(guarded, 4096, PAGE_READONLY, &mut 0) },
            0
        );
        assert_ne!(unsafe { VirtualFree(hole, 4096, MEM_DECOMMIT) }, 0);
        assert_eq!(
            query_region(guarded as usize).unwrap().Protect,
            PAGE_READONLY
        );
        assert_eq!(query_region(hole as usize).unwrap().State, MEM_RESERVE);
        assert_eq!(commit_at(base, 2 * PAGE), base);
        for at in [base, guarded, hole, next] {
            let info = query_region(at as usize).unwrap();
            assert_eq!((info.State, info.Protect), (MEM_COMMIT, PAGE_READWRITE));
        }
        release_parts(&[base, next]);
    }

    #[test]
    fn late_commit_rejects_an_ordinary_allocation_reusing_a_private_page() {
        use windows_sys::Win32::System::Memory::PAGE_READONLY;
        let _guard = physical_bytes_guard();
        let base = reserve_pages(2);
        let other = base.wrapping_byte_add(PAGE);
        assert_eq!(commit_at(other, PAGE), other);
        // SAFETY: release our second page directly, then reuse the same address and size.
        unsafe {
            assert_ne!(VirtualFree(other, 0, MEM_RELEASE), 0);
            assert_eq!(
                VirtualAlloc(other, PAGE, MEM_RESERVE | MEM_COMMIT, PAGE_READONLY),
                other
            );
        }
        let result = commit_at(base, 2 * PAGE);
        let first = query_region(base as usize).unwrap();
        let second = query_region(other as usize).unwrap();
        let intact = physical().placeholders.exact(base as usize, PAGE);
        let forgotten = physical().wanted(other as usize).is_none();
        release_parts(&[base, other]);
        assert_eq!(
            (result, first.State, second.State, second.Protect),
            (std::ptr::null_mut(), MEM_RESERVE, MEM_COMMIT, PAGE_READONLY)
        );
        assert!(intact && forgotten);
    }

    #[test]
    fn late_commit_forgets_released_placeholders_without_the_hook() {
        let _guard = physical_bytes_guard();
        let base = reserve_pages(2);
        assert!(physical().reservations.contains_key(&(base as usize)));
        // SAFETY: release our intact placeholder as the default pass-through does.
        assert_ne!(unsafe { VirtualFree(base, 0, MEM_RELEASE) }, 0);
        // SAFETY: reserve the released address as ordinary private memory,
        // indistinguishable from a placeholder by VirtualQuery alone.
        assert_eq!(
            unsafe { VirtualAlloc(base, 2 * PAGE, MEM_RESERVE, PAGE_NOACCESS) },
            base
        );
        let inner = base.wrapping_byte_add(4096);
        assert_eq!(commit_at(inner, 4096), inner);
        assert_eq!(query_region(inner as usize).unwrap().State, MEM_COMMIT);
        assert!(!physical().reservations.contains_key(&(base as usize)));
        release_parts(&[base]);
        let base = reserve_pages(2);
        // SAFETY: release our intact placeholder directly (no hook in this tree).
        assert_ne!(unsafe { VirtualFree(base, 0, MEM_RELEASE) }, 0);
        let at = XMemVirtualAlloc(
            base,
            2 * PAGE,
            MEM_RESERVE | MEM_COMMIT,
            GRAPHICS,
            PAGE_READWRITE,
        );
        assert_eq!(at, base);
        assert!(!physical().reservations.contains_key(&(base as usize)));
        assert_eq!(query_region(base as usize).unwrap().State, MEM_COMMIT);
        release_parts(&[base]);
    }

    #[test]
    fn late_commit_defers_unaligned_view_requests_to_the_host() {
        let _guard = physical_bytes_guard();
        let base = reserve_pages(2);
        let mut page = 0;
        let mut count = 1;
        assert_eq!(XMemAllocatePhysicalPages(0, &mut count, &mut page), 1);
        assert_eq!(XMemMapPhysicalPages(base, 1, &page), base);
        let inner = base.wrapping_byte_add(4096);
        assert_eq!(
            commit_placeholders(inner as usize, 4096, PAGE_READWRITE),
            None
        );
        let host = commit_private(&(inner as usize..inner as usize + 4096), 0, PAGE_READWRITE);
        let result = XMemVirtualAlloc(inner, 4096, MEM_COMMIT, GRAPHICS, 0x22004);
        // SAFETY: read the calling thread's error before any other host call.
        let error = unsafe { GetLastError() };
        match host {
            Ok(()) => {
                assert_eq!(result, inner);
                assert_eq!(LAST_REGION.get(), (inner as usize, 4096, 0, 0x22004));
            }
            Err(code) => {
                assert!(result.is_null());
                assert_eq!(error, code);
            }
        }
        let gap = base.wrapping_byte_add(PAGE);
        assert_eq!(
            commit_placeholders(gap as usize, 4096, PAGE_READWRITE),
            Some(Err(ERROR_INVALID_ADDRESS))
        );
        assert_eq!(XMemMapPhysicalPages(base, 1, std::ptr::null()), base);
        assert_eq!(XMemFreePhysicalPages(1, &page), 1);
        release_parts(&[base, gap]);
    }

    #[test]
    fn late_commit_preserves_the_allocation_error_across_logging() {
        use tracing::span::{Attributes, Id, Record};
        use windows_sys::Win32::Foundation::ERROR_INVALID_PARAMETER;

        struct Logger;
        impl tracing::Subscriber for Logger {
            fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
                true
            }
            fn new_span(&self, _: &Attributes<'_>) -> Id {
                Id::from_u64(1)
            }
            fn record(&self, _: &Id, _: &Record<'_>) {}
            fn record_follows_from(&self, _: &Id, _: &Id) {}
            fn enter(&self, _: &Id) {}
            fn exit(&self, _: &Id) {}
            fn event(&self, _: &tracing::Event<'_>) {
                // SAFETY: simulate a logger overwriting the caller's thread-local error.
                unsafe { SetLastError(0) };
            }
        }
        let _guard = physical_bytes_guard();
        let base = reserve_pages(2);
        let next = base.wrapping_byte_add(PAGE);
        assert_eq!(commit_at(next, PAGE), next);
        let (at, error) = tracing::subscriber::with_default(Logger, || {
            // Two mutually exclusive protections make the replacement fail.
            let at = XMemVirtualAlloc(
                base,
                2 * PAGE,
                MEM_COMMIT,
                GRAPHICS,
                PAGE_NOACCESS | PAGE_READWRITE,
            );
            // SAFETY: read the calling thread's error immediately after the failure.
            (at, unsafe { GetLastError() })
        });
        release_parts(&[base, next]);
        assert!(at.is_null());
        assert_eq!(error, ERROR_INVALID_PARAMETER);
    }

    #[test]
    fn late_commit_leaves_alias_pool_views_reserved() {
        const COHERENT_RW: u32 = 0x22004;
        let _guard = physical_bytes_guard();
        let base = reserve_pages(3);
        let ordinary = XMemVirtualAlloc(
            std::ptr::null_mut(),
            PAGE,
            MEM_RESERVE | MEM_COMMIT,
            GRAPHICS,
            COHERENT_RW,
        );
        assert!(!ordinary.is_null());
        assert_eq!(
            LAST_REGION.get(),
            (
                ordinary as usize,
                PAGE,
                MEM_RESERVE | MEM_COMMIT,
                COHERENT_RW
            )
        );
        release_parts(&[ordinary]);
        let tail = base.wrapping_byte_add(2 * PAGE);
        let mut pages = [0usize; 2];
        let mut count = pages.len();
        // All physical allocators in these tests hold physical_bytes_guard.
        // Make a reserved section without installing a process-wide fault handler.
        let previous = ALIAS_POOL_PAGES.swap(count, Ordering::Relaxed);
        let allocated = XMemAllocatePhysicalPages(0, &mut count, pages.as_mut_ptr());
        ALIAS_POOL_PAGES.store(previous, Ordering::Relaxed);
        assert_eq!(allocated, 1);
        assert_eq!(XMemMapPhysicalPages(base, 2, pages.as_ptr()), base);
        assert_eq!(query_region(base as usize).unwrap().State, MEM_RESERVE);
        assert_eq!(
            XMemVirtualAlloc(base, 3 * PAGE, MEM_COMMIT, GRAPHICS, COHERENT_RW),
            base
        );
        assert_eq!(LAST_REGION.get(), (base as usize, 3 * PAGE, 0, COHERENT_RW));
        assert_eq!(query_region(tail as usize).unwrap().State, MEM_COMMIT);
        for ptr in [base, base.wrapping_byte_add(PAGE)] {
            let info = query_region(ptr as usize).unwrap();
            assert_eq!((info.State, info.Type), (MEM_RESERVE, MEM_MAPPED));
        }
        assert_eq!(XMemMapPhysicalPages(base, 2, std::ptr::null()), base);
        assert_eq!(XMemFreePhysicalPages(pages.len(), pages.as_ptr()), 1);
        release_parts(&[base, tail]);
    }

    #[test]
    fn late_commit_starts_inside_a_placeholder_and_spans_a_reserved_view() {
        let _guard = physical_bytes_guard();
        let base = reserve_pages(6);
        let second = base.wrapping_byte_add(PAGE);
        let view = base.wrapping_byte_add(2 * PAGE);
        let tail = base.wrapping_byte_add(4 * PAGE);
        // Build a real non-pool view before the eager commit normally done by map.
        // SAFETY: an unnamed pagefile section, owned by Section below.
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE | SEC_RESERVE,
                0,
                (2 * PAGE) as u32,
                std::ptr::null(),
            )
        };
        assert!(!handle.is_null());
        let raw = handle;
        // SAFETY: the test owns the newly created mapping handle.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        let section = Arc::new(Section(
            handle,
            Box::new([0.into()]),
            2 * PAGE,
            Mutex::default(),
            false,
        ));
        {
            let mut physical = physical();
            assert!(replace_placeholder(
                &mut physical,
                view as usize,
                2 * PAGE,
                || {
                    // SAFETY: replace only the exact placeholder with our two-page section.
                    unsafe {
                        MapViewOfFile3(
                            raw,
                            GetCurrentProcess(),
                            view,
                            0,
                            2 * PAGE,
                            MEM_REPLACE_PLACEHOLDER,
                            PAGE_READWRITE,
                            std::ptr::null_mut(),
                            0,
                        )
                        .Value
                            == view
                    }
                }
            ));
            physical
                .views
                .insert(view as usize, (2 * PAGE, Slice { section, index: 0 }));
        }
        let inner = view.wrapping_byte_add(PAGE);
        assert_eq!(query_region(inner as usize).unwrap().State, MEM_RESERVE);
        assert_eq!(commit_at(inner, PAGE), inner);
        assert_eq!(query_region(inner as usize).unwrap().State, MEM_COMMIT);
        assert_eq!(query_region(view as usize).unwrap().State, MEM_RESERVE);
        // SAFETY: the second page of our view was just committed read-write.
        unsafe { inner.cast::<u32>().write_volatile(37) };
        assert!(commit_at(tail, 3 * PAGE).is_null());
        assert!(commit_at(tail, usize::MAX).is_null());
        assert!(commit_at(tail, 0).is_null());
        assert_eq!(query_region(tail as usize).unwrap().State, MEM_RESERVE);
        assert_eq!(commit_at(second, 5 * PAGE), second);
        assert_eq!(query_region(base as usize).unwrap().State, MEM_RESERVE);
        assert_eq!(query_region(view as usize).unwrap().State, MEM_COMMIT);
        for (ptr, size) in [(second, PAGE), (tail, 2 * PAGE)] {
            let info = query_region(ptr as usize).unwrap();
            assert_eq!(
                (info.State, info.Protect, info.RegionSize),
                (MEM_COMMIT, PAGE_READWRITE, size)
            );
            assert!(!physical().placeholders.starts(ptr as usize));
        }
        // SAFETY: both private regions are writable and the view is still mapped.
        unsafe {
            tail.cast::<u32>().write_volatile(91);
            assert_eq!(commit_at(inner, 2 * PAGE), inner);
            assert_eq!(inner.cast::<u32>().read_volatile(), 37);
            assert_eq!(tail.cast::<u32>().read_volatile(), 91);
        }
        assert_eq!(query_region(inner as usize).unwrap().AllocationBase, view);
        assert_eq!(XMemMapPhysicalPages(view, 2, std::ptr::null()), view);
        release_parts(&[base, second, view, tail]);
    }


    #[test]
    fn fixed_reserve_and_commit_rejects_occupied_placeholders_and_private_allocations() {
        use windows_sys::Win32::System::Memory::PAGE_READONLY;
        let _guard = physical_bytes_guard();

        let base = reserve_pages(3);
        let second = base.wrapping_byte_add(PAGE);
        let third = base.wrapping_byte_add(2 * PAGE);

        // Collision at a live 64 KiB placeholder (base and interior) must fail:
        // implicit late replacement is for commit-only requests only.
        for (at, kind) in [
            (base, MEM_RESERVE | MEM_COMMIT),
            (second, MEM_RESERVE | MEM_COMMIT | PAGES_64K),
        ] {
            let result = XMemVirtualAlloc(at, PAGE, kind, GRAPHICS, PAGE_READWRITE);
            // SAFETY: read the calling thread's error right after the failure.
            let error = unsafe { GetLastError() };
            assert!(result.is_null(), "fixed reserve+commit at placeholder {at:p} must fail");
            assert_eq!(error, ERROR_INVALID_ADDRESS);
        }
        assert!(physical().placeholders.exact(base as usize, 3 * PAGE));
        // Scoped to this reservation: other tests' direct releases leave stale entries.
        assert!(physical()
            .private_commits
            .range(base as usize..base as usize + 3 * PAGE)
            .next()
            .is_none());

        // Commit-only late partial MEM_COMMIT on placeholders continues working.
        assert_eq!(XMemVirtualAlloc(base, PAGE, MEM_COMMIT, GRAPHICS, PAGE_READWRITE), base);
        assert_eq!(XMemVirtualAlloc(second, PAGE, MEM_COMMIT | PAGES_64K, GRAPHICS, PAGE_READONLY), second);
        // SAFETY: 'base' was committed read-write above.
        unsafe { base.cast::<u32>().write_volatile(0xCAFE_BABE) };
        assert_eq!(query_region(third as usize).unwrap().State, MEM_RESERVE);

        // Collision at existing late-committed private allocations and mixed spans must fail.
        for at in [base, second] {
            let result = XMemVirtualAlloc(at, PAGE, MEM_RESERVE | MEM_COMMIT, GRAPHICS, PAGE_READWRITE);
            // SAFETY: read the calling thread's error right after the failure.
            let error = unsafe { GetLastError() };
            assert!(result.is_null(), "fixed reserve+commit at private allocation {at:p} must fail");
            assert_eq!(error, ERROR_INVALID_ADDRESS);
        }
        let mixed = XMemVirtualAlloc(second, 2 * PAGE, MEM_RESERVE | MEM_COMMIT, GRAPHICS, PAGE_READWRITE);
        // SAFETY: read the calling thread's error right after the failure.
        let mixed_err = unsafe { GetLastError() };
        assert!(mixed.is_null());
        assert_eq!(mixed_err, ERROR_INVALID_ADDRESS);
        assert_eq!(query_region(second as usize).unwrap().Protect, PAGE_READONLY);
        // SAFETY: 'base' stayed committed read-write with its written value intact.
        assert_eq!(unsafe { base.cast::<u32>().read_volatile() }, 0xCAFE_BABE);
        assert_eq!(query_region(third as usize).unwrap().State, MEM_RESERVE);

        // Collision at a standalone existing private allocation must fail.
        let standalone = XMemVirtualAlloc(std::ptr::null_mut(), PAGE, MEM_RESERVE | MEM_COMMIT, GRAPHICS, PAGE_READWRITE);
        assert!(!standalone.is_null());
        let dup = XMemVirtualAlloc(standalone, PAGE, MEM_RESERVE | MEM_COMMIT, GRAPHICS, PAGE_READWRITE);
        // SAFETY: read the calling thread's error right after the failure.
        let dup_err = unsafe { GetLastError() };
        assert!(dup.is_null());
        assert_eq!(dup_err, ERROR_INVALID_ADDRESS);

        // Explicit MEM_REPLACE_PLACEHOLDER matches VirtualAlloc2 semantics:
        // rejects unsplit subranges, existing private pages, and commit-only flags;
        // succeeds on an exact (split) placeholder while preserving neighbors.
        let explicit = reserve_pages(2);
        let explicit_second = explicit.wrapping_byte_add(PAGE);
        assert!(XMemVirtualAlloc(explicit, PAGE, MEM_RESERVE | MEM_COMMIT | MEM_REPLACE_PLACEHOLDER, GRAPHICS, PAGE_READWRITE).is_null());
        assert!(XMemVirtualAlloc(base, PAGE, MEM_RESERVE | MEM_COMMIT | MEM_REPLACE_PLACEHOLDER, GRAPHICS, PAGE_READWRITE).is_null());
        assert!(XMemVirtualAlloc(explicit, 2 * PAGE, MEM_COMMIT | MEM_REPLACE_PLACEHOLDER, GRAPHICS, PAGE_READWRITE).is_null());
        // SAFETY: split our first placeholder page out, preserving the placeholder.
        assert_ne!(unsafe { VirtualFree(explicit, PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) }, 0);
        assert_eq!(
            XMemVirtualAlloc(explicit, PAGE, MEM_RESERVE | MEM_COMMIT | MEM_REPLACE_PLACEHOLDER, GRAPHICS, PAGE_READWRITE),
            explicit
        );
        assert_eq!(commit_at(explicit_second, PAGE), explicit_second);

        // Free-address fixed MEM_RESERVE | MEM_COMMIT control succeeds.
        let fence = reserve_pages(3);
        let middle = fence.wrapping_byte_add(PAGE);
        let fence_tail = fence.wrapping_byte_add(2 * PAGE);
        // SAFETY: split out then release the middle placeholder page, freeing its address.
        assert_ne!(unsafe { VirtualFree(middle, PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) }, 0);
        assert_ne!(unsafe { VirtualFree(middle, 0, MEM_RELEASE) }, 0);
        assert_eq!(
            XMemVirtualAlloc(middle, PAGE, MEM_RESERVE | MEM_COMMIT, GRAPHICS, PAGE_READWRITE),
            middle
        );
        assert_eq!(query_region(middle as usize).unwrap().State, MEM_COMMIT);
        // A plain reservation is not a physical-page reservation, so it is not
        // inserted; 'forget_range' kept both neighbouring placeholder pieces.
        assert!(!physical().reservations.contains_key(&(middle as usize)));
        assert!(physical().reservations.contains_key(&(fence as usize)));
        assert!(physical().reservations.contains_key(&(fence_tail as usize)));

        release_parts(&[base, second, third, standalone, explicit, explicit_second, fence, middle, fence_tail]);
    }

    #[test]
    fn late_commit_failure_rolls_back_private_spans_and_protections() {
        use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, PAGE_READONLY};
        let _guard = physical_bytes_guard();

        let base = reserve_pages(2);
        let second_page = base.wrapping_byte_add(PAGE);
        assert_eq!(commit_at(base, PAGE), base);

        let earlier = base.wrapping_byte_add(4096);
        let decommit_1 = base.wrapping_byte_add(2 * 4096);
        let decommit_2 = base.wrapping_byte_add(4 * 4096);
        // SAFETY: all sub-spans lie within the committed first 64 KiB private allocation.
        assert_ne!(unsafe { VirtualProtect(earlier, 4096, PAGE_READONLY, &mut 0) }, 0);
        assert_ne!(unsafe { VirtualFree(decommit_1, 4096, MEM_DECOMMIT) }, 0);
        assert_ne!(unsafe { VirtualFree(decommit_2, 4096, MEM_DECOMMIT) }, 0);

        let mut injected = false;
        let failed = virtual_alloc_with(
            base,
            2 * PAGE,
            MEM_COMMIT,
            GRAPHICS,
            PAGE_READWRITE,
            |span, kind, protect| {
                if span.start == decommit_2 as usize {
                    injected = true;
                    // SAFETY: simulate Windows failing commit on the second decommitted span.
                    unsafe { SetLastError(ERROR_COMMITMENT_LIMIT) };
                    Err(ERROR_COMMITMENT_LIMIT)
                } else {
                    commit_private(span, kind, protect)
                }
            },
        );
        // SAFETY: read the calling thread's error immediately after failure.
        let error = unsafe { GetLastError() };

        assert!(injected);
        assert!(failed.is_null());
        assert_eq!(error, ERROR_COMMITMENT_LIMIT);
        assert_eq!(
            query_region(decommit_1 as usize).unwrap().State,
            MEM_RESERVE,
            "first decommitted span must be restored to MEM_RESERVE"
        );
        assert_eq!(query_region(decommit_2 as usize).unwrap().State, MEM_RESERVE);
        let earlier_info = query_region(earlier as usize).unwrap();
        assert_eq!(
            (earlier_info.State, earlier_info.Protect),
            (MEM_COMMIT, PAGE_READONLY),
            "earlier span protection must be restored"
        );
        assert_eq!(query_region(second_page as usize).unwrap().State, MEM_RESERVE);
        assert!(physical().placeholders.exact(second_page as usize, PAGE));
        assert!(!physical().private_commits.contains_key(&(second_page as usize)));

        // Clean retry without fault injection must succeed.
        assert_eq!(commit_at(base, 2 * PAGE), base);
        for ptr in [base, earlier, decommit_1, decommit_2, second_page] {
            let info = query_region(ptr as usize).unwrap();
            assert_eq!((info.State, info.Protect), (MEM_COMMIT, PAGE_READWRITE));
            // SAFETY: all pages in the 2-page range are now committed read-write.
            unsafe { ptr.cast::<u32>().write_volatile(77) };
        }
        release_parts(&[base, second_page]);
    }

    #[test]
    fn late_commit_view_failure_rolls_back_gaps_and_private_spans() {
        use windows_sys::Win32::System::Memory::PAGE_READONLY;
        let _guard = physical_bytes_guard();

        let base = reserve_pages(3);
        let first = base as usize;
        let gap = first + PAGE;
        let view = first + 2 * PAGE;
        // Build a real reserved view over the third page.
        // SAFETY: an unnamed pagefile section owned by 'Section' below.
        let handle = unsafe {
            CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE | SEC_RESERVE, 0, PAGE as u32, std::ptr::null())
        };
        assert!(!handle.is_null());
        let raw = handle;
        // SAFETY: the test owns the newly created mapping handle.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        let section = Arc::new(Section(handle, Box::new([0.into()]), PAGE, Mutex::default(), false));
        {
            let mut physical = physical();
            assert!(replace_placeholder(&mut physical, view, PAGE, || {
                // SAFETY: replace only the exact placeholder with our one-page section.
                unsafe {
                    MapViewOfFile3(raw, GetCurrentProcess(), view as *const c_void, 0, PAGE, MEM_REPLACE_PLACEHOLDER,
                        PAGE_READWRITE, std::ptr::null_mut(), 0).Value as usize == view
                }
            }));
            physical.views.insert(view, (PAGE, Slice { section: section.clone(), index: 0 }));
        }
        // Commit the first page through the public late-commit path.
        assert_eq!(commit_at(base, PAGE), base);
        let earlier = first + 4096;
        let decommitted = first + 2 * 4096;
        // SAFETY: both sub-spans lie within the committed private first page.
        assert_ne!(unsafe { VirtualProtect(earlier as *const c_void, 4096, PAGE_READONLY, &mut 0) }, 0);
        assert_ne!(unsafe { VirtualFree(decommitted as *mut c_void, 4096, MEM_DECOMMIT) }, 0);

        let slice = Slice { section: section.clone(), index: 0 };
        let private_spans = [
            PrivateSpan { range: first..earlier, prior: PriorState::Committed { protect: PAGE_READWRITE } },
            PrivateSpan { range: earlier..decommitted, prior: PriorState::Committed { protect: PAGE_READONLY } },
            PrivateSpan { range: decommitted..first + 3 * 4096, prior: PriorState::Decommitted },
            PrivateSpan { range: first + 3 * 4096..first + PAGE, prior: PriorState::Committed { protect: PAGE_READWRITE } },
        ];
        let result = {
            let mut physical = physical();
            commit_ranges_with(
                &mut physical,
                &[gap..gap + PAGE],
                &private_spans,
                &[(view..view + PAGE, slice.clone())],
                PAGE_READWRITE,
                commit_private,
                |_, _, _| {
                    // SAFETY: simulate view commit failing with ERROR_COMMITMENT_LIMIT.
                    unsafe { SetLastError(ERROR_COMMITMENT_LIMIT) };
                    false
                },
            )
        };
        // SAFETY: read the calling thread's error immediately after rollback.
        let error = unsafe { GetLastError() };
        assert_eq!(result, Err(ERROR_COMMITMENT_LIMIT));
        assert_eq!(error, ERROR_COMMITMENT_LIMIT);
        assert_eq!(query_region(decommitted).unwrap().State, MEM_RESERVE);
        let earlier_info = query_region(earlier).unwrap();
        assert_eq!((earlier_info.State, earlier_info.Protect), (MEM_COMMIT, PAGE_READONLY));
        assert_eq!(query_region(gap).unwrap().State, MEM_RESERVE);
        assert!(physical().placeholders.exact(gap, PAGE));
        assert!(!physical().private_commits.contains_key(&gap));

        // Clean retry with real view commit succeeds.
        let result = {
            let mut physical = physical();
            commit_ranges_with(
                &mut physical,
                &[gap..gap + PAGE],
                &private_spans,
                &[(view..view + PAGE, slice)],
                PAGE_READWRITE,
                commit_private,
                commit,
            )
        };
        assert_eq!(result, Ok(()));
        assert_eq!(query_region(decommitted).unwrap().State, MEM_COMMIT);
        assert_eq!(query_region(earlier).unwrap().Protect, PAGE_READWRITE);
        assert_eq!(query_region(gap).unwrap().State, MEM_COMMIT);
        assert_eq!(query_region(view).unwrap().State, MEM_COMMIT);

        assert_eq!(XMemMapPhysicalPages(view as *mut c_void, 1, std::ptr::null()), view as *mut c_void);
        release_parts(&[base, gap as *mut c_void, view as *mut c_void]);
    }
}
