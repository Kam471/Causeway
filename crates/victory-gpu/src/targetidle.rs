//! Render targets, depth and textures shaders write: how many MB the layer was not
//! asked for in a while (for the memory line; a shader that picks one by index does
//! not ask), and, with `VICTORY_IDLE_TARGETS_LOW=1` (off by default), which of those
//! that nothing uses Windows moves out of a full card first.
//!
//! **Why none is let go.** The content of a target is on the card alone: it can
//! not be made again from title memory. Letting one go is right only if the
//! title can no longer read what is in it, and what we see does not prove that:
//! - The title makes its 1,200 targets at the start and releases next to none
//!   (a run of 25 minutes: 1,210 made, 22 released). A copy on the card is made
//!   when one is first used, so a menu, the map or photo mode adds its own, for
//!   good.
//! - Every idle one is still shown by a descriptor slot (the census of that run:
//!   0 MB idle and held by no slot). A shader may read any slot by index, and
//!   the layer is not told.
//! - None had its title memory unmapped; those whose address another target
//!   took (93 MB at most) were in use in turn with it, and the sweep that takes
//!   such ones (`crate::resource`'s `reclaim_dead_render_targets`) has them.
//! - The title maps the same physical pages at several addresses
//!   (`crate::alias_rt`). Another target over the same pages being *used* does
//!   not say it was *written*, nor all of it, nor after the first one's last
//!   use; depth read as colour and history kept over frames look the same.
//!
//! **What is done instead.** Over its budget Windows moves some of our memory
//! into the PC's, and with equal priorities any of it: targets used every frame
//! too. With the switch, when the card's use is at 90 hundredths of its budget
//! or more, targets that nothing uses get a low residency priority; one that is
//! used again gets its usual one back. Nothing is let go, made smaller or drawn
//! differently: a low one that Windows moved out keeps its content and is read
//! over the bus until it is back.
//!
//! **What "nothing uses" means.** That the layer was not asked for the host copy
//! in 30 s says little: a shader that picks a texture by index, or reads it
//! through a table, does not ask (a sky table written once and read every frame
//! looks idle). So also:
//! - only the title texture holds the host copy (no list does), and nothing but
//!   descriptor slots holds the host texture;
//! - every slot that shows it is a title slot with a view shaders only read, no
//!   draw's table showed it in those 30 s, and no shader marked it
//!   (`VICTORY_SAMPLED_MARKS=1`, `crate::sampled`).
//!
//! What is not known counts as a use: a slot shaders write through (writes are not
//! marked), a list's own slot, no marks at all, or marks older than that.
//!
//! **Where.** On a thread of its own, once a second while the card is full or a
//! target is low ([`tick`] only hands it the work). The look at every slot of every
//! heap (tens of milliseconds) is made every 5 s; in between only the slots known to
//! show the low ones are looked at. So a low one is back 2 to 3 s after it is used
//! again (the marks come every 30 frames).
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::SyncSender;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{D3D12_RESIDENCY_PRIORITY_LOW, ID3D12Device, ID3D12Resource};

use crate::descriptor::{TargetSlot, TargetSlots};
use crate::resource::{Again, Target};

/// How long a target has not been used before it is idle.
const IDLE_MS: u64 = 30_000;
const IDLE_FRAMES: u64 = 60;
/// Hundredths of the budget from which idle ones get the low priority.
const FULL: u64 = 90;
/// The look at every slot is made this often (ms).
const WALK_MS: u64 = 5_000;
/// The host textures that get the low priority at one such look, at most (one
/// call into the system).
const MOST: usize = 64;

/// What to do with a target's priority.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    None,
    Lower,
    Back,
}

/// For one that is `low` now and `idle`, with the switch `on` and the card `full`.
fn change(on: bool, low: bool, idle: bool, full: bool) -> Change {
    match (low, idle && on) {
        (false, true) if full => Change::Lower,
        (true, false) => Change::Back,
        _ => Change::None,
    }
}

/// How many targets have a low priority now, and their bytes.
static LOW: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// [`LOW`], for the memory line.
pub(crate) fn low() -> [u64; 2] {
    LOW.each_ref().map(|l| l.load(Relaxed))
}

/// What a look is told: whether the switch is on (it can change while the title
/// runs, `VICTORY_AB`) and the card full.
#[derive(Clone, Copy)]
struct Job {
    on: bool,
    full: bool,
}

/// Whether there is something to look at: targets that may get the low priority,
/// or ones that have it.
fn needed(job: Job, low: u64) -> bool {
    job.on && job.full || low != 0
}

/// Once a second, on the submitting thread: a look on the thread for it.
pub(crate) fn tick() {
    let on = crate::asked_for!("VICTORY_IDLE_TARGETS_LOW");
    let job = Job { on, full: crate::cardbudget::used_percent() >= FULL };
    if !needed(job, LOW[0].load(Relaxed)) {
        return;
    }
    static THREAD: OnceLock<Option<SyncSender<Job>>> = OnceLock::new();
    let thread = THREAD.get_or_init(|| {
        let (send, take) = std::sync::mpsc::sync_channel::<Job>(1);
        let work = move || {
            let mut state = State::default();
            for job in take {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| state.look(job)));
                LOW[0].store(state.low.len() as u64, Relaxed);
                LOW[1].store(state.low.values().map(|l| l.bytes).sum(), Relaxed);
            }
        };
        std::thread::Builder::new().name("victory-idle-targets".into()).spawn(work).ok().map(|_| send)
    });
    // (One waits already: the next second's look.)
    if let Some(thread) = thread {
        let _ = thread.try_send(job);
    }
}

/// A target with a low priority.
struct Low {
    at: usize,
    bytes: u64,
    /// The slots that showed it at the last look at all of them.
    slots: Vec<TargetSlot>,
}

/// A target that is idle but for what its slots say.
struct Idle {
    at: usize,
    serial: u64,
    bytes: u64,
    /// Its host textures, and the references there were to each.
    raws: Vec<(usize, u32)>,
}

impl Idle {
    fn of(t: &Target) -> Idle {
        Idle { at: t.at, serial: t.serial, bytes: t.bytes, raws: t.raws() }
    }

    /// Its slots, if nothing but slots holds its host textures and none of them
    /// counts as a use; `shown`: the slots that show each host texture.
    fn unused(&self, shown: &mut HashMap<usize, TargetSlots>) -> Option<Vec<TargetSlot>> {
        let mut slots = Vec::new();
        for &(raw, references) in &self.raws {
            let of = shown.remove(&raw).unwrap_or_default();
            if of.read || references as usize != 1 + of.slots.len() {
                return None;
            }
            slots.extend(of.slots);
        }
        Some(slots)
    }
}

/// Whether a target is idle by what the layer knows itself: not asked for in a
/// while, and no list holds it.
fn idle(t: &Target) -> bool {
    t.used != 0 && crate::host::long_ago(t.used, IDLE_MS, IDLE_FRAMES) && t.alone()
}

/// Which of `found` (the bytes of each and how many host textures it is) get the low
/// priority at one look: the largest, [`MOST`] host textures at most.
fn chosen(found: &[(u64, usize)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..found.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(found[i].0));
    let mut left = MOST;
    order.retain(|&i| {
        let fits = found[i].1 <= left;
        left -= if fits { found[i].1 } else { 0 };
        fits
    });
    order
}

/// The thread's own.
#[derive(Default)]
struct State {
    /// The targets with a low priority, by their host copies' serials.
    low: HashMap<u64, Low>,
    /// When the next look at every slot is due (ms), and how many there were.
    walk_at: u64,
    walks: u64,
}

impl State {
    fn look(&mut self, job: Job) {
        let Some(host) = crate::host::host() else {
            return;
        };
        let began = std::time::Instant::now();
        let (frame, now) = (crate::frame::current(), crate::host::now_ms());
        // The frame [`IDLE_MS`] ago, once that is known.
        let cutoff = crate::resource::record_frame_ring(frame, now, IDLE_MS);
        let full = job.full;

        // The low ones, wherever their title memory went: by what the layer knows.
        let which: Vec<(usize, u64)> = self.low.iter().map(|(&serial, l)| (l.at, serial)).collect();
        let (mut back, mut gone, mut still) = (Vec::new(), Vec::new(), Vec::new());
        crate::resource::targets_again(&which, |(at, serial), again| match again {
            Again::Gone => gone.push(serial),
            Again::Busy => {}
            Again::Is(t) if change(job.on, true, idle(&t), full) == Change::Back => back.push((at, serial)),
            Again::Is(t) => still.push(Idle::of(&t)),
        });
        for serial in gone {
            self.low.remove(&serial);
        }
        // And by the slots known to show them.
        still.retain(|t| {
            let raws: Vec<usize> = t.raws.iter().map(|r| r.0).collect();
            let slots = self.low.get(&t.serial).map(|l| l.slots.as_slice()).unwrap_or_default();
            let read = crate::descriptor::target_slots_read(t.at, &raws, slots, frame, cutoff);
            if read {
                back.push((t.at, t.serial));
            }
            !read
        });

        // Every slot: new ones that show a low one, and which others are idle.
        let mut said = None;
        let mut lower = Vec::new();
        if let Some(cutoff) = cutoff
            && job.on
            && now >= self.walk_at
        {
            self.walk_at = now + WALK_MS;
            self.walks += 1;
            let mut candidates = Vec::new();
            if full {
                crate::resource::each_target(|t| {
                    // (Those in reserved memory have no priority of their own.)
                    if t.bytes != 0 && !self.low.contains_key(&t.serial) && idle(t) {
                        candidates.push(Idle::of(t));
                    }
                });
            }
            let raws = still.iter().chain(&candidates).flat_map(|t| t.raws.iter().map(move |r| (r.0, t.at))).collect();
            let mut shown = crate::descriptor::target_slots(&raws, frame, cutoff);
            for t in &still {
                match (t.unused(&mut shown), self.low.get_mut(&t.serial)) {
                    (Some(slots), Some(low)) => low.slots = slots,
                    _ => back.push((t.at, t.serial)),
                }
            }
            let mb = |found: &[(Idle, Vec<TargetSlot>)]| found.iter().map(|f| f.0.bytes).sum::<u64>() >> 20;
            let (asked, asked_mb) = (candidates.len(), candidates.iter().map(|t| t.bytes).sum::<u64>() >> 20);
            let found: Vec<(Idle, Vec<TargetSlot>)> =
                candidates.into_iter().filter_map(|t| t.unused(&mut shown).map(|slots| (t, slots))).collect();
            said = Some((asked, asked_mb, found.len(), mb(&found)));
            let sizes: Vec<(u64, usize)> = found.iter().map(|(t, _)| (t.bytes, t.raws.len())).collect();
            let mut found: Vec<Option<(Idle, Vec<TargetSlot>)>> = found.into_iter().map(Some).collect();
            lower = chosen(&sizes).into_iter().filter_map(|i| found[i].take()).collect();
        }

        let backs = self.give_back(&host.device, &back);
        let lowered = self.lower(&host.device, lower);
        if let Some((asked, asked_mb, unused, unused_mb)) = said
            && (backs + lowered != 0 || self.walks % 12 == 1)
        {
            tracing::info!(
                "idle targets (VICTORY_IDLE_TARGETS_LOW=1): {asked} more ({asked_mb} MB) the layer was not asked for in 30 s, of them {unused} ({unused_mb} \
                 MB) no slot or list uses (the others may be read); {lowered} got a low priority now, {backs} their usual one back; {} are low ({} MB); \
                 the look took {:.1} ms on its own thread",
                self.low.len(),
                self.low.values().map(|l| l.bytes).sum::<u64>() >> 20,
                began.elapsed().as_secs_f64() * 1e3
            );
        }
    }

    /// Their usual priority for `which` of the low ones; how many have it. (One
    /// another thread holds just now: at the next look.)
    fn give_back(&mut self, device: &ID3D12Device, which: &[(usize, u64)]) -> usize {
        let mut textures: Vec<ID3D12Resource> = Vec::new();
        let mut done = Vec::new();
        crate::resource::targets_again(which, |(_, serial), again| match again {
            Again::Busy => {}
            Again::Gone => done.push(serial),
            Again::Is(t) => {
                textures.extend(t.textures());
                done.push(serial);
            }
        });
        if !textures.is_empty() {
            crate::cardpool::set_priorities(device, &textures, crate::host::target_priority());
        }
        for serial in &done {
            self.low.remove(serial);
        }
        done.len()
    }

    /// The low priority for those of `found` that are idle still; how many have it.
    fn lower(&mut self, device: &ID3D12Device, found: Vec<(Idle, Vec<TargetSlot>)>) -> usize {
        let mut found: HashMap<u64, (Idle, Vec<TargetSlot>)> = found.into_iter().map(|f| (f.0.serial, f)).collect();
        let which: Vec<(usize, u64)> = found.values().map(|(t, _)| (t.at, t.serial)).collect();
        let mut textures: Vec<ID3D12Resource> = Vec::new();
        let mut now = Vec::new();
        crate::resource::targets_again(&which, |(at, serial), again| {
            if let Again::Is(t) = again
                && change(true, false, idle(&t), true) == Change::Lower
                && let Some((_, slots)) = found.remove(&serial)
            {
                textures.extend(t.textures());
                now.push((serial, Low { at, bytes: t.bytes, slots }));
            }
        });
        if textures.is_empty() {
            return 0;
        }
        if !crate::cardpool::set_priorities(device, &textures, D3D12_RESIDENCY_PRIORITY_LOW) {
            // (Some may have taken it.)
            crate::cardpool::set_priorities(device, &textures, crate::host::target_priority());
            return 0;
        }
        let n = now.len();
        self.low.extend(now);
        n
    }
}

/// How long ago a target was last asked for: under 10 s, 30 s, 2 min, longer.
pub(crate) const AGES: usize = 4;

/// The place of a target in those, of which `long_ago` says whether it is that
/// many ms ago.
fn age(long_ago: impl Fn(u64) -> bool) -> usize {
    [10_000, 30_000, 120_000].into_iter().take_while(|&ms| long_ago(ms)).count()
}

/// The targets now: their number and bytes (twins of depth textures too) by how
/// long ago the layer last asked for them (a shader that picks one by index does
/// not ask), the twins' bytes of them, and the largest not asked for in 30 s; and
/// the host textures of targets that were not looked at, and their bytes
/// ([`crate::resource::each_target`] passes over some).
pub(crate) struct Ages {
    pub(crate) count: [u64; AGES],
    pub(crate) bytes: [u64; AGES],
    pub(crate) twins: u64,
    pub(crate) largest: Vec<(u64, String)>,
    pub(crate) skipped: [u64; 2],
}

/// Of `alive` host textures and their bytes, those not among `seen`.
fn skipped(alive: [u64; 2], seen: [u64; 2]) -> [u64; 2] {
    [alive[0].saturating_sub(seen[0]), alive[1].saturating_sub(seen[1])]
}

pub(crate) fn ages() -> Ages {
    const LARGEST: usize = 8;
    let mut a = Ages { count: [0; AGES], bytes: [0; AGES], twins: 0, largest: Vec::new(), skipped: [0; 2] };
    let mut seen = [0; 2];
    crate::resource::each_target(|t| {
        seen[0] += t.count();
        seen[1] += t.bytes;
        let i = age(|ms| crate::host::long_ago(t.used, ms, 1));
        a.count[i] += 1;
        a.bytes[i] += t.bytes;
        a.twins += t.twin_bytes;
        if i >= 2 && t.bytes >= 4 << 20 && (a.largest.len() < LARGEST || a.largest.last().is_some_and(|l| l.0 < t.bytes)) {
            let at = a.largest.partition_point(|l| l.0 >= t.bytes);
            a.largest.insert(at, (t.bytes, t.shape()));
            a.largest.truncate(LARGEST);
        }
    });
    a.skipped = skipped(crate::resource::target_copies(), seen);
    a
}

/// Targets of [`BIG`] and more made since the last line, the world's first
/// frames apart: which scene or menu brings which.
static NEW: Mutex<Vec<String>> = Mutex::new(Vec::new());
const BIG: u64 = 4 << 20;

/// A target of `bytes` was made.
pub(crate) fn made(bytes: u64, shape: impl FnOnce() -> String) {
    if bytes < BIG || crate::frame::current() < 600 {
        return;
    }
    let mut new = NEW.lock().unwrap_or_else(|e| e.into_inner());
    if new.len() < 32 {
        new.push(shape());
    }
}

pub(crate) fn new_ones() -> Vec<String> {
    std::mem::take(&mut *NEW.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_idle_targets_of_a_full_card_get_the_low_priority() {
        assert_eq!(change(true, false, true, true), Change::Lower);
        assert_eq!(change(true, false, true, false), Change::None);
        assert_eq!(change(true, false, false, true), Change::None);
        // Used again: back, full or not. Idle still: it stays low.
        assert_eq!(change(true, true, false, true), Change::Back);
        assert_eq!(change(true, true, false, false), Change::Back);
        assert_eq!(change(true, true, true, true), Change::None);
        assert_eq!(change(true, true, true, false), Change::None);
        // Switched off: the low ones go back, idle or not, and none gets low.
        for (idle, full) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_eq!(change(false, true, idle, full), Change::Back);
            assert_eq!(change(false, false, idle, full), Change::None);
        }
    }

    #[test]
    fn a_look_is_made_while_the_card_is_full_or_a_target_is_low() {
        let of = |on, full| Job { on, full };
        assert!(needed(of(true, true), 0));
        assert!(!needed(of(true, false), 0));
        assert!(!needed(of(false, true), 0), "off, and none low: nothing at all");
        // Low ones are looked at with room too, and given back when switched off.
        assert!(needed(of(true, false), 1) && needed(of(false, true), 1) && needed(of(false, false), 1));
    }

    #[test]
    fn the_largest_get_the_low_priority_first_and_not_all_at_once() {
        assert!(chosen(&[]).is_empty());
        assert_eq!(chosen(&[(1, 1), (9, 3), (5, 1)]), [1, 2, 0]);
        let many: Vec<(u64, usize)> = (0..1_200).map(|i| (i, 1)).collect();
        let some = chosen(&many);
        assert_eq!((some.len(), some[0], some[MOST - 1]), (MOST, 1_199, 1_200 - MOST));
        // Twins count too.
        let depth = [(8, 3); 40];
        assert_eq!(chosen(&depth).len(), MOST / 3);
    }

    #[test]
    fn a_target_is_unused_only_if_slots_are_all_that_holds_it_and_none_was_read() {
        let t = |raws: &[(usize, u32)]| Idle { at: 1, serial: 1, bytes: 1, raws: raws.to_vec() };
        let shown = |read: bool| HashMap::from([(10, TargetSlots { slots: Vec::new(), read })]);
        // Held by nothing else, shown by no slot.
        assert!(t(&[(10, 1)]).unused(&mut HashMap::new()).is_some());
        assert!(t(&[(10, 1)]).unused(&mut shown(false)).is_some());
        // Something that is no slot holds it, or its twin.
        assert!(t(&[(10, 2)]).unused(&mut HashMap::new()).is_none());
        assert!(t(&[(10, 1), (11, 2)]).unused(&mut HashMap::new()).is_none());
        // A slot of it, or of its twin, was read or may have been.
        assert!(t(&[(10, 1)]).unused(&mut shown(true)).is_none());
        assert!(t(&[(9, 1), (10, 1)]).unused(&mut shown(true)).is_none());
    }

    #[test]
    fn targets_not_looked_at_are_counted() {
        assert_eq!(skipped([1_210, 900], [1_000, 700]), [210, 200]);
        assert_eq!(skipped([5, 5], [6, 7]), [0, 0], "made meanwhile");
    }

    #[test]
    fn a_targets_age_is_the_longest_time_it_was_not_asked_for() {
        let of = |idle: u64| age(|ms| idle >= ms);
        assert_eq!([0, 9_999, 10_000, 29_999, 30_000, 119_999, 120_000, 9_999_999].map(of), [0, 0, 1, 1, 2, 2, 3, 3]);
    }
}
