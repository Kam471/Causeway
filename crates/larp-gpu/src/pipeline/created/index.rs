//! Read the existing shader catalog with one scan buffer and one reusable
//! record. Hold the same resolved objects as the eager reader. Never keep
//! a memory map of a file that another process could truncate or replace.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};

pub(super) const TAG: &[u8; 8] = b"VICPSHD1";
pub(super) const CAPACITY: usize = 64 * 1024;

#[derive(Clone, Copy)]
pub(super) struct Record {
    pub full: blake3::Hash,
    offset: u64,
    len: u32,
}

fn complete(input: &mut impl Read, bytes: &mut [u8]) -> io::Result<bool> {
    match input.read_exact(bytes) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

/// Shared with the append writer, so torn records have exactly the same
/// boundary on both paths. A length on disk never sizes a scan allocation.
pub(super) fn scan(reader: &mut impl BufRead, mut visit: impl FnMut(Record)) -> io::Result<u64> {
    let mut tag = [0; TAG.len()];
    if !complete(reader, &mut tag)? || &tag != TAG {
        return Ok(0);
    }
    let mut whole = TAG.len() as u64;
    let mut length = [0; 4];
    while complete(reader, &mut length)? {
        let len = u32::from_le_bytes(length);
        let mut left = len as usize;
        let mut hash = blake3::Hasher::new();
        while left > 0 {
            let bytes = reader.fill_buf()?;
            let count = left.min(bytes.len());
            if count == 0 {
                return Ok(whole);
            }
            hash.update(&bytes[..count]);
            reader.consume(count);
            left -= count;
        }
        visit(Record {
            full: hash.finalize(),
            offset: whole + 4,
            len,
        });
        whole += 4 + u64::from(len);
    }
    Ok(whole)
}

pub(super) struct Index<R, T> {
    entries: HashMap<String, (Record, Option<T>)>,
    reader: BufReader<R>,
    next: Option<u64>,
    scratch: Vec<u8>,
}

impl<R: Read + Seek, T: Clone> Index<R, T> {
    pub(super) fn new(source: R) -> io::Result<Self> {
        let mut reader = BufReader::with_capacity(CAPACITY, source);
        let mut entries = HashMap::new();
        scan(&mut reader, |record| {
            entries.insert(record.full.to_hex()[..16].to_owned(), (record, None));
        })?;
        Ok(Self {
            entries,
            reader,
            next: None,
            scratch: Vec::new(),
        })
    }

    #[cfg(test)]
    pub(super) fn buffer_capacity(&self) -> usize {
        self.reader.capacity() + self.scratch.capacity()
    }

    /// Return the object built on first use. A missing or changed record
    /// cannot be passed off as the indexed shader. Retire a bad entry once,
    /// but leave independent records usable for the rest of this pass.
    pub(super) fn resolve(
        &mut self,
        key: &str,
        build: impl FnOnce(blake3::Hash, &[u8]) -> T,
    ) -> io::Result<Option<T>> {
        let Some(&(record, ref held)) = self.entries.get(key) else {
            return Ok(None);
        };
        if let Some(value) = held {
            return Ok(Some(value.clone()));
        }
        if let Err(error) = self.read(record) {
            self.entries.remove(key);
            return Err(error);
        }
        let value = build(record.full, &self.scratch);
        self.entries.get_mut(key).unwrap().1 = Some(value.clone());
        Ok(Some(value))
    }

    fn read(&mut self, record: Record) -> io::Result<()> {
        // Consecutive records need only skip the length in the existing
        // buffer. After any failed seek or read, start at an absolute offset.
        if let Some(previous) = self.next.take()
            && let Ok(delta) = i64::try_from(i128::from(record.offset) - i128::from(previous))
        {
            self.reader.seek_relative(delta)?;
        } else {
            self.reader.seek(SeekFrom::Start(record.offset))?;
        }
        self.scratch.clear();
        self.scratch
            .try_reserve_exact(record.len as usize)
            .map_err(io::Error::other)?;
        self.scratch.resize(record.len as usize, 0);
        self.reader.read_exact(&mut self.scratch)?;
        self.next = Some(record.offset + u64::from(record.len));
        if blake3::hash(&self.scratch) != record.full {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "shader catalog changed during warmup",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::Arc;

    fn add(bytes: &mut Vec<u8>, data: &[u8]) -> String {
        bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
        bytes.extend_from_slice(data);
        blake3::hash(data).to_hex()[..16].to_owned()
    }

    #[test]
    fn torn_catalog_keeps_only_whole_records_and_never_allocates_a_claimed_size() {
        let mut file = TAG.to_vec();
        add(&mut file, b"first");
        let boundary = file.len();
        add(&mut file, b"last");
        for end in 0..=file.len() {
            let mut reader = BufReader::with_capacity(3, &file[..end]);
            let mut count = 0;
            let at = scan(&mut reader, |_| count += 1).unwrap();
            let expected = [0, TAG.len(), boundary, file.len()]
                .into_iter()
                .filter(|&i| i <= end)
                .max()
                .unwrap();
            assert_eq!(at, expected as u64);
            assert_eq!(
                count,
                usize::from(end >= boundary) + usize::from(end == file.len())
            );
        }
        let good = file.len();
        file.extend_from_slice(&u32::MAX.to_le_bytes());
        file.extend_from_slice(b"partial");
        assert_eq!(scan(&mut file.as_slice(), |_| {}).unwrap(), good as u64);
        file[1] ^= 1;
        assert_eq!(scan(&mut file.as_slice(), |_| panic!()).unwrap(), 0);
    }

    #[test]
    fn out_of_order_requests_reuse_one_buffer_and_retain_only_resolved_values() {
        let mut file = TAG.to_vec();
        let skipped = add(&mut file, &vec![1; 8 * CAPACITY]);
        let a = add(&mut file, b"sample");
        let b = add(&mut file, &vec![2; CAPACITY + 7]);
        let empty = add(&mut file, &[]);
        add(&mut file, b"sample");
        let mut stored = Index::new(Cursor::new(file)).unwrap();
        assert_eq!(stored.entries.len(), 4);
        assert!(stored.scratch.is_empty());
        assert!(
            stored
                .resolve("missing", |_, _| panic!())
                .unwrap()
                .is_none()
        );
        let build = |hash, data: &[u8]| {
            assert_eq!(hash, blake3::hash(data));
            Arc::new(data.len())
        };
        for (key, len) in [(&b, CAPACITY + 7), (&empty, 0), (&a, 6)] {
            let first = stored.resolve(key, build).unwrap().unwrap();
            let next = stored.resolve(key, |_, _| panic!()).unwrap().unwrap();
            assert!(Arc::ptr_eq(&first, &next));
            assert_eq!(*first, len);
        }
        assert!(stored.entries[&skipped].1.is_none());
        assert!(stored.buffer_capacity() <= 3 * CAPACITY);
    }

    #[test]
    fn reject_mutation_and_truncation_then_resolve_an_unrelated_record() {
        for truncate in [false, true] {
            let mut file = TAG.to_vec();
            let first = add(&mut file, b"stable");
            let second = add(&mut file, b"affected");
            let mut stored = Index::new(Cursor::new(file)).unwrap();
            let bytes = stored.reader.get_mut().get_mut();
            if truncate {
                bytes.pop();
            } else {
                *bytes.last_mut().unwrap() ^= 1;
            }
            let err = stored.resolve(&second, |_, _| panic!()).unwrap_err();
            assert_eq!(
                err.kind(),
                if truncate {
                    io::ErrorKind::UnexpectedEof
                } else {
                    io::ErrorKind::InvalidData
                }
            );
            assert!(stored.resolve(&second, |_, _| panic!()).unwrap().is_none());
            assert_eq!(
                stored
                    .resolve(&first, |_, bytes| bytes.to_vec())
                    .unwrap()
                    .unwrap(),
                b"stable"
            );
        }
    }
}
