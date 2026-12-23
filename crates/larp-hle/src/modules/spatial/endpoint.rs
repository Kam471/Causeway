//! Wrap only render endpoints returned by the opted-in enumerator. The
//! driver still owns enumeration, device IDs, properties and notifications.
//! All activations except the static spatial client go straight to Wine.
use super::{client, output::Target};
use std::{ffi::c_void, ptr};
use windows::Win32::{
    Foundation::{E_FAIL, E_POINTER},
    Media::Audio::*,
    System::Com::{CLSCTX, CoTaskMemFree, STGM, StructuredStorage::PROPVARIANT},
    UI::Shell::PropertiesSystem::IPropertyStore,
};
use windows_core::{GUID, Interface, PCWSTR, PWSTR, Ref, Result, implement};

#[implement(IMMDeviceEnumerator)]
pub(super) struct Enumerator(pub(super) IMMDeviceEnumerator);

impl IMMDeviceEnumerator_Impl for Enumerator_Impl {
    fn EnumAudioEndpoints(
        &self,
        flow: EDataFlow,
        state: DEVICE_STATE,
    ) -> Result<IMMDeviceCollection> {
        // SAFETY: forward to the original enumerator on the calling thread.
        let collection = unsafe { self.0.EnumAudioEndpoints(flow, state)? };
        if flow == eCapture {
            return Ok(collection);
        }
        Ok(Collection(collection).into())
    }
    fn GetDefaultAudioEndpoint(&self, flow: EDataFlow, role: ERole) -> Result<IMMDevice> {
        // SAFETY: the caller requested this endpoint from the original enumerator.
        let device = unsafe { self.0.GetDefaultAudioEndpoint(flow, role)? };
        Ok(if flow == eRender {
            Device {
                device,
                role: Some(role),
            }
            .into()
        } else {
            device
        })
    }
    fn GetDevice(&self, id: &PCWSTR) -> Result<IMMDevice> {
        // SAFETY: pass the caller's borrowed ID through unchanged.
        Ok(selected(unsafe { self.0.GetDevice(*id)? }))
    }
    fn RegisterEndpointNotificationCallback(
        &self,
        client: Ref<IMMNotificationClient>,
    ) -> Result<()> {
        // SAFETY: the original enumerator owns registration, including pointer identity.
        unsafe { self.0.RegisterEndpointNotificationCallback(client.ok()?) }
    }
    fn UnregisterEndpointNotificationCallback(
        &self,
        client: Ref<IMMNotificationClient>,
    ) -> Result<()> {
        // SAFETY: forward the same pointer used at registration.
        unsafe { self.0.UnregisterEndpointNotificationCallback(client.ok()?) }
    }
}

#[implement(IMMDeviceCollection)]
struct Collection(IMMDeviceCollection);

impl IMMDeviceCollection_Impl for Collection_Impl {
    fn GetCount(&self) -> Result<u32> {
        // SAFETY: forward to the live collection.
        unsafe { self.0.GetCount() }
    }
    fn Item(&self, index: u32) -> Result<IMMDevice> {
        // SAFETY: the collection handles invalid indices.
        Ok(selected(unsafe { self.0.Item(index)? }))
    }
}

fn selected(device: IMMDevice) -> IMMDevice {
    // SAFETY: a successful cast supplies a live endpoint. Leave unknown
    // devices and all non-render endpoints untouched.
    let flow = device
        .cast::<IMMEndpoint>()
        .and_then(|e| unsafe { e.GetDataFlow() });
    if flow.is_ok_and(|f| f == eRender) {
        Device { device, role: None }.into()
    } else {
        device
    }
}

pub(super) fn identifier(device: &IMMDevice) -> Result<Vec<u16>> {
    // SAFETY: GetId returns a NUL-terminated allocation owned by the caller.
    unsafe {
        let id = device.GetId()?;
        if id.is_null() {
            return Err(E_FAIL.into());
        }
        let mut words = id.as_wide().to_vec();
        words.push(0);
        CoTaskMemFree(Some(id.0.cast()));
        Ok(words)
    }
}

#[implement(IMMDevice, IMMEndpoint)]
struct Device {
    device: IMMDevice,
    role: Option<ERole>,
}

impl IMMEndpoint_Impl for Device_Impl {
    fn GetDataFlow(&self) -> Result<EDataFlow> {
        Ok(eRender)
    }
}

impl IMMDevice_Impl for Device_Impl {
    fn Activate(
        &self,
        iid: *const GUID,
        context: CLSCTX,
        params: *const PROPVARIANT,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if iid.is_null() || out.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: the IID, optional activation data and output storage are
        // borrowed from the COM caller. Transfer exactly one interface on success.
        unsafe {
            out.write(ptr::null_mut());
            let spatial = iid.read_unaligned() == ISpatialAudioClient::IID;
            if !spatial || !super::enabled() {
                (self.device.vtable().Activate)(self.device.as_raw(), iid, context, params, out)
                    .ok()?;
                if spatial && super::retry() && !(*out).is_null() {
                    let client = ISpatialAudioClient::from_raw(*out);
                    out.write(super::retry::wrap(client).into_raw());
                }
                return Ok(());
            }
            let target = if let Some(role) = self.role {
                Target::Default(role)
            } else {
                // Reopen the explicitly chosen endpoint on the worker rather
                // than sending apartment-specific pointers between threads.
                Target::Device(identifier(&self.device)?)
            };
            out.write(client::new(target).into_raw());
        }
        Ok(())
    }
    fn OpenPropertyStore(&self, access: STGM) -> Result<IPropertyStore> {
        // SAFETY: preserve the requested access and the host store.
        unsafe { self.device.OpenPropertyStore(access) }
    }
    fn GetId(&self) -> Result<PWSTR> {
        // SAFETY: transfer the host allocation to the caller.
        unsafe { self.device.GetId() }
    }
    fn GetState(&self) -> Result<DEVICE_STATE> {
        // SAFETY: forward to the live endpoint.
        unsafe { self.device.GetState() }
    }
}
