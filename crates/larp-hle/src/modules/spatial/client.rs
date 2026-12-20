//! A conservative static-object contract. Advertise just the supported
//! mono 48 kHz float format, no dynamic objects, and a bounded packet size.
use super::{mix, output::Target, stream};
use std::{ffi::c_void, ptr};
use windows::Win32::{
    Foundation::{E_INVALIDARG, E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER},
    Media::Audio::*,
    System::{
        Com::{CoTaskMemAlloc, StructuredStorage::PROPVARIANT},
        Variant::VT_BLOB,
    },
};
use windows_core::{GUID, Interface, Result, implement};

const FORMAT: WAVEFORMATEX = WAVEFORMATEX {
    wFormatTag: 3,
    nChannels: 1,
    nSamplesPerSec: 48_000,
    nAvgBytesPerSec: 192_000,
    nBlockAlign: 4,
    wBitsPerSample: 32,
    cbSize: 0,
};

fn supported(f: WAVEFORMATEX) -> bool {
    f.wFormatTag == FORMAT.wFormatTag
        && f.nChannels == FORMAT.nChannels
        && f.nSamplesPerSec == FORMAT.nSamplesPerSec
        && f.nAvgBytesPerSec == FORMAT.nAvgBytesPerSec
        && f.nBlockAlign == FORMAT.nBlockAlign
        && f.wBitsPerSample == FORMAT.wBitsPerSample
        && f.cbSize == 0
}

#[implement(IAudioFormatEnumerator)]
struct Formats;
impl IAudioFormatEnumerator_Impl for Formats_Impl {
    fn GetCount(&self) -> Result<u32> {
        Ok(1)
    }
    fn GetFormat(&self, index: u32) -> Result<*mut WAVEFORMATEX> {
        if index != 0 {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: allocate exactly one packed WAVEFORMATEX using the
        // allocator required by the caller. GetFormat transfers ownership.
        unsafe {
            let p = CoTaskMemAlloc(size_of::<WAVEFORMATEX>()).cast::<WAVEFORMATEX>();
            if p.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            p.write(FORMAT);
            Ok(p)
        }
    }
}

pub(super) unsafe fn activation(
    params: *const PROPVARIANT,
) -> Result<SpatialAudioObjectRenderStreamActivationParams> {
    if params.is_null() {
        return Err(E_POINTER.into());
    }
    // SAFETY: the PROPVARIANT and its VT_BLOB are borrowed only for this
    // call. Check the tag, pointer and length before accessing packed fields.
    // The NotifyObject pointer, if any, remains owned by the caller.
    let activation = unsafe {
        let data = &(*params).Anonymous.Anonymous;
        if data.vt != VT_BLOB {
            return Err(E_INVALIDARG.into());
        }
        let blob = data.Anonymous.blob;
        type Activation = SpatialAudioObjectRenderStreamActivationParams;
        if blob.pBlobData.is_null() || blob.cbSize as usize != size_of::<Activation>() {
            return Err(E_INVALIDARG.into());
        }
        blob.pBlobData.cast::<Activation>().read_unaligned()
    };
    Ok(activation)
}

#[implement(ISpatialAudioClient)]
struct Client {
    target: Target,
}

pub(super) fn new(target: Target) -> ISpatialAudioClient {
    Client { target }.into()
}

impl ISpatialAudioClient_Impl for Client_Impl {
    fn GetStaticObjectPosition(
        &self,
        kind: AudioObjectType,
        x: *mut f32,
        y: *mut f32,
        z: *mut f32,
    ) -> Result<()> {
        if x.is_null() || y.is_null() || z.is_null() {
            return Err(E_POINTER.into());
        }
        let [right, up, back] = mix::position(kind.0).ok_or(E_INVALIDARG)?;
        // SAFETY: the caller supplies writable coordinates.
        unsafe {
            x.write(right);
            y.write(up);
            z.write(back);
        }
        Ok(())
    }
    fn GetNativeStaticObjectTypeMask(&self) -> Result<AudioObjectType> {
        Ok(AudioObjectType(mix::MASK))
    }
    fn GetMaxDynamicObjectCount(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetSupportedAudioObjectFormatEnumerator(&self) -> Result<IAudioFormatEnumerator> {
        Ok(Formats.into())
    }
    fn GetMaxFrameCount(&self, format: *const WAVEFORMATEX) -> Result<u32> {
        self.IsAudioObjectFormatSupported(format)?;
        Ok(mix::FRAMES as u32)
    }
    fn IsAudioObjectFormatSupported(&self, format: *const WAVEFORMATEX) -> Result<()> {
        if format.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: the caller supplies the WAVEFORMATEX prefix.
        if !supported(unsafe { format.read_unaligned() }) {
            return Err(AUDCLNT_E_UNSUPPORTED_FORMAT.into());
        }
        Ok(())
    }
    fn IsSpatialAudioStreamAvailable(
        &self,
        iid: *const GUID,
        _params: *const PROPVARIANT,
    ) -> Result<()> {
        if iid.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: COM supplies an IID by reference.
        if unsafe { iid.read_unaligned() } != ISpatialAudioObjectRenderStream::IID {
            return Err(E_NOINTERFACE.into());
        }
        Ok(())
    }
    fn ActivateSpatialAudioStream(
        &self,
        params: *const PROPVARIANT,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if out.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: the caller supplies one output interface slot.
        unsafe {
            out.write(ptr::null_mut());
        }
        self.IsSpatialAudioStreamAvailable(iid, params)?;
        // SAFETY: the activation blob is borrowed for this call.
        let activation = unsafe { activation(params)? };
        self.IsAudioObjectFormatSupported(activation.ObjectFormat)?;
        if activation.MinDynamicObjectCount != 0 {
            return Err(SPTLAUDCLNT_E_NO_MORE_OBJECTS.into());
        }
        let mask = activation.StaticObjectTypeMask.0;
        if mask == 0 || mask & !mix::MASK != 0 {
            return Err(SPTLAUDCLNT_E_STATIC_OBJECT_NOT_AVAILABLE.into());
        }
        let stream = stream::open(self.target.clone(), activation.EventHandle, mask)?;
        // SAFETY: transfer the returned COM reference to the caller.
        unsafe {
            out.write(stream.into_raw());
        }
        tracing::info!(
            objects = mask.count_ones(),
            "Wine stereo output: static spatial objects active"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::CoTaskMemFree;

    #[test]
    fn client_accepts_only_the_complete_advertised_format() {
        let client = new(Target::Default(eConsole));
        // SAFETY: the client is our own implementation and all buffers
        // are local. Free the single format returned to this caller.
        unsafe {
            let formats = client.GetSupportedAudioObjectFormatEnumerator().unwrap();
            assert_eq!(formats.GetCount().unwrap(), 1);
            assert!(formats.GetFormat(1).is_err());
            let f = formats.GetFormat(0).unwrap();
            assert_eq!(client.GetMaxFrameCount(f).unwrap(), 256);
            CoTaskMemFree(Some(f.cast()));
            for bad in [
                WAVEFORMATEX {
                    nChannels: 2,
                    ..FORMAT
                },
                WAVEFORMATEX {
                    nSamplesPerSec: 44100,
                    ..FORMAT
                },
                WAVEFORMATEX {
                    wFormatTag: 1,
                    ..FORMAT
                },
                WAVEFORMATEX {
                    cbSize: 22,
                    ..FORMAT
                },
            ] {
                assert!(client.GetMaxFrameCount(&bad).is_err());
            }
            assert_eq!(client.GetMaxDynamicObjectCount().unwrap(), 0);
            assert_eq!(client.GetNativeStaticObjectTypeMask().unwrap().0, mix::MASK);
            assert!(
                client
                    .IsSpatialAudioStreamAvailable(&IAudioClient::IID, None)
                    .is_err()
            );
            assert!(
                client
                    .ActivateSpatialAudioStream::<ISpatialAudioObjectRenderStream>(
                        &PROPVARIANT::default()
                    )
                    .is_err()
            );
        }
    }
}
