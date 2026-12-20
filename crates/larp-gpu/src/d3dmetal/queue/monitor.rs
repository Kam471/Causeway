//! Per-queue copy witness. The presentation thread checks the previous
//! sample only after its private fence completes. Missing work triggers a
//! synchronous confirmation with a new allocator, buffer pair and fence.
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::{Decision, after_retry, retired, stamp};

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        #[cfg(feature = "diagnostics")]
        if crate::host::timing_run() {
            return false;
        }
        super::super::backend() == super::super::Backend::D3DMetal
            && crate::portswitch::env_on("LARP_METAL_QUEUE_RECOVERY")
    })
}

type Words = [u64; 2];
const BYTES: usize = std::mem::size_of::<Words>();

/// The allocator is deliberately never reset. Each execution uses the
/// same closed list after the preceding copy has retired.
#[derive(Clone)]
struct Resources {
    source: ID3D12Resource,
    target: ID3D12Resource,
    list: ID3D12CommandList,
    _allocator: ID3D12CommandAllocator,
    fence: ID3D12Fence,
}

struct Marker {
    held: Resources,
    ticket: u64,
    pending: bool,
    last_work: u64,
}

impl Drop for Marker {
    fn drop(&mut self) {
        if self.pending {
            // A failed Signal or timed-out diagnostic cannot establish
            // retirement. Keep the objects until process teardown.
            std::mem::forget(self.held.clone());
        }
    }
}

impl Marker {
    fn new(device: &ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE) -> Result<Self> {
        let source = crate::guest::buffer(
            device,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            BYTES as u64,
        )?;
        let target = crate::guest::buffer(
            device,
            D3D12_HEAP_TYPE_READBACK,
            D3D12_RESOURCE_STATE_COPY_DEST,
            BYTES as u64,
        )?;
        // SAFETY: the heaps support the required copy states and both
        // ranges cover exactly BYTES. All objects have the same device.
        unsafe {
            // Initialize the CPU-visible bytes even when the first copy
            // is deliberately omitted by the diagnostic.
            let mut ptr = std::ptr::null_mut();
            target.Map(0, Some(&D3D12_RANGE::default()), Some(&mut ptr))?;
            ensure!(!ptr.is_null(), "cannot initialize queue marker result");
            ptr.cast::<Words>().write_unaligned([0, 0]);
            target.Unmap(0, None);
            let allocator = device.CreateCommandAllocator(kind)?;
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, kind, &allocator, None)?;
            list.CopyBufferRegion(&target, 0, &source, 0, BYTES as u64);
            list.Close()?;
            let held = Resources {
                source,
                target,
                list: list.cast()?,
                _allocator: allocator,
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
            };
            Ok(Self {
                held,
                ticket: 0,
                pending: false,
                last_work: 0,
            })
        }
    }

    fn issue(&mut self, queue: &ID3D12CommandQueue, mode: Delivery) -> Result<()> {
        ensure!(!self.pending, "queue marker is still in flight");
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.ticket = super::ticket(&NEXT).context("queue marker counter exhausted")?;
        // SAFETY: the previous execution has retired. The source is an
        // upload buffer of exactly one stamp and is unmapped before use.
        unsafe {
            let mut ptr = std::ptr::null_mut();
            self.held
                .source
                .Map(0, Some(&D3D12_RANGE::default()), Some(&mut ptr))?;
            ensure!(!ptr.is_null(), "cannot map queue marker source");
            ptr.cast::<Words>().write_unaligned(stamp(self.ticket));
            self.held.source.Unmap(0, None);
            self.pending = true;
            if matches!(mode, Delivery::Copy) {
                crate::residency::execute(queue, &[Some(self.held.list.clone())]);
            }
            queue.Signal(&self.held.fence, self.ticket)?;
        }
        Ok(())
    }

    fn poll(&mut self) -> Result<Option<bool>> {
        ensure!(self.pending, "queue marker was not issued");
        // SAFETY: the private fence and target live together. Only a
        // successful retirement permits a CPU read or list reuse.
        unsafe {
            let completed = self.held.fence.GetCompletedValue();
            if !retired(self.ticket, completed).map_err(anyhow::Error::msg)? {
                return Ok(None);
            }
            self.pending = false;
            let mut ptr = std::ptr::null_mut();
            let range = D3D12_RANGE {
                Begin: 0,
                End: BYTES,
            };
            self.held.target.Map(0, Some(&range), Some(&mut ptr))?;
            ensure!(!ptr.is_null(), "cannot map queue marker result");
            let value = ptr.cast::<Words>().read_unaligned();
            self.held.target.Unmap(0, Some(&D3D12_RANGE::default()));
            Ok(Some(value == stamp(self.ticket)))
        }
    }

    fn wait(&mut self) -> Result<bool> {
        let start = Instant::now();
        loop {
            if let Some(ok) = self.poll()? {
                return Ok(ok);
            }
            ensure!(
                start.elapsed() < Duration::from_secs(15),
                "queue marker fence timed out"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[derive(Clone, Copy)]
enum Delivery {
    Copy,
    /// Omit the copy in the explicit synthetic diagnostic only. There
    /// is no need to induce a GPU timeout to test recovery.
    SignalOnly,
}

/// Ordinary command lists, queue waits, tile updates, and DXGI must all
/// see the same active queue. The original COM reference remains valid
/// for callers finishing a query across the change.
pub(crate) struct Queue {
    original: ID3D12CommandQueue,
    replacement: OnceLock<ID3D12CommandQueue>,
    marker: Mutex<Option<Marker>>,
}

impl Queue {
    pub(crate) fn new(original: ID3D12CommandQueue) -> Self {
        Self {
            original,
            replacement: OnceLock::new(),
            marker: Mutex::new(None),
        }
    }

    #[inline]
    pub(crate) fn current(&self) -> &ID3D12CommandQueue {
        self.replacement.get().unwrap_or(&self.original)
    }

    /// Called by the presenter. A busy queue is left alone, and a queue
    /// that received no work does not need another marker.
    pub(crate) fn missed(&self, device: &ID3D12Device, submitted: u64) -> Result<bool> {
        if submitted == 0 {
            return Ok(false);
        }
        let mut state = self.marker.lock().unwrap_or_else(|e| e.into_inner());
        let queue = self.current();
        let mark = match state.as_mut() {
            Some(m) => m,
            // SAFETY: a plain query of this queue.
            None => state.insert(Marker::new(device, unsafe { queue.GetDesc() }.Type)?),
        };
        if mark.pending {
            match mark.poll()? {
                None => return Ok(false),
                Some(false) => return Ok(true),
                Some(true) => {}
            }
        }
        if mark.last_work != submitted {
            mark.issue(queue, Delivery::Copy)?;
            mark.last_work = submitted;
        }
        Ok(false)
    }

    /// Caller excludes submissions and has drained previous work.
    pub(crate) fn recover(&self, device: &ID3D12Device) -> Result<bool> {
        self.retry(device, Delivery::Copy, Delivery::Copy)
    }

    fn retry(
        &self,
        device: &ID3D12Device,
        confirmation: Delivery,
        trial: Delivery,
    ) -> Result<bool> {
        // SAFETY: a plain query. A replacement must have the same
        // command list type, priority, flags and node as the old queue.
        let desc = unsafe { self.current().GetDesc() };
        let mut mark = Marker::new(device, desc.Type)?;
        mark.issue(self.current(), confirmation)?;
        let ok = mark.wait().context("confirm missing queue copy")?;
        match after_retry(ok, self.replacement.get().is_some()) {
            Decision::Keep => {
                *self.marker.lock().unwrap_or_else(|e| e.into_inner()) = Some(mark);
                return Ok(false);
            }
            Decision::Stop => bail!("the replacement queue also stopped accepting work"),
            Decision::Replace => {}
        }
        // SAFETY: the candidate has the same device as all resources.
        unsafe { device.GetDeviceRemovedReason()? };
        let candidate = unsafe { device.CreateCommandQueue(&desc)? };
        mark.issue(&candidate, trial)?;
        ensure!(
            mark.wait()?,
            "new queue signalled without completing its test copy"
        );
        self.replacement
            .set(candidate)
            .map_err(|_| anyhow::anyhow!("queue changed during recovery"))?;
        *self.marker.lock().unwrap_or_else(|e| e.into_inner()) = Some(mark);
        Ok(true)
    }
}

/// A fence-only submission simulates the specific lost-copy symptom
/// without making the driver hang. Return the verified new queue so
/// graphics can also exercise a fresh swap chain on the original window.
pub(crate) fn exercise(
    device: &ID3D12Device,
    original: &ID3D12CommandQueue,
) -> Result<ID3D12CommandQueue> {
    let queue = Queue::new(original.clone());
    let miss = |work| -> Result<()> {
        ensure!(
            !queue.missed(device, work)?,
            "unexpected pending queue loss"
        );
        {
            let mut state = queue.marker.lock().unwrap_or_else(|e| e.into_inner());
            let mark = state.as_mut().context("missing test marker")?;
            ensure!(mark.wait()?, "initial queue copy missing");
            // The production check must reject the previous value even
            // though the fence will pass this new submission.
            mark.issue(queue.current(), Delivery::SignalOnly)?;
        }
        let start = Instant::now();
        while !queue.missed(device, work)? {
            ensure!(
                start.elapsed() < Duration::from_secs(15),
                "stale stamp accepted or fence not reached"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    };
    miss(1)?;
    ensure!(
        !queue.recover(device)?,
        "a working queue was unnecessarily replaced"
    );
    ensure!(
        queue.current() == original,
        "wrong queue after a successful retry"
    );
    miss(2)?;
    ensure!(
        queue
            .retry(device, Delivery::SignalOnly, Delivery::SignalOnly)
            .is_err(),
        "a failed candidate passed the copy check"
    );
    ensure!(
        queue.current() == original,
        "a failed candidate replaced the original"
    );
    miss(3)?;
    ensure!(
        queue.retry(device, Delivery::SignalOnly, Delivery::Copy)?,
        "persistent loss did not replace the queue"
    );
    ensure!(
        queue.current() != original,
        "queue did not change after two losses"
    );
    miss(4)?;
    ensure!(
        queue
            .retry(device, Delivery::SignalOnly, Delivery::Copy)
            .is_err(),
        "a second replacement was accepted"
    );
    Ok(queue.current().clone())
}

/// After submissions have been excluded, prove that *both* queues execute
/// work following the last use of the shared image locks. A completed
/// fence alone is insufficient. Do not reuse the monitoring samples.
fn witnesses(
    device: &ID3D12Device,
    queues: [&ID3D12CommandQueue; 2],
    modes: [Delivery; 2],
) -> Result<bool> {
    for (queue, mode) in queues.into_iter().zip(modes) {
        // SAFETY: a query on the caller's retained queue.
        let mut marker = Marker::new(device, unsafe { queue.GetDesc() }.Type)?;
        marker.issue(queue, mode)?;
        if !marker.wait()? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn confirm_pair(device: &ID3D12Device, queues: &[Queue; 2]) -> Result<bool> {
    witnesses(
        device,
        [queues[0].current(), queues[1].current()],
        [Delivery::Copy; 2],
    )
}

/// Private diagnostic queues only. Omitting either copy must prevent a
/// reset even though both fences can report completion.
pub(crate) fn exercise_pair(
    device: &ID3D12Device,
    mut observe: impl FnMut(bool) -> Result<()>,
) -> Result<()> {
    let new = |kind| -> Result<ID3D12CommandQueue> {
        // SAFETY: the descriptor selects a supported private queue type.
        Ok(unsafe {
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: kind,
                ..Default::default()
            })?
        })
    };
    let queues = [
        Queue::new(new(D3D12_COMMAND_LIST_TYPE_DIRECT)?),
        Queue::new(new(D3D12_COMMAND_LIST_TYPE_COMPUTE)?),
    ];
    for skip in 0..2 {
        let mut modes = [Delivery::Copy; 2];
        modes[skip] = Delivery::SignalOnly;
        let result = witnesses(device, [queues[0].current(), queues[1].current()], modes)?;
        ensure!(!result, "a missing image lock witness was accepted");
        observe(result)?;
    }
    let confirmed = confirm_pair(device, &queues)?;
    ensure!(confirmed, "both image lock witnesses must complete");
    observe(confirmed)
}
