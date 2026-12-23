//! Synthetic files shared by the native launcher and the Windows guest.
//! Only used by the explicit file test. No user filenames or contents
//! enter the protocol or the summary.
pub const PREFIX: &str = "Causeway IO-";
pub const REQUEST: &str = "Café 東京 Input.bin";
pub const ALIAS: &str = "cAFé 東京 iNPUT.BIN";
pub const OUTPUT: &str = "Guest result Δ.bin";
pub const STAGING: &str = "Writing Δ.tmp";
pub const BLOCK: usize = 64 * 1024;
pub const LEN: usize = 2 * BLOCK + 37;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    Data,
    Cache,
}

pub const LOCATIONS: [Location; 2] = [Location::Data, Location::Cache];

impl Location {
    pub fn scope(self) -> &'static str {
        match self {
            Self::Data => "CAUSEWAY_TEST_DATA",
            Self::Cache => "CAUSEWAY_TEST_CACHE",
        }
    }

    pub fn directory(self) -> &'static str {
        match self {
            Self::Data => "LARP_DATA_DIR",
            Self::Cache => "LARP_CACHE_DIR",
        }
    }

    pub fn input(self) -> Vec<u8> {
        let seed = match self {
            Self::Data => 19,
            Self::Cache => 173,
        };
        (0..LEN)
            .map(|i| ((i * 41 + (i >> 8) * 71 + (i >> 16) * 7 + seed) & 255) as u8)
            .collect()
    }

    /// The guest maps from the second 64 KiB boundary and updates every
    /// byte through the partial page. The launcher verifies the original
    /// prefix and the new bytes after the guest atomically renames it.
    pub fn expected(self) -> Vec<u8> {
        let mut bytes = self.input();
        update(&mut bytes[BLOCK..]);
        bytes
    }
}

pub fn update(mapped: &mut [u8]) {
    for byte in mapped {
        *byte ^= 0xa5;
    }
}

/// A generated ASCII basename only. In particular no Windows device
/// names, alternate streams, separators, trailing dots or parent paths.
pub fn valid_scope(value: &str) -> bool {
    value.strip_prefix(PREFIX).is_some_and(|v| {
        (6..=64).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_files_cover_pages_and_changed_tail() {
        assert_ne!(Location::Data.input(), Location::Cache.input());
        assert_ne!(Location::Data.expected(), Location::Cache.expected());
        for location in LOCATIONS {
            let a = location.input();
            let b = location.expected();
            assert_eq!(a.len(), LEN);
            assert_eq!(&a[..BLOCK], &b[..BLOCK]);
            for i in [BLOCK, BLOCK + 4095, BLOCK + 16384, 2 * BLOCK, LEN - 1] {
                assert_eq!(a[i] ^ b[i], 0xa5);
            }
            assert_ne!(&a[..BLOCK], &a[BLOCK..BLOCK * 2]);
        }
        assert!(REQUEST.eq_ignore_ascii_case(ALIAS));
    }

    #[test]
    fn scratch_name_cannot_select_another_location() {
        assert!(valid_scope("Causeway IO-abcdef01234"));
        for bad in [
            "",
            ".",
            "..",
            "C:",
            "file:stream",
            "../subdir",
            "abc\\def",
            "abc. ",
            "12345",
            "Áccènt",
        ] {
            assert!(!valid_scope(&format!("{PREFIX}{bad}")));
        }
        assert!(!valid_scope("other-directory"));
    }
}
