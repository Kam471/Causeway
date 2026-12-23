//! Shared-exponent RGB as read from DXGI R9G9B9E5_SHAREDEXP or Metal
//! RGB9E5Float. These textures have no alpha channel.

/// Unpack a little-endian texel into its default shader components. The
/// nine-bit integers use the same power of two, with a bias of 15 and
/// nine fractional bits. Even the smallest nonzero result is normal f32.
pub fn unpack(word: u32) -> [f32; 4] {
    let scale = f32::from_bits(((word >> 27) + (127 - 15 - 9)) << 23);
    let component = |shift: u32| ((word >> shift) & 511) as f32 * scale;
    [component(0), component(9), component(18), 1.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_lowest_channel_order_and_maximum() {
        assert_eq!(unpack(0), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(unpack(1), [2f32.powi(-24), 0.0, 0.0, 1.0]);
        assert_eq!(
            unpack((16 << 27) | (128 << 18) | (256 << 9) | 384),
            [1.5, 1.0, 0.5, 1.0]
        );
        assert_eq!(unpack(u32::MAX), [65408.0, 65408.0, 65408.0, 1.0]);
    }

    #[test]
    fn every_mantissa_and_exponent_is_exact() {
        for e in 0..32 {
            for m in 0..512 {
                let x = m as f64 * 2f64.powi(e as i32 - 24);
                let v = unpack((e << 27) | (m << 18) | (m << 9) | m);
                assert!(v[..3].iter().all(|&c| f64::from(c) == x));
                assert_eq!(v[3], 1.0);
            }
        }
    }
}
