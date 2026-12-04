//! Which program hung the card (`VICTORY_D3D12_DRED`, off by default).
//!
//! A card that stops answering (0x887A0006) leaves no address and no name: the
//! log said only that the last whole frame's submissions were not finished.
//! Here each list of ours keeps, while one of two modes is on, a short record
//! of the programs it binds, and the report of a removed device
//! (`crate::host::log_removal_context`) reads it.
//!
//! - `light` ([`Mode::Light`]): the system's own breadcrumbs, one after every
//!   command, and the faulting address. At each program bound the list also
//!   gets a marker. The k-th marker among the breadcrumbs is the k-th
//!   program of the list's record, so the report names the program exactly,
//!   with no text made while recording. Costs frame time: for hunting.
//! - `marks` ([`Mode::Marks`]): no breadcrumbs. The card itself writes small
//!   numbers into a buffer of ours ([`Buffer`]) as it goes through a list: at
//!   its start and end, where the compute program changes, before each
//!   indirect dispatch, where the mesh program changes, and at every eighth
//!   change of another graphics program. For play.
//!
//! # What a mark says
//!
//! A mark is two writes (`WriteBufferImmediate`). The one "in" is done when the
//! card has begun everything before it; the one "out" when it has finished
//! everything before it. So a list whose "out" is at mark 5 and whose "in" is
//! at mark 8 has finished everything before mark 5, not everything between
//! marks 5 and 6, and has begun what follows mark 8. The program that hangs is
//! among those between 5 and 6. Lists overlap on the card, so several may be
//! between their marks: the first of them in order is the one to look at.
//!
//! The buffer lies over memory this process took itself
//! (`OpenExistingHeapFromAddress`): it is there after the device is gone.
//!
//! No list of ours has render passes or bundles (D3D12 takes marks in neither
//! of the ways they would be needed), so marks may go between any two commands.
//!
//! # The rest of the report (`light`, `marks`; with `faults` nothing of this)
//!
//! Which submission was the first one not finished, where it stood in its
//! frame and which lists it held; for each queue and fence of ours the last
//! value the card reached, the last one sent and the waits of the direct queue
//! not met; and the last three looks at the card's memory. A removed device
//! says of every fence that it reached `u64::MAX`, so a thread looks at them
//! every few milliseconds and keeps the last true value.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::sync::atomic::{
    AtomicBool, AtomicU32, AtomicU64,
    Ordering::{AcqRel, Acquire, Relaxed, Release},
};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::pipeline::Shader;

/// What `VICTORY_D3D12_DRED` asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    /// Nothing (unset, `0`, and anything else in builds without diagnostics).
    Off,
    /// The faulting address alone (`faults`, what the launcher sets): nothing
    /// is counted, kept or watched here.
    Faults,
    /// Breadcrumbs, the faulting address and the programs (`light`).
    Light,
    /// Our own marks, the faulting address and the programs (`marks`).
    Marks,
    /// Breadcrumbs with a text for every command (any other value, diagnostics
    /// builds).
    Full,
}

fn mode_of(value: Option<&str>, diagnostics: bool) -> Mode {
    match value.map(str::trim) {
        None | Some("0") => Mode::Off,
        Some("faults") => Mode::Faults,
        Some("light") => Mode::Light,
        Some("marks") => Mode::Marks,
        Some(_) if diagnostics => Mode::Full,
        Some(_) => Mode::Off,
    }
}

/// The mode, read once.
#[inline]
pub(crate) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let value = std::env::var_os("VICTORY_D3D12_DRED");
        mode_of(
            value.as_deref().map(|v| v.to_string_lossy()).as_deref(),
            cfg!(feature = "diagnostics"),
        )
    })
}

/// Whether lists keep a record of their programs.
#[inline]
fn noting() -> bool {
    matches!(mode(), Mode::Light | Mode::Marks)
}

/// Whether submissions, fences and the card's memory are kept for the report
/// in `mode`. Not with `faults`: it is on in every normal launch, and the
/// watching thread and the lock at each signal are not measured.
const fn watches(mode: Mode) -> bool {
    matches!(mode, Mode::Light | Mode::Marks | Mode::Full)
}

/// [`watches`] of the mode there is.
#[inline]
pub(crate) fn watching() -> bool {
    watches(mode())
}

/// Something said once, by the first thread that comes. The others wait until
/// it is said: each of them ends the process when it goes on, and what was
/// still to be said would be lost.
pub(crate) struct SaidOnce {
    /// The first thread's number (0: none came yet).
    by: AtomicU32,
    done: AtomicBool,
}

impl SaidOnce {
    pub(crate) const fn new() -> SaidOnce {
        SaidOnce {
            by: AtomicU32::new(0),
            done: AtomicBool::new(false),
        }
    }

    /// Runs `say` on the first thread that comes (`thread`: its number). Any
    /// other waits until that is done, `most` at the longest; the first one,
    /// coming again out of `say`, does not.
    pub(crate) fn say(&self, thread: u32, most: Duration, say: impl FnOnce()) {
        match self.by.compare_exchange(0, thread, AcqRel, Acquire) {
            Ok(_) => {
                say();
                self.done.store(true, Release);
            }
            Err(first) if first == thread => {}
            Err(_) => {
                let start = Instant::now();
                while !self.done.load(Acquire) && start.elapsed() < most {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        }
    }
}

/// How long a failing thread waits for another that is saying why the device
/// went (`VICTORY_REMOVAL_WAIT_MS`, 3000; 0: not at all, as before). Read only
/// when the device is gone.
pub(crate) fn removal_wait() -> Duration {
    removal_wait_of(std::env::var("VICTORY_REMOVAL_WAIT_MS").ok().as_deref())
}

fn removal_wait_of(value: Option<&str>) -> Duration {
    let ms = value
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(3_000u64);
    Duration::from_millis(ms.min(10_000))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// The programs.

/// A pipeline's number in [`PROGRAMS`], given at its first use in a list that
/// keeps a record.
#[derive(Default)]
pub(crate) struct Id(OnceLock<u32>);

impl Id {
    /// The number; `shaders`: the pipeline's, asked for once.
    pub(crate) fn of(&self, shaders: impl FnOnce() -> Vec<Arc<Shader>>) -> u32 {
        *self.0.get_or_init(|| {
            let mut all = lock(&PROGRAMS);
            all.push(shaders());
            all.len() as u32 - 1
        })
    }
}

/// The shaders of each pipeline with a number. (Containers are never let go,
/// so this keeps nothing alive that would go.)
static PROGRAMS: Mutex<Vec<Vec<Arc<Shader>>>> = Mutex::new(Vec::new());

/// What of ours a list runs, for the record.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Own {
    /// The check of one execution's indirect arguments.
    ArgumentCheck,
    /// The check of a group of them.
    ArgumentChecks,
    /// Work on ray tracing structures.
    RayTracing,
    /// The upscaler's own passes.
    Upscaler,
    /// The stand-in for the indirect light.
    Ambient,
    /// The picture's copy and what is drawn over it, ahead of a present.
    Present,
    /// Copies of title memory done on the card.
    Steps,
    /// A depth image brought up to date with the copy of it that shaders
    /// write, or the other way.
    DepthTwin,
    /// The light added to a mirror's view.
    Mirror,
}

/// The numbers of [`Own`] lie above all pipelines'.
const OWN: u32 = 0xffff_0000;

const OWNS: [(Own, &str); 9] = [
    (Own::ArgumentCheck, "ours: check of indirect arguments"),
    (
        Own::ArgumentChecks,
        "ours: check of a group of indirect arguments",
    ),
    (Own::RayTracing, "ours: ray tracing structures"),
    (Own::Upscaler, "ours: upscaler"),
    (Own::Ambient, "ours: stand-in for indirect light"),
    (Own::Present, "ours: picture for the present"),
    (Own::Steps, "ours: copies of title memory"),
    (Own::DepthTwin, "ours: copy of a depth image"),
    (Own::Mirror, "ours: light in a mirror's view"),
];

impl Own {
    fn id(self) -> u32 {
        OWN + self as u32
    }
}

/// A program's text: for each shader its stage, the first four digits of its
/// hash and its own name, if it has one.
fn program(id: u32) -> String {
    if let Some((_, text)) = id.checked_sub(OWN).and_then(|n| OWNS.get(n as usize)) {
        return (*text).to_owned();
    }
    let shaders = lock(&PROGRAMS)
        .get(id as usize)
        .cloned()
        .unwrap_or_default();
    let mut text = String::new();
    for s in &shaders {
        let digits: String = s.hash.chars().take(4).collect();
        let _ = write!(
            text,
            "{}{} {digits}",
            if text.is_empty() { "" } else { " + " },
            s.stage
        );
        if let Some(name) = s.program_name() {
            let _ = write!(text, " {name}");
        }
    }
    if text.is_empty() {
        "a program without a name".to_owned()
    } else {
        text
    }
}

/// The program's own name in a container, as the title's compiler left it
/// (`CS_Name_` with eight digits and `_Wrapped`, which are left out here).
pub(crate) fn program_name(container: &[u8]) -> Option<String> {
    const END: &[u8] = b"_Wrapped";
    let end = container.windows(END.len()).position(|w| w == END)?;
    let from = container[..end]
        .iter()
        .rposition(|b| !b.is_ascii_alphanumeric() && *b != b'_')
        .map_or(0, |at| at + 1);
    let name = std::str::from_utf8(&container[from..end]).ok()?;
    let name = match name.rsplit_once('_') {
        Some((name, digits))
            if digits.len() == 8 && digits.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            name
        }
        _ => name,
    };
    (!name.is_empty() && name.len() < 128).then(|| name.to_owned())
}

// A list's record.

/// The last entry that is the title's own.
fn last_bound(notes: &[Note]) -> Option<Note> {
    notes.iter().rev().find(|n| n.what != What::Own).copied()
}

/// What kind of thing an entry of a record is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum What {
    Compute,
    Graphics,
    Mesh,
    /// An indirect dispatch with the program bound already.
    Indirect,
    Own,
}

impl What {
    pub(crate) fn bound(compute: bool, mesh: bool) -> What {
        match (compute, mesh) {
            (true, _) => What::Compute,
            (_, true) => What::Mesh,
            _ => What::Graphics,
        }
    }
}

/// One entry: a program bound (or an indirect dispatch) and the last mark at
/// or before it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Note {
    program: u32,
    mark: u16,
    what: What,
    /// The mark is its own: nothing else lies between.
    marked: bool,
}

/// The mark at a list's end; the one at its start is 1.
const END: u16 = u16::MAX;
/// The marks ahead of and behind the checks of arguments in the list of copies
/// and state changes ahead of a list (`VICTORY_INDIRECT_BATCH_FRONT`).
const CHECKS: u16 = 2;
const CHECKED: u16 = 3;
/// Changes of a graphics program from one mark to the next.
const GRAPHICS_EACH: u8 = 8;

/// A list's recording.
#[derive(Default, Debug)]
struct Recording {
    /// Told apart from the one before it on the same list by this (never 0).
    number: u16,
    /// The last mark recorded.
    mark: u16,
    closed: bool,
    graphics: u8,
    notes: Vec<Note>,
    /// The lists whose arguments are checked ahead of this one.
    checks: Vec<u32>,
}

fn next_number(number: u16) -> u16 {
    number.checked_add(1).unwrap_or(1)
}

/// What the card writes for mark `mark` of recording `number`.
fn value(number: u16, mark: u16) -> u32 {
    u32::from(number) << 16 | u32::from(mark)
}

impl Recording {
    fn begin(&mut self) {
        self.number = next_number(self.number);
        self.mark = 1;
        self.closed = false;
        self.graphics = 0;
        self.notes.clear();
        self.checks.clear();
    }

    /// Notes a program, and gives the mark to record, if one is due and `ask`
    /// grants it (it is asked only then).
    fn note(&mut self, what: What, program: u32, ask: impl FnOnce() -> bool) -> Option<u16> {
        let due = match what {
            // (The program was bound, with a mark, and nothing ran since.)
            What::Indirect => {
                if let Some(last) = self.notes.last_mut()
                    && last.marked
                    && last.program == program
                    && last.what == What::Compute
                {
                    last.what = What::Indirect;
                    return None;
                }
                true
            }
            What::Compute | What::Mesh => true,
            What::Graphics => {
                // (It goes back to 0 only with a mark: a frame without any
                // left lets it run up to the end.)
                self.graphics = self.graphics.saturating_add(1);
                self.graphics >= GRAPHICS_EACH
            }
            What::Own => program == Own::Upscaler.id() || program == Own::RayTracing.id(),
        };
        let marked = due && self.mark < END - 1 && ask();
        if marked {
            self.mark += 1;
            self.graphics = 0;
        }
        self.notes.push(Note {
            program,
            mark: self.mark,
            what,
            marked,
        });
        marked.then_some(self.mark)
    }

    /// The entries after mark `mark` and before the next.
    fn after(&self, mark: u16) -> &[Note] {
        let from = self.notes.partition_point(|n| n.mark < mark);
        let to = self.notes.partition_point(|n| n.mark <= mark);
        &self.notes[from..to]
    }

    /// The entries after marks `from` to `to`.
    fn between(&self, from: u16, to: u16) -> &[Note] {
        let a = self.notes.partition_point(|n| n.mark < from);
        let b = self.notes.partition_point(|n| n.mark <= to);
        &self.notes[a..b.max(a)]
    }
}

/// How far the card came in a list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Progress {
    NotStarted,
    /// Everything before mark `done` is finished (0: the list's start is not
    /// reached by that), mark `reached` is begun.
    Running {
        done: u16,
        reached: u16,
    },
    Finished,
}

/// The progress of recording `number` by the two words the card wrote.
fn progress([began, ended]: [u32; 2], number: u16) -> Progress {
    let mark = |word: u32| (word >> 16 == u32::from(number)).then_some((word & 0xffff) as u16);
    match (mark(began), mark(ended)) {
        (_, Some(END)) => Progress::Finished,
        (None, None) => Progress::NotStarted,
        (began, ended) => {
            let done = ended.unwrap_or(0);
            Progress::Running {
                done,
                reached: began.unwrap_or(done).max(done),
            }
        }
    }
}

/// The places of the buffer: those given back (with the number their last
/// recording had) before new ones.
#[derive(Default)]
struct Places {
    next: u32,
    free: Vec<(u32, u16)>,
}

impl Places {
    fn take(&mut self, most: u32) -> Option<(u32, u16)> {
        if let Some(place) = self.free.pop() {
            return Some(place);
        }
        let at = self.next;
        (at < most).then(|| {
            self.next += 1;
            (at, 0)
        })
    }
}

static PLACES: Mutex<Places> = Mutex::new(Places {
    next: 0,
    free: Vec::new(),
});

/// The record of a list of ours.
pub(crate) struct ListBook {
    id: u32,
    /// Its place in the buffer (`marks`).
    place: Option<u32>,
    state: Mutex<Recording>,
}

static LISTS: Mutex<Option<HashMap<u32, Weak<ListBook>>>> = Mutex::new(None);

impl ListBook {
    /// A new list's; `None` without a mode that needs one.
    pub(crate) fn new() -> Option<Arc<ListBook>> {
        if !noting() && mode() != Mode::Full {
            return None;
        }
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let id = NUMBER.fetch_add(1, Relaxed);
        let mut state = Recording::default();
        let place =
            buffer()
                .and_then(|_| lock(&PLACES).take(PLACES_MOST))
                .map(|(place, number)| {
                    state.number = number;
                    place
                });
        let book = Arc::new(ListBook {
            id,
            place,
            state: Mutex::new(state),
        });
        let mut all = lock(&LISTS);
        let all = all.get_or_insert_with(HashMap::new);
        if id.is_multiple_of(256) {
            all.retain(|_, l| l.strong_count() > 0);
        }
        all.insert(id, Arc::downgrade(&book));
        Some(book)
    }

    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    /// The list is open and empty: a new recording begins.
    pub(crate) fn opened(&self, list: &ID3D12GraphicsCommandList) {
        let number = {
            let mut s = lock(&self.state);
            s.begin();
            s.number
        };
        self.write(list, 0, value(number, 1));
    }

    /// The list is about to be closed.
    pub(crate) fn closing(&self, list: &ID3D12GraphicsCommandList) {
        let number = {
            let mut s = lock(&self.state);
            s.closed = true;
            s.number
        };
        self.write(list, 0, value(number, END));
    }

    /// What was recorded is gone, and the list is closed empty.
    pub(crate) fn emptied(&self) {
        let mut s = lock(&self.state);
        s.notes.clear();
        s.mark = 0;
    }

    /// A program was bound.
    pub(crate) fn bound(&self, list: &ID3D12GraphicsCommandList, what: What, program: u32) {
        self.note(list, what, program);
    }

    /// An indirect dispatch of the program bound is about to be recorded.
    pub(crate) fn indirect(&self, list: &ID3D12GraphicsCommandList, program: u32) {
        // (The breadcrumbs count it themselves.)
        if mode() == Mode::Marks {
            self.note(list, What::Indirect, program);
        }
    }

    /// Passes of ours are about to be recorded.
    pub(crate) fn own(&self, list: &ID3D12GraphicsCommandList, what: Own) {
        self.note(list, What::Own, what.id());
    }

    /// Passes of ours were recorded that left the title's program bound: what
    /// comes next is that program's again. (Only `light` needs to be told: with
    /// `marks` the program stands before the pass, under the same mark.)
    pub(crate) fn own_over(&self, list: &ID3D12GraphicsCommandList) {
        if mode() != Mode::Light {
            return;
        }
        let bound = last_bound(&lock(&self.state).notes);
        if let Some(n) = bound {
            self.note(list, n.what, n.program);
        }
    }

    fn note(&self, list: &ID3D12GraphicsCommandList, what: What, program: u32) {
        match mode() {
            Mode::Light => {
                lock(&self.state).notes.push(Note {
                    program,
                    mark: 0,
                    what,
                    marked: true,
                });
                // The same text each time: the place among the breadcrumbs is
                // all that is needed.
                const UNICODE: u32 = 0;
                static TEXT: [u16; 2] = [b'p' as u16, 0];
                // SAFETY: an open list; the marker is copied when recorded.
                unsafe {
                    list.SetMarker(
                        UNICODE,
                        Some(TEXT.as_ptr().cast()),
                        size_of_val(&TEXT) as u32,
                    )
                };
            }
            Mode::Marks if self.place.is_some() => {
                let (mark, number) = {
                    let mut s = lock(&self.state);
                    (s.note(what, program, granted), s.number)
                };
                if let Some(mark) = mark {
                    self.write(list, 0, value(number, mark));
                }
            }
            _ => {}
        }
    }

    /// The list of copies and state changes ahead of this one begins or ends.
    pub(crate) fn prelude(&self, list: &ID3D12GraphicsCommandList, ends: bool) {
        if self.place.is_some() {
            let number = lock(&self.state).number;
            self.write(list, 8, value(number, if ends { END } else { 1 }));
        }
    }

    /// In it, the checks of the arguments of `lists` (their numbers) begin.
    pub(crate) fn checks_begin(&self, list: &ID3D12GraphicsCommandList, lists: &[u32]) {
        if self.place.is_some() {
            let number = {
                let mut s = lock(&self.state);
                s.checks = lists.to_vec();
                s.number
            };
            self.write(list, 8, value(number, CHECKS));
        }
    }

    /// They end.
    pub(crate) fn checks_end(&self, list: &ID3D12GraphicsCommandList) {
        if self.place.is_some() {
            let number = lock(&self.state).number;
            self.write(list, 8, value(number, CHECKED));
        }
    }

    fn write(&self, list: &ID3D12GraphicsCommandList, at: u64, value: u32) {
        if let (Some(place), Some(buffer)) = (self.place, buffer()) {
            buffer.write(list, place, at, value);
        }
    }

    /// The recording's number, for the book of submissions.
    fn number(&self) -> u16 {
        lock(&self.state).number
    }

    /// How far the card came in the list and in the one ahead of it; `None`
    /// without marks.
    fn progress(&self, number: u16) -> Option<[Progress; 2]> {
        let words = buffer()?.words(self.place?);
        Some([
            progress([words[0], words[1]], number),
            progress([words[2], words[3]], number),
        ])
    }
}

impl Drop for ListBook {
    fn drop(&mut self) {
        if let Some(place) = self.place {
            let number = lock(&self.state).number;
            lock(&PLACES).free.push((place, number));
        }
    }
}

fn list_book(id: u32) -> Option<Arc<ListBook>> {
    lock(&LISTS).as_ref()?.get(&id)?.upgrade()
}

/// The number in the name of a list of ours ("victory host list 7", which the
/// debug layer ends with a note of its own in brackets).
pub(crate) fn list_number(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("victory host list ")?;
    let digits = rest.split(' ').next()?;
    (rest.len() == digits.len() || rest[digits.len()..].starts_with(" ("))
        .then(|| digits.parse().ok())
        .flatten()
}

// The marks a frame.

/// The most marks a frame, past those at the start and end of lists
/// (`VICTORY_D3D12_DRED_MARKS`, 0 to 20,000).
fn marks_most() -> u32 {
    static MOST: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MOST.get_or_init(|| marks_most_of(std::env::var("VICTORY_D3D12_DRED_MARKS").ok().as_deref()))
}

fn marks_most_of(value: Option<&str>) -> u32 {
    value.and_then(|v| v.trim().parse::<u32>().ok()).map_or(2_000, |n| n.min(20_000))
}

/// Keeps the marks of a frame under a number: when a frame asked for more,
/// the next one gets every second, third and so on, spread over all of it.
#[derive(Debug)]
struct Pace {
    frame: u64,
    asked: u32,
    given: u32,
    every: u32,
}

impl Pace {
    const fn new() -> Pace {
        Pace {
            frame: 0,
            asked: 0,
            given: 0,
            every: 1,
        }
    }

    fn ask(&mut self, frame: u64, most: u32) -> bool {
        if frame != self.frame {
            *self = Pace {
                frame,
                asked: 0,
                given: 0,
                every: self.asked.div_ceil(most).max(1),
            };
        }
        self.asked += 1;
        let given = self.asked.is_multiple_of(self.every) && self.given < most;
        self.given += u32::from(given);
        given
    }
}

static PACE: Mutex<Pace> = Mutex::new(Pace::new());

fn granted() -> bool {
    marks_most() > 0 && lock(&PACE).ask(crate::frame::current(), marks_most())
}

// The buffer the card writes.

/// Bytes of a list's place: the words "in" and "out" of the list, then those
/// of the list ahead of it.
const PLACE: u64 = 16;
const PLACES_MOST: u32 = 16_384;

struct Buffer {
    gpu: u64,
    cpu: usize,
    /// Over memory of this process's own (else read-back memory of D3D12's).
    own: bool,
    _resource: ID3D12Resource,
    _heap: Option<ID3D12Heap>,
}

// SAFETY: D3D12 objects are free-threaded; the memory is only read here.
unsafe impl Send for Buffer {}
// SAFETY: as above.
unsafe impl Sync for Buffer {}

static BUFFER: OnceLock<Option<Buffer>> = OnceLock::new();

fn buffer() -> Option<&'static Buffer> {
    BUFFER.get()?.as_ref()
}

impl Buffer {
    fn make(device: &ID3D12Device) -> windows::core::Result<Buffer> {
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
        // SAFETY: writes `options` of the given size.
        unsafe {
            device.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS3,
                (&raw mut options).cast(),
                size_of_val(&options) as u32,
            )?;
        }
        let both = D3D12_COMMAND_LIST_SUPPORT_FLAG_DIRECT | D3D12_COMMAND_LIST_SUPPORT_FLAG_COMPUTE;
        if !options.WriteBufferImmediateSupportFlags.contains(both) {
            return Err(windows::Win32::Foundation::E_NOTIMPL.into());
        }
        Self::over_own_memory(device).or_else(|e| {
            tracing::warn!(error = %e, "marks of where the card is: no memory of our own for them, read-back memory instead");
            Self::read_back(device)
        })
    }

    const BYTES: usize = PLACE as usize * PLACES_MOST as usize;

    fn over_own_memory(device: &ID3D12Device) -> windows::core::Result<Buffer> {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };
        /// High addresses first, away from the title's.
        const MEM_TOP_DOWN: u32 = 0x0010_0000;
        // SAFETY: new memory, the system's choice of address; never freed
        // once a heap is open over it.
        let at = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                Self::BYTES,
                MEM_RESERVE | MEM_COMMIT | MEM_TOP_DOWN,
                PAGE_READWRITE,
            )
        };
        if at.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        let made = crate::inplace::open(device, crate::inplace::From::Region(at as usize))
            .and_then(|heap| {
                crate::inplace::place(device, &heap, 0, Self::BYTES as u64).map(|b| (heap, b))
            });
        match made {
            Ok((heap, resource)) => Ok(Buffer {
                // SAFETY: a live buffer.
                gpu: unsafe { resource.GetGPUVirtualAddress() },
                cpu: at as usize,
                own: true,
                _resource: resource,
                _heap: Some(heap),
            }),
            Err(e) => {
                // SAFETY: taken above; nothing lies over it.
                unsafe { VirtualFree(at, 0, MEM_RELEASE) };
                Err(e)
            }
        }
    }

    fn read_back(device: &ID3D12Device) -> windows::core::Result<Buffer> {
        let mut made: Option<ID3D12Resource> = None;
        let mut data = std::ptr::null_mut();
        // SAFETY: plain creation; mapped for as long as the process lives.
        unsafe {
            device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_READBACK,
                    ..Default::default()
                },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: Self::BYTES as u64,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut made,
            )?;
        }
        let resource = made.ok_or_else(windows::core::Error::empty)?;
        // SAFETY: as above.
        unsafe { resource.Map(0, None, Some(&mut data))? };
        Ok(Buffer {
            // SAFETY: a live buffer.
            gpu: unsafe { resource.GetGPUVirtualAddress() },
            cpu: data as usize,
            own: false,
            _resource: resource,
            _heap: None,
        })
    }

    /// Records the mark's two writes at `at` of a place.
    fn write(&self, list: &ID3D12GraphicsCommandList, place: u32, at: u64, value: u32) {
        let Ok(list) = list.cast::<ID3D12GraphicsCommandList2>() else {
            return;
        };
        let to = self.gpu + u64::from(place) * PLACE + at;
        let writes = [0, 4].map(|word| D3D12_WRITEBUFFERIMMEDIATE_PARAMETER {
            Dest: to + word,
            Value: value,
        });
        let modes = [
            D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN,
            D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT,
        ];
        // SAFETY: an open direct or compute list; words of our live buffer,
        // which rests in the common state and is promoted by the writes.
        unsafe { list.WriteBufferImmediate(2, writes.as_ptr(), Some(modes.as_ptr())) };
    }

    fn words(&self, place: u32) -> [u32; 4] {
        // SAFETY: a place of the buffer's memory, which is never freed; the
        // card may be writing it.
        [0, 1, 2, 3].map(|i| unsafe {
            ((self.cpu + place as usize * PLACE as usize) as *const u32)
                .add(i)
                .read_volatile()
        })
    }
}

/// With the host's device: the buffer (`marks`), and the thread that keeps the
/// last true values of the fences.
pub(crate) fn start(device: &ID3D12Device) {
    if !watching() {
        return;
    }
    if mode() == Mode::Marks {
        let buffer = BUFFER.get_or_init(|| {
            Buffer::make(device)
                .inspect_err(|e| tracing::warn!(error = %e, "no marks of where the card is (VICTORY_D3D12_DRED=marks)"))
                .ok()
        });
        if let Some(buffer) = buffer {
            tracing::info!(
                survives = buffer.own,
                "the card marks where it is in each list, for the report of a hang (VICTORY_D3D12_DRED=marks)"
            );
        }
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let spawned = std::thread::Builder::new().name("victory-fence-watch".into()).spawn(|| {
            loop {
                std::thread::sleep(std::time::Duration::from_millis(5));
                look_at_fences();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "no thread that keeps the fences' values for the report of a hang");
        }
    });
}

// The fences.

/// The fence the submissions signal, whatever queue that is on.
pub(crate) const SUBMISSIONS: &str = "direct queue, submissions";

/// What is known of a fence.
#[derive(Debug)]
struct Track {
    name: &'static str,
    /// The last value sent (to a queue, or by a thread of ours), and when
    /// (`now_us`).
    sent: (u64, u64),
    /// The last true value it was seen to have, and when that was first seen.
    reached: (u64, u64),
    /// Values the direct queue was told to wait for and had not been seen to
    /// reach: with what [`SUBMISSIONS`] had been sent up to then.
    waits: VecDeque<(u64, u64)>,
}

/// Waits kept of a fence.
const WAITS_KEPT: usize = 64;

impl Track {
    fn new(name: &'static str) -> Track {
        Track {
            name,
            sent: (0, 0),
            reached: (0, 0),
            waits: VecDeque::new(),
        }
    }

    fn sent(&mut self, value: u64, now: u64) {
        if value > self.sent.0 {
            self.sent = (value, now);
        }
    }

    fn waited(&mut self, value: u64, after: u64) {
        if value > self.reached.0 {
            if self.waits.len() == WAITS_KEPT {
                self.waits.pop_front();
            }
            self.waits.push_back((value, after));
        }
    }

    /// The fence says `value` (`u64::MAX`: the device is gone).
    fn saw(&mut self, value: u64, now: u64) {
        if value != u64::MAX && value > self.reached.0 {
            self.reached = (value, now);
            self.waits.retain(|w| w.0 > value);
        }
    }

    /// `done`: the submissions the card finished. A wait given to the queue
    /// right behind them, and not met, is what it comes to next: if nothing
    /// hung before it, that is where it stands.
    fn text(&self, done: u64, now: u64) -> String {
        let ms = |at: u64| now.saturating_sub(at) as f64 / 1000.0;
        let mut text = format!(
            "{}: reached {} of {} sent",
            self.name, self.reached.0, self.sent.0
        );
        if self.reached.0 < self.sent.0 {
            let _ = write!(
                text,
                " (last moved {:.0} ms before, last sent {:.0} ms before)",
                ms(self.reached.1),
                ms(self.sent.1)
            );
        }
        if let Some(stands) = self.waits.iter().find(|w| w.1 == done) {
            let _ = write!(
                text,
                "; THE DIRECT QUEUE'S NEXT STEP IS A WAIT for value {}",
                stands.0
            );
        } else if let Some(first) = self.waits.front() {
            let _ = write!(
                text,
                "; the direct queue is to wait for value {} behind submission value {}",
                first.0, first.1
            );
        }
        text
    }
}

struct Watched {
    track: Track,
    fence: ID3D12Fence,
}

// SAFETY: D3D12 fences are free-threaded.
unsafe impl Send for Watched {}

static FENCES: Mutex<Vec<Watched>> = Mutex::new(Vec::new());
/// The last value sent on [`SUBMISSIONS`].
static SENT: AtomicU64 = AtomicU64::new(0);
/// Fences kept (several of a name: one for each thread or queue that has one).
const FENCES_KEPT: usize = 32;

fn with_fence(name: &'static str, fence: &ID3D12Fence, f: impl FnOnce(&mut Track)) {
    let mut all = lock(&FENCES);
    let raw = fence.as_raw();
    let at = match all.iter().position(|w| w.fence.as_raw() == raw) {
        Some(at) => at,
        None if all.len() < FENCES_KEPT => {
            all.push(Watched {
                track: Track::new(name),
                fence: fence.clone(),
            });
            all.len() - 1
        }
        None => return,
    };
    f(&mut all[at].track);
}

/// `fence`, called `name` in the report, was or will be signalled with `value`.
pub(crate) fn signalled(name: &'static str, fence: &ID3D12Fence, value: u64) {
    if !watching() {
        return;
    }
    if name == SUBMISSIONS {
        SENT.fetch_max(value, Relaxed);
    }
    with_fence(name, fence, |t| t.sent(value, crate::host::now_us()));
}

/// The direct queue was told to wait until `fence` has `value`.
pub(crate) fn direct_waits(name: &'static str, fence: &ID3D12Fence, value: u64) {
    if watching() {
        let after = SENT.load(Relaxed);
        with_fence(name, fence, |t| t.waited(value, after));
    }
}

fn look_at_fences() {
    let now = crate::host::now_us();
    for w in lock(&FENCES).iter_mut() {
        // SAFETY: a plain query of a live fence.
        let value = unsafe { w.fence.GetCompletedValue() };
        w.track.saw(value, now);
    }
}

// The submissions.

#[derive(Debug, Clone, PartialEq, Eq)]
struct Submission {
    /// Its number, and the value on [`SUBMISSIONS`] behind it.
    number: u64,
    fence: u64,
    /// The frame it belongs to (presents counted), and its place in it.
    frame: u64,
    place: u32,
    /// Its lists that keep a record: the list and the recording.
    lists: Vec<(u32, u16)>,
    /// Lists of ours among them that keep none.
    others: usize,
    at: u64,
}

/// The last submissions, in order.
#[derive(Debug)]
struct Submissions {
    frame: u64,
    place: u32,
    all: VecDeque<Submission>,
}

const SUBMISSIONS_KEPT: usize = 512;

impl Submissions {
    const fn new() -> Submissions {
        Submissions {
            frame: 0,
            place: 0,
            all: VecDeque::new(),
        }
    }

    fn sent(&mut self, number: u64, fence: u64, lists: Vec<(u32, u16)>, others: usize, at: u64) {
        self.place += 1;
        if self.all.len() == SUBMISSIONS_KEPT {
            self.all.pop_front();
        }
        self.all.push_back(Submission {
            number,
            fence,
            frame: self.frame,
            place: self.place,
            lists,
            others,
            at,
        });
    }

    fn frame_ends(&mut self) {
        self.frame += 1;
        self.place = 0;
    }

    /// Those not finished, the card having reached `done`.
    fn unfinished(&self, done: u64) -> impl Iterator<Item = &Submission> {
        self.all.iter().filter(move |s| s.fence > done)
    }

    /// How many submissions frame `frame` had, as far as they are kept.
    fn of_frame(&self, frame: u64) -> u32 {
        self.all
            .iter()
            .filter(|s| s.frame == frame)
            .map(|s| s.place)
            .max()
            .unwrap_or(0)
    }
}

static BOOK: Mutex<Submissions> = Mutex::new(Submissions::new());

/// Submission `number`, with `fence` as its value, holds `lists` (and with
/// them `all` lists of any kind).
pub(crate) fn submitted<'a>(
    number: u64,
    fence: u64,
    lists: impl Iterator<Item = Option<&'a Arc<ListBook>>>,
    all: usize,
) {
    if !watching() {
        return;
    }
    let lists: Vec<(u32, u16)> = lists.flatten().map(|l| (l.id, l.number())).collect();
    let others = all.saturating_sub(lists.len());
    lock(&BOOK).sent(number, fence, lists, others, crate::host::now_us());
}

/// The present's copy was submitted: the frame ends with it.
pub(crate) fn presented() {
    if watching() {
        lock(&BOOK).frame_ends();
    }
}

// The card's memory.

/// The last looks at the card's memory: when (`now_us`), bytes in use, budget.
static MEMORY: Mutex<VecDeque<(u64, u64, u64)>> = Mutex::new(VecDeque::new());
const LOOKS_KEPT: usize = 3;
/// Between two looks kept.
const LOOKS_EACH_US: u64 = 500_000;

fn keep_look(all: &mut VecDeque<(u64, u64, u64)>, look: (u64, u64, u64)) {
    if all
        .back()
        .is_some_and(|last| look.0.saturating_sub(last.0) < LOOKS_EACH_US)
    {
        return;
    }
    if all.len() == LOOKS_KEPT {
        all.pop_front();
    }
    all.push_back(look);
}

/// The card's memory was looked at.
pub(crate) fn memory_looked(used: u64, budget: u64) {
    if watching() {
        keep_look(&mut lock(&MEMORY), (crate::host::now_us(), used, budget));
    }
}

// The report.

/// Programs named of one stretch of a list.
const NAMED: usize = 12;
/// Lists between their marks described one by one.
const DESCRIBED: usize = 8;

/// The programs of `notes`, in order, one after another the same once with how
/// often.
fn programs(notes: &[Note], most: usize, name: &dyn Fn(u32) -> String) -> String {
    let mut runs: Vec<(u32, u32, u32)> = Vec::new();
    for n in notes {
        let indirect = u32::from(n.what == What::Indirect);
        match runs.last_mut() {
            Some((program, times, indirects)) if *program == n.program => {
                (*times, *indirects) = (*times + 1, *indirects + indirect)
            }
            _ => runs.push((n.program, 1, indirect)),
        }
    }
    let mut text = String::new();
    for (i, (program, times, indirects)) in runs.iter().take(most).enumerate() {
        let _ = write!(text, "{}{}", if i == 0 { "" } else { "; " }, name(*program));
        if *times > 1 {
            let _ = write!(text, " x{times}");
        }
        if *indirects > 0 {
            let _ = write!(text, " ({indirects} indirect)");
        }
    }
    if runs.len() > most {
        let _ = write!(text, "; and {} more", runs.len() - most);
    }
    text
}

/// What a list that is between its marks was at.
fn running(r: &Recording, done: u16, reached: u16, name: &dyn Fn(u32) -> String) -> String {
    let mut text = match reached {
        END => format!(
            "finished up to mark {done}, begun to its end ({} marks)",
            r.mark
        ),
        _ => format!(
            "finished up to mark {done}, begun up to mark {reached} of {}",
            r.mark
        ),
    };
    let sure = r.after(done);
    if sure.is_empty() {
        // The program bound before goes on, or there is none yet.
        let before = r.notes[..r.notes.partition_point(|n| n.mark < done)].last();
        match before {
            Some(n) => {
                let _ = write!(text, "; NOT FINISHED: something with {} still bound, or a copy or clear", name(n.program));
            }
            None => text.push_str("; NOT FINISHED: something before the list's first program (a copy, a clear, or the list before it)"),
        }
    } else {
        // A copy, a clear, a resolve or a pass of ours has no entry: it lies
        // among the entries or behind the last of them; before the first mark
        // of a program, ahead of them too.
        let _ = write!(
            text,
            "; NOT FINISHED, one of: {} (or a copy, clear or pass of ours recorded {} one of them)",
            programs(sure, NAMED, name),
            if done <= 1 {
                "before or after"
            } else {
                "after"
            }
        );
    }
    let begun = r.between(done.saturating_add(1), reached);
    if !begun.is_empty() {
        let _ = write!(text, "; begun after it: {}", programs(begun, NAMED, name));
    }
    let later = r.between(reached.saturating_add(1), END);
    if !later.is_empty() {
        let _ = write!(text, "; not reached: {}", programs(later, 4, name));
    }
    text
}

/// The report of a removed device: lines that each begin with a line break.
pub(crate) fn report() -> String {
    look_at_fences();
    let now = crate::host::now_us();
    let mut text = String::new();
    let (done, fences) = {
        let all = lock(&FENCES);
        let done = all
            .iter()
            .find(|w| w.track.name == SUBMISSIONS)
            .map_or(0, |w| w.track.reached.0);
        (
            done,
            all.iter()
                .map(|w| w.track.text(done, now))
                .collect::<Vec<_>>(),
        )
    };
    let book = lock(&BOOK);
    let waiting: Vec<&Submission> = book.unfinished(done).collect();
    match waiting.first() {
        None => text.push_str("\n  every submission kept was finished"),
        Some(first) => {
            let _ = write!(
                text,
                "\n  the first submission not finished: number {} (value {}), {} of {} so far in its frame, prepared {:.0} ms before; {} behind it are not finished either; it holds {} lists of ours with a record and {} without (copies, checks)",
                first.number,
                first.fence,
                first.place,
                book.of_frame(first.frame),
                now.saturating_sub(first.at) as f64 / 1000.0,
                waiting.len() - 1,
                first.lists.len(),
                first.others
            );
            let names: Vec<String> = first
                .lists
                .iter()
                .take(24)
                .map(|&l| list_text(l.0, seen(l)))
                .collect();
            let _ = write!(text, ": [{}]", names.join(", "));
        }
    }
    if mode() == Mode::Marks && buffer().is_some() {
        text.push_str(&marks_text(&waiting, &seen, &came_to, &checks_of));
    }
    drop(book);
    text.push_str("\n  fences (u64 values; a fence that reached less than was sent has work or a wait in front of it):");
    for line in fences {
        let _ = write!(text, "\n    {line}");
    }
    text.push_str("\n  the card's memory, use / budget, the last looks, oldest first:");
    for (at, used, budget) in lock(&MEMORY).iter() {
        let _ = write!(
            text,
            " {} / {} MB ({:.1} s before);",
            used >> 20,
            budget >> 20,
            now.saturating_sub(*at) as f64 / 1e6
        );
    }
    text
}

/// What the marks say of the copies ahead of a list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Copies {
    /// Not begun, finished, or there are none.
    Nothing,
    /// Begun while work before them is not finished: the card puts their first
    /// mark as soon as it comes to them, also behind a list that hangs.
    Begun,
    /// Everything before them is finished and they are not.
    There,
    /// The same of the checks of arguments among them: the copies ahead of
    /// the checks are finished, the checks are not.
    Checks,
}

/// `list` and `ahead`: how far the card came in a list and in the copies ahead.
fn copies([list, ahead]: [Progress; 2]) -> Copies {
    match (list, ahead) {
        // (All before the list's own first mark is finished: so are they.)
        (Progress::Finished | Progress::Running { done: 1.., .. }, _) => Copies::Nothing,
        (_, Progress::Running { done: 0, .. }) => Copies::Begun,
        (_, Progress::Running { done: CHECKS, .. }) => Copies::Checks,
        (_, Progress::Running { .. }) => Copies::There,
        _ => Copies::Nothing,
    }
}

/// How far the card came in a list's recording and in the copies ahead of it.
fn seen((id, number): (u32, u16)) -> Option<[Progress; 2]> {
    list_book(id)?.progress(number)
}

/// The lists whose arguments are checked ahead of a list's recording.
fn checks_of((id, number): (u32, u16)) -> Vec<u32> {
    let book = list_book(id);
    let state = book.as_ref().map(|b| lock(&b.state));
    state.filter(|s| s.number == number).map(|s| s.checks.clone()).unwrap_or_default()
}

/// [`running`] for a list's recording.
fn came_to((id, number): (u32, u16), done: u16, reached: u16) -> String {
    let book = list_book(id);
    let state = book.as_ref().map(|b| lock(&b.state));
    match state {
        Some(state) if state.number == number => running(&state, done, reached, &program),
        _ => "its record is gone".to_owned(),
    }
}

/// A list of a submission in a few words (`seen`: [`seen`] of it).
fn list_text(id: u32, seen: Option<[Progress; 2]>) -> String {
    let Some(seen) = seen else {
        return id.to_string();
    };
    let state = match (copies(seen), seen[0]) {
        (Copies::There, _) => "the card is in the copies ahead of it".to_owned(),
        (Copies::Checks, _) => "the card is in the checks of indirect arguments ahead of it".to_owned(),
        (Copies::Begun, _) => "copies ahead of it begun, work before them not finished".to_owned(),
        (Copies::Nothing, Progress::NotStarted) => "not started".to_owned(),
        (Copies::Nothing, Progress::Finished) => "finished".to_owned(),
        (Copies::Nothing, Progress::Running { done, reached }) => {
            format!("between marks {done} and {reached}")
        }
    };
    format!("{id} ({state})")
}

/// The lists of the submissions not finished that the card had begun; `seen`,
/// `came_to` and `checks_of`: the functions of these names.
fn marks_text(
    waiting: &[&Submission],
    seen: &dyn Fn((u32, u16)) -> Option<[Progress; 2]>,
    came_to: &dyn Fn((u32, u16), u16, u16) -> String,
    checks_of: &dyn Fn((u32, u16)) -> Vec<u32>,
) -> String {
    let mut text = String::new();
    let (mut described, mut more, mut not_started, mut finished) = (0, 0, 0, 0);
    let (mut last, mut begun, mut there) = (None, None, 0);
    for s in waiting {
        for &(id, number) in &s.lists {
            let Some(progress) = seen((id, number)) else {
                continue;
            };
            match copies(progress) {
                Copies::Nothing => {}
                Copies::Begun => begun = begun.or(Some((id, s.number))),
                Copies::There => {
                    there += 1;
                    let _ = write!(
                        text,
                        "\n  list {id} of submission {}: THE CARD IS IN THE COPIES AHEAD OF IT (uploads, detiling, state changes)",
                        s.number
                    );
                }
                Copies::Checks => {
                    there += 1;
                    let _ = write!(
                        text,
                        "\n  list {id} of submission {}: THE CARD IS IN THE CHECKS OF INDIRECT ARGUMENTS AHEAD OF IT (of the lists {:?})",
                        s.number,
                        checks_of((id, number))
                    );
                }
            }
            match progress[0] {
                Progress::NotStarted => not_started += 1,
                Progress::Finished => {
                    finished += 1;
                    last = Some((id, s.number));
                }
                Progress::Running { .. } if described == DESCRIBED => more += 1,
                Progress::Running { done, reached } => {
                    described += 1;
                    let what = came_to((id, number), done, reached);
                    let _ = write!(text, "\n  list {id} of submission {}: {what}", s.number);
                }
            }
        }
    }
    if described + there == 0 {
        text.push_str(
            "\n  marks: no list was between its first and last mark: the card stood in a list of ours without marks (copies, checks), at a wait, or in other programs' work",
        );
    } else {
        text.push_str(
            "\n  (the first of these lists is the one to look at; later ones may only overlap it)",
        );
    }
    let _ = write!(
        text,
        "\n  marks, of the lists of those submissions: {finished} finished, {described} described above, {more} more begun, {not_started} not started"
    );
    if let Some((id, number)) = last {
        let _ = write!(
            text,
            "; the last one finished is list {id} of submission {number}"
        );
    }
    if let Some((id, number)) = begun {
        let _ = write!(
            text,
            "; the first one with copies ahead of it begun, work before them not finished, is list {id} of submission {number}"
        );
    }
    text
}

// The breadcrumbs (`light`).

/// A breadcrumb's command in words.
fn command(op: D3D12_AUTO_BREADCRUMB_OP) -> String {
    let text = match op {
        D3D12_AUTO_BREADCRUMB_OP_SETMARKER => "binding a program",
        D3D12_AUTO_BREADCRUMB_OP_DRAWINSTANCED => "draw",
        D3D12_AUTO_BREADCRUMB_OP_DRAWINDEXEDINSTANCED => "indexed draw",
        D3D12_AUTO_BREADCRUMB_OP_EXECUTEINDIRECT => "indirect command",
        D3D12_AUTO_BREADCRUMB_OP_DISPATCH => "dispatch",
        D3D12_AUTO_BREADCRUMB_OP_DISPATCHMESH => "mesh dispatch",
        D3D12_AUTO_BREADCRUMB_OP_DISPATCHRAYS => "ray dispatch",
        D3D12_AUTO_BREADCRUMB_OP_COPYBUFFERREGION => "buffer copy",
        D3D12_AUTO_BREADCRUMB_OP_COPYTEXTUREREGION => "texture copy",
        D3D12_AUTO_BREADCRUMB_OP_COPYRESOURCE => "whole copy",
        D3D12_AUTO_BREADCRUMB_OP_RESOLVESUBRESOURCE => "resolve",
        D3D12_AUTO_BREADCRUMB_OP_CLEARRENDERTARGETVIEW => "clear of a target",
        D3D12_AUTO_BREADCRUMB_OP_CLEARDEPTHSTENCILVIEW => "clear of depth",
        D3D12_AUTO_BREADCRUMB_OP_CLEARUNORDEREDACCESSVIEW => "clear of a buffer or image",
        D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER => "barrier",
        D3D12_AUTO_BREADCRUMB_OP_RESOLVEQUERYDATA => "query data",
        _ => return format!("command of kind {}", op.0),
    };
    text.to_owned()
}

/// Whether a command is a copy, a clear or a resolve: no program of the title's
/// runs in it, whatever is bound.
fn runs_none(op: D3D12_AUTO_BREADCRUMB_OP) -> bool {
    matches!(
        op,
        D3D12_AUTO_BREADCRUMB_OP_COPYBUFFERREGION
            | D3D12_AUTO_BREADCRUMB_OP_COPYTEXTUREREGION
            | D3D12_AUTO_BREADCRUMB_OP_COPYRESOURCE
            | D3D12_AUTO_BREADCRUMB_OP_RESOLVESUBRESOURCE
            | D3D12_AUTO_BREADCRUMB_OP_CLEARRENDERTARGETVIEW
            | D3D12_AUTO_BREADCRUMB_OP_CLEARDEPTHSTENCILVIEW
            | D3D12_AUTO_BREADCRUMB_OP_CLEARUNORDEREDACCESSVIEW
            | D3D12_AUTO_BREADCRUMB_OP_RESOLVEQUERYDATA
    )
}

/// Draws, dispatches, indirect commands and mesh dispatches among commands.
fn counts(history: &[D3D12_AUTO_BREADCRUMB_OP]) -> [usize; 4] {
    let mut n = [0; 4];
    for op in history {
        let at = match *op {
            D3D12_AUTO_BREADCRUMB_OP_DRAWINSTANCED
            | D3D12_AUTO_BREADCRUMB_OP_DRAWINDEXEDINSTANCED => 0,
            D3D12_AUTO_BREADCRUMB_OP_DISPATCH => 1,
            D3D12_AUTO_BREADCRUMB_OP_EXECUTEINDIRECT => 2,
            D3D12_AUTO_BREADCRUMB_OP_DISPATCHMESH => 3,
            _ => continue,
        };
        n[at] += 1;
    }
    n
}

/// What a list that stopped at command `done` was at: the command, what came
/// before it, the program bound there, and the programs of the commands that
/// may run beside it (up to the barriers around it).
fn stopped(
    history: &[D3D12_AUTO_BREADCRUMB_OP],
    done: usize,
    notes: &[Note],
    name: &dyn Fn(u32) -> String,
) -> String {
    let marker = |op: &D3D12_AUTO_BREADCRUMB_OP| *op == D3D12_AUTO_BREADCRUMB_OP_SETMARKER;
    let barrier = |op: &D3D12_AUTO_BREADCRUMB_OP| *op == D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER;
    let Some(op) = history.get(done) else {
        return String::new();
    };
    let [draws, dispatches, indirects, meshes] = counts(&history[..done]);
    let markers = history[..=done].iter().filter(|op| marker(op)).count();
    let mut text = format!(
        "; that command: {}{}; before it in the list: {draws} draws, {dispatches} dispatches, {indirects} indirect commands, {meshes} mesh dispatches",
        command(*op),
        if *op == D3D12_AUTO_BREADCRUMB_OP_EXECUTEINDIRECT {
            format!(" (the list's number {indirects}, from 0)")
        } else {
            String::new()
        }
    );
    match markers.checked_sub(1).and_then(|n| notes.get(n)) {
        Some(n) if runs_none(*op) => {
            let _ = write!(
                text,
                "; that command runs no program (the last one bound: {})",
                name(n.program)
            );
        }
        Some(n) => {
            let _ = write!(text, "; PROGRAM THERE: {}", name(n.program));
        }
        None => text.push_str("; no program of the title bound yet there"),
    }
    let from = history[..done]
        .iter()
        .rposition(barrier)
        .map_or(0, |at| at + 1);
    let to = history[done..]
        .iter()
        .position(barrier)
        .map_or(history.len(), |n| (done + n).max(done + 1));
    // The entry in force at each command that does work.
    let mut at = history[..from].iter().filter(|op| marker(op)).count();
    let mut beside = Vec::new();
    for op in &history[from..to] {
        if marker(op) {
            at += 1;
        } else if counts(std::slice::from_ref(op)) != [0; 4]
            && let Some(note) = at.checked_sub(1).and_then(|n| notes.get(n))
        {
            let what = if *op == D3D12_AUTO_BREADCRUMB_OP_EXECUTEINDIRECT {
                What::Indirect
            } else {
                What::Compute
            };
            beside.push(Note { what, ..*note });
        }
    }
    let _ = write!(
        text,
        "; commands {from} to {to} may run together: {}",
        programs(&beside, NAMED, name)
    );
    let all = history.iter().filter(|op| marker(op)).count();
    if all != notes.len() {
        let _ = write!(
            text,
            " (the list has {all} markers and {} programs noted: the names may be off)",
            notes.len()
        );
    }
    text
}

/// [`stopped`] for the list named `named` (`light`); `None` for one that keeps
/// no record.
pub(crate) fn light(
    named: &str,
    history: &[D3D12_AUTO_BREADCRUMB_OP],
    done: usize,
) -> Option<String> {
    let book = list_book(list_number(named)?)?;
    let state = lock(&book.state);
    Some(stopped(history, done, &state.notes, &program))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marks_a_frame_are_as_asked() {
        assert_eq!(marks_most_of(None), 2_000);
        assert_eq!(marks_most_of(Some("300")), 300);
        assert_eq!(marks_most_of(Some("0")), 0);
        assert_eq!(marks_most_of(Some("99999")), 20_000);
        assert_eq!(marks_most_of(Some("x")), 2_000);
    }

    #[test]
    fn the_modes_by_the_switch() {
        for diagnostics in [false, true] {
            assert_eq!(mode_of(None, diagnostics), Mode::Off);
            assert_eq!(mode_of(Some("0"), diagnostics), Mode::Off);
            assert_eq!(mode_of(Some("faults"), diagnostics), Mode::Faults);
            assert_eq!(mode_of(Some("light"), diagnostics), Mode::Light);
            assert_eq!(mode_of(Some("marks "), diagnostics), Mode::Marks);
        }
        assert_eq!(mode_of(Some("1"), true), Mode::Full);
        assert_eq!(mode_of(Some("1"), false), Mode::Off);
    }

    /// `faults`, which every normal launch has, keeps and watches nothing.
    #[test]
    fn only_the_hunting_modes_watch() {
        let watched = [
            Mode::Off,
            Mode::Faults,
            Mode::Light,
            Mode::Marks,
            Mode::Full,
        ]
        .map(watches);
        assert_eq!(watched, [false, false, true, true, true]);
    }

    /// A second thread goes on only when the first has said all it has to.
    #[test]
    fn what_is_said_once_is_waited_for() {
        let said = SaidOnce::new();
        let (begun, all_said) = (AtomicBool::new(false), AtomicBool::new(false));
        std::thread::scope(|s| {
            s.spawn(|| {
                said.say(1, Duration::from_secs(60), || {
                    begun.store(true, Release);
                    // The same thread again, from within: it must not wait.
                    said.say(1, Duration::from_secs(60), || panic!("said twice"));
                    std::thread::sleep(Duration::from_millis(100));
                    all_said.store(true, Release);
                });
            });
            while !begun.load(Acquire) {
                std::thread::yield_now();
            }
            said.say(2, Duration::from_secs(60), || panic!("said twice"));
            assert!(all_said.load(Acquire), "went on before it was all said");
        });
        // Said long ago: no wait.
        let start = Instant::now();
        said.say(3, Duration::from_secs(60), || panic!("said twice"));
        assert!(start.elapsed() < Duration::from_secs(30));
    }

    /// The wait has an end, and can be switched off.
    #[test]
    fn the_wait_for_what_is_said_has_an_end() {
        let stuck = SaidOnce {
            by: AtomicU32::new(1),
            done: AtomicBool::new(false),
        };
        for ms in [0, 30] {
            let start = Instant::now();
            stuck.say(2, Duration::from_millis(ms), || panic!("said twice"));
            assert!(start.elapsed() >= Duration::from_millis(ms));
        }
        let ms = |value| removal_wait_of(value).as_millis();
        assert_eq!([ms(None), ms(Some("x")), ms(Some("-1"))], [3_000; 3]);
        assert_eq!((ms(Some("0")), ms(Some(" 500 "))), (0, 500));
        assert_eq!(ms(Some("999999")), 10_000);
    }

    #[test]
    fn a_program_name_is_read_without_its_digits() {
        let holding = |text: &[u8]| {
            [
                b"DXBC....PSV0\x01\x00TEXCOORD\0".as_slice(),
                text,
                b"\0\0HASH",
            ]
            .concat()
        };
        assert_eq!(
            program_name(&holding(b"CS_Cull_Prev_0a1b2c3d_Wrapped")).as_deref(),
            Some("CS_Cull_Prev")
        );
        assert_eq!(
            program_name(&holding(b"ps_mask_Wrapped")).as_deref(),
            Some("ps_mask")
        );
        // Eight letters that are no digits belong to the name.
        assert_eq!(
            program_name(&holding(b"CS_Occluder_Wrapped")).as_deref(),
            Some("CS_Occluder")
        );
        assert_eq!(program_name(&holding(b"main")), None);
        assert_eq!(program_name(b"\0_Wrapped"), None);
    }

    #[test]
    fn every_pass_of_ours_has_its_own_text() {
        for (i, (own, text)) in OWNS.iter().enumerate() {
            assert_eq!(*own as usize, i);
            assert_eq!(program(own.id()), *text);
        }
        assert_eq!(program(OWN - 1), "a program without a name");
    }

    /// A mark goes where the compute or mesh program changes and at each
    /// indirect dispatch, but not twice for a program bound and then run; a
    /// graphics program gets every eighth.
    #[test]
    fn where_marks_go() {
        let mut r = Recording::default();
        r.begin();
        assert_eq!((r.number, r.mark), (1, 1));
        assert_eq!(r.note(What::Compute, 7, || true), Some(2));
        assert_eq!(
            r.note(What::Indirect, 7, || true),
            None,
            "the bind's own mark"
        );
        assert_eq!(r.note(What::Indirect, 7, || true), Some(3));
        assert_eq!(r.note(What::Mesh, 8, || true), Some(4));
        for _ in 0..7 {
            assert_eq!(r.note(What::Graphics, 9, || panic!("not asked")), None);
        }
        assert_eq!(r.note(What::Graphics, 10, || true), Some(5));
        assert_eq!(
            r.note(What::Own, Own::ArgumentCheck.id(), || panic!("not asked")),
            None
        );
        assert_eq!(r.note(What::Own, Own::Upscaler.id(), || true), Some(6));
        // Not granted: noted under the mark before it.
        assert_eq!(r.note(What::Compute, 11, || false), None);
        assert_eq!(
            r.after(6).iter().map(|n| n.program).collect::<Vec<_>>(),
            [Own::Upscaler.id(), 11]
        );
        assert_eq!(
            r.after(2),
            [Note {
                program: 7,
                mark: 2,
                what: What::Indirect,
                marked: true
            }]
        );
        assert_eq!(r.after(4).len(), 1 + 7);
        assert!(r.after(1).is_empty() && r.after(7).is_empty());
        assert_eq!(r.between(3, 4).len(), 2 + 7);
        assert!(r.between(5, 4).is_empty());
        r.begin();
        assert_eq!((r.number, r.mark, r.notes.len()), (2, 1, 0));
    }

    /// After a mark that was not granted, an indirect dispatch asks again.
    #[test]
    fn an_indirect_dispatch_without_the_binds_mark_asks_for_its_own() {
        let mut r = Recording::default();
        r.begin();
        assert_eq!(r.note(What::Compute, 7, || false), None);
        assert_eq!(r.note(What::Indirect, 7, || true), Some(2));
        // Another program than the last bound (one of ours between).
        assert_eq!(r.note(What::Compute, 8, || true), Some(3));
        assert_eq!(r.note(What::Own, Own::ArgumentCheck.id(), || true), None);
        assert_eq!(r.note(What::Indirect, 8, || true), Some(4));
    }

    /// A frame with no marks left refuses every one: the count of graphics
    /// programs stays at its end, and the next mark that is granted is taken.
    #[test]
    fn many_graphics_programs_without_a_mark() {
        let mut r = Recording::default();
        r.begin();
        let mut asked = 0;
        for n in 0..300 {
            let mark = r.note(What::Graphics, n, || {
                asked += 1;
                false
            });
            assert_eq!(mark, None);
        }
        assert_eq!(
            asked,
            300 - (u32::from(GRAPHICS_EACH) - 1),
            "each one due asks"
        );
        assert_eq!((r.graphics, r.notes.len()), (u8::MAX, 300));
        assert_eq!(r.note(What::Graphics, 300, || true), Some(2));
        assert_eq!(r.graphics, 0);
        assert_eq!(r.note(What::Graphics, 301, || panic!("not asked")), None);
    }

    #[test]
    fn marks_never_reach_the_ends_number() {
        let mut r = Recording {
            number: 1,
            mark: END - 2,
            ..Default::default()
        };
        assert_eq!(r.note(What::Compute, 1, || true), Some(END - 1));
        assert_eq!(r.note(What::Compute, 2, || true), None);
        assert_eq!(r.mark, END - 1);
        assert_eq!(next_number(u16::MAX), 1);
    }

    /// What the card wrote for an earlier recording of the list counts for
    /// nothing.
    #[test]
    fn progress_by_the_two_words() {
        let v = value;
        assert_eq!(progress([0, 0], 1), Progress::NotStarted);
        assert_eq!(progress([v(4, END), v(4, END)], 5), Progress::NotStarted);
        assert_eq!(
            progress([v(5, 1), v(4, END)], 5),
            Progress::Running {
                done: 0,
                reached: 1
            }
        );
        assert_eq!(
            progress([v(5, 8), v(5, 5)], 5),
            Progress::Running {
                done: 5,
                reached: 8
            }
        );
        assert_eq!(
            progress([v(5, END), v(5, 8)], 5),
            Progress::Running {
                done: 8,
                reached: END
            }
        );
        assert_eq!(progress([v(5, END), v(5, END)], 5), Progress::Finished);
        // (The words seen in the other order.)
        assert_eq!(
            progress([v(4, END), v(5, 3)], 5),
            Progress::Running {
                done: 3,
                reached: 3
            }
        );
    }

    #[test]
    fn places_are_used_again_with_their_number() {
        let mut p = Places::default();
        assert_eq!(p.take(2), Some((0, 0)));
        assert_eq!(p.take(2), Some((1, 0)));
        assert_eq!(p.take(2), None);
        p.free.push((0, 41));
        assert_eq!(p.take(2), Some((0, 41)));
    }

    /// A frame that asks for more than it may have gets its first marks up to
    /// that; the next one gets them spread over all of it.
    #[test]
    fn marks_are_spread_when_a_frame_asks_for_too_many() {
        let mut p = Pace::new();
        let frame = |p: &mut Pace, n: u64, asks: u32| {
            (0..asks)
                .filter(|_| p.ask(n, 10))
                .map(|i| i + 1)
                .collect::<Vec<u32>>()
        };
        assert_eq!(frame(&mut p, 1, 9).len(), 9);
        assert_eq!(frame(&mut p, 2, 25), (1..=10).collect::<Vec<_>>());
        assert_eq!(frame(&mut p, 3, 25), [3, 6, 9, 12, 15, 18, 21, 24]);
        assert_eq!(frame(&mut p, 4, 5), [3], "still by the frame before");
        assert_eq!(frame(&mut p, 5, 5).len(), 5);
    }

    fn named(id: u32) -> String {
        format!("P{id}")
    }

    #[test]
    fn the_text_of_a_list_between_its_marks() {
        let mut r = Recording::default();
        r.begin();
        r.note(What::Compute, 1, || true); // mark 2
        r.note(What::Compute, 2, || false);
        r.note(What::Compute, 3, || true); // mark 3
        r.note(What::Indirect, 3, || true);
        r.note(What::Indirect, 3, || true); // mark 4
        r.note(What::Compute, 5, || true); // mark 5
        let text = running(&r, 2, 4, &named);
        assert!(
            text.starts_with(
                "finished up to mark 2, begun up to mark 4 of 5; NOT FINISHED, one of: P1; P2 (or a copy, clear or pass of ours recorded after one of them);"
            ),
            "{text}"
        );
        assert!(
            text.contains("begun after it: P3 x2 (2 indirect); not reached: P5"),
            "{text}"
        );
        let text = running(&r, 5, 5, &named);
        assert!(
            text.ends_with("NOT FINISHED, one of: P5 (or a copy, clear or pass of ours recorded after one of them)"),
            "{text}"
        );
        // Nothing noted before the first mark, or between marks.
        let text = running(&r, 1, 1, &named);
        assert!(
            text.contains("something before the list's first program"),
            "{text}"
        );
        r.notes.truncate(1);
        let text = running(&r, 3, END, &named);
        assert!(text.contains("something with P1 still bound"), "{text}");
    }

    /// Before the first mark of a program the copy may also come ahead.
    #[test]
    fn what_comes_before_the_first_program_may_be_a_copy() {
        let mut r = Recording::default();
        r.begin();
        r.note(What::Compute, 1, || false);
        let text = running(&r, 1, 1, &named);
        assert!(
            text.ends_with(
                "one of: P1 (or a copy, clear or pass of ours recorded before or after one of them)"
            ),
            "{text}"
        );
    }

    const fn run(done: u16, reached: u16) -> Progress {
        Progress::Running { done, reached }
    }

    /// The copies ahead of a list are to blame only if everything before them
    /// is finished.
    #[test]
    fn the_copies_ahead_are_blamed_only_when_all_before_them_is_finished() {
        use Progress::{Finished, NotStarted};
        for (list, ahead, want) in [
            (NotStarted, NotStarted, Copies::Nothing),
            (NotStarted, Finished, Copies::Nothing),
            (NotStarted, run(0, 1), Copies::Begun),
            (NotStarted, run(0, END), Copies::Begun),
            (NotStarted, run(1, 1), Copies::There),
            // The copies are not finished, the checks behind them begun.
            (NotStarted, run(1, CHECKED), Copies::There),
            (NotStarted, run(CHECKS, CHECKS), Copies::Checks),
            (run(0, 1), run(CHECKS, END), Copies::Checks),
            (NotStarted, run(CHECKED, END), Copies::There),
            (run(1, 1), run(CHECKS, END), Copies::Nothing),
            (NotStarted, run(0, CHECKS), Copies::Begun),
            (NotStarted, run(1, END), Copies::There),
            (run(0, 1), run(1, END), Copies::There),
            (run(0, 1), run(0, END), Copies::Begun),
            // The list's own work is begun with all before it finished.
            (run(1, 1), run(1, END), Copies::Nothing),
            (Finished, run(0, 1), Copies::Nothing),
        ] {
            assert_eq!(copies([list, ahead]), want, "{list:?} {ahead:?}");
        }
        assert_eq!(list_text(7, None), "7");
        assert_eq!(
            list_text(7, Some([NotStarted, Finished])),
            "7 (not started)"
        );
        assert_eq!(list_text(7, Some([Finished, Finished])), "7 (finished)");
        assert_eq!(
            list_text(7, Some([run(2, 4), Finished])),
            "7 (between marks 2 and 4)"
        );
        assert_eq!(
            list_text(7, Some([NotStarted, run(1, 1)])),
            "7 (the card is in the copies ahead of it)"
        );
        assert_eq!(
            list_text(7, Some([NotStarted, run(0, 1)])),
            "7 (copies ahead of it begun, work before them not finished)"
        );
    }

    /// [`marks_text`] of one submission with lists 1, 2, 3... as given.
    fn marks_of(lists: &[[Progress; 2]]) -> String {
        let mut all = Submissions::new();
        let ids = (1..=lists.len() as u32).map(|id| (id, 1)).collect();
        all.sent(9, 9, ids, 0, 0);
        let waiting: Vec<&Submission> = all.unfinished(0).collect();
        marks_text(
            &waiting,
            &|(id, _)| lists.get(id as usize - 1).copied(),
            &|(id, _), done, reached| format!("L{id} {done} {reached}"),
            &|(id, _)| vec![id, id + 5],
        )
    }

    const NONE_BETWEEN: &str = "no list was between its first and last mark";
    const IN_COPIES: &str = "THE CARD IS IN THE COPIES AHEAD OF IT";
    const FIRST: &str = "(the first of these lists is the one to look at";

    /// A list hangs; the copies ahead of a healthy one behind it are begun.
    #[test]
    fn copies_begun_behind_a_list_that_hangs_are_not_blamed() {
        use Progress::{Finished, NotStarted};
        let text = marks_of(&[
            [Finished, Finished],
            [run(5, 8), Finished],
            [NotStarted, run(0, 1)],
            [NotStarted, run(0, 1)],
        ]);
        assert!(!text.contains(IN_COPIES), "{text}");
        assert!(
            text.starts_with("\n  list 2 of submission 9: L2 5 8"),
            "{text}"
        );
        assert!(
            text.contains(FIRST) && !text.contains(NONE_BETWEEN),
            "{text}"
        );
        assert!(
            text.contains("1 finished, 1 described above, 0 more begun, 2 not started; the last one finished is list 1 of submission 9; the first one with copies ahead of it begun, work before them not finished, is list 3 of submission 9"),
            "{text}"
        );
        // The hang is in a list without marks between the two.
        let text = marks_of(&[[Finished, Finished], [NotStarted, run(0, 1)]]);
        assert!(
            text.contains(NONE_BETWEEN) && !text.contains(IN_COPIES),
            "{text}"
        );
    }

    /// The hang is in the copies themselves: said once, and not denied after.
    #[test]
    fn a_hang_in_the_copies_is_said_and_not_denied() {
        use Progress::{Finished, NotStarted};
        let text = marks_of(&[
            [Finished, Finished],
            [NotStarted, run(1, 1)],
            [NotStarted, run(0, 1)],
        ]);
        assert!(
            text.starts_with(&format!("\n  list 2 of submission 9: {IN_COPIES}")),
            "{text}"
        );
        assert_eq!(text.matches(IN_COPIES).count(), 1, "{text}");
        assert!(
            text.contains(FIRST) && !text.contains(NONE_BETWEEN),
            "{text}"
        );
        // Also when the list behind them is begun.
        let text = marks_of(&[[run(0, 1), run(1, END)]]);
        assert!(
            text.contains(IN_COPIES) && text.contains("L1 0 1"),
            "{text}"
        );
        assert!(!text.contains(NONE_BETWEEN), "{text}");
    }

    /// The hang is in the checks of arguments ahead of a list: said as that,
    /// with the lists whose arguments they are.
    #[test]
    fn a_hang_in_the_checks_ahead_of_a_list_is_told_from_one_in_its_copies() {
        use Progress::{Finished, NotStarted};
        let text = marks_of(&[
            [Finished, Finished],
            [NotStarted, run(CHECKS, CHECKS)],
            [NotStarted, run(0, 1)],
        ]);
        assert!(
            text.starts_with("\n  list 2 of submission 9: THE CARD IS IN THE CHECKS OF INDIRECT ARGUMENTS AHEAD OF IT (of the lists [2, 7])"),
            "{text}"
        );
        assert!(
            !text.contains(IN_COPIES) && text.contains(FIRST) && !text.contains(NONE_BETWEEN),
            "{text}"
        );
        assert_eq!(
            list_text(7, Some([NotStarted, run(CHECKS, CHECKS)])),
            "7 (the card is in the checks of indirect arguments ahead of it)"
        );
    }

    /// The lists that are checked ahead of another are of one recording.
    #[test]
    fn the_checks_ahead_of_a_list_are_forgotten_with_its_recording() {
        let mut r = Recording::default();
        r.begin();
        r.checks = vec![4, 5];
        r.begin();
        assert!(r.checks.is_empty());
    }

    #[test]
    fn programs_in_a_row_are_said_once() {
        let note = |program| Note {
            program,
            mark: 1,
            what: What::Graphics,
            marked: false,
        };
        let notes: Vec<Note> = [1, 1, 1, 2, 1, 3].map(note).to_vec();
        assert_eq!(programs(&notes, 9, &named), "P1 x3; P2; P1; P3");
        assert_eq!(programs(&notes, 2, &named), "P1 x3; P2; and 2 more");
        assert_eq!(programs(&[], 2, &named), "");
    }

    /// The k-th marker of a history is the k-th program of the record.
    #[test]
    fn a_breadcrumb_finds_its_program() {
        let m = D3D12_AUTO_BREADCRUMB_OP_SETMARKER;
        let d = D3D12_AUTO_BREADCRUMB_OP_DISPATCH;
        let i = D3D12_AUTO_BREADCRUMB_OP_EXECUTEINDIRECT;
        let g = D3D12_AUTO_BREADCRUMB_OP_DRAWINSTANCED;
        let b = D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER;
        let note = |program| Note {
            program,
            mark: 0,
            what: What::Compute,
            marked: true,
        };
        let notes = [note(1), note(2), note(3), note(4)];
        //             0  1  2  3  4  5  6  7  8  9 10 11
        let history = [m, g, b, m, d, m, i, i, d, b, m, d];
        let text = stopped(&history, 7, &notes, &named);
        assert!(
            text.contains("that command: indirect command (the list's number 1, from 0)"),
            "{text}"
        );
        assert!(text.contains("before it in the list: 1 draws, 1 dispatches, 1 indirect commands, 0 mesh dispatches"), "{text}");
        assert!(text.contains("PROGRAM THERE: P3"), "{text}");
        assert!(
            text.contains("commands 3 to 9 may run together: P2; P3 x3 (2 indirect)"),
            "{text}"
        );
        assert!(!text.contains("names may be off"), "{text}");
        // At a marker: the program it binds.
        assert!(stopped(&history, 10, &notes, &named).contains("PROGRAM THERE: P4"));
        assert!(stopped(&history, 10, &notes[..2], &named).contains("names may be off"));
        assert!(
            stopped(&history[1..], 0, &notes, &named).contains("no program of the title bound yet")
        );
        assert_eq!(stopped(&history, 12, &notes, &named), "");
    }

    /// A copy is not blamed on the program bound before it, and what follows a
    /// pass of ours that left the title's program bound is that program's.
    #[test]
    fn a_copy_is_not_a_program() {
        let m = D3D12_AUTO_BREADCRUMB_OP_SETMARKER;
        let d = D3D12_AUTO_BREADCRUMB_OP_DISPATCH;
        let c = D3D12_AUTO_BREADCRUMB_OP_COPYRESOURCE;
        let note = |what, program| Note {
            program,
            mark: 0,
            what,
            marked: true,
        };
        let mut notes = vec![note(What::Compute, 1), note(What::Own, Own::DepthTwin.id())];
        assert_eq!(last_bound(&notes), Some(notes[0]));
        assert_eq!(last_bound(&notes[1..]), None);
        notes.push(last_bound(&notes).unwrap());
        // Bound, run; our copy; the title's next.
        let history = [m, d, m, c, m, d];
        let ours = format!(
            "that command runs no program (the last one bound: P{})",
            Own::DepthTwin.id()
        );
        let text = stopped(&history, 3, &notes, &named);
        assert!(
            text.contains(&ours) && !text.contains("PROGRAM THERE"),
            "{text}"
        );
        let text = stopped(&history, 5, &notes, &named);
        assert!(text.contains("PROGRAM THERE: P1"), "{text}");
        assert!(!text.contains("names may be off"), "{text}");
    }

    /// The breadcrumbs' values at a removed device are not taken for true
    /// ones, and a wait is told from one that is only due.
    #[test]
    fn a_fence_keeps_its_last_true_value_and_the_waits_not_met() {
        let mut t = Track::new("copy queue");
        t.sent(5, 1_000);
        t.sent(4, 2_000);
        t.waited(5, 100);
        t.waited(6, 101);
        t.saw(4, 3_000);
        t.saw(4, 4_000);
        t.saw(u64::MAX, 5_000);
        assert_eq!((t.sent, t.reached), ((5, 1_000), (4, 3_000)));
        let text = t.text(100, 13_000);
        assert!(
            text.starts_with(
                "copy queue: reached 4 of 5 sent (last moved 10 ms before, last sent 12 ms before)"
            ),
            "{text}"
        );
        assert!(
            text.ends_with("THE DIRECT QUEUE'S NEXT STEP IS A WAIT for value 5"),
            "{text}"
        );
        let text = t.text(90, 13_000);
        assert!(
            text.ends_with("is to wait for value 5 behind submission value 100"),
            "{text}"
        );
        t.saw(5, 6_000);
        assert_eq!(t.waits, [(6, 101)]);
        assert!(!t.text(100, 13_000).contains("NEXT STEP"));
        assert!(
            t.text(101, 13_000)
                .contains("NEXT STEP IS A WAIT for value 6")
        );
        t.saw(6, 7_000);
        assert_eq!(t.text(101, 13_000), "copy queue: reached 6 of 5 sent");
        t.waited(6, 102);
        assert!(t.waits.is_empty(), "met already");
        for n in 0..100 {
            t.waited(10 + n, n);
        }
        assert_eq!((t.waits.len(), t.waits[0]), (WAITS_KEPT, (46, 36)));
    }

    #[test]
    fn the_first_submission_not_finished_and_its_place() {
        let mut s = Submissions::new();
        for n in 1..=3 {
            s.sent(n, 100 + n, vec![(n as u32, 1)], 2, n);
        }
        s.frame_ends();
        for n in 4..=8 {
            s.sent(n, 100 + n, Vec::new(), 0, n);
        }
        let first = s.unfinished(104).next().unwrap();
        assert_eq!(
            (
                first.number,
                first.frame,
                first.place,
                s.of_frame(first.frame)
            ),
            (5, 1, 2, 5)
        );
        assert_eq!(s.unfinished(104).count(), 4);
        assert_eq!(s.unfinished(102).next().unwrap().place, 3);
        assert!(s.unfinished(108).next().is_none());
        for n in 9..2_000 {
            s.sent(n, 100 + n, Vec::new(), 0, n);
        }
        assert_eq!(s.all.len(), SUBMISSIONS_KEPT);
    }

    #[test]
    fn three_looks_at_the_memory_are_kept() {
        let mut all = VecDeque::new();
        for (ms, used) in [(0u64, 1u64), (100, 2), (500, 3), (1_000, 4), (1_700, 5)] {
            keep_look(&mut all, (ms * 1_000, used, 10));
        }
        assert_eq!(all.iter().map(|l| l.1).collect::<Vec<_>>(), [3, 4, 5]);
    }

    #[test]
    fn a_lists_number_is_read_from_its_name() {
        assert_eq!(list_number("victory host list 7"), Some(7));
        assert_eq!(
            list_number("victory host list 12 (a note of the debug layer)"),
            Some(12)
        );
        assert_eq!(list_number("victory host list x"), None);
        assert_eq!(list_number("victory prelude"), None);
    }

    /// The card's writes arrive, in the order of the marks, in memory of our
    /// own, which is how they outlive the device. (On the software adapter.)
    #[test]
    fn marks_arrive_in_memory_of_our_own() {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        let Ok(adapter) = crate::host::warp_adapter() else {
            return;
        };
        // SAFETY: plain creation, recording and one run on a device of the
        // test's own; everything lives until the fence is reached.
        unsafe {
            let mut device: Option<ID3D12Device> = None;
            if D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).is_err() {
                return;
            }
            let device = device.unwrap();
            let Ok(buffer) = Buffer::make(&device) else {
                return;
            };
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                    ..Default::default()
                })
                .unwrap();
            let allocator: ID3D12CommandAllocator = device
                .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
                .unwrap();
            let list: ID3D12GraphicsCommandList = device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
                .unwrap();
            assert_eq!(
                progress([buffer.words(3)[0], buffer.words(3)[1]], 9),
                Progress::NotStarted
            );
            buffer.write(&list, 3, 8, value(9, 1));
            buffer.write(&list, 3, 8, value(9, END));
            buffer.write(&list, 3, 0, value(9, 1));
            buffer.write(&list, 3, 0, value(9, 2));
            list.Close().unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            queue.Signal(&fence, 1).unwrap();
            fence.SetEventOnCompletion(1, HANDLE::default()).unwrap();
            let words = buffer.words(3);
            assert_eq!(
                words,
                [value(9, 2), value(9, 2), value(9, END), value(9, END)]
            );
            assert_eq!(
                progress([words[0], words[1]], 9),
                Progress::Running {
                    done: 2,
                    reached: 2
                }
            );
            assert_eq!(progress([words[2], words[3]], 9), Progress::Finished);
            assert_eq!(buffer.words(2), [0; 4]);
            eprintln!("marks in memory of our own: {}", buffer.own);
        }
    }

    /// Removes the host's device, as a hang does in the end.
    fn remove(host: &crate::host::Host) {
        // SAFETY: the process's own device, which nothing uses after this.
        unsafe {
            host.device.cast::<ID3D12Device5>().unwrap().RemoveDevice();
            assert!(host.device.GetDeviceRemovedReason().is_err());
        }
    }

    /// The whole way, on the card here: lists of ours that ran, one that
    /// looks as if it had stopped midway, one behind a wait that is never met;
    /// then the device goes, and the report still names the programs.
    #[test]
    #[ignore = "removes the process's device: run alone, with VICTORY_D3D12_DRED=marks"]
    fn the_report_of_marks_after_the_device_is_gone() {
        assert_eq!(mode(), Mode::Marks);
        let host = crate::host::host().expect("a device");
        assert!(buffer().expect("the buffer").own);
        let (a, b) = (Id::default().of(Vec::new), Own::Ambient.id());
        let state = |l: &crate::host::HostList| {
            let book = l.hang().unwrap();
            book.progress(book.number()).unwrap()[0]
        };
        let recorded = |programs: &[(What, u32)]| {
            let list = host.new_list().unwrap();
            let book = list.hang().unwrap().clone();
            programs
                .iter()
                .for_each(|&(what, id)| book.bound(&list.list, what, id));
            list
        };
        let ran = recorded(&[(What::Compute, a), (What::Graphics, a), (What::Compute, b)]);
        ran.close();
        assert_eq!(state(&ran), Progress::NotStarted);
        host.execute(&[&ran]);
        assert_eq!(state(&ran), Progress::Finished);
        // Recorded again: nothing of the run before counts.
        ran.reset();
        assert_eq!(state(&ran), Progress::NotStarted);
        // Without its end it looks like a list that stopped at its last mark.
        let stuck = recorded(&[(What::Compute, b), (What::Compute, a), (What::Graphics, b)]);
        let behind = recorded(&[(What::Compute, a)]);
        behind.close();
        // SAFETY: closed lists of ours; the fence lives until the device goes.
        unsafe {
            stuck.list.Close().unwrap();
            let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let never: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let queue = host.queue();
            queue.ExecuteCommandLists(&[Some(stuck.list.cast().unwrap())]);
            queue.Signal(&fence, 1).unwrap();
            fence.SetEventOnCompletion(1, Default::default()).unwrap();
            direct_waits("a wait never met", &never, 7);
            queue.Wait(&never, 7).unwrap();
            queue.ExecuteCommandLists(&[Some(behind.list.cast().unwrap())]);
        }
        let number = SENT.load(Relaxed) + 1;
        submitted(number, number, [stuck.hang(), behind.hang()].into_iter(), 3);
        memory_looked(10 << 30, 13 << 30);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(
            (state(&stuck), state(&behind)),
            (
                Progress::Running {
                    done: 3,
                    reached: 3
                },
                Progress::NotStarted
            )
        );
        remove(host);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(
            (state(&stuck), state(&behind)),
            (
                Progress::Running {
                    done: 3,
                    reached: 3
                },
                Progress::NotStarted
            )
        );
        let text = report();
        println!("{text}");
        assert!(
            text.contains(&format!(
                "the first submission not finished: number {number}"
            )),
            "{text}"
        );
        assert!(text.contains("finished up to mark 3, begun up to mark 3 of 3; NOT FINISHED, one of: a program without a name; ours: stand-in"), "{text}");
        assert!(text.contains("a wait never met: reached 0 of 0 sent; THE DIRECT QUEUE'S NEXT STEP IS A WAIT for value 7"), "{text}");
        assert!(
            text.contains(&format!(
                "{SUBMISSIONS}: reached {} of {} sent",
                number - 1,
                number - 1
            )),
            "{text}"
        );
        assert!(text.contains("10240 / 13312 MB"), "{text}");
    }
}
