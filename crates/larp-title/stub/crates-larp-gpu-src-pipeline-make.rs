/// Breakable-glass alpha prepass pixel shader that crashes AMD's `amdxc64`
/// shader compiler on RX 9060 XT / 9070 XT (RDNA 3/4). Skipped automatically
/// on AMD GPUs unless `LARP_AMD_GLASS_PREPASS=1`. Without the title data,
/// "-", which no hash is.
const AMD_GLASS_PREPASS: &str = "-";
