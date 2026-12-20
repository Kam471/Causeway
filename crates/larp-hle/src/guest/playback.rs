//! WASAPI shared output. Check the playback clock and consumption of queued
//! frames across Stop / Reset / Start without playing test tones.
use std::time::{Duration, Instant};

use windows::Win32::{
    Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, IAudioClient, IAudioClock,
        IAudioRenderClient,
    },
    System::Com::CoTaskMemFree,
};

// Use ordinary Rust errors for stream checks. Constructing a custom COM
// error with text calls RoOriginateErrorW, a stub on Wine 10 that aborts.
type Error = Box<dyn std::error::Error + Send + Sync>;
type Result<T> = std::result::Result<T, Error>;

fn failure(reason: &'static str) -> Error {
    reason.into()
}

fn available(capacity: u32, padding: u32) -> Result<u32> {
    capacity
        .checked_sub(padding)
        .ok_or_else(|| failure("WASAPI padding exceeds the buffer size"))
}

fn queue_silence(render: &IAudioRenderClient, frames: u32) -> Result<()> {
    if frames == 0 {
        return Ok(());
    }
    // SAFETY: never request more than GetBufferSize minus current padding.
    // WASAPI's SILENT flag tells it to ignore the samples in the packet.
    // Release exactly the number requested, on the same thread.
    unsafe {
        render.GetBuffer(frames)?;
        render.ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
        Ok(())
    }
}

fn cycle(
    client: &IAudioClient,
    render: &IAudioRenderClient,
    clock: &IAudioClock,
    capacity: u32,
    frequency: u64,
) -> Result<()> {
    // SAFETY: all services belong to this initialized client in shared
    // render mode. Before starting, a new or reset stream has no data.
    unsafe {
        if client.GetCurrentPadding()? != 0 {
            return Err(failure("WASAPI queue was not empty before starting"));
        }
        queue_silence(render, capacity)?;
        let mut start = 0;
        clock.GetPosition(&mut start, None)?;
        client.Start()?;
        let result = (|| -> Result<()> {
            let begin = Instant::now();
            let mut last = start;
            let mut refills = 0;
            while begin.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(5));
                let mut position = 0;
                clock.GetPosition(&mut position, None)?;
                if position < last {
                    return Err(failure("WASAPI playback clock went backwards"));
                }
                last = position;
                let frames = available(capacity, client.GetCurrentPadding()?)?;
                if frames > 0 {
                    queue_silence(render, frames)?;
                    refills += 1;
                }
                // Require both the stream's own clock (in device units)
                // and its queue to have advanced. CPU time is only a bound.
                if refills >= 2 && position - start >= frequency.div_ceil(10) {
                    return Ok(());
                }
            }
            Err(failure("WASAPI playback clock or buffer stalled"))
        })();
        // Always stop a started client, including after a timeout or error.
        let stopped = client.Stop();
        result?;
        stopped?;
        client.Reset()?;
        Ok(())
    }
}

pub fn check() -> Result<()> {
    super::with_output(|client| {
        // SAFETY: initialize at the endpoint's mix format in shared output
        // mode, then free that COM allocation on both success and failure.
        unsafe {
            let format = client.GetMixFormat()?;
            if format.is_null() {
                return Err(failure("WASAPI returned no default mix format"));
            }
            let rate = (*format).nSamplesPerSec;
            let result = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, format, None);
            CoTaskMemFree(Some(format.cast()));
            result?;
            let capacity = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            let clock: IAudioClock = client.GetService()?;
            let frequency = clock.GetFrequency()?;
            if capacity == 0 || frequency == 0 || rate == 0 {
                return Err(failure("WASAPI reported an empty buffer or a zero rate"));
            }
            println!("WASAPI: silent shared output at {rate} Hz, {capacity} frames per buffer.");
            cycle(client, &render, &clock, capacity, frequency)?;
            cycle(client, &render, &clock, capacity, frequency)?;
        }
        println!(
            "WASAPI: playback clock and silent buffer refills advanced before and after restart."
        );
        Ok(())
    })
}

#[test]
fn never_submits_more_than_the_remaining_capacity() {
    assert_eq!(available(4800, 0).unwrap(), 4800);
    assert_eq!(available(4800, 4272).unwrap(), 528);
    assert_eq!(available(4800, 4800).unwrap(), 0);
    assert!(available(4800, 4801).is_err());
    assert!(available(4800, u32::MAX).is_err());
}
