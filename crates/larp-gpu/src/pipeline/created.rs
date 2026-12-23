//! Every pipeline the title creates, kept on disk as the title described
//! it with the containers of its shaders, so that the next start can make
//! the host pipeline of each before the title creates it (`make::listed`).
//!
//! The title creates its whole set while it loads, the same in every run:
//! some 60,000 in its first seconds, before its menu (54,474 vertex and
//! pixel pipelines, its 2,682 compute, 2,829 with a mesh stage), and some
//! 23,500 after the start is pressed, about 23 s before its world's first
//! frame (21,984 of them with a mesh stage: the world's materials); tens
//! more in minutes of play. It never says which of
//! them a place in the world draws with: its own are precompiled, so it
//! creates every permutation and binds what it needs. Compiled anew the
//! second batch takes minutes (3.5 of them on 32 threads) and
//! the title gives it 23 seconds; with this list they are compiled while
//! the menu shows.
//!
//! A record is one creation: its shaders by stage and container hash, then
//! the subobjects of its stream that the graphics state reads
//! (`GraphicsState::read`), as the title passed them, with an input
//! layout's elements and names written out in place of its pointers. A
//! record replayed goes through the same reading as the title's call, so
//! the list outlives a change to how those subobjects are read, and a
//! change to the translator. A subobject type the reading newly takes is
//! not in the records written before: the runs after such a change list
//! those creations again, and the files are then to be deleted for a run
//! to write anew.
//!
//! Three files beside the pipelines' blobs. [`FILE`]: [`TAG`], then each record
//! behind its length. [`SHADERS_FILE`]: the containers the records name.
//! [`KEY_FILES`]: the keys of the pipelines a draw asked a quad mask
//! variant of, which the title says only at the draw ([`note_quad`]), of
//! those a draw or dispatch was recorded with ([`note_used`]), and of the
//! graphics pipelines a draw actually used ([`note_drawn`]), which the next
//! start keeps resident ([`super::make`]). A
//! run appends what the files lack; creations are told apart by the key a
//! title pipeline has across runs (`make::key_of`: the title's bytes can
//! differ in their padding). The creating thread only puts its record
//! aside ([`note`]); the files are read and written by whoever saves
//! ([`save`]: the blobs' writer, and the end). A run's first save scans the files
//! and works out every record's key, on the saving thread. A file's
//! reading ends at the first record that does not read (one a kill cut
//! short), and the next append writes over it.

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::PCSTR;

use super::Shader;
use super::host::GraphicsState;

const FILE: &str = "created-pipelines.bin";
const TAG: &[u8; 8] = b"VICPSOS1";
/// The containers of the listed creations' shaders, each behind its length.
const SHADERS_FILE: &str = "created-shaders.bin";
mod index;
use index::{CAPACITY as CATALOG_BUFFER_CAPACITY, TAG as SHADERS_TAG};
/// Key lists, a line each: the pipelines a draw asked a quad mask variant
/// of ([`QUAD`]), those a draw or dispatch used ([`USED`]), and the graphics
/// pipelines a draw actually used ([`DRAWN`]).
const KEY_FILES: [&str; 3] = ["quad-pipelines.txt", "used-pipelines.txt", "drawn-pipelines.txt"];
pub(crate) const QUAD: usize = 0;
pub(crate) const USED: usize = 1;
pub(crate) const DRAWN: usize = 2;

/// The stages a record names, by their number in it.
const STAGES: [&str; 8] = ["vertex", "pixel", "domain", "hull", "geometry", "compute", "amplification", "mesh"];

/// The input layout's subobject type: the one whose data is pointers.
const INPUT_LAYOUT: u32 = 12;

/// One creation, taken down while the title's description is read.
pub(crate) struct Record {
    /// Per shader: its stage's number, then its container hash.
    shaders: Vec<u8>,
    count: u8,
    /// The subobjects of a stream, each as its type, its length and its
    /// data; `None` for a description that is no stream.
    state: Option<Vec<u8>>,
}

impl Record {
    pub(crate) fn new(stream: bool) -> Record {
        Record { shaders: Vec::new(), count: 0, state: stream.then(Vec::new) }
    }

    pub(crate) fn shader(&mut self, s: &Shader) {
        let (Some(stage), Ok(hash)) = (STAGES.iter().position(|&n| n == s.stage), u64::from_str_radix(&s.hash, 16))
        else {
            return;
        };
        self.shaders.push(stage as u8);
        self.shaders.extend_from_slice(&hash.to_le_bytes());
        self.count += 1;
    }

    /// Takes down a subobject the graphics state read.
    ///
    /// # Safety
    /// `at` points at a whole subobject of type `kind`, `size` bytes long.
    pub(crate) unsafe fn subobject(&mut self, kind: u32, at: *const u8, size: usize) {
        let Some(state) = &mut self.state else { return };
        let mut data = Vec::new();
        if kind == INPUT_LAYOUT {
            // SAFETY: an input layout's description lies at +8; its
            // elements and their names are the title's, alive for the call.
            unsafe {
                let layout = at.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned();
                if layout.pInputElementDescs.is_null() {
                    return;
                }
                let elements = std::slice::from_raw_parts(layout.pInputElementDescs, layout.NumElements as usize);
                data.extend_from_slice(&layout.NumElements.to_le_bytes());
                for e in elements {
                    let name = CStr::from_ptr(e.SemanticName.0.cast()).to_bytes();
                    data.extend_from_slice(&(name.len() as u32).to_le_bytes());
                    data.extend_from_slice(name);
                    for field in [
                        e.SemanticIndex,
                        e.Format.0 as u32,
                        e.InputSlot,
                        e.AlignedByteOffset,
                        e.InputSlotClass.0 as u32,
                        e.InstanceDataStepRate,
                    ] {
                        data.extend_from_slice(&field.to_le_bytes());
                    }
                }
            }
        } else {
            // SAFETY: the caller's subobject; its data begins at +4.
            data.extend_from_slice(unsafe { std::slice::from_raw_parts(at.add(4), size.saturating_sub(4)) });
        }
        state.extend_from_slice(&kind.to_le_bytes());
        state.extend_from_slice(&(data.len() as u32).to_le_bytes());
        state.extend_from_slice(&data);
    }

    fn body(&self) -> Vec<u8> {
        let state = self.state.as_deref().unwrap_or_default();
        let mut body = Vec::with_capacity(2 + self.shaders.len() + state.len());
        body.push(self.count);
        body.extend_from_slice(&self.shaders);
        body.push(u8::from(self.state.is_some()));
        body.extend_from_slice(state);
        body
    }
}

/// This run's creations: their keys and their shaders' hashes, and what
/// of them is not looked up in the files yet (records by key, containers
/// by hash).
#[derive(Default)]
struct Noted {
    /// Shared after the first successful scan, when
    /// LARP_CREATED_RECORD_SKIP is on. Only the saver takes the disk lock.
    indexed: Option<Arc<HashSet<String>>>,
    keys: crate::host::FastSet<String>,
    fresh: Vec<(String, Vec<u8>)>,
    shaders: crate::host::FastSet<String>,
    fresh_shaders: Vec<Arc<Shader>>,
}

/// Draw-time key lists ([`KEY_FILES`]) kept apart from creation records so a
/// first draw need not wait for record serialization or grow the creation
/// sets (Tequila v0.5.2, adapted).
#[derive(Default)]
struct Hints {
    listed: [crate::host::FastSet<String>; 3],
    fresh_listed: [Vec<String>; 3],
}

impl Hints {
    fn note(&mut self, list: usize, key: &str) {
        if self.listed[list].insert(key.to_owned()) {
            self.fresh_listed[list].push(key.to_owned());
        }
    }
}

fn hints_split_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch_on("LARP_CREATED_HINTS_SPLIT");
        crate::said_switch(
            "LARP_CREATED_HINTS_SPLIT",
            on,
            "pipeline creation: draw hints are kept apart from creation records",
        )
    })
}

impl Noted {
    fn note(&mut self, key: &str, record: &Record, shaders: &[Arc<Shader>]) {
        if !self.keys.insert(key.to_owned()) {
            return;
        }
        if !self.indexed.as_ref().is_some_and(|keys| keys.contains(key)) {
            self.fresh.push((key.to_owned(), record.body()));
        }
        // Even a known pipeline can be missing a container in the separate shader file.
        for shader in shaders {
            if self.shaders.insert(shader.hash.clone()) {
                self.fresh_shaders.push(Arc::clone(shader));
            }
        }
    }

    /// Shares the first successful scan with later note calls, once.
    /// With on off nothing is shared and every body is copied, as before.
    fn share_index(&mut self, indexed: &Arc<HashSet<String>>, on: bool) {
        if on {
            self.indexed.get_or_insert_with(|| Arc::clone(indexed));
        }
    }
}

static NOTED: Mutex<Option<Noted>> = Mutex::new(None);
static HINTS: std::sync::LazyLock<Mutex<Hints>> = std::sync::LazyLock::new(Mutex::default);

/// The title created the pipeline with `key`, described by `record`, of
/// `shaders`: put aside for the next save, with the containers of its
/// shaders, if this run has not seen the key. Nothing is kept without a
/// cache folder.
pub(crate) fn note(key: &str, record: &Record, shaders: &[Arc<Shader>]) {
    if super::blobs::dir().is_none() {
        return;
    }
    if hints_split_on() {
        let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        noted.get_or_insert_with(Noted::default).note(key, record, shaders);
    } else {
        // Rollback: one lock path for records and hints, as before.
        let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        let _hints = HINTS.lock().unwrap_or_else(|e| e.into_inner());
        noted.get_or_insert_with(Noted::default).note(key, record, shaders);
    }
}

/// A draw asked for the quad mask variant of the pipeline with `key`.
pub(crate) fn note_quad(key: &str) {
    note_key(QUAD, key);
}

/// A draw or dispatch was recorded with the pipeline with `key`: the next
/// start makes it before the title's world (`make::listed`).
pub(crate) fn note_used(key: &str) {
    note_key(USED, key);
}

/// A draw asked for the graphics pipeline with `key` (called at most once per
/// pipeline per run from `make::ready`): the next start keeps it resident
/// (`make`), unless Windows commit headroom is low.
pub(crate) fn note_drawn(key: &str) {
    note_key(DRAWN, key);
}

fn note_key(list: usize, key: &str) {
    if super::blobs::dir().is_none() {
        return;
    }
    if hints_split_on() {
        let mut hints = HINTS.lock().unwrap_or_else(|e| e.into_inner());
        hints.note(list, key);
    } else {
        let _noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        let mut hints = HINTS.lock().unwrap_or_else(|e| e.into_inner());
        hints.note(list, key);
    }
}

/// Whether anything waits for a save.
pub(crate) fn waiting() -> bool {
    let notes = NOTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|n| !n.fresh.is_empty() || !n.fresh_shaders.is_empty());
    if notes {
        return true;
    }
    HINTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .fresh_listed
        .iter()
        .any(|l| !l.is_empty())
}

/// The files as the saves of this run know them: the keys of the list's
/// records, the hashes of the stored containers, each file's length up to
/// its last whole record, and the key lists.
struct Disk {
    // Noted::keys already deduplicates this run's additions, including
    // during a save. Keep the initial index immutable and count successful
    // appends instead of storing a second copy of each new key.
    initial_keys: Arc<HashSet<String>>,
    added: usize,
    whole: u64,
    shaders: HashSet<String>,
    shaders_whole: u64,
    listed: [HashSet<String>; 3],
    /// `drawn-pipelines.txt`'s length up to its last whole key.
    drawn_whole: u64,
}

static DISK: Mutex<Option<Disk>> = Mutex::new(None);

impl Disk {
    fn read(dir: &Path) -> io::Result<Self> {
        let bytes = match std::fs::read(dir.join(FILE)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let mut keys = HashSet::new();
        let whole = visit_listed(&bytes, |record| { keys.insert(record.key()); });
        drop(bytes);
        let (shaders, shaders_whole) = shader_index(&dir.join(SHADERS_FILE))?;
        Ok(Self {
            initial_keys: Arc::new(keys),
            added: 0,
            whole,
            shaders,
            shaders_whole,
            listed: [read_keys(dir, QUAD), read_keys(dir, USED), HashSet::new()],
            // Indexed by the first append: a full key without a final newline
            // is kept and a short tail is dropped there.
            drawn_whole: 0,
        })
    }

    /// Appends `drawn` keys to `drawn-pipelines.txt`, re-indexing first when
    /// another writer or a torn tail changed the file. Complete keys without
    /// a final newline are kept; a short hex suffix is treated as torn.
    fn append_drawn(&mut self, path: &Path, pending: &mut Vec<String>) -> io::Result<()> {
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        if file.metadata()?.len() != self.drawn_whole {
            let bytes = std::fs::read(path)?;
            let (keys, whole) = drawn_index(&bytes);
            let mut end = whole as u64;
            if whole != bytes.len() {
                // Windows append handles cannot truncate. Refuse to trim a file
                // that changed while we were reading it.
                let repair = OpenOptions::new().write(true).open(path)?;
                if repair.metadata()?.len() != bytes.len() as u64 {
                    return Err(io::Error::other("drawn pipeline history changed during recovery"));
                }
                repair.set_len(end)?;
            } else if !bytes.is_empty() && !bytes.ends_with(b"\n") {
                file.write_all(b"\n")?;
                end += 1;
            }
            self.listed[DRAWN] = keys;
            self.drawn_whole = end;
        }
        pending.retain(|key| !self.listed[DRAWN].contains(key));
        let batch: String = pending.iter().map(|key| format!("{key}\n")).collect();
        file.write_all(batch.as_bytes())?;
        self.drawn_whole += batch.len() as u64;
        Ok(())
    }
}

fn open_at(path: &Path, whole: u64) -> io::Result<File> {
    let mut file = OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    file.set_len(whole)?;
    file.seek(SeekFrom::Start(whole))?;
    Ok(file)
}

fn buffered_writer<W: Write>(file: W) -> BufWriter<W> {
    BufWriter::with_capacity(CATALOG_BUFFER_CAPACITY, file)
}

/// Writes `bodies`, each behind its length, at `whole` of the file at
/// `path` (behind `tag` in a new file); the file's length then.
fn append<'a>(path: &Path, whole: u64, tag: &[u8; 8], bodies: impl Iterator<Item = &'a [u8]>) -> io::Result<u64> {
    let mut out = buffered_writer(open_at(path, whole)?);
    let end = write_records(&mut out, whole, tag, bodies).and_then(|end| {
        out.flush()?;
        Ok(end)
    });
    // Discard any unwritten buffer after an error. The next append starts
    // at the last synced boundary and rewrites the batch from there.
    let (file, _) = out.into_parts();
    let end = end?;
    file.sync_data()?;
    Ok(end)
}

fn write_records<'a>(
    out: &mut impl Write,
    mut whole: u64,
    tag: &[u8; 8],
    bodies: impl Iterator<Item = &'a [u8]>,
) -> io::Result<u64> {
    if whole == 0 {
        out.write_all(tag)?;
        whole = tag.len() as u64;
    }
    for body in bodies {
        let len = u32::try_from(body.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "pipeline catalog record exceeds u32 length"))?;
        out.write_all(&len.to_le_bytes())?;
        out.write_all(body)?;
        whole += 4 + u64::from(len);
    }
    Ok(whole)
}

fn append_shaders(path: &Path, whole: u64, shaders: &[Arc<Shader>]) -> io::Result<u64> {
    append(path, whole, SHADERS_TAG, shaders.iter().map(|shader| shader.container.as_slice()))
}

/// Appends what was put aside and the files lack: the containers first,
/// so that the list names no shader the store has not. How many creations
/// it wrote and how many the list holds then; `None` with no cache folder
/// or nothing put aside. What a failed write leaves unwritten is put aside
/// again.
pub(crate) fn save() -> Option<io::Result<(usize, usize)>> {
    let dir = super::blobs::dir()?;
    // Held over the writes: one save at a time.
    let mut disk = DISK.lock().unwrap_or_else(|e| e.into_inner());
    save_to(dir, &mut disk, &NOTED, &HINTS, append_shaders)
}

fn save_to(
    dir: &Path,
    disk: &mut Option<Disk>,
    noted: &Mutex<Option<Noted>>,
    hints: &Mutex<Hints>,
    append_shaders: impl FnOnce(&Path, u64, &[Arc<Shader>]) -> io::Result<u64>,
) -> Option<io::Result<(usize, usize)>> {
    // Lock order: creation records, then hints (same as note/note_key).
    let (fresh, fresh_shaders) = {
        let mut noted = noted.lock().unwrap_or_else(|e| e.into_inner());
        match noted.as_mut() {
            Some(noted) => (
                std::mem::take(&mut noted.fresh),
                std::mem::take(&mut noted.fresh_shaders),
            ),
            None => (Vec::new(), Vec::new()),
        }
    };
    let fresh_listed = {
        let mut hints = hints.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut hints.fresh_listed)
    };
    if fresh.is_empty() && fresh_shaders.is_empty() && fresh_listed.iter().all(Vec::is_empty) {
        return None;
    }
    let put_back = |new_shaders: Vec<Arc<Shader>>, new: Vec<(String, Vec<u8>)>, new_listed: [Vec<String>; 3]| {
        if !new_shaders.is_empty() || !new.is_empty() {
            let mut noted = noted.lock().unwrap_or_else(|e| e.into_inner());
            let noted = noted.get_or_insert_with(Noted::default);
            noted.fresh_shaders.extend::<Vec<_>>(new_shaders);
            noted.fresh.extend::<Vec<_>>(new);
        }
        let mut hints = hints.lock().unwrap_or_else(|e| e.into_inner());
        for (fresh, new) in hints.fresh_listed.iter_mut().zip(new_listed) {
            fresh.extend(new);
        }
    };
    let disk = match disk {
        Some(disk) => disk,
        slot => match Disk::read(dir) {
            Ok(index) => slot.insert(index),
            Err(error) => {
                put_back(fresh_shaders, fresh, fresh_listed);
                return Some(Err(error));
            }
        },
    };
    // Share the scan with the recording threads from here on: creations
    // already listed keep only their shaders in the queue. Records taken
    // above (queued before the scan) already hold their bodies and still
    // need the disk check below.
    if crate::perf_flags::created_record_skip()
        && let Some(noted) = noted.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
    {
        noted.share_index(&disk.initial_keys, true);
    }
    let new_shaders: Vec<_> = fresh_shaders.into_iter().filter(|s| !disk.shaders.contains(&s.hash)).collect();
    let new: Vec<_> = fresh
        .into_iter()
        .filter(|(key, _)| !disk.initial_keys.contains(key))
        .collect();
    let new_listed: [Vec<String>; 3] =
        std::array::from_fn(|i| fresh_listed[i].iter().filter(|key| !disk.listed[i].contains(*key)).cloned().collect());
    if !new_shaders.is_empty() {
        match append_shaders(&dir.join(SHADERS_FILE), disk.shaders_whole, &new_shaders) {
            Ok(whole) => {
                disk.shaders_whole = whole;
                disk.shaders.extend(new_shaders.iter().map(|s| s.hash.clone()));
            }
            Err(e) => {
                put_back(new_shaders, new, new_listed);
                return Some(Err(e));
            }
        }
    }
    if !new.is_empty() {
        match append(&dir.join(FILE), disk.whole, TAG, new.iter().map(|(_, body)| body.as_slice())) {
            Ok(whole) => disk.whole = whole,
            Err(e) => {
                put_back(Vec::new(), new, new_listed);
                return Some(Err(e));
            }
        }
    }
    let count = new.len();
    disk.added += count;
    drop(new);
    for (list, mut new_keys) in new_listed.into_iter().enumerate() {
        if new_keys.is_empty() {
            continue;
        }
        if list == DRAWN {
            if let Err(e) = disk.append_drawn(&dir.join(KEY_FILES[DRAWN]), &mut new_keys) {
                let mut back: [Vec<String>; 3] = Default::default();
                back[list] = new_keys;
                put_back(Vec::new(), Vec::new(), back);
                return Some(Err(e));
            }
            disk.listed[DRAWN].extend(new_keys);
            continue;
        }
        let written = OpenOptions::new().create(true).append(true).open(dir.join(KEY_FILES[list])).and_then(
            |mut file| file.write_all(new_keys.iter().map(|key| format!("{key}\n")).collect::<String>().as_bytes()),
        );
        match written {
            Ok(()) => disk.listed[list].extend(new_keys),
            Err(e) => {
                let mut back: [Vec<String>; 3] = Default::default();
                back[list] = new_keys;
                put_back(Vec::new(), Vec::new(), back);
                return Some(Err(e));
            }
        }
    }
    Some(Ok((count, disk.initial_keys.len() + disk.added)))
}

/// Hash the saved containers in place in the read buffer. Only complete
/// records advance the append boundary, even when a length was torn.
fn shader_index(path: &Path) -> io::Result<(HashSet<String>, u64)> {
    let mut shaders = HashSet::new();
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((shaders, 0)),
        Err(error) => return Err(error),
    };
    let mut reader = BufReader::with_capacity(CATALOG_BUFFER_CAPACITY, file);
    let whole = index::scan(&mut reader, |record| {
        shaders.insert(record.full.to_hex()[..16].to_owned());
    })?;
    Ok((shaders, whole))
}

/// Visit only complete records, hashing each container once from its actual bytes.
fn visit_shaders<'a>(bytes: &'a [u8], mut visit: impl FnMut(blake3::Hash, &'a [u8])) -> u64 {
    if !bytes.starts_with(SHADERS_TAG) {
        return 0;
    }
    let mut at = Reader(&bytes[SHADERS_TAG.len()..]);
    let mut whole = SHADERS_TAG.len();
    while let Some(container) = at.u32().and_then(|len| at.bytes(len as usize)) {
        whole += 4 + container.len();
        visit(blake3::hash(container), container);
    }
    whole as u64
}

/// Keep the Windows path borrowed from a single read, and the D3DMetal
/// path indexed over an open file. Both return the same shared shaders.
#[derive(Default)]
pub(super) struct Catalog {
    bytes: Vec<u8>,
    index: Option<index::Index<File, Arc<Shader>>>,
}

impl Catalog {
    pub(super) fn open() -> Self {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let Some(dir) = super::blobs::dir() else { return Self::default() };
        let stream = crate::d3dmetal::backend() == crate::d3dmetal::Backend::D3DMetal
            && crate::perf_flags::env_bool(&ON, "LARP_METAL_SHADER_INDEX", "stream recorded shader containers");
        Self::read(&dir.join(SHADERS_FILE), stream)
    }

    fn read(path: &Path, stream: bool) -> Self {
        if stream {
            match File::open(path).and_then(index::Index::new) {
                Ok(index) => return Self { bytes: Vec::new(), index: Some(index) },
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Self::default(),
                Err(_) => tracing::warn!("shader catalog scan failed, retrying with the full reader"),
            }
        }
        Self { bytes: std::fs::read(path).unwrap_or_default(), index: None }
    }

    pub(super) fn resolver(&mut self) -> impl FnMut(&'static str, &str) -> Option<Arc<Shader>> + '_ {
        let mut eager = ListedShaders::new(&self.bytes);
        let mut warned = false;
        let index = &mut self.index;
        move |stage, key| {
            let Some(index) = index.as_mut() else { return eager.resolve(stage, key) };
            match index.resolve(key, |full, bytes| super::shader_hashed(stage, bytes, full)) {
                Ok(shader) => shader,
                Err(_) => {
                    if !warned {
                        warned = true;
                        tracing::warn!("a saved shader changed or became unreadable, skipping affected recipes");
                    }
                    None
                }
            }
        }
    }
}

/// The listed thread owns this index. Many recipes name the same shader: a
/// repeat should neither hash its bytes again nor contend with live creations.
pub(crate) struct ListedShaders<'a>(HashMap<String, (blake3::Hash, &'a [u8], Option<Arc<Shader>>)>);

impl<'a> ListedShaders<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        let mut entries = HashMap::new();
        visit_shaders(bytes, |full, container| {
            entries.insert(full.to_hex()[..16].to_owned(), (full, container, None));
        });
        Self(entries)
    }

    pub(crate) fn resolve(&mut self, stage: &'static str, short: &str) -> Option<Arc<Shader>> {
        let (full, bytes, held) = self.0.get_mut(short)?;
        Some(held.get_or_insert_with(|| super::shader_hashed(stage, bytes, *full)).clone())
    }
}

/// The keys of key list `list` ([`KEY_FILES`]) as the runs so far wrote it.
pub(crate) fn keys(list: usize) -> HashSet<String> {
    super::blobs::dir().map_or_else(HashSet::new, |dir| read_keys(dir, list))
}

/// The graphics pipelines draws of earlier runs asked for ([`DRAWN`]).
pub(crate) fn drawn() -> HashSet<String> {
    super::blobs::dir().and_then(|dir| read_drawn(&dir).ok()).map_or_else(HashSet::new, |(keys, _)| keys)
}

/// `drawn-pipelines.txt`'s keys and the length up to its last whole key.
fn read_drawn(dir: &Path) -> io::Result<(HashSet<String>, u64)> {
    match std::fs::read(dir.join(KEY_FILES[DRAWN])) {
        Ok(bytes) => {
            let (keys, whole) = drawn_index(&bytes);
            Ok((keys, whole as u64))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok((HashSet::new(), 0)),
        Err(error) => Err(error),
    }
}

/// `make::key_of` emits 32 hex digits. Only a short hex suffix is a torn key.
/// Preserve complete keys without LF and leave unfamiliar records intact.
fn drawn_index(bytes: &[u8]) -> (HashSet<String>, usize) {
    drawn_text(bytes, history_bom())
}

// Windows text editors can prepend an encoding mark to any of the
// three plain-text lists (VODKA #4686). Never change a binary cache.
fn history_bom() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_HISTORY_BOM", "read UTF-8 pipeline history")
}

fn drawn_text(raw: &[u8], recognize: bool) -> (HashSet<String>, usize) {
    let bytes = if recognize { raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw) } else { raw };
    let start = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let tail = &bytes[start..];
    let partial = !tail.is_empty() && tail.len() < 32 && tail.iter().all(u8::is_ascii_hexdigit);
    let whole = if partial { start } else { bytes.len() };
    let keys = bytes[..whole]
        .split(|&b| b == b'\n')
        .filter_map(|line| std::str::from_utf8(line).ok())
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    // Truncation and append offsets are in the original file, including
    // its prefix. A short first line must never consume the BOM.
    (keys, raw.len() - bytes.len() + whole)
}

fn read_keys(dir: &Path, list: usize) -> HashSet<String> {
    let listed = std::fs::read_to_string(dir.join(KEY_FILES[list])).unwrap_or_default();
    let listed = if history_bom() { listed.strip_prefix('\u{feff}').unwrap_or(&listed) } else { &listed };
    listed.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect()
}

/// One creation read back from the file.
pub(crate) struct Listed {
    /// Stage and container hash, as `Shader` has them.
    pub(crate) shaders: Vec<(&'static str, String)>,
    /// A stream's subobjects, type and data; `None` if it was no stream.
    state: Option<Vec<(u32, Vec<u8>)>>,
}

impl Listed {
    /// The graphics state the title's call made of these subobjects.
    pub(crate) fn graphics(&self) -> Option<Arc<GraphicsState>> {
        let mut graphics = GraphicsState::default();
        for (kind, data) in self.state.as_ref()? {
            if *kind == INPUT_LAYOUT {
                let Some((names, elements)) = input_layout(data) else { continue };
                let layout =
                    D3D12_INPUT_LAYOUT_DESC { pInputElementDescs: elements.as_ptr(), NumElements: elements.len() as u32 };
                let mut subobject = [0u64; 3];
                subobject[0] = u64::from(*kind);
                // SAFETY: the layout fits at +8 of the 24 bytes; the state
                // copies the elements and their names (`names` and
                // `elements` live until after the call).
                unsafe {
                    subobject.as_mut_ptr().cast::<u8>().add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().write_unaligned(layout);
                    graphics.read(*kind, subobject.as_ptr().cast());
                }
                drop(names);
            } else {
                // The type, then the data as the title had it at +4; the
                // room of the largest subobject, so a short record reads
                // zeros.
                let mut subobject = [0u8; 4 + 336];
                subobject[..4].copy_from_slice(&kind.to_le_bytes());
                let len = data.len().min(336);
                subobject[4..4 + len].copy_from_slice(&data[..len]);
                // SAFETY: a whole subobject of any type the state reads.
                unsafe { graphics.read(*kind, subobject.as_ptr()) };
            }
        }
        Some(Arc::new(graphics))
    }

    /// The key the title pipeline has across runs (`make::key_of`).
    pub(crate) fn key(&self) -> String {
        super::make::key_of(self.shaders.iter().map(|(stage, hash)| (*stage, hash.as_str())), self.graphics().as_deref())
    }
}

/// An input layout's names and elements from a record's data.
fn input_layout(data: &[u8]) -> Option<(Vec<CString>, Vec<D3D12_INPUT_ELEMENT_DESC>)> {
    let mut at = Reader(data);
    let count = at.u32()?;
    let mut names = Vec::new();
    let mut fields = Vec::new();
    for _ in 0..count {
        let len = at.u32()? as usize;
        names.push(CString::new(at.bytes(len)?).ok()?);
        fields.push([at.u32()?, at.u32()?, at.u32()?, at.u32()?, at.u32()?, at.u32()?]);
    }
    let elements = names
        .iter()
        .zip(fields)
        .map(|(name, f)| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: PCSTR(name.as_ptr().cast()),
            SemanticIndex: f[0],
            Format: DXGI_FORMAT(f[1] as i32),
            InputSlot: f[2],
            AlignedByteOffset: f[3],
            InputSlotClass: D3D12_INPUT_CLASSIFICATION(f[4] as i32),
            InstanceDataStepRate: f[5],
        })
        .collect();
    Some((names, elements))
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes(4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.bytes(8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes)
    }
}

/// One record's body.
fn listed(body: &[u8]) -> Option<Listed> {
    let mut at = Reader(body);
    let mut shaders = Vec::new();
    for _ in 0..at.u8()? {
        let stage = *STAGES.get(usize::from(at.u8()?))?;
        shaders.push((stage, format!("{:016x}", at.u64()?)));
    }
    let state = match at.u8()? {
        0 => None,
        _ => {
            let mut state = Vec::new();
            while !at.0.is_empty() {
                let kind = at.u32()?;
                let len = at.u32()? as usize;
                state.push((kind, at.bytes(len)?.to_vec()));
            }
            Some(state)
        }
    };
    Some(Listed { shaders, state })
}

/// Visits each valid recipe in file order, returning the append boundary.
/// Process one at a time so the decoded graphics state of every earlier
/// recipe does not accumulate while the pending pipelines are made.
fn visit_listed(bytes: &[u8], mut visit: impl FnMut(Listed)) -> u64 {
    if !bytes.starts_with(TAG) {
        return 0;
    }
    let mut at = Reader(&bytes[TAG.len()..]);
    let mut whole = TAG.len();
    while let Some(record) = at.u32().and_then(|len| Some((len, at.bytes(len as usize)?))).and_then(|(len, body)| {
        listed(body).map(|l| (len, l))
    }) {
        whole += 4 + record.0 as usize;
        visit(record.1);
    }
    whole as u64
}

#[cfg(test)]
fn parse(bytes: &[u8]) -> (Vec<Listed>, u64) {
    let mut records = Vec::new();
    let whole = visit_listed(bytes, |record| records.push(record));
    (records, whole)
}

/// Every saved creation, for a caller that needs the whole catalog (the
/// precompile tool's ordered warm); the game's start streams instead.
pub(crate) fn list() -> Vec<Listed> {
    let mut records = Vec::new();
    visit_list(|record| records.push(record));
    records
}

/// Visits every saved creation, or nothing without a catalog file.
pub(crate) fn visit_list(visit: impl FnMut(Listed)) {
    if let Some(bytes) = super::blobs::dir().and_then(|dir| std::fs::read(dir.join(FILE)).ok()) {
        visit_listed(&bytes, visit);
    }
}

/// Cold host pipelines (Tequila v0.5.x `pipeline/created.rs` `cold`, f1b0334
/// and 1ba5369): the book of made pipelines and their last binds. Its sweep
/// does nothing unless `crate::cardmem::cold_pipelines_wanted`: memory is
/// short, at most once a second, and then lets go of at most [`SWEEP_MOST`]
/// pipelines, oldest first, none drawn within [`after_us`]. Pinned
/// pipelines (compute, lasting, the culling chain, drawn-tier preloads)
/// never enter it (`make` `cold_pinned`). `make` holds each made pipeline in
/// a replaceable slot, empties it for a pipeline let go, keeps the host
/// pipeline past every recording that may have bound it (`LIMBO`) and hands
/// it to `crate::host::retire`. The blobs on disk stay, so a pipeline let
/// go and drawn again is made from its blob.
///
/// `LARP_COLD_PSO_EVICT` (default off, nothing is let go, as 0.4.3;
/// `1`/`on`/`true`/`yes`: cold pipelines may be let go) and
/// `LARP_COLD_PSO_AFTER_S` (seconds without a draw: default
/// [`COLD_AFTER_S`], [`TIGHT_COLD_AFTER_S`] on a card of at most
/// [`TIGHT_CARD`]; at least [`LEAST_AFTER_S`]). Both are runtime-only in the
/// warm manifest.
pub(crate) mod cold {
    use std::collections::HashMap;
    use std::sync::OnceLock;

    /// Seconds without a draw before a pipeline may be let go (Tequila
    /// v0.5.2: 120 s; two minutes undrawn under pressure is the day's, not a
    /// scene that comes back every minute or so).
    pub(crate) const COLD_AFTER_S: u64 = 120;
    /// [`COLD_AFTER_S`] on a card of at most [`TIGHT_CARD`].
    pub(crate) const TIGHT_COLD_AFTER_S: u64 = 90;
    /// The least `LARP_COLD_PSO_AFTER_S` honoured.
    pub(crate) const LEAST_AFTER_S: u64 = 30;
    /// A card's budget at most this is tight (`crate::cardmem`'s own line).
    pub(crate) const TIGHT_CARD: u64 = 12 << 30;
    /// The most a sweep lets go: each one drawn again costs a make from its blob.
    pub(crate) const SWEEP_MOST: usize = 256;
    /// The least time between two sweeps that look, in microseconds.
    pub(crate) const SWEEP_EVERY_US: u64 = 1_000_000;

    /// Whether `budget` (bytes; 0: unknown) is a tight card's.
    pub(crate) fn tight(budget: u64) -> bool {
        budget != 0 && budget <= TIGHT_CARD
    }

    /// `LARP_COLD_PSO_EVICT` as `setting`: off unless set to a non-empty value
    /// other than `0`/`off`/`false`/`no` (off by default since 0.5 test5: night
    /// pipelines let go were made again late, distant building lights popped in).
    pub(crate) fn enabled_from(setting: Option<&str>) -> bool {
        setting.is_some_and(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "0" | "off" | "false" | "no"))
    }

    /// Whether cold pipelines may be let go at all (`LARP_COLD_PSO_EVICT`).
    pub(crate) fn enabled() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = enabled_from(std::env::var("LARP_COLD_PSO_EVICT").ok().as_deref());
            if !on {
                tracing::info!("pipelines: cold host pipelines are never let go (LARP_COLD_PSO_EVICT off)");
            }
            on
        })
    }

    /// The microseconds without a draw after which a pipeline may be let
    /// go, by `LARP_COLD_PSO_AFTER_S` as `setting` (whole seconds, at least
    /// [`LEAST_AFTER_S`]) or the default for a `tight` card or not.
    pub(crate) fn after_us_from(setting: Option<&str>, tight: bool) -> u64 {
        let default = if tight { TIGHT_COLD_AFTER_S } else { COLD_AFTER_S };
        let seconds = setting.and_then(|v| v.trim().parse::<u64>().ok()).map_or(default, |s| s.max(LEAST_AFTER_S));
        seconds.saturating_mul(1_000_000)
    }

    /// [`after_us_from`] with the run's `LARP_COLD_PSO_AFTER_S`.
    pub(crate) fn after_us(tight: bool) -> u64 {
        static SETTING: OnceLock<Option<String>> = OnceLock::new();
        after_us_from(SETTING.get_or_init(|| std::env::var("LARP_COLD_PSO_AFTER_S").ok()).as_deref(), tight)
    }

    /// The tracked pipelines by key: the handle and its last draw.
    pub(crate) struct Cold<H> {
        entries: HashMap<String, (H, u64)>,
        swept_us: Option<u64>,
    }

    impl<H> Default for Cold<H> {
        fn default() -> Self {
            Self { entries: HashMap::new(), swept_us: None }
        }
    }

    impl<H> Cold<H> {
        /// The pipeline `key` was made (or bound first) at `now_us`, which
        /// counts as a draw. A make again replaces the old.
        pub(crate) fn made(&mut self, key: &str, handle: H, now_us: u64) -> Option<H> {
            self.entries.insert(key.to_owned(), (handle, now_us)).map(|(h, _)| h)
        }

        /// A draw bound `key` at `now_us`.
        pub(crate) fn drawn(&mut self, key: &str, now_us: u64) {
            if let Some((_, last)) = self.entries.get_mut(key) {
                *last = (*last).max(now_us);
            }
        }

        /// How many pipelines are tracked.
        pub(crate) fn len(&self) -> usize {
            self.entries.len()
        }

        /// One sweep at `now_us`: with `wanted` false (no memory pressure)
        /// nothing is looked at; else those not drawn for more than
        /// `after_us` go, oldest first. Each pipeline let go goes to
        /// `retire`, which must hold it until the card is done with it.
        pub(crate) fn sweep(&mut self, now_us: u64, after_us: u64, wanted: bool, mut retire: impl FnMut(H)) -> usize {
            if !wanted || self.swept_us.is_some_and(|at| now_us.saturating_sub(at) < SWEEP_EVERY_US) {
                return 0;
            }
            self.swept_us = Some(now_us);
            let mut cold: Vec<(u64, String)> = self
                .entries
                .iter()
                .filter(|(_, (_, last))| now_us.saturating_sub(*last) > after_us)
                .map(|(key, &(_, last))| (last, key.clone()))
                .collect();
            // The oldest first: only their last draws order them.
            if cold.len() > SWEEP_MOST {
                cold.select_nth_unstable_by_key(SWEEP_MOST, |&(last_us, _)| last_us);
                cold.truncate(SWEEP_MOST);
            }
            for (_, key) in &cold {
                if let Some((handle, _)) = self.entries.remove(key) {
                    retire(handle);
                }
            }
            cold.len()
        }
    }
}

#[cfg(test)]
#[path = "created/tests.rs"]
mod registration_tests;

#[cfg(test)]
#[path = "created/retry_tests.rs"]
mod retry_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visiting_recipes_stops_at_the_start_of_a_bad_record() {
        let recipe = [0, 0];
        let mut file = TAG.to_vec();
        file.extend_from_slice(&2u32.to_le_bytes());
        file.extend_from_slice(&recipe);
        let whole = file.len() as u64;
        for body in [&[1, 255][..], &recipe] {
            file.extend_from_slice(&(body.len() as u32).to_le_bytes());
            file.extend_from_slice(body);
        }
        let mut visited = 0;
        assert_eq!(visit_listed(&file, |_| visited += 1), whole);
        assert_eq!(visited, 1);
        assert_eq!(visit_listed(b"wrong tag", |_| panic!("unexpected recipe")), 0);
    }

    #[test]
    #[ignore = "offline timing: LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn compare_catalog_peak() {
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        let bytes = std::fs::read(dir.join(FILE)).unwrap();
        let capacity = |record: &Listed| {
            record.shaders.capacity() * std::mem::size_of::<(&str, String)>()
                + record.shaders.iter().map(|(_, hash)| hash.capacity()).sum::<usize>()
                + record.state.as_ref().map_or(0, |state| {
                    state.capacity() * std::mem::size_of::<(u32, Vec<u8>)>()
                        + state.iter().map(|(_, data)| data.capacity()).sum::<usize>()
                })
        };
        let mut expected = None;
        for visit in [false, true, true, false] {
            let start = std::time::Instant::now();
            let mut count = 0;
            let mut hash = blake3::Hasher::new();
            let mut largest = 0;
            let mut total = 0;
            let mut consume = |record: &Listed| {
                count += 1;
                hash.update(record.key().as_bytes());
                let bytes = capacity(record);
                total += bytes;
                largest = largest.max(bytes);
            };
            let (whole, slots) = if visit {
                (visit_listed(&bytes, |record| consume(&record)), 1)
            } else {
                let (records, whole) = parse(&bytes);
                records.iter().for_each(consume);
                (whole, records.capacity())
            };
            let peak = slots * std::mem::size_of::<Listed>() + if visit { largest } else { total };
            assert!(count > 0);
            let result = (count, whole, hash.finalize());
            assert_eq!(*expected.get_or_insert(result), result);
            println!("catalog visit={visit}: {count} recipes, {peak} recipe bytes live, {} ms", start.elapsed().as_millis());
        }
    }

    #[test]
    fn listed_shaders_share_live_creations_and_ignore_a_torn_last_record() {
        let data = b"synthetic listed shader";
        let mut file = SHADERS_TAG.to_vec();
        file.extend_from_slice(&(data.len() as u32).to_le_bytes());
        file.extend_from_slice(data);
        let whole = file.len();
        file.extend_from_slice(&12u32.to_le_bytes());
        file.push(9);
        let mut count = 0;
        assert_eq!(visit_shaders(&file, |_, _| count += 1), whole as u64);
        assert_eq!(count, 1);
        let live = super::super::shader("pixel", data);
        let mut stored = ListedShaders::new(&file);
        assert!(stored.resolve("pixel", "not in the file").is_none());
        for _ in 0..2 { assert!(Arc::ptr_eq(&live, &stored.resolve("pixel", &live.hash).unwrap())); }
    }

    #[test]
    fn indexed_creations_skip_the_body_but_still_supply_missing_shaders() {
        let shader = super::super::shader("pixel", b"missing from the shader file");
        let shaders = std::slice::from_ref(&shader);
        let mut record = Record::new(false);
        record.shader(&shader);
        let index = Arc::new(HashSet::from(["known".to_owned()]));

        // Switch off: nothing is shared, so a known key still copies its body.
        let mut off = Noted::default();
        off.share_index(&index, false);
        off.note("known", &record, shaders);
        assert_eq!(off.fresh, [("known".to_owned(), record.body())]);

        let mut noted = Noted::default();
        let early = Record::new(false);
        noted.note("early", &early, &[]);
        noted.share_index(&index, true);
        assert_eq!(std::mem::take(&mut noted.fresh), [("early".to_owned(), early.body())]);
        noted.note("known", &record, shaders);
        assert!(noted.fresh.is_empty());
        assert_eq!(noted.fresh_shaders.len(), 1);
        assert!(Arc::ptr_eq(&noted.fresh_shaders[0], &shader));

        noted.note("new", &record, shaders);
        noted.note("new", &record, shaders);
        assert_eq!(std::mem::take(&mut noted.fresh), [("new".to_owned(), record.body())]);
        noted.note("new", &record, shaders);
        assert!(noted.fresh.is_empty());
        assert_eq!(noted.fresh_shaders.len(), 1);
    }

    #[test]
    fn hints_deduplicate_draw_keys_apart_from_creation_records() {
        let mut hints = Hints::default();
        hints.note(DRAWN, "alpha");
        hints.note(DRAWN, "alpha");
        hints.note(USED, "beta");
        assert_eq!(hints.fresh_listed[DRAWN], ["alpha"]);
        assert_eq!(hints.fresh_listed[USED], ["beta"]);
        let mut noted = Noted::default();
        let record = Record::new(false);
        let shader = super::super::shader("compute", b"hints apart from records");
        noted.note("key", &record, std::slice::from_ref(&shader));
        assert_eq!(noted.fresh.len(), 1);
        assert_eq!(noted.fresh_shaders.len(), 1);
        assert!(hints.fresh_listed[DRAWN] == ["alpha"]);
    }

    #[test]
    fn only_an_initial_encoding_mark_is_ignored_in_pipeline_history() {
        let key = "ab".repeat(16);
        let line = format!("\u{feff}{key}");
        assert_eq!(drawn_text(line.as_bytes(), true), (HashSet::from([key.clone()]), line.len()));
        assert_eq!(drawn_text(line.as_bytes(), false), (HashSet::from([line.clone()]), line.len()));
        assert_eq!(drawn_text(&line.as_bytes()[..8], true), (HashSet::new(), 3));
        assert_eq!(drawn_text(&line.as_bytes()[..3], true), (HashSet::new(), 3));
        let pair = format!("{line}\r\n{line}\n");
        assert_eq!(drawn_text(pair.as_bytes(), true), (HashSet::from([key, line]), pair.len()));
        assert_eq!(drawn_text(b"aabbcc", true), drawn_text(b"aabbcc", false));
    }

    #[test]
    fn marked_history_reopens_without_duplicate_keys_or_lost_bytes() {
        let dir = std::env::temp_dir().join(format!("larp-history-bom-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let key = "12".repeat(16);
        let next = "34".repeat(16);
        let line = format!("\u{feff}{key}\r\n");
        for list in [USED, QUAD, DRAWN] {
            std::fs::write(dir.join(KEY_FILES[list]), &line).unwrap();
            assert_eq!(read_keys(&dir, list), HashSet::from([key.clone()]));
        }
        let path = dir.join(KEY_FILES[DRAWN]);
        std::fs::write(&path, format!("{line}abc")).unwrap();
        let mut disk = Disk::read(&dir).unwrap();
        let mut pending = vec![key.clone(), next.clone()];
        disk.append_drawn(&path, &mut pending).unwrap();
        assert_eq!(pending, [next.clone()]);
        let want = format!("{line}{next}\n");
        assert_eq!(std::fs::read(&path).unwrap(), want.as_bytes());
        assert_eq!(read_drawn(&dir).unwrap(), (HashSet::from([key, next]), want.len() as u64));
        for file in KEY_FILES {
            std::fs::remove_file(dir.join(file)).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn drawn_pipeline_keys_save_deduplicate_and_reload() {
        let dir = std::env::temp_dir().join(format!(
            "larp-drawn-keys-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut listed: [crate::host::FastSet<String>; 3] = Default::default();
        listed[DRAWN] = ["aaa".to_owned(), "bbb".to_owned()].into_iter().collect();
        let mut fresh_listed: [Vec<String>; 3] = Default::default();
        fresh_listed[DRAWN] = vec!["aaa".to_owned(), "bbb".to_owned()];
        let hints = Mutex::new(Hints { listed, fresh_listed });
        let noted = Mutex::new(Some(Noted::default()));
        let mut disk = None;
        assert!(matches!(save_to(&dir, &mut disk, &noted, &hints, append_shaders), Some(Ok((0, 0)))));
        assert_eq!(read_keys(&dir, DRAWN), HashSet::from(["aaa".to_owned(), "bbb".to_owned()]));
        // Re-noting an existing key and a new key appends only the new key on disk.
        {
            let mut guard = hints.lock().unwrap();
            guard.fresh_listed[DRAWN].push("aaa".to_owned());
            guard.fresh_listed[DRAWN].push("ccc".to_owned());
        }
        assert!(matches!(save_to(&dir, &mut disk, &noted, &hints, append_shaders), Some(Ok((0, 0)))));
        let raw = std::fs::read_to_string(dir.join(KEY_FILES[DRAWN])).unwrap();
        let lines: Vec<&str> = raw.lines().collect();
        assert_eq!(lines, vec!["aaa", "bbb", "ccc"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "offline timing: LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn compare_listed_shader_resolution() {
        use std::time::Instant;
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        let recipes = parse(&std::fs::read(dir.join(FILE)).unwrap()).0;
        let bytes = std::fs::read(dir.join(SHADERS_FILE)).unwrap();
        let mut expected = None;
        for fast in [false, true, true, false] {
            let began = Instant::now();
            let mut stored = ListedShaders::new(&bytes);
            let mut used = 0;
            let mut fingerprint = blake3::Hasher::new();
            for r in &recipes {
                for (stage, short) in &r.shaders {
                    let s = if fast { stored.resolve(stage, short).unwrap() }
                        else { super::super::shader(stage, stored.0.get(short).unwrap().1) };
                    fingerprint.update(s.stage.as_bytes());
                    fingerprint.update(s.hash.as_bytes());
                    used += 1;
                }
            }
            let digest = fingerprint.finalize();
            assert_eq!(expected.get_or_insert(digest), &digest);
            println!("listed resolver cached={fast} records={} references={used} containers={} ms={:.2}", recipes.len(), stored.0.len(), began.elapsed().as_secs_f64() * 1000.0);
        }
    }
}

#[cfg(test)]
mod cold_tests {
    use super::cold::{
        COLD_AFTER_S, Cold, LEAST_AFTER_S, SWEEP_EVERY_US, SWEEP_MOST, TIGHT_CARD, TIGHT_COLD_AFTER_S,
        after_us_from, enabled_from, tight,
    };

    const MINUTE_US: u64 = 60_000_000;
    const AFTER_US: u64 = COLD_AFTER_S * 1_000_000;

    fn hex_key(n: u32) -> String {
        format!("{n:032x}")
    }

    #[test]
    fn no_cold_pipeline_is_let_go_without_memory_pressure() {
        let mut cold = Cold::default();
        for n in 0..100 {
            cold.made(&hex_key(n), n, 0);
        }
        // Level 0 on a card with room: an hour later, nothing.
        let mut retired = Vec::new();
        assert_eq!(cold.sweep(60 * MINUTE_US, AFTER_US, false, |h| retired.push(h)), 0);
        assert!(retired.is_empty());
        assert_eq!(cold.len(), 100);
    }

    #[test]
    fn under_pressure_only_stale_pipelines_go_and_to_the_retire_queue() {
        let mut cold = Cold::default();
        let now = 20 * MINUTE_US;
        // A cutscene's pipeline drawn 15 minutes ago, an interior's 6.
        cold.made(&hex_key(1), "cutscene", 5 * MINUTE_US);
        cold.made(&hex_key(2), "interior", 0);
        cold.drawn(&hex_key(2), 14 * MINUTE_US);
        // Drawn exactly the cold age ago, or a minute ago: hot.
        cold.made(&hex_key(3), "street", 0);
        cold.drawn(&hex_key(3), now - AFTER_US);
        cold.made(&hex_key(4), "car", now - MINUTE_US);
        // A draw never moves a last draw back.
        cold.drawn(&hex_key(1), 0);
        // The retire queue holds what goes until the submissions finish.
        let mut retiring = Vec::new();
        assert_eq!(cold.sweep(now, AFTER_US, true, |h| retiring.push(h)), 2);
        retiring.sort_unstable();
        assert_eq!(retiring, ["cutscene", "interior"]);
        assert_eq!(cold.len(), 2);
        // Drawn again, made again from its blob: tracked anew.
        assert!(cold.made(&hex_key(1), "cutscene again", now).is_none());
        assert_eq!(cold.len(), 3);
        // A tight card's shorter age lets the street's go a second later.
        assert_eq!(cold.sweep(now + SWEEP_EVERY_US, TIGHT_COLD_AFTER_S * 1_000_000, true, |h| retiring.push(h)), 1);
        assert_eq!(retiring.last(), Some(&"street"));
    }

    #[test]
    fn a_sweep_lets_go_at_most_the_oldest_sweep_most_and_looks_once_a_second() {
        let mut cold = Cold::default();
        let count = SWEEP_MOST as u32 + 44;
        for n in 0..count {
            cold.made(&hex_key(n), n, u64::from(n));
        }
        let now = AFTER_US + 10 * MINUTE_US;
        let mut retired = Vec::new();
        assert_eq!(cold.sweep(now, AFTER_US, true, |h| retired.push(h)), SWEEP_MOST);
        retired.sort_unstable();
        assert_eq!(retired, (0..SWEEP_MOST as u32).collect::<Vec<_>>(), "the oldest draws first");
        // Within a second of the last look: nothing, whatever the pressure.
        assert_eq!(cold.sweep(now + SWEEP_EVERY_US - 1, AFTER_US, true, |_| unreachable!()), 0);
        assert_eq!(cold.sweep(now + SWEEP_EVERY_US, AFTER_US, true, |h| retired.push(h)), 44);
        assert_eq!(cold.len(), 0);
        // A sweep with no pressure does not count as a look.
        let mut cold = Cold::default();
        cold.made(&hex_key(0), 0, 0);
        assert_eq!(cold.sweep(now, AFTER_US, false, |_| unreachable!()), 0);
        assert_eq!(cold.sweep(now, AFTER_US, true, |_| {}), 1);
    }

    #[test]
    fn the_cold_switches_read_their_settings() {
        // LARP_COLD_PSO_EVICT: off unless turned on (upstream v0.5.2).
        assert!(!enabled_from(None));
        assert!(enabled_from(Some("1")));
        assert!(enabled_from(Some("on")));
        for off in ["", "  ", "0", "off", " FALSE ", "no"] {
            assert!(!enabled_from(Some(off)), "{off}");
        }
        // LARP_COLD_PSO_AFTER_S: 120 s, 90 s on a tight card, at least 30 s.
        assert_eq!(after_us_from(None, false), 120_000_000);
        assert_eq!(after_us_from(None, true), 90_000_000);
        assert_eq!(after_us_from(Some("600"), true), 600_000_000);
        assert_eq!(after_us_from(Some(" 240 "), false), 240_000_000);
        assert_eq!(after_us_from(Some("5"), false), LEAST_AFTER_S * 1_000_000);
        assert_eq!(after_us_from(Some("soon"), false), 120_000_000);
        // A 12 GiB card is tight; an unknown budget or a 16 GB one not.
        assert!(tight(TIGHT_CARD));
        assert!(tight(8 << 30));
        assert!(!tight(TIGHT_CARD + 1));
        assert!(!tight(0));
    }
}
