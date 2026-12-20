//! Cached buffer layouts for aliases with equal texel widths. Both the
//! placed view path and the lighting diagnostic use this exact copy.
use windows::Win32::Graphics::Direct3D12::*;

/// The buffer a texture the host writes is copied through into the texture
/// of a view the title placed in its memory in another format
/// ([`super::alias`]): every level of every layer as each of the two formats lays
/// it out for a copy (the same bytes: the texels are as wide), the written
/// texture's layout first.
pub(crate) struct Through {
    pub(super) buffer: ID3D12Resource,
    pub(super) parts: Vec<(
        D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    )>,
}

/// The most levels times layers [`super::alias`] copies (a cube of nine levels).
const ALIAS_PARTS: u32 = 54;

// SAFETY: a device-local buffer only lists record copies with.
unsafe impl Send for Through {}
// SAFETY: as above.
unsafe impl Sync for Through {}

impl Through {
    /// Allocate only after both sets of footprints agree. The allocation
    /// callback supplies a device-local common-state buffer of this size.
    pub(crate) fn new(
        device: &ID3D12Device,
        of_from: &D3D12_RESOURCE_DESC,
        of_to: &D3D12_RESOURCE_DESC,
        allocate: impl FnOnce(u64) -> Option<ID3D12Resource>,
    ) -> Option<Self> {
        // Levels times layers (a volume's slices are one part).
        let count = |d: &D3D12_RESOURCE_DESC| {
            let layers = if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
                1
            } else {
                u32::from(d.DepthOrArraySize)
            };
            u32::from(d.MipLevels) * layers
        };
        let parts = count(of_from);
        if parts == 0 || parts > ALIAS_PARTS || parts != count(of_to) {
            return None;
        }
        let mut rows =
            [(); 2].map(|()| vec![D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); parts as usize]);
        let mut bytes = [0u64; 2];
        // SAFETY: plain queries; the out pointers are ours and
        // hold `parts` layouts each.
        unsafe {
            device.GetCopyableFootprints(
                of_from,
                0,
                parts,
                0,
                Some(rows[0].as_mut_ptr()),
                None,
                None,
                Some(&mut bytes[0]),
            );
            device.GetCopyableFootprints(
                of_to,
                0,
                parts,
                0,
                Some(rows[1].as_mut_ptr()),
                None,
                None,
                Some(&mut bytes[1]),
            );
        }
        let alike = rows[0].iter().zip(&rows[1]).all(|(a, b)| {
            let (fa, fb) = (a.Footprint, b.Footprint);
            a.Offset == b.Offset
                && (fa.Width, fa.Height, fa.Depth, fa.RowPitch)
                    == (fb.Width, fb.Height, fb.Depth, fb.RowPitch)
        });
        if bytes[0] == 0 || bytes[0] != bytes[1] || !alike {
            return None;
        }
        let [of_written, of_read] = rows;
        Some(Self {
            buffer: allocate(bytes[0])?,
            parts: of_written.into_iter().zip(of_read).collect(),
        })
    }

    /// # Safety
    /// The two textures match the original descriptors and permit copy
    /// reads and writes. Keep both and the buffer live until completion.
    /// The list is open, with no concurrent use of this buffer.
    pub(crate) unsafe fn record(
        &self,
        list: &ID3D12GraphicsCommandList,
        from: &ID3D12Resource,
        to: &ID3D12Resource,
    ) {
        let part = |texture: &ID3D12Resource, index: usize| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer the location never releases.
            pResource: unsafe { std::mem::transmute_copy(texture) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: index as u32,
            },
        };
        let rows = |row: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as above.
            pResource: unsafe { std::mem::transmute_copy(&self.buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: *row,
            },
        };
        let (common, read, written) = (
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
            D3D12_RESOURCE_STATE_COPY_DEST,
        );
        // SAFETY: an open list and live resources; the buffer is as big as
        // the footprints and rests in the common state between copies.
        unsafe {
            list.ResourceBarrier(&[crate::host::transition(&self.buffer, common, written)]);
            for (index, (of_written, _)) in self.parts.iter().enumerate() {
                list.CopyTextureRegion(&rows(of_written), 0, 0, 0, &part(from, index), None);
            }
            list.ResourceBarrier(&[crate::host::transition(&self.buffer, written, read)]);
            for (index, (_, of_read)) in self.parts.iter().enumerate() {
                list.CopyTextureRegion(&part(to, index), 0, 0, 0, &rows(of_read), None);
            }
            list.ResourceBarrier(&[crate::host::transition(&self.buffer, read, common)]);
        }
    }
}
