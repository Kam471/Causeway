// Neutral without the title data: `install_for` checks `larp_title::PRESENT` first.
/// The first 16 hex digits of build 1.0.2.1's BLAKE3 hash.
const BUILD_1_0_2_1: &str = "";

// ---------------------------------------------------------------------------
// Verified RVAs and function prologues for build 1.0.2.1
// ---------------------------------------------------------------------------

const INPUT_UPDATE: usize = 0;
const INPUT_UPDATE_PROLOGUE: [u8; 6] = [0; 6];

const SUBSCRIBE: usize = 0;
const SUBSCRIBE_PROLOGUE: [u8; 8] = [0; 8];

const LOCK_FN: usize = 0;
const LOCK_FN_PROLOGUE: [u8; 6] = [0; 6];

const UNLOCK_FN: usize = 0;
const UNLOCK_FN_PROLOGUE: [u8; 6] = [0; 6];

const GAME_ALLOC: usize = 0;
const GAME_ALLOC_PROLOGUE: [u8; 6] = [0; 6];

const MAP_FIND_INSERT: usize = 0;
const MAP_FIND_INSERT_PROLOGUE: [u8; 6] = [0; 6];

const LIST_APPEND: usize = 0;
const LIST_APPEND_PROLOGUE: [u8; 6] = [0; 6];

const MAPPING_CTOR: usize = 0;
const MAPPING_CTOR_PROLOGUE: [u8; 6] = [0; 6];

const MAPPING_SET_ACTIVE: usize = 0;
const MAPPING_SET_ACTIVE_PROLOGUE: [u8; 6] = [0; 6];

const KBM_SET_SOURCE: usize = 0;
const KBM_SET_SOURCE_PROLOGUE: [u8; 7] = [0; 7];

/// Control system globals (RVAs from image base).
const SYSTEM_LOCK: usize = 0;
const CONTROLS_COUNT: usize = 0;
const CONTROL_SIZE: usize = 0x160;
const SOURCES_CAP: usize = 0;
const SUB_SLOTS: usize = 0;
const KBM_DEVICE: usize = 0;

/// Mapping class vtable RVAs.
// Distinct values no vtable offset can be: `match` arms name all three.
const CLASS_PLAIN: u64 = u64::MAX;
const CLASS_STEPS: u64 = u64::MAX - 1;
const CLASS_THRESHOLD: u64 = u64::MAX - 2;
