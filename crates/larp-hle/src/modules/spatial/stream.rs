//! COM stream and static objects. Each activation has a generation so
//! releasing an ended object cannot silence a replacement in the same slot.
use super::{
    mix::{FRAMES, Mixer, Voice},
    output::{Control, Output, Target},
};
use std::{
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex, MutexGuard},
};
use windows::Win32::{
    Foundation::{E_INVALIDARG, E_NOINTERFACE, E_POINTER, HANDLE},
    Media::Audio::*,
};
use windows_core::{BOOL, GUID, Interface, Result, implement};

struct Shared {
    output: Output,
    mixer: Mutex<Mixer>,
}
impl Shared {
    fn lock(&self) -> MutexGuard<'_, Mixer> {
        self.mixer.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[implement(ISpatialAudioObjectRenderStream)]
struct Render {
    shared: Arc<Shared>,
    mask: i32,
}

pub(super) fn open(
    target: Target,
    event: HANDLE,
    mask: i32,
) -> Result<ISpatialAudioObjectRenderStream> {
    let output = Output::open(target, event)?;
    let shared = Arc::new(Shared {
        output,
        mixer: Mutex::default(),
    });
    Ok(Render { shared, mask }.into())
}

/// The synthetic guest may request a controlled invalidation on its own
/// stream only. QueryInterface rejects a Wine or third-party stream.
pub(crate) fn probe_reopen(stream: &ISpatialAudioObjectRenderStream) -> Result<()> {
    stream
        .cast_object_ref::<Render>()?
        .shared
        .output
        .control(Control::Probe)
}

/// Hold a silent test event until the queue has actually run empty.
/// Neither operation can address another client's stream.
pub(crate) fn probe_drain(stream: &ISpatialAudioObjectRenderStream) -> Result<()> {
    stream
        .cast_object_ref::<Render>()?
        .shared
        .output
        .control(Control::Drain)
}

pub(crate) fn probe_refill(stream: &ISpatialAudioObjectRenderStream) -> Result<()> {
    stream
        .cast_object_ref::<Render>()?
        .shared
        .output
        .control(Control::Refill)
}

impl ISpatialAudioObjectRenderStreamBase_Impl for Render_Impl {
    fn GetAvailableDynamicObjectCount(&self) -> Result<u32> {
        Ok(0)
    }

    fn GetService(&self, _iid: *const GUID, service: *mut *mut c_void) -> Result<()> {
        if service.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: caller provides writable output storage.
        unsafe { service.write(ptr::null_mut()) };
        Err(E_NOINTERFACE.into())
    }

    fn Start(&self) -> Result<()> {
        self.shared.output.control(Control::Start)
    }

    fn Stop(&self) -> Result<()> {
        self.shared.output.control(Control::Stop)
    }

    fn Reset(&self) -> Result<()> {
        let mixer = self.shared.lock();
        if mixer.updating() {
            return Err(SPTLAUDCLNT_E_OUT_OF_ORDER.into());
        }
        self.shared.output.control(Control::Reset)
    }

    fn BeginUpdatingAudioObjects(&self, available: *mut u32, frames: *mut u32) -> Result<()> {
        if frames.is_null() || available.is_null() {
            return Err(E_POINTER.into());
        }
        self.shared
            .lock()
            .begin()
            .ok_or(SPTLAUDCLNT_E_OUT_OF_ORDER)?;
        // SAFETY: both outputs are required by the COM method.
        unsafe {
            available.write(0);
            frames.write(FRAMES as u32);
        }
        Ok(())
    }

    fn EndUpdatingAudioObjects(&self) -> Result<()> {
        let mut mixer = self.shared.lock();
        let block = mixer.finish().ok_or(SPTLAUDCLNT_E_OUT_OF_ORDER)?;
        self.shared.output.push(block)
    }
}

impl ISpatialAudioObjectRenderStream_Impl for Render_Impl {
    fn ActivateSpatialAudioObject(&self, kind: AudioObjectType) -> Result<ISpatialAudioObject> {
        if kind == AudioObjectType_Dynamic {
            return Err(SPTLAUDCLNT_E_NO_MORE_OBJECTS.into());
        }
        if kind.0.count_ones() != 1 || kind.0 & self.mask == 0 {
            return Err(SPTLAUDCLNT_E_STATIC_OBJECT_NOT_AVAILABLE.into());
        }
        let voice = self
            .shared
            .lock()
            .activate(kind.0)
            .ok_or(SPTLAUDCLNT_E_OBJECT_ALREADY_ACTIVE)?;
        Ok(Object {
            shared: self.shared.clone(),
            voice,
            kind,
        }
        .into())
    }
}

#[implement(ISpatialAudioObject)]
struct Object {
    shared: Arc<Shared>,
    voice: Voice,
    kind: AudioObjectType,
}
impl Drop for Object {
    fn drop(&mut self) {
        self.shared.lock().release(self.voice);
    }
}

impl ISpatialAudioObjectBase_Impl for Object_Impl {
    fn GetBuffer(&self, buffer: *mut *mut u8, length: *mut u32) -> Result<()> {
        if buffer.is_null() || length.is_null() {
            return Err(E_POINTER.into());
        }
        let mut mixer = self.shared.lock();
        // SAFETY: the caller writes only between Begin and End and owns
        // both output slots. The plane is a stable separate allocation,
        // retained by the stream even if this object is released early.
        unsafe {
            buffer.write(ptr::null_mut());
            length.write(0);
            let data = mixer.buffer(self.voice).ok_or(SPTLAUDCLNT_E_OUT_OF_ORDER)?;
            buffer.write(data.as_mut_ptr().cast());
            length.write(size_of_val(data) as u32);
        }
        Ok(())
    }

    fn SetEndOfStream(&self, frames: u32) -> Result<()> {
        self.shared
            .lock()
            .trim(self.voice, frames as usize)
            .ok_or_else(|| E_INVALIDARG.into())
    }
    fn IsActive(&self) -> Result<BOOL> {
        Ok(self.shared.lock().active(self.voice).into())
    }
    fn GetAudioObjectType(&self) -> Result<AudioObjectType> {
        Ok(self.kind)
    }
}

impl ISpatialAudioObject_Impl for Object_Impl {
    fn SetPosition(&self, _x: f32, _y: f32, _z: f32) -> Result<()> {
        Err(SPTLAUDCLNT_E_PROPERTY_NOT_SUPPORTED.into())
    }
    fn SetVolume(&self, gain: f32) -> Result<()> {
        self.shared
            .lock()
            .volume(self.voice, gain)
            .ok_or_else(|| E_INVALIDARG.into())
    }
}

#[test]
fn object_com_calls_reach_separate_planes_and_one_complete_stereo_block() {
    let (output, take) = Output::capture();
    let shared = Arc::new(Shared {
        output,
        mixer: Mutex::default(),
    });
    let mask = AudioObjectType_FrontLeft.0 | AudioObjectType_FrontRight.0;
    let stream: ISpatialAudioObjectRenderStream = Render { shared, mask }.into();
    // SAFETY: our local COM objects and output slots live through End.
    // Write synthetic samples only into an in-memory test sink.
    unsafe {
        assert_eq!(stream.GetAvailableDynamicObjectCount().unwrap(), 0);
        for missing in [
            AudioObjectType_Dynamic,
            AudioObjectType_None,
            AudioObjectType_FrontCenter,
        ] {
            assert!(stream.ActivateSpatialAudioObject(missing).is_err());
        }
        let left = stream
            .ActivateSpatialAudioObject(AudioObjectType_FrontLeft)
            .unwrap();
        let right = stream
            .ActivateSpatialAudioObject(AudioObjectType_FrontRight)
            .unwrap();
        assert!(
            stream
                .ActivateSpatialAudioObject(AudioObjectType_FrontLeft)
                .is_err()
        );
        let mut bytes = 0;
        let mut samples = ptr::null_mut();
        assert!(left.GetBuffer(&mut samples, &mut bytes).is_err());
        let (mut count, mut frames) = (1, 0);
        stream
            .BeginUpdatingAudioObjects(&mut count, &mut frames)
            .unwrap();
        assert_eq!((count, frames), (0, FRAMES as u32));
        assert!(
            stream
                .BeginUpdatingAudioObjects(&mut count, &mut frames)
                .is_err()
        );
        left.SetVolume(0.5).unwrap();
        let mut previous = ptr::null_mut();
        for (which, amplitude) in [(&left, 0.5f32), (&right, -0.25)] {
            which.GetBuffer(&mut samples, &mut bytes).unwrap();
            assert!(!samples.is_null() && samples != previous);
            assert_eq!(bytes as usize, FRAMES * 4);
            std::slice::from_raw_parts_mut(samples.cast::<f32>(), FRAMES).fill(amplitude);
            previous = samples;
        }
        left.SetEndOfStream(8).unwrap();
        stream.EndUpdatingAudioObjects().unwrap();
        assert!(stream.EndUpdatingAudioObjects().is_err());
        let block = take().unwrap();
        assert_eq!(block[0], [0.25, -0.25]);
        assert_eq!(block[7], [0.25, -0.25]);
        assert_eq!(block[8], [0., -0.25]);
        assert!(!left.IsActive().unwrap().as_bool());
        assert!(right.IsActive().unwrap().as_bool());
        stream
            .BeginUpdatingAudioObjects(&mut count, &mut frames)
            .unwrap();
        assert!(left.GetBuffer(&mut samples, &mut bytes).is_err());
        stream.EndUpdatingAudioObjects().unwrap();
        assert_eq!(take().unwrap(), [[0.; 2]; FRAMES]);
        assert!(take().is_none());
    }
}
