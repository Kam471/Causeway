//! D3DMetal image atomics. Every translated stage on the single host
//! device must share one set of locks, even across queues and view heaps.
//! Keep the backing resource and its coherent CPU mapping alive for the
//! process. The CPU never clears a word a GPU lane might still own.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use larp_shader::emit;
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::{descriptor::host::HostHeap, host::host, hostmem::Pool};

struct Locks {
    buffer: ID3D12Resource,
    abandoned: usize,
    reported: AtomicU32,
    checked: AtomicU32,
}

static LOCKS: OnceLock<Option<Locks>> = OnceLock::new();

fn allocate() -> Option<Locks> {
    let (buffer, base) = host()?.shared_buffer(Pool::Bind, u64::from(emit::LOCK_BYTES))?;
    if base.is_null() {
        return None;
    }
    crate::host::name(&buffer, || "D3DMetal image locks".into());
    // SAFETY: a new, exclusively owned mapping. The last u32 is the
    // diagnostic counter. Zero all words before exposing the first UAV.
    let abandoned = unsafe {
        base.write_bytes(0, emit::LOCK_BYTES as usize);
        base.add(emit::LOCK_BYTES as usize - 4) as usize
    };
    tracing::info!("D3DMetal: 64-bit image updates use bounded 32-bit locks");
    Some(Locks {
        buffer,
        abandoned,
        reported: AtomicU32::new(0),
        checked: AtomicU32::new(0),
    })
}

pub(crate) fn bind(heap: &HostHeap, first_dynamic: u32) -> Option<()> {
    let slot = emit::metal_lock_slot();
    if first_dynamic.checked_add(2) != Some(slot) {
        tracing::warn!(
            slot,
            first_dynamic,
            "D3DMetal: unexpected view heap layout for image locks"
        );
        return None;
    }
    let Some(locks) = LOCKS.get_or_init(allocate) else {
        tracing::warn!("D3DMetal: could not allocate image locks");
        return None;
    };
    heap.raw_uav_at(slot, &locks.buffer, 0, u64::from(emit::LOCK_BYTES));
    Some(())
}

/// Best-effort diagnostic from the mapped counter, once per second. Only
/// the GPU writes it. A late value can be observed at the next sample.
pub(crate) fn report() {
    let Some(Some(locks)) = LOCKS.get() else {
        return;
    };
    // SAFETY: this is the aligned last dword of the persistently mapped
    // resource retained by LOCKS. Read only. No GPU synchronization here.
    let total = unsafe { (locks.abandoned as *const u32).read_volatile() };
    let previous = locks.reported.swap(total, Ordering::Relaxed);
    if total != previous {
        tracing::warn!(
            total,
            "D3DMetal: 64-bit image updates dropped at the lock retry limit"
        );
    }
}

/// Queue monitoring, lock emulation and the D3DMetal backend are all
/// required. The recovery switch only controls the extra idle check.
pub(crate) fn recovery() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        super::queue::enabled()
            && emit::metal_atomic_locks()
            && crate::portswitch::env_on("LARP_METAL_LOCK_RECOVERY")
    })
}

/// Called once by the presenter. A missing witness must not trigger a
/// synchronous drain on every subsequent frame for the same report.
/// New lost work or another increase in the counter requests a fresh check.
pub(crate) fn take_request(lost: bool) -> bool {
    let Some(Some(locks)) = LOCKS.get() else {
        return false;
    };
    let reported = locks.reported.load(Ordering::Relaxed);
    if recovery()
        && super::queue::inspect_locks(lost, reported, locks.checked.load(Ordering::Relaxed))
    {
        locks.checked.store(reported, Ordering::Relaxed);
        return true;
    }
    false
}

/// # Safety
/// On confirmation the caller excludes any CPU or GPU access to the
/// mapped lock words through return. The last word is the diagnostic
/// counter. It has a concurrent reader, so never include it in the slice.
unsafe fn clear(base: *mut u32, confirmed: bool) -> usize {
    if !confirmed {
        return 0;
    }
    let count = (emit::LOCK_BYTES as usize - 4) / 4;
    // SAFETY: a live mapping and exclusive ownership as required above.
    let words = unsafe { std::slice::from_raw_parts_mut(base, count) };
    let stale = words.iter().filter(|&&word| word != 0).count();
    if stale > 0 {
        words.fill(0);
    }
    stale
}

/// # Safety
/// Both locks must exclude new submissions. Pass true only if fresh copy
/// witnesses after settling all work have succeeded on both queues.
/// A coherent CPU write to this mapping is then visible at submission.
pub(crate) unsafe fn after_check(confirmed: bool) -> usize {
    let Some(Some(locks)) = LOCKS.get() else {
        return 0;
    };
    let base = locks.abandoned - (emit::LOCK_BYTES as usize - 4);
    // SAFETY: same proof as the caller. The retained resource has one
    // word per lock followed by the diagnostic counter.
    unsafe { clear(base as *mut u32, confirmed) }
}

/// Seed a private, production-layout buffer as if interrupted in the
/// critical section. Require both queues to deliver their markers before
/// clearing it, then hand the actual shared buffer to the atomic shader.
pub(crate) fn exercise(
    device: &windows::Win32::Graphics::Direct3D12::ID3D12Device,
) -> anyhow::Result<ID3D12Resource> {
    use anyhow::ensure;
    const DROPS: u32 = 9;
    let (buffer, base, _) = crate::host::shared::allocate(device, u64::from(emit::LOCK_BYTES))?;
    let words = base.cast::<u32>();
    let last = (emit::LOCK_BYTES as usize - 4) / 4;
    // SAFETY: private, initialized before either queue can see the resource.
    unsafe {
        words.write_bytes(0, last);
        for at in [0, last / 2, last - 1] {
            words.add(at).write(1);
        }
        words.add(last).write(DROPS);
    }
    super::queue::exercise_pair(device, |confirmed| {
        // SAFETY: the private mapped resource has never been submitted.
        unsafe {
            let released = clear(words, confirmed);
            ensure!(
                released == if confirmed { 3 } else { 0 },
                "incorrect stale image lock count"
            );
            ensure!(
                words.add(last).read() == DROPS,
                "changed the dropped image update count"
            );
            for at in [0, last / 2, last - 1] {
                ensure!(
                    words.add(at).read() == u32::from(!confirmed),
                    "unexpected image lock ownership"
                );
            }
        }
        Ok(())
    })?;
    // SAFETY: still private. Start the shader's own accounting at zero.
    unsafe {
        words.add(last).write(0);
    }
    Ok(buffer)
}
