//! Exercise the actual present-plane code on a private SDR or HDR target.
//! A successful pipeline compile alone cannot establish correct sampling,
//! premultiplied blending, placement or the root constant layout.
use super::*;
use crate::planes::{self, Display, Pass};

use larp_formats::planes::{CASES, Case, WHITE};

fn texture(
    device: &ID3D12Device,
    [width, height]: [u32; 2],
    format: DXGI_FORMAT,
    target: bool,
) -> Result<ID3D12Resource> {
    let (flags, state) = if target {
        (
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        )
    } else {
        (D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST)
    };
    resource(
        device,
        D3D12_HEAP_TYPE_DEFAULT,
        &D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(width),
            Height: height,
            Format: format,
            MipLevels: 1,
            DepthOrArraySize: 1,
            SampleDesc: SAMPLE,
            Flags: flags,
            ..Default::default()
        },
        state,
    )
}

fn layout([width, height]: [u32; 2], format: DXGI_FORMAT) -> D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
    debug_assert!(width.is_multiple_of(64));
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
        Offset: 0,
        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
            Format: format,
            Width: width,
            Height: height,
            Depth: 1,
            RowPitch: width * 4,
        },
    }
}

fn render(device: &ID3D12Device, case: Case, pass: Pass) -> Result<Pass> {
    let hdr = case == Case::Hdr;
    let format = if hdr {
        DXGI_FORMAT_R10G10B10A2_UNORM
    } else {
        FORMAT
    };
    let size = [case.width() as u32, case.height() as u32];
    let ui_size = case.overlay_size().map(|v| v as u32);
    let display = Display {
        size,
        format,
        hdr,
        paper_white: WHITE,
    };
    let scene_size = case.scene_size().map(|v| v as u32);
    let scene = texture(device, scene_size, format, false)?;
    let overlay = texture(device, ui_size, FORMAT, false)?;
    let target = texture(device, size, format, true)?;
    let base_pixels = upload(device, &case.background())?;
    let ui_pixels = upload(device, &case.overlay())?;
    let count = case.count();
    let readback = buffer(
        device,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        (count * 4) as u64,
    )?;
    // SAFETY: each explicit footprint matches the dimensions and format of
    // the corresponding texture, with no row padding. Retain all textures,
    // buffers, views and pipelines through the private submission.
    unsafe {
        let views: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: 1,
                ..Default::default()
            })?;
        let rtv = views.GetCPUDescriptorHandleForHeapStart();
        device.CreateRenderTargetView(&target, None, rtv);
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, None)?;
        for (pixels, source, rows) in [
            (&base_pixels, &scene, layout(scene_size, format)),
            (&ui_pixels, &overlay, layout(ui_size, FORMAT)),
        ] {
            list.CopyTextureRegion(
                &images::texels(source),
                0,
                0,
                0,
                &depth::rows(pixels, rows, 0),
                None,
            );
            list.ResourceBarrier(&[host::transition(
                source,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            )]);
        }
        list.ClearRenderTargetView(rtv, &[1.0, 0.0, 1.0, 0.0], None);
        ensure!(
            planes::record_to(
                device,
                &pass,
                &list,
                || rtv,
                display,
                &scene,
                format,
                false,
                None
            ),
            "{case:?} scene pipeline failed"
        );
        ensure!(
            planes::record_to(
                device,
                &pass,
                &list,
                || rtv,
                display,
                &overlay,
                FORMAT,
                true,
                Some((&scene, format))
            ),
            "{case:?} overlay pipeline failed"
        );
        list.ResourceBarrier(&[host::transition(
            &target,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);
        list.CopyTextureRegion(
            &depth::rows(&readback, layout(size, format), 0),
            0,
            0,
            0,
            &images::texels(&target),
            None,
        );
        let (pass, _, _, _, _, _, _, readback) = submit(
            queue,
            fence,
            allocator,
            list,
            (
                pass,
                views,
                scene,
                overlay,
                target,
                base_pixels,
                ui_pixels,
                readback,
            ),
        )?;
        let mut address = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut address))?;
        ensure!(!address.is_null(), "missing composition readback");
        let output = std::slice::from_raw_parts(address.cast::<u32>(), count);
        let result = case.verify(
            output,
            planes::ui_area_filter_on(),
            planes::hdr_ui_premult_on(),
        );
        readback.Unmap(0, Some(&D3D12_RANGE::default()));
        result.map_err(anyhow::Error::msg)?;
        Ok(pass)
    }
}

pub(super) fn check(device: &ID3D12Device) -> Result<()> {
    let mut pass = Pass::new(device)?;
    for case in CASES {
        pass = render(device, case, pass)?;
        let label = match case {
            Case::Smaller => "downsampled UI",
            Case::Ultrawide => "fractional UI",
            Case::Centred => "centred UI",
            Case::Hdr => "HDR10 UI",
        };
        println!("D3D12: {label} matched {} pixels.", case.count());
    }
    Ok(())
}
