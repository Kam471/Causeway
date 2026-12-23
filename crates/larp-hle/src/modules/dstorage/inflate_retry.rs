//! Unbuffered archive re-read and retry for failed file-backed zlib decodes
//! (`mothercore 2ed3694e`, GPL-3.0-or-later).
//!
//! A bad page in the Windows file cache returns the same damaged bytes to
//! every ordinary read. When a file-backed zlib decode fails, reopen the
//! archive with `FILE_FLAG_NO_BUFFERING` and re-read the record (and up to a
//! 4-byte truncated Adler-32 trailer within EOF) up to [`MAX_RETRY_BYTES`]
//! (`super::STAGING`, 32 MiB) so records larger than 4 MiB recover cleanly.

use super::{HRESULT, MEMORY_SOURCE, Request, ZLIB};
use std::io;
use std::os::windows::fs::FileExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};

const MIB: usize = 1 << 20;

/// Largest compressed input or decoded output retried after a failed read.
/// Matches `super::STAGING` (32 MiB) so records above 4 MiB still recover.
const MAX_RETRY_BYTES: usize = super::STAGING as usize;

/// How a retry read its bytes, as reported in the warning log.
const UNBUFFERED: &str = "unbuffered";
const BUFFERED: &str = "buffered";

/// A second handle to an archive, opened without system file caching.
struct Unbuffered {
    file: std::fs::File,
    /// Offsets, lengths, and scratch address are multiples of this.
    align: usize,
    /// [`Self::CHUNK`] aligned bytes start at `skew`.
    scratch: Vec<u8>,
    skew: usize,
}

impl Unbuffered {
    /// Read granularity so a large record needs no second full-size buffer.
    const CHUNK: usize = MIB;

    fn open(file: &std::fs::File) -> io::Result<Self> {
        Self::with_sector(file, sector_size(file).unwrap_or(0))
    }

    /// At least 4096 covers 512e drives reporting 512-byte sectors over
    /// 4 KiB physical sectors, and page-aligned buffer requirements.
    fn with_sector(file: &std::fs::File, sector: usize) -> io::Result<Self> {
        use windows_sys::Win32::Foundation::{GENERIC_READ, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_NO_BUFFERING, FILE_SHARE_READ, ReOpenFile,
        };
        let align = sector.max(4096);
        if !align.is_power_of_two() || align > Self::CHUNK {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let scratch = zeroed(Self::CHUNK + align).map_err(|_| io::ErrorKind::OutOfMemory)?;
        let skew = scratch.as_ptr().align_offset(align);
        if skew >= align {
            return Err(io::ErrorKind::Unsupported.into());
        }
        // SAFETY: `file` is an open handle; the new handle is owned here alone.
        let handle = unsafe {
            ReOpenFile(file.as_raw_handle(), GENERIC_READ, FILE_SHARE_READ, FILE_FLAG_NO_BUFFERING)
        };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: uniquely owned handle returned by `ReOpenFile`.
        let file = unsafe { std::fs::File::from_raw_handle(handle) };
        Ok(Self { file, align, scratch, skew })
    }

    /// Fills `out` from aligned spans covering `[offset, offset + out.len())`.
    fn read_exact_at(&mut self, out: &mut [u8], offset: u64) -> io::Result<()> {
        if offset.checked_add(out.len() as u64).is_none_or(|end| end > i64::MAX as u64) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let scratch = &mut self.scratch[self.skew..][..Self::CHUNK];
        let mut done = 0;
        while done < out.len() {
            let at = offset + done as u64;
            let skip = (at % self.align as u64) as usize;
            let left = out.len() - done;
            let span = (skip + left).next_multiple_of(self.align).min(Self::CHUNK);
            let read = self.file.seek_read(&mut scratch[..span], at - skip as u64)?;
            let n = read.saturating_sub(skip).min(left);
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            out[done..done + n].copy_from_slice(&scratch[skip..skip + n]);
            done += n;
        }
        Ok(())
    }
}

fn sector_size(file: &std::fs::File) -> Option<usize> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_STORAGE_INFO, FileStorageInfo, GetFileInformationByHandleEx,
    };
    let mut info = FILE_STORAGE_INFO::default();
    // SAFETY: `file` is open and `info` is valid for writes of `size_of_val`.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStorageInfo,
            (&raw mut info).cast(),
            size_of_val(&info) as u32,
        )
    };
    (ok != 0).then_some(info.LogicalBytesPerSector as usize)
}

/// Re-reads an archive unbuffered, falling back to the original buffered
/// handle if the host refuses `FILE_FLAG_NO_BUFFERING` or an unbuffered read
/// fails.
struct Reread<'a> {
    file: &'a std::fs::File,
    direct: Option<Unbuffered>,
}

impl<'a> Reread<'a> {
    fn new(file: &'a std::fs::File) -> Self {
        let direct = Unbuffered::open(file)
            .inspect_err(|error| tracing::warn!(%error, "dstorage: no unbuffered handle for a retry"))
            .ok();
        Self { file, direct }
    }

    fn read(&mut self, out: &mut [u8], offset: u64) -> Result<&'static str, (usize, HRESULT)> {
        if let Some(direct) = &mut self.direct {
            match direct.read_exact_at(out, offset) {
                Ok(()) => return Ok(UNBUFFERED),
                Err(error) => {
                    tracing::warn!(offset, %error, "dstorage: unbuffered retry read failed");
                    self.direct = None;
                }
            }
        }
        super::read_exact_with(
            out,
            offset,
            |buf, at| self.file.seek_read(buf, at),
            None::<fn()>,
        )
        .map(|()| BUFFERED)
    }
}

fn zeroed(len: usize) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len).map_err(|_| "no memory for retry")?;
    bytes.resize(len, 0);
    Ok(bytes)
}

/// Failed plain file reads only. Re-read the archive past the system cache and
/// retry zlib inflation into a scratch buffer so `out` stays untouched on
/// failure. Never extends a borrowed memory span.
#[cold]
pub(super) fn recover(request: &Request, source: &[u8], out: &mut [u8]) -> Result<usize, &'static str> {
    if request.options & MEMORY_SOURCE != 0 || request.options & ZLIB == 0 {
        return Err("not a file-backed zlib request");
    }
    let file = request.file_source().ok_or("no file for archive retry")?;
    // SAFETY: queued file requests keep the original file alive until completion.
    let entry = unsafe { &(*file).state };
    let mut reread = Reread::new(&entry.file);
    retry_archive(
        source,
        out,
        entry.id.as_ref().and_then(super::store::FileId::basename),
        request.offset,
        entry.file.metadata().ok().map(|m| m.len()),
        |buf, at| reread.read(buf, at),
    )
}

fn finish_record(source: &mut Vec<u8>, out: &mut [u8], tail: &[u8]) -> Result<usize, &'static str> {
    let tail = &tail[..tail.len().min(4)];
    if source.len() > MAX_RETRY_BYTES - tail.len() {
        return Err("record size outside archive retry limits");
    }
    // Avoid doubling a multi-megabyte buffer just to append up to 4 bytes.
    source.try_reserve_exact(tail.len()).map_err(|_| "no memory for retry")?;
    source.extend_from_slice(tail);
    super::inflate_into_classified(source, out, super::zlib_overflow_prove())
}

fn retry_archive(
    source: &[u8],
    output: &mut [u8],
    archive: Option<&str>,
    offset: u64,
    length: Option<u64>,
    mut read: impl FnMut(&mut [u8], u64) -> Result<&'static str, (usize, HRESULT)>,
) -> Result<usize, &'static str> {
    if source.is_empty() || source.len() > MAX_RETRY_BYTES || output.len() > MAX_RETRY_BYTES {
        return Err("record size outside archive retry limits");
    }
    let mut fresh = zeroed(source.len())?;
    let mut read_part = |buf: &mut [u8], at, part| {
        read(buf, at).map_err(|(done, error)| {
            tracing::warn!(
                archive, offset = at, requested = buf.len(), read = done, part,
                error = format_args!("{error:#x}"),
                "dstorage: archive retry read failed"
            );
            "archive retry read failed"
        })
    };
    let via = read_part(&mut fresh, offset, "record")?;
    let read_len = fresh.len();
    let digest = blake3::hash(&fresh);
    let changed = source != fresh;
    let mut decoded = zeroed(output.len())?;
    let mut trailer_read = 0;
    let mut trailer_via = None;
    let result = super::inflate_into_classified(&fresh, &mut decoded, super::zlib_overflow_prove())
        .or_else(|why| {
            // Some archive records omit up to 4 bytes of the Adler-32 trailer
            // from `source_size`; never read past EOF.
            let Some(at) = offset.checked_add(fresh.len() as u64) else {
                return Err(why);
            };
            let tail = length
                .and_then(|len| len.checked_sub(at))
                .map_or(0, |left| left.min(4) as usize);
            if tail == 0 || why != super::INCOMPLETE_ZLIB_STREAM {
                return Err(why);
            }
            let mut extra = [0; 4];
            trailer_via = Some(read_part(&mut extra[..tail], at, "trailer")?);
            trailer_read = tail;
            finish_record(&mut fresh, &mut decoded, &extra[..tail])
        });
    tracing::warn!(
        archive, offset, requested = source.len(), read = read_len, via, trailer_read, trailer_via,
        digest = %digest, changed, written = result.as_ref().ok().copied(),
        recovered = result.is_ok(), reason = result.as_ref().err().copied(),
        "dstorage: retried archive read with zlib-rs"
    );
    let written = result?;
    output[..written].copy_from_slice(&decoded[..written]);
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::dstorage::{FILE_VTABLE, File, Instance};
    use crate::modules::xgameruntime::Object;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

    struct Temp(std::path::PathBuf);

    impl Temp {
        fn new(bytes: &[u8]) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Relaxed);
            let name = format!("larp-reread-{}-{id}.bin", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, bytes).unwrap();
            Self(path)
        }

        fn open(&self) -> std::fs::File {
            std::fs::File::open(&self.0).unwrap()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn noise(len: usize) -> Vec<u8> {
        let mut bytes = vec![0; len];
        blake3::Hasher::new().finalize_xof().fill(&mut bytes);
        bytes
    }

    fn file_request(file: *const Instance<File>, offset: u64, source_size: u32, dest_size: u32) -> Request {
        Request {
            options: ZLIB,
            destination: std::ptr::null_mut(),
            _page_offset: 0,
            destination_size: dest_size,
            source: file.cast(),
            offset,
            source_size,
            intermediate_size: 0,
            tag: 0,
            name: std::ptr::null(),
        }
    }

    #[test]
    fn oversized_retry_is_skipped_before_rereading_or_writing() {
        let mut oversized = vec![0xa5; MAX_RETRY_BYTES + 1];
        let mut small = [0x33; 16];
        assert_eq!(
            retry_archive(&small, &mut oversized, None, 0, None, |_, _| panic!("unexpected reread")),
            Err("record size outside archive retry limits")
        );
        assert_eq!(
            retry_archive(&oversized, &mut small, None, 0, None, |_, _| panic!("unexpected reread")),
            Err("record size outside archive retry limits")
        );
        assert!(oversized.iter().all(|&b| b == 0xa5));
        assert_eq!(small, [0x33; 16]);

        oversized.truncate(MAX_RETRY_BYTES);
        assert_eq!(
            finish_record(&mut oversized, &mut small, &[0; 4]),
            Err("record size outside archive retry limits")
        );
        assert_eq!(oversized.len(), MAX_RETRY_BYTES);
    }

    #[test]
    fn unbuffered_reads_match_buffered_across_alignments_and_bounds() {
        const CHUNK: usize = Unbuffered::CHUNK;
        let len = CHUNK + 8192 + 123;
        let bytes = noise(len);
        let temp = Temp::new(&bytes);
        let file = temp.open();
        for sector in [512, 4096] {
            let mut direct = Unbuffered::with_sector(&file, sector).unwrap();
            for (at, n) in [(0, 1), (777, 5000), (4095, CHUNK + 20), (len - 5, 5)] {
                let mut out = vec![0xa5; n];
                let mut ordinary = vec![0x5a; n];
                direct.read_exact_at(&mut out, at as u64).unwrap();
                super::super::read_exact_with(
                    &mut ordinary,
                    at as u64,
                    |buf, off| file.seek_read(buf, off),
                    None::<fn()>,
                )
                .unwrap();
                assert_eq!(out, ordinary, "sector={sector} at={at} n={n}");
                assert_eq!(out, &bytes[at..at + n], "sector={sector} at={at} n={n}");
            }
            for (at, n) in [(len - 4, 5), (len, 1), (len + CHUNK, 1)] {
                let error = direct.read_exact_at(&mut vec![0; n], at as u64).unwrap_err();
                assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof, "at={at} n={n}");
            }
            for at in [u64::MAX, u64::MAX - 3, i64::MAX as u64 - 2] {
                let error = direct.read_exact_at(&mut [0; 4], at).unwrap_err();
                assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "at={at}");
            }
        }
        for sector in [5000, 2 * CHUNK] {
            assert!(Unbuffered::with_sector(&file, sector).is_err());
        }
    }

    #[test]
    fn retry_falls_back_to_buffered_handle() {
        let bytes = noise(20_000);
        let temp = Temp::new(&bytes);
        let cut = Temp::new(&bytes[..9000]);
        let file = temp.open();
        let mut out = [0; 4];
        assert_eq!(Reread::new(&file).read(&mut out, 8190), Ok(UNBUFFERED));
        assert_eq!(out, bytes[8190..8194]);

        let mut refused = Reread { file: &file, direct: None };
        assert_eq!(refused.read(&mut out, 12_001), Ok(BUFFERED));
        assert_eq!(out, bytes[12_001..12_005]);

        let mut failing = Reread {
            file: &file,
            direct: Some(Unbuffered::open(&cut.open()).unwrap()),
        };
        let mut out = vec![0; 3000];
        assert_eq!(failing.read(&mut out, 7000), Ok(BUFFERED));
        assert_eq!(out, bytes[7000..10_000]);
        assert!(failing.direct.is_none());

        let past = Reread::new(&file).read(&mut out, 19_000);
        assert_eq!(past, Err((1000, super::super::END_OF_FILE)));
    }

    #[test]
    fn record_above_4mib_recovers_from_unbuffered_reread() {
        let data = noise(5_977_000);
        let mut record = vec![0; zlib_rs::compress_bound(data.len())];
        let (stream, code) = zlib_rs::compress_slice(&mut record, &data, Default::default());
        assert_eq!(code, zlib_rs::ReturnCode::Ok);
        assert!(stream.len() > 4 * MIB && data.len() > 4 * MIB);

        let mut bytes = vec![0xee; 777];
        bytes.extend_from_slice(stream);
        let temp = Temp::new(&bytes);
        let file = Instance {
            base: Object::new("dstorage file", &FILE_VTABLE),
            refs: AtomicU32::new(1),
            state: File::new(temp.open(), None, None),
        };

        let mut bad = stream.to_vec();
        bad[3_000_000] ^= 4;
        let request = file_request(&file, 777, bad.len() as u32, data.len() as u32);
        let mut out = vec![0xa5; data.len()];
        assert!(super::super::inflate(&bad, &mut out).is_err());
        assert_eq!(recover(&request, &bad, &mut out), Ok(data.len()));
        assert_eq!(out, data);

        // Same damage in the file itself stays a failure and leaves `out` alone.
        std::fs::write(&temp.0, [&bytes[..777], &bad].concat()).unwrap();
        out.fill(0xa5);
        assert!(recover(&request, &bad, &mut out).is_err());
        assert!(out.iter().all(|&b| b == 0xa5));
    }
}
