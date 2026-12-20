//! Silent static-object test for the spatial-audio interface. Ordinary
//! IAudioClient playback can work even when this interface is unavailable.
use std::{mem::ManuallyDrop, ptr};
use windows::Win32::{
    Foundation::HANDLE,
    Media::Audio::{
        AudioCategory_GameEffects, AudioObjectType_FrontLeft, AudioObjectType_FrontRight,
        ISpatialAudioClient, ISpatialAudioObject, ISpatialAudioObjectRenderStream,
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

fn cycle(
    stream: &ISpatialAudioObjectRenderStream,
    event: &Event,
    objects: &[ISpatialAudioObject; 2],
    max: u32,
    recover: bool,
) -> Result<u32> {
    let mut frames = 0;
    // SAFETY: the live event and objects belong to the stream. Pair all
    // successful starts and updates, even after a failed buffer check.
    unsafe {
        stream.Start()?;
        let result = (|| -> Result<()> {
            for packet in 0..PACKETS {
                if WaitForSingleObject(event.0.0, 2_000) != WAIT_OBJECT_0 {
                    return Err("spatial audio update event stalled".into());
                }
                if recover && packet == PACKETS / 2 {
                    // The stream is running and has issued an update event.
                    // A reopen must preserve that outstanding request.
                    crate::modules::spatial::probe_reopen(stream)?;
                }
                let mut available = 0;
                let mut count = 0;
                stream.BeginUpdatingAudioObjects(&mut available, &mut count)?;
                let written = fill(objects, count, max);
                let end = stream.EndUpdatingAudioObjects();
                written?;
                end?;
                frames += count;
            }
            Ok(())
        })();
        let stopped = stream.Stop();
        result?;
        stopped?;
    }
    Ok(frames)
}

pub fn check() -> Result<()> {
    let pcm = crate::modules::spatial::enabled();
    let before = crate::modules::spatial::written();
    super::with_endpoint(true, |endpoint| {
        // SAFETY: all pointers in the borrowed VT_BLOB and activation parameters
        // stay valid through activation. The event outlives the stream.
        unsafe {
            let client: ISpatialAudioClient = endpoint.Activate(CLSCTX_ALL, None)?;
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
            let stream: ISpatialAudioObjectRenderStream =
                client.ActivateSpatialAudioStream(&params)?;
            let objects = [
                stream.ActivateSpatialAudioObject(AudioObjectType_FrontLeft)?,
                stream.ActivateSpatialAudioObject(AudioObjectType_FrontRight)?,
            ];
            let recovery = pcm && crate::modules::spatial::follow();
            let mut total = cycle(&stream, &event, &objects, max, recovery)?;
            total += cycle(&stream, &event, &objects, max, false)?;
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
    })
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
