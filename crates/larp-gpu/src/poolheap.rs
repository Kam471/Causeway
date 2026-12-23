//! The title's alias pool on the host: its resources' host copies share
//! memory where the title has them share physical pages.
//!
//! The title's render targets, the other textures its passes write and its
//! pass-lifetime buffers lie in one reservation, the alias pool, whose
//! address pages show few physical pages: resources whose passes do not
//! overlap are given the same pages.
//! A drive as a Series S had 1,739 MiB of addresses over 360 MiB of pages.
//! A host copy of memory of its own for each resource holds what the
//! addresses come to, not what the pages do: 1,072 MiB for the 530
//! resources used in one run, 1,645 for all 644.
//!
//! Here the pool's resources are placed in one heap, and two of them
//! overlap in it only if the title has them share a physical page. That
//! restriction is what makes the title's own records enough: the title
//! takes a resource into use by a barrier from the undefined layout, with
//! the discard flag or a clear behind it for a texture, and at that barrier
//! puts every resource that shares a page with it back to undefined
//! (`crate::barriers` passes them unchanged), which is what D3D12 asks of
//! resources that share memory. Two resources the title does not have
//! share get no such barriers between them, however far apart their passes
//! are, so they never overlap here. The title's pages cannot be followed
//! page by page: it gives a resource pages that are not next to each
//! other, and a placed resource is one range of its heap. So the layer
//! packs them itself under the restriction, which came to 387 MiB for
//! those 530 resources and 476 for the 644.
//!
//! **The members** are the title's objects at addresses in the pool
//! ([`member`], at `crate::resource` `create_at_address`; [`gone`] at their
//! end). The title places the pool and creates every object of it before
//! any is used, at start-up and again at a frame reset, where it frees the
//! reservation and takes a new one.
//!
//! **The layout** of a reservation is made at the first host copy asked
//! for in it ([`texture`], [`buffer`]): each member's size and alignment
//! from the device, the physical pages under it from `larp_hle`
//! (`crate::regions::pool_pages`), the members packed largest first at the
//! lowest offset where everything they would overlap shares a page with
//! them, and a heap of what that comes to. A host whose heaps hold one kind
//! of resource gets a heap for targets, one for other textures and one for
//! buffers. A member made after the layout, or whose description is not
//! the one laid out, gets memory of its own as before (counted).
//!
//! A placed resource holds its heap (private data), so a layout whose
//! reservation the title freed is dropped here and its heap goes with the
//! last resource in it.
//!
//! Sharing is for a card that has no room for a host copy each
//! (`crate::cardmem::share_pool`); with room, nothing here is used.
//!
//! Lock order: [`STATE`] is taken under a texture's own lock
//! (`crate::resource` `hosted`); a buffer's copy asks for its place with no
//! lock of `crate::shadow`'s held. Under it only the reservations' lock
//! (`crate::regions`) is taken, and `larp_hle`'s table of pages is
//! asked without waiting for it. A place is fixed per member and nothing
//! is reserved by asking: a copy made and let go unused (another thread's
//! was stored first) leaves nothing behind.

mod packing;

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::core::Interface;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_HEAP_DESC, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES, D3D12_HEAP_FLAG_NONE,
    D3D12_HEAP_FLAGS, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_HEAP_TIER_2, ID3D12Heap,
    ID3D12Resource,
};

const PAGE: usize = 64 << 10;

/// A title object at an address of the pool.
struct Member {
    /// The object (several may be made at one address; the last is the
    /// member).
    object: usize,
    /// The end of its title memory.
    end: usize,
    /// Its host copy's description (a buffer's: its bytes on 64 KiB), and
    /// the formats a texture's host copy is made castable to
    /// (`crate::formatviews::casts_for`).
    desc: D3D12_RESOURCE_DESC,
    casts: Box<[u32]>,
}

/// Where a member's host copy lies.
struct Place {
    heap: usize,
    offset: u64,
    desc: D3D12_RESOURCE_DESC,
}

/// A reservation's layout.
struct Layout {
    range: (usize, usize),
    /// Which placement of the pool it is of
    /// (`crate::regions::pool_placements`).
    placement: u64,
    heaps: Vec<ID3D12Heap>,
    /// Total bytes across `heaps`.
    held: u64,
    /// Whether this layout isolated any of its policy's own formats
    /// (e.g. R11G11B10_FLOAT).
    isolated: bool,
    places: HashMap<usize, Place>,
}

#[derive(Default)]
struct State {
    /// By address.
    members: BTreeMap<usize, Member>,
    layouts: Vec<Layout>,
    /// Largest `held` of an isolated layout published earlier in this run,
    /// so mid-game resets back to the same or smaller size keep isolation
    /// while superseded heaps drain.
    peak_isolated: u64,
    /// Reservations (with their placement) no heap could be made for: not
    /// tried again.
    refused: Vec<(usize, usize, u64)>,
}

impl State {
    fn publish(&mut self, layout: Layout) {
        if layout.isolated {
            self.peak_isolated = self.peak_isolated.max(layout.held);
        }
        self.layouts.push(layout);
    }
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

// Since the start.
const LAID_OUT: usize = 0;
const PLACED_TEXTURES: usize = 1;
const PLACED_BUFFERS: usize = 2;
/// A host copy asked for at a pool address that the layout does not have
/// (made after it), and one whose description is not the one laid out.
const LATE: usize = 3;
const UNLIKE: usize = 4;
/// The pages could not be asked without waiting; a heap was refused; a
/// placement was refused (the caller then makes the copy on its own).
const BUSY: usize = 5;
const NO_HEAP: usize = 6;
const REFUSED: usize = 7;
const COUNTS: usize = 8;
static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
/// Of the layout made last: members, the bytes of a host copy each, the
/// heaps' bytes.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// The title made `object`, of host description `desc`, at `[address,
/// end)` (a buffer's: its bytes on 64 KiB): a member, if the address is in
/// the pool.
/// `casts`: the formats a texture's host copy is made castable to.
pub(crate) fn member(object: usize, address: usize, end: usize, desc: D3D12_RESOURCE_DESC, casts: Box<[u32]>) {
    if crate::regions::pool_range_of(address).is_none() {
        return;
    }
    state().get_or_insert_with(State::default).members.insert(address, Member { object, end, desc, casts });
}

/// `object` at `address` ended.
pub(crate) fn gone(object: usize, address: usize) {
    let mut g = state();
    let Some(s) = g.as_mut() else { return };
    if s.members.get(&address).is_some_and(|m| m.object == object) {
        s.members.remove(&address);
    }
}

/// Where the host copy of the texture at `address`, of host description
/// `desc`, is placed: the heap and the offset. `None`: it is made with
/// memory of its own.
pub(crate) fn texture(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, desc);
    if found.is_some() {
        COUNT[PLACED_TEXTURES].fetch_add(1, Relaxed);
    }
    found
}

/// As [`texture`], for the host copy of the buffer at `address` of `size`
/// bytes (on 64 KiB).
pub(crate) fn buffer(address: usize, size: u64) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, &buffer_desc(size));
    if found.is_some() {
        COUNT[PLACED_BUFFERS].fetch_add(1, Relaxed);
    }
    found
}

/// A placement the host refused: the caller made the copy on its own.
pub(crate) fn refused() {
    COUNT[REFUSED].fetch_add(1, Relaxed);
}

/// `resource`, placed in `heap`, holds it until the host destroys it.
/// `false` where it cannot be made to (said once): the caller lets the
/// resource go and makes the copy on its own.
pub(crate) fn hold(resource: &ID3D12Resource, heap: &ID3D12Heap) -> bool {
    // {8E0B2F64-6C1D-4E57-9A33-51D0C7A4E2B9}
    const KEY: windows::core::GUID = windows::core::GUID::from_u128(0x8e0b2f64_6c1d_4e57_9a33_51d0c7a4e2b9);
    // SAFETY: a plain call on a live object; the host takes a reference of
    // its own to the heap and releases it when it destroys the resource.
    match unsafe { resource.SetPrivateDataInterface(&KEY, heap) } {
        Ok(()) => {
            placed_track(resource, heap);
            true
        }
        Err(e) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!(error = %e, "alias pool: a resource placed in its heap could not be made to hold the heap: made on its own (said once)"));
            false
        }
    }
}

// ---- Letting go of a superseded layout's host copies that only stale slots keep (LARP_ALIAS_LET_GO) ----

/// `LARP_ALIAS_LET_GO` (default on; `0`/`off`/`false`/`no` restores the old behaviour): when the title reserves
/// its alias pool again (a frame reset), the heaps of the layout it let go are noted. Host copies placed in
/// them that only mirrored shader-visible slots still keep are let go once every submission started before the
/// supersede has finished: the slot is made null again from its record (`descriptor::let_go_superseded`), which
/// drops the kept reference, and the old heap can go with its last copy.
pub(crate) fn let_go_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        crate::said_switch(
            "LARP_ALIAS_LET_GO",
            crate::switch_on("LARP_ALIAS_LET_GO"),
            "alias pool: host copies of a superseded layout kept only by stale mirrored slots are let go after a reset",
        )
    })
}

/// A superseded layout: its heaps' raw interface pointers, and the `STARTED` submission count when it was
/// superseded (`host::submissions()`): its copies may be let go once `FINISHED` reaches `from`.
struct LetGo {
    heaps: Vec<usize>,
    from: u64,
}

/// Placed host copies alive now: raw `ID3D12Resource` interface pointer -> raw `ID3D12Heap` interface
/// pointer of the layout's heap they were placed in.
static PLACED: std::sync::OnceLock<Mutex<HashMap<usize, usize>>> = std::sync::OnceLock::new();
static LET_GO: Mutex<Vec<LetGo>> = Mutex::new(Vec::new());

fn placed() -> &'static Mutex<HashMap<usize, usize>> {
    PLACED.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The private data a placed host copy holds for the let-go bookkeeping, so its entry is removed when the host
/// destroys the copy.
#[repr(C)]
struct TagObj {
    methods: &'static TagMethods,
    refs: std::sync::atomic::AtomicU32,
    key: usize,
}

#[repr(C)]
struct TagMethods {
    query: unsafe extern "system" fn(*mut std::ffi::c_void, *const windows::core::GUID, *mut *mut std::ffi::c_void) -> windows::core::HRESULT,
    add_ref: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
}

static TAG_METHODS: TagMethods = TagMethods { query: TagObj::query, add_ref: TagObj::add_ref, release: TagObj::release };
const TAG_KEY: windows::core::GUID = windows::core::GUID::from_u128(0x2c6e_8b41_7d5a_4e0b_9f3a_1d42_c0e7_6b58);

impl TagObj {
    unsafe extern "system" fn query(this: *mut std::ffi::c_void, iid: *const windows::core::GUID, out: *mut *mut std::ffi::c_void) -> windows::core::HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        unsafe {
            if !iid.is_null() && *iid == windows::core::IUnknown::IID {
                TagObj::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut std::ffi::c_void) -> u32 {
        unsafe { &*this.cast::<TagObj>() }.refs.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release(this: *mut std::ffi::c_void) -> u32 {
        let tag = unsafe { &*this.cast::<TagObj>() };
        let left = tag.refs.fetch_sub(1, std::sync::atomic::Ordering::AcqRel) - 1;
        if left == 0 {
            let tag = unsafe { Box::from_raw(this.cast::<TagObj>()) };
            placed().lock().unwrap_or_else(|e| e.into_inner()).remove(&tag.key);
        }
        left
    }
}

/// Notes `resource` as placed in `heap` until the host destroys it (called from [`hold`] once the heap
/// reference was taken).
fn placed_track(resource: &ID3D12Resource, heap: &ID3D12Heap) {
    if !let_go_on() {
        return;
    }
    let key = resource.as_raw() as usize;
    placed().lock().unwrap_or_else(|e| e.into_inner()).insert(key, heap.as_raw() as usize);
    let tag = Box::into_raw(Box::new(TagObj { methods: &TAG_METHODS, refs: std::sync::atomic::AtomicU32::new(1), key }));
    // SAFETY: `tag` is a COM object of ours, its first field its method table; `IUnknown::from_raw` owns the
    // reference made here.
    let unknown = unsafe { windows::core::IUnknown::from_raw(tag.cast()) };
    if let Err(e) = unsafe { resource.SetPrivateDataInterface(&TAG_KEY, &unknown) } {
        placed().lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!(error = %e, "alias pool: a placed host copy took no let-go bookkeeping (said once)"));
    }
}

/// The pure choice of [`let_go_ready`]: of `placed` (host copy -> heap), the copies placed in a heap of a
/// superseded layout whose `from` is at or below `finished`. Superseded layouts with no placed copy left are
/// removed from `let_go`.
fn let_go_select(let_go: &mut Vec<LetGo>, placed: &HashMap<usize, usize>, finished: u64) -> Vec<usize> {
    let used: std::collections::HashSet<usize> = placed.values().copied().collect();
    let_go.retain(|e| e.heaps.iter().any(|h| used.contains(h)));
    let ready: std::collections::HashSet<usize> =
        let_go.iter().filter(|e| e.from <= finished).flat_map(|e| e.heaps.iter().copied()).collect();
    if ready.is_empty() {
        return Vec::new();
    }
    placed.iter().filter(|(_, h)| ready.contains(h)).map(|(&r, _)| r).collect()
}

/// The placed host copies that may be let go now: placed in a heap of a superseded layout, every submission
/// started before the supersede having finished (`finished` is `host::submissions().1`).
pub(crate) fn let_go_ready(finished: u64) -> Vec<usize> {
    if !let_go_on() {
        return Vec::new();
    }
    let p = placed().lock().unwrap_or_else(|e| e.into_inner());
    if p.is_empty() {
        if let Ok(mut lg) = LET_GO.try_lock() {
            lg.clear();
        }
        return Vec::new();
    }
    let mut lg = LET_GO.lock().unwrap_or_else(|e| e.into_inner());
    let_go_select(&mut lg, &p, finished)
}

#[cfg(test)]
mod let_go_tests {
    use super::{LetGo, let_go_select};
    use std::collections::HashMap;

    fn entry(heaps: &[usize], from: u64) -> LetGo {
        LetGo { heaps: heaps.to_vec(), from }
    }

    #[test]
    fn copies_of_a_superseded_layout_wait_for_the_submissions_started_before_it() {
        // Heap 10 was the old layout (superseded at submission 5); heap 20 is the live one.
        let mut let_go = vec![entry(&[10], 5)];
        let placed = HashMap::from([(1usize, 10usize), (2, 20), (3, 10), (4, 20)]);
        // Submissions 1..=4 finished: the one in flight (5) may still read a slot of the old layout.
        assert!(let_go_select(&mut let_go, &placed, 4).is_empty());
        assert_eq!(let_go.len(), 1);
        let mut ready = let_go_select(&mut let_go, &placed, 5);
        ready.sort_unstable();
        assert_eq!(ready, vec![1, 3], "only the old layout's copies");
        let mut later = let_go_select(&mut let_go, &placed, 9);
        later.sort_unstable();
        assert_eq!(later, vec![1, 3]);
    }

    #[test]
    fn a_layout_waits_for_its_own_supersede_and_is_forgotten_once_empty() {
        // Heap 10 superseded at 5, heap 11 at 12 (two supersedes before anything was let go).
        let mut let_go = vec![entry(&[10], 5), entry(&[11], 12)];
        let placed = HashMap::from([(1usize, 10usize), (2, 11usize), (3, 20)]);
        assert_eq!(let_go_select(&mut let_go, &placed, 5), vec![1]);
        // At 11 heap 10's copy is still offered; heap 11 waits for its own supersede at 12.
        assert_eq!(let_go_select(&mut let_go, &placed, 11), vec![1], "heap 11 not ready yet");
        let mut at12 = let_go_select(&mut let_go, &placed, 12);
        at12.sort_unstable();
        assert_eq!(at12, vec![1, 2]);
        // Copy 1 is destroyed: heap 10 has nothing placed any more and is forgotten; heap 11 stays until
        // its copy 2 is gone too.
        let placed = HashMap::from([(2usize, 11usize), (3, 20)]);
        assert_eq!(let_go_select(&mut let_go, &placed, 13), vec![2]);
        assert_eq!(let_go.len(), 1);
        assert_eq!(let_go[0].heaps, vec![11]);
        let placed = HashMap::from([(3usize, 20usize)]);
        assert!(let_go_select(&mut let_go, &placed, 14).is_empty());
        assert!(let_go.is_empty(), "both superseded layouts forgotten");
    }

    #[test]
    fn a_reservation_given_back_without_a_next_layout_keeps_nothing_here() {
        // Nothing superseded: no copy is ever offered.
        let mut let_go = Vec::new();
        let placed = HashMap::from([(1usize, 10usize)]);
        assert!(let_go_select(&mut let_go, &placed, u64::MAX).is_empty());
    }
}

/// The description of a host buffer of `size` bytes, as
/// `Host::uav_buffer_from` makes it.
pub(crate) fn buffer_desc(size: u64) -> D3D12_RESOURCE_DESC {
    use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    }
}

fn same(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC) -> bool {
    (a.Dimension, a.Width, a.Height, a.DepthOrArraySize, a.MipLevels, a.Format, a.SampleDesc.Count, a.SampleDesc.Quality, a.Flags)
        == (b.Dimension, b.Width, b.Height, b.DepthOrArraySize, b.MipLevels, b.Format, b.SampleDesc.Count, b.SampleDesc.Quality, b.Flags)
}

fn place(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    let range = crate::regions::pool_range_of(address)?;
    let placement = crate::regions::pool_placements();
    let (already_placed, own, live_alias) = {
        let g = state();
        let s = g.as_ref()?;
        let already = s.layouts.iter().any(|l| l.range == range && l.placement == placement);
        let own = if already {
            0
        } else {
            s.members
                .range(range.0..range.1)
                .map(|(&a, m)| m.end.saturating_sub(a) as u64)
                .sum::<u64>()
        };
        let live: u64 = s.layouts.iter().map(|l| l.held).sum();
        (already, own, live)
    };
    if !already_placed {
        let figures = crate::cardmem::figures();
        let non_alias_local = figures.map_or(0, |f| f.used.saturating_sub(live_alias));
        if crate::cardmem::share_pool_of(own, figures, non_alias_local).is_none() {
            return None;
        }
    }
    let mut g = state();
    let s = g.as_mut()?;
    if !s.layouts.iter().any(|l| l.range == range && l.placement == placement) {
        // The layouts of placements before this one go, and of reservations
        // the title freed: their heaps stay with what is still placed in
        // them. With LARP_ALIAS_LET_GO their heaps are noted so that the
        // slots still keeping only their copies can be made null again once
        // the submissions started before now have finished (see
        // `let_go_ready`).
        let live = crate::regions::pool_ranges();
        let keep = |l: &Layout| l.placement == placement && live.contains(&l.range);
        let mut demote: Vec<ID3D12Heap> = Vec::new();
        let mut retiring: Vec<ID3D12Heap> = Vec::new();
        if let_go_on() {
            let gone: Vec<(Vec<usize>, Vec<ID3D12Heap>)> = s
                .layouts
                .iter()
                .filter(|l| !keep(l))
                .map(|l| (l.heaps.iter().map(|h| h.as_raw() as usize).collect(), l.heaps.clone()))
                .collect();
            if !gone.is_empty() {
                let from = crate::host::submissions().0;
                let mut lg = LET_GO.lock().unwrap_or_else(|e| e.into_inner());
                for (heaps, owned) in gone {
                    demote.extend(owned.iter().cloned());
                    retiring.extend(owned);
                    lg.push(LetGo { heaps, from });
                }
            }
        } else {
            for l in s.layouts.iter().filter(|l| !keep(l)) {
                demote.extend(l.heaps.iter().cloned());
                retiring.extend(l.heaps.iter().cloned());
            }
        }
        if !demote.is_empty()
            && let Some(host) = crate::host::host()
        {
            for heap in &demote {
                crate::residprio::set_heap(&host.device, heap, crate::residprio::Priority::Low);
            }
        }
        // Wait for the GPU to pass the current submission before releasing the last heap ref.
        for heap in retiring {
            crate::host::retire(heap);
        }
        s.layouts.retain(keep);
        s.refused.retain(|r| r.2 == placement && live.contains(&(r.0, r.1)));
        if s.refused.contains(&(range.0, range.1, placement)) {
            return None;
        }
        let live_alias: u64 = s.layouts.iter().map(|l| l.held).sum();
        let alias_card = {
            let account = crate::hostmem::now();
            account.pools[crate::hostmem::Pool::AliasPool as usize][crate::hostmem::Place::Card as usize]
        };
        let headroom = headroom_from(alias_card, live_alias, crate::mips::kept_bytes(), s.peak_isolated);
        match lay_out(&s.members, range, placement, headroom) {
            Ok(layout) => s.publish(layout),
            Err(Why::Busy) => {
                COUNT[BUSY].fetch_add(1, Relaxed);
                return None;
            }
            Err(Why::NoHeap) => {
                COUNT[NO_HEAP].fetch_add(1, Relaxed);
                s.refused.push((range.0, range.1, placement));
                return None;
            }
        }
    }
    let layout = s.layouts.iter().find(|l| l.range == range && l.placement == placement)?;
    let Some(place) = layout.places.get(&address) else {
        COUNT[LATE].fetch_add(1, Relaxed);
        return None;
    };
    if !same(&place.desc, desc) {
        COUNT[UNLIKE].fetch_add(1, Relaxed);
        return None;
    }
    Some((layout.heaps[place.heap].clone(), place.offset))
}

#[derive(Debug)]
enum Why {
    Busy,
    NoHeap,
}

/// The alias pool's own-format isolation policy (`LARP_ALIAS_OWN`).
///
/// Unset means the automatic default: R11G11B10_FLOAT (26) members never
/// share host pages with any other member, and a layout that fails its
/// headroom check or heap creation falls back to the shared layout. An
/// explicit value (including empty/off/none) is strict: no automatic
/// fallback. Adapted from VIvidia 3.0.0 63a9d38 and VIctory-MA b3816bd1
/// (GPL-3.0-or-later).
#[derive(Clone, Debug, PartialEq, Eq)]
struct AliasPolicy {
    /// DXGI_FORMAT numbers whose members get unshared host memory.
    own: Vec<i32>,
    /// True only for the default (unset) policy; allows automatic fallback
    /// to the shared layout on NoHeap or headroom refusal.
    automatic: bool,
}

/// What the automatic isolation headroom gate may credit against the card's
/// use while checking whether an isolated layout fits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Headroom {
    /// Retired alias-pool heap bytes still counted in the card's `used`
    /// while superseded heaps drain and reset views clear: card alias-pool
    /// bytes (`hostmem::now`) minus live layouts' `held`.
    draining_alias: u64,
    /// Reclaimable cached mip textures (`crate::mips::kept_bytes`).
    kept_mips: u64,
    /// Largest isolated layout's `held` bytes published earlier in this run.
    prev_isolated: u64,
}

fn headroom_from(alias_card: u64, live_alias: u64, kept_mips: u64, prev_isolated: u64) -> Headroom {
    Headroom {
        draining_alias: alias_card.saturating_sub(live_alias),
        kept_mips,
        prev_isolated,
    }
}

impl AliasPolicy {
    fn new(own: Option<&str>) -> Self {
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R11G11B10_FLOAT;
        match own {
            None => Self { own: vec![DXGI_FORMAT_R11G11B10_FLOAT.0], automatic: true },
            Some(value) => Self { own: parse_alias_own(value), automatic: false },
        }
    }

    fn current() -> &'static Self {
        static POLICY: std::sync::LazyLock<AliasPolicy> = std::sync::LazyLock::new(|| {
            let policy = AliasPolicy::new(std::env::var("LARP_ALIAS_OWN").ok().as_deref());
            tracing::info!(
                formats = ?policy.own,
                automatic = policy.automatic,
                "alias pool: own-format isolation (LARP_ALIAS_OWN; unset = auto format 26, empty/off/none = off, \
                 explicit list = strict)"
            );
            policy
        });
        &POLICY
    }

    fn owns(&self, format: i32) -> bool {
        self.own.contains(&format)
    }

    /// Whether an isolated layout of `bytes` heap bytes may be made under
    /// `headroom` and the card's `memory` figures. Only the automatic policy
    /// is gated; an explicit strict list is honoured unconditionally.
    ///
    /// Cold layout (no prior isolated peak): `bytes` must fit
    /// `target - (used - draining_alias - kept_mips) - reserve`.
    /// Mid-game reset with a prior isolated peak: a layout up to
    /// `prev_isolated + max(prev_isolated / 16, 32 MiB)` is allowed;
    /// a larger one must fit only its growth `bytes - prev_isolated` in
    /// `target - (used - draining_alias - kept_mips)` (no reserve).
    /// Missing card figures refuse isolation (shared fallback), except the
    /// bounded peak rule above, which keeps a prior run size.
    fn fits(&self, memory: Option<crate::cardmem::Figures>, bytes: u64, headroom: Headroom) -> bool {
        if !self.automatic {
            return true;
        }
        if headroom.prev_isolated != 0 {
            let slack = (headroom.prev_isolated / 16).max(32 << 20);
            if bytes <= headroom.prev_isolated.saturating_add(slack) {
                return true;
            }
            let growth = bytes.saturating_sub(headroom.prev_isolated);
            return memory.is_some_and(|f| {
                let effective_used = f.used.saturating_sub(headroom.draining_alias).saturating_sub(headroom.kept_mips);
                growth <= f.target().saturating_sub(effective_used)
            });
        }
        memory.is_some_and(|f| {
            let effective_used = f.used.saturating_sub(headroom.draining_alias).saturating_sub(headroom.kept_mips);
            bytes <= f.target().saturating_sub(effective_used).saturating_sub(f.reserve())
        })
    }
}

/// `LARP_ALIAS_OWN`'s explicit value: trimmed empty, `off` or `none` disables
/// isolation; otherwise a comma- or whitespace-separated list of decimal
/// DXGI_FORMAT numbers (an invalid token is warned of and ignored).
fn parse_alias_own(value: &str) -> Vec<i32> {
    let value = value.trim();
    if value.is_empty() || value.eq_ignore_ascii_case("off") || value.eq_ignore_ascii_case("none") {
        return Vec::new();
    }
    let mut formats = Vec::new();
    for token in value.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()) {
        match token.parse::<i32>() {
            Ok(format) => formats.push(format),
            Err(_) => tracing::warn!(token, "alias pool: LARP_ALIAS_OWN token is not a DXGI_FORMAT number; ignored"),
        }
    }
    formats
}

/// `LARP_ALIAS_HEADROOM` (default on; `0`/`off`/`false`/`no` disables): the
/// automatic isolation layout's VRAM headroom gate and mid-game peak rule.
/// Off keeps only the heap-creation failure fallback to the shared layout.
fn parse_alias_headroom(value: Option<&str>) -> bool {
    match value.map(str::trim) {
        Some(v) => !matches!(v.to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"),
        None => true,
    }
}

fn alias_headroom() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_alias_headroom(std::env::var("LARP_ALIAS_HEADROOM").ok().as_deref());
        tracing::info!(
            on,
            "alias pool: automatic isolation VRAM headroom gate (LARP_ALIAS_HEADROOM; 0/off/false/no disables)"
        );
        on
    })
}

fn note_isolation_refused(bytes: u64, memory: Option<crate::cardmem::Figures>, headroom: Headroom) {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| match memory {
        Some(f) => tracing::warn!(
            bytes,
            used = f.used,
            budget = f.budget,
            target = f.target(),
            reserve = f.reserve(),
            draining_alias = headroom.draining_alias,
            kept_mips = headroom.kept_mips,
            prev_isolated = headroom.prev_isolated,
            "alias pool: automatic isolation refused (cannot confirm VRAM headroom); using shared layout (said once)"
        ),
        None => tracing::warn!(
            bytes,
            draining_alias = headroom.draining_alias,
            kept_mips = headroom.kept_mips,
            prev_isolated = headroom.prev_isolated,
            "alias pool: automatic isolation refused (card memory figures unavailable); using shared layout (said once)"
        ),
    });
}

/// Pure sharing matrix for members with `formats` and console physical pages
/// `pages_of` each: two members share only where both touch the same physical
/// page and neither format is in `policy.own`. Own-format members share with
/// no format, including another own-format member; other pairs keep the
/// title's page sharing unchanged.
fn share_matrix(formats: &[i32], pages_of: &[Vec<[usize; 2]>], policy: &AliasPolicy) -> Vec<Vec<bool>> {
    let n = formats.len();
    debug_assert_eq!(pages_of.len(), n);
    let mut shares = vec![vec![false; n]; n];
    let own: Vec<bool> = formats.iter().map(|&f| policy.owns(f)).collect();
    let mut by_page: HashMap<[usize; 2], Vec<usize>> = HashMap::new();
    for (i, pages) in pages_of.iter().enumerate() {
        if own[i] {
            continue;
        }
        for &page in pages {
            by_page.entry(page).or_default().push(i);
        }
    }
    for there in by_page.values() {
        for &i in there {
            for &j in there {
                shares[i][j] = i != j && !own[j];
            }
        }
    }
    shares
}

/// Which heap a resource of `desc` goes in on a host whose heaps hold one
/// kind: targets, other textures, buffers.
fn kind(desc: &D3D12_RESOURCE_DESC) -> usize {
    if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        2
    } else if (desc.Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)).0 != 0 {
        0
    } else {
        1
    }
}

/// The layout of reservation `range`, the pool's `placement`th, for
/// `members` (module comment).
fn lay_out(
    members: &BTreeMap<usize, Member>,
    range: (usize, usize),
    placement: u64,
    headroom: Headroom,
) -> Result<Layout, Why> {
    let policy = AliasPolicy::current();
    lay_out_with(members, range, headroom, policy, |policy, headroom| {
        try_layout(members, range, placement, policy, headroom)
    })
}

/// Lay out under `policy`; an automatic policy whose layout fails with
/// `NoHeap` (heap creation or the headroom gate) retries once with the shared
/// layout. An explicit strict list returns the failure without retrying.
fn lay_out_with(
    members: &BTreeMap<usize, Member>,
    range: (usize, usize),
    headroom: Headroom,
    policy: &AliasPolicy,
    mut attempt: impl FnMut(&AliasPolicy, Headroom) -> Result<Layout, Why>,
) -> Result<Layout, Why> {
    match attempt(policy, headroom) {
        Err(Why::NoHeap)
            if policy.automatic && members.range(range.0..range.1).any(|(_, m)| policy.owns(m.desc.Format.0)) =>
        {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(
                    formats = ?policy.own,
                    "alias pool: automatic own-format isolation failed; retrying with the shared layout (said once)"
                );
            });
            let fallback = AliasPolicy { own: Vec::new(), automatic: false };
            attempt(&fallback, headroom)
        }
        result => result,
    }
}

fn try_layout(
    members: &BTreeMap<usize, Member>,
    range: (usize, usize),
    placement: u64,
    policy: &AliasPolicy,
    headroom: Headroom,
) -> Result<Layout, Why> {
    let host = crate::host::host().ok_or(Why::NoHeap)?;
    let pages = crate::regions::pool_pages(range.0, range.1).ok_or(Why::Busy)?;
    // (The pages come in address order.)
    let under = |from: usize, to: usize| {
        let first = pages.partition_point(|p| p.0 < from & !(PAGE - 1));
        pages[first..].iter().take_while(move |p| p.0 < to).map(|p| p.1)
    };
    struct One {
        address: usize,
        desc: D3D12_RESOURCE_DESC,
        size: u64,
        alignment: u64,
        heap: usize,
        /// The member's console byte span, and its sub-range of each console page it touches
        /// (page, from, to), for `LARP_ALIAS_OVERLAP_LIMIT`.
        bytes: u64,
        spans: Vec<([usize; 2], usize, usize)>,
    }
    let one_heap = crate::hostcaps::of(&host.device).heap_tier >= D3D12_RESOURCE_HEAP_TIER_2.0;
    let mut ones: Vec<One> = Vec::new();
    let mut pages_of: Vec<Vec<[usize; 2]>> = Vec::new();
    for (&address, m) in members.range(range.0..range.1) {
        // One the title gave no pages has no memory of the pool's.
        let mut its: Vec<[usize; 2]> = Vec::new();
        for page in under(address, m.end) {
            if !its.contains(&page) {
                its.push(page);
            }
        }
        if its.is_empty() {
            continue;
        }
        let (size, alignment) = if m.desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
            (m.desc.Width.next_multiple_of(PAGE as u64), PAGE as u64)
        } else {
            // SAFETY: a plain query on a live device.
            let info = unsafe { host.device.GetResourceAllocationInfo(0, &[m.desc]) };
            if info.SizeInBytes == u64::MAX || info.Alignment == 0 {
                continue;
            }
            // What it takes made castable, where the host says: no less
            // than that.
            let castable = castable_info(host, &m.desc, &m.casts);
            (
                info.SizeInBytes.max(castable.map_or(0, |c| c.0)),
                info.Alignment.max(castable.map_or(0, |c| c.1)).max(PAGE as u64),
            )
        };
        let first = pages.partition_point(|p| p.0 < address & !(PAGE - 1));
        let spans = pages[first..]
            .iter()
            .take_while(|p| p.0 < m.end)
            .map(|p| (p.1, address.max(p.0) - p.0, m.end.min(p.0 + PAGE) - p.0))
            .collect();
        pages_of.push(its);
        ones.push(One {
            address,
            desc: m.desc,
            size,
            alignment,
            heap: if one_heap { 0 } else { kind(&m.desc) },
            bytes: (m.end - address) as u64,
            spans,
        });
    }
    let formats: Vec<i32> = ones.iter().map(|o| o.desc.Format.0).collect();
    let mut shares = share_matrix(&formats, &pages_of, policy);
    // `LARP_ALIAS_OVERLAP_LIMIT` (vodka v0.5.3, #215): two members that share a console page
    // usually overlap on only part of their bytes, and the title reads retained bytes from the
    // part that does not overlap, even across an UNDEFINED barrier. Host overlap of any size
    // overwrote those bytes (bright red, blue and purple outlines along water edges and
    // silhouettes over water). With the switch the host overlap of a pair is at most their
    // common console bytes scaled to host size.
    let limit_overlap = alias_overlap_limit();
    // `LARP_ALIAS_FLOAT_SPLIT` (vodka f66e98a, PR #443 by rison1337, issues #295 and #322): a
    // full-precision float unordered-access texture and a packed-float target that share only
    // part of their console bytes have opaque native layouts on D3D12, so even an overlap
    // limited to the common bytes left a blue fringe along shorelines. Such a pair is kept
    // disjoint: it is made not to share.
    if alias_float_split() {
        let common_bytes = |a: &One, b: &One| -> u64 {
            let mut total = 0u64;
            for &(pa, a0, a1) in &a.spans {
                for &(pb, b0, b1) in &b.spans {
                    if pa == pb && a1.min(b1) > a0.max(b0) {
                        total += (a1.min(b1) - a0.max(b0)) as u64;
                    }
                }
            }
            total
        };
        for i in 0..ones.len() {
            for j in (i + 1)..ones.len() {
                if shares[i][j]
                    && is_float_split_pair(&ones[i].desc, &ones[j].desc)
                    && incompatible_float_alias(
                        (&ones[i].desc, ones[i].bytes),
                        (&ones[j].desc, ones[j].bytes),
                        common_bytes(&ones[i], &ones[j]),
                    )
                {
                    shares[i][j] = false;
                    shares[j][i] = false;
                }
            }
        }
    }
    let common: Vec<Vec<u64>> = if limit_overlap {
        let mut on_page: HashMap<[usize; 2], Vec<(usize, usize, usize)>> = HashMap::new();
        for (i, one) in ones.iter().enumerate() {
            for &(page, lo, hi) in &one.spans {
                on_page.entry(page).or_default().push((i, lo, hi));
            }
        }
        let mut c = vec![vec![0u64; ones.len()]; ones.len()];
        for there in on_page.values() {
            for &(i, a0, a1) in there {
                for &(j, b0, b1) in there {
                    if i != j && a1.min(b1) > a0.max(b0) {
                        c[i][j] += (a1.min(b1) - a0.max(b0)) as u64;
                    }
                }
            }
        }
        c
    } else {
        Vec::new()
    };
    let allow = |i: usize, j: usize| -> u64 {
        if !limit_overlap {
            return u64::MAX;
        }
        allowed_overlap(common[i][j], ones[i].bytes, ones[i].size, ones[j].bytes, ones[j].size)
    };
    // Largest first, each at the lowest offset (0, or the end of one
    // placed) where everything placed that it would overlap shares a page
    // with it, by no more than the common-byte limit above.
    let mut order: Vec<usize> = (0..ones.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(ones[i].size), ones[i].address));
    let heaps_n = if one_heap { 1 } else { 3 };
    static MODE: std::sync::OnceLock<packing::Mode> = std::sync::OnceLock::new();
    let mode = *MODE.get_or_init(|| {
        let value = packing::Mode::parse(std::env::var("LARP_ALIAS_SWEEP").ok().as_deref());
        tracing::info!(?value, "alias pool: first-fit search (LARP_ALIAS_SWEEP)");
        value
    });
    let pack = |fast| packing::pack(
        &order,
        heaps_n,
        |i| (ones[i].heap, ones[i].size, ones[i].alignment),
        |i, j| if shares[i][j] { allow(i, j) } else { 0 },
        fast,
    );
    let packing::Layout { placed, offsets } = match mode {
        packing::Mode::Scan => pack(false),
        packing::Mode::Sweep => pack(true),
        packing::Mode::Verify => {
            // Developer comparison on identical inputs. Neither algorithm
            // allocates a GPU resource. Always prefer the reference on a
            // mismatch. Log timings/counts only, never resource addresses.
            let timed = |fast| {
                let start = std::time::Instant::now();
                let result = pack(fast);
                (result, start.elapsed().as_micros() as u64)
            };
            let (reference, scan_us) = timed(false);
            let (sweep, sweep_us) = timed(true);
            // Repeat in the other order so a hotter matrix cannot explain
            // the whole result. Only diagnostic mode pays for extra passes.
            let (repeat, repeat_sweep_us) = timed(true);
            let (control, repeat_scan_us) = timed(false);
            let same = [sweep.offsets.as_slice(), repeat.offsets.as_slice(), control.offsets.as_slice()]
                .into_iter()
                .all(|v| v == reference.offsets.as_slice());
            tracing::info!(
                members = ones.len(),
                scan_us,
                sweep_us,
                repeat_sweep_us,
                repeat_scan_us,
                same,
                "alias pool: packing comparison"
            );
            if same { sweep } else { reference }
        }
    };
    let flags: [D3D12_HEAP_FLAGS; 3] = if one_heap {
        [D3D12_HEAP_FLAG_NONE; 3]
    } else {
        [D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS]
    };
    let heap_sizes: Vec<(u64, u64)> = placed
        .iter()
        .map(|there| {
            let top = there.iter().map(|p| p.1).max().unwrap_or(0).max(PAGE as u64).next_multiple_of(PAGE as u64);
            let alignment = there.iter().map(|p| ones[p.2].alignment).max().unwrap_or(PAGE as u64);
            (top.next_multiple_of(alignment), alignment)
        })
        .collect();
    let protected_bytes: u64 = ones.iter().filter(|o| policy.owns(o.desc.Format.0)).map(|o| o.size).sum();
    if protected_bytes != 0 && policy.automatic && alias_headroom() {
        let bytes: u64 = heap_sizes.iter().map(|&(bytes, _)| bytes).sum();
        let memory = crate::cardmem::figures();
        if !policy.fits(memory, bytes, headroom) {
            note_isolation_refused(bytes, memory, headroom);
            return Err(Why::NoHeap);
        }
    }
    let mut heaps: Vec<ID3D12Heap> = Vec::new();
    let mut held = 0u64;
    for (n, &(size, alignment)) in heap_sizes.iter().enumerate() {
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: size,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Alignment: alignment,
            Flags: flags[n],
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: plain creation.
        let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
        let Some(heap) = made.as_ref().ok().and(heap) else {
            tracing::warn!(
                error = ?made.err(),
                bytes = desc.SizeInBytes,
                "alias pool: could not create a host-copy heap"
            );
            return Err(Why::NoHeap);
        };
        crate::hostmem::heap(crate::hostmem::Pool::AliasPool, &heap);
        // The pool's members are the title's render targets and depth buffers: their heap at the
        // render targets' priority (`LARP_RESIDENCY_ALIAS_POOL`; larpcity 4650 via MiniXS 5cdc5e8).
        if crate::residprio::alias_pool() {
            crate::residprio::set_heap(&host.device, &heap, crate::residprio::Priority::Critical);
        }
        crate::host::name(&heap, || format!("the alias pool {:#x}+{:#x}, heap {n}", range.0, range.1 - range.0));
        held += desc.SizeInBytes;
        heaps.push(heap);
    }
    let own: u64 = ones.iter().map(|o| o.size).sum();
    COUNT[LAID_OUT].fetch_add(1, Relaxed);
    LAST[0].store(ones.len() as u64, Relaxed);
    LAST[1].store(own, Relaxed);
    LAST[2].store(held, Relaxed);
    tracing::debug!(
        "alias pool: {:#x}+{:#x} laid out on the host: {} members of {} with pages under them, {} MB with memory of its \
         own each, {} MB in {} heap(s), isolated {} MB of own formats, members overlapping only where the title has \
         them share a page and no own-format member overlaps anything",
        range.0,
        range.1 - range.0,
        ones.len(),
        members.range(range.0..range.1).count(),
        own >> 20,
        held >> 20,
        heaps.len(),
        protected_bytes >> 20,
    );
    let places = ones
        .iter()
        .enumerate()
        .map(|(i, o)| (o.address, Place { heap: o.heap, offset: offsets[i], desc: o.desc }))
        .collect();
    Ok(Layout { range, placement, heaps, held, isolated: protected_bytes != 0, places })
}

/// The size and alignment of a texture of `desc` made castable to `casts`,
/// where there are any and the host has the call that says.
pub(crate) fn castable_info(host: &crate::host::Host, desc: &D3D12_RESOURCE_DESC, casts: &[u32]) -> Option<(u64, u64)> {
    use windows::Win32::Graphics::Direct3D12::{D3D12_MIP_REGION, D3D12_RESOURCE_DESC1, ID3D12Device12};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
    use windows::core::Interface;
    if casts.is_empty() {
        return None;
    }
    let device: ID3D12Device12 = host.device.cast().ok()?;
    let desc1 = D3D12_RESOURCE_DESC1 {
        Dimension: desc.Dimension,
        Alignment: desc.Alignment,
        Width: desc.Width,
        Height: desc.Height,
        DepthOrArraySize: desc.DepthOrArraySize,
        MipLevels: desc.MipLevels,
        Format: desc.Format,
        SampleDesc: desc.SampleDesc,
        Layout: desc.Layout,
        Flags: desc.Flags,
        SamplerFeedbackMipRegion: D3D12_MIP_REGION::default(),
    };
    let formats: Vec<DXGI_FORMAT> = casts.iter().map(|&f| DXGI_FORMAT(f as i32)).collect();
    let (count, list) = (formats.len() as u32, formats.as_ptr());
    // SAFETY: one description, its one list of `count` formats.
    let info = unsafe { device.GetResourceAllocationInfo3(0, 1, &desc1, Some(&count), Some(&list), None) };
    (info.SizeInBytes != u64::MAX && info.Alignment != 0).then_some((info.SizeInBytes, info.Alignment))
}

/// Diagnostic summary of live and superseded alias-pool heaps held.
pub(crate) fn held_line() -> String {
    let (layouts, held, peak_isolated) = state().as_ref().map_or((0usize, 0u64, 0u64), |s| {
        let held = s.layouts.iter().map(|l| l.held).sum::<u64>();
        (s.layouts.len(), held, s.peak_isolated)
    });
    let draining = LET_GO.try_lock().map_or(0usize, |lg| lg.iter().map(|e| e.heaps.len()).sum());
    format!(
        "alias_pool: layouts={layouts} held_mb={} draining_heaps={draining} peak_isolated_mb={}",
        held >> 20,
        peak_isolated >> 20,
    )
}

/// The diagnostics report's line.
#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].load(Relaxed));
    let members = state().as_ref().map_or(0, |s| s.members.len());
    tracing::debug!(
        "memory of the alias pool, shared on the host (on: {}): {members} title objects in it now; layouts made {}, the last \
         of {} members, {} MB with memory of its own each, {} MB in its heaps; host copies placed in a heap since the start: \
         {} textures, {} buffers; made with memory of their own: {} not in the layout (made after it), {} of another \
         description than laid out, {} whose placement the host refused (each expected 0); layouts put off because the \
         pages' table was busy {}, heaps refused {}",
        u8::from(crate::cardmem::share_pool()),
        c[LAID_OUT],
        LAST[0].load(Relaxed),
        LAST[1].load(Relaxed) >> 20,
        LAST[2].load(Relaxed) >> 20,
        c[PLACED_TEXTURES],
        c[PLACED_BUFFERS],
        c[LATE],
        c[UNLIKE],
        c[REFUSED],
        c[BUSY],
        c[NO_HEAP],
    );
    tracing::debug!(
        "alias pool let go: {} mirrored slots made null again since the start ({})",
        crate::descriptor::let_go_slots_total(),
        if let_go_on() { "on" } else { "off" }
    );
}

/// `LARP_ALIAS_OVERLAP_LIMIT` (unset or anything but `0`/`off` is on): alias pool members that share
/// a console page overlap on the host by no more than their common console bytes, scaled to host
/// size (vodka v0.5.3, #215). `0` or `off`: any overlap of members that share a page, as before.
fn alias_overlap_limit() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("LARP_ALIAS_OVERLAP_LIMIT")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        tracing::info!(on, "alias pool: common-byte overlap limit (LARP_ALIAS_OVERLAP_LIMIT)");
        on
    })
}

/// `LARP_ALIAS_FLOAT_SPLIT` (unset or anything but `0`/`off` is on): see [`lay_out`].
fn alias_float_split() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_ALIAS_FLOAT_SPLIT"))
}

/// Whether `a` and `b` are a 2D full-precision float (four channels) unordered-access texture
/// and a 2D packed-float (11/11/10) render target that is also unordered-access.
fn is_float_split_pair(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC) -> bool {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT};
    let (storage, target) = match (a.Format, b.Format) {
        (DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_FORMAT_R11G11B10_FLOAT) => (a, b),
        (DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT) => (b, a),
        _ => return false,
    };
    storage.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && target.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && storage.Flags == D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        && target.Flags == (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
}

/// Whether the pair `a`, `b` (with their console byte spans) must not share host memory: a
/// [`is_float_split_pair`] that overlaps in only part of what either holds (`common` console
/// bytes shared). A full overlap is the same data and may share.
fn incompatible_float_alias(
    (a, bytes_a): (&D3D12_RESOURCE_DESC, u64),
    (b, bytes_b): (&D3D12_RESOURCE_DESC, u64),
    common: u64,
) -> bool {
    if common >= bytes_a && common >= bytes_b {
        return false;
    }
    is_float_split_pair(a, b)
}

/// The most host bytes two alias pool members that share `common` console bytes may overlap: the
/// common bytes scaled to each member's host size, the smaller of the two.
fn allowed_overlap(common: u64, bytes_a: u64, size_a: u64, bytes_b: u64, size_b: u64) -> u64 {
    let scaled = |bytes: u64, size: u64| (common.min(bytes) as u128 * size as u128 / bytes.max(1) as u128) as u64;
    scaled(bytes_a, size_a).min(scaled(bytes_b, size_b))
}

#[cfg(test)]
mod overlap_tests {
    use super::{allowed_overlap, incompatible_float_alias};

    #[test]
    fn packed_and_full_float_views_cannot_share_a_partial_allocation() {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::*;
        let storage = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let target = D3D12_RESOURCE_DESC {
            Format: DXGI_FORMAT_R11G11B10_FLOAT,
            Flags: storage.Flags | D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..storage
        };
        let full = 4 << 20;
        let part = 960 << 10;
        assert!(incompatible_float_alias((&storage, full), (&target, part), part));
        assert!(incompatible_float_alias((&target, part), (&storage, full), part));
        assert!(!incompatible_float_alias((&storage, full), (&target, full), full));
        let mask = D3D12_RESOURCE_DESC { Format: DXGI_FORMAT_R8_UNORM, ..target };
        assert!(!incompatible_float_alias((&storage, full), (&mask, part), part));
        let sampled = D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_NONE, ..target };
        assert!(!incompatible_float_alias((&storage, full), (&sampled, part), part));
    }

    #[test]
    fn allowed_overlap_scales_common_console_bytes_to_host_size() {
        // 1 MiB shared out of a 4 MiB (host 4 MiB) and a 2 MiB (host 3 MiB) member: min(1 MiB, 1.5 MiB).
        assert_eq!(allowed_overlap(1 << 20, 4 << 20, 4 << 20, 2 << 20, 3 << 20), 1 << 20);
        // No common bytes allows no host overlap even where the pages touch.
        assert_eq!(allowed_overlap(0, 4 << 20, 4 << 20, 2 << 20, 2 << 20), 0);
        // Full overlap caps at the smaller member's host size.
        assert_eq!(allowed_overlap(2 << 20, 4 << 20, 4 << 20, 2 << 20, 2 << 20), 2 << 20);
    }
}

#[cfg(test)]
mod alias_policy_tests {
    use super::{
        AliasPolicy, Headroom, Layout, Member, PAGE, State, Why, buffer_desc, headroom_from, lay_out_with,
        parse_alias_headroom, share_matrix,
    };
    use std::collections::{BTreeMap, HashMap};

    fn pages_shared() -> Vec<Vec<[usize; 2]>> {
        vec![
            vec![[0, 1], [0, 2]],          // 0: own (26)
            vec![[0, 1], [0, 2]],          // 1: own (26)
            vec![[0, 1], [0, 2], [0, 3]],  // 2: shares pages with 0, 1 and partially with 3
            vec![[0, 2], [0, 3], [1, 1]],  // 3: shares 0,2 with 0/1/2 and 0,3 with 2, 1,1 with 4
            vec![[1, 1], [1, 2]],          // 4: shares 1,1 with 3 only
        ]
    }

    #[test]
    fn own_policy_defaults_to_r11g11b10_and_parses_explicit_values_strictly() {
        let auto = AliasPolicy::new(None);
        assert_eq!(auto.own, [26]);
        assert!(auto.automatic);
        for off in ["", "   ", "off", " OFF ", "none", "None"] {
            let policy = AliasPolicy::new(Some(off));
            assert!(policy.own.is_empty(), "{off:?}");
            assert!(!policy.automatic, "{off:?}");
        }
        let explicit = AliasPolicy::new(Some("10, 28 26"));
        assert_eq!(explicit.own, [10, 28, 26]);
        assert!(!explicit.automatic);
        let partly_invalid = AliasPolicy::new(Some("10, nope, 28"));
        assert_eq!(partly_invalid.own, [10, 28]);
        assert!(!partly_invalid.automatic);

        for off in [Some("0"), Some("off"), Some(" OFF "), Some("false"), Some("no"), Some("No")] {
            assert!(!parse_alias_headroom(off), "{off:?}");
        }
        for on in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes")] {
            assert!(parse_alias_headroom(on), "{on:?}");
        }
    }

    #[test]
    fn sharing_matrix_isolates_own_formats_and_keeps_other_sharing() {
        let pages = pages_shared();
        let formats = [26, 26, 10, 28, 10];
        let auto = AliasPolicy::new(None);
        let shares = share_matrix(&formats, &pages, &auto);

        // R11G11B10 shares with no format, including another R11G11B10.
        for i in 0..formats.len() {
            assert!(!shares[0][i], "0 -> {i}");
            assert!(!shares[1][i], "1 -> {i}");
            assert!(!shares[i][0], "{i} -> 0");
            assert!(!shares[i][1], "{i} -> 1");
        }
        // Other pairs still share exactly where the title shares physical pages.
        assert!(shares[2][3] && shares[3][2]);
        assert!(shares[3][4] && shares[4][3]);
        assert!(!shares[2][4] && !shares[4][2]);
        for i in 0..formats.len() {
            assert!(!shares[i][i]);
        }

        // Isolation off restores the old matrix exactly (own never shares with itself).
        let off = AliasPolicy::new(Some(""));
        let old = share_matrix(&formats, &pages, &off);
        assert!(old[0][1] && old[1][0]);
        assert!(old[0][2] && old[2][0]);
        assert!(old[1][3] && old[3][1]);
        assert!(old[2][3] && old[3][2]);
        assert!(old[3][4] && old[4][3]);
        assert!(!old[2][4] && !old[4][2]);
        for i in 0..formats.len() {
            assert!(!old[i][i]);
        }

        // An explicit list isolates only the listed format.
        let only_28 = AliasPolicy::new(Some("28"));
        let limited = share_matrix(&formats, &pages, &only_28);
        assert!(!limited[3].iter().any(|&v| v));
        assert!(limited.iter().all(|row| !row[3]));
        assert!(limited[0][1] && limited[0][2] && limited[2][0]);
    }

    fn figures(budget_mib: u64, used_mib: u64) -> crate::cardmem::Figures {
        let budget = budget_mib << 20;
        crate::cardmem::Figures { system: budget, budget, used: used_mib << 20 }
    }

    #[test]
    fn headroom_fit_and_refuse_table() {
        const MIB: u64 = 1 << 20;
        let auto = AliasPolicy::new(None);
        let cold = Headroom::default();

        // Cold boot on an 8 GiB budget: target 7680 MiB, reserve 512 MiB.
        let memory = figures(8192, 5120);
        let room = memory.target() - memory.used - memory.reserve();
        assert_eq!(room, 2048 * MIB);
        assert!(auto.fits(Some(memory), room, cold));
        assert!(!auto.fits(Some(memory), room + 1, cold));
        assert!(!auto.fits(Some(figures(8192, 8192)), 1, cold));
        assert!(!auto.fits(None, 1, cold));

        // Explicit strict policy bypasses the headroom gate.
        let strict = AliasPolicy::new(Some("26"));
        assert!(strict.fits(None, u64::MAX, cold));
        assert!(strict.fits(Some(figures(8192, 8192)), u64::MAX, cold));

        // Cold retry with draining alias heaps and kept mips credited.
        let cold_reset = Headroom { draining_alias: 609 * MIB, kept_mips: 250 * MIB, prev_isolated: 0 };
        // effective used = 7500 - 609 - 250 = 6641 MiB; room = 7680 - 6641 - 512 = 527 MiB.
        assert!(auto.fits(Some(figures(8192, 7500)), 524 * MIB, cold_reset));
        assert!(!auto.fits(Some(figures(8192, 7504)), 524 * MIB, cold_reset));
        // Without the credits the same figures are already past target - reserve.
        assert!(!auto.fits(Some(figures(8192, 7500)), 524 * MIB, cold));
        // Missing figures refuse the cold/growth gate.
        assert!(!auto.fits(None, 524 * MIB, cold_reset));

        // Mid-game reset within slack keeps isolation despite draining heaps and kept mips.
        let after_boot = Headroom { draining_alias: 790 * MIB, kept_mips: 260 * MIB, prev_isolated: 790 * MIB };
        let reset_spike = figures(8192, 8100);
        // effective used = 8100 - 790 - 260 = 7050 MiB; cold room = 7680 - 7050 - 512 = 118 MiB.
        let cold_same = Headroom { draining_alias: 790 * MIB, kept_mips: 260 * MIB, prev_isolated: 0 };
        assert!(!auto.fits(Some(reset_spike), 790 * MIB, cold_same));
        assert!(auto.fits(Some(reset_spike), 790 * MIB, after_boot));
        assert!(auto.fits(Some(reset_spike), 793 * MIB, after_boot));
        assert!(auto.fits(Some(reset_spike), 833 * MIB, after_boot));
        // Bound of the peak slack: prev/16 = 49.375 MiB > 32 MiB.
        let slack = (790 * MIB / 16).max(32 * MIB);
        let over = figures(8192, 9000);
        assert!(auto.fits(Some(over), 790 * MIB + slack, after_boot));
        assert!(!auto.fits(Some(over), 790 * MIB + slack + 1, after_boot));
        assert!(auto.fits(None, 790 * MIB + slack, after_boot));
        assert!(!auto.fits(None, 790 * MIB + slack + 1, after_boot));

        // A jump far past prev_isolated checks only incremental growth headroom
        // (target - effective_used, without the cold reserve).
        let large_jump = Headroom { draining_alias: 504 * MIB, kept_mips: 0, prev_isolated: 504 * MIB };
        let bytes = 793 * MIB;
        // used 7844: effective 7340; target - effective = 340 MiB >= 289 MiB.
        let roomy = figures(8192, 7844);
        assert_eq!(roomy.target() - (roomy.used - 504 * MIB), 340 * MIB);
        assert!(auto.fits(Some(roomy), bytes, large_jump));
        // used 8064: effective 7560; target - effective = 120 MiB < 289 MiB.
        let saturated = figures(8192, 8064);
        assert_eq!(saturated.target() - (saturated.used - 504 * MIB), 120 * MIB);
        assert!(!auto.fits(Some(saturated), bytes, large_jump));
        // Exact incremental boundary: effective used = target - growth.
        assert!(auto.fits(Some(figures(8192, 7895)), bytes, large_jump));
        assert!(!auto.fits(Some(figures(8192, 7896)), bytes, large_jump));
        // Kept mips credit the growth branch too.
        let with_kept = Headroom { kept_mips: 200 * MIB, ..large_jump };
        assert!(auto.fits(Some(saturated), bytes, with_kept));
        assert!(!auto.fits(None, bytes, large_jump));
    }

    fn member_map(format: i32) -> BTreeMap<usize, Member> {
        let mut desc = buffer_desc(2 * PAGE as u64);
        desc.Format = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(format);
        let member = Member { object: 1, end: 2 * PAGE, desc, casts: Box::default() };
        BTreeMap::from([(0, member)])
    }

    fn fake_layout(held: u64, isolated: bool) -> Layout {
        Layout { range: (0, PAGE), placement: 1, heaps: Vec::new(), held, isolated, places: HashMap::new() }
    }

    #[test]
    fn automatic_layout_falls_back_on_heap_failure_but_strict_and_busy_do_not() {
        let range = (0, 4 * PAGE);
        let auto = AliasPolicy::new(None);

        let mut seen = Vec::new();
        let result = lay_out_with(&member_map(26), range, Headroom::default(), &auto, |policy, _| {
            seen.push((policy.own.clone(), policy.automatic));
            if policy.automatic {
                Err(Why::NoHeap)
            } else {
                Ok(fake_layout(123, !policy.own.is_empty()))
            }
        });
        let layout = result.expect("automatic fallback to shared layout");
        assert_eq!(seen, [(vec![26], true), (Vec::new(), false)]);
        assert_eq!((layout.held, layout.isolated), (123, false));

        // Busy is not a heap/headroom failure and never retries.
        let mut calls = 0;
        let result = lay_out_with(&member_map(26), range, Headroom::default(), &auto, |_, _| {
            calls += 1;
            Err(Why::Busy)
        });
        assert!(matches!(result, Err(Why::Busy)));
        assert_eq!(calls, 1);

        // Explicit strict list never retries automatically.
        let strict = AliasPolicy::new(Some("26"));
        let mut calls = 0;
        let result = lay_out_with(&member_map(26), range, Headroom::default(), &strict, |policy, _| {
            calls += 1;
            assert_eq!((policy.own.clone(), policy.automatic), (vec![26], false));
            Err(Why::NoHeap)
        });
        assert!(matches!(result, Err(Why::NoHeap)));
        assert_eq!(calls, 1);

        // No own-format member in the range: no pointless retry.
        let mut calls = 0;
        let result = lay_out_with(&member_map(10), range, Headroom::default(), &auto, |_, _| {
            calls += 1;
            Err(Why::NoHeap)
        });
        assert!(matches!(result, Err(Why::NoHeap)));
        assert_eq!(calls, 1);
    }

    #[test]
    fn headroom_and_state_account_draining_heaps_and_isolated_peaks() {
        let h = headroom_from(900, 500, 120, 600);
        assert_eq!(h, Headroom { draining_alias: 400, kept_mips: 120, prev_isolated: 600 });
        assert_eq!(headroom_from(300, 500, 0, 0).draining_alias, 0, "saturates when accounting lags");

        let mut state = State::default();
        state.publish(fake_layout(400, true));
        assert_eq!((state.peak_isolated, state.layouts.len()), (400, 1));
        state.publish(fake_layout(900, false));
        assert_eq!(state.peak_isolated, 400, "shared fallback does not raise the peak");
        state.publish(fake_layout(300, true));
        assert_eq!(state.peak_isolated, 400, "smaller isolated layout keeps the peak");
        state.publish(fake_layout(700, true));
        assert_eq!(state.peak_isolated, 700);

        // Retired/superseded heaps stay counted by hostmem until resources drop them;
        // subtracting only still-live layouts yields the draining alias bytes.
        let live: u64 = state.layouts.iter().map(|l| l.held).sum();
        assert_eq!(live, 400 + 900 + 300 + 700);
        let h = headroom_from(live + 450, live, 80, state.peak_isolated);
        assert_eq!(h, Headroom { draining_alias: 450, kept_mips: 80, prev_isolated: 700 });
    }
}
