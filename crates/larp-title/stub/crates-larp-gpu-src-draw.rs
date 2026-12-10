/// The pixel shaders of the title's decoration bake (the title:
/// `PS_BakeDecorations_*`), by the first 16 hex digits of their hash as the
/// frame listings print it. They draw into a 256x256 corner of 2048x2048
/// targets and name no texture in a table. Without the title data, "-",
/// which no hash is.
pub(crate) const BAKE_PIXEL_SHADERS: [&str; 12] = ["-"; 12];
