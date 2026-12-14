//! Host DLLs for benchmark and script tools (VIrage, ScriptHook VI's victory host): the DLLs named in
//! `LARP_LOAD_DLLS`, `VICTORY_LOAD_DLLS` or `KELVAROQ_LOAD_DLLS` (`;`-separated paths) are loaded
//! once the title is mapped and before its code runs, and each one's `victory_on_title_mapped`
//! export, if it has one, is called with the title's base, size and path. Unset: nothing happens.
//! `LARP_HOST_DLLS=0` ignores the lists. A DLL that fails to load, has no export or returns nonzero
//! is logged and skipped; the title runs on. Same contract as ScriptHook VI's
//! `hosts/victory/load_host_dlls.patch` (MIT, modpapi), so its DLLs work unchanged.

use std::path::Path;

/// What `victory_on_title_mapped` gets (version 1).
#[repr(C)]
struct TitleInfo {
    struct_size: u32,
    version: u32,
    image_base: *mut core::ffi::c_void,
    image_size: u64,
    exe_path: *const u16,
}

/// The DLL paths to load, from the first of the three variables that is set.
fn listed() -> Vec<String> {
    if std::env::var("LARP_HOST_DLLS").is_ok_and(|v| matches!(v.trim(), "0" | "off")) {
        return Vec::new();
    }
    ["LARP_LOAD_DLLS", "VICTORY_LOAD_DLLS", "KELVAROQ_LOAD_DLLS"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.trim().is_empty()))
        .map(|s| split(&s))
        .unwrap_or_default()
}

fn split(list: &str) -> Vec<String> {
    list.split(';').map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned).collect()
}

pub fn load(base: usize, size: u64, exe: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    let paths = listed();
    if paths.is_empty() {
        return;
    }
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> { s.encode_wide().chain(Some(0)).collect() };
    // Kept for the whole run: a DLL may hold on to the path.
    let exe_w: &'static [u16] = Vec::leak(wide(exe.as_os_str()));
    for path in paths {
        let path_w = wide(std::ffi::OsStr::new(&path));
        // SAFETY: a NUL-terminated path; the module stays loaded for the run.
        let module = unsafe { LoadLibraryW(path_w.as_ptr()) };
        if module.is_null() {
            tracing::warn!("host dll {path}: not loaded ({})", std::io::Error::last_os_error());
            continue;
        }
        // SAFETY: a NUL-terminated name and a loaded module.
        let Some(entry) = (unsafe { GetProcAddress(module, c"victory_on_title_mapped".as_ptr().cast()) }) else {
            tracing::info!("host dll {path}: loaded, no victory_on_title_mapped export");
            continue;
        };
        let info = TitleInfo {
            struct_size: size_of::<TitleInfo>() as u32,
            version: 1,
            image_base: base as *mut _,
            image_size: size,
            exe_path: exe_w.as_ptr(),
        };
        // SAFETY: the export's documented signature; `info` outlives the call.
        let entry: unsafe extern "C" fn(*const TitleInfo) -> i32 = unsafe { std::mem::transmute(entry) };
        let rc = unsafe { entry(&info) };
        tracing::info!("host dll {path}: victory_on_title_mapped returned {rc}");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_list_is_split_on_semicolons_and_blanks_dropped() {
        assert_eq!(super::split(" a.dll ; ;b c.dll;"), vec!["a.dll".to_owned(), "b c.dll".to_owned()]);
        assert!(super::split("").is_empty());
    }
}
