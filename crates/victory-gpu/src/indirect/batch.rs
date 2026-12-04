//! Clamps of many executions in one pass: the arguments of every indirect
//! execution between two points where they may change are bounded together,
//! at the first of them.
//!
//! The executions that come after it are not known yet when the pass is
//! recorded, so it reads what to clamp from a table of jobs in upload
//! memory, which the CPU goes on filling while the list is recorded: the
//! pass is as wide as the table and its threads past the count do nothing.
//! An execution that asks for a record already in the table (the title's
//! tile classes) reads the same clamped one.
//!
//! What the records charge the list's budget is as for records clamped
//! alone, times the executions that read them.
//!
//! `VICTORY_INDIRECT_BATCH_WIDE=1` (off by default) makes the tables 1,024
//! jobs long, read from up to 8 host copies ([`Shape`]): 256 and 4 end
//! batches with nothing of the title's between them. The records are bounded
//! as before. (Ported from ReVIctory, GPL-3.0, without its
//! `VICTORY_CLAMP_SCAN`, which needs `VICTORY_INDIRECT_REST=1`.)
//!
//! `VICTORY_INDIRECT_BATCH_WIDE=2` (off by default): up to 4,096 jobs, read
//! from up to 16 host copies, the most a job's word can name. The width of a
//! pass is settled when it is recorded, before its jobs are known, and a
//! thread group costs a little even when it has nothing to do. So a table
//! begins with the 1,024 jobs of `=1` (the same 16 groups), and only the one
//! that follows a full table has 4,096 ([`Shape::after`]). (Dispatching
//! through a group count in the table itself would be exact, but the card's
//! front end would stand for the read of it over the bus in every pass.)
//!
//! Which shaders end an open batch is [`Since`]; what ended the ones before
//! is counted ([`opened`], [`line`]).

use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;

use super::front::Ranges;
use super::{Clamp, Wait, pre_clamp_barriers};
use crate::host::transition;

/// The jobs of a pass of the default shape.
pub(crate) const JOBS: u32 = 256;
/// The jobs of a wide one (`VICTORY_INDIRECT_BATCH_WIDE=1`).
pub(crate) const WIDE_JOBS: u32 = 1024;
/// The bytes of a default table in upload memory: the count, then the jobs.
#[cfg(test)]
pub(crate) const TABLE: u64 = table_bytes(JOBS);
/// The bytes of a clamped record's place in the scratch buffer.
pub(crate) const SLOT: u32 = 32;
/// The source buffers a pass of the default shape can read.
pub(crate) const SOURCES: usize = 4;
/// The source buffers of a wide one.
const WIDE_SOURCES: usize = 8;
/// The jobs of the table that follows a full one with
/// `VICTORY_INDIRECT_BATCH_WIDE=2`.
pub(crate) const WIDEST_JOBS: u32 = 4096;
/// The most source buffers a pass of any shape reads (`=2`; a job's word has
/// four bits for the one it names).
pub(crate) const MOST_SOURCES: usize = 16;
/// The most executions charged by one job: the most a record costs (2^26)
/// as often still fits 32 bits.
pub(crate) const TIMES: u32 = 31;
/// The same in a wide table, which stays open past the title's waits, so that
/// one record may be read many times from it. A job runs whole or not at all:
/// with 31 a record of 5 million threads, read 31 times, asked for more than
/// the list's budget (2^27) at once, and none of the 31 ran. In eights most do
/// (so they did in mode 2, whose waits put them into several passes).
const WIDE_TIMES: u32 = 8;

/// The bytes of a table of `jobs` jobs.
pub(crate) const fn table_bytes(jobs: u32) -> u64 {
    16 + 16 * jobs as u64
}

/// What a pass looks like: its jobs and the sources it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub(crate) jobs: u32,
    pub(crate) sources: usize,
    /// The jobs of the table behind a full one ([`Shape::after`]).
    pub(crate) most: u32,
    /// The most executions one job is charged for.
    pub(crate) times: u32,
}

impl Shape {
    /// The shape without the switch.
    pub(crate) const NARROW: Shape = Shape { jobs: JOBS, sources: SOURCES, most: JOBS, times: TIMES };
    /// The shape with it (`VICTORY_INDIRECT_BATCH_WIDE=1`).
    pub(crate) const WIDE: Shape = Shape { jobs: WIDE_JOBS, sources: WIDE_SOURCES, most: WIDE_JOBS, times: WIDE_TIMES };
    /// The shape with `VICTORY_INDIRECT_BATCH_WIDE=2`.
    pub(crate) const WIDEST: Shape =
        Shape { jobs: WIDE_JOBS, sources: MOST_SOURCES, most: WIDEST_JOBS, times: WIDE_TIMES };

    /// The shape of this run's passes.
    pub(crate) fn current() -> Shape {
        static SHAPE: std::sync::OnceLock<Shape> = std::sync::OnceLock::new();
        *SHAPE.get_or_init(|| {
            let asked = std::env::var("VICTORY_INDIRECT_BATCH_WIDE");
            let (shape, wide) = match asked.as_deref() {
                Ok("1") => (Shape::WIDE, 1),
                Ok("2") => (Shape::WIDEST, 2),
                _ => (Shape::NARROW, 0),
            };
            if wide > 0 {
                tracing::info!(
                    jobs = shape.jobs,
                    after_a_full_one = shape.most,
                    sources = shape.sources,
                    "batched argument clamps: wider tables (VICTORY_INDIRECT_BATCH_WIDE={wide})"
                );
            }
            shape
        })
    }

    /// The shape of the batch that follows one that ended for `ended`: the
    /// list has shown that it fills a table.
    pub(crate) fn after(self, ended: Ended) -> Shape {
        match ended {
            Ended::Full => Shape { jobs: self.most, ..self },
            _ => self,
        }
    }

    /// The bytes of one scratch buffer of the clamped records
    /// (`crate::host::HostList::batch_place`): as many batches as fit in
    /// `least`, or one of the widest.
    pub(crate) fn scratch_bytes(self, least: u64) -> u64 {
        least.max(u64::from(self.most) * u64::from(SLOT))
    }

    /// The bytes of its table.
    pub(crate) fn table(&self) -> u64 {
        table_bytes(self.jobs)
    }

    /// Its HLSL.
    pub(crate) fn source(&self) -> String {
        use std::fmt::Write;
        let n = self.sources;
        let srvs: Vec<String> = (0..=n).map(|i| format!("SRV(t{i})")).collect();
        let mut s = format!("#define RS \"{}, UAV(u0), UAV(u1)\"\n", srvs.join(", "));
        for i in 0..n {
            let _ = writeln!(s, "ByteAddressBuffer src{i} : register(t{i});");
        }
        let _ = writeln!(s, "ByteAddressBuffer jobs : register(t{n});");
        s += "uint load(uint source, uint at) {\n";
        for i in 0..n - 1 {
            let _ = writeln!(s, "    if (source == {i}) return src{i}.Load(at);");
        }
        let _ = writeln!(s, "    return src{}.Load(at);\n}}", n - 1);
        s += BODY;
        s
    }
}

/// The pass, after the buffers it reads and `load` ([`Shape::source`]).
///
/// The table `jobs` holds the count, 12 bytes of nothing, then per job:
/// source (bits 0-3), kind (4-7), words (8-11) and the executions that read
/// it (16-31); the record's offset in the source; its place in the scratch
/// buffer; nothing.
const BODY: &str = r#"
RWByteAddressBuffer dst_args : register(u0);
RWByteAddressBuffer budget : register(u1);
static const uint BUDGET = 1u << 27;
static const uint GROUPS = 1u << 20;
groupshared uint costs[64];
groupshared uint fits[64];
groupshared uint largest_asked;
groupshared uint all_asked;
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    uint count = jobs.Load(0);
    bool active = id.x < count;
    uint4 job = uint4(0, 0, 0, 0);
    uint record[5] = {0, 0, 0, 0, 0};
    uint cost = 0;
    uint asked = 0;
    uint kind = 0;
    uint words = 0;
    if (gi == 0) {
        largest_asked = 0;
        all_asked = 0;
    }
    // As the clamp of one execution (`super::SOURCE`) bounds them.
    if (active) {
        job = jobs.Load4(16 + id.x * 16);
        kind = (job.x >> 4) & 15;
        words = min((job.x >> 8) & 15, 5);
        for (uint w = 0; w < words; w++) {
            record[w] = load(job.x & 15, job.y + w * 4);
        }
        if (kind <= 1) {
            if (record[0] >= 1u << 23) {
                record[0] = 0;
                record[1] = 0;
            }
            record[1] = min(record[1], (1u << 26) / max(record[0], 1u));
            cost = record[0] * record[1];
        } else if (kind == 2) {
            uint3 g = uint3(record[0], record[1], record[2]);
            g = min(g, uint3(g.x <= WIDEST ? WIDEST : 65535u, 65535u, 65535u));
            if ((g.y != 0 && g.x > GROUPS / g.y) || (g.z != 0 && g.x * g.y > GROUPS / g.z)) {
                g = uint3(0, 0, 0);
            }
            cost = g.x * g.y * g.z * 64u;
            record[0] = g.x;
            record[1] = g.y;
            record[2] = g.z;
        } else {
            // The console supplies only X for mesh dispatches.
            if (record[0] > 65535u) {
                record[0] = 0;
                record[1] = 0;
                record[2] = 0;
            } else {
                record[1] = 1;
                record[2] = 1;
            }
            asked = record[0];
            cost = record[0] * 128u;
        }
        cost *= job.x >> 16;
    }
    costs[gi] = cost;
    GroupMemoryBarrierWithGroupSync();
    if (active && kind > 2) {
        uint was;
        InterlockedMax(largest_asked, asked, was);
        InterlockedAdd(all_asked, min(asked, 1u << 24), was);
    }
    uint first = id.x - gi;
    uint n = count > first ? min(64u, count - first) : 0u;
    if (gi == 0 && n > 0) {
        uint before;
        budget.InterlockedOr(0, 0, before);
        [allow_uav_condition]
        while (before < BUDGET) {
            uint next = before;
            for (uint j = 0; j < n; j++) {
                uint c = costs[j];
                if (c > 0 && next < BUDGET) {
                    next = (BUDGET - next < c) ? (REST ? BUDGET : next) : (next + c);
                }
            }
            if (next == before) break;
            uint prev;
            budget.InterlockedCompareExchange(0, before, next, prev);
            if (prev == before) break;
            before = prev;
        }
        uint at = before;
        uint refused = 0;
        uint biggest = 0;
        for (uint k = 0; k < n; k++) {
            uint c = costs[k];
            uint fit = 1;
            if (c > 0) {
                fit = (at < BUDGET && BUDGET - at >= c) ? 1u : 0u;
                at = (at >= BUDGET || BUDGET - at < c) ? (REST ? BUDGET : at) : (at + c);
                refused += 1 - fit;
                biggest = max(biggest, c);
            }
            fits[k] = fit;
        }
        // Diagnostics: the records that run empty for want of budget, and
        // the largest cost there was (small ones are not told).
        uint told;
        if (refused > 0) {
            budget.InterlockedAdd(12, refused, told);
        }
        if (biggest >= (1u << 22)) {
            budget.InterlockedMax(16, biggest, told);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (gi == 0 && n > 0 && all_asked > 0) {
        uint was;
        budget.InterlockedMax(4, largest_asked, was);
        budget.InterlockedAdd(8, all_asked, was);
    }
    if (!active) {
        return;
    }
    if (fits[gi] == 0) {
        record[0] = 0;
        record[1] = 0;
        if (kind > 1) {
            record[2] = 0;
        }
    }
    for (uint s = 0; s < words; s++) {
        dst_args.Store(job.z + s * 4, record[s]);
    }
}
"#;

/// The words of a record of `kind` (PC argument numbering).
pub(crate) fn words(kind: u32) -> Option<u32> {
    super::min_stride(kind).map(|bytes| bytes / 4)
}

/// A job's first word.
pub(crate) fn job(source: u32, kind: u32, times: u32) -> u32 {
    source | (kind << 4) | (words(kind).unwrap_or(0) << 8) | (times << 16)
}

/// The jobs of a pass as the CPU fills them ([`BODY`]), and where it
/// keeps which record is where.
#[derive(Default)]
pub(crate) struct Table {
    /// The table in upload memory ([`table_bytes`] of `jobs`).
    at: usize,
    /// The place of the first clamped record in the scratch buffer.
    base: u32,
    /// The jobs it has room for.
    jobs: u32,
    /// The host copies it can read, by number ([`crate::shadow::Shadow::id`];
    /// 0: none).
    sources: [u64; MOST_SOURCES],
    /// How many of `sources` the pass reads.
    reads: usize,
    /// The most executions a job is charged for ([`Shape::times`]).
    most_times: u32,
    /// How many executions each job is charged for so far.
    times: Vec<u32>,
    /// The job of a record (source, offset, kind).
    known: std::collections::HashMap<(u32, u32, u32), u32>,
}

impl Table {
    /// A table of [`JOBS`] jobs at `at`, with no job yet.
    ///
    /// # Safety
    /// As [`Table::with_shape`]'s.
    #[cfg(test)]
    pub(crate) unsafe fn new(at: *mut u8, base: u32, sources: [u64; SOURCES]) -> Table {
        // SAFETY: the caller's.
        unsafe { Table::with_shape(at, base, &sources, Shape::NARROW) }
    }

    /// A table for a pass of `shape` at `at` that reads `sources` (as many
    /// as the shape has, at most), with no job yet.
    ///
    /// # Safety
    /// `at` is [`Shape::table`] bytes of mapped upload memory, 4-byte
    /// aligned, that live until the list that reads them is recorded and is
    /// not run before.
    pub(crate) unsafe fn with_shape(at: *mut u8, base: u32, sources: &[u64], shape: Shape) -> Table {
        // SAFETY: the caller's.
        unsafe { at.cast::<u32>().write_volatile(0) };
        let mut named = [0; MOST_SOURCES];
        for (to, from) in named.iter_mut().zip(sources.iter().take(shape.sources)) {
            *to = *from;
        }
        Table {
            at: at as usize,
            base,
            jobs: shape.jobs,
            sources: named,
            reads: shape.sources,
            most_times: shape.times,
            ..Table::default()
        }
    }

    /// The jobs it has.
    pub(crate) fn len(&self) -> u32 {
        self.times.len() as u32
    }

    /// The pass can read the host copy `id` from here on, as its source of
    /// the number that comes back (a pass that is not recorded yet), if the
    /// table takes the record of `kind` at `offset` of it. Else why not, and
    /// the copy has no place.
    pub(crate) fn add_source(&mut self, id: u64, offset: u64, kind: u32) -> Result<usize, Refused> {
        let free = self.sources[..self.reads].iter().position(|&s| s == 0).ok_or(Refused::Buffer)?;
        record_at(offset, kind)?;
        if self.len() >= self.jobs {
            return Err(Refused::Full);
        }
        self.sources[free] = id;
        Ok(free)
    }

    /// [`Table::try_place`], whatever stands in the way.
    #[cfg(test)]
    pub(crate) fn place(&mut self, id: u64, offset: u64, kind: u32) -> Option<u64> {
        self.try_place(id, offset, kind).ok()
    }

    /// The place in the scratch buffer of the record of `kind` at `offset`
    /// of the host copy `id`, once the pass has run: a job of it is added if
    /// there is none. Else why it cannot be.
    pub(crate) fn try_place(&mut self, id: u64, offset: u64, kind: u32) -> Result<u64, Refused> {
        let reads = &self.sources[..self.reads];
        let source = reads.iter().position(|&s| s == id && s != 0).ok_or(Refused::Buffer)? as u32;
        let offset = record_at(offset, kind)?;
        let key = (source, offset, kind);
        let table = self.at as *mut u32;
        let place = |i: u32| u64::from(self.base + i * SLOT);
        if let Some(&i) = self.known.get(&key)
            && self.times[i as usize] < self.most_times
        {
            self.times[i as usize] += 1;
            // SAFETY: the job's own word of the table ([`Table::with_shape`]).
            unsafe { table.add(4 + 4 * i as usize).write_volatile(job(source, kind, self.times[i as usize])) };
            return Ok(place(i));
        }
        let i = self.times.len() as u32;
        if i >= self.jobs {
            return Err(Refused::Full);
        }
        self.times.push(1);
        self.known.insert(key, i);
        // SAFETY: inside the table: fewer than its jobs before it.
        unsafe {
            let to = table.add(4 + 4 * i as usize);
            to.write_volatile(job(source, kind, 1));
            to.add(1).write_volatile(offset);
            to.add(2).write_volatile(self.base + i * SLOT);
            to.add(3).write_volatile(0);
            table.write_volatile(i + 1);
        }
        Ok(place(i))
    }
}

/// The offset of a record of `kind` as a job says it, if a pass can read it.
fn record_at(offset: u64, kind: u32) -> Result<u32, Refused> {
    let offset = u32::try_from(offset).ok().filter(|o| o.is_multiple_of(4)).ok_or(Refused::Record)?;
    words(kind).and_then(|words| offset.checked_add(words * 4)).ok_or(Refused::Record)?;
    Ok(offset)
}

/// Why a table does not take a record ([`Table::try_place`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// Its pass does not read that buffer.
    Buffer,
    /// It has no room for another job.
    Full,
    /// No pass reads such a record (its place, its kind).
    Record,
}

impl Refused {
    /// What ended the batch whose table refused a record.
    pub(crate) fn ended(self) -> Ended {
        match self {
            Refused::Full => Ended::Full,
            Refused::Buffer | Refused::Record => Ended::Elsewhere,
        }
    }
}

/// Title ranges shaders were declared to write since a pass was recorded
/// (`VICTORY_INDIRECT_BATCH=3` and `4`): a record in none of them is as the pass
/// read it. Past [`Ranges::MOST`] ranges every record counts as written.
/// (Kept in order and joined: a list that writes two buffers in turn, in small
/// pieces, filled a plain list of them, which each execution went through.)
#[derive(Default)]
pub(crate) struct WriteLog(Ranges);

impl WriteLog {
    /// Shaders may write `len` bytes from `address` on.
    pub(crate) fn note(&mut self, address: u64, len: u64) {
        self.0.add(address, len);
    }

    /// Whether shaders may have written any of `len` bytes from `address` on.
    pub(crate) fn touches(&self, address: u64, len: u64) -> bool {
        self.0.touches(address, len)
    }

    /// Whether shaders may have written anything.
    pub(crate) fn any(&self) -> bool {
        !self.0.is_empty()
    }
}

/// The longest write log since the last line ([`why`]).
static LONGEST: AtomicU64 = AtomicU64::new(0);

/// A list lets go of `log` (asked with [`why`]).
pub(crate) fn log_ends(log: &WriteLog) {
    LONGEST.fetch_max(log.0.pieces() as u64, Ordering::Relaxed);
}

/// What an open batch has to know of the shaders recorded since its pass
/// (`crate::draw::batches`; `mode`: that setting).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Since {
    /// Some can store to buffers.
    pub(crate) wrote: bool,
    /// One of them stores by raw address: anywhere, and no list is told.
    pub(crate) anywhere: bool,
    /// One of them stores where the list was not told of. (Of use where
    /// `VICTORY_AB` changes the setting while a batch is open: with 4 alone
    /// such a shader ends it at once.)
    pub(crate) untold: bool,
    /// The title waited or drew after one of them, and the batch stayed open:
    /// records it read before that may be old. (Of use as `untold` is: with 2
    /// alone such a wait ends it.)
    pub(crate) passed_wait: bool,
}

impl Since {
    /// A dispatch was recorded whose shader can store to buffers; `told`: the
    /// list was told of every range it may write. Whether the batch stays
    /// open past it.
    pub(crate) fn stored(&mut self, mode: u8, told: bool) -> bool {
        self.wrote = true;
        self.untold |= !told;
        match mode {
            2 | 3 => true,
            4 => told,
            _ => false,
        }
    }

    /// Whether the batch ends where the title waits for earlier work, or
    /// draws.
    pub(crate) fn ends_at_wait(&self, mode: u8) -> bool {
        match mode {
            3 => self.wrote && self.anywhere,
            // (There an execution's own record says whether the batch has it.)
            4 => self.anywhere || self.untold,
            _ => self.wrote,
        }
    }

    /// The title waits for earlier work, or draws. Whether the batch stays
    /// open past it ([`Since::ends_at_wait`]).
    pub(crate) fn waited(&mut self, mode: u8) -> bool {
        if self.ends_at_wait(mode) {
            return false;
        }
        self.passed_wait |= self.wrote;
        true
    }

    /// Whether an execution cannot read its record from the batch. `written`:
    /// the record lies in a range the list was told of since the pass.
    pub(crate) fn stale(&self, mode: u8, written: impl FnOnce() -> bool) -> bool {
        match mode {
            // (`passed_wait`: never so but where `VICTORY_AB` changed the
            // setting.) And a record a shader since the pass is told to have
            // written ([`written_rule`]): the title's meshlet culling runs
            // three indirect dispatches with no wait between them, the last
            // of which reads arguments the first two write. Clamped in their
            // batch it read what lay there before them, and the card stood.
            2 => {
                self.passed_wait
                    || match written_rule() {
                        0 => false,
                        1 => written(),
                        _ => self.anywhere || self.untold || written(),
                    }
            }
            3 => written(),
            4 => self.anywhere || self.untold || written(),
            // (As with 2.)
            _ => self.wrote,
        }
    }
}

/// `VICTORY_INDIRECT_BATCH_WRITTEN`, with `VICTORY_INDIRECT_BATCH=2`: when an
/// execution opens a batch of its own for what shaders did since the open
/// batch's pass. 2 (the setting without the variable): where a shader was told
/// to write its record, or one ran that can write where the list was not told
/// of. 1: the first alone (Darner 4938c39, GPL-3.0: on its author's Arc A770
/// the device was lost at the third of the title's three culling dispatches in
/// two runs of two, and not with this). 0: neither, as before.
pub(crate) fn written_rule() -> u8 {
    static RULE: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *RULE.get_or_init(|| match std::env::var("VICTORY_INDIRECT_BATCH_WRITTEN").as_deref().map(str::trim) {
        Ok("0") => 0,
        Ok("1") => 1,
        _ => 2,
    })
}

/// Whether a dispatch counts as one that may have written arguments. Those
/// are read from buffers alone, so one whose shader stores to no buffer (it
/// writes textures: lighting tiles, post passes) leaves the open batch as it
/// is, as a draw that stores to none does, with `texture_dispatches`
/// (`VICTORY_BATCH_TEXTURE_DISPATCHES`, on by default; `=0`: every dispatch
/// counts, as before). (Ported from jaxe, GPL-3.0.)
pub(crate) fn dispatch_writes(stores: bool, texture_dispatches: bool) -> bool {
    stores || !texture_dispatches
}

/// What ended the batch before the one that is opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Ended {
    /// There is none before it in its list.
    #[default]
    First,
    /// A shader that can store to buffers (with 2: at the next wait or draw).
    Stored,
    /// With 4, a shader not all of whose stores the list was told of.
    Untold,
    /// A copy of the title's.
    Copied,
    /// The record lies in a range declared written since its pass (3, 4).
    Written,
    /// Its table was full.
    Full,
    /// It did not read the record's buffer.
    Elsewhere,
}

/// Batches opened since the last line, by [`Ended`].
static OPENED: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
/// Executions that read from an open batch ([`why`]).
static READ: AtomicU64 = AtomicU64::new(0);
/// Clamp passes that are no batch's (records with a count, windows).
static ALONE: AtomicU64 = AtomicU64::new(0);
/// By program and reason: the batches it ended ([`why`], [`Ended::Untold`]).
static UNTOLD: std::sync::Mutex<Option<std::collections::HashMap<String, u64>>> = std::sync::Mutex::new(None);

/// `VICTORY_BATCH_WHY=1`: the frame lines say what ended batches.
pub(crate) fn why() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_BATCH_WHY"))
}

/// A batch's pass was recorded; `after`: what ended the one before.
pub(crate) fn opened(after: Ended) {
    OPENED[after as usize].fetch_add(1, Ordering::Relaxed);
}

/// An execution read its record from an open batch (asked with [`why`]).
pub(crate) fn read_from_one() {
    READ.fetch_add(1, Ordering::Relaxed);
}

/// A clamp pass was recorded that is no batch's.
pub(super) fn clamped_alone() {
    ALONE.fetch_add(1, Ordering::Relaxed);
}

/// A shader of `program` ended a batch, as not all it stores is told of
/// (asked with [`why`]).
pub(crate) fn ended_by(program: &str, reason: &str) {
    let mut by = UNTOLD.lock().unwrap_or_else(|e| e.into_inner());
    *by.get_or_insert_with(Default::default).entry(format!("{program} ({reason})")).or_default() += 1;
}

/// The frame lines of the batches: per frame of the last `frames`.
pub(crate) fn line(frames: f64) {
    let per = |n: &AtomicU64| n.swap(0, Ordering::Relaxed) as f64 / frames;
    let [first, stored, untold, copied, written, full, elsewhere] = OPENED.each_ref().map(per);
    let alone = per(&ALONE);
    let batches = first + stored + untold + copied + written + full + elsewhere;
    super::front::line(frames);
    if batches + alone == 0.0 {
        return;
    }
    let (mode, shape) = (crate::draw::batches(), Shape::current());
    tracing::info!(
        "indirect argument checks per frame: {batches:.0} batch passes (VICTORY_INDIRECT_BATCH={mode}; up to {} records \
         of {} buffers each), {alone:.0} passes of one execution",
        shape.most,
        shape.sources
    );
    if !why() {
        return;
    }
    let read = per(&READ);
    let longest = LONGEST.swap(0, Ordering::Relaxed);
    let asked = crate::pipeline::BOUND_SAID.each_ref().map(|n| n.swap(0, Ordering::Relaxed));
    let mut by: Vec<_> = UNTOLD.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default().into_iter().collect();
    by.sort_by_key(|u| std::cmp::Reverse(u.1));
    tracing::info!(
        "  batch passes per frame by what ended the batch before (VICTORY_BATCH_WHY=1): {first:.0} the first of their list, \
         {stored:.0} a shader that stores to buffers, {untold:.0} one whose stores are not all known, {copied:.0} a copy, \
         {written:.0} a record in a range written since the pass, {full:.0} a full table, {elsewhere:.0} a record of another buffer; {read:.0} \
         executions read from an open batch; the longest list of ranges written since a pass: {longest}; \
         shaders looked at since: {} store through declared views alone, {} do not; \
         ended for stores not known: {}",
        asked[0],
        asked[1],
        by.iter().take(16).map(|(name, n)| format!("{name} {:.1}", *n as f64 / frames)).collect::<Vec<_>>().join(", ")
    );
}

/// Records the pass over the table at `jobs` (a host address) into `dst`,
/// which is in state `before` and left in `INDIRECT_ARGUMENT`: ordered after
/// earlier shader writes to `source_bufs` (the title's argument passes) and
/// `budget.0` (earlier clamps on this list), or to anything, as `wait` says,
/// before what reads the clamped records. `c` is of `shape`, which says how many of
/// `sources` it reads (the first again for those there are none of).
pub(super) fn record(
    (c, shape): (&Clamp, Shape),
    l: &ID3D12GraphicsCommandList,
    (dst, before): (&ID3D12Resource, D3D12_RESOURCE_STATES),
    (budget_buf, budget_gpu): (&ID3D12Resource, u64),
    (source_bufs, sources): (&[&ID3D12Resource], &[u64]),
    jobs: u64,
    wait: Wait,
) {
    #[cfg(feature = "diagnostics")]
    let waits = crate::copystat::barrier_test() & 2 == 0;
    #[cfg(not(feature = "diagnostics"))]
    let waits = true;
    let mut uavs: [&ID3D12Resource; MOST_SOURCES + 1] = [budget_buf; MOST_SOURCES + 1];
    let n = source_bufs.len().min(shape.sources);
    uavs[..n].copy_from_slice(&source_bufs[..n]);
    uavs[n] = budget_buf;
    let (first, first_len) =
        pre_clamp_barriers::<{ MOST_SOURCES + 2 }>(&uavs[..=n], dst, before, wait.only_if(waits));
    let after = transition(
        dst,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
    );
    // SAFETY: an open list; our root signature and pipeline; live buffers:
    // the sources and the table are read in the common state (promoted).
    unsafe {
        crate::barstat::rb(l, &first[..first_len]);
        l.SetComputeRootSignature(&c.root);
        l.SetPipelineState(&c.pso);
        for i in 0..shape.sources {
            let source = sources.get(i).or(sources.first()).copied().unwrap_or(0);
            l.SetComputeRootShaderResourceView(i as u32, source);
        }
        let n = shape.sources as u32;
        l.SetComputeRootShaderResourceView(n, jobs);
        l.SetComputeRootUnorderedAccessView(n + 1, dst.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(n + 2, budget_gpu);
        l.Dispatch(shape.jobs.div_ceil(64), 1, 1);
        // `dst`'s transition makes the clamped records visible to
        // `ExecuteIndirect`; `budget_buf` is ordered by the next clamp's
        // scoped UAV barrier or `card_budget_out`'s copy transition.
        crate::barstat::rb(l, &[after]);
    }
}

#[cfg(test)]
mod tests {
    use super::{Ranges, Since, WriteLog, dispatch_writes};

    /// With 4 a record in a range written since the pass opens a new batch,
    /// and one past the range does not.
    #[test]
    fn a_record_written_since_the_pass_is_stale() {
        let mut log = WriteLog::default();
        log.note(0x1000, 0x100);
        let mut since = Since::default();
        assert!(since.stored(4, true));
        let stale = |at: u64| since.stale(4, || log.touches(at, 12));
        assert!(stale(0x1000));
        assert!(stale(0x10f8), "its first 8 bytes lie in the range");
        assert!(!stale(0x1100 + 8), "8 bytes past the range");
        assert!(!stale(0x1100), "right behind it");
        assert!(!stale(0xff4), "right before it");
        assert!(stale(0xff8));
        // Neither the title's waits nor its draws end it, and a list the next
        // pass was opened in was told of nothing yet.
        assert!(!since.ends_at_wait(4));
        assert!(!since.stale(4, || WriteLog::default().touches(0x1000, 12)));
    }

    /// A dispatch that writes textures alone leaves the batch open, one that
    /// stores to buffers does not.
    #[test]
    fn a_texture_dispatch_leaves_the_batch_open() {
        assert!(!dispatch_writes(false, true));
        assert!(dispatch_writes(true, true));
        assert!(dispatch_writes(false, false), "as before with the switch off");
        assert!(dispatch_writes(true, false));
        for mode in [0, 1] {
            assert!(!Since::default().stored(mode, false));
        }
        // With 2 and 3 a dispatch is noted, and ends it at the next wait (3:
        // only if it stores by address).
        for mode in [2, 3] {
            let mut since = Since::default();
            assert!(!since.ends_at_wait(mode));
            assert!(since.stored(mode, false));
            assert_eq!(since.ends_at_wait(mode), mode == 2);
            since.anywhere = true;
            assert!(since.ends_at_wait(mode));
            // (With 2 a shader that stores by raw address makes every later
            // record of the batch one that may be old.)
            assert!(since.stale(mode, || true));
            assert_eq!(since.stale(mode, || false), mode == 2);
        }
    }

    /// With 4 a shader that stores by raw address ends the batch, whatever
    /// the ranges say.
    #[test]
    fn a_store_by_raw_address_ends_the_batch() {
        let mut since = Since { anywhere: true, ..Since::default() };
        assert!(since.stale(4, || false));
        assert!(since.ends_at_wait(4));
        assert!(!since.stored(4, false), "not all of its stores are told of");
        // A setting changed while the title runs: what was recorded with 2 is
        // not known with 4.
        let mut since = Since::default();
        assert!(since.stored(2, false));
        assert!(since.stale(4, || false) && since.ends_at_wait(4));
        // And a batch 4 left open past a shader that stores ends with 1.
        let mut since = Since::default();
        assert!(since.stored(4, true));
        assert!(since.stale(1, || false) && since.ends_at_wait(2));
    }

    /// A batch that 4 or 3 left open past a wait after a store is not read
    /// from with 2, which ends it at such a wait (`VICTORY_AB` changing the
    /// setting while a batch is open).
    #[test]
    fn a_wait_passed_after_a_store_is_not_passed_with_2() {
        for mode in [3, 4] {
            let mut since = Since::default();
            assert!(since.waited(mode), "nothing stored yet");
            assert!(!since.stale(2, || false), "a wait before any store tells nothing");
            assert!(since.stored(mode, true));
            assert!(!since.stale(2, || false), "it did not write the record, and the list was told of all it wrote");
            assert!(since.stale(2, || true), "it wrote the record");
            assert!(since.waited(mode));
            assert!(since.stale(2, || false));
            // By the ranges it is as it was.
            assert_eq!((since.stale(mode, || false), since.stale(mode, || true)), (false, true));
        }
        // With 2 all the while the wait ends it, so it never is.
        let mut since = Since::default();
        assert!(since.waited(2));
        assert!(since.stored(2, false));
        assert!(!since.waited(2));
        assert!(!since.passed_wait);
    }

    /// With 2 an execution whose record a shader wrote since the pass opens a
    /// batch of its own, though the title did not wait in between: its three
    /// culling dispatches.
    #[test]
    fn with_2_a_written_record_is_stale_without_a_wait() {
        let mut log = WriteLog::default();
        let mut since = Since::default();
        assert!(!since.stale(2, || log.touches(0x2000, 12)), "nothing ran since the pass");
        assert!(since.stored(2, true));
        log.note(0x2000, 0x40);
        assert!(since.stale(2, || log.touches(0x2000, 12)));
        assert!(!since.stale(2, || log.touches(0x2040, 12)), "the record behind what was written");
        // A shader the list was not told all of may have written any record.
        assert!(since.stored(2, false));
        assert!(since.stale(2, || false));
    }

    #[test]
    fn write_log() {
        let mut log = WriteLog::default();
        assert!(!log.touches(0x1000, 16));
        log.note(0x1000, 0x100);
        log.note(0x1000, 0x100);
        log.note(0x1080, 0x100);
        assert_eq!(log.0.iter().collect::<Vec<_>>(), [(0x1000, 0x1180)]);
        assert!(log.touches(0x1170, 16));
        assert!(log.touches(0xff8, 16));
        assert!(!log.touches(0x1180, 16));
        assert!(!log.touches(0xff0, 16));
        log.note(0x8000, 0);
        assert!(!log.touches(0x8000, 4));
        log.note(0x9000, 0x10);
        log.note(0x1010, 0x10);
        assert_eq!(log.0.iter().collect::<Vec<_>>(), [(0x1000, 0x1180), (0x9000, 0x9010)]);
    }

    /// Two buffers written in turn, in small pieces: two ranges, however many
    /// pieces (they were one range each, and then "anything").
    #[test]
    fn pieces_of_two_buffers_in_turn_are_two_ranges() {
        let mut log = WriteLog::default();
        assert!(!log.any());
        for i in 0..4096u64 {
            log.note(0x10_0000 + i * 0x20, 0x20);
            log.note(0x90_0000 + i * 0x20, 0x20);
        }
        assert!(log.any());
        assert_eq!(log.0.pieces(), 2);
        assert!(log.touches(0x10_0000, 12) && log.touches(0x90_0000 + 4095 * 0x20, 12));
        assert!(!log.touches(0x80_0000, 12), "between the two: not written");
    }

    #[test]
    fn write_log_full() {
        let mut log = WriteLog::default();
        for i in 0..Ranges::MOST as u64 {
            log.note(i * 0x100, 0x10);
        }
        assert!(!log.touches(0x80, 16));
        assert_eq!(log.0.pieces(), Ranges::MOST);
        log.note(u64::MAX - 0x100, 0x10);
        assert!(log.0.pieces() > Ranges::MOST);
        assert!(log.touches(0x80, 16) && log.any());
    }
}
