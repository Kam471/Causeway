use super::*;
use std::cell::Cell;
use std::ptr;
use windows::Win32::Foundation::{E_FAIL, HANDLE};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    System::Threading::{CreateEventW, SetEvent},
};

fn full() -> Result<()> {
    Err(AUDCLNT_E_BUFFER_TOO_LARGE.into())
}

#[test]
fn a_non_full_buffer_and_a_stopped_stream_never_wait() {
    let retry = Retry::default();
    assert_eq!(
        retry.begin(full, || panic!()).unwrap_err().code(),
        AUDCLNT_E_BUFFER_TOO_LARGE
    );
    retry.running(true);
    retry.begin(|| Ok(()), || panic!()).unwrap();
    for hr in [
        E_FAIL,
        SPTLAUDCLNT_E_OUT_OF_ORDER,
        AUDCLNT_E_DEVICE_INVALIDATED,
    ] {
        assert_eq!(
            retry
                .begin(|| Err(hr.into()), || panic!())
                .unwrap_err()
                .code(),
            hr
        );
    }
    retry.running(false);
    assert!(retry.begin(full, || panic!()).is_err());
    assert_eq!(retry.attempted.load(Ordering::Relaxed), 0);
}

#[test]
fn wait_needs_a_new_signal_and_is_invalidated_by_stop_restart_or_a_new_begin() {
    for action in 0..4 {
        let retry = Retry::default();
        retry.running(true);
        let mut calls = 0;
        let result = retry.begin(
            || {
                calls += 1;
                full()
            },
            || {
                match action {
                    0 => return false,
                    1 => retry.running(false),
                    2 => {
                        retry.running(false);
                        retry.running(true);
                    }
                    _ => retry.begin(|| Ok(()), || panic!()).unwrap(),
                }
                true
            },
        );
        assert_eq!(result.unwrap_err().code(), AUDCLNT_E_BUFFER_TOO_LARGE);
        assert_eq!(calls, 1);
        assert_eq!(retry.attempted.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn there_is_at_most_one_retry_and_the_new_hresult_is_preserved() {
    let retry = Retry::default();
    retry.running(true);
    for hr in [None, Some(AUDCLNT_E_BUFFER_TOO_LARGE), Some(E_FAIL)] {
        let mut calls = 0;
        let result = retry.begin(
            || {
                calls += 1;
                if calls == 1 {
                    return full();
                }
                hr.map_or(Ok(()), |code| Err(code.into()))
            },
            || true,
        );
        assert_eq!(calls, 2);
        assert_eq!(result.err().map(|e| e.code()), hr);
    }
    assert_eq!(retry.attempted.load(Ordering::Relaxed), 3);
    assert_eq!(retry.recovered.load(Ordering::Relaxed), 1);
}

// Simulate a device that signalled one period early. The wrapper must
// retry Begin on the same stream and leave End to the original caller.
#[implement(ISpatialAudioObjectRenderStream)]
struct Driver {
    begin: Cell<u32>,
    end: Cell<u32>,
}

impl ISpatialAudioObjectRenderStreamBase_Impl for Driver_Impl {
    fn GetAvailableDynamicObjectCount(&self) -> Result<u32> {
        Ok(7)
    }
    fn GetService(&self, _: *const GUID, _: *mut *mut c_void) -> Result<()> {
        Err(E_FAIL.into())
    }
    fn Start(&self) -> Result<()> {
        Ok(())
    }
    fn Stop(&self) -> Result<()> {
        Ok(())
    }
    fn Reset(&self) -> Result<()> {
        Ok(())
    }
    fn BeginUpdatingAudioObjects(&self, available: *mut u32, frames: *mut u32) -> Result<()> {
        self.begin.set(self.begin.get() + 1);
        if self.begin.get() % 2 == 1 {
            return full();
        }
        // SAFETY: the test passes valid output parameters.
        unsafe {
            available.write(3);
            frames.write(480);
        }
        Ok(())
    }
    fn EndUpdatingAudioObjects(&self) -> Result<()> {
        self.end.set(self.end.get() + 1);
        Ok(())
    }
}

impl ISpatialAudioObjectRenderStream_Impl for Driver_Impl {
    fn ActivateSpatialAudioObject(&self, _: AudioObjectType) -> Result<ISpatialAudioObject> {
        Err(E_FAIL.into())
    }
}

#[test]
fn the_com_stream_waits_on_its_own_handle_and_submits_exactly_once() {
    // SAFETY: the test owns the event and supplies valid references to the
    // in-process COM driver throughout. Only this thread calls its methods.
    unsafe {
        let event = CreateEventW(ptr::null(), 0, 0, ptr::null());
        assert!(!event.is_null());
        let original: ISpatialAudioObjectRenderStream = Driver {
            begin: Cell::new(0),
            end: Cell::new(0),
        }
        .into();
        let stream: ISpatialAudioObjectRenderStream = Stream {
            original: original.clone(),
            event: Event::copy(HANDLE(event)).unwrap(),
            retry: Retry::default(),
        }
        .into();
        assert_ne!(SetEvent(event), 0);
        assert_ne!(CloseHandle(event), 0);
        stream.Start().unwrap();
        assert_eq!(stream.GetAvailableDynamicObjectCount().unwrap(), 7);
        let (mut dynamic, mut frames) = (0, 0);
        stream
            .BeginUpdatingAudioObjects(&mut dynamic, &mut frames)
            .unwrap();
        assert_eq!((dynamic, frames), (3, 480));
        let driver = original.cast_object_ref::<Driver>().unwrap();
        assert_eq!((driver.begin.get(), driver.end.get()), (2, 0));
        stream.EndUpdatingAudioObjects().unwrap();
        assert_eq!(driver.end.get(), 1);
        // The original event was auto-reset. No signal means no second try.
        assert_eq!(
            stream
                .BeginUpdatingAudioObjects(&mut dynamic, &mut frames)
                .unwrap_err()
                .code(),
            AUDCLNT_E_BUFFER_TOO_LARGE
        );
        assert_eq!(driver.begin.get(), 3);
        assert_eq!(probe_counts(&stream).unwrap(), (1, 1));
        stream.Stop().unwrap();
        stream.Reset().unwrap();
    }
}
