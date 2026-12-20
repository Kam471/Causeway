//! Silent static-object test for the spatial-audio interface. Ordinary
//! IAudioClient playback can work even when this interface is unavailable.
use std::{
    mem::ManuallyDrop,
    ptr,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HANDLE,
    Media::Audio::{
        AUDCLNT_E_BUFFER_TOO_LARGE, AudioCategory_GameEffects, AudioObjectType_FrontLeft,
        AudioObjectType_FrontRight, ISpatialAudioClient, ISpatialAudioObject,
        ISpatialAudioObjectRenderStream,
        SpatialAudioObjectRenderStreamActivationParams as Activation, WAVEFORMATEX,
    },
    System::{
        Com::{BLOB, CLSCTX_ALL, CoTaskMemFree, StructuredStorage::*},
        Variant::VT_BLOB,
    },
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0},
    System::Threading::{CreateEventW, WaitForSingleObject},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const PACKETS: usize = 24;
const MAX_FRAMES: u32 = 4_800;

struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: this handle was created by check and is still owned by it.
        unsafe { CloseHandle(self.0.0) };
    }
}

struct Format(*mut WAVEFORMATEX);
impl Drop for Format {
    fn drop(&mut self) {
        // SAFETY: each successful GetFormat returns a COM allocation.
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

fn format(client: &ISpatialAudioClient) -> Result<Format> {
    // SAFETY: the client owns the enumerator, and Format owns each result.
    unsafe {
        let formats = client.GetSupportedAudioObjectFormatEnumerator()?;
        for i in 0..formats.GetCount()?.min(32) {
            let f = Format(formats.GetFormat(i)?);
            if !f.0.is_null()
                && (*f.0).nSamplesPerSec == 48_000
                && (*f.0).nChannels == 1
                && (*f.0).nBlockAlign == 4
                && (*f.0).wBitsPerSample == 32
                && matches!((*f.0).wFormatTag, 3 | 0xfffe)
            {
                client.IsAudioObjectFormatSupported(f.0)?;
                return Ok(f);
            }
        }
    }
    Err("no 48 kHz mono object format".into())
}

fn bytes(frames: u32, max: u32, bytes: u32) -> Result<usize> {
    if (1..=MAX_FRAMES).contains(&max) && (1..=max).contains(&frames) && bytes == frames * 4 {
        Ok(bytes as usize)
    } else {
        Err("spatial audio object returned a bad buffer size".into())
    }
}

fn fill(objects: &[ISpatialAudioObject; 2], frames: u32, max: u32) -> Result<()> {
    let mut previous = ptr::null_mut();
    for object in objects {
        let mut data = ptr::null_mut();
        let mut size = 0;
        // SAFETY: within a successful update, GetBuffer returns a writable
        // span of size bytes lasting to EndUpdatingAudioObjects.
        unsafe {
            object.GetBuffer(&mut data, &mut size)?;
            if data.is_null() || data == previous {
                return Err("spatial audio object buffers missing or aliased".into());
            }
            previous = data;
            data.write_bytes(0, bytes(frames, max, size)?);
        }
    }
    Ok(())
}

// Wine 11's Core Audio driver signals on a timer while the output callback
// consumes samples independently. A timer tick does not guarantee a full
// period of space. Wine releases its Begin state on BUFFER_TOO_LARGE.
// Require a new event and a successful Begin + End for every packet.
const MAX_DEFERRED: usize = PACKETS * 4;
const ROOM_LIMIT: Duration = Duration::from_millis(250);

#[derive(Default)]
struct Progress {
    pcm: bool,
    timed: bool,
    stage: &'static str,
    busy: usize,
    streak: usize,
    longest: usize,
    since: Option<Instant>,
    packets: usize,
}

impl Progress {
    fn event_timeout(&self, now: Instant) -> u32 {
        match self.since {
            None => 2_000,
            Some(start) => ROOM_LIMIT
                .saturating_sub(now.saturating_duration_since(start))
                .as_millis() as u32,
        }
    }

    fn wait_for_room(&mut self, hr: windows_core::HRESULT, now: Instant) -> bool {
        if self.pcm || hr != AUDCLNT_E_BUFFER_TOO_LARGE {
            return false;
        }
        if self.timed {
            if self.busy >= MAX_DEFERRED || self.event_timeout(now) == 0 {
                return false;
            }
            self.since.get_or_insert(now);
        } else if self.busy >= 8 {
            return false;
        }
        self.busy += 1;
        self.streak += 1;
        self.longest = self.longest.max(self.streak);
        true
    }

    fn completed(&mut self) {
        self.since = None;
        self.streak = 0;
        self.packets += 1;
    }
}

fn cycle(
    stream: &ISpatialAudioObjectRenderStream,
    event: &Event,
    objects: &[ISpatialAudioObject; 2],
    max: u32,
    recover: bool,
    gap: bool,
    progress: &mut Progress,
) -> Result<u32> {
    let mut frames = 0;
    // SAFETY: the live event and objects belong to the stream. Pair all
    // successful starts and updates, even after a failed buffer check.
    unsafe {
        progress.stage = "start";
        stream.Start()?;
        let result = (|| -> Result<()> {
            let mut packet = 0;
            while packet < PACKETS {
                progress.stage = if progress.since.is_some() {
                    "room"
                } else {
                    "event"
                };
                let timeout = progress.event_timeout(Instant::now());
                if timeout == 0
                    || WaitForSingleObject(event.0.0, timeout) != WAIT_OBJECT_0
                    || progress.event_timeout(Instant::now()) == 0
                {
                    return Err("spatial audio update event stalled".into());
                }
                if recover && packet == PACKETS / 2 {
                    // The stream is running and has issued an update event.
                    // A reopen must preserve that outstanding request.
                    progress.stage = "reopen";
                    crate::modules::spatial::probe_reopen(stream)?;
                }
                if gap && packet == PACKETS / 2 {
                    progress.stage = "drain";
                    crate::modules::spatial::probe_drain(stream)?;
                }
                let mut available = 0;
                let mut count = 0;
                progress.stage = "begin";
                if let Err(e) = stream.BeginUpdatingAudioObjects(&mut available, &mut count) {
                    if progress.wait_for_room(e.code(), Instant::now()) {
                        continue;
                    }
                    return Err(e.into());
                }
                progress.stage = "buffer";
                let written = fill(objects, count, max);
                let end = stream.EndUpdatingAudioObjects();
                written?;
                progress.stage = "end";
                end?;
                frames += count;
                packet += 1;
                progress.completed();
            }
            if gap {
                progress.stage = "refill";
                crate::modules::spatial::probe_refill(stream)?;
            }
            Ok(())
        })();
        let stopped = stream.Stop();
        result?;
        progress.stage = "stop";
        stopped?;
    }
    Ok(frames)
}

pub fn check() -> Result<()> {
    let pcm = crate::modules::spatial::enabled();
    let before = crate::modules::spatial::written();
    let mut progress = Progress {
        pcm,
        timed: !pcm && larp_gpu::on_wine() && larp_core::switch_on("LARP_WINE_SPATIAL_WAIT"),
        stage: "endpoint",
        ..Default::default()
    };
    let result: Result<()> = super::with_endpoint(true, |endpoint| {
        // SAFETY: all pointers in the borrowed VT_BLOB and activation parameters
        // stay valid through activation. The event outlives the stream.
        unsafe {
            progress.stage = "client";
            let client: ISpatialAudioClient = endpoint.Activate(CLSCTX_ALL, None)?;
            progress.stage = "format";
            let format = format(&client)?;
            let max = client.GetMaxFrameCount(format.0)?;
            if !(1..=MAX_FRAMES).contains(&max) {
                return Err("invalid spatial audio packet limit".into());
            }
            let raw = CreateEventW(ptr::null(), 0, 0, ptr::null());
            if raw.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            let event = Event(HANDLE(raw));
            let mut activation = Activation {
                ObjectFormat: format.0,
                StaticObjectTypeMask: AudioObjectType_FrontLeft | AudioObjectType_FrontRight,
                Category: AudioCategory_GameEffects,
                EventHandle: event.0,
                ..Default::default()
            };
            let params = PROPVARIANT {
                Anonymous: PROPVARIANT_0 {
                    Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                        vt: VT_BLOB,
                        Anonymous: PROPVARIANT_0_0_0 {
                            blob: BLOB {
                                cbSize: size_of::<Activation>() as u32,
                                pBlobData: (&raw mut activation).cast(),
                            },
                        },
                        ..Default::default()
                    }),
                },
            };
            progress.stage = "stream";
            let stream: ISpatialAudioObjectRenderStream =
                client.ActivateSpatialAudioStream(&params)?;
            let retry = crate::modules::spatial::retry();
            if retry {
                crate::modules::spatial::probe_counts(&stream)?;
            }
            progress.stage = "objects";
            let objects = [
                stream.ActivateSpatialAudioObject(AudioObjectType_FrontLeft)?,
                stream.ActivateSpatialAudioObject(AudioObjectType_FrontRight)?,
            ];
            let recovery = pcm && crate::modules::spatial::follow();
            let buffered = pcm && crate::modules::spatial::buffered();
            let mut total = cycle(
                &stream,
                &event,
                &objects,
                max,
                recovery,
                false,
                &mut progress,
            )?;
            total += cycle(
                &stream,
                &event,
                &objects,
                max,
                false,
                buffered,
                &mut progress,
            )?;
            if retry {
                let (attempted, recovered) = crate::modules::spatial::probe_counts(&stream)?;
                println!("Spatial audio: {recovered} of {attempted} native retries recovered.");
            }
            println!("Spatial audio: buffered restart after a gap {buffered}.");
            progress.stage = "delivery";
            println!("Spatial audio: simulated output recovery {recovery}.");
            if pcm {
                let written = crate::modules::spatial::written().saturating_sub(before);
                if written != u64::from(total) || max != 256 {
                    return Err("Wine stereo worker did not submit the object stream".into());
                }
                println!("Spatial audio: {written} stereo frames written to WASAPI.");
            }
            println!("Spatial audio: Wine stereo mix {pcm}.");
            println!(
                "Spatial audio: 2 static objects at 48000 Hz, {max} frames maximum, {total} frames submitted."
            );
            println!("Spatial audio: 48 silent object updates completed across two starts.");
            Ok(())
        }
    });
    println!(
        "Spatial audio: {} full-buffer events deferred.",
        progress.busy
    );
    println!(
        "Spatial audio: {} consecutive deferrals at most.",
        progress.longest
    );
    if result.is_err() {
        println!(
            "Spatial audio: stopped at {} after {} complete updates.",
            progress.stage, progress.packets
        );
    }
    result
}

#[test]
fn only_a_full_native_buffer_can_wait_again_and_the_legacy_limit_spans_both_starts() {
    let start = Instant::now();
    for timed in [false, true] {
        let mut progress = Progress {
            timed,
            ..Default::default()
        };
        assert!(!progress.wait_for_room(
            windows::Win32::Media::Audio::SPTLAUDCLNT_E_OUT_OF_ORDER,
            start
        ));
        assert!(!progress.wait_for_room(
            windows::Win32::Media::Audio::AUDCLNT_E_DEVICE_INVALIDATED,
            start
        ));
        assert_eq!(progress.busy, 0);
        let mut mixed = Progress {
            pcm: true,
            timed,
            ..Default::default()
        };
        assert!(!mixed.wait_for_room(AUDCLNT_E_BUFFER_TOO_LARGE, start));
    }
    let mut legacy = Progress::default();
    for _ in 0..8 {
        assert!(legacy.wait_for_room(AUDCLNT_E_BUFFER_TOO_LARGE, start));
        legacy.completed();
    }
    assert!(!legacy.wait_for_room(AUDCLNT_E_BUFFER_TOO_LARGE, start));
    assert_eq!((legacy.busy, legacy.longest), (8, 1));
}

#[test]
fn early_timer_ticks_require_real_progress_before_the_deadline() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut p = Progress {
        timed: true,
        ..Default::default()
    };
    assert_eq!(p.event_timeout(start), 2_000);
    for ms in (0..120).step_by(10) {
        assert!(p.wait_for_room(AUDCLNT_E_BUFFER_TOO_LARGE, at(ms)));
    }
    assert_eq!((p.busy, p.longest, p.packets), (12, 12, 0));
    assert_eq!(p.event_timeout(at(120)), 130);
    assert_eq!(p.event_timeout(at(249)), 1);
    assert_eq!(p.event_timeout(at(250)), 0);
    assert!(!p.wait_for_room(AUDCLNT_E_BUFFER_TOO_LARGE, at(250)));
    assert_eq!(p.packets, 0);
}

#[test]
fn only_a_complete_update_resets_the_room_deadline_and_total_is_bounded() {
    let start = Instant::now();
    let mut p = Progress {
        timed: true,
        ..Default::default()
    };
    for n in 0..PACKETS * 2 {
        let now = start + Duration::from_millis(n as u64 * 300);
        assert_eq!(p.event_timeout(now), 2_000);
        for _ in 0..2 {
            assert!(p.wait_for_room(AUDCLNT_E_BUFFER_TOO_LARGE, now));
        }
        p.completed();
    }
    assert!(!p.wait_for_room(AUDCLNT_E_BUFFER_TOO_LARGE, start + Duration::from_secs(15)));
    assert_eq!((p.busy, p.longest, p.packets), (96, 2, 48));
}

#[test]
fn an_object_cannot_exceed_the_advertised_packet_or_report_partial_samples() {
    assert_eq!(bytes(256, 480, 1024).unwrap(), 1024);
    for bad in [
        (0, 480, 0),
        (481, 480, 1924),
        (1, 4801, 4),
        (480, 480, 1919),
        (u32::MAX, u32::MAX, 0),
    ] {
        assert!(bytes(bad.0, bad.1, bad.2).is_err());
    }
}
