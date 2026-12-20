//! Exercise the translator's existing node tests with independently chosen
//! geometry. Each lane sees a different pair of triangle and box nodes.
use super::{Case, Output, dispatch};
use crate::rt::{RootShape, helpers};
use anyhow::{Context, Result};
use windows::Win32::Graphics::Direct3D12::ID3D12Device;

const LANES: usize = 64;

// All coordinates here are exact, normal binary16 numbers, zero or NaN.
fn half(x: f32) -> u32 {
    if x.is_nan() {
        return 0x7e00;
    }
    if x == 0. {
        return 0;
    }
    let bits = x.to_bits();
    let exponent = (bits >> 23) & 255;
    assert!((113..=142).contains(&exponent));
    assert_eq!(bits & 8191, 0);
    ((bits >> 16) & 0x8000) | ((exponent - 112) << 10) | ((bits >> 13) & 1023)
}

fn record(lane: usize) -> ([u32; 64], [u32; 12]) {
    use larp_shader::bvh::{MISS, NONE, TRIANGLE_VERTICES};
    let mut data = [0u32; 64];
    let mut expected = [NONE; 12];
    // Rotate the geometry and the ray together. In their local coordinates
    // the ray is parallel to Z, and |direction.z| == 1.
    let rotate = |mut xyz: [f32; 3]| {
        xyz.rotate_right((lane / 2) % 3);
        xyz
    };
    let sign = if lane & 8 == 0 { 1. } else { -1. };
    let kind = lane / 16;
    let full = lane & 1 != 0;
    let case = (lane / 2 + lane / 16) % 8;
    let (x, y) = match case {
        1 => (0.25, 1.25),
        2 => (1.5, 1.5), // outside the triangle
        5 => (1., 1.),   // exactly on its hypotenuse
        _ => (0.5, 0.5),
    };
    let extent = match case {
        6 => 1.,
        7 => 5.,
        _ => 8.,
    };
    data[0] = kind as u32;
    data[1] = if full { 5 } else { 4 };
    data[2] = f32::to_bits(extent);
    for (i, vector) in [
        [x, y, 0.],
        [0., 0., sign],
        [f32::INFINITY, f32::INFINITY, sign],
    ]
    .into_iter()
    .enumerate()
    {
        data[3 + 3 * i..6 + 3 * i].copy_from_slice(&rotate(vector).map(f32::to_bits));
    }
    let z = if case == 3 { -3. * sign } else { 3. * sign };
    let mut triangle = [[0., 0., z], [2., 0., z], [0., 2., z]];
    if case == 4 {
        triangle[2] = triangle[1];
    }
    for (index, p) in TRIANGLE_VERTICES[kind].into_iter().zip(triangle) {
        let at = 16 + 3 * index as usize;
        data[at..at + 3].copy_from_slice(&rotate(p).map(f32::to_bits));
    }
    data[31] = (1 | (2 << 2)) << (8 * kind);
    // Projected area is 4. Reversing the ray flips the winding. The
    // unnormalized hit is 3 units ahead, with weights x/2 and y/2.
    // Node tests return t even beyond extent; the walker rejects it later.
    let hit = if matches!(case, 2..=4) {
        MISS
    } else {
        [-12. * sign, -4. * sign, -2. * x * sign, -2. * y * sign]
    };
    expected[8..].copy_from_slice(&hit.map(f32::to_bits));

    // Child 2 is off-axis. Child 3 is disabled on a subset of lanes.
    // The other intervals start at distances 5, 1 and 3. Equality with
    // the ray's upper bound must fail. Some origins lie on a box face.
    let mut coords = Vec::with_capacity(24);
    let mut accepted = Vec::new();
    for (i, entry) in [5., 1., 2., 3.].into_iter().enumerate() {
        let code = 10 + 4 * lane as u32 + i as u32;
        data[32 + i] = code;
        let disabled = i == 3 && case == 2;
        let left = if i == 2 {
            3.
        } else if case == 0 {
            0.5
        } else {
            0.
        };
        let right = if i == 2 { 5. } else { 2. };
        let near = entry * sign;
        let far = (entry + 1.) * sign;
        let mut lo = rotate([left, 0., near.min(far)]);
        let hi = rotate([right, 2., near.max(far)]);
        if disabled {
            lo[0] = f32::NAN;
        }
        coords.extend(lo);
        coords.extend(hi);
        if !disabled && i != 2 && entry < extent {
            accepted.push((entry, code));
            expected[4 + i] = code;
        }
    }
    accepted.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (i, (_, code)) in accepted.into_iter().enumerate() {
        expected[i] = code;
    }
    if full {
        for (slot, value) in data[36..].iter_mut().zip(coords) {
            *slot = value.to_bits();
        }
    } else {
        for (slot, pair) in data[36..].iter_mut().zip(coords.chunks_exact(2)) {
            *slot = half(pair[0]) | (half(pair[1]) << 16);
        }
    }
    (data, expected)
}

fn case() -> Case<()> {
    let mut rays = Vec::new();
    let mut expected = Vec::new();
    for i in 0..LANES {
        let (input, result) = record(i);
        rays.extend(input);
        expected.extend(result);
    }
    Case {
        kernel: (),
        constants: vec![256, 64, 128, 48],
        groups: [1, 1],
        inputs: vec![rays],
        outputs: vec![Output::filled(expected)],
    }
}

pub(crate) fn software(device: &ID3D12Device) -> Result<()> {
    let mut bytes =
        larp_shader::emit::software_ray_program().context("translate ray node tests")?;
    crate::d3dmetal::Backend::D3DMetal
        .identify_shader(&mut bytes)
        .map_err(anyhow::Error::msg)?;
    let shape = RootShape {
        constants: 4,
        srvs: 1,
        uavs: 1,
    };
    let pass = helpers::create(device, &shape, &bytes, larp_shader::emit::ROOT_CBV_SPACE)?;
    dispatch(device, &case(), pass).context("check software ray traversal")?;
    println!(
        "D3D12: software ray traversal matched all {LANES} rays and {} results.",
        LANES * 12
    );
    Ok(())
}

#[test]
fn every_triangle_kind_covers_half_and_full_boxes_in_both_directions() {
    assert_eq!(half(0.5), 0x3800);
    assert_eq!(half(-6.), 0xc600);
    for kind in 0..4 {
        let group = (16 * kind..16 * kind + 16).map(record).collect::<Vec<_>>();
        for box_kind in [4, 5] {
            let rows = group.iter().filter(|(ray, _)| ray[1] == box_kind);
            assert_eq!(rows.clone().count(), 8);
            assert!(rows.clone().any(|(_, out)| out[0] == u32::MAX));
            assert!(rows.clone().any(|(_, out)| out[9] == (-4.0f32).to_bits()));
            assert!(rows.clone().any(|(_, out)| out[9] == 4f32.to_bits()));
            assert!(
                rows.clone()
                    .any(|(_, out)| out[8] == f32::INFINITY.to_bits())
            );
        }
    }
}
