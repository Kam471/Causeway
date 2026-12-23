//! The decoded-result store: the bytes a BCPack request with a file source
//! decoded to, kept across runs so that the same request again is a read
//! of the store and a copy, with no inflate and no BCPack decode.
//!
//! An entry is keyed by what decides its bytes: the file as the title
//! opened it (its path, size and modification time), the source offset and
//! size, the size between the zlib and BCPack stages (with zlib), the
//! options' decoding bits and the destination size. A request from a
//! memory source is never served, and a decode that failed is never
//! stored.
//!
//! Two files in `dstorage` of the cache: `data.bin`, records one after
//! another (magic, path length, key, path, decoded bytes), and `index.bin`,
//! one fixed record per entry (key, where its data record starts, its
//! lengths, the decoded bytes' CRC-32, the record's own CRC-32), appended
//! after the data record. Both start with the store's identity: a magic and
//! the BLAKE3 of the store's format, the BCPack decoder's source and tables,
//! and this module's sources; another identity empties both.
//!
//! `data.bin` is written round (from DropItLikeItsHot's
//! `DILIH_DSTORAGE_DISK_CACHE_GB`, ba9803b76): once the next record would
//! pass `LARP_DSTORAGE_CACHE_GB` (8 by default) it goes back to the start,
//! and the entries it overwrites leave the index first. At each such turn
//! `index.bin` is written anew with the entries left (written aside, then
//! renamed over), so it does not grow without end.
//!
//! At the start the index is read whole and replayed in order (a record
//! drops the earlier ones its data overlaps; the last one's end is where
//! writing goes on): a record whose CRC fails or that points past the data
//! or the cap is ignored, a torn record at the end is cut off. A hit reads
//! the record and checks its magic, key, path and CRC before it is served;
//! one that fails (torn by a crash, or overwritten since) is dropped from
//! the index and decoded again: a crash costs results, never wrong bytes.
//!
//! Entries are written by one thread from a queue of at most 256 MiB of
//! decoded bytes; a result that does not fit is not stored (counted).
//! Nothing that would grow `data.bin` is written while its drive has under
//! `LARP_STORE_MIN_FREE_GB` free (50 by default, `0` turns the floor off;
//! Shiraz 2.6's 50 GB floor replaces the fixed 20 GB, the page file's room).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::OpenOptions;
use std::os::windows::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use super::{BCPACK, MEMORY_SOURCE, Request, ZLIB};

/// `LARP_DSTORAGE_CACHE_CHECK=1`, diagnostics builds: a hit is decoded
/// as well and the two compared.
pub(crate) fn check() -> bool {
    static CHECK: OnceLock<bool> = OnceLock::new();
    cfg!(feature = "diagnostics")
        && *CHECK.get_or_init(|| std::env::var_os("LARP_DSTORAGE_CACHE_CHECK").is_some_and(|v| v == "1"))
}

/// `LARP_DSTORAGE_HIT_DIRECT` (on unless `0`; from DropItLikeItsHot's
/// `DILIH_DSTORAGE_HIT_DIRECT`, 0d6870a78): a hit whose destination is a
/// transient buffer of ours is read straight into it, its CRC checked on
/// the bytes there, instead of into a buffer and copied.
pub(crate) fn direct() -> bool {
    static DIRECT: OnceLock<bool> = OnceLock::new();
    *DIRECT.get_or_init(|| std::env::var_os("LARP_DSTORAGE_HIT_DIRECT").is_none_or(|v| v != "0"))
}

const MAGIC: &[u8; 16] = b"larp dstorage\0\0\0";
/// The layout of the two files (2: written round, the index replayed).
const FORMAT: u32 = 2;
/// Magic and identity.
const HEADER: u64 = 48;
const KEY: usize = 48;
/// Key, data offset, path length, decoded length, decoded CRC, own CRC.
const INDEX_RECORD: usize = KEY + 8 + 4 + 4 + 4 + 4;
const RECORD_MAGIC: u32 = u32::from_le_bytes(*b"LDSR");
/// Magic, path length, key.
const RECORD_HEAD: usize = 4 + 4 + KEY;
/// Decoded bytes waiting for the writer.
const QUEUE_BYTES: u64 = 256 << 20;
/// Payloads up to this size are merged with their record header into one write.
const WRITE_MERGE_MAX: usize = 64 << 10;
/// Target size for grouping adjacent records in the writer's scratch buffer
/// (vodka pull request 2826, adapted: this tree has no upstream `append_batch`,
/// so the writer drains already-queued entries and groups those writes; a
/// single header and merged payload can exceed the target). Data still lands
/// before its index record and entries publish only after both succeed.
const WRITE_GROUP_BYTES: usize = 256 << 10;
/// Entries the grouped writer takes from the queue at once without waiting.
const WRITE_BATCH_MAX: usize = 32;
/// Scratch kept for the next group past this capacity is dropped instead.
const RETAIN_CAP: usize = 1 << 20;
/// DILIH ran 4 GB at ~90 % hits while turning (AO261/AO262); 8 leaves room
/// for more of the map.
const DEFAULT_CAP_GB: u64 = 8;
/// `LARP_STORE_MIN_FREE_GB` (Shiraz 2.6): free space, in GB, the store leaves
/// on its drive. `0` turns the floor off.
const DEFAULT_MIN_FREE_GB: u64 = 50;
const FLOOR_EVERY: Duration = Duration::from_secs(10);
const ROOM_EVERY: Duration = Duration::from_secs(5);

fn min_free_gb(raw: Option<&str>) -> u64 {
    raw.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(DEFAULT_MIN_FREE_GB)
}

/// The floor in force for this run (`LARP_STORE_MIN_FREE_GB`, default 50 GB,
/// `0` off).
fn min_free_bytes() -> u64 {
    static FLOOR: OnceLock<u64> = OnceLock::new();
    *FLOOR.get_or_init(|| min_free_gb(std::env::var("LARP_STORE_MIN_FREE_GB").ok().as_deref()).saturating_mul(1 << 30))
}

/// Whether `free` bytes on the store's drive clears `floor` bytes (`0`: off,
/// unknown free space: keep storing).
fn has_room(free: Option<u64>, floor: u64) -> bool {
    floor == 0 || free.is_none_or(|free| free >= floor)
}

const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_WRITE: u32 = 2;

/// Not opened yet, being read, serving, or failed to open (nothing served
/// or stored).
const OFF: u8 = 0;
const LOADING: u8 = 1;
const READY: u8 = 2;
const FAILED: u8 = 3;
static STATE: AtomicU8 = AtomicU8::new(OFF);
/// Cleared when a write fails: nothing more is stored.
static WRITING: AtomicBool = AtomicBool::new(true);
static PENDING: AtomicU64 = AtomicU64::new(0);

// Counts since the last report (the last two are the store's size).
static HITS: AtomicU64 = AtomicU64::new(0);
static HIT_BYTES: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static BAD: AtomicU64 = AtomicU64::new(0);
static MEMORY: AtomicU64 = AtomicU64::new(0);
static UNREADY: AtomicU64 = AtomicU64::new(0);
static UNKNOWN_FILE: AtomicU64 = AtomicU64::new(0);
static STORED: AtomicU64 = AtomicU64::new(0);
static STORED_BYTES: AtomicU64 = AtomicU64::new(0);
static DUPLICATES: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static OVER_CAP: AtomicU64 = AtomicU64::new(0);
static NO_ROOM: AtomicU64 = AtomicU64::new(0);
static EVICTED: AtomicU64 = AtomicU64::new(0);
static TURNS: AtomicU64 = AtomicU64::new(0);
static CHECKED: AtomicU64 = AtomicU64::new(0);
static DIFFERENT: AtomicU64 = AtomicU64::new(0);
static ENTRIES: AtomicU64 = AtomicU64::new(0);
static DATA_END: AtomicU64 = AtomicU64::new(0);

struct Store {
    data: PathBuf,
    cap: u64,
    /// By the hash of the key: where the entry's data record is.
    index: RwLock<HashMap<u64, Loc>>,
    queue: Mutex<VecDeque<Entry>>,
    wake: Condvar,
}

/// Where an entry's data record is (its key kept for rewriting the index).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Loc {
    key: Key,
    offset: u64,
    path_len: u32,
    len: u32,
    crc: u32,
}

impl Loc {
    fn record_len(&self) -> u64 {
        (RECORD_HEAD + self.path_len as usize + self.len as usize) as u64
    }

    /// The decoded bytes' length.
    pub(crate) fn decoded_len(&self) -> usize {
        self.len as usize
    }

    /// Its index record.
    fn index_record(&self) -> Vec<u8> {
        let mut record = Vec::with_capacity(INDEX_RECORD);
        record.extend_from_slice(&self.key.0);
        record.extend_from_slice(&self.offset.to_le_bytes());
        for word in [self.path_len, self.len, self.crc] {
            record.extend_from_slice(&word.to_le_bytes());
        }
        record.extend_from_slice(&zlib_rs::crc32::crc32(0, &record).to_le_bytes());
        record
    }
}

/// Lets go of the entries whose data records meet `[at, end)` (about to be
/// written over). `by_off` names each record by its start; one there no
/// longer in `map` at that start (dropped as bad, or stored again) goes.
fn evict(map: &mut HashMap<u64, Loc>, by_off: &mut BTreeMap<u64, u64>, at: u64, end: u64) {
    let before = by_off.range(..at).next_back().map(|(&o, &h)| (o, h));
    let inside: Vec<(u64, u64)> = by_off.range(at..end).map(|(&o, &h)| (o, h)).collect();
    for (offset, hash) in before.into_iter().chain(inside) {
        match map.get(&hash).filter(|l| l.offset == offset).map(|l| offset + l.record_len()) {
            Some(reach) if reach > at => {
                map.remove(&hash);
                by_off.remove(&offset);
                EVICTED.fetch_add(1, Relaxed);
            }
            Some(_) => {}
            None => {
                by_off.remove(&offset);
            }
        }
    }
}

struct Entry {
    key: Key,
    path: Box<str>,
    bytes: Kept,
    /// The open that decoded these bytes (0: none/test writer-direct).
    generation: u64,
}

static STORE: OnceLock<Store> = OnceLock::new();

/// Disables further writes and drops any queued entries under `store.queue`'s
/// lock, so no racing producer can push an entry after the queue is cleared.
fn stop_writing_with(store: &Store, writing: &AtomicBool) {
    let mut queue = store.queue.lock().unwrap_or_else(|e| e.into_inner());
    writing.store(false, Relaxed);
    queue.clear();
}

/// Drops every queued entry without disabling writing: the decoded bytes
/// are given back (`Kept` drops `PENDING` as entries fall), the index and
/// the on-disk store are untouched, and later results queue again. Returns
/// the queued bytes shed. The entries fall outside the queue lock.
fn release_queue_with(store: &Store) -> u64 {
    let old = {
        let mut queue = store.queue.lock().unwrap_or_else(|e| e.into_inner());
        let shed: u64 = queue.iter().map(|e| e.bytes.0.len() as u64).sum();
        (shed, std::mem::take(&mut *queue))
    };
    let shed = old.0;
    drop(old.1);
    shed
}

/// Transient pressure release behind `LARP_DSTORAGE_PRESSURE_RETRY`
/// (vodka pull request 2619, adapted: Causeway has no in-memory inflate
/// cache, so the store's pending writer queue is the disposable decoded
/// bytes): shed the queue once and keep writing. Unlike
/// [`stop_writing_with`] this does not touch `WRITING` or the index, so a
/// later result is stored again; an entry the writer already popped is
/// written normally, and a `put` landing after the shed simply stays queued.
/// Drops queued entries from one closed file open (VODKA PR #2967,
/// adapted: this tree has no in-memory inflate cache; the store's pending
/// writer queue is the disposable decoded bytes of a file, as in
/// release_queued). Entries of other opens and the persisted index and
/// data are untouched, surviving order is kept, and the bytes fall outside
/// the queue lock. An entry the writer already popped is written normally.
/// Returns the queued bytes shed.
fn release_generation_with(store: &Store, generation: u64) -> u64 {
    let (shed, retired) = {
        let mut queue = store.queue.lock().unwrap_or_else(|e| e.into_inner());
        let mut kept: VecDeque<Entry> = VecDeque::with_capacity(queue.len());
        let mut retired: Vec<Entry> = Vec::new();
        let mut shed = 0u64;
        for entry in queue.drain(..) {
            if entry.generation == generation {
                shed += entry.bytes.0.len() as u64;
                retired.push(entry);
            } else {
                kept.push_back(entry);
            }
        }
        *queue = kept;
        (shed, retired)
    };
    drop(retired);
    shed
}

/// Sheds one closed file open's queued entries (see Generation in the
/// parent module); a no-op before the store opens or when nothing is queued.
pub(crate) fn release_generation(generation: u64) {
    if generation == 0 {
        return;
    }
    let Some(store) = STORE.get() else { return };
    let shed = release_generation_with(store, generation);
    if shed > 0 {
        tracing::debug!(shed_bytes = shed, "dstorage store: released queued decoded results of a closed file");
    }
}

pub(crate) fn release_queued() {
    let shed = release_queued_bytes();
    if shed > 0 {
        tracing::warn!(shed_bytes = shed, "dstorage store: shed queued decoded results under system-resource pressure");
    }
}

/// [`release_queued`]'s byte count, for the low RAM guard's log.
pub(crate) fn release_queued_bytes() -> u64 {
    let Some(store) = STORE.get() else { return 0 };
    release_queue_with(store)
}

/// Marks the store's startup as failed, disables writes, and drains any
/// entries queued while it was loading, so their decoded buffers are not
/// held for the rest of the process.
fn fail_open_with(store: &Store, state: &AtomicU8, writing: &AtomicBool) {
    state.store(FAILED, Relaxed);
    stop_writing_with(store, writing);
}

/// Enqueues `entry` if writing is still enabled, under `store.queue`'s lock:
/// `false` (and `entry` dropped at once) once writes are stopped.
fn enqueue_entry(store: &Store, writing: &AtomicBool, entry: Entry) -> bool {
    let mut queue = store.queue.lock().unwrap_or_else(|e| e.into_inner());
    if !writing.load(Relaxed) {
        return false;
    }
    queue.push_back(entry);
    drop(queue);
    store.wake.notify_one();
    true
}

/// Keeps decoded results in `dir` (a folder of the cache) across runs. The
/// store is read on a thread of its own; until it is, nothing is served.
pub(crate) fn open(dir: PathBuf) {
    let cap = std::env::var("LARP_DSTORAGE_CACHE_GB")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(DEFAULT_CAP_GB)
        .saturating_mul(1 << 30);
    let store = Store {
        data: dir.join("data.bin"),
        cap,
        index: RwLock::new(HashMap::new()),
        queue: Mutex::new(VecDeque::new()),
        wake: Condvar::new(),
    };
    if STORE.set(store).is_err() {
        return;
    }
    STATE.store(LOADING, Relaxed);
    let started = std::thread::Builder::new()
        .name("dstorage store".into())
        .spawn(move || {
            use windows_sys::Win32::System::Threading::{
                GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
            };
            // SAFETY: this thread's own priority. The workers never wait for
            // a lock it holds long (index writes are single inserts and removes).
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            let Some(store) = STORE.get() else { return };
            match load(store, &dir) {
                Ok(files) => {
                    STATE.store(READY, Relaxed);
                    write(store, files);
                }
                Err(error) => {
                    fail_open_with(store, &STATE, &WRITING);
                    tracing::warn!(dir = %dir.display(), %error, "dstorage store: cannot be opened; nothing is stored or served");
                }
            }
        });
    if started.is_err() {
        if let Some(store) = STORE.get() {
            fail_open_with(store, &STATE, &WRITING);
        } else {
            STATE.store(FAILED, Relaxed);
            WRITING.store(false, Relaxed);
        }
    }
}

/// The store's identity: its format and the decoder (its source and
/// tables), which fix an entry's bytes. A change to what a key means or
/// to the stages before the decoder (`super::unpacked_source`) raises
/// [`FORMAT`].
fn identity() -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(&FORMAT.to_le_bytes());
    for part in larp_formats::bcpack::IDENTITY {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    // the A/B switch changes what the decoder writes for BC7
    hash.update(&[u8::from(larp_formats::bcpack::old_bc7_reading())]);
    *hash.finalize().as_bytes()
}

/// The open data and index files, where the next record goes, and the
/// data records by their start.
struct Files {
    dir: PathBuf,
    data: std::fs::File,
    /// `None` after the index could not be opened again (nothing more is
    /// stored).
    index: Option<std::fs::File>,
    /// Where the next data record goes (the end of the last one written).
    head: u64,
    data_len: u64,
    index_end: u64,
    by_off: BTreeMap<u64, u64>,
    /// The drive's room, as last asked.
    room: Option<(Instant, bool)>,
}

impl Files {
    /// Whether `data.bin`'s drive clears the `LARP_STORE_MIN_FREE_GB` floor
    /// (asked every few seconds).
    fn room(&mut self) -> bool {
        match self.room {
            Some((at, room)) if at.elapsed() < ROOM_EVERY => room,
            _ => {
                let room = has_room(free_bytes(&self.dir), min_free_bytes());
                self.room = Some((Instant::now(), room));
                room
            }
        }
    }
}

fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: a NUL-terminated path and our own out value.
    (unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) } != 0)
        .then_some(free)
}

fn read_all_at(file: &std::fs::File, mut out: &mut [u8], mut at: u64) -> std::io::Result<()> {
    while !out.is_empty() {
        match file.seek_read(out, at)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => {
                out = &mut out[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}

fn write_all_at(file: &std::fs::File, mut bytes: &[u8], mut at: u64) -> std::io::Result<()> {
    while !bytes.is_empty() {
        match file.seek_write(bytes, at)? {
            0 => return Err(std::io::ErrorKind::WriteZero.into()),
            n => {
                bytes = &bytes[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}

fn header() -> [u8; HEADER as usize] {
    let mut header = [0u8; HEADER as usize];
    header[..16].copy_from_slice(MAGIC);
    header[16..].copy_from_slice(&identity());
    header
}

fn open_file(path: &Path) -> std::io::Result<std::fs::File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        // A second process does not write the same store.
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

/// What a store file's header read at startup found. A short file (including
/// a new, empty one) reads as `Foreign`, as a clean mismatch does; any other
/// read error (for example 1450 under pressure) is `Unreadable`.
enum HeaderVerdict {
    Ours,
    Foreign,
    Unreadable(std::io::Error),
}

fn header_verdict(read: std::io::Result<[u8; HEADER as usize]>, expected: &[u8; HEADER as usize]) -> HeaderVerdict {
    match read {
        Ok(found) if found == *expected => HeaderVerdict::Ours,
        Ok(_) => HeaderVerdict::Foreign,
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => HeaderVerdict::Foreign,
        Err(error) => HeaderVerdict::Unreadable(error),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum HeaderAction {
    /// Both headers are ours: open as they stand.
    Open,
    /// Empty both files and write a fresh header (a foreign or new store).
    Empty,
    /// A header could not be read: fail the store open, files intact.
    Fail,
}

fn header_action(data: &HeaderVerdict, index: &HeaderVerdict, guard: bool) -> HeaderAction {
    let unreadable = matches!(data, HeaderVerdict::Unreadable(_)) || matches!(index, HeaderVerdict::Unreadable(_));
    if unreadable {
        // Guard off restores the old behaviour: any unreadable header meant
        // a foreign store, so both files were emptied.
        return if guard { HeaderAction::Fail } else { HeaderAction::Empty };
    }
    if matches!(data, HeaderVerdict::Ours) && matches!(index, HeaderVerdict::Ours) {
        HeaderAction::Open
    } else {
        HeaderAction::Empty
    }
}

/// `LARP_DSTORAGE_PRESSURE_RETRY` also guards this header read (on unless
/// `0` or `off`): under it a transient read error fails the store open
/// instead of truncating both files; off, every unreadable header empties
/// the store as before.
fn header_guard_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_DSTORAGE_PRESSURE_RETRY"))
}

/// `LARP_DSTORAGE_GROUP_WRITES` (vodka pull request 2826, adapted): on unless
/// `0` or `off`; off restores the one-entry-at-a-time writer (`write_one`) exactly.
fn group_writes_enabled(value: Option<&str>) -> bool {
    value.is_none_or(|v| { let v = v.trim(); v != "0" && !v.eq_ignore_ascii_case("off") })
}

fn group_writes_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| group_writes_enabled(std::env::var("LARP_DSTORAGE_GROUP_WRITES").ok().as_deref()))
}

/// The buffered bytes are always the contiguous suffix ending at `end`.
fn flush_data(file: &std::fs::File, buf: &mut Vec<u8>, end: u64) -> std::io::Result<()> {
    if !buf.is_empty() {
        write_all_at(file, buf, end - buf.len() as u64)?;
        buf.clear();
    }
    Ok(())
}

/// Opens the two files (emptied if another identity made them) and reads
/// the index.
fn load(store: &Store, dir: &Path) -> std::io::Result<Files> {
    let (data, index) = (open_file(&dir.join("data.bin"))?, open_file(&dir.join("index.bin"))?);
    let header = header();
    let read_header = |file: &std::fs::File| {
        let mut found = [0u8; HEADER as usize];
        read_all_at(file, &mut found, 0).map(|()| found)
    };
    let data_verdict = header_verdict(read_header(&data), &header);
    let index_verdict = header_verdict(read_header(&index), &header);
    let action = header_action(&data_verdict, &index_verdict, header_guard_on());
    let mut files = Files {
        dir: dir.to_path_buf(),
        data,
        index: None,
        head: HEADER,
        data_len: HEADER,
        index_end: HEADER,
        by_off: BTreeMap::new(),
        room: None,
    };
    if action == HeaderAction::Fail {
        // Files are left intact; the caller fails the store open.
        return Err(match data_verdict {
            HeaderVerdict::Unreadable(error) => error,
            _ => match index_verdict {
                HeaderVerdict::Unreadable(error) => error,
                _ => std::io::Error::other("dstorage store: header unreadable"),
            },
        });
    }
    if action == HeaderAction::Empty {
        let had = files.data.metadata()?.len();
        files.data.set_len(0)?;
        index.set_len(0)?;
        write_all_at(&files.data, &header, 0)?;
        write_all_at(&index, &header, 0)?;
        files.index = Some(index);
        tracing::info!(
            dir = %dir.display(),
            emptied_mb = had >> 20,
            "dstorage store: new (another decoder, format or none before)"
        );
        return Ok(files);
    }
    let data_len = files.data.metadata()?.len();
    let index_len = index.metadata()?.len();
    let whole = (index_len - HEADER) as usize / INDEX_RECORD;
    let mut records = vec![0u8; whole * INDEX_RECORD];
    read_all_at(&index, &mut records, HEADER)?;
    let mut map = HashMap::with_capacity(whole);
    let mut bad = 0u64;
    for record in records.chunks_exact(INDEX_RECORD) {
        let word = |at: usize| u32::from_le_bytes(record[at..at + 4].try_into().unwrap_or_default());
        let own = word(INDEX_RECORD - 4);
        let loc = Loc {
            key: Key(record[..KEY].try_into().unwrap_or([0; KEY])),
            offset: u64::from_le_bytes(record[KEY..KEY + 8].try_into().unwrap_or_default()),
            path_len: word(KEY + 8),
            len: word(KEY + 12),
            crc: word(KEY + 16),
        };
        let end = loc.offset.saturating_add(loc.record_len());
        if zlib_rs::crc32::crc32(0, &record[..INDEX_RECORD - 4]) != own
            || loc.offset < HEADER
            || end > data_len.min(store.cap)
        {
            bad += 1;
            continue;
        }
        // Replayed in order: a record drops those its data was written over,
        // and a later record of a key (stored again after a bad read) wins.
        let hash = loc.key.hash();
        evict(&mut map, &mut files.by_off, loc.offset, end);
        map.insert(hash, loc);
        files.by_off.insert(loc.offset, hash);
        files.head = end;
    }
    EVICTED.store(0, Relaxed);
    files.index_end = HEADER + (whole * INDEX_RECORD) as u64;
    if index_len > files.index_end {
        index.set_len(files.index_end)?;
    }
    // Data past every entry's end is named by none (a run killed while
    // writing, or a smaller cap).
    files.data_len = map.values().map(|l| l.offset + l.record_len()).max().unwrap_or(HEADER);
    if data_len > files.data_len {
        files.data.set_len(files.data_len)?;
    }
    files.index = Some(index);
    ENTRIES.store(map.len() as u64, Relaxed);
    DATA_END.store(files.data_len, Relaxed);
    tracing::info!(
        dir = %dir.display(),
        entries = map.len(),
        mb = files.data_len >> 20,
        cap_gb = store.cap >> 30,
        bad_records = bad,
        torn_index_bytes = index_len - files.index_end,
        unindexed_data_bytes = data_len - files.data_len,
        "dstorage store: read"
    );
    *store.index.write().unwrap_or_else(|e| e.into_inner()) = map;
    Ok(files)
}

/// Writes `index.bin` anew with the entries in `store`'s index: aside to
/// `index.tmp`, then renamed over (the old one stays whole until then).
/// The index is open again afterwards either way (`None`: it could not be).
fn rewrite_index(store: &Store, files: &mut Files) -> std::io::Result<()> {
    let mut bytes = header().to_vec();
    for loc in store.index.read().unwrap_or_else(|e| e.into_inner()).values() {
        bytes.extend_from_slice(&loc.index_record());
    }
    let tmp = files.dir.join("index.tmp");
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        std::io::Write::write_all(&mut f, &bytes)?;
        f.sync_all()
    });
    // Renaming over needs our handle closed (it does not share deletion).
    drop(files.index.take());
    let renamed = written.and_then(|()| std::fs::rename(&tmp, files.dir.join("index.bin")));
    let index = open_file(&files.dir.join("index.bin"))?;
    if renamed.is_ok() {
        files.index_end = bytes.len() as u64;
    }
    files.index = Some(index);
    renamed
}

/// The writer: stores each queued entry. With `LARP_DSTORAGE_GROUP_WRITES` on it
/// takes the entries already queued (without waiting for more, at most
/// `WRITE_BATCH_MAX`) and groups their small records into fewer data writes;
/// off, each entry goes through `write_one` exactly as before.
fn write(store: &Store, mut files: Files) {
    let grouped = group_writes_on();
    let mut scratch: Vec<u8> = Vec::new();
    let floor = min_free_bytes();
    let mut looked_at: Option<Instant> = None;
    loop {
        let mut batch: Vec<Entry> = Vec::new();
        {
            let mut queue = store.queue.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                match queue.pop_front() {
                    Some(entry) => break batch.push(entry),
                    None => queue = store.wake.wait(queue).unwrap_or_else(|e| e.into_inner()),
                }
            }
            if grouped {
                while batch.len() < WRITE_BATCH_MAX {
                    match queue.pop_front() {
                        Some(entry) => batch.push(entry),
                        None => break,
                    }
                }
            }
        }
        // Shiraz 2.6: the store's drive (the cache, usually C:) keeps at least
        // `LARP_STORE_MIN_FREE_GB` free; below it nothing more is stored this
        // run, and what is stored is still served. Looked at every 10 s.
        if floor > 0 && looked_at.is_none_or(|at| at.elapsed() >= FLOOR_EVERY) {
            looked_at = Some(Instant::now());
            let free = free_bytes(&files.dir);
            if !has_room(free, floor) {
                tracing::info!(
                    free_gb = free.unwrap_or(0) >> 30,
                    floor_gb = floor >> 30,
                    data_mb = files.data_len >> 20,
                    "dstorage store: the cache's drive is low on free space; nothing more is stored this run \
                     (what is stored is still used; LARP_STORE_MIN_FREE_GB sets the floor, 0 turns it off)"
                );
                stop_writing_with(store, &WRITING);
                return;
            }
        }
        let result = if grouped {
            write_grouped(store, &mut files, &batch, &mut scratch)
        } else {
            write_one(store, &mut files, &batch[0])
        };
        if let Err(error) = result {
            tracing::warn!(%error, "dstorage store: a write failed; nothing more is stored in this run");
            stop_writing_with(store, &WRITING);
        }
        if scratch.capacity() > RETAIN_CAP {
            scratch = Vec::new();
        }
    }
}

/// Stores one entry not already stored: data record first (at the head, or
/// back at the start past the cap, the entries it overwrites let go before),
/// then its index record, then makes it visible.
fn write_one(store: &Store, files: &mut Files, entry: &Entry) -> std::io::Result<()> {
    let hash = entry.key.hash();
    if store.index.read().unwrap_or_else(|e| e.into_inner()).contains_key(&hash) {
        DUPLICATES.fetch_add(1, Relaxed);
        return Ok(());
    }
    let bytes = &entry.bytes.0;
    let mut loc = Loc {
        key: entry.key,
        offset: 0,
        path_len: entry.path.len() as u32,
        len: bytes.len() as u32,
        crc: zlib_rs::crc32::crc32(0, bytes),
    };
    let len = loc.record_len();
    if HEADER + len > store.cap {
        OVER_CAP.fetch_add(1, Relaxed);
        return Ok(());
    }
    let turn = files.head + len > store.cap;
    loc.offset = if turn { HEADER } else { files.head };
    let end = loc.offset + len;
    if end > files.data_len && !files.room() {
        NO_ROOM.fetch_add(1, Relaxed);
        return Ok(());
    }
    {
        let mut index = store.index.write().unwrap_or_else(|e| e.into_inner());
        evict(&mut index, &mut files.by_off, loc.offset, end);
        ENTRIES.store(index.len() as u64, Relaxed);
    }
    if turn {
        TURNS.fetch_add(1, Relaxed);
        if let Err(error) = rewrite_index(store, files) {
            tracing::debug!(%error, "dstorage store: the index was not written anew; it is replayed whole next start");
        }
    }
    let Some(index_file) = &files.index else {
        return Err(std::io::ErrorKind::NotFound.into());
    };
    let mut head = Vec::with_capacity(RECORD_HEAD + entry.path.len());
    head.extend_from_slice(&RECORD_MAGIC.to_le_bytes());
    head.extend_from_slice(&loc.path_len.to_le_bytes());
    head.extend_from_slice(&entry.key.0);
    head.extend_from_slice(entry.path.as_bytes());
    write_all_at(&files.data, &head, loc.offset)?;
    write_all_at(&files.data, bytes, loc.offset + head.len() as u64)?;
    write_all_at(index_file, &loc.index_record(), files.index_end)?;
    files.head = end;
    files.data_len = files.data_len.max(end);
    files.index_end += INDEX_RECORD as u64;
    files.by_off.insert(loc.offset, hash);
    let entries = {
        let mut index = store.index.write().unwrap_or_else(|e| e.into_inner());
        index.insert(hash, loc);
        index.len()
    };
    STORED.fetch_add(1, Relaxed);
    STORED_BYTES.fetch_add(u64::from(loc.len), Relaxed);
    ENTRIES.store(entries as u64, Relaxed);
    DATA_END.store(files.data_len, Relaxed);
    Ok(())
}

/// Flushes the pending group's buffered data, writes its index records in
/// one write, and only then publishes the entries (data before index, as
/// write_one does per entry). head and data_len are the virtual ends the
/// group occupies: buffered records end at head in scratch.
#[allow(clippy::too_many_arguments)]
fn publish_group(
    store: &Store,
    files: &mut Files,
    pending: &mut Vec<Loc>,
    index_buf: &mut Vec<u8>,
    scratch: &mut Vec<u8>,
    head: u64,
    data_len: u64,
) -> std::io::Result<()> {
    flush_data(&files.data, scratch, head)?;
    let count = pending.len() as u64;
    if count > 0 {
        let Some(index_file) = &files.index else {
            return Err(std::io::ErrorKind::NotFound.into());
        };
        write_all_at(index_file, index_buf, files.index_end)?;
        files.index_end += INDEX_RECORD as u64 * count;
    }
    files.head = head;
    files.data_len = data_len;
    let mut stored_bytes = 0u64;
    let entries = {
        let mut index = store.index.write().unwrap_or_else(|e| e.into_inner());
        for loc in pending.drain(..) {
            stored_bytes += u64::from(loc.len);
            files.by_off.insert(loc.offset, loc.key.hash());
            index.insert(loc.key.hash(), loc);
        }
        index.len()
    };
    index_buf.clear();
    if count > 0 {
        STORED.fetch_add(count, Relaxed);
        STORED_BYTES.fetch_add(stored_bytes, Relaxed);
    }
    ENTRIES.store(entries as u64, Relaxed);
    DATA_END.store(files.data_len, Relaxed);
    Ok(())
}

/// Stores a batch the way write_one stores entries one by one, but groups
/// adjacent small records in scratch (at most a WRITE_GROUP_BYTES target)
/// and writes the group's index records once. A payload over
/// WRITE_MERGE_MAX flushes through its header and writes directly. A turn
/// past the cap first publishes the pending group, then evicts and rewrites
/// the index, exactly as the sequential writer reaches that entry. On any
/// write error nothing from the unpublished group is published.
fn write_grouped(
    store: &Store,
    files: &mut Files,
    batch: &[Entry],
    scratch: &mut Vec<u8>,
) -> std::io::Result<()> {
    scratch.clear();
    let mut pending: Vec<Loc> = Vec::with_capacity(batch.len());
    let mut index_buf: Vec<u8> = Vec::with_capacity(batch.len() * INDEX_RECORD);
    let mut head = files.head;
    let mut data_len = files.data_len;
    for entry in batch {
        let hash = entry.key.hash();
        let dup = store.index.read().unwrap_or_else(|e| e.into_inner()).contains_key(&hash)
            || pending.iter().any(|l| l.key.hash() == hash);
        if dup {
            DUPLICATES.fetch_add(1, Relaxed);
            continue;
        }
        let bytes = &entry.bytes.0;
        let mut loc = Loc {
            key: entry.key,
            offset: 0,
            path_len: entry.path.len() as u32,
            len: bytes.len() as u32,
            crc: zlib_rs::crc32::crc32(0, bytes),
        };
        let len = loc.record_len();
        if HEADER + len > store.cap {
            OVER_CAP.fetch_add(1, Relaxed);
            continue;
        }
        let turn = head + len > store.cap;
        loc.offset = if turn { HEADER } else { head };
        let end = loc.offset + len;
        if end > data_len && !files.room() {
            NO_ROOM.fetch_add(1, Relaxed);
            continue;
        }
        if turn && !pending.is_empty() {
            publish_group(store, files, &mut pending, &mut index_buf, scratch, head, data_len)?;
        }
        {
            let mut index = store.index.write().unwrap_or_else(|e| e.into_inner());
            evict(&mut index, &mut files.by_off, loc.offset, end);
            ENTRIES.store(index.len() as u64, Relaxed);
        }
        if turn {
            TURNS.fetch_add(1, Relaxed);
            if let Err(error) = rewrite_index(store, files) {
                tracing::debug!(%error, "dstorage store: the index was not written anew; it is replayed whole next start");
            }
            // rewrite_index may have moved index_end; our buffered index_buf is empty here.
            debug_assert!(index_buf.is_empty());
        }
        let head_len = RECORD_HEAD + entry.path.len();
        let merge = bytes.len() <= WRITE_MERGE_MAX;
        if merge {
            let buffered = head_len + bytes.len();
            if scratch.len() + buffered > WRITE_GROUP_BYTES {
                flush_data(&files.data, scratch, loc.offset)?;
            }
            scratch.reserve(buffered);
            scratch.extend_from_slice(&RECORD_MAGIC.to_le_bytes());
            scratch.extend_from_slice(&loc.path_len.to_le_bytes());
            scratch.extend_from_slice(&entry.key.0);
            scratch.extend_from_slice(entry.path.as_bytes());
            scratch.extend_from_slice(bytes);
        } else {
            if scratch.len() + head_len > WRITE_GROUP_BYTES {
                flush_data(&files.data, scratch, loc.offset)?;
            }
            scratch.reserve(head_len);
            scratch.extend_from_slice(&RECORD_MAGIC.to_le_bytes());
            scratch.extend_from_slice(&loc.path_len.to_le_bytes());
            scratch.extend_from_slice(&entry.key.0);
            scratch.extend_from_slice(entry.path.as_bytes());
            let payload_at = loc.offset + head_len as u64;
            flush_data(&files.data, scratch, payload_at)?;
            write_all_at(&files.data, bytes, payload_at)?;
        }
        index_buf.extend_from_slice(&loc.index_record());
        pending.push(loc);
        head = end;
        data_len = data_len.max(end);
    }
    publish_group(store, files, &mut pending, &mut index_buf, scratch, head, data_len)
}

/// A file the title opened, as the store tells it apart: its path as the
/// title gave it (lower case), its size and its modification time.
pub(crate) struct FileId {
    path: Box<str>,
    path_hash: u64,
    size: u64,
    time: u64,
}

impl FileId {
    /// The file's size when it was opened.
    pub(super) fn size(&self) -> u64 {
        self.size
    }

    /// The file's base name for retry diagnostics.
    pub(super) fn basename(&self) -> Option<&str> {
        self.path.rsplit(['/', '\\']).next().filter(|s| !s.is_empty())
    }

    pub(crate) fn of(path: &str, file: &std::fs::File) -> Option<FileId> {
        let meta = file.metadata().ok()?;
        let path: Box<str> = path.to_lowercase().into();
        Some(FileId {
            path_hash: fnv(path.as_bytes()),
            path,
            size: meta.file_size(),
            time: meta.last_write_time(),
        })
    }
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// What decides a request's decoded bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Key([u8; KEY]);

impl Key {
    pub(crate) fn of(file: &FileId, request: &Request) -> Key {
        let mut key = [0u8; KEY];
        let decoding = request.options & (ZLIB | BCPACK);
        let intermediate = if decoding & ZLIB != 0 { request.intermediate_size } else { 0 };
        let words = [file.path_hash, file.size, file.time, request.offset];
        for (i, w) in words.iter().enumerate() {
            key[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
        }
        let small = [request.source_size, intermediate, request.destination_size, decoding as u32];
        for (i, w) in small.iter().enumerate() {
            key[32 + i * 4..36 + i * 4].copy_from_slice(&w.to_le_bytes());
        }
        Key(key)
    }

    fn hash(&self) -> u64 {
        fnv(&self.0)
    }

    #[cfg(test)]
    pub(crate) fn for_test(bytes: [u8; KEY]) -> Key {
        Key(bytes)
    }
}

/// A request the store could serve or keep.
pub(crate) struct Wanted<'a> {
    key: Key,
    file: &'a FileId,
    generation: u64,
}

/// The store's interest in a request: a BCPack request (with or without
/// zlib) from a file the store can tell apart, while the store is open.
/// zlib alone is not stored: its inflate is a small part of the requests'
/// time, and a hit would read more bytes than the source it saves.
pub(crate) fn wanted<'a>(request: &Request, file: Option<&'a FileId>, generation: u64) -> Option<Wanted<'a>> {
    if request.options & BCPACK == 0 {
        return None;
    }
    match STATE.load(Relaxed) {
        LOADING | READY => {}
        _ => return None,
    }
    if request.options & MEMORY_SOURCE != 0 {
        MEMORY.fetch_add(1, Relaxed);
        return None;
    }
    let Some(file) = file else {
        UNKNOWN_FILE.fetch_add(1, Relaxed);
        return None;
    };
    Some(Wanted {
        key: Key::of(file, request),
        file,
        generation,
    })
}

/// A stored result read back: the data record, the decoded bytes at its end.
pub(crate) struct Stored {
    record: Vec<u8>,
    start: usize,
}

impl Stored {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.record[self.start..]
    }
}

/// Why a stored result was not served: this thread has no handle on the
/// data file, or the record did not check (dropped from the index).
enum Unread {
    NoReader,
    Bad,
}

/// Decoded bytes held for the writer; their room in its queue is given
/// back when they are dropped.
pub(crate) struct Kept(Vec<u8>);

impl Drop for Kept {
    fn drop(&mut self) {
        PENDING.fetch_sub(self.0.len() as u64, Relaxed);
    }
}

impl Wanted<'_> {
    /// Whether the store may hold this request's result (it is open and the index has it, or is
    /// being written to). Only asks: nothing is counted.
    pub(super) fn may_be_cached(&self) -> bool {
        STORE.get().is_some_and(|store| {
            store
                .index
                .try_read()
                .map_or(true, |index| index.contains_key(&self.key.hash()))
        })
    }

    /// Where the stored result is, if there is one (a miss costs no read).
    pub(crate) fn find(&self) -> Option<Loc> {
        if STATE.load(Relaxed) != READY {
            UNREADY.fetch_add(1, Relaxed);
            return None;
        }
        let store = STORE.get()?;
        let found = store.index.read().unwrap_or_else(|e| e.into_inner()).get(&self.key.hash()).copied();
        if found.is_none() {
            MISSES.fetch_add(1, Relaxed);
        }
        found
    }

    /// The result at `loc` (from [`Self::find`]), checked.
    pub(crate) fn fetch(&self, loc: Loc) -> Option<Stored> {
        let store = STORE.get()?;
        self.counted(store, loc, self.read(store, loc))
    }

    /// The result at `loc` read straight into `out` (at least its length),
    /// its CRC checked there: its length. A bad one wrote only within its
    /// length, which a decode then writes whole.
    pub(crate) fn fetch_into(&self, loc: Loc, out: &mut [u8]) -> Option<usize> {
        let store = STORE.get()?;
        self.counted(store, loc, self.read_into(store, loc, out))
    }

    fn counted<T>(&self, store: &Store, loc: Loc, read: Result<T, Unread>) -> Option<T> {
        match read {
            Ok(t) => {
                HITS.fetch_add(1, Relaxed);
                HIT_BYTES.fetch_add(u64::from(loc.len), Relaxed);
                Some(t)
            }
            Err(Unread::NoReader) => {
                UNREADY.fetch_add(1, Relaxed);
                None
            }
            Err(Unread::Bad) => {
                BAD.fetch_add(1, Relaxed);
                let hash = self.key.hash();
                let mut index = store.index.write().unwrap_or_else(|e| e.into_inner());
                if index.get(&hash) == Some(&loc) {
                    index.remove(&hash);
                }
                None
            }
        }
    }

    /// `f` on this thread's own handle on the data file (`None`: none).
    fn with_reader<T>(store: &Store, f: impl FnOnce(&std::fs::File) -> T) -> Option<T> {
        thread_local! {
            static READER: std::cell::RefCell<Option<(PathBuf, std::fs::File)>> = const { std::cell::RefCell::new(None) };
        }
        READER.with_borrow_mut(|reader| {
            if reader.as_ref().is_none_or(|(path, _)| *path != store.data) {
                *reader = OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                    .open(&store.data)
                    .ok()
                    .map(|file| (store.data.clone(), file));
            }
            reader.as_ref().map(|(_, file)| f(file))
        })
    }

    /// Whether a record's head (magic, path length, key, path) is this
    /// request's.
    fn head_is_mine(&self, head: &[u8], loc: Loc) -> bool {
        head.len() == RECORD_HEAD + loc.path_len as usize
            && head[..4] == RECORD_MAGIC.to_le_bytes()
            && head[4..8] == loc.path_len.to_le_bytes()
            && head[8..RECORD_HEAD] == self.key.0
            && head[RECORD_HEAD..] == *self.file.path.as_bytes()
    }

    /// Reads and checks the record at `loc`.
    fn read(&self, store: &Store, loc: Loc) -> Result<Stored, Unread> {
        let mut record = vec![0u8; loc.record_len() as usize];
        let read = Self::with_reader(store, |f| read_all_at(f, &mut record, loc.offset).is_ok()).ok_or(Unread::NoReader)?;
        let start = RECORD_HEAD + loc.path_len as usize;
        let ok = read && self.head_is_mine(&record[..start], loc) && zlib_rs::crc32::crc32(0, &record[start..]) == loc.crc;
        if ok { Ok(Stored { record, start }) } else { Err(Unread::Bad) }
    }

    /// Reads the record at `loc`, its decoded bytes into `out`, and checks it.
    fn read_into(&self, store: &Store, loc: Loc, out: &mut [u8]) -> Result<usize, Unread> {
        let n = loc.len as usize;
        let out = out.get_mut(..n).ok_or(Unread::NoReader)?;
        let mut head = vec![0u8; RECORD_HEAD + loc.path_len as usize];
        let body = loc.offset + head.len() as u64;
        let read = Self::with_reader(store, |f| {
            read_all_at(f, &mut head, loc.offset).is_ok() && read_all_at(f, out, body).is_ok()
        })
        .ok_or(Unread::NoReader)?;
        let ok = read && self.head_is_mine(&head, loc) && zlib_rs::crc32::crc32(0, out) == loc.crc;
        if ok { Ok(n) } else { Err(Unread::Bad) }
    }

    /// A copy of `bytes` for the writer, if its queue has room for them.
    pub(crate) fn keep(&self, bytes: &[u8]) -> Option<Kept> {
        if !WRITING.load(Relaxed) || STATE.load(Relaxed) == FAILED {
            return None;
        }
        let n = bytes.len() as u64;
        if PENDING.fetch_add(n, Relaxed) + n > QUEUE_BYTES {
            PENDING.fetch_sub(n, Relaxed);
            DROPPED.fetch_add(1, Relaxed);
            return None;
        }
        Some(Kept(bytes.to_vec()))
    }

    /// Hands a request's decoded bytes (its decode and destination done) to
    /// the writer.
    pub(crate) fn put(self, bytes: Kept) {
        let Some(store) = STORE.get() else { return };
        let entry = Entry {
            key: self.key,
            path: self.file.path.clone(),
            bytes,
            generation: self.generation,
        };
        // A worker that passed `keep` before the open failed must not leave
        // its entry behind.
        let _ = enqueue_entry(store, &WRITING, entry);
    }

    /// The check's result: the stored bytes against a decode of the same
    /// request (`None`: the decode failed). The first mismatches are said.
    pub(crate) fn checked(&self, request: &Request, stored: &[u8], decoded: Option<&[u8]>) {
        CHECKED.fetch_add(1, Relaxed);
        if decoded == Some(stored) {
            return;
        }
        let n = DIFFERENT.fetch_add(1, Relaxed) + 1;
        if n <= 8 || n.is_power_of_two() {
            let first = decoded.map(|d| d.iter().zip(stored).position(|(a, b)| a != b));
            tracing::warn!(
                mismatches = n,
                path = &*self.file.path,
                offset = request.offset,
                source_size = request.source_size,
                destination_size = request.destination_size,
                options = format_args!("{:#x}", request.options),
                stored = stored.len(),
                decoded = ?decoded.map(<[u8]>::len),
                first_difference = ?first,
                "dstorage store: a stored result differs from its decode"
            );
        }
    }
}

/// The store's line of the diagnostics report.
#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    let take = |a: &AtomicU64| a.swap(0, Relaxed);
    let state = match STATE.load(Relaxed) {
        OFF => "off",
        LOADING => "being read",
        READY if !WRITING.load(Relaxed) => "on, not writing",
        READY => "on",
        _ => "failed",
    };
    let mb = |b: u64| b as f64 / 1e6;
    tracing::debug!(
        "dstorage store ({state}): BCPack requests served {} ({:.1} MB), not found {}, bad entries {}, \
         not looked up: memory source {}, store not read yet {}, file not known {}; stored {} ({:.1} MB), \
         already stored {}, not stored: writer's queue full {}, larger than the store {}, drive under 20 GB \
         free {}; written over {} (turns to the start {}); in the store {} entries, {:.2} GB of data; checked {}, \
         different {}",
        take(&HITS),
        mb(take(&HIT_BYTES)),
        take(&MISSES),
        take(&BAD),
        take(&MEMORY),
        take(&UNREADY),
        take(&UNKNOWN_FILE),
        take(&STORED),
        mb(take(&STORED_BYTES)),
        take(&DUPLICATES),
        take(&DROPPED),
        take(&OVER_CAP),
        take(&NO_ROOM),
        take(&EVICTED),
        take(&TURNS),
        ENTRIES.load(Relaxed),
        DATA_END.load(Relaxed) as f64 / 1e9,
        take(&CHECKED),
        take(&DIFFERENT),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_in(dir: &Path, cap: u64) -> Store {
        Store {
            data: dir.join("data.bin"),
            cap,
            index: RwLock::new(HashMap::new()),
            queue: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
        }
    }

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("larp-store-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file() -> FileId {
        let path: Box<str> = "x:\\pack\\one.rpf".into();
        FileId { path_hash: fnv(path.as_bytes()), path, size: 1 << 20, time: 7 }
    }

    fn request(offset: u64, size: u32) -> Request {
        Request {
            options: ZLIB | (7 << 1),
            destination: std::ptr::null_mut(),
            _page_offset: 0,
            destination_size: size,
            source: std::ptr::null(),
            offset,
            source_size: 100,
            intermediate_size: 200,
            tag: 0,
            name: std::ptr::null(),
        }
    }

    fn bytes(seed: u64, n: usize) -> Vec<u8> {
        (0..n).map(|i| (i as u64).wrapping_mul(seed | 1).wrapping_add(seed >> 3) as u8).collect()
    }

    fn put(store: &Store, files: &mut Files, file: &FileId, offset: u64, data: &[u8]) {
        PENDING.fetch_add(data.len() as u64, Relaxed);
        let entry = Entry {
            key: Key::of(file, &request(offset, data.len() as u32)),
            path: file.path.clone(),
            bytes: Kept(data.to_vec()),
            generation: 0,
        };
        write_one(store, files, &entry).unwrap();
    }

    /// The stored bytes of the request at `offset` (by both reads).
    fn get(store: &Store, file: &FileId, offset: u64, n: u32) -> Option<Vec<u8>> {
        let wanted = Wanted { key: Key::of(file, &request(offset, n)), file, generation: 0 };
        let loc = store.index.read().unwrap().get(&wanted.key.hash()).copied()?;
        let copied = wanted.read(store, loc).ok().map(|s| s.bytes().to_vec());
        let mut direct = vec![0xee; loc.decoded_len() + 3];
        let into = wanted.read_into(store, loc, &mut direct).ok().map(|n| direct[..n].to_vec());
        assert_eq!(copied, into, "the direct read gives the copy's bytes");
        assert!(direct[loc.decoded_len()..].iter().all(|&b| b == 0xee), "nothing past the entry");
        copied
    }

    fn reopen(dir: &Path, cap: u64) -> (Store, Files) {
        let store = store_in(dir, cap);
        let mut files = load(&store, dir).unwrap();
        // tests must not depend on the host's free disk space: the real
        // LARP_STORE_MIN_FREE_GB floor is for the player's cache, and this rig can be below it
        files.room = Some((Instant::now(), true));
        (store, files)
    }

    #[test]
    fn results_come_back_across_runs_and_damage_is_a_miss() {
        let dir = dir("round");
        let f = file();
        let (a, b) = (bytes(3, 3000), bytes(5, 2000));
        {
            let (store, mut files) = reopen(&dir, 1 << 20);
            put(&store, &mut files, &f, 0, &a);
            put(&store, &mut files, &f, 4096, &b);
            assert_eq!(get(&store, &f, 0, 3000), Some(a.clone()));
            assert_eq!(get(&store, &f, 4096, 2000), Some(b.clone()));
            assert_eq!(get(&store, &f, 8192, 2000), None, "never stored");
        }
        let (store, files) = reopen(&dir, 1 << 20);
        assert_eq!(store.index.read().unwrap().len(), 2);
        assert_eq!(get(&store, &f, 0, 3000), Some(a.clone()));
        // Another file identity (the game updated): nothing old is found.
        let newer = FileId { time: 8, ..file() };
        assert_eq!(get(&store, &newer, 0, 3000), None);
        // A changed byte of the data: the record fails its CRC.
        let at = store.index.read().unwrap().values().find(|l| l.len == 2000).unwrap().offset;
        write_all_at(&files.data, &[0xff], at + RECORD_HEAD as u64 + f.path.len() as u64 + 10).unwrap();
        assert_eq!(get(&store, &f, 4096, 2000), None);
        drop((store, files));
        // A damaged index record is left out, a torn one at the end cut off.
        let index = std::fs::OpenOptions::new().write(true).open(dir.join("index.bin")).unwrap();
        write_all_at(&index, &[0x55], HEADER + 3).unwrap();
        write_all_at(&index, &[1, 2, 3], HEADER + 2 * INDEX_RECORD as u64).unwrap();
        drop(index);
        let (store, files) = reopen(&dir, 1 << 20);
        assert_eq!(store.index.read().unwrap().len(), 1);
        assert_eq!(files.index_end, HEADER + 2 * INDEX_RECORD as u64);
        assert_eq!(get(&store, &f, 0, 3000), None, "its record was the damaged one");
        drop((store, files));
        // Another identity (a junk header): emptied, and works.
        std::fs::write(dir.join("index.bin"), b"junk").unwrap();
        let (store, mut files) = reopen(&dir, 1 << 20);
        assert!(store.index.read().unwrap().is_empty());
        put(&store, &mut files, &f, 0, &a);
        assert_eq!(get(&store, &f, 0, 3000), Some(a));
        drop((store, files));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writing_round_lets_go_of_what_it_overwrites() {
        let dir = dir("round-cap");
        let f = file();
        let n = 1000usize;
        let record = (RECORD_HEAD + f.path.len() + n) as u64;
        // Room for three records.
        let cap = HEADER + 3 * record + 10;
        let data: Vec<Vec<u8>> = (0..6).map(|i| bytes(i + 11, n)).collect();
        {
            let (store, mut files) = reopen(&dir, cap);
            for (i, d) in data.iter().enumerate().take(4) {
                put(&store, &mut files, &f, i as u64 * 4096, d);
            }
            // The fourth went to the start, over the first.
            assert_eq!(files.head, HEADER + record);
            assert_eq!(get(&store, &f, 0, n as u32), None);
            for i in 1..4 {
                assert_eq!(get(&store, &f, i * 4096, n as u32).as_ref(), Some(&data[i as usize]));
            }
            assert!(files.data_len <= cap);
            // The index was written anew at the turn: three entries' records then the fourth's.
            assert_eq!(files.index_end, HEADER + 3 * INDEX_RECORD as u64);
        }
        // Replayed: the same three, writing goes on after the fourth.
        let (store, mut files) = reopen(&dir, cap);
        assert_eq!(store.index.read().unwrap().len(), 3);
        assert_eq!(files.head, HEADER + record);
        put(&store, &mut files, &f, 4 * 4096, &data[4]);
        assert_eq!(get(&store, &f, 4096, n as u32), None, "the second went next");
        assert_eq!(get(&store, &f, 4 * 4096, n as u32).as_ref(), Some(&data[4]));
        drop((store, files));
        // A smaller cap: what lies past it goes.
        let (store, files) = reopen(&dir, HEADER + 2 * record + 10);
        assert_eq!(store.index.read().unwrap().len(), 2);
        assert!(files.data_len <= HEADER + 2 * record);
        drop((store, files));
        // Larger than the whole store: not stored.
        let (store, mut files) = reopen(&dir, HEADER + record - 1);
        put(&store, &mut files, &f, 9 * 4096, &data[5]);
        assert_eq!(get(&store, &f, 9 * 4096, n as u32), None);
        drop((store, files));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn evicting_takes_the_overlapping_and_the_stale() {
        let loc = |offset: u64, len: u32| Loc { key: Key([offset as u8; KEY]), offset, path_len: 0, len, crc: 0 };
        let mut map = HashMap::new();
        let mut by_off = BTreeMap::new();
        // Records [100, 156+40), [200, 256+40), [300, 356+40); and a stale one at 500.
        for (h, at) in [(1u64, 100u64), (2, 200), (3, 300)] {
            map.insert(h, loc(at, 40));
            by_off.insert(at, h);
        }
        by_off.insert(500, 9);
        // [150, 210): the first reaches into it, the second starts inside; the third stays.
        evict(&mut map, &mut by_off, 150, 210);
        assert_eq!(map.keys().copied().collect::<Vec<_>>(), [3]);
        evict(&mut map, &mut by_off, 450, 600);
        assert!(!by_off.contains_key(&500) && map.contains_key(&3));
        // Ending where the third starts leaves it.
        evict(&mut map, &mut by_off, 0, 300);
        assert!(map.contains_key(&3));
    }

    /// An entry queued under the writer's own accounting (`keep` counts its
    /// bytes, and its fall gives them back).
    fn queued(file: &FileId, offset: u64, data: Vec<u8>) -> Entry {
        PENDING.fetch_add(data.len() as u64, Relaxed);
        Entry {
            key: Key::of(file, &request(offset, data.len() as u32)),
            path: file.path.clone(),
            bytes: Kept(data),
            generation: 0,
        }
    }

    #[test]
    fn closing_one_open_sheds_only_its_queued_entries() {
        let dir = dir("close-release");
        let store = store_in(&dir, 64 << 20);
        let f = file();
        let mut a = queued(&f, 0, vec![1; 8]);
        a.generation = 7;
        let b = queued(&f, 8, vec![2; 4]);
        let mut c = queued(&f, 16, vec![3; 6]);
        c.generation = 7;
        let mut d = queued(&f, 24, vec![4; 2]);
        d.generation = 9;
        {
            let mut queue = store.queue.lock().unwrap();
            queue.extend([a, b, c, d]);
        }
        assert_eq!(release_generation_with(&store, 7), 14);
        let generations: Vec<u64> = store.queue.lock().unwrap().iter().map(|e| e.generation).collect();
        assert_eq!(generations, [0, 9], "other opens keep their order");
        assert_eq!(release_generation_with(&store, 7), 0, "nothing left to shed");
    }

    #[test]
    fn a_failed_open_drains_queued_entries_and_rejects_late_puts() {
        let dir = dir("failed-open");
        let store = store_in(&dir, 64 << 20);
        let state = AtomicU8::new(LOADING);
        let writing = AtomicBool::new(true);
        let f = file();

        for i in 0..3u64 {
            let entry = queued(&f, i * 0x1000, bytes(i + 1, 4096));
            assert!(enqueue_entry(&store, &writing, entry));
        }
        assert_eq!(store.queue.lock().unwrap().len(), 3);

        fail_open_with(&store, &state, &writing);
        assert_eq!(state.load(Relaxed), FAILED);
        assert!(!writing.load(Relaxed));
        assert!(store.queue.lock().unwrap().is_empty());

        // A worker that already passed `keep` before the open failed must not
        // leave an orphaned entry behind in `store.queue`.
        let late = queued(&f, 0x9000, bytes(9, 8192));
        assert!(!enqueue_entry(&store, &writing, late));
        assert!(store.queue.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn releasing_the_queue_sheds_its_bytes_and_keeps_writing() {
        let dir = dir("release-queued");
        let store = store_in(&dir, 64 << 20);
        let writing = AtomicBool::new(true);
        let f = file();
        let before = PENDING.load(Relaxed);
        assert!(enqueue_entry(&store, &writing, queued(&f, 0, bytes(1, 4096))));
        assert!(enqueue_entry(&store, &writing, queued(&f, 0x1000, bytes(2, 8192))));
        assert_eq!(store.queue.lock().unwrap().len(), 2);

        assert_eq!(release_queue_with(&store), 4096 + 8192, "the shed queued bytes");
        assert!(store.queue.lock().unwrap().is_empty());
        // Other tests' entries may pass through `PENDING` concurrently; ours
        // are gone once it settles back to no more than it was before them.
        let deadline = Instant::now() + Duration::from_secs(5);
        while PENDING.load(Relaxed) > before && Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert!(PENDING.load(Relaxed) <= before, "the shed bytes were given back");
        assert!(writing.load(Relaxed), "a shed does not stop writing, unlike fail_open_with");

        // A result decoded after the shed queues (and sheds) again.
        assert!(enqueue_entry(&store, &writing, queued(&f, 0x9000, bytes(9, 512))));
        assert_eq!(release_queue_with(&store), 512);
        assert!(store.queue.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_header_read_error_fails_open_instead_of_emptying_the_store() {
        let expected = [7u8; HEADER as usize];
        assert!(matches!(header_verdict(Ok(expected), &expected), HeaderVerdict::Ours));
        assert!(matches!(
            header_verdict(Ok([0u8; HEADER as usize]), &expected),
            HeaderVerdict::Foreign
        ));
        // A short file (new or torn) is foreign: emptied as before.
        let short = std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "short");
        assert!(matches!(header_verdict(Err(short), &expected), HeaderVerdict::Foreign));
        // Any other read error is unreadable: under the guard the store fails
        // open with both files intact; with the guard off it empties as before.
        let unreadable = || HeaderVerdict::Unreadable(std::io::Error::from_raw_os_error(1450));
        assert_eq!(header_action(&unreadable(), &HeaderVerdict::Ours, true), HeaderAction::Fail);
        assert_eq!(header_action(&HeaderVerdict::Ours, &unreadable(), true), HeaderAction::Fail);
        assert_eq!(header_action(&unreadable(), &HeaderVerdict::Ours, false), HeaderAction::Empty);
        assert_eq!(
            header_action(&HeaderVerdict::Ours, &HeaderVerdict::Ours, true),
            HeaderAction::Open
        );
        assert_eq!(
            header_action(&HeaderVerdict::Foreign, &HeaderVerdict::Ours, true),
            HeaderAction::Empty
        );
    }

    #[test]
    fn concurrent_enqueue_and_fail_open_never_leaves_orphaned_entries() {
        let dir = dir("failed-open-race");
        let store = store_in(&dir, 64 << 20);
        let (state, writing) = (AtomicU8::new(LOADING), AtomicBool::new(true));
        let f = file();

        std::thread::scope(|s| {
            for t in 0..4u64 {
                let (store, writing, f) = (&store, &writing, &f);
                s.spawn(move || {
                    for i in 0..64u64 {
                        let entry = queued(f, (t << 16) + i, bytes(t + 1, 512));
                        let _ = enqueue_entry(store, writing, entry);
                    }
                });
            }
            s.spawn(|| {
                std::thread::yield_now();
                fail_open_with(&store, &state, &writing);
            });
        });

        assert_eq!(state.load(Relaxed), FAILED);
        assert!(!writing.load(Relaxed));
        assert!(store.queue.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn store_floor_defaults_to_50_gb_and_0_turns_it_off() {
        assert_eq!(min_free_gb(None), 50);
        assert_eq!(min_free_gb(Some(" 20 ")), 20);
        assert_eq!(min_free_gb(Some("0")), 0);
        assert_eq!(min_free_gb(Some("x")), 50);
        let floor = 50 << 30;
        assert!(!has_room(Some(49 << 30), floor));
        assert!(has_room(Some(50 << 30), floor));
        assert!(has_room(None, floor));
        assert!(has_room(Some(0), 0), "0 turns the floor off");
    }

    #[test]
    fn group_writes_switch_parses_like_switch_on() {
        assert!(group_writes_enabled(None));
        assert!(group_writes_enabled(Some("1")));
        assert!(group_writes_enabled(Some("yes")));
        assert!(!group_writes_enabled(Some("0")));
        assert!(!group_writes_enabled(Some(" off ")));
        assert!(!group_writes_enabled(Some("OFF")));
    }

    #[test]
    fn grouped_records_match_single_writes_across_flushes() {
        let grouped_dir = dir("grouped");
        let single_dir = dir("grouped-single");
        let f = file();
        let small = WRITE_MERGE_MAX;
        let sizes = [small, small, small, small, small + 1, 17, 99];
        let datas: Vec<Vec<u8>> = sizes.iter().enumerate().map(|(i, &n)| bytes(i as u64 + 1, n)).collect();
        let (store, mut files) = reopen(&grouped_dir, 64 << 20);
        let batch: Vec<Entry> = datas.iter().enumerate().map(|(i, d)| queued(&f, i as u64, d.clone())).collect();
        write_grouped(&store, &mut files, &batch, &mut Vec::new()).unwrap();
        let (single, mut single_files) = reopen(&single_dir, 64 << 20);
        for (i, d) in datas.iter().enumerate() {
            put(&single, &mut single_files, &f, i as u64, d);
        }
        drop(files);
        drop(single_files);
        for name in ["data.bin", "index.bin"] {
            let grouped = std::fs::read(grouped_dir.join(name)).unwrap();
            let individual = std::fs::read(single_dir.join(name)).unwrap();
            assert!(grouped == individual, "{name} differs");
        }
        let (reopened, _files) = reopen(&grouped_dir, 64 << 20);
        for (i, d) in datas.iter().enumerate() {
            assert_eq!(get(&reopened, &f, i as u64, d.len() as u32).as_deref(), Some(&d[..]));
        }
    }

    #[test]
    fn grouped_turn_publishes_earlier_entries_and_stores_the_rest() {
        let turn_dir = dir("grouped-turn");
        let f = file();
        let record = (RECORD_HEAD + f.path.len() + 1000) as u64;
        let cap = HEADER + 3 * record + 10;
        let datas: Vec<Vec<u8>> = (0..6u64).map(|i| bytes(i + 1, 1000)).collect();
        let (store, mut files) = reopen(&turn_dir, cap);
        let batch: Vec<Entry> = datas.iter().enumerate().map(|(i, d)| queued(&f, i as u64, d.clone())).collect();
        write_grouped(&store, &mut files, &batch, &mut Vec::new()).unwrap();
        // The wrap overwrites the first three records: only the last three survive,
        // exactly as the sequential writer leaves them (evict at the turn).
        for (i, d) in datas.iter().enumerate() {
            let got = get(&store, &f, i as u64, d.len() as u32);
            if i >= 3 {
                assert_eq!(got.as_deref(), Some(&d[..]));
            } else {
                assert!(got.is_none(), "entry {i} was overwritten by the turn");
            }
        }
        drop(files);
        let (reopened, _files) = reopen(&turn_dir, cap);
        for (i, d) in datas.iter().enumerate().skip(3) {
            assert_eq!(get(&reopened, &f, i as u64, d.len() as u32).as_deref(), Some(&d[..]));
        }
    }

    #[test]
    fn failed_group_write_publishes_nothing() {
        let err_dir = dir("group-error");
        let f = file();
        let (store, mut files) = reopen(&err_dir, 64 << 20);
        files.data = std::fs::File::open(&store.data).unwrap();
        let batch = vec![queued(&f, 1, vec![1u8; 17]), queued(&f, 2, vec![2u8; 99])];
        assert!(write_grouped(&store, &mut files, &batch, &mut Vec::new()).is_err());
        assert_eq!((files.head, files.index_end), (HEADER, HEADER));
        assert_eq!(files.index.as_ref().unwrap().metadata().unwrap().len(), HEADER);
        assert!(store.index.read().unwrap().is_empty());
    }
}
