//! Static samplers given to the card's driver in one order in every process.
//!
//! Ported from Darner (`crates/darner-gpu/src/pipeline/samplers.rs`, commit
//! 8758f2b). Darner measured on one RTX 4070 SUPER what this file repeats
//! here: the driver keeps static samplers in a table of its own, in the order
//! in which a process first makes each, and a compiled pipeline holds its
//! samplers' places in that table, so the driver's cache on disk finds a
//! pipeline again only where those places are the same. The title's
//! pipelines are made by several threads in the order the title asks for
//! them, so the places — and with them which cached pipelines the driver
//! finds — differed from run to run. Darner's numbers, from an unused cache
//! folder: 120 pipelines made in one order took 13.6 s the first time and
//! 0.6 s again in the same order; the reverse order compiled them again
//! (2.5 s), and again 0.6 s after that. Its title, started from a folder whose
//! pipelines `darner warm` had all made, still made 15 pipelines a second
//! for 13 s on the first start and on every later one, and then opened at 3
//! to 9 frames a second for 30 s with up to 900 draws dropped; the driver's
//! cache grew by 46 MB with every such start.
//!
//! Nothing here has been timed in larp: the measurements are Darner's, on one
//! card and one driver. What is ours is where the order comes from. A host
//! pipeline's root signature holds the static samplers of each shader stage
//! (`pipeline::host`), and those root signatures are made by the pipeline
//! workers in whatever order the title's creations and first draws reach
//! them. So every distinct static sampler is written to a list in the
//! pipeline cache's folder ([`FILE`], one line each, in the order first met),
//! and every process makes them all in that order when its device is made
//! ([`prime`]), before Streamline/NGX has the device and before the world's
//! first pipelines: a sampler's place is then its line in the list, whoever
//! asks first. A sampler met later ([`know`]) is added at the end, by one
//! process at a time, so the next start primes it too.
//!
//! A line is ten hexadecimal words: the `D3D12_FILTER`, the three address
//! modes, the LOD bias's bits, the maximum anisotropy, the comparison
//! function, the border colour, and the least and greatest LOD's bits —
//! Darner's format, which is exactly this layer's [`StaticSampler`].
//!
//! `LARP_SAMPLER_ORDER=0`: in the order each process first meets them, as
//! before. Without a list (a first run) nothing is primed: the list is
//! written as the title's first pipelines are made, and the start after that
//! primes it. It is not split by adapter or driver: it holds sampler states,
//! not compiled code, and a fixed order does no harm on another card.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use larp_shader::emit::StaticSampler;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;

/// The list, in the pipeline cache's folder, beside the blobs.
const FILE: &str = "static-samplers.txt";

/// A sampler as the driver is given it: filter, the three address modes, the
/// LOD bias (bits), the anisotropy, the comparison, the border, the least
/// and the greatest LOD (bits).
type Words = [u32; 10];

/// Those made so far in this process, for [`know`]'s quick answer.
static SEEN: RwLock<Option<HashSet<Words>>> = RwLock::new(None);

struct Made {
    known: HashSet<Words>,
    /// The root signatures that hold them: kept, so that the driver keeps
    /// their places for the whole run.
    kept: Vec<ID3D12RootSignature>,
}

// SAFETY: D3D12 objects are free-threaded; these are only held.
unsafe impl Send for Made {}

static MADE: Mutex<Option<Made>> = Mutex::new(None);

/// [`prime`] and [`know`] are on unless `LARP_SAMPLER_ORDER=0`.
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch_on("LARP_SAMPLER_ORDER");
        if !on {
            tracing::info!("static samplers: made in the order each process first meets them (LARP_SAMPLER_ORDER=0)");
        }
        on
    })
}

/// The list of the pipeline cache this run uses, if it has a folder.
fn file() -> Option<PathBuf> {
    Some(crate::pipeline::cache_dir()?.join(FILE))
}

/// Makes the samplers of the list, in its order: called when the device is
/// made, before Streamline/NGX has it and before anything else has a static
/// sampler. A no-op without a list (a first run; [`know`] writes it).
pub(crate) fn prime(device: &ID3D12Device) {
    if !on() {
        return;
    }
    let Some(path) = file() else {
        tracing::debug!("static samplers: no pipeline cache folder; nothing is primed");
        return;
    };
    if !path.is_file() {
        return;
    }
    let began = Instant::now();
    let (made, new) = sync(device, &[]);
    tracing::info!(
        made,
        primed = new.len(),
        ms = began.elapsed().as_millis() as u64,
        "static samplers: made in the order of the cache's list"
    );
}

/// A shader with these static samplers is about to get a pipeline: those not
/// yet in the list are added to it and made, so that the next start primes
/// them in the list's order.
pub(crate) fn know(device: &ID3D12Device, samplers: &[StaticSampler]) {
    if samplers.is_empty() || !on() {
        return;
    }
    let wanted: Vec<Words> = samplers.iter().map(words).collect();
    {
        let seen = SEEN.read().unwrap_or_else(|e| e.into_inner());
        if seen.as_ref().is_some_and(|seen| wanted.iter().all(|w| seen.contains(w))) {
            return;
        }
    }
    sync(device, &wanted);
}

/// What the host is given for a sampler: the ten words of a list line.
fn words(s: &StaticSampler) -> Words {
    [
        s.filter,
        s.address[0],
        s.address[1],
        s.address[2],
        s.mip_lod_bias.to_bits(),
        s.max_anisotropy,
        s.comparison,
        s.border,
        s.min_lod.to_bits(),
        s.max_lod.to_bits(),
    ]
}

fn line(w: &Words) -> String {
    w.iter().map(|v| format!("{v:x}")).collect::<Vec<_>>().join(" ")
}

fn parse(line: &str) -> Option<Words> {
    let mut words = [0u32; 10];
    let mut given = line.split_ascii_whitespace();
    for w in &mut words {
        *w = u32::from_str_radix(given.next()?, 16).ok()?;
    }
    given.next().is_none().then_some(words)
}

/// The list's file, open for this process alone (others wait in their own
/// call of this), or `None` without a folder or after ten seconds.
fn open_alone() -> Option<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    let path = file()?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let began = Instant::now();
    loop {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(&path)
        {
            Ok(file) => return Some(file),
            // (32: another process has it open.)
            Err(_) if began.elapsed() < Duration::from_secs(10) => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => {
                tracing::warn!(error = %e, "static samplers: the list could not be opened; their order is this process's own");
                return None;
            }
        }
    }
}

/// Makes what the list holds and this process has not made yet, in the
/// list's order, then `mine` where new (added to the list). How many this
/// process has made in all, and those of this call the driver took, in order.
fn sync(device: &ID3D12Device, mine: &[Words]) -> (usize, Vec<Words>) {
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    let made = made.get_or_insert_with(|| Made { known: HashSet::new(), kept: Vec::new() });
    let mut file = open_alone();
    let mut listed = String::new();
    if let Some(file) = &mut file {
        let _ = file.read_to_string(&mut listed);
    }
    let mut new = Vec::new();
    for w in listed.lines().filter_map(parse) {
        if made.known.insert(w) {
            new.push(w);
        }
    }
    let mut added = String::new();
    for w in mine {
        if made.known.insert(*w) {
            new.push(*w);
            added.push_str(&line(w));
            added.push('\n');
        }
    }
    let mut taken = Vec::with_capacity(new.len());
    for w in &new {
        match root_with(device, w) {
            Ok(root) => {
                made.kept.push(root);
                taken.push(*w);
            }
            Err(e) => tracing::warn!(error = %e, sampler = line(w), "static samplers: one of the list was refused"),
        }
    }
    if let Some(file) = &mut file
        && !added.is_empty()
    {
        if !listed.is_empty() && !listed.ends_with('\n') {
            added.insert(0, '\n');
        }
        if let Err(e) = file.seek(SeekFrom::End(0)).and_then(|_| file.write_all(added.as_bytes())) {
            tracing::warn!(error = %e, "static samplers: the list was not written");
        }
    }
    drop(file);
    let mut seen = SEEN.write().unwrap_or_else(|e| e.into_inner());
    seen.get_or_insert_default().extend(new);
    (made.known.len(), taken)
}

/// A root signature with the one static sampler `w`, at the place a
/// pipeline's own root signature gives it: space 0, register 0, seen by
/// every stage. (A pipeline gives a stage's samplers registers 0..n and the
/// stage's visibility; the driver's table is keyed by the sampler's state,
/// as Darner's words — no register, space or visibility — take it to be, so
/// the same state is the same entry.) Kept by the caller for the run.
fn root_with(device: &ID3D12Device, w: &Words) -> windows::core::Result<ID3D12RootSignature> {
    let sampler = desc(w, 0, D3D12_SHADER_VISIBILITY_ALL);
    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                NumStaticSamplers: 1,
                pStaticSamplers: &sampler,
                // As the pipelines' own root signatures are made
                // (`pipeline::host::root_signature`); the flags do not name a
                // sampler, but a root signature that differs only here is
                // not known to be seen as the same by the driver.
                Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT
                    | D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED
                    | D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED,
                ..Default::default()
            },
        },
    };
    // SAFETY: the description points at `sampler`, which lives through the
    // call; the blob is read in full before it is released.
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        D3D12SerializeVersionedRootSignature(&desc, &mut blob, None)?;
        let blob = blob.ok_or_else(windows::core::Error::empty)?;
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        device.CreateRootSignature(0, bytes)
    }
}

/// The host's description of the sampler `w`, as `pipeline::host` gives it
/// for a stage's root signature.
fn desc(w: &Words, register: u32, visibility: D3D12_SHADER_VISIBILITY) -> D3D12_STATIC_SAMPLER_DESC {
    D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER(w[0] as i32),
        AddressU: D3D12_TEXTURE_ADDRESS_MODE(w[1] as i32),
        AddressV: D3D12_TEXTURE_ADDRESS_MODE(w[2] as i32),
        AddressW: D3D12_TEXTURE_ADDRESS_MODE(w[3] as i32),
        MipLODBias: f32::from_bits(w[4]),
        MaxAnisotropy: w[5],
        ComparisonFunc: D3D12_COMPARISON_FUNC(w[6] as i32),
        BorderColor: D3D12_STATIC_BORDER_COLOR(w[7] as i32),
        MinLOD: f32::from_bits(w[8]),
        MaxLOD: f32::from_bits(w[9]),
        ShaderRegister: register,
        RegisterSpace: larp_shader::emit::SAMPLER_SPACE,
        ShaderVisibility: visibility,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_reads_back_as_its_sampler() {
        let w: Words = [0x15, 3, 3, 3, 0, 1, 1, 0, 0, 0x4140_0000];
        assert_eq!(parse(&line(&w)), Some(w));
        assert_eq!(parse("15 3 3"), None);
        assert_eq!(parse("15 3 3 3 0 1 1 0 0 41400000 7"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn the_words_are_the_samplers_state() {
        // Anisotropic point, clamp on all three axes, a bias, 16x, less or
        // equal, transparent black, levels 0 to 15.
        let s = StaticSampler::from_words([0x0123_4567, 0x0000_f000, 0x0060_0000, 0x0000_0000]);
        let w = words(&s);
        assert_eq!(parse(&line(&w)), Some(w));
        assert_eq!(f32::from_bits(w[4]), s.mip_lod_bias);
        assert_eq!(w[5], s.max_anisotropy);
        assert_eq!(w[6], s.comparison);
        assert_eq!(w[7], s.border);
        assert_eq!(f32::from_bits(w[8]), s.min_lod);
        assert_eq!(f32::from_bits(w[9]), s.max_lod);
        assert_eq!([w[1], w[2], w[3]], s.address);
    }
}