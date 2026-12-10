// Neutral without the title data: no build matches `BUILD`, so nothing is hooked.
/// The build these offsets are of.
pub const BUILD: &str = "";

const PREFERRED: usize = 0x1_4000_0000;
const LOOK_PULL: usize = 0;
const LOOK_PULL_PROLOGUE: [u8; 8] = [0; 8];
/// The engine's millisecond clock (u32), as `look_pull` reads it.
const ENGINE_TIME_MS: usize = 0;
const UI_FRONTEND_ACTIVE: usize = 0;
const USER_PAUSE: usize = 0;
const MENU_PAUSE: usize = 0;
const SYS_PAUSE: usize = 0;
const EXTRA_PAUSE: usize = 0;
const UI_MODAL_MGR: usize = 0;
const LOCAL_PLAYER: usize = 0;
const UI_HUD_MGR: usize = 0;
const HUD_STD_STATE_VFN: usize = 0;
/// `joaat` hashes of HUD components.
const HUD_QUICK_SELECT: u32 = 0x2c79_0e9c;
const HUD_PAUSE_MENU: u32 = 0x01c4_6ad2;
const HUD_SHOP_MENU: u32 = 0x4ce0_2008;
