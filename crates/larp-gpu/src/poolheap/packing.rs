//! First-fit alias packing. Members are already ordered by descending size
//! with a deterministic address tie-break. Neither path changes their order,
//! page permissions, allowed overlap or the set of candidate starts.
type Occupant = (u64, u64, usize); // [start, end), member

pub(super) struct Layout {
    pub(super) placed: Vec<Vec<Occupant>>,
    pub(super) offsets: Vec<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mode {
    Scan,
    Sweep,
    Verify,
}

impl Mode {
    pub(super) fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some(s)
                if ["0", "off", "false", "no"]
                    .iter()
                    .any(|v| s.eq_ignore_ascii_case(v)) =>
            {
                Self::Scan
            }
            Some(s) if s.eq_ignore_ascii_case("verify") => Self::Verify,
            _ => Self::Sweep,
        }
    }
}

/// The original search. Only zero and aligned ends of earlier members are candidates.
fn scan(
    there: &[Occupant],
    ends: &[u64],
    size: u64,
    align: u64,
    allow: impl Fn(usize) -> u64,
) -> u64 {
    ends.iter()
        .map(|&end| end.next_multiple_of(align))
        .find(|&at| {
            there.iter().all(|&(from, to, j)| {
                to <= at || from >= at + size || to.min(at + size) - from.max(at) <= allow(j)
            })
        })
        .unwrap_or(0)
}

/// Sweep occupants by start. If a candidate overlaps [from, to) by
/// more than allowed, moving right cannot fix it before to - allowed.
/// Skip all those failed candidates at once. A partial overlap that fits
/// on the left may cease to fit later: remember the first such occupant
/// and recheck it whenever we move. Everything earlier is safe forever.
fn sweep(
    there: &[Occupant],
    ends: &[u64],
    size: u64,
    align: u64,
    allow: impl Fn(usize) -> u64,
) -> u64 {
    let mut at = 0;
    let mut next = 0;
    let mut revisit = None;
    while let Some(&(from, to, j)) = there.get(next) {
        if from >= at + size {
            break;
        }
        let pos = next;
        next += 1;
        if to <= at {
            continue;
        }
        let allowed = allow(j);
        if allowed >= size.min(to - from) || at >= to - allowed {
            continue;
        }
        // The two tests above leave only the left edge and a conflict.
        if at + size <= from + allowed {
            revisit.get_or_insert(pos);
            continue;
        }
        at = if allowed == 0 {
            // 'to' is itself a candidate before rounding.
            to.next_multiple_of(align)
        } else {
            // Round the lower bound down *exclusively*. The first end
            // above this aligned point rounds to the first valid candidate
            // for this occupant. It can never be later than 'to' rounded up.
            let last_bad = (to - allowed - 1) / align * align;
            ends[ends.partition_point(|&end| end <= last_bad)].next_multiple_of(align)
        };
        if let Some(start) = revisit.take() {
            next = start;
        }
    }
    at
}

pub(super) fn pack(
    order: &[usize],
    heaps: usize,
    dimensions: impl Fn(usize) -> (usize, u64, u64),
    allowance: impl Fn(usize, usize) -> u64,
    fast: bool,
) -> Layout {
    let mut placed = vec![Vec::<Occupant>::new(); heaps];
    let mut ends: Vec<Vec<u64>> = vec![vec![0]; heaps];
    let mut offsets = vec![0; order.len()];
    for &i in order {
        let (heap, size, align) = dimensions(i);
        let there = &mut placed[heap];
        let ends = &mut ends[heap];
        let allow = |j| allowance(i, j);
        let at = if fast {
            sweep(there, ends, size, align, allow)
        } else {
            scan(there, ends, size, align, allow)
        };
        offsets[i] = at;
        let end = at + size;
        if fast {
            let spot = there.partition_point(|&(from, _, _)| from <= at);
            there.insert(spot, (at, end, i));
        } else {
            there.push((at, end, i));
        }
        if let Err(spot) = ends.binary_search(&end) {
            ends.insert(spot, end);
        }
    }
    Layout { placed, offsets }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_search_is_still_available() {
        assert_eq!(Mode::parse(None), Mode::Sweep);
        for value in ["no", "0", " OFF ", "False"] {
            assert_eq!(Mode::parse(Some(value)), Mode::Scan);
        }
        assert_eq!(Mode::parse(Some("verify")), Mode::Verify);
    }

    #[test]
    fn a_partial_fit_can_conflict_after_the_next_jump() {
        // Size 10 initially fits across the first start (overlap 4 <= 5).
        // Another member forces it to 12, where [6,28) must be checked again.
        let there = [(6, 28, 0), (7, 12, 1), (32, 39, 2)];
        let allow = |j: usize| [5, 0, 20][j];
        assert_eq!(scan(&there, &[0, 12, 28, 39], 10, 4, allow), 28);
        assert_eq!(sweep(&there, &[0, 12, 28, 39], 10, 4, allow), 28);
    }

    #[test]
    fn rounding_can_make_an_earlier_end_the_first_valid_choice() {
        let there = [(0, 28, 0), (0, 13, 1)];
        let allow = |j: usize| [12, u64::MAX][j];
        // 16 bytes overlap at 0, but we can overlap 12 bytes at 16.
        assert_eq!(sweep(&there, &[0, 13, 28], 16, 8, allow), 16);
    }

    fn advance(seed: &mut u64) -> u64 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *seed >> 32
    }

    fn fixture(n: usize, heaps: usize, mut seed: u64) -> (Vec<(usize, u64, u64)>, Vec<u64>) {
        let dimensions: Vec<_> = (0..n)
            .map(|_| {
                (
                    advance(&mut seed) as usize % heaps,
                    advance(&mut seed) % 500 + 1,
                    1 << (advance(&mut seed) % 6),
                )
            })
            .collect();
        let mut limits = vec![0; n * n];
        for i in 0..n {
            for j in 0..i {
                let cap = match advance(&mut seed) % 8 {
                    1 => u64::MAX,
                    2..=4 => advance(&mut seed) % dimensions[i].1.min(dimensions[j].1),
                    _ => 0,
                };
                limits[i * n + j] = cap;
                limits[j * n + i] = cap;
            }
        }
        (dimensions, limits)
    }

    #[test]
    fn offsets_match_even_with_mixed_alignment_sharing_and_separate_heaps() {
        for seed in 0..768 {
            let n = seed % 50;
            let heaps = if seed % 3 == 0 { 3 } else { 1 };
            let (sizes, limits) = fixture(n, heaps, seed as u64);
            let mut order: Vec<_> = (0..n).collect();
            if seed % 2 == 0 {
                order.sort_by_key(|&i| std::cmp::Reverse(sizes[i].1));
            }
            let run = |fast| pack(&order, heaps, |i| sizes[i], |i, j| limits[i * n + j], fast);
            let result = run(true);
            assert_eq!(run(false).offsets, result.offsets, "case {seed}");
            for heap in &result.placed {
                for (k, &(a, b, i)) in heap.iter().enumerate() {
                    assert_eq!(a % sizes[i].2, 0);
                    for &(x, y, j) in &heap[..k] {
                        assert!(b.min(y).saturating_sub(a.max(x)) <= limits[i * n + j]);
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "local microbenchmark, synthetic layouts"]
    fn compare_packing_cost() {
        use std::hint::black_box;
        use std::time::Instant;
        let n = 640;
        let (dims, shared) = fixture(n, 1, 123);
        let mut order: Vec<_> = (0..n).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(dims[i].1));
        for limits in [&vec![0; n * n], &shared] {
            let run = |fast| pack(&order, 1, |i| dims[i], |i, j| limits[i * n + j], fast);
            assert_eq!(run(false).offsets, run(true).offsets);
            let mut times = [Vec::new(), Vec::new()];
            for trial in 0..20 {
                for fast in [trial % 2 == 1, trial % 2 == 0] {
                    let start = Instant::now();
                    black_box(run(fast));
                    times[usize::from(fast)].push(start.elapsed().as_micros());
                }
            }
            eprintln!(
                "640 synthetic members, middle pair of 20 runs [scan, sweep] in us: {:?}",
                times.map(|mut v| {
                    v.sort_unstable();
                    (v[9] + v[10]) / 2
                })
            );
        }
    }
}
