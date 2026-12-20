//! Live test for the guest's translated write-watch path. Only execute
//! code produced from the fixed synthetic functions in fixture.rs.
use anyhow::{Context, Result, ensure};
use std::ffi::c_void;
use std::ptr;
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{
    GetWriteWatch, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE,
    VirtualAlloc, VirtualFree, VirtualProtect,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use super::{SLOT, fixture, lower, scan};

const PAGE: usize = 1 << 16;
const WATCH: u32 = 0x20_0000; // MEM_WRITE_WATCH
const STRIDE: usize = 2 * SLOT;

struct Buffer(*mut u8);

impl Buffer {
    fn reserve(size: usize, kind: u32) -> Result<Self> {
        // SAFETY: request an independent region of committed data.
        let ptr = unsafe {
            VirtualAlloc(
                ptr::null(),
                size,
                MEM_COMMIT | MEM_RESERVE | kind,
                PAGE_READWRITE,
            )
        };
        ensure!(!ptr.is_null(), "Cannot allocate vector test memory");
        Ok(Self(ptr.cast()))
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: we own the entire region. No code runs after drop.
        unsafe { VirtualFree(self.0.cast(), 0, MEM_RELEASE) };
    }
}

fn dirty(memory: &Buffer) -> Result<(bool, bool)> {
    let mut list = [ptr::null_mut::<c_void>(); 64];
    let mut count = list.len();
    let mut unit = 0;
    // SAFETY: the caller supplies a two-page watch allocation. The API
    // writes at most count elements and clears only this region's marks.
    let result = unsafe {
        GetWriteWatch(
            1,
            memory.0.cast(),
            PAGE * 2,
            list.as_mut_ptr(),
            &mut count,
            &mut unit,
        )
    };
    ensure!(
        result == 0 && count <= list.len() && unit != 0,
        "Cannot query vector write watch"
    );
    let mut halves = (false, false);
    for address in &list[..count] {
        let offset = (*address as usize).wrapping_sub(memory.0 as usize);
        ensure!(offset < 2 * PAGE, "Write-watch address outside test region");
        if offset < PAGE {
            halves.0 = true;
        } else {
            halves.1 = true;
        }
    }
    Ok(halves)
}

/// Prime the two watched pages with independent byte writes before using
/// memset. A library fill can itself issue an unaligned 32-byte store,
/// which would test an *untranslated* write during fixture setup.
fn prime(memory: &Buffer) -> Result<()> {
    let middle = unsafe { memory.0.add(PAGE) };
    // SAFETY: both 64 KiB halves are committed and owned by this test.
    // Every store fixture and both sets of guard bytes fit in this span.
    unsafe {
        middle.sub(1).write_volatile(0x5a);
        middle.write_volatile(0x5a);
        ptr::write_bytes(middle.sub(128), 0x5a, 320);
    }
    ensure!(
        dirty(memory)? == (true, true),
        "Vector test setup missed a watched page"
    );
    Ok(())
}

fn functions(
    count: usize,
    make: impl Fn(u64, usize) -> Result<Vec<u8>, iced_x86::IcedError>,
) -> Result<Buffer> {
    let len = STRIDE * count;
    let code = Buffer::reserve(len, 0)?;
    for i in 0..count {
        // SAFETY: a separate pair of slots for each case.
        let entry = unsafe { code.0.add(i * STRIDE) };
        let start = entry as u64;
        let original = make(start, i)?;
        let mut sites = Vec::new();
        scan::section(&original, start, vec![0], &mut sites);
        ensure!(
            sites.len() == 1 && original.len() <= SLOT,
            "Unexpected instruction test layout"
        );
        let site = &sites[0];
        let (jump, body) =
            lower(site, start + SLOT as u64).context("Cannot translate test instruction")?;
        let offset = (site.op.ip() - start) as usize;
        // SAFETY: the first slot holds the leaf function and the second
        // its translated code. Both lengths are checked before copying.
        unsafe {
            ptr::copy_nonoverlapping(original.as_ptr(), entry, original.len());
            ptr::copy_nonoverlapping(body.as_ptr(), entry.add(SLOT), body.len());
            ptr::copy_nonoverlapping(jump.as_ptr(), entry.add(offset), jump.len());
        }
    }
    let mut old = 0;
    // SAFETY: finish all writes before switching to read/execute.
    unsafe {
        ensure!(
            VirtualProtect(code.0.cast(), len, PAGE_EXECUTE_READ, &mut old) != 0,
            "Cannot protect vector test functions"
        );
        ensure!(
            FlushInstructionCache(GetCurrentProcess(), code.0.cast(), len) != 0,
            "Cannot synchronize vector test functions"
        );
    }
    Ok(code)
}

#[repr(C)]
#[derive(Default)]
struct Report {
    before: u64,
    after: u64,
    value: u64,
    destination: u64,
    mask: [u8; 32],
    source: [u8; 32],
}

type Test = unsafe extern "system" fn(*mut u8, *const u8, *const u8, *mut Report);

/// Check every translated store at both widths on watched memory. No game,
/// mapped files, hooks, devices or exception handlers are involved.
pub fn check_vector_stores() -> Result<()> {
    ensure!(
        std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("f16c"),
        "Vector checks require AVX2 and F16C"
    );
    let code = functions(fixture::CASES.len(), |ip, i| {
        fixture::function(ip, fixture::CASES[i])
    })?;
    let memory = Buffer::reserve(PAGE * 2, WATCH)?;
    let inputs: [f32; 8] = [0., 1., -2., 65504., 0.5, 64., 4., -0.0];
    let halves: [u16; 8] = [0, 0x3c00, 0xc000, 0x7bff, 0x3800, 0x5400, 0x4400, 0x8000];
    let source = inputs.map(f32::to_le_bytes).as_flattened().to_owned();
    let encoded = halves.map(u16::to_le_bytes).as_flattened().to_owned();
    for (i, &(_, bytes, lane)) in fixture::CASES.iter().enumerate() {
        // SAFETY: the code region contains only our trusted Win64 functions.
        let test: Test = unsafe { std::mem::transmute(code.0.add(i * STRIDE)) };
        let before = if lane == 0 { 4 } else { 12 };
        for pattern in [0u8, 0x55, 0xaa, 0xff] {
            let mut mask = [0x7f; 32];
            let mut expected = [0x5a; 64];
            let dest = &mut expected[16..48];
            let mut writes = [false; 2];
            if let Some(lanes) = bytes.checked_div(lane) {
                for n in 0..lanes {
                    if pattern & (1 << n) != 0 {
                        let range = n * lane..(n + 1) * lane;
                        mask[range.end - 1] = 0x80;
                        dest[range.clone()].copy_from_slice(&source[range.clone()]);
                        writes[usize::from(range.start >= before)] = true;
                        writes[usize::from(range.end > before)] = true;
                    }
                }
            } else {
                dest[..bytes / 2].copy_from_slice(&encoded[..bytes / 2]);
                writes = [true, true];
            }
            // SAFETY: a 32-byte destination straddles the allocation's
            // midpoint with at least 16 guard bytes available on each side.
            let dst = unsafe { memory.0.add(PAGE - before) };
            let mut report = Report::default();
            prime(&memory)?;
            // SAFETY: all arguments match fixture::function's ABI. No
            // references into the watched region are live during the call.
            unsafe { test(dst, mask.as_ptr(), source.as_ptr(), &mut report) };
            let actual = unsafe { std::slice::from_raw_parts(dst.sub(16), 64) };
            ensure!(
                actual == expected && dirty(&memory)? == (writes[0], writes[1]),
                "Vector store {i} wrote the wrong lanes or pages"
            );
            ensure!(
                report.before == report.after
                    && report.value == fixture::SENTINEL
                    && report.destination == dst as u64
                    && report.source.as_slice() == source
                    && report.mask == mask,
                "Vector store {i} changed registers or flags"
            );
            if lane == 0 {
                break;
            }
        }
    }
    println!("Memory: translated vector stores matched all 34 write-watch cases.");
    check_wide(&memory)?;
    check_clears(&memory)?;
    check_write_backs(&memory)
}

#[test]
fn every_split_alignment_on_live_watched_memory() -> Result<()> {
    if std::is_x86_feature_detected!("avx2") {
        check_wide(&Buffer::reserve(PAGE * 2, WATCH)?)?;
    }
    Ok(())
}

fn check_wide(memory: &Buffer) -> Result<()> {
    let code = functions(fixture::WIDE.len(), |ip, i| {
        fixture::function(ip, (fixture::WIDE[i], 32, 0))
    })?;
    let source: [u8; 32] = std::array::from_fn(|i| (i as u8).wrapping_mul(67) ^ 0x31);
    let mask = [0x93; 32];
    let mut expected = [0x5a; 64];
    expected[16..48].copy_from_slice(&source);
    for i in 0..fixture::WIDE.len() {
        // SAFETY: only fixed synthetic functions with the Win64 Test ABI.
        let test: Test = unsafe { std::mem::transmute(code.0.add(i * STRIDE)) };
        for before in 0..=32 {
            // SAFETY: both 64 KiB regions are committed, including the
            // 16-byte canaries at either end of this 32-byte store.
            let dst = unsafe { memory.0.add(PAGE - before) };
            let mut report = Report::default();
            prime(memory)?;
            unsafe { test(dst, mask.as_ptr(), source.as_ptr(), &mut report) };
            let actual = unsafe { std::slice::from_raw_parts(dst.sub(16), 64) };
            ensure!(
                actual == expected,
                "Split store {i} offset {before} changed bytes"
            );
            let pages = dirty(memory)?;
            ensure!(
                pages == (before > 0, before < 32),
                "Split store {i} offset {before} wrong page ({}, {})",
                pages.0,
                pages.1
            );
            ensure!(
                report.before == report.after,
                "Split store {i} offset {before} changed flags (difference {:#x})",
                report.before ^ report.after
            );
            ensure!(
                report.value == fixture::SENTINEL && report.destination == dst as u64,
                "Split store {i} offset {before} changed registers"
            );
            ensure!(
                report.source == source && report.mask == mask,
                "Split store {i} offset {before} changed vectors"
            );
        }
    }
    println!("Memory: split vector stores matched all 99 write-watch cases.");
    Ok(())
}

fn check_clears(memory: &Buffer) -> Result<()> {
    type Clear = unsafe extern "system" fn(usize, usize, *mut [usize; 2]) -> usize;
    let code = functions(2, |ip, i| fixture::clearing(ip, i == 1, 64))?;
    // Keep a cache line on either side of all expected writes. Start in
    // the final line of the first page and cross it for a longer clear.
    let line = memory.0 as usize + PAGE - 64;
    for i in 0..2 {
        // SAFETY: only the translated test functions are executable.
        let clear: Clear = unsafe { std::mem::transmute(code.0.add(i * STRIDE)) };
        for (offset, len) in [(0, 0), (0, 64), (0, 128), (3, 1), (7, 65), (63, 192)] {
            let start = line + offset;
            let limit = start + len;
            let bytes = len.max(1).next_multiple_of(64);
            let mut report = [0; 2];
            prime(memory)?;
            // SAFETY: correct Win64 ABI, bounded loop and writable report.
            let after = unsafe { clear(start, limit, &mut report) };
            ensure!(
                after == start + bytes && report[1] == if i == 1 { limit } else { start },
                "Cache-line clear changed the pointer or limit"
            );
            ensure!(
                report[0] & 1 == 0 && (report[0] & 64 != 0) == (after == limit),
                "Cache-line clear lost comparison flags"
            );
            // SAFETY: bounded readback including the untouched guards.
            let actual = unsafe { std::slice::from_raw_parts((line - 64) as *const u8, 320) };
            let mut expected = [0x5a; 320];
            expected[64..64 + bytes].fill(0);
            ensure!(
                actual == expected && dirty(memory)? == (true, bytes > 64),
                "Cache-line clear wrote the wrong bytes or pages"
            );
        }
    }
    println!("Memory: translated cache-line clears matched all 12 write-watch cases.");
    Ok(())
}

type WriteBack = unsafe extern "system" fn(usize, usize, *mut [usize; 3], usize) -> usize;

fn verify_write_back(run: WriteBack, start: usize, limit: usize, end: usize) -> Result<()> {
    let mut report = [0; 3];
    // SAFETY: a translated Win64 leaf. Addresses are only used as integer
    // inputs. It accesses only the stack and the caller's private report.
    let after = unsafe { run(start, limit, &mut report, end) };
    ensure!(
        after == end && report[1] == limit,
        "Cache write-back changed the final pointer or limit"
    );
    // Compare all status flags set by CMP, including parity and auxiliary carry.
    ensure!(
        (report[0] ^ report[2]) & 0x8d5 == 0,
        "Cache write-back lost comparison flags"
    );
    Ok(())
}

fn check_write_backs(memory: &Buffer) -> Result<()> {
    let code = functions(2, |ip, i| fixture::write_back(ip, i == 1, 64))?;
    let line = memory.0 as usize + PAGE - 64;
    for i in 0..2 {
        // SAFETY: two checked, translated test functions of the declared ABI.
        let run: WriteBack = unsafe { std::mem::transmute(code.0.add(i * STRIDE)) };
        dirty(memory)?;
        for (offset, last, advance) in [
            (0, 0, 64),
            (0, 63, 64),
            (0, 64, 128),
            (0, 128, 192),
            (3, 2, 64),
            (7, 70, 64),
            (7, 71, 128),
            (63, 192, 192),
        ] {
            verify_write_back(run, line + offset, line + last, line + offset + advance)?;
        }
        // The loop cannot touch either address. Check arithmetic that
        // crosses the unsigned boundary or spans a very large interval.
        verify_write_back(run, usize::MAX - 31, 64, 96)?;
        verify_write_back(run, 17, 1 << 36, (1 << 36) + 17)?;
        ensure!(
            dirty(memory)? == (false, false),
            "Cache write-back dirtied a page"
        );
    }
    println!("Memory: translated write-back loops matched all 20 cases.");
    Ok(())
}

#[test]
fn write_back_matches_the_step_loop_for_every_pair_of_cache_line_offsets() {
    let code = functions(2, |ip, i| fixture::write_back(ip, i == 1, 64)).unwrap();
    for i in 0..2 {
        // SAFETY: same generated functions and ABI as check_write_backs.
        let run: WriteBack = unsafe { std::mem::transmute(code.0.add(i * STRIDE)) };
        for x in 0..64 {
            for y in 0..64 {
                for (start, limit) in [
                    (64 + x, y),
                    (64 + x, 64 + y),
                    (x, 512 + y),
                    (usize::MAX - 63 + x, 512 + y),
                    ((1 << 63) - 64 + x, (1 << 63) + y),
                ] {
                    let mut end = start.wrapping_add(64);
                    while end <= limit {
                        end = end.wrapping_add(64);
                    }
                    verify_write_back(run, start, limit, end).unwrap();
                }
            }
        }
    }
}

#[test]
fn real_installer_requires_executable_pages_and_unchanged_original_instructions() {
    use super::windows::install;
    let code = Buffer::reserve(PAGE, 0).unwrap();
    let start = code.0 as usize;
    let original = fixture::function(start as u64, fixture::CASES[1]).unwrap();
    let mut sites = Vec::new();
    scan::section(&original, start as u64, vec![0], &mut sites);
    assert_eq!(sites.len(), 1);
    let offset = sites[0].op.ip() as usize - start;
    // SAFETY: this private allocation holds a single synthetic function.
    // No thread calls it. Never branch to an invalidated store.
    unsafe {
        ptr::copy_nonoverlapping(original.as_ptr(), code.0, original.len());
        assert_eq!(install(start, PAGE, &sites).unwrap(), 0);
        let mut old = 0;
        assert_ne!(
            VirtualProtect(code.0.cast(), PAGE, PAGE_EXECUTE_READ, &mut old),
            0
        );
        assert_eq!(install(start, PAGE, &sites).unwrap(), 1);
        let changed = std::slice::from_raw_parts(code.0, original.len()).to_vec();
        assert_eq!(changed[..offset], original[..offset]);
        let end = offset + sites[0].original.len();
        assert_eq!(changed[end..], original[end..]);
        assert_ne!(changed[offset..end], original[offset..end]);
        // The old decode is stale now, so another pass cannot publish it.
        assert_eq!(install(start, PAGE, &sites).unwrap(), 0);
        assert_eq!(std::slice::from_raw_parts(code.0, original.len()), changed);
    }
}

#[test]
fn installed_split_and_masked_stores_use_disjoint_aligned_slots() {
    use super::windows::install;
    use iced_x86::{Decoder, DecoderOptions};
    let code = Buffer::reserve(PAGE, 0).unwrap();
    let start = code.0 as usize;
    let mut originals = Vec::new();
    let mut entries = Vec::new();
    for case in [
        (fixture::WIDE[0], 32, 0),
        fixture::CASES[1],
        (fixture::WIDE[1], 32, 0),
        fixture::CASES[7],
        (fixture::WIDE[2], 32, 0),
    ] {
        entries.push(originals.len());
        originals.extend(fixture::function((start + originals.len()) as u64, case).unwrap());
    }
    assert!(originals.len() < PAGE);
    let mut sites = Vec::new();
    scan::section(&originals, start as u64, entries, &mut sites);
    assert_eq!(sites.len(), 5);
    // SAFETY: fixed synthetic functions fully contained in this allocation.
    // No thread executes them while the private test image is being updated.
    unsafe {
        ptr::copy_nonoverlapping(originals.as_ptr(), code.0, originals.len());
        let mut old = 0;
        assert_ne!(
            VirtualProtect(code.0.cast(), PAGE, PAGE_EXECUTE_READ, &mut old),
            0
        );
        assert_eq!(install(start, PAGE, &sites).unwrap(), sites.len());
        let mut expected = None;
        for site in &sites {
            let original =
                std::slice::from_raw_parts(site.op.ip() as *const u8, site.original.len());
            let jump = Decoder::with_ip(64, original, site.op.ip(), DecoderOptions::NONE).decode();
            let next = jump.near_branch_target();
            assert!(jump.is_jmp_short_or_near());
            assert_eq!(next % 16, 0);
            if let Some(target) = expected {
                assert_eq!(next, target);
            }
            expected = Some(next + super::slot(site) as u64);
            let (entry, body) = lower(site, next).unwrap();
            assert_eq!(original, entry);
            assert_eq!(
                std::slice::from_raw_parts(next as *const u8, body.len()),
                body
            );
        }
    }
}
