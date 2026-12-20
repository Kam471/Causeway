//! A common texture and oracle for the translated D3D12 sample offsets
//! and the independent Metal implementation. Each case fills 32 lanes,
//! eight quads with the top-right sample next to the top-left.

pub const CASES: usize = 13;
pub const LANES: usize = 32;
pub const RESULTS: usize = CASES * LANES;
pub const MIPS: u16 = 4;
pub const SIDE: usize = 16;
pub const PITCH: usize = 64; // words per row
pub const STRIDE: usize = SIDE * PITCH;

fn texel(mip: usize, x: usize, y: usize) -> f32 {
    // Exact binary fractions. Opposite halves of a quad must compare
    // differently in the level-zero comparison case.
    let high = usize::from(mip == 0 && x >= 8) * 768;
    (high + 1 + x + y * SIDE + mip * SIDE * SIDE) as f32 / 1024.0
}

fn expected(case: usize, lane: usize) -> f32 {
    // Unbiased gradients span 2 texels on a 16x16 texture, giving mip 1.
    // An explicit level, a bias of 1 or a minimum of 2 selects mip 2.
    let level = match case {
        2 | 3 => 1,
        12 => 0,
        _ => 2,
    };
    let side = SIDE >> level;
    let x = (4 + (lane & 1)) * side / 8 - 1;
    let y = (2 + ((lane >> 1) & 1)) * side / 8 + 2;
    let value = texel(level, x, y);
    if case == 12 {
        f32::from(0.75 < value)
    } else {
        value
    }
}

/// Four mip levels, each padded to a 256-byte row and space for the
/// level-zero height. Poison the following output region with NaNs.
pub fn input() -> Vec<u32> {
    let mut words = vec![0; STRIDE * MIPS as usize + RESULTS];
    for level in 0..MIPS as usize {
        for y in 0..SIDE >> level {
            for x in 0..SIDE >> level {
                words[STRIDE * level + y * PITCH + x] = texel(level, x, y).to_bits();
            }
        }
    }
    words[STRIDE * MIPS as usize..].fill(f32::NAN.to_bits());
    words
}

/// Return the first incorrect case, lane, value and reference value.
/// A fixed-size result makes a missing or short readback impossible.
pub fn mismatch(observed: &[f32; RESULTS]) -> Option<(usize, usize, f32, f32)> {
    observed.iter().enumerate().find_map(|(i, &got)| {
        let (case, lane) = (i / LANES, i % LANES);
        let want = expected(case, lane);
        (got != want).then_some((case, lane, got, want))
    })
}

#[test]
fn the_sample_cases_distinguish_level_and_quad_position() {
    let quad = |case| [0, 1, 2, 3].map(|lane| expected(case, lane));
    assert_eq!(quad(12), [0., 1., 0., 1.]);
    assert_eq!(quad(2), quad(3));
    assert_eq!(quad(8), quad(6));
    assert_ne!(quad(8), quad(2));
    assert_ne!(quad(2)[0], quad(2)[2]);
    assert_ne!(quad(2)[0], quad(2)[1]);
}

#[test]
fn every_mip_and_result_has_a_distinct_range() {
    let data = input();
    assert_eq!(data.len(), STRIDE * MIPS as usize + RESULTS);
    assert!(
        data[STRIDE * MIPS as usize..]
            .iter()
            .all(|&w| f32::from_bits(w).is_nan())
    );
    for level in 0..MIPS as usize {
        let width = SIDE >> level;
        assert_eq!(data[level * STRIDE], texel(level, 0, 0).to_bits());
        assert_eq!(
            data[level * STRIDE + PITCH * (width - 1) + width - 1],
            texel(level, width - 1, width - 1).to_bits()
        );
        assert_eq!(data[level * STRIDE + width], 0);
    }
    let mut observed = std::array::from_fn(|i| expected(i / LANES, i % LANES));
    assert_eq!(mismatch(&observed), None);
    for i in 0..RESULTS {
        let saved = std::mem::replace(&mut observed[i], f32::NAN);
        let (case, lane, got, expected) = mismatch(&observed).unwrap();
        assert_eq!((case, lane), (i / LANES, i % LANES));
        assert!(got.is_nan());
        assert_eq!(saved, expected);
        observed[i] = saved;
    }
}
