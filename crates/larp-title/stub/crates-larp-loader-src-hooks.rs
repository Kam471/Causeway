// Neutral without the title data: `watchdog_heartbeat` checks
// `larp_title::PRESENT` first (its build test is a prefix of the hash).

/// First 16 hex digits of the BLAKE3 of the Series X 1.0.2.1 executable.
const BUILD_1_0_2_1: &str = "";

/// The watchdog's heartbeat: a time three of the title's functions store
/// there as it advances. The watchdog thread looks at it once a second and
/// ends the process when it has not changed for 30 looks in a row, or when
/// a section the title marked as GPU work has been open for 300 s (the
/// loop's first form only). The handler it calls decodes "GPU Loc Sig" and
/// writes a marker to address 0: the kill the crash reports show. Only
/// the watchdog reads the heartbeat, and only to see whether it changed, so
/// a value written to it from outside counts as the title advancing.
const HEARTBEAT: usize = 0;
