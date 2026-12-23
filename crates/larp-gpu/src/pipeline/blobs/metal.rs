//! A single ID3D12PipelineLibrary per entry lets the usual writer, repair
//! path, warm manifest and eviction rules work unchanged. Loading unrelated
//! PSOs never shares a mutable library or holds a global driver lock.
//!
//! WinMac 9f4adbb9 documents two D3DMetal quirks relevant here. Use a
//! literal null to make an empty library and check saved bytes ourselves.
//! The regular CachedPSO path and all its folders remain independent.
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIDevice, IDXGIFactory4,
};
use windows::core::{Error, GUID, HSTRING, IUnknown, Interface, PCWSTR, Result};

pub(super) mod entry;
#[cfg(test)]
pub(crate) use super::hardware_test::check_library_disk;

pub(crate) fn requested() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        entry::selected(
            crate::d3dmetal::backend(),
            std::env::var("LARP_METAL_PIPELINE_LIBRARY").ok().as_deref(),
        )
    })
}

// CreatePipelineLibrary borrows the input until the *last* COM release.
// Attach the owner to the library as recommended by Microsoft. A pipeline
// or driver may retain a reference past our Load call.
#[windows_core::implement()]
struct Backing {
    _bytes: Arc<[u8]>,
}

const OWNER: GUID = GUID::from_u128(0x0890d153_b9a7_44bd_9c45_e01048d8df72);

pub(crate) struct Library {
    device: ID3D12Device1,
    scope: [u8; 16],
}

impl Library {
    pub(crate) fn new(device: &ID3D12Device) -> Result<Self> {
        let library = Self {
            device: device.cast()?,
            scope: identity(device)?,
        };
        // Test the actual call. A feature bit alone gives no guarantee
        // about an implementation in a compatibility layer.
        library.open(None)?;
        Ok(library)
    }

    pub(super) fn folder(&self) -> String {
        let mut name = String::from("blobs-metal-library-v1-");
        for byte in self.scope {
            use std::fmt::Write;
            let _ = write!(name, "{byte:02x}");
        }
        name
    }

    pub(super) fn valid(&self, name: &str, blob: &[u8]) -> bool {
        entry::valid(&self.scope, name, blob)
    }

    fn open(&self, blob: Option<&Arc<[u8]>>) -> Result<ID3D12PipelineLibrary> {
        let (address, len) = match blob {
            None => (std::ptr::null(), 0),
            Some(bytes) => {
                let payload = &bytes[entry::PREFIX..];
                if payload.is_empty() || !payload.as_ptr().cast::<u64>().is_aligned() {
                    return Err(E_INVALIDARG.into());
                }
                (payload.as_ptr().cast(), payload.len())
            }
        };
        let mut raw = std::ptr::null_mut();
        // SAFETY: the empty case must be (NULL, 0). The generated slice
        // wrapper would use a non-null dangling pointer. For a load the
        // checked Arc remains live through release, including on failure
        // to install private data. The out slot matches the requested IID.
        unsafe {
            (self.device.vtable().CreatePipelineLibrary)(
                self.device.as_raw(),
                address,
                len,
                &ID3D12PipelineLibrary::IID,
                &mut raw,
            )
            .ok()?;
            if raw.is_null() {
                return Err(E_FAIL.into());
            }
            let library = ID3D12PipelineLibrary::from_raw(raw);
            if let Some(bytes) = blob {
                let owner: IUnknown = Backing {
                    _bytes: bytes.clone(),
                }
                .into();
                library.SetPrivateDataInterface(&OWNER, &owner)?;
            }
            Ok(library)
        }
    }

    pub(super) fn save(&self, name: &str, pso: &ID3D12PipelineState) -> Result<Arc<[u8]>> {
        let library = self.open(None)?;
        // SAFETY: one live entry, no concurrent mutations. Limit the
        // driver's hint before allocating the exact serialization slice.
        unsafe {
            library.StorePipeline(&HSTRING::from(name), pso)?;
            let size = library.GetSerializedSize();
            let prefix = entry::header(&self.scope, name, size).ok_or(Error::from(E_INVALIDARG))?;
            let mut bytes = vec![0u8; entry::PREFIX + size];
            bytes[..entry::PREFIX].copy_from_slice(&prefix);
            library.Serialize(&mut bytes[entry::PREFIX..])?;
            Ok(bytes.into())
        }
    }

    pub(super) fn load(
        &self,
        name: &str,
        blob: &Arc<[u8]>,
        restore: impl FnOnce(&ID3D12PipelineLibrary, PCWSTR) -> Result<ID3D12PipelineState>,
    ) -> Result<ID3D12PipelineState> {
        if !self.valid(name, blob) {
            return Err(E_INVALIDARG.into());
        }
        let library = self.open(Some(blob))?;
        let key = HSTRING::from(name);
        restore(&library, PCWSTR(key.as_ptr()))
    }

    // The diagnostic must see a real hit. Do not repair a refusal here.
    pub(crate) fn roundtrip(
        &self,
        kind: &str,
        code: &[&[u8]],
        pso: ID3D12PipelineState,
        restore: impl FnOnce(&ID3D12PipelineLibrary, PCWSTR) -> Result<ID3D12PipelineState>,
    ) -> Result<ID3D12PipelineState> {
        let name = super::name(kind, b"synthetic", code, "");
        let blob = self.save(&name, &pso)?;
        drop(pso);
        self.load(&name, &blob, restore)
    }
}

fn identity(device: &ID3D12Device) -> Result<[u8; 16]> {
    // SAFETY: plain queries on the selected device and adapter. Use the
    // LUID only to find the descriptor. It changes between boots.
    let (desc, driver) = unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(device.GetAdapterLuid())?;
        (
            adapter.GetDesc1()?,
            adapter
                .CheckInterfaceSupport(&IDXGIDevice::IID)
                .unwrap_or_default(),
        )
    };
    let mut hash = blake3::Hasher::new();
    for word in desc.Description {
        hash.update(&word.to_le_bytes());
    }
    for id in [desc.VendorId, desc.DeviceId, desc.SubSysId, desc.Revision] {
        hash.update(&id.to_le_bytes());
    }
    hash.update(&driver.to_le_bytes());
    // The Mac launcher adds the OS and Wine installation stamp. A manual
    // guest launch without this stamp has its own scope.
    for variable in [
        "CAUSEWAY_METAL_RUNTIME",
        "VKD3D_CONFIG",
        "VKD3D_DISABLE_EXTENSIONS",
    ] {
        let value = std::env::var(variable).unwrap_or_default();
        hash.update(&(value.len() as u64).to_le_bytes());
        hash.update(value.as_bytes());
    }
    Ok(hash.finalize().as_bytes()[..16].try_into().unwrap())
}
