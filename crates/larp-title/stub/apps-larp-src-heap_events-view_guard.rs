// No build is known without the title data: the hash compare refuses every image, so the
// guard is not placed (and the zero entry bytes match nothing). The layouts are the
// guard's own reading of them.
const KNOWN_BLAKE3: &str = "";
const FILL: usize = 0;
const FILL_ENTRY: [u8; 6] = [0; 6];
const MAP_COUNT: usize = 0;
const MAP_ENTRIES: usize = 0;
const MAP_GROUPS: usize = 0;
const GROUP: usize = 0x90;
/// A count the title could not have built; the guard does not check then.
const MAP_MOST: u32 = 1 << 20;
const POOLS: usize = 0;
const POOL_AT: usize = 0x30;
const STRIDE_AT: usize = 8;
const GENERATIONS_AT: usize = 0x28;
/// The key of no object.
const NO_OBJECT: u32 = 0x1FFFF;
