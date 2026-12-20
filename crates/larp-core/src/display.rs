//! The exact LARP_RESOLUTION tokens recognized by the launcher and guest.
//! Keep the layer's original menu order, including its nonstandard ratios.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
}

macro_rules! outputs {
    ($(($width:literal, $height:literal)),+ $(,)?) => {
        &[$(Output {
            name: concat!(stringify!($width), "x", stringify!($height)),
            width: $width,
            height: $height,
        }),+]
    }
}

pub const OUTPUTS: &[Output] = outputs![
    (3840, 2400),
    (3840, 2160),
    (7680, 2160),
    (5120, 2160),
    (5120, 1440),
    (3840, 1080),
    (3440, 1440),
    (2560, 1080),
    (2880, 1800),
    (2560, 1600),
    (2560, 1440),
    (1920, 1080),
    (1664, 936),
    (1280, 720),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_distinct_pixel_sizes() {
        for (i, mode) in OUTPUTS.iter().enumerate() {
            assert_eq!(mode.name, format!("{}x{}", mode.width, mode.height));
            assert!(!OUTPUTS[..i].contains(mode));
        }
    }
}
