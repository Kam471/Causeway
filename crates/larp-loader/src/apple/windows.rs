use super::cache_line::Operation;
use super::{lower, scan, slot, wide};
use crate::PreparedImage;
use anyhow::{Context, Result, ensure};
use larp_core::virtual_cpu::virtual_apple;
use std::ffi::{CStr, c_char};
use std::ptr;
use std::sync::OnceLock;
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
    PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, VirtualFree, VirtualProtect, VirtualQuery,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

fn apple_wine() -> bool {
    static APPLE: OnceLock<bool> = OnceLock::new();
    *APPLE.get_or_init(|| {
        // SAFETY: ntdll is loaded for the lifetime of the process. Both
        // exported functions are Wine's, and host strings are static.
        unsafe {
            let dll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
            if dll.is_null() || !crate::on_wine() {
                return false;
            }
            if let Some(host) = GetProcAddress(dll, c"wine_get_host_version".as_ptr().cast()) {
                type Host = unsafe extern "C" fn(*mut *const c_char, *mut *const c_char);
                let host: Host = std::mem::transmute(host);
                let mut name = ptr::null();
                let mut version = ptr::null();
                host(&mut name, &mut version);
                if !name.is_null() && CStr::from_ptr(name).to_bytes() == b"Darwin" {
                    return true;
                }
            }
        }
        // Some builds omit the host export. On Apple Silicon the
        // translated x64 CPU also identifies the runtime.
        virtual_apple()
    })
}

/// Require both Wine and Rosetta's virtual CPU for translated AVX checks.
/// Wine on an Intel Mac still uses ordinary x86 state detection.
pub fn rosetta_wine() -> bool {
    apple_wine() && virtual_apple()
}

struct Block(*mut u8);

fn mapped_code(base: usize, address: usize, bytes: usize) -> bool {
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: query the mapping without reading the candidate address.
    let found = unsafe {
        VirtualQuery(
            address as *const _,
            &mut info,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    found != 0
        && info.AllocationBase as usize == base
        && info.State == MEM_COMMIT
        && info.Protect & PAGE_GUARD == 0
        && matches!(
            info.Protect & 0xff,
            PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY
        )
        && address
            .checked_sub(info.BaseAddress as usize)
            .and_then(|offset| offset.checked_add(bytes))
            .is_some_and(|end| end <= info.RegionSize)
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: only unpublished blocks are dropped.
        unsafe { VirtualFree(self.0.cast(), 0, MEM_RELEASE) };
    }
}

/// # Safety
/// The prepared PE is mapped at base, and no thread runs its code yet.
pub(in crate::apple) unsafe fn install(
    base: usize,
    size: usize,
    sites: &[scan::Site<'_>],
) -> Result<usize> {
    if sites.is_empty() {
        return Ok(0);
    }
    let len = sites
        .iter()
        .try_fold(0usize, |len, site| len.checked_add(slot(site)))
        .context("Too many translated instructions")?;
    let code = Block(crate::tls::near_block(base, size, len)?);
    let mut ready = Vec::new();
    let mut cursor = 0;
    for site in sites {
        if !mapped_code(base, site.op.ip() as usize, site.original.len()) {
            continue;
        }
        // SAFETY: one disjoint, initially writable slot per translated site.
        let at = unsafe { code.0.add(cursor) };
        let Some((jump, body)) = lower(site, at as u64) else {
            continue;
        };
        // SAFETY: lower checks the length. The buffer is ours alone.
        unsafe { ptr::copy_nonoverlapping(body.as_ptr(), at, body.len()) };
        ready.push((site, jump));
        cursor += slot(site);
    }
    if ready.is_empty() {
        return Ok(0);
    }
    let mut old = 0;
    // SAFETY: the entire newly allocated block is initialized before
    // making it executable. No branch can reach it until we publish it.
    unsafe {
        ensure!(
            VirtualProtect(code.0.cast(), len, PAGE_EXECUTE_READ, &mut old) != 0,
            "Cannot protect the Apple translation code"
        );
        ensure!(
            FlushInstructionCache(GetCurrentProcess(), code.0.cast(), len) != 0,
            "Cannot synchronize the Apple translation code"
        );
    }
    // Keep the code mapped as long as its callers can run, including
    // after a partial install. No Rust references alias the mapped image.
    let mut code = Some(code);
    let mut done = 0;
    for (site, jump) in ready {
        // SAFETY: whole verified instructions per site. The loader
        // rechecks it against the prepared file, so a relocation or TLS
        // rewrite that changed the bytes cannot be overwritten here.
        if unsafe { crate::detour::patch(site.op.ip() as usize, site.original, &jump) }.is_ok() {
            if let Some(published) = code.take() {
                std::mem::forget(published);
            }
            done += 1;
        }
    }
    Ok(done)
}

/// # Safety
/// Same contract as install. Only the layer's own mapped copy is changed.
pub(crate) unsafe fn translate(base: usize, image: &PreparedImage) -> Result<()> {
    if !apple_wine() {
        return Ok(());
    }
    let stores = larp_core::switch_on("LARP_ROSETTA_STORES");
    let clears = larp_core::switch_on("LARP_ROSETTA_ZERO") && crate::console_insn::patches_clzero();
    let writebacks = rosetta_wine() && larp_core::switch_on("LARP_ROSETTA_CLWB");
    let split = rosetta_wine() && std::env::var("LARP_ROSETTA_WIDE").as_deref() == Ok("1");
    if !stores && !clears && !writebacks && !split {
        return Ok(());
    }
    let mut sites = scan::image(image, base as u64, split);
    sites.retain(|s| match s.cache_loop.map(|l| l.operation) {
        None if wide::supported(&s.op) => split,
        None => stores,
        Some(Operation::Clear) => clears,
        Some(Operation::WriteBack) => writebacks,
    });
    let count = |op| {
        sites
            .iter()
            .filter(|s| s.cache_loop.is_some_and(|l| l.operation == op))
            .count()
    };
    let clearing = count(Operation::Clear);
    let flushing = count(Operation::WriteBack);
    let wide = sites.iter().filter(|s| wide::supported(&s.op)).count();
    let size = image.info.size_of_image as usize;
    // SAFETY: the loader supplies the mapping described by image.
    let done = unsafe { install(base, size, &sites) }?;
    tracing::info!(
        vector_stores = sites.len() - clearing - flushing - wide,
        wide_stores = wide,
        clear_loops = clearing,
        write_back_loops = flushing,
        translated = done,
        skipped = sites.len() - done,
        "Apple guest instructions"
    );
    Ok(())
}
