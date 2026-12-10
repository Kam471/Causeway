//! The rules by hash of the tiled shadow programs, read from their data files as
//! `emit::by_hash` reads them (`larp_title::expr!`). Only with the title data.
//!
//! Here, not in `src/emit/by_hash.rs`: that file is among the translator's sources
//! (`larp_shader::sources`), and a test added to it would change the key of every kept
//! translation. The data files are not.

#![cfg(larp_title_data)]

/// The names the entries of `WHOLE` give their rule by (`by_hash::Rule`, which is the
/// crate's own).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    WaveWide,
    LanePairs,
    ConsoleBranches,
    WaveWideMade,
    LocalWaves,
}

const WHOLE: &[(u64, Rule)] = larp_title::expr!("crates-larp-shader-src-emit-by_hash-whole");
const STRIPPED_GONE: &[u64] = larp_title::expr!("crates-larp-shader-src-emit-by_hash-stripped_gone");

// The programs by hash and name: title data (`larp_title`).
larp_title::items!("crates-larp-shader-tests-tiled_shadows");

/// The tiled shadow variants with no code that moves values between lanes: on a host of
/// 32-lane waves, in lane pairs before any other form (`by_hash::rule_of` is `WHOLE`'s
/// first entry for the hash). Each also stays in `STRIPPED_GONE`: `emit_forms` goes on to
/// the stripped forms when lane pairs refuse a program, and those keep their marks only
/// for the programs that list names.
///
/// Only these: the form of the other tiled shadow programs is not this test's to decide.
#[test]
fn tiled_shadows_without_cross_lane_code_are_lane_pairs() {
    let programs: [(u64, &str); 11] = PROGRAMS;
    for (hash, name) in programs {
        let rule = WHOLE.iter().find(|e| e.0 == hash).map(|e| e.1);
        assert_eq!(rule, Some(Rule::LanePairs), "{name} ({hash:016x})");
        assert!(
            STRIPPED_GONE.contains(&hash),
            "{name} ({hash:016x}): its stripped form would lose its marks"
        );
    }
}
