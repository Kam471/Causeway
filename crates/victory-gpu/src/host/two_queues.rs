//! Where each host submission would go if the title's compute queues had a
//! host queue of their own, and what it would have to wait for there
//! (`VICTORY_ASYNC_QUEUE=plan`). Only a plan: with `plan` everything still
//! runs on the one direct queue, as before; the frame line says how the plan
//! came out. The queue itself is [`super::second_queue`], which is told here
//! what a submission has to wait for ([`place`]).
//!
//! The plan is for a queue that does more than that one: whole submissions on
//! the compute queue, sends and preludes with them, behind only what they
//! share. The counts say what would stand in the way of it.
//!
//! What the plan keeps between the queues ([`Plan::place`]), each as a wait of
//! one queue for a value the other signals behind a submission (a wait for a
//! value the queue waits behind already is left out, and so is one for a
//! submission that has finished):
//!
//! - copies in the card's memory: the sends of title bytes and the compares
//!   behind the lists are numbered in the order they are sent (`relay`'s
//!   merge leaves out bytes sent after a compare's number, and each compare
//!   flags what changed since the one before it); so a submission with them
//!   waits for the last one of the other queue that had them;
//! - the mirrors (`crate::arena::mirror`): two sends of the same bytes the
//!   wrong way round would leave the older ones there for good; so a
//!   submission with lists for them waits for the other queue's last one;
//! - steps done on the card behind the flights (`card_steps`): they read what
//!   every submission sent before wrote, so they wait for the other queue's
//!   last submission;
//! - textures: their states are moved for a whole texture, in the order of
//!   the submissions, and only one queue may write a resource at a time; a
//!   submission that names a texture the other queue's last one named waits
//!   for that one;
//! - a wait for a memory value passed because a flight in the air will write
//!   it (`late_met_known`): behind that flight, if it is on the other queue;
//! - tile mappings made while a submission is prepared (they go to its
//!   queue): behind the other queue's last submission;
//! - a texture the title's compute queue names that is in a drawing state
//!   now and has to leave it: its state is moved by a list on the direct
//!   queue first, and the compute queue waits for that (one in both read
//!   states that is read as it is needs nothing; the plan counted those as
//!   moves too at first);
//! - submissions of ours (the present's copy): behind everything.
//!
//! What it does not keep: the title's own waits for fences and for memory
//! values that are in memory already need nothing, because what they wait
//! for has landed before the waiting part is sent at all (`crate::queue`'s
//! line). Two queues writing different bytes of one buffer (the title's heap
//! is one host copy) at the same time is outside D3D12's rules ("only one
//! queue can write to a resource at a time"), as it is on the console's
//! side; the plan does not order that.
//!
//! What it would be worth is worked out from the card's own times ([`Sim`]):
//! the lists of each submission are timed as in every run
//! (`crate::cardmeter`), and the submissions are laid out again on two
//! queues, each for the time it took on the one, under several sets of
//! waits, and as [`super::second_queue`] runs them. That is a ceiling: the
//! two queues are taken not to slow each other, and the card always to have
//! enough queued.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_BARRIER_TYPE_TRANSITION, ID3D12GraphicsCommandList,
};
use windows::core::Interface;

use super::second_queue::order::{COMPUTE_STATES, Comes, Gate, PIXEL_READ, WRITTEN};
use super::second_queue::{self, Engine, Joins, Mode};

pub(crate) use super::second_queue::COMPUTE;

/// What a submission of the title's compute queue holds that a compute list
/// cannot hold, as the layer records it now (bits of [`Ask::holds`]).
/// A texture read in both read states (0x40 | 0x80): on a compute list it
/// would be the first alone. Counted; the plan takes it as done.
pub(crate) const READ: u8 = 1;
/// A list begins or ends with a texture in a drawing state (render target,
/// depth, resolve, index, the pixel shader's read, ...) other than that read.
/// The submission stays on the direct queue.
pub(crate) const STATE: u8 = 2;
/// A depth texture with a colour twin: copied through a drawn pass. The
/// submission stays on the direct queue.
pub(crate) const TWINS: u8 = 4;
/// A texture it names is in a drawing state now and has to leave it: the move
/// is made on the direct queue first ([`Why::Handoff`]).
pub(crate) const NOW: u8 = 8;
/// A texture it names is in a drawing state now (both read states) and is
/// taken as it is: nothing to move.
pub(crate) const STILL: u8 = 16;

/// What [`READ`] and [`STATE`] say of a texture a list begins with `first`
/// and ends with `last`.
pub(crate) fn holds_of(first: u32, last: u32) -> u8 {
    let drawing = (first | last) & !COMPUTE_STATES;
    if drawing == 0 {
        0
    } else if drawing == PIXEL_READ {
        READ
    } else {
        STATE
    }
}

/// What [`NOW`] and [`STILL`] say of a texture in state `real` that a list
/// begins with `first`.
pub(crate) fn now_of(real: u32, first: u32) -> u8 {
    if real & !COMPUTE_STATES == 0 {
        0
    } else if real == first {
        STILL
    } else {
        NOW
    }
}

/// Why a submission waits for the other queue.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Why {
    Card = 0,
    Steps,
    Texture,
    Value,
    Tiles,
    Handoff,
    Ours,
    Mirror,
}
const WHYS: usize = 8;

/// What a submission comes behind on the other queue, for [`Sim`]: the kinds
/// of [`Why`], and narrower forms of some.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Need {
    Card = 0,
    /// As `Card`, but only the last one with one of the same copies.
    Copy,
    Mirror,
    Steps,
    Tiles,
    Texture,
    /// As `Texture`, but not for one that both only read as it is.
    Moved,
    Handoff,
    Ours,
    /// For one of the compute queue's: everything the direct queue was given
    /// (as it is while its preludes and sends are lists of the direct queue).
    Behind,
    /// The title's own waits, for fences and memory values.
    Title,
}
const NEEDS: usize = Need::Title as usize;

impl Need {
    const fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

/// What is known of a submission when it is sent.
pub(crate) struct Ask<'a> {
    /// Its number among the submissions started.
    pub(crate) number: u64,
    /// The list type of the title queue it was given to (`None`: ours).
    pub(crate) title: Option<u32>,
    /// [`READ`], [`STATE`], [`TWINS`], [`NOW`].
    pub(crate) holds: u8,
    /// It has sends to copies in the card's memory or a compare behind it.
    pub(crate) card: bool,
    /// Steps of it are done on the card behind the flights.
    pub(crate) steps: bool,
    /// Tiles were mapped while it was prepared.
    pub(crate) tiles: bool,
    /// It has lists for the mirrors.
    pub(crate) mirror: bool,
    /// The copies in the card's memory it sends to or compares.
    pub(crate) copies: &'a [usize],
    /// The host textures its lists name.
    pub(crate) textures: &'a [usize],
    /// Those of them it writes or moves to another state, sorted.
    pub(crate) moved: &'a [usize],
    /// The number of the submission whose bottom-of-pipe write met a wait
    /// it passed (0: none).
    pub(crate) after: u64,
}

/// Where a submission would go: the queue, the value signalled behind it
/// there, and the wait put before it, if one is needed (the other queue's
/// value, and why).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Placed {
    pub(crate) engine: Engine,
    pub(crate) value: u64,
    pub(crate) wait: Option<(u64, Why)>,
    /// By [`Need`]: the other queue's last submission it comes behind (0:
    /// none), finished or not.
    pub(crate) needs: [u64; NEEDS],
}

/// A submission as the plan remembers it: number, queue, value.
type Sent = (u64, Engine, u64);

/// How many submissions are remembered for the waits for memory values
/// (a frame has about thirty).
const REMEMBERED: usize = 4096;

/// The two queues' order ([`Plan::place`]).
#[derive(Default)]
pub(crate) struct Plan {
    /// The value signalled behind the last submission on each queue.
    sent: [u64; 2],
    /// The other queue's value each queue waits behind already.
    waited: [u64; 2],
    /// Each queue's last submission, and its last with copies in the
    /// card's memory.
    last: [Option<Sent>; 2],
    card: [Option<Sent>; 2],
    mirror: [Option<Sent>; 2],
    /// Each queue's last submission, by number (the moves of states made
    /// first have none).
    numbers: [u64; 2],
    /// By copy in the card's memory: each queue's last submission with it.
    copies: HashMap<usize, [u64; 2]>,
    /// By texture, each queue's last submission that named it, and its last
    /// that wrote or moved it.
    uses: HashMap<usize, [[u64; 2]; 2]>,
    /// The last submission that named each texture.
    textures: HashMap<usize, Sent>,
    /// The submissions lately, in order.
    recent: VecDeque<Sent>,
}

impl Plan {
    /// Places the submission `ask` sent now; `finished`: the submissions up to
    /// this number have finished (nothing waits for them).
    pub(crate) fn place(&mut self, ask: &Ask, finished: u64) -> Placed {
        let engine = match ask.title {
            Some(COMPUTE) if ask.holds & (STATE | TWINS) == 0 => Engine::Compute,
            _ => Engine::Direct,
        };
        let (q, o) = (engine as usize, 1 - engine as usize);
        let needs = self.needs(ask, engine);
        // What it has to come behind, on the other queue: the highest value.
        let mut need: Option<(u64, Why)> = None;
        let mut behind = |dep: Option<Sent>, why: Why| {
            if let Some((number, on, value)) = dep
                && on != engine
                && number > finished
                && need.is_none_or(|(v, _)| value > v)
            {
                need = Some((value, why));
            }
        };
        if ask.title.is_none() {
            behind(self.last[o], Why::Ours);
        }
        if ask.steps {
            behind(self.last[o], Why::Steps);
        }
        if ask.tiles {
            behind(self.last[o], Why::Tiles);
        }
        if ask.card {
            behind(self.card[o], Why::Card);
        }
        if ask.mirror {
            behind(self.mirror[o], Why::Mirror);
        }
        for t in ask.textures {
            behind(self.textures.get(t).copied(), Why::Texture);
        }
        if ask.after > finished {
            let at = self.recent.partition_point(|s| s.0 < ask.after);
            behind(self.recent.get(at).copied().filter(|s| s.0 == ask.after), Why::Value);
        }
        if engine == Engine::Compute && ask.holds & NOW != 0 {
            // A list of the direct queue's, after everything sent there,
            // with a signal of its own.
            self.sent[Engine::Direct as usize] += 1;
            let handoff = (u64::MAX, Engine::Direct, self.sent[Engine::Direct as usize]);
            self.last[Engine::Direct as usize] = Some(handoff);
            behind(Some(handoff), Why::Handoff);
        }
        let wait = need.filter(|&(value, _)| value > self.waited[q]);
        if let Some((value, _)) = wait {
            self.waited[q] = value;
        }
        self.sent[q] += 1;
        let sent = (ask.number, engine, self.sent[q]);
        self.last[q] = Some(sent);
        if ask.card {
            self.card[q] = Some(sent);
        }
        if ask.mirror {
            self.mirror[q] = Some(sent);
        }
        self.numbers[q] = ask.number;
        for &c in ask.copies {
            self.copies.entry(c).or_default()[q] = ask.number;
        }
        for &t in ask.textures {
            self.textures.insert(t, sent);
            let uses = self.uses.entry(t).or_default();
            uses[q][0] = ask.number;
            if ask.moved.binary_search(&t).is_ok() {
                uses[q][1] = ask.number;
            }
        }
        if self.textures.len() > 4 * REMEMBERED {
            self.textures.retain(|_, s| s.0 > finished);
        }
        // (For [`Sim`], which looks no further back than that.)
        let old = ask.number.saturating_sub(REMEMBERED as u64);
        if self.copies.len() > 4 * REMEMBERED {
            self.copies.retain(|_, n| n[0].max(n[1]) > old);
        }
        if self.uses.len() > 4 * REMEMBERED {
            self.uses.retain(|_, u| u[0][0].max(u[1][0]) > old);
        }
        self.recent.push_back(sent);
        if self.recent.len() > REMEMBERED {
            self.recent.pop_front();
        }
        Placed {
            engine,
            value: self.sent[q],
            wait,
            needs,
        }
    }

    /// [`Placed::needs`] of a submission about to be placed on `engine`.
    fn needs(&self, ask: &Ask, engine: Engine) -> [u64; NEEDS] {
        let o = 1 - engine as usize;
        let mut needs = [0u64; NEEDS];
        let mut behind = |number: u64, need: Need| {
            let most = &mut needs[need as usize];
            *most = (*most).max(number);
        };
        let before = self.numbers[o];
        if ask.title.is_none() {
            behind(before, Need::Ours);
        }
        if ask.steps {
            behind(before, Need::Steps);
        }
        if ask.tiles {
            behind(before, Need::Tiles);
        }
        if ask.card {
            behind(self.card[o].map_or(0, |s| s.0), Need::Card);
        }
        if ask.mirror {
            behind(self.mirror[o].map_or(0, |s| s.0), Need::Mirror);
        }
        for copy in ask.copies {
            behind(self.copies.get(copy).map_or(0, |n| n[o]), Need::Copy);
        }
        for t in ask.textures {
            let [named, moved] = self.uses.get(t).map_or([0; 2], |u| u[o]);
            behind(named, Need::Texture);
            behind(if ask.moved.binary_search(t).is_ok() { named } else { moved }, Need::Moved);
        }
        if engine == Engine::Compute {
            behind(before, Need::Behind);
            if ask.holds & NOW != 0 {
                behind(before, Need::Handoff);
            }
        }
        needs
    }
}

/// A submission as it was sent, until the card's times of it are in.
struct Ran {
    number: u64,
    engine: Engine,
    title: Option<u32>,
    needs: [u64; NEEDS],
    /// What the title's own waits put it behind, on either queue.
    waits: Vec<u64>,
    /// Where [`super::second_queue`] has it wait for compute work.
    joins: Joins,
    placed: Instant,
    /// Where its first timed list begins and its last ends, in ticks.
    began: u64,
    ended: u64,
}

/// Two queues (or one) that run the submissions, each for the time it took,
/// as early as a set of waits lets them.
struct Model {
    /// The waits kept ([`Need::bit`]).
    needs: u16,
    two: bool,
    /// As [`super::second_queue`] runs them: compute work behind all the
    /// direct queue was given, the direct queue behind compute work where a
    /// submission waits for it. (A compute submission's preludes and sends
    /// are lists of the direct queue there; here their time counts on the
    /// compute queue.)
    as_run: bool,
    /// Until when each queue is taken, in microseconds.
    free: [f64; 2],
    /// When the last submissions ended, by number.
    ends: Vec<(u64, f64)>,
    /// What [`Model::reached`] was at the last frame line.
    told: f64,
}

impl Model {
    fn new(needs: u16, two: bool) -> Model {
        Model {
            needs,
            two,
            as_run: false,
            free: [0.0; 2],
            ends: vec![(0, 0.0); REMEMBERED],
            told: 0.0,
        }
    }

    fn end_of(&self, number: u64) -> f64 {
        let (n, end) = self.ends[number as usize % REMEMBERED];
        if n == number { end } else { 0.0 }
    }

    fn run(&mut self, ran: &Ran, us: f64) {
        let q = if self.two { ran.engine as usize } else { 0 };
        let mut start = self.free[q];
        for (i, &number) in ran.needs.iter().enumerate() {
            if (self.needs >> i) & 1 != 0 {
                start = start.max(self.end_of(number));
            }
        }
        if self.needs & Need::Title.bit() != 0 {
            for &number in &ran.waits {
                start = start.max(self.end_of(number));
            }
        }
        if self.as_run && (ran.engine == Engine::Compute || ran.joins.head) {
            start = start.max(self.reached());
        }
        if self.as_run && ran.joins.head {
            // (Also if it is compute work itself: the direct queue waits for
            // that before it.)
            self.free[Engine::Direct as usize] = self.reached();
        }
        let mut end = start + us;
        if self.as_run && ran.joins.tail {
            end = end.max(self.free[Engine::Compute as usize]);
        }
        self.free[q] = end;
        self.ends[ran.number as usize % REMEMBERED] = (ran.number, end);
    }

    fn reached(&self) -> f64 {
        self.free[0].max(self.free[1])
    }
}

/// The waits of the title's own and of the present: what no second queue
/// could do without.
const TITLES: u16 = Need::Title.bit() | Need::Ours.bit();
/// As [`Plan::place`] puts them.
const PLANNED: u16 = TITLES
    | Need::Card.bit()
    | Need::Mirror.bit()
    | Need::Steps.bit()
    | Need::Tiles.bit()
    | Need::Texture.bit()
    | Need::Handoff.bit();
/// The same, narrowed to the copies and textures that are really shared.
const NARROWED: u16 = (PLANNED & !(Need::Card.bit() | Need::Texture.bit())) | Need::Copy.bit() | Need::Moved.bit();
/// The sets worked out, and what the frame line calls them.
const MODELS: [(&str, u16); 9] = [
    ("the title's own waits alone", TITLES),
    ("the plan's waits", PLANNED),
    ("those narrowed to the copies and textures really shared", NARROWED),
    ("the plan's, and the compute queue behind all the direct queue was given", PLANNED | Need::Behind.bit()),
    ("narrowed without copies in the card's memory", NARROWED & !Need::Copy.bit()),
    ("narrowed without the mirrors", NARROWED & !Need::Mirror.bit()),
    ("narrowed without steps on the card", NARROWED & !Need::Steps.bit()),
    ("narrowed without textures", NARROWED & !Need::Moved.bit()),
    ("narrowed without states moved first", NARROWED & !Need::Handoff.bit()),
];

/// How long after it was sent a submission's times are taken to be in: the
/// card meter reads a pair a second after its list was begun.
const READ_AFTER: Duration = Duration::from_millis(2500);

/// What the two queues would be worth, from the card's times on the one
/// (the module's notes).
struct Sim {
    /// The submissions whose times are not all in, in order.
    waiting: VecDeque<Ran>,
    /// Ticks a second of the card's clock (0: not known yet).
    frequency: u64,
    /// Where the card was when it had run all the submissions so far.
    reached: u64,
    one: Model,
    models: Vec<Model>,
    run: Model,
    /// Since the last frame line: microseconds and submissions of the title's
    /// direct queue, of its compute queues and of the rest; submissions
    /// without a time; microseconds between the submissions.
    us: [f64; 3],
    runs: [u64; 3],
    untimed: u64,
    between: f64,
}

impl Sim {
    fn new() -> Sim {
        Sim {
            waiting: VecDeque::new(),
            frequency: 0,
            reached: 0,
            one: Model::new(0, false),
            models: MODELS.iter().map(|&(_, needs)| Model::new(needs, true)).collect(),
            run: Model { as_run: true, ..Model::new(0, true) },
            us: [0.0; 3],
            runs: [0; 3],
            untimed: 0,
            between: 0.0,
        }
    }

    /// A timed list of submission `number` ran from `began` to `ended`.
    fn timed(&mut self, number: u64, began: u64, ended: u64) {
        let at = self.waiting.partition_point(|r| r.number < number);
        if ended > began
            && let Some(ran) = self.waiting.get_mut(at)
            && ran.number == number
        {
            ran.began = ran.began.min(began);
            ran.ended = ran.ended.max(ended);
        }
    }

    /// The times of `ran` are in: it is laid out on the queues. (Its time is
    /// what it ended later than all before it, so that nothing counts twice.)
    fn settle(&mut self, ran: &Ran) {
        let second = self.frequency.max(1);
        let micros = |ticks: u64| ticks as f64 * 1e6 / second as f64;
        // (Longer than a second: stamps of two runs of a place in the ring.)
        let known = ran.ended > ran.began && ran.ended - ran.began < second;
        let mut us = 0.0;
        if known {
            us = micros(ran.ended.saturating_sub(ran.began.max(self.reached)));
            if self.reached != 0 && ran.began > self.reached && ran.began - self.reached < second {
                self.between += micros(ran.began - self.reached);
            }
            self.reached = self.reached.max(ran.ended);
        } else {
            self.untimed += 1;
        }
        let by = match ran.title {
            Some(0) => 0,
            Some(COMPUTE) => 1,
            _ => 2,
        };
        self.us[by] += us;
        self.runs[by] += 1;
        self.one.run(ran, us);
        for model in self.models.iter_mut().chain([&mut self.run]) {
            model.run(ran, us);
        }
    }

    /// For the frame-rate line; `None`: nothing was laid out.
    fn line(&mut self, frames: f64) -> Option<String> {
        use std::fmt::Write as _;
        if self.runs == [0; 3] {
            return None;
        }
        let per = |model: &mut Model| {
            let reached = model.reached();
            (reached - std::mem::replace(&mut model.told, reached)) / 1e3 / frames
        };
        let one = per(&mut self.one);
        let us = std::mem::take(&mut self.us).map(|us| us / 1e3 / frames);
        let runs = std::mem::take(&mut self.runs).map(|n| n as f64 / frames);
        let mut text = format!(
            "two host queues, the card's time per frame (VICTORY_ASYNC_QUEUE; read {:.1} s after the submissions were sent): the \
             title's direct queue {:.2} ms in {:.1}, its compute queues {:.2} ms in {:.1}, ours and the rest {:.2} ms in {:.1}; {:.1} \
             of them without a time; {:.2} ms between them (nothing to do, or lists of ours that are not timed); one behind the \
             other {one:.2} ms; on two queues that do not slow each other, with enough queued at all times:",
            READ_AFTER.as_secs_f64(),
            us[0],
            runs[0],
            us[1],
            runs[1],
            us[2],
            runs[2],
            std::mem::take(&mut self.untimed) as f64 / frames,
            std::mem::take(&mut self.between) / 1e3 / frames,
        );
        for (i, (&(name, _), model)) in MODELS.iter().zip(&mut self.models).enumerate() {
            let comma = if i == 0 { " " } else { ", " };
            let _ = write!(text, "{comma}{:.2} ms with {name}", per(model));
        }
        let _ = write!(text, "; {:.2} ms as VICTORY_ASYNC_QUEUE=run would have it", per(&mut self.run));
        Some(text)
    }
}

static SIM: Mutex<Option<Sim>> = Mutex::new(None);

fn sim<R>(f: impl FnOnce(&mut Sim) -> R) -> R {
    let mut sim = SIM.lock().unwrap_or_else(|e| e.into_inner());
    f(sim.get_or_insert_with(Sim::new))
}

/// The card meter read a list of submission `number`: it ran from `began` to
/// `ended`, in ticks of a clock of `frequency` a second. (Called under the
/// meter's lock: nothing here asks for that with ours held.)
pub(crate) fn timed(number: u64, began: u64, ended: u64, frequency: u64) {
    sim(|s| {
        s.frequency = frequency;
        s.timed(number, began, ended);
    });
}

/// Once a frame, behind the card meter's reading: the submissions whose times
/// are in are laid out.
pub(crate) fn settle() {
    if !on() {
        return;
    }
    sim(|s| {
        while s.waiting.front().is_some_and(|r| r.placed.elapsed() > READ_AFTER) {
            if let Some(ran) = s.waiting.pop_front() {
                s.settle(&ran);
            }
        }
    });
}

/// What the title's own waits put its submissions behind.
#[derive(Default)]
struct Waits {
    /// By title queue (its address): its last submission, and what its next
    /// one comes behind.
    queues: Vec<(usize, u64, Vec<u64>)>,
    /// By address: the submissions that wrote a value there lately, and what.
    wrote: HashMap<usize, VecDeque<(u64, u64)>>,
    /// By fence: the submissions it was signalled behind lately, and the
    /// values.
    fences: HashMap<usize, VecDeque<(u64, u64)>>,
}

impl Waits {
    /// Entries kept of one address or fence, and how many of those.
    const EACH: usize = 16;
    const ALL: usize = 1 << 16;

    fn queue(&mut self, queue: usize) -> &mut (usize, u64, Vec<u64>) {
        let at = match self.queues.iter().position(|q| q.0 == queue) {
            Some(at) => at,
            None => {
                self.queues.push((queue, 0, Vec::new()));
                self.queues.len() - 1
            }
        };
        &mut self.queues[at]
    }

    fn keep(all: &mut HashMap<usize, VecDeque<(u64, u64)>>, at: usize, entry: (u64, u64)) {
        if all.len() > Self::ALL {
            all.clear();
        }
        let kept = all.entry(at).or_default();
        kept.push_back(entry);
        if kept.len() > Self::EACH {
            kept.pop_front();
        }
    }

    /// Submission `number` writes `value` at `at` when it is done.
    fn wrote(&mut self, number: u64, at: usize, value: u64) {
        Self::keep(&mut self.wrote, at, (number, value));
    }

    /// The last submission that wrote a value at `at` that `holds`.
    fn writer(&self, at: usize, holds: impl Fn(u64) -> bool) -> Option<u64> {
        self.wrote.get(&at)?.iter().rev().find(|w| holds(w.1)).map(|w| w.0)
    }

    /// Queue `queue` ran submission `number`.
    fn ran(&mut self, queue: usize, number: u64) {
        self.queue(queue).1 = number;
    }

    /// Queue `queue` signals `fence` with `value` behind its last submission.
    fn signalled(&mut self, queue: usize, fence: usize, value: u64) {
        let number = self.queue(queue).1;
        Self::keep(&mut self.fences, fence, (number, value));
    }

    /// The submission before the first signal that reaches `value`.
    fn signaller(&self, fence: usize, value: u64) -> Option<u64> {
        self.fences.get(&fence)?.iter().find(|s| s.1 >= value).map(|s| s.0)
    }

    /// The next submission of `queue` comes behind submission `number`.
    fn behind(&mut self, queue: usize, number: Option<u64>) {
        if let Some(number) = number.filter(|&n| n != 0) {
            let waits = &mut self.queue(queue).2;
            if !waits.contains(&number) {
                waits.push(number);
            }
        }
    }

    fn take(&mut self, queue: usize) -> Vec<u64> {
        std::mem::take(&mut self.queue(queue).2)
    }
}

static WAITS: Mutex<Option<Waits>> = Mutex::new(None);

fn waits<R>(f: impl FnOnce(&mut Waits) -> R) -> R {
    let mut waits = WAITS.lock().unwrap_or_else(|e| e.into_inner());
    f(waits.get_or_insert_with(Waits::default))
}

/// Queue `queue` ran what it was given: the submission this thread placed
/// last is its last.
pub(crate) fn ran(queue: usize) {
    if on() {
        waits(|w| w.ran(queue, LAST.get()));
    }
}

/// Queue `queue` signals the title's `fence` with `value`.
pub(crate) fn signalled(queue: usize, fence: usize, value: u64) {
    if on() {
        waits(|w| w.signalled(queue, fence, value));
    }
}

/// Queue `queue` passed a wait for the title's `fence` to reach `value`.
pub(crate) fn fence_passed(queue: usize, fence: usize, value: u64) {
    if on() {
        waits(|w| {
            let number = w.signaller(fence, value);
            w.behind(queue, number);
        });
    }
}

/// The host lists that are recorded for the title's compute queues now.
static RECORDED: LazyLock<RwLock<HashSet<usize>>> = LazyLock::new(|| RwLock::new(HashSet::new()));

/// Since the last frame line: moves of textures recorded into those lists
/// that name the pixel shader's read beside the other one, and those that
/// name another drawing state. A compute list can hold neither.
static NAMED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// `list` is recorded for a title list of type `kind` from here on.
pub(crate) fn records(list: &super::HostList, kind: u32) {
    if !on() {
        return;
    }
    list.as_compute(list.compute() || second_queue::dry_list(kind));
    let at = list.list.as_raw() as usize;
    let known = RECORDED.read().unwrap_or_else(|e| e.into_inner()).contains(&at);
    if known != (kind == COMPUTE) {
        let mut lists = RECORDED.write().unwrap_or_else(|e| e.into_inner());
        if kind == COMPUTE {
            lists.insert(at);
        } else {
            lists.remove(&at);
        }
    }
}

/// `barriers` are recorded into `list`.
pub(crate) fn barriers(list: &ID3D12GraphicsCommandList, barriers: &[D3D12_RESOURCE_BARRIER]) {
    if !on() || !RECORDED.read().unwrap_or_else(|e| e.into_inner()).contains(&(list.as_raw() as usize)) {
        return;
    }
    for b in barriers.iter().filter(|b| b.Type == D3D12_RESOURCE_BARRIER_TYPE_TRANSITION) {
        // SAFETY: the type says which member is set.
        let moved = unsafe { &b.Anonymous.Transition };
        let holds = holds_of(moved.StateBefore.0 as u32, moved.StateAfter.0 as u32);
        if holds != 0 {
            NAMED[usize::from(holds != READ)].fetch_add(1, Relaxed);
        }
    }
}

/// Whether submissions are planned for two queues (`VICTORY_ASYNC_QUEUE` set
/// to any of its stages; off by default).
///
/// The gameplay frame is about 45 ms, and the card is busy for most of it
/// running about 11,000 small commands at 130-140 W of its 220: it waits on
/// itself more than it works. A frame timeline (tl.190) had the submission
/// the title waited for stand 7.2 ms sent and not begun, behind other work
/// on the one queue. The title runs part of its work on compute queues of
/// its own, beside its drawing, and on the console that work overlaps.
/// Whether giving it a host queue of its own is worth the work it takes is
/// what this plan is for: how many submissions would go there, how many
/// would stay for what they hold, and how many waits between the queues
/// it would take.
#[inline]
pub(crate) fn on() -> bool {
    second_queue::mode() != Mode::Off
}

thread_local! {
    /// The title queue whose submission this thread sends now: its list
    /// type, and the submission a wait it passed relies on ([`for_title`]).
    static TITLE: std::cell::Cell<Option<(u32, u64)>> = const { std::cell::Cell::new(None) };
    /// What the title's own waits put the submission this thread sends next
    /// behind ([`take_after`]); `None`: nobody looked.
    static WAITED: std::cell::Cell<Option<Vec<u64>>> = const { std::cell::Cell::new(None) };
    /// The submission this thread placed last.
    static LAST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The submission this thread records lists of ours for ([`records_for`]).
    static OURS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The lists of ours for copies in the card's memory that this thread records
/// from here on are submission `number`'s.
pub(crate) fn records_for(number: u64) {
    if on() {
        OURS.set(number);
    }
}

/// The submission those lists are of.
pub(crate) fn recorded_for() -> Option<u64> {
    if !on() {
        return None;
    }
    Some(OURS.get()).filter(|&number| number != 0)
}

/// Runs `send`, which sends a submission of a title queue whose lists are of
/// type `kind`; `after` as in [`Ask::after`].
pub(crate) fn for_title<R>(kind: Option<u32>, after: u64, send: impl FnOnce() -> R) -> R {
    let was = TITLE.replace(kind.map(|k| (k, after)));
    let sent = send();
    TITLE.set(was);
    sent
}

/// The list type of the title queue whose submission this thread sends.
#[cfg(feature = "diagnostics")]
pub(crate) fn title_kind() -> Option<u32> {
    TITLE.get().map(|t| t.0)
}

/// Waits for memory values passed because a flight will write them, by the
/// title queue that passed them (its address) and the flight's number.
static AFTER: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());

/// Queue `queue` passed `wait`: if a flight in the air meets it, its next
/// submission comes behind that flight.
pub(crate) fn value_passed(queue: usize, wait: &crate::list::ValueWait) {
    if !on() {
        return;
    }
    let by = super::late_met_by(wait);
    waits(|w| {
        let number = w.writer(wait.place().0, |value| wait.holds_for(value));
        w.behind(queue, number);
        w.behind(queue, by);
    });
    let Some(by) = by else {
        return;
    };
    let mut after = AFTER.lock().unwrap_or_else(|e| e.into_inner());
    match after.iter_mut().find(|a| a.0 == queue) {
        Some(a) => a.1 = a.1.max(by),
        None => after.push((queue, by)),
    }
}

/// Queue `queue` was made to pass a wait that was not met: what its next
/// submission comes behind is not known.
pub(crate) fn forced(queue: usize) {
    if on() {
        waits(|w| w.behind(queue, Some(u64::MAX)));
    }
}

/// What queue `queue`'s next submission comes behind ([`value_passed`]; 0:
/// nothing), taken.
pub(crate) fn take_after(queue: usize) -> u64 {
    if !on() {
        return 0;
    }
    WAITED.set(Some(waits(|w| w.take(queue))));
    let mut after = AFTER.lock().unwrap_or_else(|e| e.into_inner());
    match after.iter().position(|a| a.0 == queue) {
        Some(i) => after.swap_remove(i).1,
        None => 0,
    }
}

/// Tile mappings put on the direct queue so far ([`Ask::tiles`]).
static TILES: AtomicU64 = AtomicU64::new(0);

/// Tiles were mapped on the direct queue.
pub(crate) fn tiles_mapped() {
    TILES.fetch_add(1, Relaxed);
}

/// What [`Host::submit`](super::Host) finds out about a submission before
/// its lists' preludes move the textures' states.
pub(crate) struct Probe {
    title: Option<(u32, u64)>,
    holds: u8,
    textures: Vec<usize>,
    moved: Vec<usize>,
    /// The values its lists write when they are done, and where.
    writes: Vec<(usize, u64)>,
    /// The card meter's pairs of its lists.
    spans: Vec<u32>,
    waits: Option<Vec<u64>>,
    tiles: u64,
    /// One of its lists is a compute list; the last one is; all are.
    any_compute: bool,
    last_compute: bool,
    all_compute: bool,
    /// One of its lists holds work of ours that shares more than textures and
    /// copies with other lists (`HostList::alone`), or names a texture whose
    /// pages other textures share.
    alone: bool,
}

/// Looks at the lists of a submission about to be prepared.
pub(crate) fn probe(runs: &[&super::HostList]) -> Probe {
    let mut holds = 0;
    let mut textures = Vec::new();
    let mut moved = Vec::new();
    let mut writes = Vec::new();
    let mut spans = Vec::with_capacity(runs.len());
    let mut alone = false;
    // The state the lists so far leave each texture in.
    let mut left: HashMap<usize, u32> = HashMap::new();
    for list in runs {
        spans.push(list.metered.load(Relaxed));
        alone |= list.alone.load(Relaxed);
        moved.extend_from_slice(&list.moved.lock().unwrap_or_else(|e| e.into_inner()));
        for (at, what, _) in &list.deferred().writes {
            if let crate::queue::Written::Value(value) = what {
                writes.push((*at, *value));
            }
        }
        let states = list.states.lock().unwrap_or_else(|e| e.into_inner());
        for (key, (first, last, copy)) in states.iter() {
            textures.push(*key);
            alone |= copy.aliased_rt.is_some();
            holds |= holds_of(*first, *last);
            let real = left.insert(*key, *last).unwrap_or_else(|| copy.state.load(Relaxed));
            holds |= now_of(real, *first);
            if real != *first || first != last || *first & WRITTEN != 0 {
                moved.push(*key);
            }
        }
        drop(states);
        if !list.twins.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            holds |= TWINS;
        }
    }
    textures.sort_unstable();
    textures.dedup();
    moved.sort_unstable();
    moved.dedup();
    Probe {
        title: TITLE.get(),
        holds,
        textures,
        moved,
        writes,
        spans,
        waits: WAITED.take(),
        tiles: TILES.load(Relaxed),
        any_compute: runs.iter().any(|list| list.compute()),
        last_compute: runs.last().is_some_and(|list| list.compute()),
        all_compute: runs.iter().all(|list| list.compute()),
        alone,
    }
}

/// Whether a submission of a title queue of type `title` has direct lists
/// where earlier ones of that queue may be compute lists in the air (they were
/// given up, `second_queue::give_up`): the title counts on the queue's own
/// order and puts no wait between the two.
fn turned_back(title: Option<u32>, all_compute: bool) -> bool {
    title == Some(COMPUTE) && !all_compute
}

/// What the layer sends with a submission besides the title's lists.
pub(crate) struct Sending {
    /// As [`Ask::card`]; and whether that is bytes sent to copies, a compare
    /// behind the lists, or both.
    pub(crate) card: bool,
    pub(crate) sends: bool,
    pub(crate) compares: bool,
    /// As in [`Ask`].
    pub(crate) copies: Vec<usize>,
    pub(crate) steps: bool,
    pub(crate) mirror: bool,
    /// Of those, lists that read the pool's mirror before its lists or after
    /// them; a list after them.
    pub(crate) pool: bool,
    pub(crate) pool_after: bool,
    /// Its preludes do more than move states; it holds an upscaling.
    pub(crate) uploads: bool,
    pub(crate) upscaled: bool,
    /// It is sent by the thread that sends: it alone may go on beside compute
    /// work.
    pub(crate) published: bool,
    /// Its host lists, and the lists of ours among and before them (but for
    /// the sends' and the compare's).
    pub(crate) lists: usize,
    pub(crate) ours: usize,
}

/// What [`place`] says of a submission that is sent.
#[derive(Clone, Copy, Default)]
pub(crate) struct Place {
    /// Where its direct lists wait for compute work before it.
    pub(crate) joins: Joins,
    /// Its compare is a list of the compute queue's, behind its last one.
    pub(crate) check_compute: bool,
}

/// What was passed so far ([`Gate`]).
static GATE: Mutex<Option<Gate>> = Mutex::new(None);

static PLAN: Mutex<Option<Plan>> = Mutex::new(None);

/// Since the last frame line: submissions by the title queue's type (direct,
/// compute, copy, ours or not known); lists of the compute queues'; of
/// those submissions, the ones with [`READ`], [`STATE`], [`TWINS`], [`NOW`],
/// the ones placed on the compute queue, and those of them without a wait;
/// waits of the compute queue for the direct one; of the compute queues'
/// submissions, those with [`STILL`], with bytes sent, compares, steps on the
/// card, lists for the mirrors, and their lists of ours; waits by [`Why`].
static STATS: [AtomicU64; 18 + WHYS] = [const { AtomicU64::new(0) }; 18 + WHYS];
const LISTS: usize = 4;
const HELD: usize = 5;
const PLACED: usize = 9;
const FREE: usize = 10;
const COMPUTE_WAITS: usize = 11;
const WITH: usize = 12;
const WAITS_AT: usize = 18;

/// Places a submission ([`Plan::place`]): `number` as in [`Ask::number`],
/// `finished` as there.
pub(crate) fn place(probe: Probe, number: u64, sending: &Sending, finished: u64) -> Place {
    let title = probe.title.map(|t| t.0);
    let ask = Ask {
        number,
        title,
        holds: probe.holds,
        card: sending.card,
        steps: sending.steps,
        tiles: TILES.load(Relaxed) != probe.tiles,
        mirror: sending.mirror,
        copies: &sending.copies,
        textures: &probe.textures,
        moved: &probe.moved,
        after: probe.title.map_or(0, |t| t.1),
    };
    let placed = {
        let mut plan = PLAN.lock().unwrap_or_else(|e| e.into_inner());
        plan.get_or_insert_with(Plan::default).place(&ask, finished)
    };
    LAST.set(number);
    waits(|w| {
        for &(at, value) in &probe.writes {
            w.wrote(number, at, value);
        }
    });
    let holds = ask.holds;
    // With the queue itself, what its lists are; on paper, what they could
    // be. Compute work that is left running is open; unless it is the last of
    // a published submission, with nothing behind it, all that comes after
    // waits for it.
    let (opens, last) = match second_queue::queues() {
        Some(_) => (probe.any_compute, probe.last_compute),
        None => (placed.engine == Engine::Compute, placed.engine == Engine::Compute),
    };
    let check_compute = last && sending.published && !sending.pool_after;
    let always = title.is_none()
        || (second_queue::queues().is_some() && turned_back(title, probe.all_compute))
        || ask.steps
        || ask.tiles
        || sending.pool
        || sending.uploads
        || sending.upscaled
        || probe.alone
        || holds & TWINS != 0
        || !sending.published;
    let joins = {
        let mut gate = GATE.lock().unwrap_or_else(|e| e.into_inner());
        let gate = gate.get_or_insert_with(Gate::default);
        let open = gate.any();
        let comes = Comes {
            number,
            opens,
            always,
            all: !check_compute || probe.alone || sending.upscaled || holds & TWINS != 0,
            sends: sending.sends,
            compares: sending.compares,
            mirror: sending.mirror,
            textures: &probe.textures,
            moved: &probe.moved,
            waits: probe.waits.as_deref(),
        };
        let joins = gate.pass(&comes, second_queue::mode(), finished);
        second_queue::passed(joins, open, opens);
        joins
    };
    let run = Ran {
        number,
        engine: placed.engine,
        title,
        needs: placed.needs,
        waits: probe.waits.unwrap_or_default(),
        joins,
        placed: Instant::now(),
        began: u64::MAX,
        ended: 0,
    };
    sim(|s| s.waiting.push_back(run));
    crate::cardmeter::owned(&probe.spans, number);
    let by = match title {
        Some(0) => 0,
        Some(COMPUTE) => 1,
        Some(3) => 2,
        _ => 3,
    };
    STATS[by].fetch_add(1, Relaxed);
    if title == Some(COMPUTE) {
        STATS[LISTS].fetch_add(sending.lists as u64, Relaxed);
        let with = [holds & STILL != 0, sending.sends, sending.compares, sending.steps, sending.mirror];
        for (i, with) in with.into_iter().enumerate() {
            STATS[WITH + i].fetch_add(u64::from(with), Relaxed);
        }
        STATS[WITH + 5].fetch_add(sending.ours as u64, Relaxed);
        for (i, bit) in [READ, STATE, TWINS, NOW].into_iter().enumerate() {
            if holds & bit != 0 {
                STATS[HELD + i].fetch_add(1, Relaxed);
            }
        }
    }
    if placed.engine == Engine::Compute {
        STATS[PLACED].fetch_add(1, Relaxed);
        if placed.wait.is_none() {
            STATS[FREE].fetch_add(1, Relaxed);
        }
    }
    if let Some((_, why)) = placed.wait {
        STATS[WAITS_AT + why as usize].fetch_add(1, Relaxed);
        if placed.engine == Engine::Compute {
            STATS[COMPUTE_WAITS].fetch_add(1, Relaxed);
        }
    }
    Place {
        joins,
        check_compute: check_compute && second_queue::queues().is_some(),
    }
}

/// For the frame-rate line.
pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    let s: Vec<f64> = STATS.iter().map(|s| s.swap(0, Relaxed) as f64 / frames).collect();
    let waits: f64 = s[WAITS_AT..].iter().sum();
    tracing::info!(
        "two host queues, planned per frame (VICTORY_ASYNC_QUEUE): submissions of the \
         title's direct queue {:.1}, of its compute queues {:.1} ({:.1} lists), of its copy queues {:.1}, ours or not known {:.1}; \
         of the compute queues' submissions, {:.1} read a texture in both read states (a compute list would name the first \
         alone), {:.1} begin or end a texture in a drawing state and {:.1} copy depth twins (both stay on the direct queue), \
         {:.1} name a texture in a drawing state now (moved on the direct queue first), {:.1} one that they take as it is; with \
         bytes sent to copies {:.1}, with a compare {:.1}, with steps on the card {:.1}, with lists for the mirrors {:.1}, {:.1} \
         lists of ours among theirs; {:.1} moves in their lists name both read states, {:.1} another drawing state; {:.1} would \
         go to a compute queue, {:.1} of them without a wait; waits between the queues {waits:.1}, {:.1} of them by the compute \
         queue: for copies in the card's memory {:.1}, steps on the card {:.1}, textures {:.1}, memory values a flight of the \
         other queue writes {:.1}, tile mappings {:.1}, a texture's state moved first {:.1}, ours {:.1}, the mirrors {:.1}",
        s[0],
        s[1],
        s[LISTS],
        s[2],
        s[3],
        s[HELD],
        s[HELD + 1],
        s[HELD + 2],
        s[HELD + 3],
        s[WITH],
        s[WITH + 1],
        s[WITH + 2],
        s[WITH + 3],
        s[WITH + 4],
        s[WITH + 5],
        NAMED[0].swap(0, Relaxed) as f64 / frames,
        NAMED[1].swap(0, Relaxed) as f64 / frames,
        s[PLACED],
        s[FREE],
        s[COMPUTE_WAITS],
        s[WAITS_AT + Why::Card as usize],
        s[WAITS_AT + Why::Steps as usize],
        s[WAITS_AT + Why::Texture as usize],
        s[WAITS_AT + Why::Value as usize],
        s[WAITS_AT + Why::Tiles as usize],
        s[WAITS_AT + Why::Handoff as usize],
        s[WAITS_AT + Why::Ours as usize],
        s[WAITS_AT + Why::Mirror as usize],
    );
    if let Some(text) = sim(|s| s.line(frames)) {
        tracing::info!("{text}");
    }
    second_queue::line(frames);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(number: u64, title: Option<u32>) -> Ask<'static> {
        Ask {
            number,
            title,
            holds: 0,
            card: false,
            steps: false,
            tiles: false,
            mirror: false,
            copies: &[],
            textures: &[],
            moved: &[],
            after: 0,
        }
    }

    const DIRECT: Option<u32> = Some(0);
    const COMPUTE_QUEUE: Option<u32> = Some(COMPUTE);

    /// The title's direct and copy queues stay on the direct queue, its
    /// compute queues go to the compute queue; each queue counts its own
    /// values, and nothing waits where nothing is shared.
    #[test]
    fn queues_are_kept_apart_and_count_their_own_values() {
        let mut plan = Plan::default();
        let a = plan.place(&ask(1, DIRECT), 0);
        let b = plan.place(&ask(2, COMPUTE_QUEUE), 0);
        let c = plan.place(&ask(3, Some(3)), 0);
        let d = plan.place(&ask(4, COMPUTE_QUEUE), 0);
        assert_eq!((a.engine, a.value, a.wait), (Engine::Direct, 1, None));
        assert_eq!((b.engine, b.value, b.wait), (Engine::Compute, 1, None));
        assert_eq!((c.engine, c.value), (Engine::Direct, 2));
        assert_eq!((d.engine, d.value, d.wait), (Engine::Compute, 2, None));
    }

    /// A texture named on both queues: the second comes behind the first,
    /// on the other queue; on the same queue the order is the queue's.
    #[test]
    fn a_texture_shared_between_the_queues_is_waited_for() {
        let mut plan = Plan::default();
        let t = [0x1000usize];
        plan.place(&Ask { textures: &t, ..ask(1, DIRECT) }, 0);
        plan.place(&Ask { textures: &t, ..ask(2, DIRECT) }, 0);
        let c = plan.place(&Ask { textures: &t, ..ask(3, COMPUTE_QUEUE) }, 0);
        assert_eq!(c.wait, Some((2, Why::Texture)));
        let d = plan.place(&Ask { textures: &t, ..ask(4, DIRECT) }, 0);
        assert_eq!((d.engine, d.wait), (Engine::Direct, Some((1, Why::Texture))));
        let e = plan.place(&Ask { textures: &t, ..ask(5, DIRECT) }, 0);
        assert_eq!(e.wait, None, "named last on the same queue");
    }

    /// A wait for a value the queue waits behind already is left out, and so
    /// is one for a submission that has finished.
    #[test]
    fn waits_are_only_put_where_they_are_new() {
        let mut plan = Plan::default();
        let (t, u) = ([1usize], [2usize]);
        plan.place(&Ask { textures: &t, ..ask(1, DIRECT) }, 0);
        plan.place(&Ask { textures: &u, ..ask(2, DIRECT) }, 0);
        let c = plan.place(&Ask { textures: &u, ..ask(3, COMPUTE_QUEUE) }, 0);
        assert_eq!(c.wait, Some((2, Why::Texture)));
        // Texture 1 was last named by the direct queue's 1: behind it already.
        let d = plan.place(&Ask { textures: &t, ..ask(4, COMPUTE_QUEUE) }, 0);
        assert_eq!(d.wait, None);
        plan.place(&Ask { textures: &t, ..ask(5, DIRECT) }, 0);
        // Submission 5 has finished: nothing to wait for.
        let f = plan.place(&Ask { textures: &t, ..ask(6, COMPUTE_QUEUE) }, 5);
        assert_eq!(f.wait, None);
    }

    /// Copies in the card's memory chain the queues: a submission with them
    /// comes behind the other queue's last one with them, not behind the rest.
    #[test]
    fn copies_in_the_cards_memory_are_sent_in_one_order() {
        let mut plan = Plan::default();
        plan.place(&Ask { card: true, ..ask(1, DIRECT) }, 0);
        plan.place(&ask(2, DIRECT), 0);
        let c = plan.place(&Ask { card: true, ..ask(3, COMPUTE_QUEUE) }, 0);
        assert_eq!(c.wait, Some((1, Why::Card)));
        let d = plan.place(&ask(4, COMPUTE_QUEUE), 0);
        assert_eq!(d.wait, None);
        let e = plan.place(&Ask { card: true, ..ask(5, DIRECT) }, 0);
        assert_eq!(e.wait, Some((1, Why::Card)), "behind the compute queue's first, its only one with copies");
    }

    /// Steps on the card, tile mappings and submissions of ours come behind
    /// everything the other queue was given.
    #[test]
    fn steps_tiles_and_ours_wait_for_everything_before() {
        let mut plan = Plan::default();
        plan.place(&ask(1, COMPUTE_QUEUE), 0);
        plan.place(&ask(2, COMPUTE_QUEUE), 0);
        let s = plan.place(&Ask { steps: true, ..ask(3, DIRECT) }, 0);
        assert_eq!(s.wait, Some((2, Why::Steps)));
        plan.place(&ask(4, COMPUTE_QUEUE), 0);
        let o = plan.place(&ask(5, None), 0);
        assert_eq!((o.engine, o.wait), (Engine::Direct, Some((3, Why::Ours))));
        plan.place(&ask(6, DIRECT), 0);
        let t = plan.place(&Ask { tiles: true, ..ask(7, COMPUTE_QUEUE) }, 0);
        assert_eq!(t.wait, Some((3, Why::Tiles)));
    }

    /// A wait for a memory value passed because a flight will write it: behind
    /// that flight if it is on the other queue, nothing if it is on the same
    /// one or has finished.
    #[test]
    fn a_value_a_flight_writes_is_waited_for_on_the_other_queue() {
        let mut plan = Plan::default();
        plan.place(&ask(1, DIRECT), 0);
        plan.place(&ask(2, COMPUTE_QUEUE), 0);
        plan.place(&ask(3, DIRECT), 0);
        let a = plan.place(&Ask { after: 1, ..ask(4, COMPUTE_QUEUE) }, 0);
        assert_eq!(a.wait, Some((1, Why::Value)));
        let b = plan.place(&Ask { after: 2, ..ask(5, COMPUTE_QUEUE) }, 0);
        assert_eq!(b.wait, None, "the same queue");
        let c = plan.place(&Ask { after: 4, ..ask(6, DIRECT) }, 4);
        assert_eq!(c.wait, None, "finished");
        let d = plan.place(&Ask { after: 5, ..ask(7, DIRECT) }, 4);
        assert_eq!(d.wait, Some((3, Why::Value)));
    }

    /// A compute submission whose lists hold what a compute list cannot stays
    /// on the direct queue; one that names a texture in a drawing state has
    /// that state moved on the direct queue first, behind everything there.
    #[test]
    fn what_a_compute_list_cannot_hold_keeps_it_on_the_direct_queue() {
        let mut plan = Plan::default();
        plan.place(&ask(1, DIRECT), 0);
        for holds in [STATE, TWINS, STATE | READ] {
            let p = plan.place(&Ask { holds, ..ask(2, COMPUTE_QUEUE) }, 0);
            assert_eq!(p.engine, Engine::Direct);
        }
        let r = plan.place(&Ask { holds: READ, ..ask(3, COMPUTE_QUEUE) }, 0);
        assert_eq!((r.engine, r.wait), (Engine::Compute, None));
        let n = plan.place(&Ask { holds: NOW, ..ask(4, COMPUTE_QUEUE) }, 0);
        // Direct: 1, then the three kept, then the handoff's own signal.
        assert_eq!((n.engine, n.wait), (Engine::Compute, Some((5, Why::Handoff))));
        let after = plan.place(&ask(5, DIRECT), 0);
        assert_eq!(after.value, 6);
    }

    /// The states a list begins and ends a texture with: the compute ones
    /// pass, the pixel shader's read alone is a read, anything else drawing.
    #[test]
    fn states_are_sorted_into_what_a_compute_list_may_name() {
        assert_eq!(holds_of(0x8, 0x40), 0);
        assert_eq!(holds_of(0x40 | 0x80, 0x8), READ);
        assert_eq!(holds_of(0x4, 0x40), STATE);
        assert_eq!(holds_of(0x20 | 0x40 | 0x80, 0x40), STATE);
        assert_eq!(holds_of(0x0, 0x800), 0);
    }

    /// A texture in both read states that is read as it is needs no move; one
    /// that has to leave a drawing state does; a compute state never.
    #[test]
    fn a_texture_read_as_it_is_is_not_moved_first() {
        assert_eq!(now_of(0x40 | 0x80, 0x40 | 0x80), STILL);
        assert_eq!(now_of(0x40 | 0x80, 0x8), NOW);
        assert_eq!(now_of(0x4, 0x40 | 0x80), NOW);
        assert_eq!(now_of(0x8, 0x40 | 0x80), 0);
        let mut plan = Plan::default();
        plan.place(&ask(1, DIRECT), 0);
        let p = plan.place(&Ask { holds: READ | STILL, ..ask(2, COMPUTE_QUEUE) }, 0);
        assert_eq!((p.engine, p.wait), (Engine::Compute, None));
    }

    /// Lists for the mirrors are sent in one order.
    #[test]
    fn lists_for_the_mirrors_are_sent_in_one_order() {
        let mut plan = Plan::default();
        plan.place(&Ask { mirror: true, ..ask(1, DIRECT) }, 0);
        plan.place(&ask(2, DIRECT), 0);
        let c = plan.place(&Ask { mirror: true, ..ask(3, COMPUTE_QUEUE) }, 0);
        assert_eq!(c.wait, Some((1, Why::Mirror)));
        let d = plan.place(&ask(4, COMPUTE_QUEUE), 0);
        assert_eq!(d.wait, None);
    }

    /// What the layout knows besides the plan's one wait: every kind, by
    /// submission; copies and textures only where they are the same, and a
    /// texture only read on both queues not at all in the narrow form.
    #[test]
    fn needs_name_the_other_queues_last_by_kind() {
        let at = |p: &Placed, need: Need| p.needs[need as usize];
        let (t, u, all) = ([1usize], [2usize], [1usize, 2]);
        let mut plan = Plan::default();
        plan.place(&Ask { textures: &t, card: true, copies: &[7], ..ask(1, DIRECT) }, 0);
        plan.place(&Ask { textures: &u, moved: &u, card: true, copies: &[8], ..ask(2, DIRECT) }, 0);
        plan.place(&Ask { textures: &t, ..ask(3, DIRECT) }, 0);
        // It only reads both: 1 was only read, 2 was moved by the second.
        let c = plan.place(
            &Ask { textures: &all, card: true, copies: &[7], holds: NOW, ..ask(4, COMPUTE_QUEUE) },
            0,
        );
        assert_eq!(at(&c, Need::Texture), 3);
        assert_eq!(at(&c, Need::Moved), 2);
        assert_eq!(at(&c, Need::Card), 2);
        assert_eq!(at(&c, Need::Copy), 1);
        assert_eq!((at(&c, Need::Behind), at(&c, Need::Handoff)), (3, 3));
        assert_eq!((at(&c, Need::Steps), at(&c, Need::Tiles), at(&c, Need::Mirror), at(&c, Need::Ours)), (0, 0, 0, 0));
        // It writes one the other queue read: behind the reading, finished
        // or not.
        let d = plan.place(&Ask { textures: &t, moved: &t, steps: true, ..ask(5, DIRECT) }, 4);
        assert_eq!((at(&d, Need::Texture), at(&d, Need::Moved), at(&d, Need::Steps)), (4, 4, 4));
        assert_eq!(at(&d, Need::Behind), 0);
        let p = plan.place(&ask(6, None), 0);
        assert_eq!((p.engine, at(&p, Need::Ours)), (Engine::Direct, 4));
    }

    fn run(number: u64, engine: Engine) -> Ran {
        Ran {
            number,
            engine,
            title: Some(if engine == Engine::Compute { COMPUTE } else { 0 }),
            needs: [0; NEEDS],
            waits: Vec::new(),
            joins: Joins::default(),
            placed: Instant::now(),
            began: u64::MAX,
            ended: 0,
        }
    }

    /// As the second queue runs them: compute work behind all before it, the
    /// direct queue on beside it, but for what waits.
    #[test]
    fn the_layout_of_the_queue_as_it_runs() {
        let took = |runs: &[(Ran, f64)]| {
            let mut model = Model { as_run: true, ..Model::new(0, true) };
            for (ran, us) in runs {
                model.run(ran, *us);
            }
            model.free
        };
        let start = || [(run(1, Engine::Direct), 100.0), (run(2, Engine::Compute), 50.0)];
        let [a, b] = start();
        assert_eq!(took(&[a, b, (run(3, Engine::Direct), 30.0)]), [130.0, 150.0]);
        let [a, b] = start();
        let head = Ran { joins: Joins { head: true, tail: false }, ..run(3, Engine::Direct) };
        assert_eq!(took(&[a, b, (head, 30.0)]), [180.0, 150.0]);
        let [a, b] = start();
        let tail = Ran { joins: Joins { head: false, tail: true }, ..run(3, Engine::Direct) };
        assert_eq!(took(&[a, b, (tail, 30.0)]), [150.0, 150.0]);
        // Compute work that waits: the direct queue does, for that before it.
        let [a, b] = start();
        let head = Ran { joins: Joins { head: true, tail: false }, ..run(3, Engine::Compute) };
        assert_eq!(took(&[a, b, (head, 30.0)]), [150.0, 180.0]);
    }

    /// Direct lists of a title's compute queue wait for compute lists before
    /// them; nothing else does for this reason.
    #[test]
    fn a_compute_queue_turned_back_keeps_its_order() {
        assert!(turned_back(Some(COMPUTE), false));
        for (title, all_compute) in [(Some(COMPUTE), true), (Some(0), false), (Some(3), false), (None, false)] {
            assert!(!turned_back(title, all_compute), "{title:?} {all_compute}");
        }
    }

    /// One queue adds up; two overlap but for the waits that are kept.
    #[test]
    fn the_layout_keeps_the_waits_it_is_told_to() {
        let mut needs = [0; NEEDS];
        needs[Need::Card as usize] = 1;
        // 1 and 4 on the direct queue, 2 behind 1 for copies, 3 behind 1 for
        // the title, 4 behind nothing.
        let runs = [
            run(1, Engine::Direct),
            Ran { needs, ..run(2, Engine::Compute) },
            Ran { waits: vec![1], ..run(3, Engine::Compute) },
            run(4, Engine::Direct),
        ];
        let reached = |needs, two| {
            let mut model = Model::new(needs, two);
            for (r, us) in runs.iter().zip([100.0, 50.0, 20.0, 200.0]) {
                model.run(r, us);
            }
            (model.reached(), model.free)
        };
        assert_eq!(reached(u16::MAX, false).0, 370.0);
        assert_eq!(reached(0, true), (300.0, [300.0, 70.0]));
        assert_eq!(reached(Need::Title.bit(), true), (300.0, [300.0, 120.0]));
        assert_eq!(reached(Need::Card.bit(), true), (300.0, [300.0, 170.0]));
        // A wait for a submission no longer remembered is none.
        let mut model = Model::new(u16::MAX, true);
        model.run(&Ran { waits: vec![1], ..run(1 + REMEMBERED as u64, Engine::Compute) }, 5.0);
        assert_eq!(model.reached(), 5.0);
    }

    /// The sets of waits: each one with fewer waits is never slower, so the
    /// narrow ones hold no wait the plan's does not have in a wider form.
    #[test]
    fn the_sets_of_waits_are_what_their_names_say() {
        assert_eq!(TITLES & !PLANNED, 0);
        assert_eq!(NARROWED & !PLANNED, Need::Copy.bit() | Need::Moved.bit());
        assert_eq!(NARROWED & (Need::Card.bit() | Need::Texture.bit()), 0);
        for (name, needs) in MODELS {
            assert_eq!(needs & TITLES, TITLES, "{name}");
        }
    }

    /// A submission's time is what it ended later than those before it; the
    /// card's idle time between them is counted apart.
    #[test]
    fn times_of_submissions_are_not_counted_twice() {
        let mut s = Sim::new();
        s.frequency = 1_000_000;
        for (number, engine) in [(1, Engine::Direct), (2, Engine::Compute), (3, Engine::Direct), (4, Engine::Direct)] {
            s.waiting.push_back(run(number, engine));
        }
        s.timed(1, 1_000, 1_100);
        s.timed(1, 1_100, 1_300);
        // Begins before the one ahead of it has ended.
        s.timed(2, 1_250, 1_400);
        s.timed(3, 1_500, 1_600);
        // Never ran, and one nobody knows.
        s.timed(4, 900, 900);
        s.timed(9, 1, 2);
        while let Some(ran) = s.waiting.pop_front() {
            s.settle(&ran);
        }
        assert_eq!((s.us, s.runs, s.untimed), ([400.0, 100.0, 0.0], [3, 1, 0], 1));
        assert_eq!(s.between, 100.0);
        assert_eq!(s.one.reached(), 500.0);
        assert_eq!(s.models[0].reached(), 400.0);
        let text = s.line(1.0).expect("a line");
        assert!(text.contains("one behind the other 0.50 ms"), "{text}");
        assert!(text.contains("0.40 ms with the title's own waits alone"), "{text}");
        assert!(text.contains("0.40 ms as VICTORY_ASYNC_QUEUE=run would have it"), "{text}");
        assert_eq!(s.line(1.0), None);
    }

    /// The title's own waits: behind the last submission that wrote a value
    /// that meets the wait, or the one before the signal that reaches it.
    #[test]
    fn the_titles_waits_are_known_by_submission() {
        let mut w = Waits::default();
        w.wrote(1, 0x100, 5);
        w.wrote(2, 0x100, 6);
        w.wrote(3, 0x100, 7);
        assert_eq!(w.writer(0x100, |v| v >= 5), Some(3));
        assert_eq!(w.writer(0x100, |v| v == 6), Some(2));
        assert_eq!(w.writer(0x200, |_| true), None);
        w.ran(10, 4);
        w.signalled(10, 0x300, 1);
        w.ran(10, 8);
        w.signalled(10, 0x300, 2);
        assert_eq!(w.signaller(0x300, 1), Some(4));
        assert_eq!(w.signaller(0x300, 2), Some(8));
        assert_eq!(w.signaller(0x300, 3), None);
        // Nothing for a queue that ran nothing yet; each once.
        for number in [None, Some(0), Some(8), Some(3), Some(8)] {
            w.behind(20, number);
        }
        assert_eq!(w.take(20), vec![8, 3]);
        assert_eq!(w.take(20), Vec::<u64>::new());
        for n in 0..100 {
            w.wrote(n, 0x400, n);
        }
        assert_eq!(w.writer(0x400, |v| v < 84), None);
        assert_eq!(w.writer(0x400, |v| v < 85), Some(84));
    }
}
