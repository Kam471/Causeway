// Neutral without the title data: no executable's hash is empty, so
// `sysdep_futex` places nothing, and no code is all zeros.
/// The executable's BLAKE3 the job futex knows.
const SYSDEP_KNOWN_BLAKE3: &str = "";
/// The title's own worker wait on its kernel event (called when the futex is off).
const SYSDEP_EVENT_WAIT: usize = 0;
/// `SysDependency`'s wake of its workers, and its entry bytes.
const SYSDEP_WAKE: usize = 0;
const SYSDEP_WAKE_ENTRY: [u8; 16] = [0; 16];
/// The worker's call to its event wait, and its bytes (`mov rcx, [rsi+0x18]; call`).
const SYSDEP_WAIT_SITE: usize = 0;
const SYSDEP_WAIT_OLD: [u8; 9] = [0; 9];
