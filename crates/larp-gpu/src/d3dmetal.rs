//! Compatibility choices for Wine with D3DMetal. Wine alone can also mean
//! vkd3d, so do not infer this backend from an adapter name or CPU model.
//! Based on the D3DMetal findings in WinMac's docs/macos.md (9f4adbb9).

#[cfg(windows)]
pub(crate) mod atomics;
mod mesh;
#[cfg(windows)]
pub(crate) use mesh::replay_pixel;
#[cfg(any(test, windows))]
pub(crate) mod present;
mod shaders;
mod views;
pub(crate) mod volume;
pub(crate) mod queue;
#[cfg(windows)]
pub(crate) use views::view_batches;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Backend {
    Default,
    D3DMetal,
}

impl Backend {
    fn select(wine: bool, requested: Option<&str>) -> Self {
        if wine && requested.map(str::trim) == Some("1") {
            Self::D3DMetal
        } else {
            Self::Default
        }
    }

    /// D3DMetal can reject an entire cast list because of one unrepresentable
    /// alias. Retain order and all supported aliases, including R9G9B9E5.
    pub fn filter_casts(self, casts: &mut Vec<u32>) {
        if self == Self::D3DMetal {
            // R8G8_B8G8_UNORM, G8R8_G8B8_UNORM, R10G10B10_XR_BIAS_A2_UNORM.
            casts.retain(|f| !matches!(f, 68 | 69 | 89));
        }
    }

    /// XR bias has different numeric semantics from plain RGB10A2. Never
    /// send this format to a backend that can abort on its creation.
    pub fn texture(self, format: u32) -> bool {
        self != Self::D3DMetal || format != 89
    }

    /// Metal has no three-component, 32-bit-per-channel buffer format.
    /// On affected drivers creating a typed UAV can abort even after a
    /// positive format query. Its null descriptor must also use a different
    /// format. Raw buffers, structured buffers and SRVs take separate paths.
    pub fn typed_buffer_uav(self, format: u32) -> bool {
        self != Self::D3DMetal || !matches!(format, 6..=8)
    }

    fn copy_light(self, requested: Option<&str>) -> bool {
        self == Self::D3DMetal && requested.map(str::trim) == Some("1")
    }

    pub fn depth_bounds(self, reported: bool) -> bool {
        reported && self != Self::D3DMetal
    }

    pub fn immediate_writes(self) -> bool {
        self != Self::D3DMetal
    }
}

/// An optional workaround for a driver that accepts a packed-light
/// view but returns different colors. Other casts stay available.
#[cfg(windows)]
pub(crate) fn light_copy() -> bool {
    static COPY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *COPY.get_or_init(|| backend().copy_light(std::env::var("LARP_METAL_LIGHT_COPY").ok().as_deref()))
}

#[cfg(windows)]
pub(crate) fn backend() -> Backend {
    static BACKEND: std::sync::OnceLock<Backend> = std::sync::OnceLock::new();
    *BACKEND.get_or_init(|| {
        let value = std::env::var("LARP_D3DMETAL").ok();
        let backend = Backend::select(crate::host::on_wine(), value.as_deref());
        if backend == Backend::D3DMetal {
            tracing::info!("LARP_D3DMETAL=1: filtering texture aliases and RGB32 buffer UAVs, disabling depth bounds and using mapped indirect counters");
        }
        backend
    })
}

#[cfg(test)]
mod tests {
    use super::Backend;

    #[test]
    fn packed_light_copy_needs_both_the_backend_and_a_request() {
        for option in [None, Some("0"), Some("yes"), Some("1"), Some(" 1 ")] {
            assert!(!Backend::Default.copy_light(option));
            assert_eq!(Backend::D3DMetal.copy_light(option), matches!(option, Some("1" | " 1 ")));
        }
    }

    #[test]
    fn native_windows_and_other_wine_backends_keep_their_features() {
        for requested in [None, Some("0"), Some("off"), Some("yes"), Some("")] {
            assert_eq!(Backend::select(true, requested), Backend::Default);
        }
        let native = Backend::select(false, Some("1"));
        assert_eq!(native, Backend::Default);
        assert!(native.depth_bounds(true));
        assert!(!native.depth_bounds(false));
        assert!(native.immediate_writes());
        assert!(native.texture(89));
        let mut formats = vec![68, 69, 89, 67];
        native.filter_casts(&mut formats);
        assert_eq!(formats, [68, 69, 89, 67]);
    }

    #[test]
    fn d3dmetal_refuses_only_the_three_typed_rgb32_buffer_writes() {
        for format in (0..=255).chain([u32::MAX]) {
            assert!(Backend::Default.typed_buffer_uav(format));
            assert_eq!(
                Backend::D3DMetal.typed_buffer_uav(format),
                ![6, 7, 8].contains(&format)
            );
        }
    }

    #[test]
    fn d3dmetal_keeps_valid_aliases_and_uses_existing_fallbacks() {
        let metal = Backend::select(true, Some("1"));
        assert_eq!(metal, Backend::D3DMetal);
        let mut formats = vec![67, 68, 69, 42, 89, 24, 90];
        metal.filter_casts(&mut formats);
        assert_eq!(formats, [67, 42, 24, 90]);
        let mut none = vec![89, 68, 69];
        metal.filter_casts(&mut none);
        assert!(none.is_empty());
        assert!(metal.texture(24));
        assert!(!metal.texture(89));
        assert!(!metal.immediate_writes());
        assert!(!metal.depth_bounds(true));
        assert!(!metal.depth_bounds(false));
    }
}
