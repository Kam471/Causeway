//! Keep the last few warm indexes when alternating between builds or
//! settings. The blobs are still shared and independently checked. Read
//! only a fixed header per candidate. Never infer compatibility from the
//! filename. The normal decoder checks the whole identity again on use,
//! including if another process changed the file after this selection.

use super::{FILE, HEADER, IDENTITY, MAGIC};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

// Slot zero is the original file. There is no directory scan or cleanup.
const NAMES: [&str; 4] = [
    FILE,
    "warm-manifest-v1-cw-1.bin",
    "warm-manifest-v1-cw-2.bin",
    "warm-manifest-v1-cw-3.bin",
];

pub(super) fn enabled(switch: Option<&str>) -> bool {
    !switch.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        )
    })
}

enum Slot {
    Current,
    Empty,
    Prior(SystemTime),
    Unavailable,
}

fn inspect(path: &Path, identity: &[u8; IDENTITY]) -> Slot {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Slot::Empty,
        Err(_) => return Slot::Unavailable,
    };
    let mut bytes = [0u8; HEADER];
    if file.read_exact(&mut bytes).is_err() || &bytes[..MAGIC.len()] != MAGIC {
        return Slot::Unavailable;
    }
    if bytes[MAGIC.len()..] == identity[..] {
        return Slot::Current;
    }
    file.metadata()
        .and_then(|m| m.modified())
        .map_or(Slot::Unavailable, Slot::Prior)
}

fn pick(mut at: impl FnMut(usize) -> Slot) -> usize {
    let mut empty = None;
    let mut oldest = None;
    for i in 0..NAMES.len() {
        match at(i) {
            Slot::Current => return i,
            Slot::Empty if empty.is_none() => empty = Some(i),
            Slot::Prior(t) if oldest.is_none_or(|(_, then)| t < then) => oldest = Some((i, t)),
            _ => {}
        }
    }
    // When all headers are unreadable, leave recovery to the original
    // read/decode/write path and leave the three other files alone.
    empty.or_else(|| oldest.map(|(i, _)| i)).unwrap_or(0)
}

pub(super) fn select(dir: &Path, identity: &[u8; IDENTITY], profiles: bool) -> PathBuf {
    if !profiles {
        return dir.join(FILE);
    }
    let slot = pick(|i| inspect(&dir.join(NAMES[i]), identity));
    dir.join(NAMES[slot])
}

#[cfg(test)]
mod tests {
    use super::super::{decode, encode, write_whole};
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn off_selects_the_original_behavior() {
        assert!(enabled(None));
        for value in ["1", "on"] {
            assert!(enabled(Some(value)));
        }
        for value in ["0", " off ", "FALSE", "No"] {
            assert!(!enabled(Some(value)));
        }
    }

    #[test]
    fn exact_identity_precedes_empty_then_oldest_written() {
        let prior = |seconds| Slot::Prior(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(
            pick(|i| match i {
                0 => Slot::Empty,
                1 => prior(1),
                2 => Slot::Current,
                _ => panic!("unnecessary probe"),
            }),
            2
        );
        assert_eq!(pick(|i| if i == 2 { Slot::Empty } else { prior(0) }), 2);
        assert_eq!(pick(|i| prior([8, 3, 5, 9][i])), 1);
        assert_eq!(pick(|_| Slot::Unavailable), 0);
        assert_eq!(
            pick(|i| if i == 3 { prior(7) } else { Slot::Unavailable }),
            3
        );
    }

    #[test]
    fn warm_profiles_survive_alternation_without_sharing_mismatched_entries() {
        let now = UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("cw-warm-{}-{now}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        for n in 0..4u8 {
            let identity = [n; IDENTITY];
            let path = select(&dir, &identity, true);
            assert_eq!(path, dir.join(NAMES[n as usize]));
            write_whole(&path, &encode(&identity, vec![([1; 16], [n; 16])])).unwrap();
        }
        for n in [2, 1, 3, 0, 1] {
            let id = [n; IDENTITY];
            let path = select(&dir, &id, true);
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(decode(&bytes, &id).unwrap()[&[1; 16]], [n; 16]);
            assert!(decode(&bytes, &[9; IDENTITY]).is_none());
            assert_eq!(select(&dir, &id, false), dir.join(FILE));
        }
        let extra = [9; IDENTITY];
        write_whole(&select(&dir, &extra, true), &encode(&extra, Vec::new())).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), NAMES.len());
        let path = dir.join(NAMES[1]);
        std::fs::write(&path, MAGIC).unwrap();
        assert!(matches!(inspect(&path, &extra), Slot::Unavailable));
        std::fs::write(&path, vec![0; HEADER]).unwrap();
        assert!(matches!(inspect(&path, &extra), Slot::Unavailable));
        for name in NAMES {
            std::fs::remove_file(dir.join(name)).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
}
