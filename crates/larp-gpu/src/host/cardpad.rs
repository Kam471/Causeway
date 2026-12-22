//! Zero-padding for short card constant-buffer copies
//! (`LARP_CARD_CBV_ZERO_PAD`, adapted from VODKA `fed3bf99`).

use std::sync::OnceLock;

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
