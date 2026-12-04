//! What the title's named compute passes read and write: the format, size and
//! bind place of each texture or buffer in their descriptor tables, logged once
//! a second per pass (`VICTORY_PASS_PROBE`, off by default; off: nothing runs).
//!
//! Why: DLSS Ray Reconstruction (docs/rr-plan.md, stage 1) needs separate
//! normals, roughness, diffuse and specular albedo and a noisy reflection colour
//! at the render size. Nothing in the repository describes the title's G-buffer,
//! and the reflection passes read it. One drive with this on says whether those
//! textures exist and in which formats, before any RR code is written. It logs
//! no pixels and no hashes: passes are picked and named by the words of their
//! names in the container (as `crate::ambient::role` does), with any run of
//! eight or more hex digits cut from the name.
//!
//! `VICTORY_PASS_PROBE=1`: compute passes whose name holds one of [`DEFAULT_WORDS`].
//! `VICTORY_PASS_PROBE=<word>,<word>,...`: those words instead (case as in the
//! name). At most [`MOST_PASSES`] distinct passes are logged.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Words of the reflection, denoise and G-buffer passes' names, a guess at
/// what the title calls them: the first drive's log shows which match.
pub(crate) const DEFAULT_WORDS: &[&str] =
    &["Reflect", "Specular", "Denois", "Temporal", "RayMiss", "RayHit", "GBuffer", "Normal", "Rough", "Albedo"];

/// Distinct passes logged, at most.
pub(crate) const MOST_PASSES: usize = 64;

/// The words asked for, or none (off).
fn words() -> &'static [String] {
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    WORDS.get_or_init(|| parse_words(std::env::var("VICTORY_PASS_PROBE").ok().as_deref()))
}

/// `VICTORY_PASS_PROBE`'s value: unset, empty or `0` none; `1` [`DEFAULT_WORDS`];
/// else its comma-separated words. Pure.
pub(crate) fn parse_words(value: Option<&str>) -> Vec<String> {
    match value.map(str::trim) {
        None | Some("") | Some("0") => Vec::new(),
        Some("1") => DEFAULT_WORDS.iter().map(|w| (*w).to_owned()).collect(),
        Some(list) => list.split(',').map(str::trim).filter(|w| !w.is_empty()).map(str::to_owned).collect(),
    }
}

/// Whether the probe is on.
pub(crate) fn on() -> bool {
    !words().is_empty()
}

/// The name a compute container is probed under, if one of the words is in
/// it: the identifier around the first match (letters, digits and `_`), with
/// runs of eight or more hex digits cut. `None` with the probe off.
pub(crate) fn pass_name(container: &[u8]) -> Option<&'static str> {
    if !on() {
        return None;
    }
    let name = name_with(container, words())?;
    // Leaked once per distinct name; at most MOST_PASSES are kept.
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(n) = names.iter().find(|n| **n == name) {
        return Some(n);
    }
    if names.len() >= MOST_PASSES {
        return None;
    }
    let leaked: &'static str = Box::leak(name.into_boxed_str());
    names.push(leaked);
    Some(leaked)
}

/// [`pass_name`]'s rule over `words`. Pure.
pub(crate) fn name_with(container: &[u8], words: &[String]) -> Option<String> {
    let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    for word in words {
        let w = word.as_bytes();
        if w.is_empty() {
            continue;
        }
        let Some(at) = container.windows(w.len()).position(|x| x == w) else { continue };
        let mut start = at;
        while start > 0 && ident(container[start - 1]) {
            start -= 1;
        }
        let mut end = at + w.len();
        while end < container.len() && ident(container[end]) {
            end += 1;
        }
        let raw = std::str::from_utf8(&container[start..end]).ok()?;
        return Some(without_hashes(raw));
    }
    None
}

/// `name` with every `_`-separated part of eight or more hex digits left out.
/// Pure.
pub(crate) fn without_hashes(name: &str) -> String {
    name.split('_')
        .filter(|part| !(part.len() >= 8 && part.bytes().all(|b| b.is_ascii_hexdigit())))
        .collect::<Vec<_>>()
        .join("_")
}

/// Whether `name` is due a line now (once a second each).
pub(crate) fn due(name: &'static str) -> bool {
    static LAST: Mutex<Option<HashMap<&'static str, Instant>>> = Mutex::new(None);
    let now = Instant::now();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let map = last.get_or_insert_with(HashMap::new);
    match map.get(name) {
        Some(t) if now.duration_since(*t) < Duration::from_secs(1) => false,
        _ => {
            map.insert(name, now);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_off_unless_asked() {
        assert!(parse_words(None).is_empty());
        assert!(parse_words(Some("")).is_empty());
        assert!(parse_words(Some("0")).is_empty());
        assert_eq!(parse_words(Some("1")).len(), DEFAULT_WORDS.len());
        assert_eq!(parse_words(Some(" Reflect , ,Denois ")), ["Reflect", "Denois"]);
    }

    #[test]
    fn a_pass_is_named_by_its_identifier_without_hashes() {
        let words = parse_words(Some("Reflect,Temporal"));
        let container = b"\0\0xyz CS_SSR_ReflectionResolve_0123abcd_Wrapped\0more";
        assert_eq!(name_with(container, &words).as_deref(), Some("CS_SSR_ReflectionResolve_Wrapped"));
        assert_eq!(name_with(b"CS_Blur_Temporal", &words).as_deref(), Some("CS_Blur_Temporal"));
        assert_eq!(name_with(b"CS_Nothing_Here", &words), None);
        assert_eq!(without_hashes("CS_A_deadbeef00_B_abc"), "CS_A_B_abc", "short hex parts stay");
    }
}
