//! A common texture and oracle for the translated D3D12 sample offsets
//! and the independent Metal implementation. Each case fills 32 lanes,
//! eight quads with the top-right sample next to the top-left.

pub const CASES: usize = 13;
pub const LANES: usize = 32;
pub const RESULTS: usize = CASES * LANES;
pub const GRADIENT_CASES: usize = 12;
pub const GRADIENT_RESULTS: usize = GRADIENT_CASES * LANES;
pub const PLAIN_GRADIENT_CASES: usize = 8;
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

// Every pair uses f32 then A16 coordinates. The G16 case with
// dy = (0, 1/2) spans eight texels and must choose mip 3 even
// with a minimum of 2. Only the last two pairs carry offsets.
fn gradient_expected(case: usize, lane: usize) -> f32 {
    let level = [1, 2, 1, 3, 1, 2][case / 2];
    let side = SIDE >> level;
    let offset = usize::from(case >= PLAIN_GRADIENT_CASES);
    let x = (4 + (lane & 1)) * side / 8 - offset;
    let y = (2 + ((lane >> 1) & 1)) * side / 8 + 2 * offset;
    texel(level, x, y)
}

/// Compare the independent coordinate and gradient formats. The smaller
/// run must also leave all disabled offset outputs untouched.
pub fn gradient_mismatch(
    observed: &[f32; GRADIENT_RESULTS],
    offsets: bool,
) -> Option<(usize, usize, f32, f32)> {
    observed.iter().enumerate().find_map(|(i, &got)| {
        let (case, lane) = (i / LANES, i % LANES);
        if !offsets && case >= PLAIN_GRADIENT_CASES {
            return (!got.is_nan()).then_some((case, lane, got, f32::NAN));
        }
        let want = gradient_expected(case, lane);
        (got != want).then_some((case, lane, got, want))
    })
}

#[test]
fn explicit_gradients_change_mips_and_preserve_each_coordinate() {
    let mut results = std::array::from_fn(|i| gradient_expected(i / LANES, i % LANES));
    assert_eq!(gradient_mismatch(&results, true), None);
    assert!(gradient_mismatch(&results, false).is_some());
    for i in 0..GRADIENT_RESULTS {
        assert_eq!(results[i], results[i ^ LANES]);
        let saved = std::mem::replace(&mut results[i], f32::NAN);
        let (case, lane, _, _) = gradient_mismatch(&results, true).unwrap();
        assert_eq!(i, case * LANES + lane);
        results[i] = saved;
    }
    assert_eq!(results[6 * LANES], texel(3, 1, 0));
    assert_eq!(results[8 * LANES], texel(1, 3, 4));
    results[PLAIN_GRADIENT_CASES * LANES..].fill(f32::NAN);
    assert_eq!(gradient_mismatch(&results, false), None);
}

/// The first texel of a gather footprint along one axis at the console's
/// hardware rounding: exact product `u * size`, then rounded to 1/512 of a
/// texel half up (WinMac 9f4adbb9). NaN reads as zero and coordinates clamp
/// to [-2, 2].
pub fn gather_first(u: f32, size: u32) -> i32 {
    let u = if u.is_nan() { 0.0 } else { u.clamp(-2.0, 2.0) };
    (((f64::from(u) * f64::from(size) * 512.0).floor() as i64 - 255) >> 9) as i32
}

/// Expected four values of `image_gather4_l` / `image_gather4_l_o` from
/// the common sampling texture, in the gather's order:
/// `(u0,v1) (u1,v1) (u1,v0) (u0,v0)`.
pub fn gather_values(level: u32, u: f32, v: f32, offset: [i32; 2]) -> [f32; 4] {
    let side = SIDE >> level;
    let x = gather_first(u, side as u32) + offset[0];
    let y = gather_first(v, side as u32) + offset[1];
    let last = side as i32 - 1;
    let at = |x: i32, y: i32| {
        texel(
            level as usize,
            x.clamp(0, last) as usize,
            y.clamp(0, last) as usize,
        )
    };
    [at(x, y + 1), at(x + 1, y + 1), at(x + 1, y), at(x, y)]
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
fn gather_positions_use_the_exact_product_and_half_texel_rounding() {
    // 4.499/16 lands just below 4.5: the old f32 path chose texel 3.
    let u = f32::from_bits(0x3e8f_f800);
    let v = f32::from_bits(0x3ecf_f800);
    assert_eq!(gather_first(u, 16), 4);
    assert_eq!(((u * 16.0) - 0.5).floor() as i32, 3);
    assert_eq!(gather_first(f32::NAN, 16), -1);
    assert_eq!(gather_first(4.0, 16), 31);
    assert_eq!(gather_first(-4.0, 16), -33);
    assert_eq!(
        gather_values(0, u, v, [0, 0]),
        [
            texel(0, 4, 7),
            texel(0, 5, 7),
            texel(0, 5, 6),
            texel(0, 4, 6),
        ]
    );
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
