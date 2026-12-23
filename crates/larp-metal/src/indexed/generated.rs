//! Plan the GPU-side conversion without inspecting the live count or records.
//! The source and index lengths are known at encoding time. The GPU writes
//! one safe indirect slot and one result word for every source slot, even
//! when the count drops, so the host never needs to read the count first.

use super::{Geometry, IndexedBatch, Indices, scene};
use anyhow::{Result, ensure};

pub(super) const LANES: usize = 32;
pub(super) const RECORDS: usize = 13;
pub(super) const STRIDE: usize = 32;
pub(super) const SOURCE: usize = RECORDS * STRIDE;
pub(super) const OUTPUT: usize = RECORDS * IndexedBatch::STRIDE;
pub(super) const STATUS: usize = RECORDS * size_of::<u32>();

/// Matches the constant buffer in draw.metal. Keep every byte offset
/// representable without requiring 64-bit operations on the GPU.
pub(super) fn limits(
    source_bytes: usize,
    stride: usize,
    slots: usize,
    max_count: u32,
    geometry: &Geometry<'_>,
) -> Result<[u32; 7]> {
    ensure!(slots > 0, "empty Metal dispatch");
    ensure!(
        stride >= IndexedBatch::STRIDE && stride.is_multiple_of(4),
        "invalid Metal argument stride"
    );
    let required = (slots - 1)
        .checked_mul(stride)
        .and_then(|x| x.checked_add(IndexedBatch::STRIDE));
    ensure!(
        required.is_some_and(|n| n <= source_bytes && u32::try_from(n).is_ok()),
        "Metal argument range exceeds buffer or address limit"
    );
    let width = geometry.format.width();
    let bytes = u32::try_from(geometry.indices.len())?;
    Ok([
        u32::try_from(stride / 4)?,
        max_count.min(u32::try_from(slots)?),
        bytes / width as u32,
        width as u32,
        geometry.vertices,
        geometry.instances,
        u32::try_from(slots)?,
    ])
}

/// The last index stresses unsigned overflow with a positive base. It
/// belongs only to a validation case and is never drawn.
pub(super) fn append_boundary(indices: &mut Vec<u8>, format: Indices) {
    indices.extend_from_slice(&u32::MAX.to_le_bytes()[..format.width()]);
}

pub(super) fn plan(indices: &[u8], format: Indices, reversed: bool) -> Result<[u32; 7]> {
    let maximum = if reversed { RECORDS - 1 } else { RECORDS };
    limits(
        SOURCE,
        STRIDE,
        RECORDS,
        maximum as u32,
        &Geometry {
            indices,
            format,
            vertices: scene::POSITIONS.len() as u32,
            instances: scene::COLOURS.len() as u32,
        },
    )
}

/// Compare the GPU conversion with the independently constructed CPU batch.
/// 1 = emitted, 2 = empty, 3 = range rejected, 4 = invalid vertex, 0 = inactive.
pub(super) fn verify(batch: &IndexedBatch, result: &[u8], status: &[u32]) -> Result<()> {
    const EXPECTED: [u32; RECORDS] = [1, 1, 1, 1, 2, 2, 3, 3, 4, 4, 4, 3, 0];
    ensure!(
        status == EXPECTED,
        "GPU argument status mismatch: {status:?}"
    );
    let reference = batch.bytes();
    ensure!(
        result.len() == OUTPUT
            && result.starts_with(reference)
            && result[reference.len()..].iter().all(|b| *b == 0),
        "GPU-generated draw arguments differ from checked CPU records"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planning_rejects_incomplete_slots_and_address_overflow_without_reading_count() {
        let geometry = Geometry {
            indices: &[0; 31],
            format: Indices::U16,
            vertices: 5,
            instances: 6,
        };
        let make = |bytes, stride, slots| limits(bytes, stride, slots, u32::MAX, &geometry);
        assert_eq!(make(52, 32, 2).unwrap(), [8, 2, 15, 2, 5, 6, 2]);
        for (bytes, stride, slots) in [
            (0, 20, 0),
            (51, 32, 2),
            (52, 18, 2),
            (52, 22, 2),
            (usize::MAX, 32, usize::MAX),
            (usize::MAX, 20, u32::MAX as usize),
        ] {
            assert!(make(bytes, stride, slots).is_err());
        }
        assert_eq!(limits(52, 32, 2, 0, &geometry).unwrap()[1], 0);
        assert_eq!(STATUS, 52);
        assert_eq!(LANES, 32);
    }

    #[test]
    fn both_widths_check_emitted_commands_status_and_zeroed_tail() {
        for format in [Indices::U16, Indices::U32] {
            let (mut indices, batch) = scene::batch(format).unwrap();
            append_boundary(&mut indices, format);
            for reverse in [false, true] {
                let bounds = plan(&indices, format, reverse).unwrap();
                assert_eq!(bounds[1], if reverse { 12 } else { 13 });
                assert_eq!(bounds[2], 15);
            }
            let mut status = [1, 1, 1, 1, 2, 2, 3, 3, 4, 4, 4, 3, 0];
            let mut output = [0; OUTPUT];
            output[..batch.bytes().len()].copy_from_slice(batch.bytes());
            verify(&batch, &output, &status).unwrap();
            status[8] = 1;
            assert!(verify(&batch, &output, &status).is_err());
            status[8] = 4;
            output[OUTPUT - 1] = 8;
            assert!(verify(&batch, &output, &status).is_err());
            output[OUTPUT - 1] = 0;
            output[4] ^= 1;
            assert!(verify(&batch, &output, &status).is_err());
        }
    }
}
