//! `LARP_LOOKED`: the sorted, bounded store behind `draw`'s memo of what `readable` answered for a
//! view that has no staged slot (a view a list names by a slot of its own, or one a record names
//! outside the staged region), so a later use of the same view in the same host list does not ask
//! again. `draw::Seen` does this for numbered staged slots; these views have no number.
//!
//! From `Androtim/MiniXS` 8b03945 (`mod looked`, author Androtim; MiniXS#635), GPL-3.0-or-later.
//! The store is its own type so it can be tested; the list identity and epochs stay in `draw`.

/// Most entries kept for one list.
pub(crate) const MOST: usize = 4096;

/// Whether the memo is used (`LARP_LOOKED`, default on, `0` or `off` asks every time).
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_LOOKED", crate::switch_on("LARP_LOOKED"), "draw: memo of answers for views without a staged slot"))
}

/// Entries sorted by `(key, word)`.
pub(crate) struct Memo<K, S> {
    entries: Vec<(K, u16, S)>,
}

impl<K: Ord + Clone, S: Copy> Memo<K, S> {
    pub(crate) const fn new() -> Self {
        Memo { entries: Vec::new() }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Keeps the entries `keep` says to keep.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&S) -> bool) {
        self.entries.retain(|(_, _, s)| keep(s));
    }

    pub(crate) fn find(&self, key: &K, word: u16) -> Option<S> {
        let at = self.entries.binary_search_by(|(k, w, _)| k.cmp(key).then_with(|| w.cmp(&word))).ok()?;
        Some(self.entries[at].2)
    }

    /// Whether the answer is kept (not when the store is full of other entries).
    pub(crate) fn add(&mut self, key: &K, word: u16, answer: S) -> bool {
        match self.entries.binary_search_by(|(k, w, _)| k.cmp(key).then_with(|| w.cmp(&word))) {
            Ok(at) => {
                self.entries[at].2 = answer;
                true
            }
            Err(at) => {
                if self.entries.len() >= MOST {
                    return false;
                }
                self.entries.insert(at, (key.clone(), word, answer));
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_finds_what_it_was_given_by_key_and_kind() {
        let mut m: Memo<u32, u8> = Memo::new();
        assert!(m.add(&7, 0, 1));
        assert!(m.add(&3, 0, 2));
        assert!(m.add(&7, 1, 3));
        assert_eq!(m.find(&7, 0), Some(1));
        assert_eq!(m.find(&7, 1), Some(3));
        assert_eq!(m.find(&3, 0), Some(2));
        assert_eq!(m.find(&3, 1), None);
        assert!(m.add(&7, 0, 9));
        assert_eq!(m.find(&7, 0), Some(9));
        assert_eq!(m.len(), 3);
    }

    #[test]
    fn retain_and_clear_forget() {
        let mut m: Memo<u32, u8> = Memo::new();
        for k in 0..10 {
            m.add(&k, 0, (k % 2) as u8);
        }
        m.retain(|s| *s == 1);
        assert_eq!(m.len(), 5);
        assert_eq!(m.find(&2, 0), None);
        assert_eq!(m.find(&3, 0), Some(1));
        m.clear();
        assert_eq!(m.len(), 0);
    }

    #[test]
    fn it_stops_at_its_bound_but_still_updates() {
        let mut m: Memo<u32, u8> = Memo::new();
        for k in 0..MOST as u32 {
            assert!(m.add(&k, 0, 0));
        }
        assert!(!m.add(&(MOST as u32), 0, 0));
        assert_eq!(m.len(), MOST);
        assert!(m.add(&5, 0, 4));
        assert_eq!(m.find(&5, 0), Some(4));
    }
}
