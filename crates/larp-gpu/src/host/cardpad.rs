//! Zero-padding for short card constant-buffer copies
//! (`LARP_CARD_CBV_ZERO_PAD`, adapted from VODKA `fed3bf99`).

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;

use super::Host;
use crate::hostmem::Pool;

/// `LARP_CARD_CBV_ZERO_PAD` (default on; `0` or `off` restores the old
/// non-padded copy): zero-pad a card constant-buffer copy shorter than its
/// 256-byte aligned slot.
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_CARD_CBV_ZERO_PAD"))
}

pub(super) fn pad_len(len: u64) -> u64 {
    len.next_multiple_of(256) - len
}

/// A shared 64 KiB zero-filled upload buffer used to zero-pad non-256-byte
/// card constant-buffer copies without touching shadow.rs.
pub(super) fn zeros(host: &Host) -> Option<&'static ID3D12Resource> {
    static ZEROS: OnceLock<Option<ID3D12Resource>> = OnceLock::new();
    ZEROS
        .get_or_init(|| {
            const LEN: u64 = 0x1_0000;
            let (buffer, data) = host.upload_buffer(Pool::Bind, LEN)?;
            super::name(&buffer, || "card constants zero-pad source".into());
            // SAFETY: upload buffer mapped for `LEN` bytes, zero-initialized once.
            unsafe { std::ptr::write_bytes(data, 0, LEN as usize) };
            Some(buffer)
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::pad_len;

    #[test]
    fn pads_only_the_tail_of_a_256_byte_aligned_slot() {
        for (len, pad) in [(0, 0), (1, 255), (4, 252), (255, 1), (256, 0), (257, 255), (65_536, 0)] {
            assert_eq!(pad_len(len), pad, "{len}");
            assert_eq!(len + pad, len.next_multiple_of(256).max(len), "{len}");
            assert_eq!((len + pad) % 256, 0, "{len}");
        }
    }
}
