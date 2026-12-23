//! Translated shaders kept on disk (decision 0003): under the configured
//! cache folder, keyed by the container's content, by the translator
//! that translated it (the BLAKE3 of its sources and settings, [`build`]),
//! and by the rules by hash that apply to the container's program
//! (`larp_shader::emit::rules_for`), so a changed translator never serves
//! an old translation, one that did not change keeps its translations
//! through a rebuild, and a rule by hash edited, added or removed translates
//! again only the programs it applies to. Entries go through
//! `larp-pipeline`'s content-addressed cache, which writes them
//! atomically; an entry that does not read back is translated again.
//!
//! The entry is our own encoding of [`HostShader`]: a field added to it
//! must be added to `encode` and `decode` too (entries of older builds
//! are ignored anyway).

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use larp_pipeline::{Cache, Converter};
// larp-fast-key-begin
use larp_pipeline::Durability;

/// Entries whose trailer did not match their bytes ([`larp_pipeline::Entry::Torn`]),
/// translated again.
static TORN: AtomicU64 = AtomicU64::new(0);

/// Whether `LARP_SHADER_CACHE_FAST_WRITE` asks for the checksummed write:
/// only `1`/`on`/`true`/`yes` (trimmed, any case); unset, off words and
/// unknown values keep the per-entry flush.
fn fast_write_on(value: Option<&str>) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if matches!(v.as_str(), "1" | "on" | "true" | "yes") => true,
        Some(v) if v.is_empty() || matches!(v.as_str(), "0" | "off" | "false" | "no") => false,
        Some(v) => {
            tracing::warn!(value = %v, "shader cache: LARP_SHADER_CACHE_FAST_WRITE is not a switch word, off");
            false
        }
        None => false,
    }
}

/// How a new translation is written (`LARP_SHADER_CACHE_FAST_WRITE`, read
/// once, off by default): by default flushed to the disk before it is
/// published, one flush per translation ([`Durability::SyncEach`]); with the
/// switch on, published without flushing the disk, ended with a checksum its
/// reads check ([`Durability::Checked`]). Ported from clancy-larp v1.11.0
/// (`44a5481`, `a333a8c`; GPL-3.0-or-later).
fn durability() -> Durability {
    const NAME: &str = "LARP_SHADER_CACHE_FAST_WRITE";
    let fast = fast_write_on(std::env::var(NAME).ok().as_deref());
    tracing::info!(
        fast,
        "shader cache: new translations {} ({NAME})",
        if fast {
            "written without a flush of the disk each, ended with a checksum their reads check"
        } else {
            "flushed to the disk each before they are kept"
        }
    );
    if fast { Durability::Checked } else { Durability::SyncEach }
}
// larp-fast-key-end
use larp_shader::emit::{HostShader, StaticSampler, UserData};
use larp_shader::resource::RootIndexedView;
use larp_shader::{HwStage, RootType};

static CACHE: OnceLock<Cache> = OnceLock::new();
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);

/// Cache entry name of a raw-reflection sibling translation
/// (`larp_shader::emit::translate_rr_raw`), beside the program's own.
pub(crate) const RR_RAW_ID: &str = "shader-rr-raw.dxil";

/// Keeps translated shaders in `dir` from now on.
pub fn use_shader_cache(dir: PathBuf) {
    match Cache::open(dir) {
        Ok(cache) => {
            // larp-fast-key-begin
            let cache = cache.with_durability(durability());
            // larp-fast-key-end
            let _ = CACHE.set(cache);
        }
        Err(e) => tracing::warn!(error = %e, "shader cache: cannot be opened, every shader is translated afresh"),
    }
}

/// Shaders found in the cache and translated since the start.
pub(crate) fn counts() -> (u64, u64) {
    (HITS.load(Ordering::Relaxed), MISSES.load(Ordering::Relaxed))
}

/// What identifies this translator: the BLAKE3 of its sources
/// (`larp_shader::sources`: the rules by hash are not among them, each
/// program's key takes its own, [`cached`]), of this file (the entries' encoding), of
/// the package version, and of the translation settings it runs with (the loop limit, the view heap's null slot and the
/// end of the title's slots there, the clean-up passes, and every
/// `LARP_` switch a translation reads, `larp_shader::SWITCHES`).
fn build() -> &'static [u8; 32] { // larp-fast-build
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| {
        let limit = larp_shader::emit::loop_limit();
        if limit != larp_shader::emit::DEFAULT_LOOP_LIMIT {
            tracing::info!(
                limit,
                "LARP_SHADER_LOOP_LIMIT: translated loops stop sooner"
            );
        }
        let mut hash = blake3::Hasher::new();
        for source in larp_shader::sources().iter().copied().chain([include_str!("shader_cache.rs")]) {
            // With `LARP_SHADER_FAST` unset this is the ab-1220 source
            // (`emit::canonical_source` strips the fast-only blocks), so
            // the key below is ab-1220's; with it on, the marker hashed
            // after `shader_opt` keeps fast translations apart.
            let source = larp_shader::emit::canonical_source(source);
            hash.update(&(source.len() as u64).to_le_bytes());
            hash.update(source.as_bytes());
        }
        hash.update(env!("CARGO_PKG_VERSION").as_bytes());
        hash.update(&limit.to_le_bytes());
        // So are the view heap's null slot (it differs by host GPU) and the
        // null slot that ends the title's slots there (it follows from the
        // host's own regions, `descriptor/host.rs`): a translation cached
        // with another clamp must not be served.
        crate::descriptor::host::probe_view_limit();
        hash.update(&larp_shader::emit::view_heap_limit().to_le_bytes());
        hash.update(&larp_shader::emit::view_title_limit().to_le_bytes());
        // And whether the host runs waves of 32 (wave64 programs are made
        // for them then), and the switches whose default is the host's
        // vendor (`LARP_LOOP_EXIT` and the other AMD switches): their names
        // in `SWITCHES` below see only what the environment says. Also
        // whether the host is NVIDIA's with `LARP_NV_USER_ZERO=1`, whose
        // graphics stages add the host's zero to their user-data rows
        // (`larp_shader::emit::USER_ZERO`).
        hash.update(&[
            u8::from(larp_shader::emit::host_uses_wave32()),
            u8::from(larp_shader::emit::host_is_amd()),
            u8::from(larp_shader::emit::nv_user_zero()),
            u8::from(larp_shader::emit::bvh_fences()),
            u8::from(larp_shader::emit::loop_exit()),
            u8::from(larp_shader::emit::join_edges()),
            u8::from(larp_shader::emit::mad64_carry_dwords()),
        ]);
        // And whether its waves are all of one size, where the conservative translation
        // leaves the wave-size pin out (`host_shader_conservative`).
        hash.update(&[u8::from(larp_shader::emit::pin_droppable(32)), u8::from(larp_shader::emit::pin_droppable(64))]);
        // So are the switches a translation reads: without them here a
        // run with a translator switch set is served the translations an
        // earlier run of the same executable cached with the switch unset.
        for name in larp_shader::SWITCHES {
            hash.update(name.as_bytes());
            hash.update(b"=");
            if let Some(value) = std::env::var_os(name) {
                hash.update(value.as_encoded_bytes());
            }
            hash.update(&[0]);
        }
        // And which clean-up passes ran over the translated code.
        hash.update(&larp_shader::emit::shader_opt().to_le_bytes());
        if larp_shader::emit::shader_fast() {
            hash.update(b"LARP_SHADER_FAST=1\0");
        }
        // larp-fast-key-begin
        // And the float forms `LARP_HOST_FLOAT` asks for on an NVIDIA card
        // (`larp_shader::emit::host_float_bits`), only when there are any: unset, and on
        // any other card, the key is the one without the switch.
        let host_float = larp_shader::emit::host_float_bits();
        if host_float != 0 {
            hash.update(b"LARP_HOST_FLOAT=");
            hash.update(&host_float.to_le_bytes());
            hash.update(&[0]);
        }
        // Empty on Windows, ordinary Wine and the original lowering.
        hash.update(larp_shader::emit::metal_cache_tag());
        if larp_shader::emit::metal_atomic_umax() {
            hash.update(b"D3DMetal:umax-v1\0");
        }
        if larp_shader::emit::metal_gradients() {
            hash.update(b"D3DMetal:gradient-packing-v1\0");
        }
        if larp_shader::emit::metal_gather() {
            hash.update(b"D3DMetal:gather-positions-v1\0");
        }
        if larp_shader::emit::metal_sample_offsets() {
            hash.update(b"D3DMetal:sample-offsets-v1\0");
        }
        if larp_shader::emit::metal_rgb32() {
            hash.update(b"D3DMetal:rgb32-raw-v1\0");
        }
        if larp_shader::emit::metal_software_bvh() {
            hash.update(b"D3DMetal:software-bvh-v1\0");
        }
        // larp-fast-key-end
        *hash.finalize().as_bytes()
    })
}

/// This translator's key ([`build`]): what the pipeline warm manifest keeps as the translation's
/// identity (`crate::pipeline` `manifest`).
pub(crate) fn translator_key() -> [u8; 32] {
    *build()
}

/// This translator's key ([`build`]) as hex: what a precompile filled the
/// cache for, to be the same as the run's.
pub(crate) fn key_hex() -> String {
    build().iter().map(|b| format!("{b:02x}")).collect()
}

/// Translates `container` into the cache if it is not there (`larp
/// precompile` over the game's files); whether it translates.
pub fn translate_into_cache(container: &[u8]) -> bool {
    crate::descriptor::host::probe_view_limit();
    host_shader(container).is_ok()
}

/// The translation of a console shader container, from the cache when
/// there is one.
pub(crate) fn host_shader(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::translate(c).map_err(|e| e.to_string());
    translation(container, "shader.dxil", || larp_shader::emit::rules_for(container), translate)
}

/// The quad mask variant of a pixel program's translation
/// (`larp_shader::emit::translate_quad_masked`), from the cache when there
/// is one: an entry of its own, beside the program's translation.
pub(crate) fn host_shader_quad_masked(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::translate_quad_masked(c).map_err(|e| e.to_string());
    translation(container, "shader-quad-mask.dxil", || larp_shader::emit::rules_for(container), translate)
}

/// The conservative translation (`larp_shader::emit::translate_conservative`), for the retry
/// after the host refused a compute program's pipeline: an entry of its own.
pub(crate) fn host_shader_conservative(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::translate_conservative(c).map_err(|e| e.to_string());
    translation(container, "shader-conservative.dxil", || larp_shader::emit::rules_for(container), translate)
}

/// The raw-reflection sibling of one of the five ray-generation programs
/// (`larp_shader::emit::translate_rr_raw`), from the cache when there is one:
/// an entry of its own under [`RR_RAW_ID`], and for the cull program one per
/// keep mask (its rules digest includes the mask, `rules_for_rr_raw`).
pub(crate) fn host_shader_rr_raw(
    container: &[u8],
    raw: larp_shader::emit::RrRaw,
) -> Result<HostShader, String> {
    let translate = move |c: &[u8]| larp_shader::emit::translate_rr_raw(c, raw).map_err(|e| e.to_string());
    translation(container, RR_RAW_ID, || larp_shader::emit::rules_for_rr_raw(container, raw), translate)
}

fn translation(
    container: &[u8],
    id: &'static str,
    rules: impl FnOnce() -> [u8; 32],
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    match CACHE.get() {
        Some(cache) => cached(
            cache,
            id,
            build(),
            larp_shader::emit::host_uses_wave32(),
            larp_shader::emit::differs_by_diagnostics(container),
            &rules(),
            container,
            translate,
        ),
        None => translate(container),
    }
}

/// The cache entry's converter: the build, host wave mode, diagnostics mark,
/// rules and container in ([`KEYED`] bytes before the container), the encoded
/// translation out. `ran` tells a miss from a hit.
struct Translate<F> {
    /// The converter's name: the translation or its quad mask variant.
    id: &'static str,
    translate: F,
    ran: AtomicBool,
}

impl<F: Fn(&[u8]) -> Result<HostShader, String> + Send + Sync> Converter for Translate<F> {
    fn id(&self) -> &'static str {
        self.id
    }
    fn version(&self) -> u32 {
        // Version 1 did not distinguish translations made for 32-lane hosts.
        2
    }
    fn convert(&self, input: &[u8]) -> anyhow::Result<Vec<u8>> {
        self.ran.store(true, Ordering::Relaxed);
        let shader = (self.translate)(&input[KEYED..]).map_err(anyhow::Error::msg)?;
        let _zone = larp_tracy::zone!("shader cache: encode");
        Ok(encode(&shader))
    }
}

/// The key's bytes before the container: the build, the host wave mode, the
/// diagnostics mark and the rules.
const KEYED: usize = 32 + 1 + 1 + 32;

/// `diagnostics`: whether this build's translation of the container is one a
/// build without the diagnostics feature does not make
/// (`larp_shader::emit::differs_by_diagnostics`). Only those entries are
/// kept apart: every other translation is the same in both builds, which
/// share them. `rules`: the digest of the rules by hash that apply to the
/// container's program (`larp_shader::emit::rules_for`).
fn cached(
    cache: &Cache,
    id: &'static str,
    build: &[u8; 32],
    wave32: bool,
    diagnostics: bool,
    rules: &[u8; 32],
    container: &[u8],
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    let input = [&build[..], &[u8::from(wave32)], &[u8::from(diagnostics)], &rules[..], container].concat();
    debug_assert_eq!(input.len(), KEYED + container.len());
    let converter = Translate {
        id,
        translate,
        ran: AtomicBool::new(false),
    };
    for _ in 0..2 {
        let path = cache
            .get_or_convert(&converter, &input)
            .map_err(|e| format!("{e:#}"))?;
        let read = {
            let _zone = larp_tracy::zone!("shader cache: read");
            std::fs::read(&path).ok().and_then(|b| decode(&b))
        };
        // larp-fast-key-begin
        if read.is_none() && matches!(larp_pipeline::read_entry(&path), Ok(larp_pipeline::Entry::Torn)) {
            let torn = TORN.fetch_add(1, Ordering::Relaxed) + 1;
            if torn == 1 {
                tracing::warn!(
                    path = %path.display(),
                    "shader cache: an entry fails its checksum, a write cut short by a crash of the \
                     system or a power loss; translated again (said once)"
                );
            }
        }
        // larp-fast-key-end
        if let Some(shader) = read {
            let (counter, what) = if converter.ran.load(Ordering::Relaxed) {
                (&MISSES, "translated and cached")
            } else {
                (&HITS, "from the cache")
            };
            counter.fetch_add(1, Ordering::Relaxed);
            tracing::trace!(path = %path.display(), "shader cache: {what}");
            return Ok(shader);
        }
        tracing::debug!(path = %path.display(), "shader cache: entry unreadable, translated again");
        let _ = std::fs::remove_file(&path);
    }
    MISSES.fetch_add(1, Ordering::Relaxed);
    (converter.translate)(container)
}

const MAGIC: &[u8; 4] = b"VSH1";
const STAGES: [HwStage; 8] = [
    HwStage::Ls,
    HwStage::Hs,
    HwStage::Es,
    HwStage::Gs,
    HwStage::Vs,
    HwStage::Ps,
    HwStage::Ms,
    HwStage::Cs,
];

fn root_code(r: RootType) -> u32 {
    match r {
        RootType::Constants => 0,
        RootType::Descriptor => 1,
        RootType::Table => 2,
        RootType::ImmediateSampler => 3,
        RootType::ResourceHeap => 4,
        RootType::SamplerHeap => 5,
        RootType::Other(x) => 6 + x,
    }
}

fn root_type(code: u32) -> RootType {
    match code {
        0 => RootType::Constants,
        1 => RootType::Descriptor,
        2 => RootType::Table,
        3 => RootType::ImmediateSampler,
        4 => RootType::ResourceHeap,
        5 => RootType::SamplerHeap,
        x => RootType::Other(x - 6),
    }
}

/// Little-endian words and length-prefixed lists.
fn encode(s: &HostShader) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let word = |out: &mut Vec<u8>, v: u32| out.extend(v.to_le_bytes());
    let stage = STAGES.iter().position(|&x| x == s.stage).unwrap_or(0) as u32;
    word(&mut out, stage);
    word(&mut out, s.dxil.len() as u32);
    out.extend(&s.dxil);
    word(&mut out, s.user_data.len() as u32);
    for u in &s.user_data {
        for v in [u.index, u32::from(u.slot), root_code(u.root), u.dword] {
            word(&mut out, v);
        }
    }
    word(&mut out, s.samplers.len() as u32);
    for sampler in &s.samplers {
        for &v in sampler {
            word(&mut out, v);
        }
    }
    word(&mut out, s.static_samplers.len() as u32);
    for t in &s.static_samplers {
        let [u, v, w] = t.address;
        let words = [
            t.filter,
            u,
            v,
            w,
            t.mip_lod_bias.to_bits(),
            t.max_anisotropy,
            t.comparison,
            t.border,
            t.min_lod.to_bits(),
            t.max_lod.to_bits(),
        ];
        for v in words {
            word(&mut out, v);
        }
    }
    for slots in [&s.root_cbvs, &s.root_srvs, &s.root_uavs] {
        word(&mut out, slots.len() as u32);
        out.extend(slots);
    }
    word(&mut out, s.root_indexed_views.len() as u32);
    for view in &s.root_indexed_views {
        for value in [
            u32::from(view.table_slot),
            u32::from(view.constant_slot),
            view.constant_dword,
            view.byte_offset,
            u32::from(view.shift),
        ] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.half_views.len() as u32);
    for &(slot, dword) in &s.half_views {
        word(&mut out, u32::from(slot));
        word(&mut out, dword);
    }
    word(&mut out, s.half_accesses);
    for n in s.lds_meetings {
        word(&mut out, n);
    }
    word(&mut out, s.constant_reads.len() as u32);
    for &(slot, dword, end, computed) in &s.constant_reads {
        for value in [u32::from(slot), dword, end, computed] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.slot_views.len() as u32);
    for &(slot, entry) in &s.slot_views {
        word(&mut out, u32::from(slot));
        word(&mut out, entry);
    }
    out
}

fn decode(bytes: &[u8]) -> Option<HostShader> {
    // larp-fast-key-begin
    // A checked entry ends in a trailer of its BLAKE3 and a mark: read the
    // payload, and refuse a torn one (none) so the caller translates again.
    let bytes = larp_pipeline::entry_payload(bytes)?;
    // larp-fast-key-end
    struct Reader<'a>(&'a [u8]);
    impl<'a> Reader<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let (head, rest) = self.0.split_at_checked(n)?;
            self.0 = rest;
            Some(head)
        }
        fn word(&mut self) -> Option<u32> {
            Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
        }
        fn list(&mut self) -> Option<Vec<u8>> {
            let n = self.word()? as usize;
            Some(self.take(n)?.to_vec())
        }
    }
    let mut r = Reader(bytes);
    if r.take(4)? != MAGIC {
        return None;
    }
    let stage = *STAGES.get(r.word()? as usize)?;
    let dxil = r.list()?;
    let n = r.word()? as usize;
    let mut user_data = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        user_data.push(UserData {
            index: r.word()?,
            slot: u8::try_from(r.word()?).ok()?,
            root: root_type(r.word()?),
            dword: r.word()?,
        });
    }
    let n = r.word()? as usize;
    let mut samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        samplers.push([r.word()?, r.word()?, r.word()?, r.word()?]);
    }
    let n = r.word()? as usize;
    let mut static_samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        static_samplers.push(StaticSampler {
            filter: r.word()?,
            address: [r.word()?, r.word()?, r.word()?],
            mip_lod_bias: f32::from_bits(r.word()?),
            max_anisotropy: r.word()?,
            comparison: r.word()?,
            border: r.word()?,
            min_lod: f32::from_bits(r.word()?),
            max_lod: f32::from_bits(r.word()?),
        });
    }
    let root_cbvs = r.list()?;
    let root_srvs = r.list()?;
    let root_uavs = r.list()?;
    let n = r.word()? as usize;
    let mut root_indexed_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        root_indexed_views.push(RootIndexedView {
            table_slot: u8::try_from(r.word()?).ok()?,
            constant_slot: u8::try_from(r.word()?).ok()?,
            constant_dword: r.word()?,
            byte_offset: r.word()?,
            shift: u8::try_from(r.word()?).ok().filter(|&s| s < 32)?,
        });
    }
    let n = r.word()? as usize;
    let mut half_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        half_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let half_accesses = r.word()?;
    let lds_meetings = [r.word()?, r.word()?];
    let n = r.word()? as usize;
    let mut constant_reads = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        constant_reads.push((u8::try_from(r.word()?).ok()?, r.word()?, r.word()?, r.word()?));
    }
    let n = r.word()? as usize;
    let mut slot_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        slot_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    r.0.is_empty().then_some(HostShader {
        stage,
        dxil,
        user_data,
        samplers,
        static_samplers,
        root_cbvs,
        root_srvs,
        root_uavs,
        root_indexed_views,
        half_views,
        half_accesses,
        lds_meetings,
        constant_reads,
        slot_views,
    })
}

#[cfg(test)]
#[path = "../../larp-shader/tests/page_boundaries/dispatch.rs"]
mod page_boundary;

#[cfg(test)]
#[test]
#[ignore = "requires D3D12 with shader model 6.6"]
fn page_boundary_shader_cache_replays_dispatch() {
    use larp_shader::emit::{self, host::Host};

    let host = Host::new().expect("D3D12 host");
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("larp-shader-boundary-{}-{unique}", std::process::id()));
    let cache = Cache::open(&dir).expect("create empty shader cache");
    let lookup = |cache: &Cache, container: &[u8], translate: fn(&[u8]) -> Result<HostShader, String>| {
        let build = build();
        cached(
            cache,
            "shader.dxil",
            build,
            emit::host_uses_wave32(),
            emit::differs_by_diagnostics(container),
            &emit::rules_for(container),
            container,
            translate,
        )
        .expect("load shader translation")
    };

    let before = counts();
    page_boundary::resident_boundary_load(&host, |container| {
        lookup(&cache, container, |bytes| emit::translate(bytes).map_err(|e| e.to_string()))
    });
    assert_eq!(counts(), (before.0, before.1 + 1), "cold dispatch must translate");

    let cache = Cache::open(&dir).expect("reopen populated shader cache");
    page_boundary::resident_boundary_load(&host, |container| {
        lookup(&cache, container, |_| panic!("disk cache did not serve the translation"))
    });
    assert_eq!(counts(), (before.0 + 1, before.1 + 1), "warm dispatch must load from disk");
    std::fs::remove_dir_all(dir).expect("remove test shader cache");
}
// larp-fast-key-begin
#[cfg(test)]
mod fast_write_tests {
    use super::{Durability, HostShader, UserData, cached, fast_write_on};
    use larp_pipeline::{Cache, Entry, read_entry};
    use larp_shader::emit::StaticSampler;
    use larp_shader::resource::RootIndexedView;
    use larp_shader::{HwStage, RootType};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn fast_write_is_off_unless_asked() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("FALSE"), Some(" no "), Some("maybe")] {
            assert!(!fast_write_on(off), "{off:?}");
        }
        for on in [Some("1"), Some("on"), Some("TRUE"), Some(" yes ")] {
            assert!(fast_write_on(on), "{on:?}");
        }
    }

    #[test]
    fn an_entry_cut_short_is_translated_again_under_either_durability() {
        let stub = |tag: u8| HostShader {
            stage: HwStage::Ps,
            dxil: vec![0x44, 0x58, 0x42, 0x43, tag, 0, 0, 0],
            user_data: vec![UserData { index: 2, slot: 1, root: RootType::Table, dword: 3 }],
            samplers: Vec::new(),
            static_samplers: Vec::<StaticSampler>::new(),
            root_cbvs: vec![4],
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::<RootIndexedView>::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0, 0],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
        };
        for durability in [Durability::SyncEach, Durability::Checked] {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!("larp-shader-cut-{}-{unique}", std::process::id()));
            let cache = Cache::open(&dir).expect("open cache").with_durability(durability);
            let translations = AtomicUsize::new(0);
            let look = |container: &[u8], tag: u8| {
                cached(&cache, "shader.dxil", &[7; 32], false, false, &[0; 32], container, |_| {
                    translations.fetch_add(1, Ordering::Relaxed);
                    Ok(stub(tag))
                })
                .expect("translation")
            };
            assert_eq!(look(b"program", 1), stub(1));
            let n = translations.load(Ordering::Relaxed);
            assert_eq!(look(b"program", 9), stub(1), "{durability:?}: a hit");
            assert_eq!(translations.load(Ordering::Relaxed), n);
            let entry = std::fs::read_dir(&dir)
                .unwrap()
                .filter_map(Result::ok)
                .flat_map(|d| std::fs::read_dir(d.path()).unwrap().filter_map(Result::ok))
                .map(|e| e.path())
                .find(|p| p.is_file())
                .expect("the entry on disk");
            let whole = std::fs::read(&entry).unwrap();
            let half = whole.len() / 2;
            let cuts: [Vec<u8>; 4] = [
                vec![0; whole.len()],
                [vec![0; half], whole[half..].to_vec()].concat(),
                [whole[..half].to_vec(), vec![0; whole.len() - half]].concat(),
                whole[..whole.len() - 3].to_vec(),
            ];
            for (k, cut) in cuts.iter().enumerate() {
                std::fs::write(&entry, cut).unwrap();
                let before = translations.load(Ordering::Relaxed);
                assert_eq!(look(b"program", 2 + k as u8), stub(2 + k as u8), "{durability:?}: cut {k}");
                assert_eq!(translations.load(Ordering::Relaxed), before + 1, "{durability:?}: cut {k} translated again");
                assert_eq!(look(b"program", 99), stub(2 + k as u8), "{durability:?}: cut {k} kept again");
                if durability == Durability::Checked {
                    assert_eq!(read_entry(&entry).unwrap(), Entry::Output(super::encode(&stub(2 + k as u8))));
                }
            }
            std::fs::remove_dir_all(dir).expect("remove test cache");
        }
    }
}
// larp-fast-key-end
