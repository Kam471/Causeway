//! Bind a serialized library to exactly one descriptor on one host. The
//! ordinary blob header covers all of these bytes, including the payload.
//! Some D3DMetal builds accept arbitrary input in CreatePipelineLibrary.
use std::io::{self, Read};
use std::path::Path;

use crate::d3dmetal::Backend;

pub(super) const PREFIX: usize = 32;
const TAG: &[u8; 8] = b"CWPLIB01";
// Bound both a driver's size hint and reads of a damaged cache file. One
// entry holds only one PSO. A larger PSO still works without persistence.
const MAX: usize = 64 << 20;

pub(super) fn selected(backend: Backend, value: Option<&str>) -> bool {
    backend == Backend::D3DMetal && value.map(str::trim) == Some("1")
}

pub(super) fn header(scope: &[u8; 16], name: &str, len: usize) -> Option<[u8; PREFIX]> {
    if !(1..=MAX).contains(&len) || name.len() != 32 || !name.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let mut key = blake3::Hasher::new();
    key.update(scope);
    key.update(name.as_bytes());
    let mut bytes = [0; PREFIX];
    bytes[..8].copy_from_slice(TAG);
    bytes[8..16].copy_from_slice(&(len as u64).to_le_bytes());
    bytes[16..].copy_from_slice(&key.finalize().as_bytes()[..16]);
    Some(bytes)
}

pub(super) fn valid(scope: &[u8; 16], name: &str, bytes: &[u8]) -> bool {
    bytes.len() > PREFIX
        && header(scope, name, bytes.len() - PREFIX)
            .is_some_and(|expected| bytes[..PREFIX] == expected)
}

pub(crate) fn read(path: &Path, outer: usize) -> io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let meta = file.metadata()?;
    let cap = (outer + PREFIX + MAX) as u64;
    if !meta.is_file() || meta.len() > cap {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(meta.len() + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCOPE: [u8; 16] = [2; 16];
    const NAME: &str = "aabbccddeeff00112233445566778899";

    #[test]
    fn explicit_profile_and_choice_required() {
        for backend in [Backend::Default, Backend::D3DMetal] {
            for value in [None, Some(""), Some("0"), Some("true"), Some(" 1 ")] {
                assert_eq!(
                    selected(backend, value),
                    backend == Backend::D3DMetal && value == Some(" 1 ")
                );
            }
        }
    }

    #[test]
    fn reject_foreign_renamed_truncated_or_retagged_libraries() {
        let mut bytes = header(&SCOPE, NAME, 3).unwrap().to_vec();
        bytes.extend([8, 7, 6]);
        assert!(valid(&SCOPE, NAME, &bytes));
        assert!(!valid(&[3; 16], NAME, &bytes));
        assert!(!valid(&SCOPE, "112233445566778899aabbccddeeff00", &bytes));
        for n in 0..bytes.len() {
            assert!(!valid(&SCOPE, NAME, &bytes[..n]));
        }
        for i in 0..PREFIX {
            bytes[i] ^= 1;
            assert!(!valid(&SCOPE, NAME, &bytes));
            bytes[i] ^= 1;
        }
        bytes.push(0);
        assert!(!valid(&SCOPE, NAME, &bytes));
    }

    #[test]
    fn never_allocate_an_unbounded_driver_hint() {
        assert!(header(&SCOPE, NAME, MAX).is_some());
        for len in [0, MAX + 1, usize::MAX] {
            assert!(header(&SCOPE, NAME, len).is_none());
        }
        for name in ["", "ab", "aabbccddeeff0011223344556677889\0"] {
            assert!(header(&SCOPE, name, 1).is_none());
        }
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert_eq!(read(&path, 32).unwrap(), std::fs::read(path).unwrap());
    }
}
