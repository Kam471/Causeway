/// The weather manager globals stepped here, by their offset in the image:
/// the sets table and its count, and the active set (index) and cycle
/// (season within the set). None without the title data.
const OFF_WEATHER_SETS_PTR: usize = 0; // usize: weather sets table
const OFF_WEATHER_SET_COUNT: usize = 0; // u16: number of sets
const OFF_ACTIVE_SET: usize = 0; // u32: active set index
const OFF_ACTIVE_CYCLE: usize = 0; // u32: active cycle (season) index
