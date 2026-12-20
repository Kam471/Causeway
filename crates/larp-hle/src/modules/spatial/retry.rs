//! Optional pacing for Wine's own spatial mixer. Wine can signal before
//! its shared endpoint has room for another period. On a full buffer its
//! Begin call leaves no update open, so one fresh event permits one retry.
//! All objects, formats and audio samples remain owned by the native stream.
use super::{client::activation, output::Event};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use windows::Win32::{
    Foundation::E_POINTER, Media::Audio::*, System::Com::StructuredStorage::PROPVARIANT,
};
use windows_core::{GUID, Interface, Result, implement};

const WAIT_MS: u32 = 20;

#[derive(Default)]
struct Retry {
    // The low bit means running. A new Begin or a lifecycle change
    // invalidates any outstanding wait without blocking Stop on it.
    serial: AtomicU64,
    attempted: AtomicU32,
    recovered: AtomicU32,
}

impl Retry {
    fn running(&self, on: bool) {
        let _ = self
            .serial
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                Some((old.wrapping_add(2) & !1) | u64::from(on))
            });
    }

    fn begin(
        &self,
        mut call: impl FnMut() -> Result<()>,
        event: impl FnOnce() -> bool,
    ) -> Result<()> {
        let turn = self.serial.fetch_add(2, Ordering::AcqRel).wrapping_add(2);
        let error = match call() {
            Err(e) if e.code() == AUDCLNT_E_BUFFER_TOO_LARGE && turn & 1 != 0 => e,
            result => return result,
        };
        if self.serial.load(Ordering::Acquire) != turn
            || !event()
            || self.serial.load(Ordering::Acquire) != turn
        {
            return Err(error);
        }
        self.attempted.fetch_add(1, Ordering::Relaxed);
        call()?;
        self.recovered.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

#[implement(ISpatialAudioClient)]
struct Client(ISpatialAudioClient);

pub(super) fn wrap(original: ISpatialAudioClient) -> ISpatialAudioClient {
    Client(original).into()
}

impl ISpatialAudioClient_Impl for Client_Impl {
    fn GetStaticObjectPosition(
        &self,
        kind: AudioObjectType,
        x: *mut f32,
        y: *mut f32,
        z: *mut f32,
    ) -> Result<()> {
        // SAFETY: pass the original caller's outputs to the same COM method.
        unsafe { self.0.GetStaticObjectPosition(kind, x, y, z) }
    }

    fn GetNativeStaticObjectTypeMask(&self) -> Result<AudioObjectType> {
        // SAFETY: the wrapper holds a live reference throughout.
        unsafe { self.0.GetNativeStaticObjectTypeMask() }
    }

    fn GetMaxDynamicObjectCount(&self) -> Result<u32> {
        // SAFETY: no caller-owned buffers.
        unsafe { self.0.GetMaxDynamicObjectCount() }
    }

    fn GetSupportedAudioObjectFormatEnumerator(&self) -> Result<IAudioFormatEnumerator> {
        // SAFETY: transfer Wine's returned reference unchanged.
        unsafe { self.0.GetSupportedAudioObjectFormatEnumerator() }
    }

    fn GetMaxFrameCount(&self, format: *const WAVEFORMATEX) -> Result<u32> {
        // SAFETY: borrow the caller's format just for this call.
        unsafe { self.0.GetMaxFrameCount(format) }
    }

    fn IsAudioObjectFormatSupported(&self, format: *const WAVEFORMATEX) -> Result<()> {
        // SAFETY: borrow the caller's format just for this call.
        unsafe { self.0.IsAudioObjectFormatSupported(format) }
    }

    fn IsSpatialAudioStreamAvailable(
        &self,
        iid: *const GUID,
        params: *const PROPVARIANT,
    ) -> Result<()> {
        // SAFETY: no pointer escapes this COM call.
        unsafe { self.0.IsSpatialAudioStreamAvailable(iid, Some(params)) }
    }

    fn ActivateSpatialAudioStream(
        &self,
        params: *const PROPVARIANT,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if iid.is_null() || out.is_null() || params.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: ask the original client first. Only adopt its reference
        // after a successful activation for this precise interface. If the
        // handle cannot be duplicated, leave the original output untouched.
        unsafe {
            (self.0.vtable().ActivateSpatialAudioStream)(self.0.as_raw(), params, iid, out).ok()?;
            if iid.read_unaligned() == ISpatialAudioObjectRenderStream::IID
                && !(*out).is_null()
                && let Ok(spec) = activation(params)
                && let Ok(event) = Event::copy(spec.EventHandle)
            {
                let original = ISpatialAudioObjectRenderStream::from_raw(*out);
                let stream: ISpatialAudioObjectRenderStream = Stream {
                    original,
                    event,
                    retry: Retry::default(),
                }
                .into();
                out.write(stream.into_raw());
            }
        }
        Ok(())
    }
}

#[implement(ISpatialAudioObjectRenderStream)]
struct Stream {
    original: ISpatialAudioObjectRenderStream,
    event: Event,
    retry: Retry,
}

impl ISpatialAudioObjectRenderStreamBase_Impl for Stream_Impl {
    fn GetAvailableDynamicObjectCount(&self) -> Result<u32> {
        // SAFETY: the original stream remains live.
        unsafe { self.original.GetAvailableDynamicObjectCount() }
    }

    fn GetService(&self, iid: *const GUID, service: *mut *mut c_void) -> Result<()> {
        // SAFETY: generic GetService forwards the caller's IID and output slot.
        unsafe {
            (self.original.vtable().base__.GetService)(self.original.as_raw(), iid, service).ok()
        }
    }

    fn Start(&self) -> Result<()> {
        // SAFETY: lifecycle requests refer to this stream only.
        unsafe { self.original.Start()? };
        self.retry.running(true);
        Ok(())
    }

    fn Stop(&self) -> Result<()> {
        // SAFETY: preserve the original HRESULT on failure.
        unsafe { self.original.Stop()? };
        self.retry.running(false);
        Ok(())
    }

    fn Reset(&self) -> Result<()> {
        // SAFETY: preserve the original HRESULT on failure.
        unsafe { self.original.Reset()? };
        self.retry.running(false);
        Ok(())
    }

    fn BeginUpdatingAudioObjects(&self, available: *mut u32, frames: *mut u32) -> Result<()> {
        if available.is_null() || frames.is_null() {
            return Err(E_POINTER.into());
        }
        self.retry.begin(
            // SAFETY: both outputs are borrowed for the duration of Begin.
            // No successful Begin is retried or paired with an extra End.
            || unsafe { self.original.BeginUpdatingAudioObjects(available, frames) },
            || self.event.notified(WAIT_MS),
        )
    }

    fn EndUpdatingAudioObjects(&self) -> Result<()> {
        // SAFETY: forward the original caller's End exactly once.
        unsafe { self.original.EndUpdatingAudioObjects() }
    }
}

impl ISpatialAudioObjectRenderStream_Impl for Stream_Impl {
    fn ActivateSpatialAudioObject(&self, kind: AudioObjectType) -> Result<ISpatialAudioObject> {
        // SAFETY: transfer Wine's returned object and reference unchanged.
        unsafe { self.original.ActivateSpatialAudioObject(kind) }
    }
}

/// Query only a stream made by this implementation.
pub(crate) fn probe_counts(stream: &ISpatialAudioObjectRenderStream) -> Result<(u32, u32)> {
    let wrapper = stream.cast_object_ref::<Stream>()?;
    Ok((
        wrapper.retry.attempted.load(Ordering::Relaxed),
        wrapper.retry.recovered.load(Ordering::Relaxed),
    ))
}

#[cfg(test)]
mod tests;
