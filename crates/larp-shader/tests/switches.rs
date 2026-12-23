//! Every `LARP_` switch the translator reads is part of the shader cache key.
//!
//! A translation is kept under a key made of the switches in [`larp_shader::SWITCHES`]
//! (`crates/larp-gpu/src/shader_cache.rs`). A switch the translator reads but the
//! list leaves out is a translation kept under a key that does not say how it was
//! made, and the next run reuses it whatever the switch says. This test scans the
//! crate's `src` for `"LARP_..."` literals, so a new switch is caught here as soon as
//! it is named, and asserts each one is in the list or on the list below with a reason.

use std::collections::BTreeSet;
use std::path::Path;

/// Switches named in the translator that are deliberately not part of the key.
const NOT_IN_KEY: &[(&str, &str)] = &[
    (
        "LARP_D3DMETAL",
        "the resolved profile and UAV size choice enter shader_cache::build through metal_cache_tag only when they change the emitted program",
    ),
    (
        "LARP_METAL_ATOMIC_UMAX",
        "keyed separately in shader_cache::build only with D3DMetal image locks and ballot enabled",
    ),
    (
        "LARP_METAL_LOCK_BALLOT",
        "metal_cache_tag selects the ballot variant only when image locks are in use",
    ),
    (
        "LARP_METAL_ATOMIC_LOCKS",
        "keyed by metal_cache_tag on D3DMetal when the emulation changes the translated program",
    ),
    (
        "LARP_METAL_GRADIENTS",
        "the D3DMetal cache tag includes independent G16 and A16 gradient packing",
    ),
    (
        "LARP_METAL_SAMPLE_OFFSETS",
        "the D3DMetal shader cache tag selects offset samples without changing other translators",
    ),
    (
        "LARP_METAL_GATHER",
        "keyed separately in shader_cache::build on D3DMetal when exact gather positions change the translated program",
    ),
    (
        "LARP_METAL_RGB32",
        "keyed separately in shader_cache::build on D3DMetal when raw RGB32 translation is enabled",
    ),
    (
        "LARP_METAL_UAV_SIZE",
        "keyed by metal_cache_tag on D3DMetal only, preserving native and ordinary Wine translations",
    ),
    (
        "LARP_CONSOLE_SAFE",
        "console writes only (a line that cannot be written is dropped, not a panic); no effect on translated output",
    ),
    (
        "LARP_NO_VIGNETTE",
        "read by by_hash.rs for one program's strength test (per-program, not a translation lever)",
    ),
    (
        "LARP_BY_HASH_DIR",
        "names the folder of local rule lists (emit/by_hash.rs `local`): what a list holds enters the digest of each program it names (`rules_for`), so the key follows the entries",
    ),
    (
        "LARP_WARP",
        "host/test only: wave size for a host built by emit/host.rs, not a translation lever",
    ),
    (
        "LARP_D3D12_DEBUG",
        "host/test only: debug-layer request in emit/host.rs, not a translation lever",
    ),
    (
        "LARP_DXIL",
        "test only: emit/validator.rs writes DXIL there when a test asks it to",
    ),
    ("LARP_BOOK", "test only: emit/levers.rs book run"),
    ("LARP_BOOK_DIGESTS", "test only: emit/levers.rs book run"),
    (
        "LARP_SHADER_FAST",
        "keyed in larp-gpu shader_cache::build only when on (canonical_source keeps the unset key ab-1220's), so naming it in SWITCHES would re-key every translation even unset",
    ),
    (
        "LARP_DIRECT_BITCODE",
        "how emit/bitcode.rs Writer buffers its words (bytes or u32s); the DXIL bytes are identical, so not a translation lever",
    ),
    (
        "LARP_HOST_FLOAT",
        "keyed in larp-gpu shader_cache::build only when its bits are not 0 (strip_key_blocks keeps the unset key ab-1221's), so naming it in SWITCHES would re-key every translation even unset",
    ),
    (
        "LARP_CORPUS_DXBC_DIR",
        "test only: location of the title shader corpus used by comparison tests",
    ),
    (
        "LARP_RR_RAW_REQUIRE",
        "test only: makes the raw-reflection corpus tests fail instead of skipping when the corpus is absent",
    ),
];

/// Every `"LARP_..."` literal in `dir` and below, and where it was first seen.
fn literals(dir: &Path, found: &mut BTreeSet<String>, files: &mut usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        panic!("cannot read {}", dir.display());
    };
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            literals(&path, found, files);
            continue;
        }
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        *files += 1;
        let text = std::fs::read_to_string(&path).expect("read a source file");
        let mut rest = text.as_str();
        while let Some(at) = rest.find("\"LARP_") {
            let after = &rest[at + 1..];
            let Some(end) = after.find('"') else { break };
            let name = &after[..end];
            // A switch name is upper case, digits and underscores only: a longer string
            // such as "LARP_WARP was set" is prose in a message and stops at the space.
            if name[5..].chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
                found.insert(name.to_owned());
            }
            rest = &rest[at + 1..];
        }
    }
}

#[test]
fn every_switch_the_translator_reads_is_in_the_key() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = BTreeSet::new();
    let mut files = 0;
    literals(&src, &mut found, &mut files);
    assert!(files > 10, "only {files} source files scanned; the scan is not seeing the crate");

    let keyed: BTreeSet<&str> = larp_shader::SWITCHES.iter().copied().collect();
    let allowed: BTreeSet<&str> = NOT_IN_KEY.iter().map(|(name, _)| *name).collect();

    let missing: Vec<&str> = found
        .iter()
        .map(String::as_str)
        .filter(|name| !keyed.contains(name) && !allowed.contains(name))
        .collect();
    assert!(
        missing.is_empty(),
        "these switches are read by the translator but are not in larp_shader::SWITCHES, so a \
         kept translation would not say they were set: {missing:?}; add them to SWITCHES, or to \
         NOT_IN_KEY here with a reason if they are not translation levers"
    );

    // The same the other way round: a name in the key that nothing reads is dead weight
    // (or was renamed) and is worth knowing about.
    let unused: Vec<&str> = keyed
        .iter()
        .copied()
        .filter(|name| !found.contains(*name))
        .collect();
    assert!(unused.is_empty(), "these switches are in SWITCHES but nothing in src names them: {unused:?}");

    for name in NOT_IN_KEY {
        assert!(!keyed.contains(name.0), "{} is both in SWITCHES and on NOT_IN_KEY", name.0);
    }
}

#[test]
fn the_key_names_the_switches_it_was_made_for() {
    for name in ["LARP_F16_NATIVE", "LARP_MESH_EXACT"] {
        assert!(larp_shader::SWITCHES.contains(&name), "{name} is not in SWITCHES");
    }
}
