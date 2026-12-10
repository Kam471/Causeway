// No thread entry without the title data: no thread starts at the image base, so every
// title thread is a direct one (its own entry), and the entries below match no offset a
// thread is given (distinct, so the match has no unreachable arm).
const TRAMPOLINE: usize = 0;
const TRAMPOLINE_BYTES: [u8; 21] = [0; 21];
const RENDER: usize = usize::MAX;
const RECORDER: usize = usize::MAX - 1;
const SUBMIT: usize = usize::MAX - 2;
const JOB_WORKER: usize = usize::MAX - 3;
const OTHER_TITLE: [usize; 23] = [usize::MAX; 23];
