//! The arena mirrored on the card (`VICTORY_ARENA_MIRROR=1`, off by default;
//! `crate::arena::mirror` holds the mirror and what is to be sent): at each
//! submission, the mirror's new tiles are mapped and what its writers told
//! since the last one goes from title memory into the mirror, in front of
//! the submission's lists.
//!
//! Where: after every list's steps, on the submitting thread ([`send`]; with
//! `VICTORY_MIRROR_BESIDE=1` beside them, where none of them matters to it;
//! with `VICTORY_SWEEP_BESIDE=1` the sweep that finds what is due is begun
//! beside them and finished here):
//! the tile mappings go to the queue there, and the copies are recorded into a
//! list of their own, which the submission puts first in its first list's
//! part, ahead of that list's prelude. So:
//! - the mappings are on the queue before anything that uses the tiles, and
//!   come from the one thread that sends there;
//! - the copies run in front of every read of the mirror in the submission:
//!   the lists' draws and dispatches, and the textures' detiling from it,
//!   which the preludes record;
//! - behind every earlier submission on the queue, whose reads of the bytes
//!   being replaced are done by then;
//! - after the title's stores made before it submitted, which the notices
//!   reported before the lists' steps were taken (the console's rule: the
//!   title writes what a submission reads before it submits).
//!
//! With `VICTORY_ARENA_MIRROR_COMPACT=1` (off by default) tiles move between the
//! mirror's heaps here too ([`Moving`]; `crate::arena::mirror`'s `moves_due` says
//! why that is safe).
//!
//! Its own list, not the first list's prelude: that prelude belongs to the
//! title's list and is recorded again whenever that list is submitted; with
//! the copies in it, nearly every submission recorded one where none was
//! before. The list here is retired behind its submission and taken again
//! only after that has run.
//!
//! The textures' count of notices (`crate::cardpool`'s `card_generation`) is
//! raised when a notice comes, so a texture a list's steps look at finds it
//! changed in the same submission; and once more here for what is sent, so
//! one that looked between this and a notice that came meanwhile (its
//! bytes sent at the next submission) is detiled again then.
use super::*;

/// A list for the copies, with its allocator.
struct Copier {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
}

/// Lists whose submission has run, to be taken again.
static SPARE: Mutex<Vec<Copier>> = Mutex::new(Vec::new());

/// A list in use, given back to [`SPARE`] when it is dropped: retired behind
/// the submission that runs it (`retire`).
struct InUse(Option<Copier>);

// SAFETY: D3D12 allocators and lists are free-threaded objects; this one is
// only dropped (given back) once its submission has finished, and recorded
// again only by the one thread that takes it.
unsafe impl Send for Copier {}

impl Drop for InUse {
    fn drop(&mut self) {
        if let Some(copier) = self.0.take() {
            let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
            // (A few are enough: one or two submissions run at a time.)
            if spare.len() < 64 {
                spare.push(copier);
            }
        }
    }
}

/// The copies: upload memory (the first list's, held until its submission
/// lands), the offset there, the mirror's window buffer, the offset in it,
/// bytes, and the title address they hold.
type Copy = (ID3D12Resource, u64, ID3D12Resource, u64, u64, usize);

/// The submission whose first list is `first`: its new tiles mapped, and a
/// list copying what is to be sent into the mirror, the bytes read from
/// title memory into `first`'s upload memory now. `None`: nothing to send
/// (or the mirror is off).
pub(super) fn send(host: &Host, first: &HostList) -> Option<ID3D12CommandList> {
    send_after(host, first, None)
}

/// [`send`] after the first part of a split sweep (`VICTORY_SWEEP_BESIDE=1`,
/// `crate::arena::mirror`'s `sweep_first`), which was begun beside the
/// submission's steps and is done: the sweep here is its second part.
pub(super) fn send_after(host: &Host, first: &HostList, swept: Option<crate::arena::mirror::Swept>) -> Option<ID3D12CommandList> {
    if !crate::arena::mirror::on() && !crate::arena::mirror::pool_on() {
        return None;
    }
    // The due blocks of the title's stores through its other views first:
    // they are among what is sent now.
    match swept {
        Some(swept) => crate::arena::mirror::sweep_second(swept),
        None => crate::arena::mirror::sweep(),
    }
    // Taken before the mappings are put on the queue: every range taken lies
    // in tiles given out before it was marked, so mapped here at the latest.
    let taken = crate::arena::mirror::take_dirty();
    let words = crate::arena::mirror::take_words();
    crate::arena::mirror::map_pending(&host.device, host.queue());
    let moving = if crate::arena::mirror::compact_on() { Moving::begin(host, &taken) } else { None };
    if taken.is_empty() && words.is_empty() && moving.is_none() {
        return None;
    }
    let sends = !taken.is_empty() || !words.is_empty();
    let ranges = taken;
    let started = std::time::Instant::now();
    let mut copies: Vec<Copy> = Vec::new();
    let mut bytes = 0u64;
    let (stores, stored) = stores(host, first, &words);
    'ranges: for (i, (at, len, window, offset)) in ranges.iter().enumerate() {
        let (at, len, offset) = (*at, *len, *offset);
        let mut done = 0;
        while done < len {
            let n = (len - done).min(crate::arena::mirror::PIECE);
            let Some((buffer, from, data)) = first.scratch_at(n as u64) else {
                // No upload memory now: the rest at the next submission.
                let mut rest = vec![(at + done, len - done)];
                rest.extend(ranges[i + 1..].iter().map(|r| (r.0, r.1)));
                crate::arena::mirror::again(&rest);
                break 'ranges;
            };
            // Through the arena's own address (the copies over it read
            // there too): pages it does not show read as zeros.
            crate::host::copy_mapped(data, (at + done) as *const u8, n, false);
            copies.push((buffer, from, window.clone(), offset + done as u64, n as u64, at + done));
            done += n;
            bytes += n as u64;
        }
    }
    if sends {
        crate::arena::mirror::sent(copies.len() as u64, bytes, started.elapsed().as_micros() as u64);
    }
    if copies.is_empty() && stores.is_empty() && moving.is_none() {
        return None;
    }
    let Some(list) = record(host, &copies, &stores, moving.as_ref()) else {
        // (Nothing of the tiles is on the queue yet.)
        if let Some(moving) = moving {
            moving.undone();
        }
        // Not sent after all: at the next submission.
        let ranges: Vec<(usize, usize)> = copies.iter().map(|c| (c.5, c.4 as usize)).collect();
        crate::arena::mirror::again(&ranges);
        crate::arena::mirror::words_again(&words);
        return None;
    };
    // From here on the list is the first of the submission, whatever comes.
    if let Some(moving) = moving {
        moving.go(host);
    }
    // (See the module's notes: a texture that looked since the notice is
    // detiled again. Counted by 64 KiB block: once for the ranges that lie
    // in the same one, one after the other.)
    let mut last = u64::MAX;
    for c in &copies {
        let (from, to) = (c.5 as u64 >> 16, (c.5 as u64 + c.4.max(1) - 1) >> 16);
        if (from, to) != (last, last) {
            crate::cardpool::card_written(c.5 as u64, c.4);
        }
        last = to;
    }
    for &at in &stored {
        crate::cardpool::card_written(at as u64, 4);
    }
    Some(list)
}

/// Buffers on the card the moving tiles go through ([`Moving`]), at the most: a
/// move has one until its submission has run and a while more (`bury_lag`), a few
/// frames. They stay for the whole run.
const BETWEENS: usize = 4;
/// Milliseconds to the next try after one could not be made.
const BETWEEN_AGAIN_MS: u64 = 30_000;

/// Those nobody uses, how many there are, whether more are being made, and no
/// try before when.
struct Betweens {
    free: Vec<ID3D12Resource>,
    made: usize,
    making: bool,
    next: u64,
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Betweens {}

static BETWEEN: Mutex<Betweens> = Mutex::new(Betweens { free: Vec::new(), made: 0, making: false, next: 0 });

/// One of [`BETWEEN`]'s in use, given back when it is dropped: retired behind the
/// submission that runs its lists (`retire`, which waits for it always. Not the
/// scratch pool: `VICTORY_UAV_POOL=0` frees at once there, and a full card
/// empties it every second).
struct Between(ID3D12Resource);

impl Between {
    /// One that nobody uses. (Never made here, on the submitting thread.)
    fn take() -> Option<Between> {
        BETWEEN.lock().unwrap_or_else(|e| e.into_inner()).free.pop().map(Between)
    }

    /// None was free: the first time they are made, on a thread of their own.
    fn make() {
        {
            let mut betweens = BETWEEN.lock().unwrap_or_else(|e| e.into_inner());
            if betweens.making || betweens.made >= BETWEENS || now_ms() < betweens.next {
                return;
            }
            betweens.making = true;
        }
        let spawned = std::thread::Builder::new().name("victory-compact".into()).spawn(|| {
            fill_betweens(|| {
                let made = host()?.uav_buffer_now(crate::arena::mirror::MOVE_BYTES)?;
                name(&made, || "the arena mirror's tiles that move".into());
                Some(made)
            });
        });
        if spawned.is_err() {
            fill_betweens(|| None);
        }
    }
}

/// [`BETWEENS`] buffers of `make`'s there, or as many as it makes.
fn fill_betweens(make: impl Fn() -> Option<ID3D12Resource>) {
    loop {
        let one = make();
        let mut betweens = BETWEEN.lock().unwrap_or_else(|e| e.into_inner());
        match one {
            Some(one) => {
                betweens.free.push(one);
                betweens.made += 1;
            }
            None => betweens.next = now_ms() + BETWEEN_AGAIN_MS,
        }
        if betweens.made >= BETWEENS || betweens.next > now_ms() {
            betweens.making = false;
            return;
        }
    }
}

impl Drop for Between {
    fn drop(&mut self) {
        BETWEEN.lock().unwrap_or_else(|e| e.into_inner()).free.push(self.0.clone());
    }
}

/// Tiles that move to other heap tiles with this submission
/// (`VICTORY_ARENA_MIRROR_COMPACT=1`, `crate::arena::mirror`'s `moves_due`): the
/// list that copies them out (recorded, not sent), and the buffer they go to. The
/// submission's list of copies ([`record`]) copies them back.
struct Moving {
    moves: crate::arena::mirror::Moves,
    out: ID3D12CommandList,
    between: Between,
}

/// What a move leaves behind once its lists are on the queue, to be retired: the
/// heap tiles it left and the buffer it went through.
struct Behind {
    _moved: crate::arena::mirror::Moved,
    _between: Between,
}

impl Moving {
    /// Those that move with the submission that sends `taken`, if any. Nothing is
    /// on the queue yet but mappings that waited.
    fn begin(host: &Host, taken: &[(usize, usize, ID3D12Resource, u64)]) -> Option<Moving> {
        let clear = || all_sent() && !two_queues::on();
        let (mut between, mut none) = (None, false);
        let buffer = || {
            between = Between::take();
            none = between.is_none();
            !none
        };
        let moves = crate::arena::mirror::moves_due(&host.device, host.queue(), taken, clear, buffer);
        if none {
            Between::make();
        }
        let mut moves = moves?;
        let Some(between) = between else {
            moves.undone();
            return None;
        };
        let started = std::time::Instant::now();
        let Some(out) = record_with(host, "arena mirror (its compaction)", |list| copy_out(list, &between.0, &moves.pieces)) else {
            moves.undone();
            return None;
        };
        moves.spent += started.elapsed();
        Some(Moving { moves, out, between })
    }

    /// The tiles are copied out, and mapped to their new heap tiles behind that.
    /// The list that copies them back is recorded and is the first of what is left
    /// of the submission to touch the mirror.
    fn go(self, host: &Host) {
        let started = std::time::Instant::now();
        let spent = self.moves.spent;
        let (behind, calls) = self.go_on(&host.device, host.queue());
        retire(behind);
        crate::arena::mirror::move_took(spent + started.elapsed(), calls);
    }

    /// [`Moving::go`] on `queue`, and the mapping calls. What comes back is kept
    /// until the submission has run.
    fn go_on(self, device: &ID3D12Device, queue: &ID3D12CommandQueue) -> (Behind, u64) {
        before_send(queue);
        // SAFETY: a closed list of ours on our queue; it and the buffer are
        // retired behind the submission now being prepared, and nothing of the
        // title's is sent to the queue before its copies back (`moves_due`).
        unsafe { queue.ExecuteCommandLists(&[Some(self.out)]) };
        let (moved, calls) = self.moves.go(device, queue);
        (Behind { _moved: moved, _between: self.between }, calls)
    }

    /// They stay where they are. (Nothing on the queue names the buffer.)
    fn undone(self) {
        self.moves.undone();
    }
}

/// Copies `pieces` of the mirror's windows (the window's buffer, the offset in
/// it, the offset in `between`, bytes) into `between`, behind everything the lists
/// before wrote there.
fn copy_out(list: &ID3D12GraphicsCommandList, between: &ID3D12Resource, pieces: &[(ID3D12Resource, u64, u64, u64)]) {
    let mut windows: Vec<&ID3D12Resource> = Vec::new();
    for (window, ..) in pieces {
        if !windows.iter().any(|w| w.as_raw() == window.as_raw()) {
            windows.push(window);
        }
    }
    let states = |from: D3D12_RESOURCE_STATES, to: D3D12_RESOURCE_STATES| windows.iter().map(|w| transition(w, from, to)).collect::<Vec<_>>();
    let (common, source) = (D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_SOURCE);
    let mut before = states(common, source);
    before.push(transition(between, common, D3D12_RESOURCE_STATE_COPY_DEST));
    let mut after = states(source, common);
    after.push(transition(between, D3D12_RESOURCE_STATE_COPY_DEST, common));
    // SAFETY: an open list; live buffers, in the states named, and the ranges lie
    // in them.
    unsafe {
        crate::barstat::rb(list, &before);
        for (window, offset, at, bytes) in pieces {
            list.CopyBufferRegion(between, *at, window, *offset, *bytes);
        }
        crate::barstat::rb(list, &after);
    }
}

/// Copies `pieces` ([`copy_out`]'s) from `between` back to where they came from.
/// Their windows are copy destinations from here on, and noted in `windows`.
fn copy_back_in<'a>(
    list: &ID3D12GraphicsCommandList,
    between: &ID3D12Resource,
    pieces: &'a [(ID3D12Resource, u64, u64, u64)],
    windows: &mut Vec<&'a ID3D12Resource>,
) {
    for (window, offset, at, bytes) in pieces {
        // SAFETY: live buffers, and the ranges lie in them.
        unsafe { list.CopyBufferRegion(window, *offset, between, *at, *bytes) };
        if !windows.iter().any(|w| w.as_raw() == window.as_raw()) {
            windows.push(window);
        }
    }
}

/// Words to store into one window of the mirror: their window's buffer and
/// address, the pairs' address in upload memory, and how many.
struct Store {
    window: ID3D12Resource,
    card: u64,
    pairs: u64,
    count: u32,
}

/// The pairs of `words` in `first`'s upload memory, a part per dispatch.
/// Those that find none, or no pass, go as ranges at the next submission.
/// Also a title address in each 64 KiB block of what is stored.
fn stores(host: &Host, first: &HostList, words: &[crate::arena::mirror::Words]) -> (Vec<Store>, Vec<usize>) {
    let (mut out, mut stored) = (Vec::new(), Vec::new());
    if words.is_empty() {
        return (out, stored);
    }
    if super::send::pass(host).is_none() {
        crate::arena::mirror::words_again(words);
        return (out, stored);
    }
    for w in words {
        // (A part holds in one chunk of the upload memory.)
        for part in w.pairs.chunks((1 << 20) / 8) {
            let bytes = std::mem::size_of_val(part);
            let Some((_, pairs, _, data)) = first.scratch_alloc(bytes as u64, false) else {
                // No upload memory now: these at the next submission.
                let rest = crate::arena::mirror::Words { window: w.window.clone(), gpu: w.gpu, pairs: part.to_vec(), blocks: Vec::new() };
                crate::arena::mirror::words_again(&[rest]);
                continue;
            };
            // SAFETY: `bytes` of upload memory of this list's own, mapped
            // until its submission has landed.
            unsafe { std::ptr::copy_nonoverlapping(part.as_ptr().cast::<u8>(), data, bytes) };
            out.push(Store { window: w.window.clone(), card: w.gpu, pairs, count: part.len() as u32 });
        }
        stored.extend_from_slice(&w.blocks);
    }
    (out, stored)
}

/// Records `copies` into a list of ours (and `moving`'s tiles back into the
/// mirror, whose new places they get there): each of the mirror's window buffers
/// is promoted to the copy destination by its first copy (a buffer in the
/// common state, as every buffer is at the start of an
/// `ExecuteCommandLists` call), and put back to the common state after the
/// last, which also makes the copies seen by
/// whatever reads the mirror behind them. The list is retired behind the
/// submission now being prepared.
fn record(host: &Host, copies: &[Copy], stores: &[Store], moving: Option<&Moving>) -> Option<ID3D12CommandList> {
    let taken = SPARE.lock().unwrap_or_else(|e| e.into_inner()).pop();
    let copier = match taken {
        Some(copier) => copier,
        None => {
            // SAFETY: plain object creation.
            let made: windows::core::Result<Copier> = unsafe {
                (|| {
                    let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                    let list: ID3D12GraphicsCommandList = host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                    list.Close()?;
                    Ok(Copier { allocator, list })
                })()
            };
            match made {
                Ok(copier) => {
                    name(&copier.list, || "copies into the arena's mirror".into());
                    copier
                }
                Err(e) => {
                    tracing::warn!(%e, "arena mirror: CreateCommandAllocator/CreateCommandList failed; its copies wait for the next submission");
                    return None;
                }
            }
        }
    };
    let pass = if stores.is_empty() { None } else { super::send::pass(host) };
    let moving = moving.map(|m| (&m.between.0, &m.moves.pieces[..]));
    if let Err((call, e)) = record_into(&copier, copies, pass.map(|pass| (pass, stores)), moving) {
        tracing::error!(%e, call, copies = copies.len(), "arena mirror: its copies' list did not record; they wait for the next submission");
        // (Not given back: it may be left open.)
        return None;
    }
    let list = copier.list.cast().ok();
    retire(InUse(Some(copier)));
    list
}

/// Tiles that move: the buffer between, and [`copy_out`]'s pieces.
type Back<'a> = (&'a ID3D12Resource, &'a [(ID3D12Resource, u64, u64, u64)]);

/// [`record`]'s list: `copies`, the `stores` with their pass, and the tiles that
/// move back into the mirror. On an error, the call that made it.
fn record_into(
    copier: &Copier,
    copies: &[Copy],
    stores: Option<(&super::send::Pass, &[Store])>,
    moving: Option<Back<'_>>,
) -> Result<(), (&'static str, windows::core::Error)> {
    // SAFETY: the allocator and list are ours and idle (new, or given back
    // after their submission finished); the buffers are live and the ranges
    // lie in them.
    unsafe {
        copier.allocator.Reset().map_err(|e| ("ID3D12CommandAllocator::Reset", e)).and_then(|()| {
            copier.list.Reset(&copier.allocator, None).map_err(|e| ("ID3D12GraphicsCommandList::Reset", e))?;
            let mut windows: Vec<&ID3D12Resource> = Vec::new();
            // (Nothing copied below meets them, and the words are the pool's.)
            if let Some((between, pieces)) = moving {
                copy_back_in(&copier.list, between, pieces, &mut windows);
            }
            // The words first (the window's buffer promoted to unordered
            // access by its first dispatch): a range that holds one of them
            // was read later, and is newer or the same.
            let mut stored: Vec<&ID3D12Resource> = Vec::new();
            if let Some((pass, stores)) = stores {
                copier.list.SetComputeRootSignature(&pass.root);
                copier.list.SetPipelineState(&pass.pso);
                for store in stores {
                    copier.list.SetComputeRootShaderResourceView(1, store.pairs);
                    copier.list.SetComputeRootUnorderedAccessView(2, store.card);
                    let constants = [0u32, store.count];
                    copier.list.SetComputeRoot32BitConstants(0, 2, constants.as_ptr().cast(), 0);
                    copier.list.Dispatch(store.count.div_ceil(64), 1, 1);
                    if !stored.iter().any(|w| w.as_raw() == store.window.as_raw()) {
                        stored.push(&store.window);
                    }
                }
                let after: Vec<D3D12_RESOURCE_BARRIER> = stored
                    .iter()
                    .map(|w| {
                        let copied = copies.iter().any(|c| c.2.as_raw() == w.as_raw());
                        let to = if copied { D3D12_RESOURCE_STATE_COPY_DEST } else { D3D12_RESOURCE_STATE_COMMON };
                        transition(w, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, to)
                    })
                    .collect();
                crate::barstat::rb(&copier.list, &after);
            }
            for (from, at, window, to, len, _) in copies {
                copier.list.CopyBufferRegion(window, *to, from, *at, *len);
                if !windows.iter().any(|w| w.as_raw() == window.as_raw()) {
                    windows.push(window);
                }
            }
            let back: Vec<D3D12_RESOURCE_BARRIER> =
                windows.iter().map(|w| transition(w, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON)).collect();
            if !back.is_empty() {
                crate::barstat::rb(&copier.list, &back);
            }
            copier.list.Close().map_err(|e| ("ID3D12GraphicsCommandList::Close (an invalid copy or barrier)", e))
        })
    }
}

/// The pool's mirror (`VICTORY_POOL_MIRROR`): the ranges shaders of the
/// submission `runs` declare to write over it are copied by the card into
/// its own memory before the submission's lists; after them our pass
/// compares the mirror with that copy and packs the blocks that differ into
/// memory the CPU reads (`crate::arena::mirror`'s `land_backs` puts them
/// into title memory once the flight has run). `None`: nothing declared
/// there, or no memory or pass for it (then nothing lands: counted).
///
/// With the coherent set (`VICTORY_POOL_COHERENT=1` and the copy-back off,
/// `crate::arena::mirror`'s `coherent_on`) only the set's part of the ranges
/// is copied back, and a pull of ranges joining it (`pull_due`) is copied
/// out after the lists too: then the list before may be `None` and the one
/// after not. In its modes without the copy-back, neither.
pub(super) fn pool_back(host: &Host, runs: &[&HostList], number: u64) -> (Option<ID3D12CommandList>, Option<ID3D12CommandList>) {
    use crate::arena::mirror;
    if !mirror::pool_on() {
        return (None, None);
    }
    // What the lists' shaders are declared to write over the mirror (noted
    // as they were recorded), and what steps noted (`Step::GpuWrite`).
    let mut ranges = mirror::take_pool_writes();
    for list in runs {
        ranges.extend(list.pool_writes());
    }
    let coherent = mirror::coherent_on();
    if ranges.is_empty() && !coherent {
        return (None, None);
    }
    if !ranges.is_empty() {
        // Textures detiled from the mirror (`VICTORY_POOL_MIRROR_TEXTURES`)
        // over these ranges are detiled again by the submissions after this
        // one, which run behind its writes.
        mirror::shaders_will_write(&ranges);
    }
    if !mirror::back_on() && !coherent {
        return (None, None);
    }
    let mut pull = None;
    if coherent {
        mirror::coherent_declared(number, &ranges);
        // (`VICTORY_POOL_COHERENT_BACK=0` or `_DIFF=1`: nothing copied back,
        // no scratch on the card; only what flights in the air declare is
        // kept, for the set's sends.)
        if !mirror::coherent_copies_back() {
            return (None, None);
        }
        ranges = mirror::coherent_clip(ranges);
        pull = mirror::pull_due().and_then(|plan| match pull_buffer(host) {
            Some(data) => Some((plan, data)),
            None => {
                mirror::pull_dropped();
                None
            }
        });
    }
    let both = if ranges.is_empty() { None } else { copy_back(host, ranges, number, &mut pull) };
    match (both, pull) {
        (Some((first, last)), _) => (Some(first), Some(last)),
        // (The pull alone, or the copy-back could not record it.)
        (None, Some((plan, (buffer, data)))) => {
            let last = record_with(host, "pool mirror (its writes are not landed)", |list| {
                // SAFETY: our buffer; the windows live (the mirror holds
                // them), read as copy sources after the lists' writes.
                unsafe {
                    list.ResourceBarrier(&[uav_all()]);
                    record_pull(list, &buffer, &plan);
                }
            });
            match last {
                Some(last) => {
                    mirror::pull_sent(number, data, plan);
                    (None, Some(last))
                }
                None => {
                    mirror::pull_dropped();
                    (None, None)
                }
            }
        }
        (None, None) => (None, None),
    }
}

/// A pull's copies out of the mirror into `buffer`, in its parts' order.
///
/// # Safety
/// `list` is open; the windows and `buffer` live, `buffer` big enough.
unsafe fn record_pull(list: &ID3D12GraphicsCommandList, buffer: &ID3D12Resource, plan: &crate::arena::mirror::PullPlan) {
    let mut at = 0u64;
    for (_, len, window, offset) in &plan.parts {
        // SAFETY: the caller's.
        unsafe { list.CopyBufferRegion(buffer, at, window, *offset, *len as u64) };
        at += *len as u64;
    }
}

/// The copy-back of `ranges` (`pool_back`): the lists before and after the
/// submission's. A pull, if any, is recorded after (and taken) when the
/// list after is.
type PullWith = Option<(crate::arena::mirror::PullPlan, (ID3D12Resource, usize))>;
fn copy_back(host: &Host, ranges: Vec<(usize, usize)>, number: u64, pull: &mut PullWith) -> Option<(ID3D12CommandList, ID3D12CommandList)> {
    let t0 = std::time::Instant::now();
    let plan = crate::arena::mirror::back_plan(ranges);
    crate::arena::mirror::timed(2, t0);
    crate::arena::mirror::counted(0, plan.len() as u64);
    let total: u64 = plan.iter().map(|p| p.1 as u64).sum();
    if total == 0 {
        return None;
    }
    let Some(pass) = diff_pass(host) else {
        crate::arena::mirror::refused(crate::arena::mirror::Refused::NoUpload);
        return None;
    };
    let blocks = total / BLOCK;
    let cap = blocks.min(MAX_ENTRIES);
    let t0 = std::time::Instant::now();
    let scratch = Scratch::take(host, total, 16 + cap * ENTRY);
    crate::arena::mirror::timed(3, t0);
    let t0 = std::time::Instant::now();
    let Some(scratch) = scratch else {
        crate::arena::mirror::refused(crate::arena::mirror::Refused::NoUpload);
        return None;
    };
    // SAFETY: the packed buffer is ours and idle (it was given back only
    // after its last flight landed); its count starts at none.
    unsafe { (scratch.out_data as *mut u32).write_volatile(0) };
    let mut items = Vec::with_capacity(plan.len());
    let mut at = 0u64;
    let mut parts = Vec::with_capacity(plan.len());
    for (title, len, window, offset, gpu) in plan {
        items.push((title, len, at as usize));
        parts.push((window, offset, gpu, at, len as u64));
        at += len as u64;
    }
    let copy = &scratch.copy;
    let out = &scratch.out;
    // Before: the mirror's bytes, copied in the card's memory.
    let first = record_with(host, "pool mirror (its writes are not landed)", |list| {
        // SAFETY: our buffers; the windows live (the mirror holds them) and
        // are read as copy sources by promotion from the common state.
        unsafe {
            list.ResourceBarrier(&[transition(copy, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_DEST)]);
            for (window, offset, _, at, len) in &parts {
                list.CopyBufferRegion(copy, *at, window, *offset, *len);
            }
            list.ResourceBarrier(&[transition(copy, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON)]);
        }
    })?;
    // (`VICTORY_POOL_VERIFY`: a slice of the mirror copied for a look.)
    let verify = crate::arena::mirror::verify_due().and_then(|plan| match verify_buffer(host) {
        Some(buffer) => Some((plan, buffer)),
        None => {
            crate::arena::mirror::verify_dropped();
            None
        }
    });
    // After: the pass, a group per block.
    let copy_gpu = scratch.copy_gpu;
    let last = record_with(host, "pool mirror (its writes are not landed)", |list| {
        // SAFETY: as above; the pass's root signature is in its code, its
        // views are root views of live buffers.
        unsafe {
            // (What the lists' shaders wrote is done and seen.)
            list.ResourceBarrier(&[uav_all(), transition(out, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
            list.SetComputeRootSignature(&pass.root);
            list.SetPipelineState(&pass.pso);
            list.SetComputeRootUnorderedAccessView(3, scratch.out_gpu);
            for (_, _, gpu, at, len) in &parts {
                let blocks = len / BLOCK;
                list.SetComputeRootShaderResourceView(1, *gpu);
                list.SetComputeRootShaderResourceView(2, copy_gpu + at);
                let mut first = 0u64;
                while first < blocks {
                    let n = (blocks - first).min(65535);
                    let constants = [first as u32, blocks as u32, cap as u32, (at / BLOCK) as u32];
                    list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                    list.Dispatch(n as u32, 1, 1);
                    first += n;
                }
            }
            list.ResourceBarrier(&[transition(out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON)]);
            if let Some((plan, (buffer, _))) = &verify {
                let mut at = 0u64;
                for (_, len, window, offset) in plan {
                    list.CopyBufferRegion(buffer, at, window, *offset, *len as u64);
                    at += *len as u64;
                }
            }
            // (The coherent set's pull, beside it.)
            if let Some((plan, (buffer, _))) = pull.as_ref() {
                record_pull(list, buffer, plan);
            }
        }
    });
    let Some(last) = last else {
        if verify.is_some() {
            crate::arena::mirror::verify_dropped();
        }
        return None;
    };
    if let Some((plan, (_, data))) = verify {
        let mut at = 0usize;
        let runs = plan
            .into_iter()
            .map(|(title, len, _, _)| {
                at += len;
                (title, len, at - len)
            })
            .collect();
        crate::arena::mirror::verify_sent(number, data, runs);
    }
    if let Some((plan, (_, data))) = pull.take() {
        crate::arena::mirror::pull_sent(number, data, plan);
    }
    crate::arena::mirror::timed(4, t0);
    let data = scratch.out_data;
    crate::arena::mirror::back_sent(number, Box::new(scratch), data, cap as u32, items);
    Some((first, last))
}

/// The bytes a group of the pass compares (`crate::arena::mirror::BACK_BLOCK`).
const BLOCK: u64 = crate::arena::mirror::BACK_BLOCK as u64;
/// A packed block: its number, the bits of its dwords that differ, then its bytes.
const ENTRY: u64 = 16 + BLOCK;
/// The most blocks a submission packs (17 MiB); more are counted lost.
const MAX_ENTRIES: u64 = 65536;

/// The pass: a group of 64 per block, a thread per dword.
const DIFF: &str = r#"
#define RS "RootConstants(num32BitConstants=4, b0), SRV(t0), SRV(t1), UAV(u0)"
cbuffer Span : register(b0) {
    uint first;   // the dispatch's first block of the part
    uint blocks;  // the part's blocks
    uint cap;     // the blocks `packed` holds
    uint base;    // the part's first block in the copy
};
ByteAddressBuffer now : register(t0);
ByteAddressBuffer was : register(t1);
// A count, then from 16 on a record per block that differs: its block, the
// bits of its dwords that differ (low, high), then its 256 bytes.
RWByteAddressBuffer packed : register(u0);
groupshared uint lo;
groupshared uint hi;
groupshared uint slot;
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_GroupID, uint t : SV_GroupIndex) {
    uint block = first + id.x;
    if (t == 0u) { lo = 0u; hi = 0u; slot = 0xFFFFFFFFu; }
    GroupMemoryBarrierWithGroupSync();
    uint at = block * 256u + t * 4u;
    uint a = 0u;
    if (block < blocks) {
        a = now.Load(at);
        if (a != was.Load(at)) {
            if (t < 32u) { InterlockedOr(lo, 1u << t); } else { InterlockedOr(hi, 1u << (t - 32u)); }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (t == 0u && (lo | hi) != 0u) {
        uint s;
        packed.InterlockedAdd(0, 1u, s);
        slot = s;
    }
    GroupMemoryBarrierWithGroupSync();
    if (slot >= cap) { return; }
    uint e = 16u + slot * 272u;
    if (t == 0u) { packed.Store3(e, uint3(base + block, lo, hi)); }
    packed.Store(e + 16u + t * 4u, a);
}
"#;

/// The pass made: its root signature and pipeline.
struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

// SAFETY: free-threaded D3D12 objects.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

/// The pass, made the first time (`None`: it could not be; said once).
fn diff_pass(host: &Host) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| {
        let made = (|| -> windows::core::Result<Pass> {
            let code = crate::hlsl::compile_compute("pool mirror compare", DIFF)?;
            // SAFETY: the code's own bytes; the root signature is inside it.
            unsafe {
                let root: ID3D12RootSignature = host.device.CreateRootSignature(0, &code)?;
                let pso: ID3D12PipelineState = host.device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })?;
                Ok(Pass { root, pso })
            }
        })();
        made.map_err(|e| tracing::warn!(%e, "pool mirror: its compare pass could not be made; what shaders write there is not landed")).ok()
    })
    .as_ref()
}

/// A submission's buffers: the copy in the card's memory, and the packed
/// blocks in memory the CPU reads. Given back to [`SCRATCH`] when dropped
/// (once the flight landed).
struct Scratch {
    copy: ID3D12Resource,
    copy_size: u64,
    copy_gpu: u64,
    out: ID3D12Resource,
    out_size: u64,
    out_data: usize,
    out_gpu: u64,
}

// SAFETY: free-threaded D3D12 objects; the mapping is used by one owner.
unsafe impl Send for Scratch {}

/// Buffers given back, to be taken again.
static SCRATCH: Mutex<(Vec<(ID3D12Resource, u64)>, Vec<(ID3D12Resource, u64, usize)>)> = Mutex::new((Vec::new(), Vec::new()));

impl Scratch {
    /// Buffers of at least `copy` and `out` bytes: given back ones, or new
    /// (sizes rounded up to 8 MiB).
    fn take(host: &Host, copy: u64, out: u64) -> Option<Scratch> {
        // (Powers of two from 1 MiB: few sizes, so given back ones fit.)
        let (copy_size, out_size) = (copy.max(1 << 20).next_power_of_two(), out.max(1 << 20).next_power_of_two());
        let (mut c, mut o) = (None, None);
        {
            let mut spare = SCRATCH.lock().unwrap_or_else(|e| e.into_inner());
            // The smallest that holds it, up to four times its size.
            if let Some(i) = (0..spare.0.len()).filter(|&i| spare.0[i].1 >= copy && spare.0[i].1 <= copy_size * 4).min_by_key(|&i| spare.0[i].1) {
                c = Some(spare.0.swap_remove(i));
            }
            if let Some(i) = (0..spare.1.len()).filter(|&i| spare.1[i].1 >= out && spare.1[i].1 <= out_size * 4).min_by_key(|&i| spare.1[i].1) {
                o = Some(spare.1.swap_remove(i));
            }
        }
        let c = match c {
            Some(c) => c,
            None => {
                crate::arena::mirror::counted(1, copy_size);
                let made = host.uav_buffer_now(copy_size)?;
                name(&made, || "pool mirror compare copy".into());
                (made, copy_size)
            }
        };
        let o = match o {
            Some(o) => o,
            None => {
                crate::arena::mirror::counted(2, out_size);
                let (made, data) = host.shared_buffer_own(out_size)?;
                name(&made, || "pool mirror compare out".into());
                (made, out_size, data as usize)
            }
        };
        // SAFETY: plain queries of live buffers.
        let (copy_gpu, out_gpu) = unsafe { (c.0.GetGPUVirtualAddress(), o.0.GetGPUVirtualAddress()) };
        Some(Scratch { copy: c.0, copy_size: c.1, copy_gpu, out: o.0, out_size: o.1, out_data: o.2, out_gpu })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let mut spare = SCRATCH.lock().unwrap_or_else(|e| e.into_inner());
        // (A few of each: one or two submissions are in flight.)
        // (Kept up to 512 MiB of copies on the card and 256 MiB packed: as
        // many as the submissions between recording and landing use.)
        if spare.0.iter().map(|b| b.1).sum::<u64>() + self.copy_size <= 512 << 20 {
            spare.0.push((self.copy.clone(), self.copy_size));
        }
        if spare.1.iter().map(|b| b.1).sum::<u64>() + self.out_size <= 256 << 20 {
            spare.1.push((self.out.clone(), self.out_size, self.out_data));
        }
    }
}

/// A transition of all of buffer `resource`.
fn transition(resource: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // SAFETY: a borrowed pointer, not released (ManuallyDrop).
                pResource: unsafe { std::mem::transmute_copy(resource) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

/// A barrier on every resource's unordered access.
fn uav_all() -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: std::mem::ManuallyDrop::new(None) }),
        },
    }
}

/// A list of ours (retired as [`record`]'s), recorded by `fill`. `who` it is for,
/// in the log.
fn record_with(host: &Host, who: &str, fill: impl FnOnce(&ID3D12GraphicsCommandList)) -> Option<ID3D12CommandList> {
    let taken = SPARE.lock().unwrap_or_else(|e| e.into_inner()).pop();
    let copier = match taken {
        Some(copier) => copier,
        None => {
            // SAFETY: plain object creation.
            let made: windows::core::Result<Copier> = unsafe {
                (|| {
                    let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                    let list: ID3D12GraphicsCommandList = host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                    list.Close()?;
                    Ok(Copier { allocator, list })
                })()
            };
            match made {
                Ok(copier) => copier,
                Err(e) => {
                    tracing::warn!(%e, "{who}: CreateCommandAllocator/CreateCommandList failed; its list is left out");
                    return None;
                }
            }
        }
    };
    // SAFETY: the allocator and list are ours and idle.
    let recorded = unsafe {
        copier.allocator.Reset().map_err(|e| ("ID3D12CommandAllocator::Reset", e)).and_then(|()| {
            copier.list.Reset(&copier.allocator, None).map_err(|e| ("ID3D12GraphicsCommandList::Reset", e))?;
            fill(&copier.list);
            copier.list.Close().map_err(|e| ("ID3D12GraphicsCommandList::Close", e))
        })
    };
    if let Err((call, e)) = recorded {
        tracing::error!(%e, call, "{who}: its list did not record and is left out");
        return None;
    }
    let list = copier.list.cast().ok();
    retire(InUse(Some(copier)));
    list
}

/// The buffer the looks of `VICTORY_POOL_VERIFY` are copied into (made once).
fn verify_buffer(host: &Host) -> Option<(ID3D12Resource, usize)> {
    struct Held(ID3D12Resource, usize);
    // SAFETY: a free-threaded D3D12 object and its mapping.
    unsafe impl Send for Held {}
    // SAFETY: as above.
    unsafe impl Sync for Held {}
    static BUFFER: OnceLock<Option<Held>> = OnceLock::new();
    BUFFER
        .get_or_init(|| host.shared_buffer_own(crate::arena::mirror::VERIFY_BYTES as u64).map(|(b, d)| Held(b, d as usize)))
        .as_ref()
        .map(|h| (h.0.clone(), h.1))
}

/// The buffer the coherent set's pulls are copied into (made once; one pull
/// is in the air at a time): its mapping.
fn pull_buffer(host: &Host) -> Option<(ID3D12Resource, usize)> {
    struct Held(ID3D12Resource, usize);
    // SAFETY: a free-threaded D3D12 object and its mapping.
    unsafe impl Send for Held {}
    // SAFETY: as above.
    unsafe impl Sync for Held {}
    static BUFFER: OnceLock<Option<Held>> = OnceLock::new();
    BUFFER
        .get_or_init(|| host.shared_buffer_own(crate::arena::mirror::PULL_BYTES as u64).map(|(b, d)| Held(b, d as usize)))
        .as_ref()
        .map(|h| (h.0.clone(), h.1))
}

#[cfg(test)]
mod moving_tests {
    use windows::Win32::Foundation::CloseHandle;

    use super::*;
    use crate::arena::mirror::Rig;

    const TILE: usize = 64 << 10;
    const TILES: usize = 200;

    /// One of these tests at a time: they share [`BETWEEN`].
    static SERIAL: Mutex<()> = Mutex::new(());

    /// No buffer of another test's device there.
    fn no_betweens() {
        let mut betweens = BETWEEN.lock().unwrap_or_else(|e| e.into_inner());
        *betweens = Betweens { free: Vec::new(), made: 0, making: false, next: 0 };
    }

    /// The software adapter, or the card with `VICTORY_TILES_TEST_CARD=1`.
    /// `VICTORY_TILES_TEST_LAYER=1`: with Windows' D3D12 debug layer, if it has it
    /// (the test alone then: the layer takes the devices made before it away).
    struct Card {
        messages: Option<ID3D12InfoQueue>,
        device: ID3D12Device,
        queue: ID3D12CommandQueue,
        fence: ID3D12Fence,
        sent: std::cell::RefCell<Vec<(ID3D12CommandAllocator, ID3D12GraphicsCommandList)>>,
        value: std::cell::Cell<u64>,
    }

    impl Card {
        fn new() -> Option<Card> {
            // SAFETY: plain object creation on a device of our own.
            unsafe {
                let asked = |name: &str| std::env::var_os(name).is_some_and(|v| v == "1");
                if asked("VICTORY_TILES_TEST_LAYER") {
                    let mut layer: Option<ID3D12Debug> = None;
                    let _ = D3D12GetDebugInterface(&mut layer);
                    layer.iter().for_each(|l| l.EnableDebugLayer());
                }
                let mut device: Option<ID3D12Device> = None;
                let card = asked("VICTORY_TILES_TEST_CARD");
                // (Skipped without the software adapter. A device that cannot be
                // made where there is one is a failure: the test before lost it.)
                if card {
                    D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).expect("a device on the card");
                } else {
                    let adapter = crate::host::warp_adapter().ok()?;
                    D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).expect("a device on the software adapter");
                }
                let device = device?;
                let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
                device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, (&raw mut options).cast(), size_of_val(&options) as u32).ok()?;
                if options.TiledResourcesTier.0 < 1 {
                    return None;
                }
                let queue = device
                    .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                    .ok()?;
                let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?;
                let messages = device.cast::<ID3D12InfoQueue>().ok();
                eprintln!(
                    "tiles that move, {}: tiled resources tier {}, debug layer {}",
                    if card { "ON THE CARD" } else { "on the software adapter" },
                    options.TiledResourcesTier.0,
                    if messages.is_some() { "on" } else { "off" }
                );
                Some(Card { messages, device, queue, fence, sent: Default::default(), value: Default::default() })
            }
        }

        fn buffer(&self, kind: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES, bytes: usize) -> ID3D12Resource {
            let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
            let mut desc = crate::cardpool::buffer_desc(bytes as u64);
            if kind != D3D12_HEAP_TYPE_DEFAULT {
                desc.Flags = D3D12_RESOURCE_FLAG_NONE;
            }
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: valid descriptions; the out pointer is ours.
            unsafe { self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.unwrap();
            made.unwrap()
        }

        /// Upload memory holding `dwords`.
        fn upload(&self, dwords: impl Iterator<Item = u32>) -> ID3D12Resource {
            let dwords: Vec<u32> = dwords.collect();
            let buffer = self.buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ, dwords.len() * 4);
            let mut data = std::ptr::null_mut();
            // SAFETY: an upload buffer of so many bytes, mapped.
            unsafe {
                buffer.Map(0, None, Some(&mut data)).unwrap();
                std::ptr::copy_nonoverlapping(dwords.as_ptr(), data.cast::<u32>(), dwords.len());
                buffer.Unmap(0, None);
            }
            buffer
        }

        /// A buffer of `bytes` placed over the beginning of `heap`.
        fn placed(&self, heap: &ID3D12Heap, bytes: usize) -> ID3D12Resource {
            let mut made: Option<ID3D12Resource> = None;
            let desc = crate::cardpool::buffer_desc(bytes as u64);
            // SAFETY: a valid description; the out pointer is ours.
            unsafe { self.device.CreatePlacedResource(heap, 0, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made) }.unwrap();
            made.unwrap()
        }

        fn read(&self, buffer: &ID3D12Resource, dwords: usize) -> Vec<u32> {
            let mut data = std::ptr::null_mut();
            let mut out = vec![0u32; dwords];
            // SAFETY: a read-back buffer of so many bytes, mapped; the card is done with it.
            unsafe {
                buffer.Map(0, None, Some(&mut data)).unwrap();
                std::ptr::copy_nonoverlapping(data.cast::<u32>(), out.as_mut_ptr(), dwords);
                buffer.Unmap(0, None);
            }
            out
        }

        /// A list, closed and not sent.
        fn record(&self, fill: impl FnOnce(&ID3D12GraphicsCommandList)) -> ID3D12CommandList {
            // SAFETY: plain objects of our own, kept until the end.
            unsafe {
                let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                fill(&list);
                list.Close().unwrap();
                let run = list.cast().unwrap();
                self.sent.borrow_mut().push((allocator, list));
                run
            }
        }

        /// A list for [`record_into`].
        fn copier(&self) -> Copier {
            // SAFETY: plain objects of our own.
            unsafe {
                let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                list.Close().unwrap();
                Copier { allocator, list }
            }
        }

        fn send(&self, list: ID3D12CommandList) {
            // SAFETY: a closed list on our queue.
            unsafe { self.queue.ExecuteCommandLists(&[Some(list)]) };
        }

        fn wait(&self) {
            self.value.set(self.value.get() + 1);
            // SAFETY: our queue, fence and event.
            unsafe {
                self.queue.Signal(&self.fence, self.value.get()).unwrap();
                let event = CreateEventW(None, false, false, None).unwrap();
                self.fence.SetEventOnCompletion(self.value.get(), event).unwrap();
                let waited = WaitForSingleObject(event, 20_000);
                let _ = CloseHandle(event);
                if let Err(e) = self.device.GetDeviceRemovedReason() {
                    panic!("the device is lost: {e}");
                }
                assert_eq!(waited, WAIT_OBJECT_0);
            }
            assert_eq!(self.errors(), 0, "the debug layer reports errors");
        }

        /// The errors the debug layer reported, if it is on, said.
        fn errors(&self) -> usize {
            let Some(queue) = &self.messages else {
                return 0;
            };
            let mut errors = 0;
            // SAFETY: each message is read into a buffer of the size the queue
            // reports, then the queue is emptied.
            unsafe {
                for i in 0..queue.GetNumStoredMessages() {
                    let mut size = 0;
                    if queue.GetMessage(i, None, &mut size).is_err() || size == 0 {
                        continue;
                    }
                    let mut buffer = vec![0u64; size.div_ceil(8)];
                    let message = buffer.as_mut_ptr().cast::<D3D12_MESSAGE>();
                    if queue.GetMessage(i, Some(message), &mut size).is_ok() {
                        let m = &*message;
                        let text = std::slice::from_raw_parts(m.pDescription, m.DescriptionByteLength);
                        eprintln!("D3D12 says (severity {}, id {}): {}", m.Severity.0, m.ID.0, String::from_utf8_lossy(text));
                        errors += usize::from(m.Severity.0 <= D3D12_MESSAGE_SEVERITY_ERROR.0);
                    }
                }
                queue.ClearStoredMessages();
            }
            errors
        }
    }

    /// `from` copied whole to `to`, which is put back to the common state.
    fn copy_all(list: &ID3D12GraphicsCommandList, to: &ID3D12Resource, from: &ID3D12Resource, common: bool) {
        // SAFETY: live buffers of [`TILES`] tiles.
        unsafe { list.CopyBufferRegion(to, 0, from, 0, (TILES * TILE) as u64) };
        if common {
            // SAFETY: an open list, and the copy above left it in that state.
            unsafe { crate::barstat::rb(list, &[transition(to, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON)]) };
        }
    }

    /// What [`Moving`] puts on the queue, without a wait anywhere: lists sent
    /// before read the old places, lists sent after the new ones, both the same
    /// bytes; a send in the same list, next to what moves, lands; a list of ours
    /// between the move and the copies back does no harm; a write behind the move
    /// lands in the new place. The old places stay taken until the submission has
    /// finished, and can hold something else then.
    #[test]
    fn a_tile_moves_between_lists_on_the_queue() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let Some(card) = Card::new() else {
            return;
        };
        no_betweens();
        let words = TILES * TILE / 4;
        let pattern = |salt: u32| (0..words as u32).map(move |i| i.wrapping_mul(0x9e37_79b1) ^ salt);
        let (first, second, junk) = (card.upload(pattern(1)), card.upload(pattern(2)), card.upload(pattern(3)));
        let reads: Vec<ID3D12Resource> =
            (0..4).map(|_| card.buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST, TILES * TILE)).collect();
        let between = Between(card.buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON, crate::arena::mirror::MOVE_BYTES as usize));
        let busy = card.buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON, TILES * TILE);
        let rig = Rig::new(&card.device, &card.queue, 1, 2, |slot| (slot < TILES).then_some(slot));
        let window = &rig.windows[0];
        // Runs, single tiles, and the second heap's places in no order.
        let tiles: Vec<(usize, usize)> = [(3, 255), (4, 254), (5, 10), (6, 11), (40, 0), (41, 1), (100, 77)]
            .into_iter()
            .chain((150..199).map(|t| (t, t)))
            .map(|(tile, to)| (tile, Rig::HEAP_TILES + to))
            .collect();
        assert!(tiles.len() <= 64);
        let moves = rig.moves(&tiles);
        assert_eq!(moves.pieces.len(), 4, "tiles next to each other in one piece");
        let counts = rig.counts();
        assert_eq!((counts.1, counts.3), (2 * Rig::HEAP_TILES - TILES - Rig::HEAP_TILES, (TILES + tiles.len()) as u64));

        card.send(card.record(|list| copy_all(list, window, &first, true)));
        // Something for the card to do, then a reader of the old places.
        card.send(card.record(|list| {
            for _ in 0..30 {
                copy_all(list, &busy, window, false);
            }
            copy_all(list, &reads[0], window, false);
        }));
        let out = card.record(|list| copy_out(list, &between.0, &moves.pieces));
        // Sent in the same list, on both sides of tiles that move: 2 and 7, 8.
        let sent = [2usize, 7, 8];
        let copies: Vec<Copy> = sent
            .iter()
            .map(|&tile| (second.clone(), (tile * TILE) as u64, window.clone(), (tile * TILE) as u64, TILE as u64, 0))
            .collect();
        let back = card.copier();
        record_into(&back, &copies, None, Some((&between.0, &moves.pieces))).unwrap();
        let (behind, calls) = Moving { moves, out, between }.go_on(&card.device, &card.queue);
        assert_eq!(calls, 1, "one window, one heap");
        // Another list of ours before the copies back.
        card.send(card.record(|list| copy_all(list, &busy, &second, false)));
        card.send(back.list.cast().unwrap());
        card.send(card.record(|list| copy_all(list, &reads[1], window, false)));
        // A later write, half into tiles that moved (3, 4) and half not (10, 11).
        card.send(card.record(|list| {
            // SAFETY: live buffers, the ranges in them.
            unsafe {
                list.CopyBufferRegion(window, (3 * TILE) as u64, &second, (3 * TILE) as u64, 2 * TILE as u64);
                list.CopyBufferRegion(window, (10 * TILE) as u64, &second, (10 * TILE) as u64, 2 * TILE as u64);
                crate::barstat::rb(list, &[transition(window, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON)]);
            }
        }));
        card.send(card.record(|list| copy_all(list, &reads[2], window, false)));

        // Retired as submission 1000: the old places and the buffer are not free
        // before it, and are with it.
        let (lag, shards) = (bury_lag(), [Mutex::new(RetirementQueue::new())]);
        shards[0].lock().unwrap().push_back((1_000, Retired::Any(Box::new(behind))));
        bury_shards(&shards, 999 + lag);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(rig.counts(), counts, "the old places are taken until it has finished");
        assert!(Between::take().is_none(), "so is the buffer");
        card.wait();
        bury_shards(&shards, 1_000 + lag);
        let until = Instant::now() + Duration::from_secs(5);
        while rig.counts().3 != TILES as u64 || BETWEEN.lock().unwrap().free.is_empty() {
            assert!(Instant::now() < until, "they are never free: {:?}", rig.counts());
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(rig.counts().1, counts.1 + tiles.len());

        let (a, b): (Vec<u32>, Vec<u32>) = (pattern(1).collect(), pattern(2).collect());
        let check = |seen: &[u32], changed: &[usize], why: &str| {
            for tile in 0..TILES {
                let of = tile * TILE / 4..(tile + 1) * TILE / 4;
                let want = if changed.contains(&tile) { &b } else { &a };
                assert!(seen[of.clone()] == want[of], "tile {tile} {why}");
            }
        };
        check(&card.read(&reads[0], words), &[], "before the move");
        check(&card.read(&reads[1], words), &sent, "behind it");
        let written = [2, 7, 8, 3, 4, 10, 11];
        check(&card.read(&reads[2], words), &written, "after the write");
        for tile in 0..TILES {
            let moved = tiles.iter().find(|t| t.0 == tile);
            assert_eq!(rig.place(tile), moved.map_or(tile, |t| t.1));
        }

        // The old places get other bytes, through a buffer placed over the heap:
        // what moved does not see it, what did not move does.
        let over = card.placed(&rig.heaps[0], TILES * TILE);
        card.send(card.record(|list| copy_all(list, &over, &junk, true)));
        card.wait();
        card.send(card.record(|list| copy_all(list, &reads[3], window, false)));
        card.wait();
        let (seen, c): (Vec<u32>, Vec<u32>) = (card.read(&reads[3], words), pattern(3).collect());
        for tile in 0..TILES {
            let of = tile * TILE / 4..(tile + 1) * TILE / 4;
            let want = match (tiles.iter().any(|t| t.0 == tile), written.contains(&tile)) {
                (false, _) => &c,
                (true, true) => &b,
                (true, false) => &a,
            };
            assert!(seen[of.clone()] == want[of], "tile {tile} with other bytes in the old places");
        }
        no_betweens();
    }

    /// A small mirror compacted as the submitting thread would do it, with the
    /// planner, sends in the same lists, readers behind every step and waits only
    /// now and then: every tile holds what was last sent to it, at every step and
    /// with other bytes in the emptied heaps. And the ways out: a submission not
    /// sent yet, no buffer, a list that did not record.
    #[test]
    fn a_mirror_is_compacted_while_it_is_written_and_read() {
        const HEAPS: usize = 11;
        const WORDS: usize = TILE / 4;
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let Some(card) = Card::new() else {
            return;
        };
        no_betweens();
        let mut seed = 0x1234_5678_9abc_def1u64;
        let mut roll = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize % n
        };
        // About a quarter of the heap tiles used, the tiles in two windows.
        let lies: Vec<Option<usize>> =
            (0..HEAPS * Rig::HEAP_TILES).map(|slot| (roll(100) < 24).then_some(if slot % 3 == 0 { Rig::WINDOW_TILES + slot } else { slot })).collect();
        let tiles: Vec<usize> = lies.iter().flatten().copied().collect();
        let rig = Rig::new(&card.device, &card.queue, 2, HEAPS, |slot| lies[slot]);
        let at = |tile: usize| (&rig.windows[tile / Rig::WINDOW_TILES], (tile % Rig::WINDOW_TILES * TILE) as u64);
        let word = |tile: usize, version: u32, i: usize| (i as u32).wrapping_mul(0x9e37_79b1) ^ (tile as u32 * 7919 + version * 104_729);
        let mut version: std::collections::HashMap<usize, u32> = tiles.iter().map(|&tile| (tile, 0)).collect();
        // Tiles sent: the copies, from upload memory of their own.
        let sends = |tiles: &[(usize, u32)]| -> Vec<Copy> {
            let from = card.upload(tiles.iter().flat_map(|&(tile, version)| (0..WORDS).map(move |i| word(tile, version, i))));
            let copy = |(i, &(tile, _)): (usize, &(usize, u32))| {
                let (window, offset) = at(tile);
                (from.clone(), (i * TILE) as u64, window.clone(), offset, TILE as u64, 0)
            };
            tiles.iter().enumerate().map(copy).collect()
        };
        // Reads of tiles, to be looked at once the card is done.
        let reader = |tiles: &[usize]| {
            let to = card.buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST, tiles.len() * TILE);
            let list = card.record(|list| {
                for (i, &tile) in tiles.iter().enumerate() {
                    let (window, offset) = at(tile);
                    // SAFETY: live buffers, the ranges in them.
                    unsafe { list.CopyBufferRegion(&to, (i * TILE) as u64, window, offset, TILE as u64) };
                }
            });
            (to, list)
        };
        let check = |read: &ID3D12Resource, tiles: &[(usize, u32)], why: &str| {
            let seen = card.read(read, tiles.len() * WORDS);
            for (i, &(tile, version)) in tiles.iter().enumerate() {
                let right = (0..WORDS).all(|k| seen[i * WORDS + k] == word(tile, version, k));
                assert!(right, "tile {tile} {why}");
            }
        };

        let begin = card.copier();
        let all: Vec<(usize, u32)> = tiles.iter().map(|&tile| (tile, 0)).collect();
        let copies = sends(&all);
        record_into(&begin, &copies, None, None).unwrap();
        card.send(begin.list.cast().unwrap());
        card.wait();
        drop(copies);
        // The planner's first minute, and the second it watches for.
        assert!(rig.due((1_000, 1), &[], || true, || true).is_none());
        assert!(rig.due((62_000, 2), &[], || true, || panic!("nothing is due yet")).is_none());
        // A submission not sent yet: nothing is looked at.
        let counts = rig.counts();
        assert!(rig.due((64_000, 3), &[], || false, || panic!("asked for a buffer")).is_none());
        assert_eq!((rig.said().0, rig.counts(), rig.closed().len()), (1, counts, 0));
        // No buffer: nothing is chosen.
        assert!(rig.due((64_000, 3), &[], || true, || Between::take().is_some()).is_none());
        assert_eq!((rig.said().1, rig.counts(), rig.closed().len()), (1, counts, 0));
        // A list did not record: all of it is as it was.
        let places: Vec<usize> = tiles.iter().map(|&tile| rig.place(tile)).collect();
        let moves = rig.due((65_000, 4), &[], || true, || true).expect("a move");
        assert_eq!((rig.counts().1, rig.closed().len()), (counts.1 - moves.tiles().len(), 1));
        moves.undone();
        assert_eq!((rig.said().2, rig.counts(), rig.said().3), (1, counts, 0));
        assert_eq!(places, tiles.iter().map(|&tile| rig.place(tile)).collect::<Vec<_>>());
        assert!(rig.due((66_000, 5), &[], || true, || panic!("so soon")).is_none());

        fill_betweens(|| Some(card.buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON, crate::arena::mirror::MOVE_BYTES as usize)));
        assert_eq!(BETWEEN.lock().unwrap().free.len(), BETWEENS);
        let other = [0; 2].map(|_| card.buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON, 1 << 20));
        // (What the card reads is kept until it is done.)
        let (mut kept, mut uploads, mut lists, mut looked, mut moved, mut met) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0, 0);
        for step in 0..60u64 {
            let mut sent: Vec<usize> = (0..24).map(|_| tiles[roll(tiles.len())]).collect();
            sent.sort_unstable();
            sent.dedup();
            let new: Vec<(usize, u32)> = sent
                .iter()
                .map(|&tile| {
                    let version = version.get_mut(&tile).unwrap();
                    *version += 1;
                    (tile, *version)
                })
                .collect();
            let closed = rig.closed();
            met += sent.iter().filter(|&&tile| closed.contains(&(rig.place(tile) / Rig::HEAP_TILES))).count();
            let mut between = None;
            let moves = rig.due((71_000 + 100 * step, 6 + step), &sent, || true, || {
                between = Between::take();
                between.is_some()
            });
            let mut look: Vec<usize> = sent.iter().copied().take(6).collect();
            let list = card.copier();
            let copies = sends(&new);
            match moves {
                Some(moves) => {
                    let between = between.expect("only with a buffer");
                    let of = moves.tiles();
                    assert!(of.iter().all(|(tile, _)| !sent.contains(tile)), "a tile sent with it");
                    look.extend(of.iter().map(|t| t.0).step_by(5));
                    moved += of.len();
                    let out = card.record(|list| copy_out(list, &between.0, &moves.pieces));
                    record_into(&list, &copies, None, Some((&between.0, &moves.pieces))).unwrap();
                    let (behind, calls) = Moving { moves, out, between }.go_on(&card.device, &card.queue);
                    assert!(calls <= 6, "{calls} mapping calls");
                    kept.push(behind);
                    // SAFETY: live buffers of one size, in the common state.
                    card.send(card.record(|list| unsafe { list.CopyResource(&other[0], &other[1]) }));
                }
                None => record_into(&list, &copies, None, None).unwrap(),
            }
            card.send(list.list.cast().unwrap());
            lists.push(list);
            uploads.push(copies);
            let (read, list) = reader(&look);
            card.send(list);
            looked.push((read, look.iter().map(|&tile| (tile, version[&tile])).collect::<Vec<_>>()));
            if step % 4 == 3 {
                card.wait();
                kept.clear();
                uploads.clear();
                for (read, tiles) in looked.drain(..) {
                    check(&read, &tiles, "right after a step");
                }
            }
        }
        card.wait();
        kept.clear();
        let (_, _, empty, held) = rig.counts();
        assert!(moved > 100 && empty >= 3, "{moved} tiles moved, {empty} heaps empty");
        assert_eq!((held, rig.said().3), (tiles.len() as u64, empty as u64));
        assert!(rig.closed().is_empty());
        assert!(met > 0, "no send met a heap being emptied");

        // Other bytes all over the emptied heaps: nothing of the mirror is there.
        let used: std::collections::HashSet<usize> = tiles.iter().map(|&tile| rig.place(tile) / Rig::HEAP_TILES).collect();
        let bytes = Rig::HEAP_TILES * TILE;
        let junk = card.upload((0..bytes as u32 / 4).map(|i| !i));
        let mut over = Vec::new();
        for (n, heap) in rig.heaps.iter().enumerate().filter(|(n, _)| !used.contains(n)) {
            let buffer = card.placed(heap, bytes);
            // SAFETY: live buffers of so many bytes.
            card.send(card.record(|list| unsafe { list.CopyBufferRegion(&buffer, 0, &junk, 0, bytes as u64) }));
            over.push((n, buffer));
        }
        assert_eq!(over.len(), empty);
        card.wait();
        let (read, list) = reader(&tiles);
        card.send(list);
        card.wait();
        check(&read, &tiles.iter().map(|&tile| (tile, version[&tile])).collect::<Vec<_>>(), "at the end");
        no_betweens();
    }

    /// The buffers between are made once, as many as are wanted; after a refusal
    /// there is no try for a while.
    #[test]
    fn the_buffers_between_are_few_and_not_asked_for_again_at_once() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let Some(card) = Card::new() else {
            return;
        };
        no_betweens();
        let tries = std::cell::Cell::new(0);
        let make = |most: usize| {
            BETWEEN.lock().unwrap().making = true;
            fill_betweens(|| {
                tries.set(tries.get() + 1);
                (tries.get() <= most).then(|| card.buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON, 65_536))
            });
        };
        make(2);
        assert_eq!(tries.get(), 3, "refused once, and no more tries");
        {
            let betweens = BETWEEN.lock().unwrap();
            assert!(!betweens.making && betweens.made == 2 && betweens.next > now_ms() + BETWEEN_AGAIN_MS / 2);
        }
        // (It is too soon: no thread is started.)
        Between::make();
        assert!(!BETWEEN.lock().unwrap().making);
        BETWEEN.lock().unwrap().next = 0;
        make(99);
        let (one, two) = (Between::take().unwrap(), Between::take().unwrap());
        {
            let betweens = BETWEEN.lock().unwrap();
            assert_eq!((betweens.made, betweens.free.len()), (BETWEENS, BETWEENS - 2));
        }
        Between::make();
        assert!(!BETWEEN.lock().unwrap().making, "no more than those");
        drop((one, two));
        assert_eq!(BETWEEN.lock().unwrap().free.len(), BETWEENS);
        no_betweens();
    }
}
