// No site and no signature without the title data: the guard is not placed
// (no build is known, and `CHECKS` and the prologue match nothing).
const PUSHER: usize = 0;
const PUSHER_PROLOGUE: [u8; 9] = [0; 9];
const KILL: usize = 0;
const COMPACT: usize = 0;
const WRAP_RET: usize = 0;

const CHECKS: &[(usize, &[u8], &str)] = &[];
