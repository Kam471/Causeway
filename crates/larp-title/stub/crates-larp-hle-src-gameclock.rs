// Neutral without the title data: no build matches `mouselook::BUILD`, and
// the clock's instruction is compared before anything is read.
/// The instruction that reads the clock's first values at build 1.0.2.1.
const OFF_CLOCK_VERIFY: usize = 0;
const CLOCK_VERIFY_BYTES: [u8; 8] = [0; 8];
/// The game clock (`CClock`, a `DateTime`) global.
const OFF_CLOCK_BASE: usize = 0;
