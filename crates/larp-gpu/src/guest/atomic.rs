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
