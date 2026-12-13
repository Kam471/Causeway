// Neutral without the title data: no executable's hash is empty, so `install`
// places nothing, and no code is all zeros.
const KNOWN_BLAKE3: &str = "";
const WAIT_RESET: usize = 0;
const WAIT_RESET_PROLOGUE: [u8; 5] = [0; 5];
const WAIT_END: usize = 0;
const WAIT_END_BYTES: [u8; 7] = [0; 7];
const WAIT_END_AFTER: [u8; 2] = [0; 2];
const CREATE_POOL: usize = 0;
const CREATE_POOL_BYTES: [u8; 21] = [0; 21];
const POOL_POP: usize = 0;
const POOL_POP_BYTES: [u8; 33] = [0; 33];
const QUEUE_EMPTY: usize = 0;
const QUEUE_EMPTY_BYTES: [u8; 11] = [0; 11];
const QUEUE_POP: usize = 0;
const QUEUE_POP_BYTES: [u8; 15] = [0; 15];
const SIGNAL_PENDING: usize = 0;
const SIGNAL_BYTES: [u8; 60] = [0; 60];
const WAKE_WORKERS: usize = 0;
const WAKE_BYTES: [u8; 150] = [0; 150];
const POOLS: usize = 0;
const MAIN_JOIN_RET: u64 = 0;
