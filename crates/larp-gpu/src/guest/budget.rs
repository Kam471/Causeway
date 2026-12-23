//! Test the memory accounting used by the Mac preset on the exact adapter
//! chosen for this run. This never changes the user's budget or reserves
//! DXGI memory. Hold the allocations only during this measurement.
use super::*;
use crate::hostmem::{self, Pool};

const MIB: u64 = 1 << 20;

fn sample(device: &ID3D12Device) -> Option<DXGI_QUERY_VIDEO_MEMORY_INFO> {
    let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    // SAFETY: resolve the adapter by the live device's LUID, and query
    // into initialized writable storage. Non-local support is optional.
    unsafe {
        let factory = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        let adapter = factory
            .EnumAdapterByLuid::<IDXGIAdapter3>(device.GetAdapterLuid())
            .ok()?;
        adapter
            .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut local)
            .ok()?;
    }
    Some(local)
}

pub(super) fn check(device: &ID3D12Device) -> Result<()> {
    let local = sample(device);
    println!("DXGI: local memory query {}.", local.is_some());
    if let Some(local) = local {
        println!("DXGI: local budget {} MiB.", local.Budget / MIB);
    }

    let bytes = || hostmem::unified_bytes(0).context("Cannot total graphics allocations");
    let base = bytes()?;
    let mut resources = Vec::new();
    for (kind, state) in [
        (D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON),
        (D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ),
        (D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST),
    ] {
        let resource = buffer(device, kind, state, MIB)?;
        let props = D3D12_HEAP_PROPERTIES {
            Type: kind,
            ..Default::default()
        };
        hostmem::committed(Pool::Diagnostics, &props, &resource);
        resources.push(resource);
    }
    let held = bytes()?;
    let added = held
        .checked_sub(base)
        .context("Graphics allocation count decreased")?;
    let tagged = added == 3 * MIB;
    if let (Some(start), Some(end)) = (local, sample(device)) {
        println!(
            "DXGI: local usage increased with three buffers {}.",
            end.CurrentUsage > start.CurrentUsage
        );
    }
    drop(resources);
    let returned = tagged && bytes()? == base;
    println!("D3D12: tracked three graphics heaps {tagged}, released {returned}.");
    // Drivers can delay destruction or decline private data. Keep the
    // diagnostic informative without making either a device requirement.
    for (dxgi, expected) in [
        (None, added),
        (Some([0; 4]), added),
        (Some([1024 * MIB, added, 1024 * MIB, added]), added),
        (Some([4096 * MIB, 8 * MIB, 0, 0]), 8 * MIB),
    ] {
        let s = crate::cardmem::unified::plan(1024 * MIB, dxgi, Some(added));
        ensure!(
            s.local.budget == 1024 * MIB && s.local.used == expected,
            "Shared graphics budget mismatch"
        );
    }
    println!("D3D12: 4 shared budget cases matched.");
    Ok(())
}
