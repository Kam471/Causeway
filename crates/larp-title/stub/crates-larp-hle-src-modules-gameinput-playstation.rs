// No place without the title data: the slot compare refuses the hook, and an image size
// of 0 makes the rumble curve and the R2 notch refuse theirs and every pointer the title
// passes count as outside the image.
#[cfg(windows)]
const APPLY_RVA: usize = 0;
#[cfg(windows)]
const APPLY_SLOT_RVA: usize = 0;
#[cfg(windows)]
const IMAGE_MAX: usize = 0;
