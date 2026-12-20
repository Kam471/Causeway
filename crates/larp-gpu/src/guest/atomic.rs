//! CPU reference for the image atomic probe. A correct adapter can serialize
//! contenders in any order. Check the sets of old values as well as the
//! texture itself, so dropped stores and a broken return path are distinct.
pub(super) const COLUMNS: usize = 8;
pub(super) const ROWS: usize = 3;
pub(super) const THREADS: usize = 256;
const LANES: usize = THREADS / COLUMNS;
const STEP: u64 = 0x1_8000_0003;

fn key(tid: usize) -> u64 {
    // The high word crosses the sign bit, and the low word counts down.
    ((0x7fff_ff80 + tid as u64) << 32) | u64::from(!(tid as u32))
}

/// The last dword counts skipped writes. No lock may still be owned when
/// the GPU has completed the dispatch. Do not assume mapped alignment.
pub(super) fn released(words: &[u8]) -> Result<(), String> {
    let Some((table, count)) = words.split_last_chunk::<4>() else {
        return Err("missing image lock counter".into());
    };
    let abandoned = u32::from_le_bytes(*count);
    let held = table.chunks_exact(4).filter(|word| *word != [0; 4]).count();
    if abandoned == 0 && held == 0 && !table.is_empty() && table.len().is_multiple_of(4) {
        Ok(())
    } else {
        Err(format!(
            "64-bit image update failure, {abandoned} skipped updates and {held} locks still held"
        ))
    }
}

#[test]
fn abandoned_updates_and_still_locked_words_are_distinct_failures() {
    assert!(released(&[0; 4]).is_err());
    assert!(released(&[0; 10]).is_err());
    released(&[0; 12]).unwrap();
    let mut words = [0; 12];
    words[8] = 8;
    assert!(
        released(&words)
            .unwrap_err()
            .contains("8 skipped updates and 0 locks")
    );
    words[1] = 1;
    words[6] = 2;
    assert!(released(&words).unwrap_err().contains("2 locks still held"));
}

pub(super) fn verify(
    image: &[[u64; COLUMNS]; ROWS],
    results: &[[u64; 2]; THREADS],
) -> Result<(), String> {
    for x in 0..COLUMNS {
        let threads = || (x..THREADS).step_by(COLUMNS);
        if image[0][x] != STEP * LANES as u64 {
            return Err(format!("64-bit image add mismatch in column {x}"));
        }
        let mut adds: Vec<_> = threads().map(|i| results[i][0]).collect();
        adds.sort_unstable();
        if adds
            .iter()
            .enumerate()
            .any(|(i, &old)| old != i as u64 * STEP)
        {
            return Err(format!(
                "64-bit image add returned wrong values in column {x}"
            ));
        }
        if image[1][x] != key(x + THREADS - COLUMNS) {
            return Err(format!(
                "64-bit image unsigned maximum mismatch in column {x}"
            ));
        }
        let winner = image[2][x];
        let Some(first) = threads().find(|&i| key(i) == winner) else {
            return Err(format!(
                "64-bit image compare/exchange mismatch in column {x}"
            ));
        };
        if threads().any(|i| results[i][1] != if i == first { 0 } else { winner }) {
            return Err(format!(
                "64-bit image compare/exchange returned wrong values in column {x}"
            ));
        }
    }
    Ok(())
}

#[test]
fn accepts_different_orders_but_rejects_partial_and_torn_results() {
    let mut image = [[0; COLUMNS]; ROWS];
    let mut results = [[0; 2]; THREADS];
    assert!(verify(&image, &results).is_err());
    for i in (0..THREADS).rev() {
        let x = i % COLUMNS;
        results[i] = [image[0][x], image[2][x]];
        image[0][x] += STEP;
        image[1][x] = image[1][x].max(key(i));
        if image[2][x] == 0 {
            image[2][x] = key(i);
        }
    }
    verify(&image, &results).unwrap();
    for row in 0..ROWS {
        let mut wrong = image;
        wrong[row][3] ^= 1 << 32;
        assert!(verify(&wrong, &results).is_err());
    }
    for word in 0..2 {
        let mut wrong = results;
        wrong[1][word] = 0;
        assert!(verify(&image, &wrong).is_err());
    }
    // Move the winner into the middle and require only its old value to be zero.
    image[2][0] = key(128);
    for i in (0..THREADS).step_by(COLUMNS) {
        results[i][1] = if i == 128 { 0 } else { key(128) };
    }
    verify(&image, &results).unwrap();
    results[0][1] = 0;
    assert!(verify(&image, &results).is_err());
}
