//! Physical pixels on the display containing the Mac launcher window.
//! Do not persist the screen, its name, or the suggested mode.
use larp_core::display::OUTPUTS;
use serde::Serialize;

#[derive(Serialize, Debug, PartialEq)]
pub(super) struct Screen {
    width: u32,
    height: u32,
    scale: f64,
    fit: Option<&'static str>,
}

impl Screen {
    pub(super) fn new(width: u32, height: u32, scale: f64) -> Option<Self> {
        if width == 0 || height == 0 || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        // Prefer an aspect ratio within 5% of the desktop. This includes
        // 16:10 modes on laptop screens with a taller menu bar. Within
        // each group choose the most pixels that fit in both dimensions.
        let fit = OUTPUTS
            .iter()
            .filter(|m| m.width <= width && m.height <= height)
            .max_by_key(|m| {
                let a = u64::from(m.width) * u64::from(height);
                let b = u64::from(m.height) * u64::from(width);
                (a.abs_diff(b) * 20 <= b, m.width * m.height)
            })
            .map(|m| m.name);
        Some(Self {
            width,
            height,
            scale,
            fit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backing_pixels_are_not_multiplied_by_retina_scale_twice() {
        for (w, h, scale, want) in [
            (3024, 1964, 2., "2880x1800"),
            (3456, 2234, 2., "2880x1800"),
            (2560, 1664, 2., "2560x1600"),
            (2560, 1440, 1., "2560x1440"),
            (3840, 2160, 2., "3840x2160"),
            (5120, 2880, 2., "3840x2160"),
            (3440, 1440, 1., "3440x1440"),
            (5120, 1440, 1., "5120x1440"),
            (1800, 1012, 1.5, "1664x936"),
            (1600, 900, 1., "1280x720"),
        ] {
            let screen = Screen::new(w, h, scale).unwrap();
            assert_eq!(screen.fit, Some(want));
        }
    }

    #[test]
    fn tiny_or_unavailable_displays_have_no_suggested_mode() {
        assert_eq!(Screen::new(1080, 1920, 1.0).unwrap().fit, None);
        assert_eq!(Screen::new(1280, 719, 1.0).unwrap().fit, None);
        assert!(Screen::new(0, 1024, 1.0).is_none());
        for scale in [0., f64::INFINITY, f64::NAN, -1.] {
            assert!(Screen::new(1920, 1080, scale).is_none());
        }
    }
}
