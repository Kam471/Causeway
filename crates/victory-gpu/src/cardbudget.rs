//! The card's memory against the budget Windows gives us.
//!
//! **The guard** (`VICTORY_BUDGET_GUARD=1`, off by default). Windows lowers our
//! budget when other programs take the card's memory, at any moment. Past it,
//! it moves some of our memory into the PC's and back, every frame. In the
//! player's session of 2026-12-03 the budget fell from 15.2 to 11.4 GB while
//! the world loaded, our use went on from 12.5 to 14.9 GB, and 29 fps became 7.
//! Most sizes of ours are worked out once, at the start; the arena's mirror and
//! the render targets never ask.
//!
//! The guard reads the budget and our use at every present and once a second
//! ([`look`]), and keeps a level ([`step`]):
//! - 0: room. Nothing changes.
//! - 1, [`over`]: the use is `VICTORY_BUDGET_GUARD_PERCENT` (97) of the budget
//!   or more. What costs nothing goes back: empty heaps of the mirror, its
//!   tiles under no placement (after 5 s, not 20), empty texture blocks but
//!   one, spare detile and ready-made buffers. No new card windows are made.
//! - 2, [`far_over`]: 8 hundredths more. Card windows that were made sticky go
//!   after 10 s idle, not 30. New data stays in the PC's memory ([`refuses`]):
//!   no new mirror heaps past the mirror's floor (unless the PC's own memory is
//!   low), and no card copies of title buffers.
//!
//! The mirror refuses only ranges that are new to it. A range that had mirror
//! memory once gets it again at every level: a descriptor slot may still show
//! it there, and slots are not made again (`crate::arena::mirror`'s `commit`).
//!
//! What was refused is not refused for good: back at level 0 the copies made
//! instead are let go, and the next use asks for the card again
//! (`crate::shadow`'s `let_go_kept_off`). Not those that shaders wrote, that a
//! descriptor slot shows or that a list holds.
//!
//! One level at a time, both ways: up after [`UP_MS`] over the next level's
//! line, so that one high reading changes nothing; down after [`DOWN_MS`] a few
//! hundredths under the line ([`LEAVE`]), so that it does not flap.
//!
//! No texture is made smaller and nothing in use is taken away, so the picture
//! is the same. The title's memory is not read here.
//!
//! **The memory line** ([`line`], every 5 s; `VICTORY_CARD_LINE=0`: not): the MB
//! of every kind we count, the budget, the use, what no counter names, and what
//! the guard gave back since the last line.
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{ID3D12Object, ID3D12Resource};
use windows::core::{GUID, HRESULT, IUnknown, Interface};

/// Whether the guard is asked for (`VICTORY_BUDGET_GUARD=1`).
fn on() -> bool {
    crate::asked_for!("VICTORY_BUDGET_GUARD")
}

/// The line of level 1, in hundredths of the budget
/// (`VICTORY_BUDGET_GUARD_PERCENT`, 80 to 120; 97).
fn percent() -> u64 {
    static PERCENT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *PERCENT.get_or_init(|| {
        let asked = std::env::var("VICTORY_BUDGET_GUARD_PERCENT").ok().and_then(|v| v.trim().parse::<u64>().ok());
        asked.unwrap_or(97).clamp(80, 120)
    })
}

/// Hundredths of the budget above the line from which level 1 and 2 begin, and
/// those (from the line) under which each is left.
const ENTER: [i64; 2] = [0, 8];
const LEAVE: [i64; 2] = [-4, 3];
/// How long the use stays over the next level's line before that level begins.
const UP_MS: u64 = 1_000;
/// How long the use stays under a level's leaving line before the level goes.
const DOWN_MS: u64 = 5_000;

/// The level, since when the use has been over the next level's line, and since
/// when under this level's leaving line.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Guard {
    level: u8,
    above: Option<u64>,
    below: Option<u64>,
}

/// The guard after a look at `now` (ms) with `used` of `budget` bytes in use
/// and the line at `percent` hundredths.
fn step(guard: Guard, percent: u64, budget: u64, used: u64, now: u64) -> Guard {
    if budget == 0 {
        return Guard::default();
    }
    // (`used` is at or over `percent + off` hundredths of the budget.)
    let reaches = |off: i64| i128::from(used) * 100 >= i128::from(budget) * i128::from(percent as i64 + off);
    if ENTER.get(usize::from(guard.level)).is_some_and(|&off| reaches(off)) {
        let since = guard.above.unwrap_or(now);
        if now.saturating_sub(since) < UP_MS {
            return Guard { above: Some(since), below: None, ..guard };
        }
        // (The next level up waits its own time.)
        return Guard { level: guard.level + 1, above: None, below: None };
    }
    let guard = Guard { above: None, ..guard };
    let Some(i) = usize::from(guard.level).checked_sub(1) else {
        return guard;
    };
    if reaches(LEAVE[i]) {
        return Guard { below: None, ..guard };
    }
    let since = guard.below.unwrap_or(now);
    if now.saturating_sub(since) < DOWN_MS {
        return Guard { below: Some(since), ..guard };
    }
    // (The next level down waits its own time.)
    Guard { level: guard.level - 1, above: None, below: None }
}

static GUARD: Mutex<Guard> = Mutex::new(Guard { level: 0, above: None, below: None });
static LEVEL: AtomicU8 = AtomicU8::new(0);
/// The use in hundredths of the budget at the last look (0: not known), kept
/// with the guard off too.
static USED_PERCENT: AtomicU64 = AtomicU64::new(0);

/// The card's use in hundredths of its budget, as last read (once a second at
/// least); 0 if it is not known.
#[inline]
pub(crate) fn used_percent() -> u64 {
    USED_PERCENT.load(Relaxed)
}

/// Whether the card is over the guard's line (level 1 or 2).
#[inline]
pub(crate) fn over() -> bool {
    LEVEL.load(Relaxed) >= 1 && on()
}

/// Whether the card is far over it (level 2).
#[inline]
pub(crate) fn far_over() -> bool {
    LEVEL.load(Relaxed) >= 2 && on()
}

/// Whether the guard keeps new data off the card now: new heaps of the arena's
/// mirror and card copies of title buffers. (Only far over the line: what is
/// refused has its place in the PC's memory for a while.)
#[inline]
pub(crate) fn refuses() -> bool {
    far_over()
}

/// At a present: the guard's look, with it on.
pub(crate) fn frame() {
    if on() {
        look(crate::host::host().and_then(|h| h.video_memory()));
    }
}

/// The guard's look at the budget and the use (`memory` as
/// `Host::video_memory` gives it). On a step up, what only lies ready is let go
/// once; the rest follows [`over`] and [`far_over`] at its own pace.
pub(crate) fn look(memory: Option<[u64; 4]>) {
    let Some([budget, used, ..]) = memory else {
        return;
    };
    USED_PERCENT.store(used.saturating_mul(100).checked_div(budget).unwrap_or(0), Relaxed);
    crate::hang::memory_looked(used, budget);
    if !on() {
        return;
    }
    let (was, now) = {
        // (A look beside another one's is not needed.)
        let Ok(mut guard) = GUARD.try_lock() else {
            return;
        };
        let was = guard.level;
        *guard = step(*guard, percent(), budget, used, crate::host::now_ms());
        LEVEL.store(guard.level, Relaxed);
        (was, guard.level)
    };
    if was == now {
        return;
    }
    tracing::info!(
        "budget guard (VICTORY_BUDGET_GUARD=1): level {was} to {now}, {} MB of the card's memory in use of a budget of {} MB (the line is {} %)",
        used >> 20,
        budget >> 20,
        percent()
    );
    if now > was {
        // Nothing holds these; they are made again at need.
        crate::texture::trim_spare_linear();
        gave(Gave::Ready, crate::ahead::trim_card());
    }
}

/// What the guard has given back.
#[derive(Clone, Copy)]
pub(crate) enum Gave {
    /// Heaps of the arena's mirror that held nothing (with the guard off too).
    MirrorHeaps,
    /// Ready-made buffers of 64 KiB.
    Ready,
    /// Card windows let go sooner than without the guard.
    Windows,
}

// (Not the mirror's tiles: a tile released frees no memory, its heap does when it goes.)
const GAVE_NAMES: [&str; 3] = ["empty mirror heaps", "ready-made buffers", "idle card windows before their time"];
/// Bytes of each since the last line.
static GAVE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// Windows the guard kept off the card since the last line, and their bytes.
static WINDOWS_REFUSED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(crate) fn gave(what: Gave, bytes: u64) {
    if bytes != 0 {
        GAVE[what as usize].fetch_add(bytes, Relaxed);
    }
}

/// A window of `bytes` was kept off the card by the guard.
pub(crate) fn window_refused(bytes: u64) {
    WINDOWS_REFUSED[0].fetch_add(1, Relaxed);
    WINDOWS_REFUSED[1].fetch_add(bytes, Relaxed);
}

/// Bytes alive of buffers in the card's memory that the host made for itself
/// ([`alive`]).
static BUFFERS: AtomicU64 = AtomicU64::new(0);

/// `resource`, a buffer of `bytes` in the card's memory, was made: counted in
/// the memory line until its last reference goes (an object of ours it holds
/// says so, as with `crate::pool`'s pieces). Nothing without the line.
pub(crate) fn alive(resource: &ID3D12Resource, bytes: u64) {
    if !line_on() {
        return;
    }
    const KEY: GUID = GUID::from_u128(0x2b1c8d52_74a0_4c8e_9f0d_6a31c95e07d4);
    if let Ok(object) = resource.cast::<ID3D12Object>() {
        watch(&object, &KEY, bytes.next_multiple_of(64 << 10), &BUFFERS);
    }
}

/// `bytes` are counted in `to` until the last reference to `object` goes (its
/// private data `key` is an object of ours).
pub(crate) fn watch(object: &ID3D12Object, key: &GUID, bytes: u64, to: &'static AtomicU64) {
    let counted = Box::into_raw(Box::new(Counted { methods: &COUNTED.0, references: AtomicU32::new(1), bytes, to }));
    to.fetch_add(bytes, Relaxed);
    // SAFETY: a COM object of ours with one reference, which this takes and
    // drops at the end (the count falls then if `object` did not take its own).
    unsafe {
        let ours = IUnknown::from_raw(counted.cast());
        let _ = object.SetPrivateDataInterface(key, &ours);
    }
}

#[repr(C)]
struct Counted {
    methods: &'static [*const (); 3],
    references: AtomicU32,
    bytes: u64,
    /// Where they are counted.
    to: &'static AtomicU64,
}

struct Methods([*const (); 3]);
// SAFETY: function addresses only.
unsafe impl Sync for Methods {}

static COUNTED: Methods = Methods([query as *const (), add_ref as *const (), release as *const ()]);

unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    const E_NOINTERFACE: HRESULT = HRESULT(0x8000_4002_u32 as i32);
    const E_POINTER: HRESULT = HRESULT(0x8000_4003_u32 as i32);
    // SAFETY: COM's arguments.
    unsafe {
        if out.is_null() {
            return E_POINTER;
        }
        if iid.as_ref().is_some_and(|iid| *iid == IUnknown::IID) {
            add_ref(this);
            *out = this;
            return HRESULT(0);
        }
        *out = std::ptr::null_mut();
    }
    E_NOINTERFACE
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: one of ours, alive while a reference to it is.
    unsafe { (*this.cast::<Counted>()).references.fetch_add(1, Relaxed) + 1 }
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: as above; the last reference frees the box it was made as.
    unsafe {
        let left = (*this.cast::<Counted>()).references.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            let gone = Box::from_raw(this.cast::<Counted>());
            gone.to.fetch_sub(gone.bytes, Relaxed);
        }
        left
    }
}

/// `used` less the sum of `kinds` (what no counter names), and by how much the
/// kinds are more than that (a kind counted twice, or memory not counted as
/// the card's): one of the two is 0.
fn unnamed(used: u64, kinds: &[u64]) -> (u64, u64) {
    let named: u64 = kinds.iter().sum();
    (used.saturating_sub(named), named.saturating_sub(used))
}

/// Whether the memory line is said (`VICTORY_CARD_LINE=0`: not).
fn line_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CARD_LINE").is_none_or(|v| v != "0"))
}

/// `VICTORY_BALLAST_MB=N`, for tests only: that much of the card's memory is
/// taken and kept for the run, unused. With the monitor off Windows makes our
/// swap chain's buffers a third of the size they have while HDR is on, so a
/// test at night has 2 to 4 GB less in use than a session of the player's.
fn ballast() {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_HEAP_DESC, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, ID3D12Heap,
    };
    static KEPT: std::sync::OnceLock<Vec<ID3D12Heap>> = std::sync::OnceLock::new();
    let Some(host) = crate::host::host() else {
        return;
    };
    KEPT.get_or_init(|| {
        let asked = std::env::var("VICTORY_BALLAST_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
        let mut heaps = Vec::new();
        for _ in 0..asked / 256 {
            let desc = D3D12_HEAP_DESC {
                SizeInBytes: 256 << 20,
                Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                Alignment: 0,
                Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
            };
            let mut heap: Option<ID3D12Heap> = None;
            // SAFETY: a valid description; the out pointer is ours.
            if unsafe { host.device.CreateHeap(&desc, &mut heap) }.is_ok() {
                heaps.extend(heap);
            }
        }
        if asked > 0 {
            tracing::warn!("a test's ballast (VICTORY_BALLAST_MB): {} MB of the card's memory taken", heaps.len() * 256);
        }
        heaps
    });
}

/// The memory line (the caller's once a second; said every 5 s).
pub(crate) fn line(memory: Option<[u64; 4]>) {
    ballast();
    if !line_on() {
        return;
    }
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    if now < LAST.load(Relaxed) + 5_000 {
        return;
    }
    LAST.store(now, Relaxed);
    let Some([budget, used, ..]) = memory else {
        return;
    };
    let textures = crate::resource::card_textures();
    let room = crate::pool::texture_room();
    let targets = crate::resource::card_targets();
    let [arena, arena_free, arena_empty, let_go, pool] = crate::arena::mirror::card_bytes();
    let compaction = crate::arena::mirror::compaction_on_card();
    // The buffers of our own: all of them, and which.
    let [copies, befores, windows, mapped, arenas] = crate::shadow::card_kinds();
    let buffers = BUFFERS.load(Relaxed);
    let (scratch, ready) = (crate::host::scratch_spare_bytes(), crate::ahead::card_bytes());
    let other = buffers.saturating_sub(copies + befores + windows + mapped + arenas + scratch + ready);
    // (The swap chain's by its size: what it takes over that has no name yet.)
    let [chain_buffers, chain, chain_rose] = crate::host::swap_chain_memory();
    let kinds = [textures, room, targets, arena, pool, buffers, chain];
    let (not_named, too_many) = unnamed(used, &kinds);
    let mb = |bytes: u64| bytes >> 20;
    let ages = crate::targetidle::ages();
    let gave: Vec<String> = GAVE_NAMES
        .iter()
        .zip(&GAVE)
        .filter_map(|(name, n)| Some(n.swap(0, Relaxed)).filter(|&n| n != 0).map(|n| format!("{name} {:.1} MB", n as f64 / f64::from(1 << 20))))
        .collect();
    let refused = [0, 1].map(|i| WINDOWS_REFUSED[i].swap(0, Relaxed));
    tracing::info!(
        "card memory by kind: {} MB in use of a budget of {} MB ({} % of it{}); textures the title fills {} MB, free room in their blocks {} MB, \
         render targets, depth and other textures shaders write {} MB, the arena mirror's heaps {} MB ({} MB of them free tiles, {arena_empty} heaps \
         empty, {let_go} given back since the start{compaction}), the pool mirror's heaps {} MB, buffers {} MB (copies of title buffers {} MB, their hashes {} MB, \
         card windows {} MB, windows the CPU maps {} MB, by-address arenas {} MB, spare scratch {} MB, ready-made {} MB, others {} MB), the swap \
         chain's {chain_buffers} buffers by their size {} MB (the use rose by {} MB while it was made, frame generation's first part with it), no \
         counter names {} MB{} (DLSS and frame generation{}, pipelines, descriptor heaps, the driver, overlays; VICTORY_CARD_COUNT=1 says who asked \
         for it); given back since the last line: [{}]; windows the guard kept in the PC's memory since: {} ({} MB)",
        mb(used),
        mb(budget),
        used * 100 / budget.max(1),
        if on() { format!(", guard level {}", LEVEL.load(Relaxed)) } else { ", guard off".into() },
        mb(textures),
        mb(room),
        mb(targets),
        mb(arena),
        mb(arena_free),
        mb(pool),
        mb(buffers),
        mb(copies),
        mb(befores),
        mb(windows),
        mb(mapped),
        mb(arenas),
        mb(scratch),
        mb(ready),
        mb(other),
        mb(chain),
        mb(chain_rose),
        mb(not_named),
        if too_many == 0 { String::new() } else { format!(" ({} MB counted more than is in use)", mb(too_many)) },
        match crate::streamline::framegen_estimate() {
            0 => String::new(),
            bytes => format!(" ({} MB as it says itself)", mb(bytes)),
        },
        gave.join(", "),
        refused[0],
        mb(refused[1]),
    );
    let largest: Vec<String> = ages.largest.iter().map(|l| l.1.clone()).collect();
    tracing::info!(
        "render targets, depth and textures shaders write, by when the layer last asked for them (a shader that picks one by index does not ask, so \
         one not asked for may be read every frame): in the last 10 s {} ({} MB), 10 to 30 s ago {} ({} MB), 30 s to \
         2 min ago {} ({} MB), longer ago {} ({} MB); not looked at {} host textures ({} MB: a newer target has their address, a thread or a list \
         holds them); {} MB of those looked at are the twins of depth textures; the largest of those not asked for in 30 s: \
         [{}]; {} of them ({} MB) have a low priority (VICTORY_IDLE_TARGETS_LOW); of 4 MB and more made since the last line: [{}]",
        ages.count[0],
        mb(ages.bytes[0]),
        ages.count[1],
        mb(ages.bytes[1]),
        ages.count[2],
        mb(ages.bytes[2]),
        ages.count[3],
        mb(ages.bytes[3]),
        ages.skipped[0],
        mb(ages.skipped[1]),
        mb(ages.twins),
        largest.join("; "),
        crate::targetidle::low()[0],
        mb(crate::targetidle::low()[1]),
        crate::targetidle::new_ones().join("; "),
    );
    crate::cardcount::line(used);
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;
    const BUDGET: u64 = 10_000 * MB;

    fn at(hundredths: u64) -> u64 {
        BUDGET / 100 * hundredths
    }

    fn run(guard: Guard, uses: &[(u64, u64)]) -> Guard {
        uses.iter().fold(guard, |g, &(now, hundredths)| step(g, 97, BUDGET, at(hundredths), now))
    }

    /// The guard after `hundredths` of the budget from 0 to `ms`, looked at 20 times a second.
    fn held(guard: Guard, ms: u64, hundredths: u64) -> Guard {
        (0..=ms / 50).fold(guard, |g, i| step(g, 97, BUDGET, at(hundredths), i * 50))
    }

    #[test]
    fn the_guard_goes_up_after_a_second_over_the_line() {
        let none = Guard::default();
        assert_eq!(held(none, 60_000, 96), none);
        assert_eq!(step(none, 97, BUDGET, at(97) - 1, 0), none);
        // One high reading, however high, changes no level.
        assert_eq!(step(none, 97, BUDGET, at(130), 0), Guard { level: 0, above: Some(0), below: None });
        assert_eq!(held(none, 950, 97).level, 0);
        assert_eq!(held(none, 1_000, 97).level, 1);
        // One level at a time, each after its own second.
        assert_eq!(held(none, 1_000, 130).level, 1);
        assert_eq!(held(none, 2_000, 130).level, 1);
        assert_eq!(held(none, 2_050, 130).level, 2);
        assert_eq!(held(none, 60_000, 130).level, 2);
        // Between the lines it stays at the first.
        assert_eq!(held(none, 60_000, 104).level, 1);
        assert_eq!(held(none, 60_000, 105).level, 2);
        // Under the line for one look: the second begins anew.
        let g = run(none, &[(0, 99), (900, 99), (950, 96), (1_000, 99), (1_900, 99)]);
        assert_eq!(g, Guard { level: 0, above: Some(1_000), below: None });
        assert_eq!(run(g, &[(2_000, 99)]).level, 1);
        assert_eq!(step(Guard { level: 2, above: None, below: Some(3) }, 97, 0, 5, 0), none, "no budget known");
    }

    /// The player's session of 2026-12-03.
    #[test]
    fn the_guard_in_the_players_session() {
        let over = |budget: u64, used: u64| {
            let look = |g: Guard, i: u64| step(g, 97, budget * MB, used * MB, i * 50);
            (0..200).fold(Guard::default(), look).level
        };
        assert_eq!(over(15_227, 12_490), 0, "room");
        assert_eq!(over(11_560, 12_034), 1, "the same use of a smaller budget");
        assert_eq!(over(11_380, 14_950), 2);
    }

    #[test]
    fn the_guard_goes_down_slowly_and_a_level_at_a_time() {
        let far = held(Guard::default(), 3_000, 110);
        assert_eq!(far, Guard { level: 2, above: None, below: None });
        // Under 105 but not under 100: it stays.
        assert_eq!(run(far, &[(10_000, 101), (60_000, 100)]).level, 2);
        // Under 100 for 5 s: one level.
        assert_eq!(run(far, &[(10_000, 98), (14_999, 98)]).level, 2);
        assert_eq!(run(far, &[(10_000, 98), (15_000, 98)]).level, 1);
        // Far under both lines: the second level waits its own 5 s.
        let over = run(far, &[(10_000, 50), (15_000, 50)]);
        assert_eq!(over, Guard { level: 1, above: None, below: None });
        assert_eq!(run(over, &[(15_010, 50), (20_000, 50)]).level, 1);
        assert_eq!(run(over, &[(15_010, 50), (20_010, 50)]), Guard::default());
        // 93 to 97 leaves it as it is, whichever it is.
        assert_eq!(run(over, &[(17_000, 94), (90_000, 93)]).level, 1);
        assert_eq!(run(Guard::default(), &[(7_000, 96), (90_000, 93)]).level, 0);
    }

    #[test]
    fn a_moment_over_the_leaving_line_begins_the_wait_anew() {
        let over = held(Guard::default(), 1_000, 98);
        let g = run(over, &[(2_000, 90), (4_000, 95), (5_000, 90), (9_000, 90)]);
        assert_eq!(g, Guard { level: 1, above: None, below: Some(5_000) });
        assert_eq!(run(g, &[(10_000, 90)]).level, 0);
        // High again in the middle of a wait: that wait is over, the other begins.
        let high = run(g, &[(9_500, 120)]);
        assert_eq!(high, Guard { level: 1, above: Some(9_500), below: None });
        assert_eq!(run(high, &[(10_500, 120)]).level, 2);
    }

    /// A use that moves around the line changes the level once, not each time.
    #[test]
    fn it_does_not_flap_around_the_line() {
        let count = |uses: &dyn Fn(u64) -> u64| {
            let (mut guard, mut changes) = (Guard::default(), 0);
            for i in 0..600u64 {
                let next = step(guard, 97, BUDGET, at(uses(i)), i * 33);
                changes += u32::from(next.level != guard.level);
                guard = next;
            }
            (guard.level, changes)
        };
        // Over the line for 2 s, then around it, never 4 under it.
        assert_eq!(count(&|i| if i < 60 { 98 } else { 94 + i % 5 }), (1, 1));
        // Around it from the start: it is never over it for a second.
        assert_eq!(count(&|i| 95 + i % 4), (0, 0));
    }

    #[test]
    fn what_no_counter_names_is_the_rest() {
        assert_eq!(unnamed(100, &[10, 20, 30]), (40, 0));
        assert_eq!(unnamed(50, &[10, 20, 30]), (0, 10));
        assert_eq!(unnamed(60, &[10, 20, 30]), (0, 0));
    }
}
