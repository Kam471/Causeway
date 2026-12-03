//! The second queue's rules, without a card: which submission has to wait
//! for which ([`Gate`]), in what order lists, signals and waits go to the two
//! queues ([`Marks`]), and what states a compute list may name
//! ([`taken_to`]). See [`super`].

/// A host queue.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Engine {
    Direct = 0,
    Compute = 1,
}

impl Engine {
    const fn other(self) -> Engine {
        match self {
            Engine::Direct => Engine::Compute,
            Engine::Compute => Engine::Direct,
        }
    }
}

/// What `VICTORY_ASYNC_QUEUE` asks for, each with what the ones before do.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Mode {
    Off,
    /// Only planned and laid out on paper (`crate::host::two_queues`).
    Plan,
    /// The title's compute lists are recorded with what a compute list may
    /// name, but stay direct lists on the one queue; what they still hold
    /// that a compute list could not is counted.
    Dry,
    /// They are compute lists and run on the compute queue; the direct queue
    /// waits for each before it goes on, so nothing overlaps. (Shows whether
    /// the lists are right, without asking whether the waits are.)
    Serial,
    /// They overlap with what comes behind them where [`Gate`] finds no
    /// reason against it; bytes sent up are a reason.
    Careful,
    /// The same, where bytes sent up are one only if the compute work has a
    /// compare behind it.
    Run,
}

pub(crate) fn mode_of(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        Some("plan") => Mode::Plan,
        Some("dry") => Mode::Dry,
        Some("serial") => Mode::Serial,
        Some("careful") => Mode::Careful,
        Some("run" | "1") => Mode::Run,
        _ => Mode::Off,
    }
}

/// The resource state bits a compute list may name: vertex and constant
/// buffer, unordered access, non-pixel shader resource, indirect argument,
/// copy destination and source, acceleration structure.
pub(crate) const COMPUTE_STATES: u32 = 0x1 | 0x8 | 0x40 | 0x200 | 0x400 | 0x800 | 0x40_0000;
/// The read state of the shaders that are not pixel shaders, and the pixel
/// shader's.
const OTHER_READ: u32 = 0x40;
pub(crate) const PIXEL_READ: u32 = 0x80;
/// The states something is written in: render target, unordered access, depth
/// write, copy and resolve destination.
pub(crate) const WRITTEN: u32 = 0x4 | 0x8 | 0x10 | 0x400 | 0x1000;

/// The state a compute list moves a texture to where a direct list would move
/// it to `state`: without the bits a compute list may not name. A state with
/// no other bit (a render target) stays as it is: no compute shader uses a
/// texture that way, and the barrier is counted as one that should not be.
pub(crate) fn compute_state(state: u32) -> u32 {
    match state & COMPUTE_STATES {
        kept if kept != 0 || state == 0 => kept,
        _ if state & PIXEL_READ != 0 => OTHER_READ,
        _ => state,
    }
}

/// A use of a texture in state `wanted` by a compute list. `entry`: the state
/// its recording wants the texture in first and the one it leaves it in so
/// far, if it named it before. What those are now, and the barrier the list
/// records for it (before, after), if it needs one.
///
/// - A first use records nothing: the list's prelude, a list of the direct
///   queue, brings the texture there, whatever the state is. So one that is
///   only read stays in both read states, as the direct lists have it, and
///   is not moved to and fro between the queues.
/// - One read in both read states and then used in another way is wanted in
///   the compute one alone from the start: the compute list could not name
///   the other one in its barrier.
/// - One that can be read where it is stays there.
pub(crate) fn taken_to(entry: Option<(u32, u32)>, wanted: u32) -> ((u32, u32), Option<(u32, u32)>) {
    let Some((mut first, mut last)) = entry else {
        return ((wanted, wanted), None);
    };
    let after = compute_state(wanted);
    let read = (last | wanted) & WRITTEN == 0;
    if wanted == last || (read && after != 0 && after & !last == 0) {
        return ((first, last), None);
    }
    // (Only a first use leaves a state with a drawing bit, and nothing was
    // moved since.)
    if compute_state(last) != last {
        last = compute_state(last);
        first = last;
    }
    if last == after {
        return ((first, last), None);
    }
    ((first, after), Some((last, after)))
}

/// What [`Marks`] has done to a queue.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Op {
    /// The queue runs the submission's lists from the one to the other.
    Run(Engine, usize, usize),
    /// It signals its own fence with the value.
    Done(Engine, u64),
    /// It waits for the other queue's fence to reach the value.
    Behind(Engine, u64),
    /// It signals the fence all submissions signal, with the submission's
    /// value.
    Finish(Engine),
}

/// The order of the two queues: what each signalled, and which of the other's
/// signals it waits behind.
///
/// - A compute list waits for everything the direct queue was given before
///   it: the lists of ours that a submission's lists need (preludes, bytes
///   sent up, steps) are lists of the direct queue, so the list finds them
///   done, and so it finds whatever was sent before its submission.
/// - A direct list waits for every compute list before it, unless [`Gate`]
///   says it needs not; always for one of its own submission. A wait the gate
///   asked for is put even if the submission has no direct list to put it in
///   front of: the gate forgets that compute work once it has asked.
/// - The fence all submissions signal in order says "this one and all before
///   it have run", and all that waits for the card asks that. So once there
///   was a compute list the compute queue signals it, behind the direct
///   queue's part of the same submission: it runs the signals in their order.
///   Until then the direct queue does, as ever.
///
/// Each wait is for a signal put on the other queue before it: the queues can
/// never wait for each other in a ring.
#[derive(Clone, Default, Debug)]
pub(crate) struct Marks {
    done: [u64; 2],
    seen: [u64; 2],
    /// Whether the queue was given something since its last signal.
    ran: [bool; 2],
    /// Whether there was a compute list.
    used: bool,
}

impl Marks {
    /// `queue` signals what it was given, if it did not yet.
    fn mark(&mut self, queue: Engine, ops: &mut Vec<Op>) {
        let q = queue as usize;
        if std::mem::take(&mut self.ran[q]) {
            self.done[q] += 1;
            ops.push(Op::Done(queue, self.done[q]));
        }
    }

    /// `queue` waits for all the other was given.
    fn behind(&mut self, queue: Engine, ops: &mut Vec<Op>) {
        let other = queue.other();
        self.mark(other, ops);
        let done = self.done[other as usize];
        if done > self.seen[queue as usize] {
            self.seen[queue as usize] = done;
            ops.push(Op::Behind(queue, done));
        }
    }

    /// Something of no submission is about to go to the direct queue: what
    /// goes before it. `loose`: it needs no wait.
    pub(crate) fn before_direct(&mut self, loose: bool) -> Vec<Op> {
        let mut ops = Vec::new();
        if !loose {
            self.behind(Engine::Direct, &mut ops);
        }
        self.ran[Engine::Direct as usize] = true;
        ops
    }

    /// What [`Marks::before_direct`] was for has gone to the direct queue, or
    /// a present has: if a signal was put there in between or before, compute
    /// lists from here on come behind another one.
    pub(crate) fn sent_direct(&mut self) {
        self.ran[Engine::Direct as usize] = true;
    }

    /// A submission of lists of these queues, in order; another call begins
    /// at each place in `cuts`. `joins`: from which place on its direct lists
    /// wait for the compute lists of submissions before it (`None`: nowhere).
    pub(crate) fn submission(&mut self, engines: &[Engine], cuts: &[usize], joins: Option<usize>) -> Vec<Op> {
        let mut ops = Vec::new();
        let mut own = false;
        let mut from = 0;
        // The compute lists of submissions before it (they are signalled as
        // they are sent).
        let before = self.done[Engine::Compute as usize];
        while from < engines.len() {
            let engine = engines[from];
            let mut to = from + 1;
            while to < engines.len() && engines[to] == engine && !cuts.contains(&to) && joins != Some(to) {
                to += 1;
            }
            match engine {
                Engine::Compute => {
                    self.used = true;
                    self.behind(Engine::Compute, &mut ops);
                    own = true;
                }
                Engine::Direct if own || joins.is_some_and(|at| at <= from) => self.behind(Engine::Direct, &mut ops),
                Engine::Direct => {}
            }
            ops.push(Op::Run(engine, from, to));
            self.ran[engine as usize] = true;
            // (The compute queue's at once: the direct queue is to wait for
            // its lists alone, not for the signals behind them.)
            if engine == Engine::Compute {
                self.mark(Engine::Compute, &mut ops);
            }
            from = to;
        }
        // Asked to wait, and no direct list there to wait (compute lists
        // alone, or no compare after all): the direct queue waits here, so
        // that what comes behind, which is not asked again, does.
        if joins.is_some() && self.seen[Engine::Direct as usize] < before {
            self.seen[Engine::Direct as usize] = before;
            ops.push(Op::Behind(Engine::Direct, before));
        }
        ops
    }

    /// The submission's fence value, behind all that was sent.
    pub(crate) fn finish(&mut self, ops: &mut Vec<Op>) {
        if self.used {
            self.behind(Engine::Compute, ops);
            ops.push(Op::Finish(Engine::Compute));
        } else {
            ops.push(Op::Finish(Engine::Direct));
        }
    }
}

/// A submission's compute lists that the direct queue does not wait behind.
#[derive(Debug)]
struct Open {
    number: u64,
    /// Everything behind it waits.
    all: bool,
    compares: bool,
    /// The textures it names, and of them those it writes or moves; sorted.
    textures: Vec<usize>,
    moved: Vec<usize>,
}

/// A submission, for [`Gate::pass`].
#[derive(Clone, Copy, Default)]
pub(crate) struct Comes<'a> {
    /// Its number among the submissions started.
    pub(crate) number: u64,
    /// It has compute lists the direct queue may go on beside.
    pub(crate) opens: bool,
    /// It waits for all compute work before it, whatever that is.
    pub(crate) always: bool,
    /// If it opens: everything behind it waits for it. (Its compare is a list
    /// of the compute queue's only if not.)
    pub(crate) all: bool,
    /// It has bytes sent up to copies in the card's memory, a compare behind
    /// its lists, lists for the mirrors.
    pub(crate) sends: bool,
    pub(crate) compares: bool,
    pub(crate) mirror: bool,
    /// The host textures its lists name, and of them those it writes or
    /// moves to another state; sorted.
    pub(crate) textures: &'a [usize],
    pub(crate) moved: &'a [usize],
    /// The submissions whose writes the title's waits before it rely on;
    /// `None`: not known. A `u64::MAX`: a wait given up.
    pub(crate) waits: Option<&'a [u64]>,
}

/// Where a submission's direct lists wait for the compute work before it.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct Joins {
    /// Before the first of them, and before anything is sent up for it.
    pub(crate) head: bool,
    /// Before its compare.
    pub(crate) tail: bool,
}

/// Which submissions have to wait for compute work in the air
/// ([`Gate::pass`], in the order they are prepared, which is the order they
/// are sent).
#[derive(Default, Debug)]
pub(crate) struct Gate {
    open: Vec<Open>,
}

/// Whether two sorted lists have an entry in common.
fn meet(a: &[usize], b: &[usize]) -> bool {
    let (few, many) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    few.iter().any(|x| many.binary_search(x).is_ok())
}

impl Gate {
    /// How many submissions are open at once: past that the next one waits.
    const MOST: usize = 64;

    /// Submission `c` comes behind those passed before; `finished`: the
    /// submissions up to this number have run.
    pub(crate) fn pass(&mut self, c: &Comes, mode: Mode, finished: u64) -> Joins {
        self.open.retain(|o| o.number > finished);
        let against = |o: &Open| {
            mode == Mode::Serial
                || o.all
                || c.always
                || (c.sends && (o.compares || mode == Mode::Careful))
                || (c.mirror && mode == Mode::Careful)
                || c.waits.is_none_or(|w| w.contains(&o.number) || w.contains(&u64::MAX))
                || meet(&o.moved, c.textures)
                || meet(c.moved, &o.textures)
        };
        let head = self.open.len() >= Self::MOST || self.open.iter().any(against);
        // (A compare of its own on the compute queue is behind the others
        // there; one on the direct queue behind compute lists of its own waits
        // for all of them as it is.)
        let tail = !head && !c.opens && c.compares && self.open.iter().any(|o| o.compares);
        if head || tail {
            self.open.clear();
        }
        if c.opens {
            self.open.push(Open {
                number: c.number,
                all: c.all,
                compares: c.compares,
                textures: c.textures.to_vec(),
                moved: c.moved.to_vec(),
            });
        }
        Joins { head, tail }
    }

    /// Whether compute work is open.
    pub(crate) fn any(&self) -> bool {
        !self.open.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Engine::{Compute, Direct};

    const BOTH: u32 = 0x40 | 0x80;

    #[test]
    fn the_switch_names_its_stages_and_nothing_else_turns_it_on() {
        assert_eq!(mode_of(None), Mode::Off);
        for off in ["", "0", "on", "true", "Run"] {
            assert_eq!(mode_of(Some(off)), Mode::Off, "{off}");
        }
        assert_eq!(mode_of(Some("plan")), Mode::Plan);
        assert_eq!(mode_of(Some(" dry ")), Mode::Dry);
        assert_eq!(mode_of(Some("serial")), Mode::Serial);
        assert_eq!(mode_of(Some("careful")), Mode::Careful);
        assert_eq!((mode_of(Some("run")), mode_of(Some("1"))), (Mode::Run, Mode::Run));
        assert!(Mode::Off < Mode::Plan && Mode::Dry < Mode::Serial && Mode::Careful < Mode::Run);
    }

    /// No barrier a compute list records for the title's reads, writes and
    /// copies names a bit it may not; a texture only read is left as found.
    #[test]
    fn compute_lists_name_only_states_they_may() {
        assert_eq!(compute_state(BOTH), 0x40);
        assert_eq!(compute_state(0x80), 0x40);
        assert_eq!(compute_state(0x20 | BOTH), 0x40);
        assert_eq!((compute_state(0), compute_state(0x8), compute_state(0x800)), (0, 0x8, 0x800));
        // A render target has no compute form: kept, so that it is counted.
        assert_eq!(compute_state(0x4), 0x4);

        assert_eq!(taken_to(None, BOTH), ((BOTH, BOTH), None));
        assert_eq!(taken_to(Some((BOTH, BOTH)), BOTH), ((BOTH, BOTH), None));
        assert_eq!(taken_to(Some((BOTH, BOTH)), 0x40), ((BOTH, BOTH), None));
        // Read, then written: wanted in the compute read state from the start.
        assert_eq!(taken_to(Some((BOTH, BOTH)), 0x8), ((0x40, 0x8), Some((0x40, 0x8))));
        // Written, then read.
        assert_eq!(taken_to(Some((0x8, 0x8)), BOTH), ((0x8, 0x40), Some((0x8, 0x40))));
        assert_eq!(taken_to(Some((0x8, 0x40)), BOTH), ((0x8, 0x40), None));
        assert_eq!(taken_to(Some((0x8, 0x40)), 0x8), ((0x8, 0x8), Some((0x40, 0x8))));
        assert_eq!(taken_to(Some((0x8, 0x8)), 0x8), ((0x8, 0x8), None));
        // From a drawing state the prelude leaves it in: copied from.
        assert_eq!(taken_to(Some((BOTH, BOTH)), 0x800), ((0x40, 0x800), Some((0x40, 0x800))));

        // Any run of uses: the barriers fit together and end where the list
        // says it leaves the texture.
        let uses = [BOTH, 0x8, 0x40, 0x800, BOTH, 0x400, 0x20 | BOTH, 0x8, 0x80, 0];
        for seed in 0..uses.len().pow(4) {
            let mut entry = None;
            let mut moves: Vec<(u32, u32)> = Vec::new();
            for i in 0..4 {
                let (now, moved) = taken_to(entry, uses[seed / uses.len().pow(i) % uses.len()]);
                moves.extend(moved);
                entry = Some(now);
            }
            let (first, last) = entry.expect("used");
            let mut at = first;
            for (before, after) in moves {
                assert_eq!(before, at, "seed {seed}");
                assert_ne!(before, after, "seed {seed}");
                for state in [before, after] {
                    assert_eq!(state & !COMPUTE_STATES, 0, "seed {seed}");
                }
                at = after;
            }
            assert_eq!(at, last, "seed {seed}");
        }
    }

    /// The two queues as a card runs them: each op of a queue starts when the
    /// one before it is done and, a wait, once the value is there. Returns by
    /// op when it ended.
    fn run(ops: &[(u64, Op)], took: impl Fn(u64, Engine) -> f64) -> Vec<f64> {
        let mut free = [0.0f64; 2];
        let mut signals: [Vec<(u64, f64)>; 2] = [Vec::new(), Vec::new()];
        ops.iter()
            .map(|&(number, op)| {
                let (Op::Run(e, ..) | Op::Done(e, _) | Op::Behind(e, _) | Op::Finish(e)) = op;
                let q = e as usize;
                match op {
                    Op::Run(..) => free[q] += took(number, e),
                    Op::Done(_, value) => {
                        assert!(signals[q].last().is_none_or(|s| s.0 < value), "a fence goes up");
                        signals[q].push((value, free[q]));
                    }
                    Op::Behind(_, value) => {
                        let at = signals[1 - q].iter().find(|s| s.0 >= value);
                        free[q] = free[q].max(at.expect("signalled before it is waited for").1);
                    }
                    Op::Finish(_) => {}
                }
                free[q]
            })
            .collect()
    }

    /// Many runs of submissions of every shape: a compute list comes behind
    /// all that was sent before it, a direct one behind every compute list it
    /// has to or one before it had to, and a submission's fence value behind
    /// everything up to it.
    #[test]
    fn the_queues_keep_the_order_whatever_the_lists_take() {
        let shapes: [&[Engine]; 6] = [
            &[Direct],
            &[Direct, Compute],
            &[Direct, Direct, Direct],
            &[Direct, Compute, Direct, Compute],
            &[Compute],
            &[Direct, Compute, Compute, Direct],
        ];
        let joins = [Some(0), None, Some(1), Some(2)];
        let mut dice = 0x9E37_79B9_7F4A_7C15u64;
        let mut roll = |n: usize| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            (dice % n as u64) as usize
        };
        for _ in 0..400 {
            let mut marks = Marks::default();
            let mut ops: Vec<(u64, Op)> = Vec::new();
            // Per submission: what may overlap, and the times its lists take.
            let mut joined = Vec::new();
            let mut times = Vec::new();
            for number in 0..12u64 {
                let shape = shapes[roll(shapes.len())];
                let at = joins[roll(joins.len())];
                let cuts: &[usize] = if roll(2) == 0 { &[1] } else { &[] };
                let mut own = marks.submission(shape, cuts, at);
                marks.finish(&mut own);
                ops.extend(own.into_iter().map(|op| (number, op)));
                joined.push(at);
                times.push([roll(5) as f64 + 1.0, roll(5) as f64 + 1.0]);
            }
            let took = |n: u64, e: Engine| times[n as usize][e as usize];
            let ends = run(&ops, took);
            let mut finishes = 0.0f64;
            for (i, &(number, op)) in ops.iter().enumerate() {
                match op {
                    Op::Run(engine, from, _) => {
                        let start = ends[i] - took(number, engine);
                        for (j, &(other, before)) in ops[..i].iter().enumerate() {
                            let Op::Run(e, ..) = before else { continue };
                            // (One between that was asked to wait, whatever
                            // lists it had, waited for all that come behind.)
                            let asked = |k: usize| joined[k].is_some() && other < k as u64;
                            let must = e == engine
                                || engine == Compute
                                || other == number
                                || joined[number as usize].is_some_and(|at| at <= from)
                                || (0..number as usize).any(asked);
                            assert!(!must || start >= ends[j], "{number} {op:?} behind {other} {before:?}: {ops:?}");
                        }
                    }
                    Op::Finish(_) => {
                        assert!(ends[i] >= finishes, "in order");
                        finishes = ends[i];
                        let all = ops[..i].iter().zip(&ends).filter(|((_, o), _)| matches!(o, Op::Run(..)));
                        assert!(all.map(|(_, e)| *e).fold(0.0, f64::max) <= ends[i]);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Without a compute list nothing changes: one call, one signal of the
    /// direct queue's. With one, the direct queue goes on beside it.
    #[test]
    fn the_direct_queue_alone_is_as_before_and_goes_on_beside_compute_lists() {
        let mut marks = Marks::default();
        let mut ops = marks.submission(&[Direct, Direct], &[], Some(0));
        marks.finish(&mut ops);
        assert_eq!(ops, [Op::Run(Direct, 0, 2), Op::Finish(Direct)]);
        let mut ops = marks.submission(&[Direct, Compute], &[], Some(0));
        marks.finish(&mut ops);
        assert_eq!(
            ops,
            [
                Op::Run(Direct, 0, 1),
                Op::Done(Direct, 1),
                Op::Behind(Compute, 1),
                Op::Run(Compute, 1, 2),
                Op::Done(Compute, 1),
                Op::Finish(Compute),
            ]
        );
        // Beside it, with its compare behind it.
        let mut ops = marks.submission(&[Direct, Direct, Direct], &[], Some(2));
        marks.finish(&mut ops);
        assert_eq!(
            ops,
            [
                Op::Run(Direct, 0, 2),
                Op::Behind(Direct, 1),
                Op::Run(Direct, 2, 3),
                Op::Done(Direct, 2),
                Op::Behind(Compute, 2),
                Op::Finish(Compute),
            ]
        );
        // Anything else that goes to the direct queue: behind it once.
        assert_eq!(marks.before_direct(false), []);
        let mut ops = marks.submission(&[Compute], &[], None);
        assert_eq!(ops[..2], [Op::Done(Direct, 3), Op::Behind(Compute, 3)]);
        ops.clear();
        assert_eq!(marks.before_direct(true), []);
        assert_eq!(marks.before_direct(false), [Op::Behind(Direct, 2)]);
        assert_eq!(marks.before_direct(false), []);
        // Something is sent to the direct queue by one thread while another
        // sends a submission in between: compute lists come behind it too.
        let between = marks.submission(&[Compute], &[], None);
        assert_eq!(between[..2], [Op::Done(Direct, 4), Op::Behind(Compute, 4)]);
        assert_eq!(marks.submission(&[Compute], &[], None)[0], Op::Run(Compute, 0, 1));
        marks.sent_direct();
        let behind = marks.submission(&[Compute], &[], None);
        assert_eq!(behind[..2], [Op::Done(Direct, 5), Op::Behind(Compute, 5)]);
    }

    /// A present on the direct queue, which frame generation holds until it
    /// has read the title's textures: compute lists come behind it too.
    #[test]
    fn compute_lists_come_behind_a_present() {
        let mut marks = Marks::default();
        let mut ops = marks.submission(&[Direct, Compute], &[], None);
        marks.finish(&mut ops);
        // Its copy, with its fence value; then the call.
        let mut copy = marks.submission(&[Direct], &[], Some(0));
        marks.finish(&mut copy);
        marks.sent_direct();
        assert_eq!(marks.submission(&[Compute], &[], None)[..2], [Op::Done(Direct, 3), Op::Behind(Compute, 3)]);
        assert_eq!(marks.submission(&[Compute], &[], None)[0], Op::Run(Compute, 0, 1));
    }

    fn comes(number: u64) -> Comes<'static> {
        Comes { number, waits: Some(&[]), ..Comes::default() }
    }

    fn opened(open: Comes) -> Gate {
        let mut gate = Gate::default();
        gate.pass(&Comes { opens: true, ..open }, Mode::Run, 0);
        assert!(gate.any());
        gate
    }

    #[test]
    fn nothing_shared_goes_on_beside_and_each_reason_stops_it() {
        let free = Joins::default();
        let head = Joins { head: true, tail: false };
        let (t, u) = ([1usize, 5], [5usize]);
        let c = comes(2);
        assert_eq!(opened(comes(1)).pass(&c, Mode::Run, 0), free);
        // Nothing open: nothing waits, whatever it is.
        assert_eq!(Gate::default().pass(&Comes { always: true, waits: None, ..c }, Mode::Run, 0), free);
        // It has run.
        assert_eq!(opened(comes(1)).pass(&Comes { always: true, ..c }, Mode::Run, 1), free);
        assert_eq!(opened(comes(1)).pass(&Comes { always: true, ..c }, Mode::Run, 0), head);
        assert_eq!(opened(Comes { all: true, ..comes(1) }).pass(&c, Mode::Run, 0), head);
        assert_eq!(opened(comes(1)).pass(&c, Mode::Serial, 0), head);
        // The title's waits: for it, for another, unknown, given up.
        assert_eq!(opened(comes(1)).pass(&Comes { waits: Some(&[7, 1]), ..c }, Mode::Run, 0), head);
        assert_eq!(opened(comes(1)).pass(&Comes { waits: Some(&[7]), ..c }, Mode::Run, 0), free);
        assert_eq!(opened(comes(1)).pass(&Comes { waits: None, ..c }, Mode::Run, 0), head);
        assert_eq!(opened(comes(1)).pass(&Comes { waits: Some(&[u64::MAX]), ..c }, Mode::Run, 0), head);
        // Textures: both only read, the one writes, the other does.
        let reads = || opened(Comes { textures: &t, ..comes(1) });
        assert_eq!(reads().pass(&Comes { textures: &u, ..c }, Mode::Run, 0), free);
        assert_eq!(reads().pass(&Comes { textures: &u, moved: &u, ..c }, Mode::Run, 0), head);
        let writes = || opened(Comes { textures: &t, moved: &u, ..comes(1) });
        assert_eq!(writes().pass(&Comes { textures: &u, ..c }, Mode::Run, 0), head);
        assert_eq!(writes().pass(&Comes { textures: &[1], ..c }, Mode::Run, 0), free);
        // Bytes sent up.
        let sends = Comes { sends: true, mirror: true, ..c };
        assert_eq!(opened(comes(1)).pass(&sends, Mode::Run, 0), free);
        assert_eq!(opened(comes(1)).pass(&sends, Mode::Careful, 0), head);
        assert_eq!(opened(comes(1)).pass(&Comes { mirror: true, ..c }, Mode::Careful, 0), head);
        assert_eq!(opened(Comes { compares: true, ..comes(1) }).pass(&sends, Mode::Run, 0), head);
    }

    #[test]
    fn a_compare_waits_for_the_compute_queues_compares() {
        let compares = |n| Comes { compares: true, ..comes(n) };
        let mut gate = opened(compares(1));
        assert_eq!(gate.pass(&compares(2), Mode::Run, 0), Joins { head: false, tail: true });
        // The direct queue is behind it from there on.
        assert!(!gate.any());
        let mut gate = opened(comes(1));
        assert_eq!(gate.pass(&compares(2), Mode::Run, 0), Joins::default());
        // Its own on the compute queue: behind it there.
        let mut gate = opened(compares(1));
        assert_eq!(gate.pass(&Comes { opens: true, ..compares(2) }, Mode::Run, 0), Joins::default());
        assert!(gate.any());
    }

    /// What the gate takes off its list the direct queue is behind from there
    /// on, whatever lists the submission turns out to have.
    #[test]
    fn a_wait_is_put_where_the_submission_has_no_direct_list_for_it() {
        let (mut gate, mut marks) = (Gate::default(), Marks::default());
        let mut send = |c: &Comes, lists: &[Engine]| {
            let joins = match gate.pass(c, Mode::Run, 0) {
                Joins { head: true, .. } => Some(0),
                Joins { tail: true, .. } => Some(lists.len()),
                _ => None,
            };
            let mut ops = marks.submission(lists, &[], joins);
            marks.finish(&mut ops);
            ops
        };
        let first = Comes { opens: true, textures: &[1, 2], moved: &[1, 2], ..comes(1) };
        assert_eq!(send(&first, &[Direct, Compute])[4], Op::Done(Compute, 1));
        // Compute lists alone, which read what the first wrote as it left it:
        // the direct queue waits for the first, not for these.
        assert_eq!(
            send(&Comes { opens: true, textures: &[1], ..comes(2) }, &[Compute]),
            [Op::Run(Compute, 0, 1), Op::Done(Compute, 2), Op::Behind(Direct, 1), Op::Finish(Compute)]
        );
        // Moves the other texture the first wrote, and the title has it wait
        // for the first: the direct queue is behind that already.
        let third = Comes { textures: &[2], moved: &[2], waits: Some(&[1]), ..comes(3) };
        assert_eq!(send(&third, &[Direct])[0], Op::Run(Direct, 0, 1));
        // A compare that was to wait and is not there after all.
        let mut marks = Marks::default();
        marks.submission(&[Direct, Compute], &[], None);
        assert_eq!(marks.submission(&[Direct], &[], Some(1)), [Op::Run(Direct, 0, 1), Op::Behind(Direct, 1)]);
        assert_eq!(marks.submission(&[Direct], &[], Some(1)), [Op::Run(Direct, 0, 1)]);
    }

    #[test]
    fn what_waited_is_behind_and_what_opens_stays_open() {
        let mut gate = opened(comes(1));
        assert_eq!(gate.pass(&Comes { opens: true, ..comes(2) }, Mode::Run, 0), Joins::default());
        assert!(gate.pass(&Comes { waits: Some(&[1]), ..comes(3) }, Mode::Run, 0).head);
        // Behind both: the second needs no wait any more.
        assert_eq!(gate.pass(&Comes { waits: Some(&[2]), ..comes(4) }, Mode::Run, 0), Joins::default());
        // Not more than so many at once.
        for n in 0..Gate::MOST as u64 {
            assert!(!gate.pass(&Comes { opens: true, ..comes(10 + n) }, Mode::Run, 0).head);
        }
        assert!(gate.pass(&comes(200), Mode::Run, 0).head);
        assert!(!gate.any());
    }
}
