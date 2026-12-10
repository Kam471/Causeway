// No build, no global and no call site without the title data: the
// vehicle controls stay off (`install` checks `larp_title::PRESENT` first).

/// The first 16 hex digits of build 1.0.2.1's BLAKE3 hash.
const BUILD_1_0_2_1: &str = "";

const UI_FRONTEND_ACTIVE: usize = 0;
const USER_PAUSE: usize = 0;
const MENU_PAUSE: usize = 0;
const SYS_PAUSE: usize = 0;
const LOCAL_PLAYER: usize = 0;

/// The follow camera's call to its auto-center update.
const AUTO_CENTER_CALL_SITE: usize = 0;
const AUTO_CENTER_UPDATE: usize = 0;
/// `camInterface` camera director globals:
/// - `CAM_GAMEPLAY_DIRECTOR`: `camGameplayDirector`
/// - `CAM_CINEMATIC_DIRECTOR`: `camCinematicDirector`
/// - `CAM_CINEMATIC_ALT_DIRECTOR`: secondary cinematic director
/// - `CAM_DOMINANT_DIRECTOR`: `camInterface::ms_DominantRenderedDirector`
const CAM_GAMEPLAY_DIRECTOR: usize = 0;
const CAM_CINEMATIC_DIRECTOR: usize = 0;
const CAM_CINEMATIC_ALT_DIRECTOR: usize = 0;
const CAM_DOMINANT_DIRECTOR: usize = 0;
/// `camBaseDirector::m_RenderState` (`0=rendering, 1=in, 2=out, 3=not rendering`).
const CAM_DIR_RENDER_STATE_OFF: u64 = 0x258;
const CAM_DIR_PAUSED_OFF: u64 = 0x25e;
