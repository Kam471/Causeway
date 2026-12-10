// Neutral without the title data: the output step's bytes are compared
// before the hook is written, and zeros match no code, so nothing is hooked.
/// The mixer's per-group output step (title offset) and its first 17 bytes.
const OUTPUT_STEP: usize = 0;
const OUTPUT_PROLOGUE: [u8; 17] = [0; 17];
/// The mix group manager (a pointer, title offset) and the `PadHaptics`
/// group's index (u16, a field of the audio engine object).
const MANAGER: usize = 0;
const PAD_HAPTICS_ID: usize = 0;
