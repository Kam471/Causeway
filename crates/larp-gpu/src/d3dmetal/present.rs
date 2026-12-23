//! Opt-in cap on the DXGI back buffer, after guest rendering and upscaling.
//! Inspired by WinMac's WINMAC_PRESENT_MAX (9f4adbb9, GPL-3.0-or-later).
use super::Backend;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Limit(u32, u32);

impl Limit {
    fn parse(backend: Backend, value: Option<&str>) -> Option<Self> {
        if backend != Backend::D3DMetal {
            return None;
        }
        match value?.trim() {
            "720" => Some(Self(1280, 720)),
            "1080" => Some(Self(1920, 1080)),
            "1440" => Some(Self(2560, 1440)),
            _ => None,
        }
    }

    // Round the shorter side to the closest even pixel count. Do not
    // introduce bars or crop a thin strip if rounding would change the
    // aspect ratio by enough to trigger planes::place's 1% tolerance.
    fn fit(self, size: (u32, u32), generation: bool, warp: bool) -> (u32, u32) {
        let (w, h) = size;
        if generation || warp || w == 0 || h == 0 || (w <= self.0 && h <= self.1) {
            return size;
        }
        let (w, h, mw, mh) = (
            u64::from(w),
            u64::from(h),
            u64::from(self.0),
            u64::from(self.1),
        );
        let (x, y) = if w * mh >= h * mw {
            (mw, 2 * ((h * mw + w) / (2 * w)))
        } else {
            (2 * ((w * mh + h) / (2 * h)), mh)
        };
        if x == 0 || y == 0 || (x * h).abs_diff(y * w) * 100 >= x * h {
            return size;
        }
        (x as u32, y as u32)
    }
}

/// Keep the original dimensions for generation and Frame Warp. Those
/// paths can copy the whole picture and own history at its original size.
#[cfg(windows)]
pub(crate) fn size(input: (u32, u32)) -> (u32, u32) {
    use std::sync::{Once, OnceLock};
    static LIMIT: OnceLock<Option<Limit>> = OnceLock::new();
    let Some(limit) = *LIMIT.get_or_init(|| {
        let setting = std::env::var("LARP_METAL_PRESENT_MAX").ok();
        Limit::parse(super::backend(), setting.as_deref())
    }) else {
        return input;
    };
    let generation = crate::dlssfg::asked() != 0 || crate::dlssfg::generated_each() != 0;
    let result = limit.fit(input, generation, crate::framewarp::active());
    if input != result {
        static SAID: Once = Once::new();
        SAID.call_once(|| tracing::info!(?input, output = ?result, "D3DMetal presentation limit"));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use Backend::*;

    #[test]
    fn cap_is_opt_in_and_only_for_the_d3dmetal_profile() {
        for text in [
            None,
            Some(""),
            Some("0"),
            Some("1"),
            Some("900"),
            Some("720p"),
        ] {
            assert_eq!(Limit::parse(D3DMetal, text), None);
        }
        for (key, size) in [
            ("720", (1280, 720)),
            ("1080", (1920, 1080)),
            ("1440", (2560, 1440)),
        ] {
            assert_eq!(Limit::parse(Default, Some(key)), None);
            let limit = Limit::parse(D3DMetal, Some(key)).unwrap();
            let input = (3840, 2160);
            assert_eq!(limit.fit(input, false, false), size);
            assert_eq!(limit.fit(input, true, false), input);
            assert_eq!(limit.fit(input, false, true), input);
        }
    }

    #[test]
    fn bounds_scale_the_final_image_without_upscaling_or_stretching() {
        let limit = Limit(1280, 720);
        for (image, want) in [
            ((3840, 2400), (1152, 720)),
            ((2560, 1600), (1152, 720)),
            ((3440, 1440), (1280, 536)),
            ((5120, 2160), (1280, 540)),
            ((7680, 2160), (1280, 360)),
            ((1280, 720), (1280, 720)),
            ((960, 540), (960, 540)),
            ((0, 4000), (0, 4000)),
            ((8000, 1), (8000, 1)),
            ((u32::MAX, u32::MAX), (720, 720)),
        ] {
            assert_eq!(limit.fit(image, false, false), want);
        }
        for mode in larp_core::display::OUTPUTS {
            let (w, h) = (mode.width, mode.height);
            for limit in [Limit(1280, 720), Limit(1920, 1080), Limit(2560, 1440)] {
                let (x, y) = limit.fit((w, h), false, false);
                assert!(x <= limit.0.min(w) && y <= limit.1.min(h));
                assert!((x * h).abs_diff(y * w) * 100 < x * h);
                assert_eq!(limit.fit((x, y), false, false), (x, y));
            }
        }
    }
}
