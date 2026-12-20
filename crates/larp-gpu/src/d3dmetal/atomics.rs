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
