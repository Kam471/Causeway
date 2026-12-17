//! Group adjacent retirements for the same submission (Darner #930, #274).
//! Enqueue order matters for completion actions. Two threads can obtain
//! stamps in one order and acquire the lock in another. Keep separate runs
//! even for the same stamp if another submission arrived between them.

use std::sync::{Mutex, OnceLock};

pub(super) fn queue<T>() -> Mutex<Queue<T>> {
    static GROUPED: OnceLock<bool> = OnceLock::new();
    let grouped =
        *GROUPED.get_or_init(|| enabled(std::env::var("LARP_RETIRE_GROUPS").ok().as_deref()));
    Mutex::new(Queue::new(grouped))
}

fn enabled(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        )
    })
}

pub(super) enum Queue<T> {
    Flat(Vec<(u64, T)>),
    Grouped {
        runs: Vec<Vec<(u64, T)>>,
        len: usize,
    },
}

impl<T> Queue<T> {
    fn new(grouped: bool) -> Self {
        if grouped {
            Self::Grouped {
                runs: Vec::new(),
                len: 0,
            }
        } else {
            Self::Flat(Vec::new())
        }
    }

    pub(super) fn len(&self) -> usize {
        match self {
            Self::Flat(v) => v.len(),
            Self::Grouped { len, .. } => *len,
        }
    }

    pub(super) fn push(&mut self, entry: (u64, T)) {
        match self {
            Self::Flat(v) => v.push(entry),
            Self::Grouped { runs, len } => {
                if let Some(last) = runs.last_mut().filter(|run| run[0].0 == entry.0) {
                    last.push(entry);
                } else {
                    // Start at the size a normal Vec::push uses for these
                    // entries. Exact-size singletons reallocate on entry 2.
                    let mut run = Vec::with_capacity(4);
                    run.push(entry);
                    runs.push(run);
                }
                *len += 1;
            }
        }
    }

    /// Move ready entries out without dropping any object under the lock.
    /// The common single ready run gives its allocation directly to the
    /// caller. Waiting runs never move or copy their individual entries.
    pub(super) fn take_ready(&mut self, finished: u64) -> Vec<(u64, T)> {
        match self {
            Self::Flat(v) => {
                if v.is_empty() {
                    return Vec::new();
                }
                let (done, keep) = std::mem::take(v).into_iter().partition(|e| e.0 <= finished);
                *v = keep;
                done
            }
            Self::Grouped { runs, len } => {
                let mut ready = runs.extract_if(.., |run| run[0].0 <= finished);
                let Some(mut done) = ready.next() else {
                    return Vec::new();
                };
                for mut run in ready {
                    done.append(&mut run);
                }
                *len -= done.len();
                done
            }
        }
    }

    #[cfg(test)]
    pub(super) fn clear(&mut self) {
        *self = Self::new(matches!(self, Self::Grouped { .. }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_runs_keep_enqueue_order_and_counts() {
        let mut q = Queue::new(true);
        for (index, stamp) in [4, 4, 7, 2, 5, 5, 4].into_iter().enumerate() {
            q.push((stamp, index));
        }
        assert_eq!(q.len(), 7);
        assert!(q.take_ready(1).is_empty());
        assert_eq!(q.take_ready(4), [(4, 0), (4, 1), (2, 3), (4, 6)]);
        assert_eq!(q.len(), 3);
        assert!(q.take_ready(3).is_empty());
        assert_eq!(q.take_ready(u64::MAX), [(7, 2), (5, 4), (5, 5)]);
        assert_eq!(q.len(), 0);
    }

    #[test]
    fn groups_match_the_original_partition_for_delayed_and_reordered_producers() {
        let mut grouped = Queue::new(true);
        let mut flat = Queue::new(false);
        for i in 0..12_000u64 {
            let entry = (i / 91 + ((i / 17) % 7), i);
            grouped.push(entry);
            flat.push(entry);
            if i % 29 == 0 {
                let done = (i / 91).saturating_sub(i % 3);
                assert_eq!(grouped.take_ready(done), flat.take_ready(done));
                assert_eq!(grouped.len(), flat.len());
            }
        }
        assert_eq!(grouped.take_ready(u64::MAX), flat.take_ready(u64::MAX));
        grouped.clear();
        assert!(grouped.take_ready(0).is_empty());
    }

    #[test]
    fn reentrant_drop_runs_only_after_the_lock_has_been_released() {
        use std::sync::{Arc, Weak};
        struct Action(Weak<Mutex<Queue<Action>>>);
        impl Drop for Action {
            fn drop(&mut self) {
                let q = self.0.upgrade().unwrap();
                assert_eq!(q.try_lock().expect("queue lock held during drop").len(), 0);
            }
        }
        let q = Arc::new(Mutex::new(Queue::new(true)));
        q.lock().unwrap().push((1, Action(Arc::downgrade(&q))));
        let done = q.lock().unwrap().take_ready(1);
        drop(done);
    }

    #[test]
    fn original_queue_can_be_restored() {
        assert!(enabled(None));
        assert!(enabled(Some("1")));
        for off in ["0", " Off ", "FALSE", "no"] {
            assert!(!enabled(Some(off)));
        }
    }
}
