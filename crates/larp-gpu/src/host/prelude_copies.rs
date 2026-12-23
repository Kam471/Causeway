//! Inline upload prelude copies (ported from Shiraz `c46f6082` + `a4654b77`).
//!
//! When `LARP_PRELUDE_COPIES` is enabled (`1|on|true|yes|all`; **default OFF**
//! for safe A/B testing), eligible buffer uploads (`CopyClass::Object`,
//! `CopyClass::Taken`, and `CopyClass::Heap`) targeting plain default-heap
//! buffers are recorded into a graphics command list prepended into the
//! submission's own `ExecuteCommandLists` call instead of being sent to the
//! copy queue.
//!
//! On NVIDIA GPUs where the D3D12 copy queue and graphics queue share a
//! hardware queue, draining uploads under 32 MiB (`PRELUDE_BULK_BYTES`, or
//! 2 MiB on other adapters / with `LARP_PRELUDE_BULK=0`) inline avoids the
//! graphics-queue idle bubble behind copy-queue waits. Geometry pieces,
//! non-default-heap / reserved buffers, and oversized bulk transfers stay on
//! the copy queue, which waits on [`PreludeMark`] before writing so copy-queue
//! writes never race prelude writes.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::{COPY_CLASSES, CopyClass, CopyRef, Host, PreludeSends, fail, transition};

/// Generic size threshold from which drains stay on the copy queue (2 MiB).
pub(super) const PRELUDE_COPY_BYTES: u64 = 2 << 20;
/// NVIDIA size threshold where the copy queue shares the graphics queue (32 MiB).
pub(super) const PRELUDE_BULK_BYTES: u64 = 32 << 20;

const WHY_LARGE: usize = 0;
const WHY_NOT_PLAIN: usize = 1;
const WHY_NO_PRELUDE: usize = 2;

static PRELUDE_COPY_COUNTS: [AtomicU64; 2 * COPY_CLASSES + 1] =
    [const { AtomicU64::new(0) }; 2 * COPY_CLASSES + 1];
static QUEUE_WHY: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static PRELUDE_MARK: OnceLock<Option<PreludeMark>> = OnceLock::new();

fn parse_enabled(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "on" | "true" | "yes" | "all"
        )
    })
}

fn parse_bulk_enabled(raw: Option<&str>) -> bool {
    !raw.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        )
    })
}

fn size_limit(bulk_asked: bool, nvidia: bool) -> u64 {
    if bulk_asked && nvidia {
        PRELUDE_BULK_BYTES
    } else {
        PRELUDE_COPY_BYTES
    }
}

/// Whether inline prelude copies are enabled (`LARP_PRELUDE_COPIES`, default OFF).
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_enabled(std::env::var("LARP_PRELUDE_COPIES").ok().as_deref());
        tracing::info!(
            on,
            limit_mib = if on { prelude_copy_limit() >> 20 } else { 0 },
            "uploads: inline prelude copies {} (LARP_PRELUDE_COPIES, default off)",
            if on { "on" } else { "off" }
        );
        on
    })
}

pub(super) fn prelude_copy_limit() -> u64 {
    static LIMIT: OnceLock<u64> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        let asked = parse_bulk_enabled(std::env::var("LARP_PRELUDE_BULK").ok().as_deref());
        let nvidia = crate::vendor::vendor() == crate::vendor::NVIDIA;
        size_limit(asked, nvidia)
    })
}

fn queue_why(why: usize, bytes: u64) {
    if bytes != 0 {
        QUEUE_WHY[why].fetch_add(bytes, Ordering::Relaxed);
    }
}

/// Whether `buffer` is a committed or placed buffer in a default heap.
/// Reserved buffers (query fails) and CPU-mapped heaps stay on the copy queue.
fn plain_buffer(buffer: &ID3D12Resource) -> bool {
    let mut heap = D3D12_HEAP_PROPERTIES::default();
    // SAFETY: plain property query on a live resource.
    unsafe { buffer.GetHeapProperties(Some(&mut heap), None) }.is_ok()
        && heap.Type == D3D12_HEAP_TYPE_DEFAULT
}

/// Tracks destination byte intervals already written in an open command list
/// so overlapping writes to the same destination get a `COPY_DEST -> COPY_DEST`
/// barrier preserving submission order.
#[derive(Default)]
struct Written(Vec<(usize, u64, u64)>);

impl Written {
    fn clear(&mut self) {
        self.0.clear();
    }

    fn meets(&self, to: usize, at: u64, len: u64) -> bool {
        if len == 0 || self.0.is_empty() {
            return false;
        }
        let next = self.0.partition_point(|&(buf, _, end)| (buf, end) <= (to, at));
        self.0
            .get(next)
            .is_some_and(|&(buf, from, _)| buf == to && from < at.saturating_add(len))
    }

    fn add(&mut self, to: usize, at: u64, len: u64) {
        if len == 0 {
            return;
        }
        self.0.push((to, at, at.saturating_add(len)));
        self.0.sort_unstable();
        self.0.dedup_by(|next, last| {
            let joined = next.0 == last.0 && next.1 <= last.2;
            if joined {
                last.2 = last.2.max(next.2);
            }
            joined
        });
    }
}

/// Fence value signalled on the graphics queue immediately behind prelude copy
/// submissions so subsequent copy-queue writes wait for prelude copies first.
pub(super) struct PreludeMark {
    fence: ID3D12Fence,
    sent: AtomicU64,
    waited: AtomicU64,
}

impl PreludeMark {
    fn get(host: &Host) -> Option<&'static PreludeMark> {
        PRELUDE_MARK
            .get_or_init(|| {
                // SAFETY: plain fence creation on the live host device.
                let fence: windows::core::Result<ID3D12Fence> =
                    unsafe { host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) };
                match fence {
                    Ok(fence) => Some(PreludeMark {
                        fence,
                        sent: AtomicU64::new(0),
                        waited: AtomicU64::new(0),
                    }),
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            "uploads: no fence for inline prelude copies; copy queue keeps them"
                        );
                        None
                    }
                }
            })
            .as_ref()
    }

    /// Signalled on the graphics queue immediately after `ExecuteCommandLists`.
    pub(super) fn signal(&self, host: &Host) {
        let value = self.sent.load(Ordering::Relaxed) + 1;
        // SAFETY: live graphics queue and fence.
        if let Err(e) = unsafe { host.queues[crate::queues::GRAPHICS].current().Signal(&self.fence, value) } {
            fail(format_args!(
                "inline prelude copies could not be followed by a signal ({e})"
            ));
        }
        self.sent.store(value, Ordering::Relaxed);
    }

    /// Orders the copy queue behind the last signalled prelude copy batch.
    fn before_copy(&self, host: &Host) {
        let value = self.sent.load(Ordering::Relaxed);
        if value <= self.waited.load(Ordering::Relaxed) {
            return;
        }
        // SAFETY: the signal is already queued on graphics before this wait.
        if unsafe { self.fence.GetCompletedValue() } < value
            && let Err(e) = unsafe { host.copy_queue.Wait(&self.fence, value) }
        {
            fail(format_args!(
                "the copy queue could not wait for inline prelude copies ({e})"
            ));
        }
        self.waited.store(value, Ordering::Relaxed);
    }
}

/// Ensures the copy queue waits behind any inline prelude copies already sent.
pub(super) fn before_copy(host: &Host) {
    if let Some(mark) = PRELUDE_MARK.get().and_then(Option::as_ref) {
        mark.before_copy(host);
    }
}

/// Records `copies` into a graphics command list prepended into `prelude`.
/// Returns `true` if all copies were recorded inline; `false` leaves them for
/// the copy queue. The caller must keep all source/dest resources alive until
/// submission `number` completes.
fn record_inline(
    host: &Host,
    number: u64,
    copies: &[CopyRef<'_>],
    prelude: &mut PreludeSends,
    heap: bool,
) -> bool {
    let _zone = larp_tracy::zone!("prelude copies");
    if copies.is_empty() {
        return true;
    }
    let Some(mark) = PreludeMark::get(host) else {
        return false;
    };
    let Some((lease, list)) = host.small_list() else {
        return false;
    };
    // Order compute-queue submissions behind these copies as with copy queue.
    host.sends_made.store(true, Ordering::Relaxed);
    crate::cardzones::layer(&list, false, "layer: uploads ahead of the lists");
    let mut written_ranges = Written::default();
    let mut written_bufs: Vec<(usize, usize)> = Vec::new();
    let mut counts = [0u64; 2 * COPY_CLASSES];
    let list7 = list.cast::<ID3D12GraphicsCommandList7>().ok();
    let global_copy = D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_COPY,
        SyncAfter: D3D12_BARRIER_SYNC_COPY,
        AccessBefore: D3D12_BARRIER_ACCESS_COPY_DEST,
        AccessAfter: D3D12_BARRIER_ACCESS_COPY_DEST,
    };
    let group = D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_GLOBAL,
        NumBarriers: 1,
        Anonymous: D3D12_BARRIER_GROUP_0 {
            pGlobalBarriers: &global_copy,
        },
    };
    // SAFETY: caller keeps all source and destination buffers alive until `number` finishes.
    let recorded = unsafe {
        crate::submitzones::host(|| -> windows::core::Result<()> {
            for (index, copy) in copies.iter().enumerate() {
                if copy.len == 0 {
                    continue;
                }
                let to_raw = copy.to.as_raw() as usize;
                if written_ranges.meets(to_raw, copy.at, copy.len) {
                    if let Some(l7) = &list7 {
                        l7.Barrier(&[group]);
                    } else {
                        list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                            Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                            ..Default::default()
                        }]);
                    }
                    written_ranges.clear();
                }
                list.CopyBufferRegion(copy.to, copy.at, copy.from, copy.offset, copy.len);
                written_ranges.add(to_raw, copy.at, copy.len);
                counts[2 * copy.class as usize] += 1;
                counts[2 * copy.class as usize + 1] += copy.len;
                if written_bufs.last().is_none_or(|w| w.0 != to_raw)
                    && !written_bufs.iter().any(|w| w.0 == to_raw)
                {
                    written_bufs.push((to_raw, index));
                }
            }
            let mut barriers: Vec<D3D12_RESOURCE_BARRIER> = written_bufs
                .iter()
                .map(|&(_, i)| {
                    transition(
                        copies[i].to,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_COMMON,
                    )
                })
                .collect();
            if heap {
                barriers.push(D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_ALIASING,
                    ..Default::default()
                });
            }
            if !barriers.is_empty() {
                list.ResourceBarrier(&barriers);
            }
            crate::cardzones::layer_close(&list);
            list.Close()?;
            prelude.push(list.cast()?);
            Ok(())
        })
    };
    if let Err(e) = recorded {
        fail(format_args!(
            "inline prelude copies could not be recorded ({e})"
        ));
    }
    prelude.copies = Some(mark);
    crate::cardzones::layer_prepend(&list, crate::queues::GRAPHICS);
    prelude.keep(number, (lease, list), Vec::new());
    for (counter, count) in PRELUDE_COPY_COUNTS.iter().zip(counts) {
        if count != 0 {
            counter.fetch_add(count, Ordering::Relaxed);
        }
    }
    PRELUDE_COPY_COUNTS[2 * COPY_CLASSES].fetch_add(1, Ordering::Relaxed);
    true
}

/// Splits `copies` into inline prelude copies (when enabled, eligible, and
/// within size threshold) and remaining copy-queue copies.
///
/// Only `CopyClass::Object`, `CopyClass::Taken`, and `CopyClass::Heap` targeting
/// plain default-heap buffers are eligible. `CopyClass::Pieces` always stays on
/// the copy queue.
pub(super) fn split_and_send<'a>(
    host: &Host,
    number: u64,
    copies: &'a [CopyRef<'a>],
    coalesce: Option<&mut PreludeSends>,
) -> Vec<CopyRef<'a>> {
    if copies.is_empty() {
        return Vec::new();
    }
    if !enabled() {
        return copies.to_vec();
    }
    let Some(prelude) = coalesce else {
        let bytes: u64 = copies
            .iter()
            .filter(|c| c.class != CopyClass::Pieces)
            .map(|c| c.len)
            .sum();
        queue_why(WHY_NO_PRELUDE, bytes);
        return copies.to_vec();
    };
    let mut ahead_obj: Vec<CopyRef<'a>> = Vec::new();
    let mut ahead_heap: Vec<CopyRef<'a>> = Vec::new();
    let mut rest: Vec<CopyRef<'a>> = Vec::new();
    for &c in copies {
        if c.class == CopyClass::Pieces {
            rest.push(c);
            continue;
        }
        let plain = c.from.as_raw() != c.to.as_raw() && plain_buffer(c.to);
        if !plain {
            queue_why(WHY_NOT_PLAIN, c.len);
            rest.push(c);
        } else if c.class == CopyClass::Heap {
            ahead_heap.push(c);
        } else {
            ahead_obj.push(c);
        }
    }
    let limit = prelude_copy_limit();
    if !ahead_obj.is_empty() {
        let bytes: u64 = ahead_obj.iter().map(|c| c.len).sum();
        let fits = bytes < limit || prelude.copies.is_some();
        if !fits || !record_inline(host, number, &ahead_obj, prelude, false) {
            queue_why(if fits { WHY_NO_PRELUDE } else { WHY_LARGE }, bytes);
            rest.extend(ahead_obj);
        }
    }
    if !ahead_heap.is_empty() {
        let bytes: u64 = ahead_heap.iter().map(|c| c.len).sum();
        let fits = bytes < limit || prelude.copies.is_some();
        if !fits || !record_inline(host, number, &ahead_heap, prelude, true) {
            queue_why(if fits { WHY_NO_PRELUDE } else { WHY_LARGE }, bytes);
            rest.extend(ahead_heap);
        }
    }
    if !rest.is_empty() && prelude.copies.is_some() {
        host.flush_prelude_sends(prelude);
    }
    rest
}

/// Logs inline-vs-copy-queue upload totals every 30 s when enabled.
pub(super) fn prelude_copy_line(frames: f64, c: &[u64; 2 * COPY_CLASSES + 2], waits: [u64; 2]) {
    if !enabled() {
        return;
    }
    struct Sum {
        since: Option<std::time::Instant>,
        frames: f64,
        prelude: [u64; 2 * COPY_CLASSES + 1],
        queue: [u64; 2 * COPY_CLASSES + 2],
        waits: [u64; 2],
        why: [u64; 3],
    }
    static SUM: Mutex<Sum> = Mutex::new(Sum {
        since: None,
        frames: 0.0,
        prelude: [0; 2 * COPY_CLASSES + 1],
        queue: [0; 2 * COPY_CLASSES + 2],
        waits: [0; 2],
        why: [0; 3],
    });
    let p: [u64; 2 * COPY_CLASSES + 1] =
        std::array::from_fn(|i| PRELUDE_COPY_COUNTS[i].swap(0, Ordering::Relaxed));
    let mut sum = SUM.lock().unwrap_or_else(|e| e.into_inner());
    let since = *sum.since.get_or_insert_with(std::time::Instant::now);
    sum.frames += frames;
    for (a, b) in sum.prelude.iter_mut().zip(p) {
        *a += b;
    }
    for (a, b) in sum.queue.iter_mut().zip(c) {
        *a += *b;
    }
    sum.waits[0] += waits[0];
    sum.waits[1] += waits[1];
    for (a, b) in sum.why.iter_mut().zip(&QUEUE_WHY) {
        *a += b.swap(0, Ordering::Relaxed);
    }
    if since.elapsed() < std::time::Duration::from_secs(30) {
        return;
    }
    let f = sum.frames.max(1.0);
    let mb = |v: u64| v as f64 / 1e6 / f;
    let bytes = |a: &[u64]| (0..COPY_CLASSES).map(|k| a[2 * k + 1]).sum::<u64>();
    let class = |k: CopyClass| mb(sum.queue[2 * k as usize + 1]);
    tracing::info!(
        "uploads per frame over {f:.0} frames: inline in submissions' own calls {:.2} MB in {:.1} lists; on copy queue \
         {:.2} MB in {:.1} lists (heap {:.2}, object {:.2}, taken {:.2}, pieces {:.2}; kept there: too large {:.2}, \
         not plain {:.2}, no prelude {:.2}); submissions behind copy queue {:.1}, of them {:.1} unreached \
         (LARP_PRELUDE_COPIES)",
        mb(bytes(&sum.prelude)),
        sum.prelude[2 * COPY_CLASSES] as f64 / f,
        mb(bytes(&sum.queue)),
        sum.queue[2 * COPY_CLASSES] as f64 / f,
        class(CopyClass::Heap),
        class(CopyClass::Object),
        class(CopyClass::Taken),
        class(CopyClass::Pieces),
        mb(sum.why[WHY_LARGE]),
        mb(sum.why[WHY_NOT_PLAIN]),
        mb(sum.why[WHY_NO_PRELUDE]),
        sum.waits[0] as f64 / f,
        sum.waits[1] as f64 / f,
    );
    *sum = Sum {
        since: Some(std::time::Instant::now()),
        frames: 0.0,
        prelude: [0; 2 * COPY_CLASSES + 1],
        queue: [0; 2 * COPY_CLASSES + 2],
        waits: [0; 2],
        why: [0; 3],
    };
}

#[cfg(test)]
mod tests {
    use super::{
        PRELUDE_BULK_BYTES, PRELUDE_COPY_BYTES, Written, parse_bulk_enabled, parse_enabled,
        size_limit,
    };

    #[test]
    fn prelude_copies_defaults_off_and_accepts_explicit_on_values() {
        assert!(!parse_enabled(None));
        assert!(!parse_enabled(Some("0")));
        assert!(!parse_enabled(Some("off")));
        assert!(!parse_enabled(Some("false")));
        assert!(parse_enabled(Some("1")));
        assert!(parse_enabled(Some(" on ")));
        assert!(parse_enabled(Some("ALL")));
    }

    #[test]
    fn bulk_limit_is_32mib_on_nvidia_unless_disabled() {
        assert!(parse_bulk_enabled(None));
        assert!(parse_bulk_enabled(Some("1")));
        assert!(!parse_bulk_enabled(Some("0")));
        assert!(!parse_bulk_enabled(Some("off")));
        assert_eq!(size_limit(true, true), PRELUDE_BULK_BYTES);
        assert_eq!(size_limit(true, false), PRELUDE_COPY_BYTES);
        assert_eq!(size_limit(false, true), PRELUDE_COPY_BYTES);
    }

    #[test]
    fn written_tracks_and_merges_overlapping_intervals() {
        let mut w = Written::default();
        assert!(!w.meets(1, 0, 64));
        w.add(1, 0, 64);
        w.add(1, 64, 64);
        assert!(w.meets(1, 32, 16));
        assert!(w.meets(1, 127, 8));
        assert!(!w.meets(1, 128, 16));
        assert!(!w.meets(2, 0, 64));
        w.clear();
        assert!(!w.meets(1, 0, 64));
    }
}
