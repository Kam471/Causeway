//! Host textures for the textures the title places, cut from heaps that
//! stay.
//!
//! A committed texture is an allocation of the graphics kernel's on
//! Microsoft's runtime, and the title places textures by the thousand a
//! second while it streams: a capture of a drive had 171,774 of them in
//! 150 s at 0.31 ms each on the title's render thread, 72% of the time of
//! its long frames. A texture placed in a heap that
//! is there already asks the kernel for nothing.
//!
//! The heaps and their pieces are D3D12 Memory Allocator's (`d3d12ma/`,
//! built by `build.rs`), behind the functions here: heaps of [`BLOCK`]
//! bytes in two pools of the layer's, by what they may hold
//! (`d3d12ma/shim.cpp` has why the pools are the layer's and their heaps of
//! one size), and a piece taken back when the host destroys the texture
//! placed in it (the piece is the texture's private data).
//!
//! Whether a heap may be made for a texture is the budget's word
//! (`crate::cardmem::may_grow`): while the card's use with one more heap is
//! at or under the target, it may; from there a texture takes free space of
//! the heaps there are, which `crate::mips` holds free by dropping kept
//! textures. A texture that finds no room there has a heap made all the
//! same, counted: it is one the title shows. A texture larger than a heap
//! has a heap of its own, counted.
//!
//! A texture that takes 128 KiB or less at the default 64 KiB is placed
//! on 4 KiB instead where the host allows it and it then takes less
//! (`d3d12ma/shim.cpp` `on_4k`): the title streams tens of thousands of
//! textures smaller than 64 KiB, and at the default each takes that. They
//! have heaps of their own, so that their coming and going leaves the
//! larger textures' heaps whole spaces.
//! Counted with the budget's line (`crate::cardmem`).
//!
//! **The reserve.** A heap made while the title streams is a driver call
//! that the frame which needs it waits for: a run of the drive made a new
//! heap of 64 MB every few seconds as the world loaded, and the frames it
//! fell in took 0.5 to 0.8 s. `LARP_CARD_RESERVE_MB` (MB; 0, the default,
//! is no reserve and the pools as they were) makes that many MB of the
//! pools' heaps at the device's making, on a thread of its own, from the
//! budget the layer goes by (`crate::cardmem::budget`) less a GB
//! ([`reserve_heaps`]). They are the pools' blocks from then on: a texture
//! takes one of them as it would any other, and a heap is made only where
//! none of the blocks there are has room for it.
//!
//! The layer lets a texture go only once the submissions that name
//! it have finished, so a piece is not taken again while the card may use
//! it. A piece holds what the texture before it held: the levels a
//! placement shows are uploaded before they are read
//! (`crate::texevents`).

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_RESOURCE_STATES, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter, IDXGIFactory4};
use windows::core::{HRESULT, Interface};

unsafe extern "C" {
    fn larp_d3d12ma_create(
        device: *mut c_void,
        adapter: *mut c_void,
        block: u64,
        reserve: u32,
        heaps: *mut *mut c_void,
    ) -> HRESULT;
    fn larp_d3d12ma_texture(
        heaps: *mut c_void,
        device: *mut c_void,
        desc: *const D3D12_RESOURCE_DESC,
        state: i32,
        grow: i32,
        texture: *mut *mut c_void,
        bytes: *mut u64,
        how: *mut u32,
        saved: *mut u64,
    ) -> HRESULT;
    fn larp_d3d12ma_bytes(heaps: *mut c_void, all: *mut u64, taken: *mut u64);
    fn larp_d3d12ma_blocks(heaps: *mut c_void, count: *mut u64, bytes: *mut u64);
}

/// The size of a heap of the pools': textures of up to this are cut from
/// such heaps (the allocator's own default size for its heaps).
pub(crate) const BLOCK: u64 = 64 << 20;

/// The allocator and its pools (the shim's `Heaps`), kept for the run.
struct Allocator(*mut c_void);
// SAFETY: D3D12 Memory Allocator's allocator is made for use from any
// thread (its own locks).
unsafe impl Send for Allocator {}
// SAFETY: as above.
unsafe impl Sync for Allocator {}

static ALLOCATOR: OnceLock<Option<Allocator>> = OnceLock::new();

/// The heaps of [`BLOCK`] the pools were given up front (the reserve,
/// module comment); 0 when none was asked for or the card refused it.
static RESERVED: AtomicU64 = AtomicU64::new(0);

/// The budget's bytes a reserve leaves: what everything else on the card
/// has to live with.
const RESERVE_HEADROOM: u64 = 1024 << 20;

/// The reserve `LARP_CARD_RESERVE_MB` asks for, in MB; 0, the default, is
/// none and today's behaviour.
fn reserve_asked() -> u64 {
    static ASKED: OnceLock<u64> = OnceLock::new();
    *ASKED.get_or_init(|| match std::env::var("LARP_CARD_RESERVE_MB") {
        Ok(v) => v.trim().parse().unwrap_or(0),
        Err(_) => 0,
    })
}

/// The heaps of [`BLOCK`] `asked_mb` may reserve against `budget`: whole
/// heaps, and no more than the budget less [`RESERVE_HEADROOM`].
fn reserve_heaps(asked_mb: u64, budget: u64) -> u64 {
    asked_mb.saturating_mul(1 << 20).min(budget.saturating_sub(RESERVE_HEADROOM)) / BLOCK
}

/// Starts the reserve of texture heaps at the device's making: a thread of
/// the layer's makes the allocator, and its pools' blocks with it, since
/// D3D12 Memory Allocator, the device and its heaps are free-threaded. The
/// first texture waits for the allocator meanwhile. Nothing is started
/// with `LARP_CARD_RESERVE_MB` unset or 0.
pub(crate) fn reserve_at_start(host: &'static crate::host::Host) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if reserve_asked() == 0 {
        return;
    }
    ONCE.call_once(|| {
        let start = move || {
            let _ = allocator(host);
        };
        if let Err(e) = std::thread::Builder::new().name("larp-card-reserve".into()).spawn(start) {
            tracing::warn!(error = %e, "card memory: no thread for the reserve of texture heaps; the first texture makes it");
        }
    });
}

/// The heaps of [`BLOCK`] the reserve made up front; they are the pools'
/// blocks like any other since.
pub(crate) fn reserved() -> u64 {
    RESERVED.load(Relaxed)
}

fn allocator(host: &crate::host::Host) -> Option<&'static Allocator> {
    ALLOCATOR
        .get_or_init(|| {
            // The budget's, less its headroom: with no figures, none, and
            // none asked for asks it nothing.
            let asked = reserve_asked();
            let reserve =
                if asked == 0 { 0 } else { crate::cardmem::budget().map_or(0, |budget| reserve_heaps(asked, budget)) };
            // SAFETY: plain queries and object creation; the allocator
            // holds the device and the adapter it is given.
            let make = |reserve: u32| unsafe {
                (|| -> windows::core::Result<Allocator> {
                    let adapter: IDXGIAdapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))?
                        .EnumAdapterByLuid(host.device.GetAdapterLuid())?;
                    let mut allocator = std::ptr::null_mut();
                    larp_d3d12ma_create(host.device.as_raw(), adapter.as_raw(), BLOCK, reserve, &mut allocator).ok()?;
                    Ok(Allocator(allocator))
                })()
            };
            let started = Instant::now();
            // A reserve the card refuses is no reserve: the pools are made
            // again with none, as they were without the switch.
            let (made, reserved) = match make(u32::try_from(reserve).unwrap_or(u32::MAX)) {
                Err(e) if reserve > 0 => {
                    tracing::warn!(
                        error = %e,
                        heaps = reserve,
                        "card memory: no room for the reserve of texture heaps; the pools are made with none"
                    );
                    (make(0), 0)
                }
                made => (made, reserve),
            };
            match made {
                Ok(allocator) => {
                    RESERVED.store(reserved, Relaxed);
                    if asked > 0 {
                        tracing::info!(
                            "card memory: {} heaps of {} MB reserved for textures at the device's making (of {} MB \
                             asked), in {} ms",
                            reserved,
                            BLOCK >> 20,
                            asked,
                            started.elapsed().as_millis()
                        );
                    }
                    tracing::info!(
                        "placed textures: host textures cut from D3D12 Memory Allocator's heaps of {} MB in the \
                         layer's pools, a heap made while the card's budget allows",
                        BLOCK >> 20
                    );
                    Some(allocator)
                }
                Err(e) => {
                    tracing::error!(error = %e, "placed textures: no allocator for their host textures: none is made");
                    None
                }
            }
        })
        .as_ref()
}

/// A host texture of `desc` (the host's layout) in `state`, placed in a
/// piece of a heap of the allocator's (module comment: whether one may be
/// made for it). `None`, said once, if the allocator or the host refuses
/// it.
#[track_caller]
pub(crate) fn texture(
    host: &crate::host::Host,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Option<ID3D12Resource> {
    let allocator = allocator(host)?;
    let mut texture = std::ptr::null_mut();
    let (mut bytes, mut how, mut saved) = (0u64, 0u32, 0u64);
    let grow = crate::cardmem::may_grow(BLOCK);
    // SAFETY: the allocator and the device are live; `desc` is a whole
    // description the caller holds; the out pointers are ours.
    let made = unsafe {
        larp_d3d12ma_texture(
            allocator.0,
            host.device.as_raw(),
            desc,
            state.0,
            grow.into(),
            &mut texture,
            &mut bytes,
            &mut how,
            &mut saved,
        )
    };
    if made.is_err() || texture.is_null() {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::error!(
                error = %windows::core::Error::from(made),
                bytes,
                "placed textures: a host texture could not be placed in a heap: none is made (said once)"
            );
        });
        return None;
    }
    match how & 3 {
        1 => crate::cardmem::add(crate::cardmem::PAST_TARGET, 1),
        2 => crate::cardmem::add(crate::cardmem::OWN_HEAP, 1),
        _ => {}
    }
    crate::cardmem::add(crate::cardmem::PLACED, 1);
    if how & 4 != 0 {
        crate::cardmem::add(crate::cardmem::PLACED_SMALL, 1);
        crate::cardmem::add(crate::cardmem::PLACED_SMALL_SAVED, saved);
    }
    crate::made::at("texture placed in a heap", bytes);
    // SAFETY: a reference the call gave us.
    Some(unsafe { ID3D12Resource::from_raw(texture) })
}

/// The bytes of the heaps on the card and, of them, those in pieces taken
/// (the allocator's own counts); `None` before the first texture. A piece
/// given back is free space of its heap, for the next texture: the heap
/// itself goes back to the system only when it is empty, so letting
/// textures go lowers the second figure and, as a rule, not the card's
/// memory in use.
pub(crate) fn bytes() -> Option<[u64; 2]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut heaps, mut taken) = (0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe { larp_d3d12ma_bytes(allocator.0, &mut heaps, &mut taken) };
    Some([heaps, taken])
}

/// The pools' heaps, their count and bytes, and the bytes of all the
/// allocator's heaps (the rest are heaps of one texture); `None` before
/// the first texture. A pass over the heaps: for a line, not a frame.
pub(crate) fn blocks() -> Option<[u64; 3]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut count, mut pooled, mut all, mut taken) = (0u64, 0u64, 0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe {
        larp_d3d12ma_blocks(allocator.0, &mut count, &mut pooled);
        larp_d3d12ma_bytes(allocator.0, &mut all, &mut taken);
    }
    Some([count, pooled, all])
}

#[cfg(test)]
mod tests {
    use super::{BLOCK, RESERVE_HEADROOM, reserve_heaps};

    #[test]
    fn a_reserve_is_whole_heaps_and_leaves_a_gb_of_the_budget() {
        let budget = 15 << 30;
        assert_eq!(reserve_heaps(0, budget), 0);
        assert_eq!(reserve_heaps(2048, budget), (2048 << 20) / BLOCK);
        // The headroom: the budget less a GB, whatever is asked.
        assert_eq!(reserve_heaps(u64::MAX, budget), (budget - RESERVE_HEADROOM) / BLOCK);
        assert_eq!(reserve_heaps(100_000, budget), (budget - RESERVE_HEADROOM) / BLOCK);
        // A budget that no reserve fits under.
        assert_eq!(reserve_heaps(4096, RESERVE_HEADROOM), 0);
        assert_eq!(reserve_heaps(4096, 0), 0);
    }
}
