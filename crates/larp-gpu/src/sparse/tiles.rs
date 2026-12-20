//! Contents of four 64 KiB tiles. Check every dword, including late copies
//! into a NULL slot (discarded on tier 2), and the final physical order.
//! Inspired by WinMac 9f4adbb9's CPU-visible tile experiment. These tiles
//! are GPU-only, like Causeway's large streamed geometry buffers.

pub(super) const WORDS: usize = 64 * 1024 / 4;
pub(super) const COUNT: usize = 4 * WORDS;
pub(super) const MAPS: [[Option<u32>; 4]; 4] = [
    [Some(0), Some(1), Some(2), Some(3)],
    [Some(2), None, Some(0), Some(1)],
    [Some(2), None, Some(0), Some(1)],
    [Some(3), Some(2), Some(1), Some(0)],
];

pub(super) fn requested(metal: bool, opt: Option<&str>) -> bool {
    metal && opt.map(str::trim) == Some("1")
}

pub(super) fn allowed(
    translated: bool,
    tier: i32,
    whole: bool,
    wine_override: bool,
    vendor: Option<u32>,
) -> bool {
    translated && tier >= 2 && !whole && !wine_override && !matches!(vendor, None | Some(0x10de))
}

fn word(tag: u32, index: usize) -> u32 {
    (tag << 24) | ((index % WORDS) as u32 + 1)
}

// Separate from MAPS so an incorrect permutation cannot validate itself.
// Physical page 2 gets tag 5. No page should ever have tag 6.
pub(super) fn expected(step: usize, index: usize) -> u32 {
    let tags = [[1, 2, 3, 4], [3, 0, 1, 2], [5, 0, 1, 2], [4, 5, 2, 1]];
    match tags[step][index / WORDS] {
        0 => 0,
        tag => word(tag, index),
    }
}

pub(super) fn upload(step: usize, sparse: bool) -> Vec<u32> {
    if !sparse && matches!(step, 1 | 3) {
        return (0..COUNT).map(|i| expected(step, i)).collect();
    }
    let (first, pages) = match step {
        0 => (1, 4),
        2 => (5, if sparse { 2 } else { 1 }),
        _ => (0, 0),
    };
    (0..pages * WORDS)
        .map(|i| word(first + (i / WORDS) as u32, i))
        .collect()
}

pub(super) fn matches(step: usize, data: &[u32]) -> bool {
    data.len() == COUNT
        && data
            .iter()
            .enumerate()
            .all(|(i, &x)| x == expected(step, i))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_geometry_experiment_needs_every_gate() {
        assert!(requested(true, Some(" 1 ")));
        assert!(!requested(false, Some("1")));
        for v in [None, Some("0"), Some("true"), Some("off")] {
            assert!(!requested(true, v));
        }
        for apple in [false, true] {
            for whole in [false, true] {
                for override_set in [false, true] {
                    for tier in 0..=4 {
                        for vendor in [None, Some(0x10de), Some(0x106b)] {
                            assert_eq!(
                                allowed(apple, tier, whole, override_set, vendor),
                                apple
                                    && !whole
                                    && !override_set
                                    && tier >= 2
                                    && vendor == Some(0x106b)
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn remaps_keep_physical_bytes_and_discard_the_null_write() {
        let mut pages = vec![vec![u32::MAX; WORDS]; 4];
        for (step, map) in MAPS.iter().enumerate() {
            for (&page, data) in map.iter().zip(upload(step, true).chunks_exact(WORDS)) {
                if let Some(p) = page {
                    pages[p as usize].copy_from_slice(data);
                }
            }
            let mut visible: Vec<u32> = map
                .iter()
                .flat_map(|page| page.map_or_else(|| vec![0; WORDS], |p| pages[p as usize].clone()))
                .collect();
            assert!(matches(step, &visible));
            assert!(!matches(step, &visible[..COUNT - 1]));
            for at in [
                0,
                WORDS - 1,
                WORDS,
                2 * WORDS - 1,
                2 * WORDS,
                3 * WORDS,
                COUNT - 1,
            ] {
                visible[at] ^= 1;
                assert!(!matches(step, &visible));
                visible[at] ^= 1;
            }
        }
    }

    #[test]
    fn committed_control_exercises_all_four_readbacks() {
        let mut visible = vec![0; COUNT];
        for step in 0..MAPS.len() {
            let copy = upload(step, false);
            visible[..copy.len()].copy_from_slice(&copy);
            assert!(matches(step, &visible));
        }
    }
}
