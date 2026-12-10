/// The watchdog's quit flag (bit 0 of a byte): set, its thread leaves
/// before it counts (found in VIctory-NVIDIA #1428).
const WATCHDOG_QUIT: usize = 0;

/// Where the watchdog kills the process: a `mov dword ptr [0], imm32`.
/// Zeros without the title data, which no code matches.
const WATCHDOG_TRAP: usize = 0;
const WATCHDOG_TRAP_BYTES: [u8; 11] = [0; 11];
