//! Copy decoded XMA from the queue's two slices at normal volume
//! (idea from VODKA fcffdc1). Keep the peak of the samples actually sent.

use std::collections::VecDeque;

#[inline]
fn copy(samples: &[i16], out: &mut [[u8; 2]]) -> i16 {
    let mut peak = 0;
    for (&sample, pair) in samples.iter().zip(out) {
        *pair = sample.to_le_bytes();
        peak = peak.max(sample.saturating_abs());
    }
    peak
}

/// Consume one block without moving the queue head for every sample.
/// A short final block is padded with silence, as in the gain path.
pub(super) fn write_block(queue: &mut VecDeque<i16>, out: &mut [u8]) -> i16 {
    let (pairs, tail) = out.as_chunks_mut::<2>();
    debug_assert!(tail.is_empty());
    let n = queue.len().min(pairs.len());
    let (first, second) = queue.as_slices();
    let (used, padding) = pairs.split_at_mut(n);
    let (a, b) = used.split_at_mut(first.len().min(n));
    let peak = copy(first, a).max(copy(second, b));
    padding.fill([0, 0]);
    queue.drain(..n);
    peak
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compare(mut queue: VecDeque<i16>) {
        let mut reference = queue.clone();
        let mut expected = [0xaa; 256];
        let mut peak = 0;
        for pair in expected.as_chunks_mut::<2>().0 {
            let value = reference.pop_front().unwrap_or_default();
            *pair = value.to_le_bytes();
            peak = peak.max(value.saturating_abs());
        }
        let mut actual = [0xa5; 256];
        assert_eq!(write_block(&mut queue, &mut actual), peak);
        assert_eq!(expected, actual);
        assert_eq!(reference, queue);
    }

    #[test]
    fn every_wrap_point_preserves_order_padding_and_unconsumed_samples() {
        for n in [0, 1, 2, 63, 127, 128, 129, 190, 254] {
            for offset in 0..256 {
                let mut q = VecDeque::with_capacity(256);
                q.resize(256, 0);
                q.drain(..offset);
                q.truncate(0);
                q.extend((0..n).map(|i| ((i * 397) ^ offset) as i16));
                compare(q);
            }
        }
    }

    #[test]
    fn peak_saturates_and_ignores_the_next_block() {
        compare(VecDeque::from([-1, 0, 1, i16::MIN, i16::MAX]));
        let mut samples = VecDeque::from([3; 129]);
        samples[128] = i16::MIN;
        let mut block = [0; 256];
        assert_eq!(write_block(&mut samples, &mut block), 3);
        assert_eq!(write_block(&mut samples, &mut block), i16::MAX);
        assert_eq!(block[..2], i16::MIN.to_le_bytes());
        assert!(block[2..].iter().all(|b| *b == 0));
    }
}
