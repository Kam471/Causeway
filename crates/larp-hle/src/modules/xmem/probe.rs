//! Synthetic, read/write-only allocations for the standalone guest check.
//! No title pointers, files or large heaps are involved.
use super::*;
use windows_sys::Win32::System::Memory::PAGE_READONLY;

fn error(operation: &str) -> String {
    format!("{operation} failed ({})", std::io::Error::last_os_error())
}

struct Allocation {
    base: *mut c_void,
    pages: usize,
    mapped: bool,
}

impl Allocation {
    fn new(pages: usize, kind: u32) -> Result<Self, String> {
        let base = XMemVirtualAlloc(
            std::ptr::null_mut(),
            pages * PAGE,
            MEM_RESERVE | kind,
            GRAPHICS,
            PAGE_READWRITE,
        );
        if base.is_null() {
            return Err(error("XMemVirtualAlloc"));
        }
        Ok(Self {
            base,
            pages,
            mapped: false,
        })
    }

    fn map(&mut self, page: &usize) -> Result<(), String> {
        self.mapped = true;
        if XMemMapPhysicalPages(self.base, 1, page) != self.base {
            return Err(error("Map physical page"));
        }
        if !writable(self.base) {
            return Err("The mapped page is not committed read/write memory".into());
        }
        Ok(())
    }
}

impl Drop for Allocation {
    fn drop(&mut self) {
        if self.mapped {
            XMemMapPhysicalPages(self.base, 1, std::ptr::null());
        }
        physical().forget_range(self.base as usize, self.pages * PAGE);
        // A partial commit can split a reservation, even on failure. Walk
        // backwards so every address we query still belongs to this probe.
        for offset in (0..self.pages).rev() {
            let at = self.base.wrapping_byte_add(offset * PAGE);
            if query_region(at as usize).is_some_and(|info| info.AllocationBase == at) {
                // SAFETY: full allocation starting at a base owned by us.
                unsafe { VirtualFree(at, 0, MEM_RELEASE) };
            }
        }
    }
}

fn writable(at: *mut c_void) -> bool {
    query_region(at as usize)
        .is_some_and(|info| info.State == MEM_COMMIT && info.Protect == PAGE_READWRITE)
}

fn aliases() -> Result<(), String> {
    struct SectionPages([usize; 2]);
    impl Drop for SectionPages {
        fn drop(&mut self) {
            XMemFreePhysicalPages(self.0.len(), self.0.as_ptr());
        }
    }
    let mut ids = [0usize; 2];
    let mut count = ids.len();
    if XMemAllocatePhysicalPages(GRAPHICS, &mut count, ids.as_mut_ptr()) == 0 {
        return Err(error("Allocate two physical pages"));
    }
    let pages = SectionPages(ids);
    let mut a = Allocation::new(1, PAGES_64K)?;
    let mut b = Allocation::new(1, PAGES_64K)?;
    a.map(&pages.0[0])?;
    b.map(&pages.0[0])?;
    // SAFETY: both views are committed and writable. Keep no references
    // across remapping, and read the same offset through each alias.
    let a_word = a.base.cast::<u32>();
    unsafe {
        a_word.write_volatile(17);
        if b.base.cast::<u32>().read_volatile() != 17 {
            return Err("Physical aliases did not share writes".into());
        }
    }
    b.map(&pages.0[1])?;
    // SAFETY: b now names the second page. Both allocations are live.
    unsafe {
        b.base.cast::<u32>().write_volatile(42);
        if a_word.read_volatile() != 17 || b.base.cast::<u32>().read_volatile() != 42 {
            return Err("Remapped physical pages did not isolate writes".into());
        }
    }
    Ok(())
}

fn write_watch() -> Result<usize, String> {
    let memory = Allocation::new(1, MEM_COMMIT)?;
    let dirty = || {
        let mut addresses = [std::ptr::null_mut(); 3];
        let mut count = addresses.len();
        let mut granularity = 0;
        // SAFETY: the entire block is ours and the output holds count
        // pointers. WRITE_WATCH_FLAG_RESET resets only our allocation.
        let result = unsafe {
            GetWriteWatch(
                1,
                memory.base,
                PAGE,
                addresses.as_mut_ptr(),
                &mut count,
                &mut granularity,
            )
        };
        if result != 0 || count > addresses.len() {
            return Err(format!("GetWriteWatch failed (status {result})"));
        }
        let mut offsets = addresses[..count]
            .iter()
            .map(|&p| (p as usize).wrapping_sub(memory.base as usize))
            .collect::<Vec<_>>();
        offsets.sort_unstable();
        Ok((granularity as usize, offsets))
    };
    dirty()?;
    // SAFETY: both bytes are inside our committed, writable allocation.
    unsafe {
        memory.base.cast::<u8>().write_volatile(17);
        memory.base.cast::<u8>().add(PAGE - 1).write_volatile(42);
    }
    let (unit, offsets) = dirty()?;
    if !unit.is_power_of_two() || unit > PAGE {
        return Err(format!("Unexpected write-watch page size {unit}"));
    }
    let expected: &[usize] = if unit == PAGE {
        &[0]
    } else {
        &[0, PAGE - unit]
    };
    if offsets != expected || !dirty()?.1.is_empty() {
        return Err("Write-watch missed changes or failed to reset".into());
    }
    Ok(unit)
}

fn late_commit() -> Result<(), String> {
    let memory = Allocation::new(3, PAGES_64K)?;
    let middle = memory.base.wrapping_byte_add(PAGE);
    let last = middle.wrapping_byte_add(PAGE);
    if XMemVirtualAlloc(memory.base, 2 * PAGE, MEM_COMMIT, GRAPHICS, PAGE_READONLY) != memory.base {
        return Err(error("Replace a placeholder with private pages"));
    }
    if XMemVirtualAlloc(middle, 2 * PAGE, MEM_COMMIT, GRAPHICS, PAGE_READWRITE) != middle {
        return Err(error("Commit across private and reserved pages"));
    }
    if !writable(middle)
        || !writable(last)
        || !query_region(memory.base as usize).is_some_and(|info| info.Protect == PAGE_READONLY)
    {
        return Err("A partial commit changed the wrong pages".into());
    }
    Ok(())
}

/// Exercise the layer's actual guest memory APIs before loading any title.
pub fn check_memory() -> Result<(), String> {
    let unit = write_watch()?;
    println!("Memory: dirty pages and reset matched ({unit} bytes per write-watch page).");
    aliases()?;
    println!("Memory: 64 KiB aliases shared writes and separated after remapping.");
    late_commit()?;
    println!("Memory: partial commit preserved the adjacent page's protection.");
    Ok(())
}
