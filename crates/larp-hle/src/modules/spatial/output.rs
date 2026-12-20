//! One shared-mode WASAPI stream. Keep COM interfaces on their creating
//! thread. The producer only copies one 256-frame block and wakes the worker.
mod route;
use super::mix::{Block, FRAMES};
use std::{
    collections::VecDeque,
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    time::Duration,
};
use windows::Win32::{
    Foundation::{E_FAIL, E_INVALIDARG, HANDLE},
    Media::Audio::*,
    System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    },
};
use windows_core::{Error, HRESULT, PCWSTR, Result};
use windows_sys::Win32::{
    Foundation::{CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle},
    System::Threading::{GetCurrentProcess, SetEvent},
};

const MAX_PACKETS: usize = 16;
const TIMEOUT: Duration = Duration::from_secs(3);
const UNAVAILABLE: HRESULT = SPTLAUDCLNT_E_RESOURCES_INVALIDATED;
static WRITTEN: AtomicU64 = AtomicU64::new(0);

pub(super) fn written() -> u64 {
    WRITTEN.load(Ordering::Relaxed)
}

#[derive(Clone)]
pub(super) enum Target {
    Default(ERole),
    Device(Vec<u16>),
}

impl Target {
    fn follows_default(&self, enabled: bool) -> bool {
        matches!(self, Self::Default(_)) && enabled
    }

    fn endpoint(&self) -> Result<IMMDevice> {
        // SAFETY: only on the worker's COM apartment. The device ID is
        // an owned NUL-terminated copy of the original selection.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            match self {
                Target::Default(role) => devices.GetDefaultAudioEndpoint(eRender, *role),
                Target::Device(id) => devices.GetDevice(PCWSTR(id.as_ptr())),
            }
        }
    }
}

struct Event(usize);
impl Event {
    fn copy(handle: HANDLE) -> Result<Self> {
        if handle.is_invalid() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: duplicate only within this process. The caller retains
        // the original. This worker owns and closes just its copy.
        unsafe {
            let process = GetCurrentProcess();
            let mut duplicate = ptr::null_mut();
            if DuplicateHandle(
                process,
                handle.0,
                process,
                &mut duplicate,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            ) == 0
            {
                return Err(Error::from_thread());
            }
            Ok(Self(duplicate as usize))
        }
    }
    fn signal(&self) -> Result<()> {
        // SAFETY: this is the worker's own live event handle.
        if unsafe { SetEvent(self.0 as _) } == 0 {
            return Err(Error::from_thread());
        }
        Ok(())
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: owned since DuplicateHandle.
        unsafe { CloseHandle(self.0 as _) };
    }
}

pub(super) enum Control {
    Start,
    Stop,
    Reset,
    Probe,
}
type Reply = mpsc::Sender<HRESULT>;
enum Message {
    Block,
    Control(Control, Reply),
}
type Queue = Arc<Mutex<VecDeque<Block>>>;

pub(super) struct Output {
    tx: SyncSender<Message>,
    queue: Queue,
}

impl Output {
    #[cfg(test)]
    pub fn capture() -> (Self, impl Fn() -> Option<Block>) {
        let (tx, rx) = mpsc::sync_channel(MAX_PACKETS);
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let observe = Arc::clone(&queue);
        (Self { tx, queue }, move || {
            let Message::Block = rx.try_recv().ok()? else {
                return None;
            };
            let mut blocks: std::sync::MutexGuard<'_, VecDeque<Block>> = observe.lock().unwrap();
            blocks.pop_front()
        })
    }

    pub fn open(target: Target, handle: HANDLE) -> Result<Self> {
        let event = Event::copy(handle)?;
        let queue = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_PACKETS)));
        let input = Arc::clone(&queue);
        let (tx, rx) = mpsc::sync_channel(MAX_PACKETS + 2);
        let (ready, wait) = mpsc::channel();
        std::thread::Builder::new()
            .name("Wine stereo output".into())
            .spawn(move || {
                let mut ready = Some(ready);
                let outcome = work(target, &event, input, rx, &mut ready);
                if let Err(e) = outcome {
                    if let Some(reply) = ready {
                        let _ = reply.send(e.code());
                    } else {
                        // Wake any waiter once. Its next call sees the closed receiver.
                        let _ = event.signal();
                    }
                    tracing::warn!(code = e.code().0, "Wine stereo output unavailable");
                }
            })
            .map_err(|_| Error::from_hresult(E_FAIL))?;
        ack(wait)?;
        Ok(Self { tx, queue })
    }

    pub fn control(&self, what: Control) -> Result<()> {
        let (reply, wait) = mpsc::channel();
        self.tx
            .try_send(Message::Control(what, reply))
            .map_err(|_| UNAVAILABLE)?;
        ack(wait)
    }

    pub fn push(&self, block: Block) -> Result<()> {
        let mut queue = self.queue.lock().unwrap_or_else(|p| p.into_inner());
        if queue.len() >= MAX_PACKETS {
            return Err(AUDCLNT_E_BUFFER_TOO_LARGE.into());
        }
        // Queue and wake are one operation. Never wait on WASAPI or
        // leave a stale block after a disconnected or full channel.
        self.tx.try_send(Message::Block).map_err(|_| UNAVAILABLE)?;
        queue.push_back(block);
        Ok(())
    }
}

fn ack(wait: Receiver<HRESULT>) -> Result<()> {
    wait.recv_timeout(TIMEOUT).map_err(|_| UNAVAILABLE)?.ok()
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: a successful CoInitializeEx on this worker.
        unsafe { CoUninitialize() };
    }
}

struct Player {
    id: Option<Vec<u16>>,
    client: IAudioClient,
    render: IAudioRenderClient,
    capacity: usize,
    started: bool,
}

impl Player {
    fn open(device: &IMMDevice, follow: bool) -> Result<Self> {
        let id = follow
            .then(|| super::endpoint::identifier(device).ok())
            .flatten();
        // SAFETY: all interfaces stay in this worker's COM apartment.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = WAVEFORMATEX {
                wFormatTag: 3,
                nChannels: 2,
                nSamplesPerSec: 48_000,
                nAvgBytesPerSec: 384_000,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                | AUDCLNT_STREAMFLAGS_NOPERSIST;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 1_000_000, 0, &format, None)?;
            let capacity = client.GetBufferSize()? as usize;
            if capacity < FRAMES {
                return Err(AUDCLNT_E_BUFFER_TOO_LARGE.into());
            }
            let render = client.GetService()?;
            Ok(Self {
                id,
                client,
                render,
                capacity,
                started: false,
            })
        }
    }

    fn stop(&mut self) -> Result<()> {
        if self.started {
            // SAFETY: the worker owns this started client.
            unsafe {
                self.client.Stop()?;
            }
            self.started = false;
        }
        Ok(())
    }

    fn pump(
        &mut self,
        queue: &Queue,
        event: &Event,
        requested: &mut bool,
    ) -> Result<(usize, usize)> {
        // SAFETY: the worker serializes all render calls and submits
        // only full stereo packets fitting the reported padding.
        unsafe {
            let mut padding = self.client.GetCurrentPadding()? as usize;
            let before = padding;
            let goals = levels(self.capacity, padding).ok_or(UNAVAILABLE)?;
            while padding + FRAMES <= goals.target {
                // Leave the packet in the queue until ReleaseBuffer succeeds.
                // Only this worker can remove it. Producers may append.
                let Some(block) = queue
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .front()
                    .copied()
                else {
                    break;
                };
                let dst = self.render.GetBuffer(FRAMES as u32)?;
                if dst.is_null() {
                    self.render.ReleaseBuffer(0, 0)?;
                    return Err(UNAVAILABLE.into());
                }
                ptr::copy_nonoverlapping(block.as_ptr().cast::<u8>(), dst, size_of::<Block>());
                self.render.ReleaseBuffer(FRAMES as u32, 0)?;
                queue.lock().unwrap_or_else(|p| p.into_inner()).pop_front();
                WRITTEN.fetch_add(FRAMES as u64, Ordering::Relaxed);
                padding += FRAMES;
            }
            if !self.started && goals.ready(padding) {
                self.client.Start()?;
                self.started = true;
            }
            if !*requested && padding + FRAMES <= goals.target {
                event.signal()?;
                *requested = true;
            }
            Ok((before, padding))
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Levels {
    prime: usize,
    target: usize,
}

impl Levels {
    fn ready(&self, padding: usize) -> bool {
        // On restart a partially consumed packet can leave a small
        // endpoint short of the prime but without room for another block.
        padding >= self.prime || (padding > 0 && padding + FRAMES > self.target)
    }
}

fn levels(capacity: usize, padding: usize) -> Option<Levels> {
    if capacity < FRAMES || padding > capacity {
        return None;
    }
    // Prime up to 21 ms before starting. The driver can consume audio
    // asynchronously. Never ask for more than a complete packet of room.
    let packets = (capacity / FRAMES).min(10);
    Some(Levels {
        prime: packets.min(4) * FRAMES,
        target: packets * FRAMES,
    })
}

fn work(
    target: Target,
    event: &Event,
    queue: Queue,
    rx: Receiver<Message>,
    ready: &mut Option<Reply>,
) -> Result<()> {
    // SAFETY: this is a new worker. Drop the player before its apartment.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
    }
    let _apartment = Apartment;
    let mut player = route::Route::open(target)?;
    if let Some(reply) = ready.take() {
        let _ = reply.send(HRESULT(0));
    }
    let mut running = false;
    let mut requested = false;
    loop {
        let msg = if running {
            match rx.recv_timeout(Duration::from_millis(2)) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        } else {
            match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return Ok(()),
            }
        };
        let mut ack = None;
        match msg {
            Some(Message::Control(control, reply)) => {
                match control {
                    Control::Start => running = true,
                    Control::Probe if running => player.probe()?,
                    Control::Probe => {
                        let _ = reply.send(E_INVALIDARG);
                        continue;
                    }
                    Control::Stop => {
                        player.stop()?;
                        running = false;
                        requested = false;
                    }
                    Control::Reset if running => {
                        let _ = reply.send(SPTLAUDCLNT_E_STREAM_NOT_STOPPED);
                        continue;
                    }
                    Control::Reset => {
                        player.reset()?;
                        queue.lock().unwrap_or_else(|p| p.into_inner()).clear();
                        requested = false;
                    }
                }
                ack = Some(reply);
            }
            Some(Message::Block) => requested = false,
            None => (),
        }
        if running {
            player.pump(&queue, event, &mut requested)?;
        }
        if let Some(reply) = ack {
            let _ = reply.send(HRESULT(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explicit_selection_cannot_be_redirected_by_the_default_role() {
        assert!(!Target::Device(vec![1, 0]).follows_default(true));
        for role in [eConsole, eMultimedia, eCommunications] {
            let target = Target::Default(role);
            assert!(target.follows_default(true));
            assert!(!target.follows_default(false));
        }
    }

    #[test]
    fn queue_never_submits_a_partial_packet_or_exceeds_capacity() {
        assert!(levels(255, 0).is_none());
        assert!(levels(4800, 4801).is_none());
        for capacity in [256, 480, 512, 1024, 1536, 2400, 4800, 9600] {
            let l = levels(capacity, capacity).unwrap();
            assert!((FRAMES..=capacity).contains(&l.prime));
            assert!(l.prime <= l.target && l.target <= capacity);
            assert!(l.target <= 10 * FRAMES);
            for padding in 0..=capacity {
                assert!(l.ready(padding) || padding + FRAMES <= l.target);
            }
            assert_eq!(l.prime % FRAMES, 0);
            assert_eq!(l.target % FRAMES, 0);
        }
    }
}
