/* what a switch does for you, in plain words: measured speed and lag, how risky it is, and why the
 * daily setup has it on or off. the numbers are from the rig's runs on this pc (rtx 5070 ti); a switch
 * with no entry gets what the daily script's own comment says, read by impactFromNote, and explain
 * always gives an answer (a "not measured" one when the comment has no numbers). never put a number
 * here that no run measured. */

export type Risk = 'safe' | 'watch' | 'risky'
/** good: green, meh: yellow, bad: red */
export type Grade = 'good' | 'meh' | 'bad'

export interface Impact {
  /** measured speed effect, short: "+16% fps", "no change", "not measured" */
  fps?: string
  /** measured input lag effect, short */
  lag?: string
  risk: Risk
  /** why the daily setup has it the way it is */
  why: string
  /** speed tag: faster or helps / no change, small cost or not measured / clearly slower or crashes */
  speed: Grade
  /** picture tag: same or better / slight change / visibly worse */
  picture: Grade
  /** the picture tag's short text: "same", "a touch softer" */
  pictureText: string
  /** one plain sentence for a player */
  simple: string
  /** 2 to 5 sentences: what it changes, where it came from, the numbers, the risk, why on or off */
  detail: string
}

export const RISK_TEXT: Record<Risk, string> = {
  safe: 'safe',
  watch: 'watch for glitches',
  risky: 'can crash or break',
}

const SAME = { picture: 'good', pictureText: 'same' } as const

/** the six cpu switches turned off on 12-10 after the same a/b */
const cpuOff = (what: string, who: string): Impact => ({
  fps: 'no change',
  risk: 'watch',
  why: 'off: no gain and more long frames in tests.',
  speed: 'bad',
  ...SAME,
  simple: `a cpu tweak that did not make the game faster here and caused a few hitches.`,
  detail: `it ${what}, on the cpu side, so the picture does not change. from ${who}. a/b on 12-10 with 3 runs each: no fps gain, and 3 long frames with it on vs 0 off. off by default for that reason; remove the # to try it.`,
})

export const IMPACT: Record<string, Impact> = {
  LARP_MENU: {
    fps: 'no change', risk: 'safe', why: 'on by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'the old larp menu on f10. turn it off once the game settings tab works.',
    detail: 'the old in-game menu on f10. off when the game settings tab works. from kit 7b (larp-duelsense, rdtg native-settings with vise), on the rig build. on by default; a "0" line turns it off. type-checked, not yet tried on the pc.',
  },
  LARP_SETTINGS_REREAD: {
    fps: 'no change', risk: 'safe', why: 'on by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'changes made in the game settings screen are kept when the layer saves.',
    detail: 'settings changed in the game screen are not overwritten. from kit 7b (larp-duelsense, rdtg native-settings with vise), on the rig build. on by default; a "0" line turns it off. type-checked, not yet tried on the pc.',
  },
  LARP_VISE: {
    fps: 'not measured', risk: 'watch', why: 'on by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'loads the vise plugin host that the in-game causeway tab needs.',
    detail: 'loads vise from bin\\vise when its files are there. from kit 7b (larp-duelsense, rdtg native-settings with vise), on the rig build. on by default; a "0" line turns it off. type-checked, not yet tried on the pc.',
  },
  LARP_NS_XML: {
    fps: 'no change', risk: 'safe', why: 'on by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'adds a causeway tab to the game settings screen, in place of the f10 overlay.',
    detail: 'a causeway tab in the game settings screen. from kit 7b (larp-duelsense, rdtg native-settings with vise), on the rig build. on by default; a "0" line turns it off. type-checked, not yet tried on the pc.',
  },
  LARP_DS_HID_RETRY: {
    fps: 'no change', risk: 'safe', why: 'on by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'if the dualsense misses a rumble stop or trigger release, it is sent again.',
    detail: 'resends a missed rumble stop or trigger release. from kit 7b (larp-duelsense, rdtg native-settings with vise), on the rig build. on by default; a "0" line turns it off. type-checked, not yet tried on the pc.',
  },
  LARP_DS_PLAYER_LED: {
    fps: 'no change', risk: 'safe', why: 'on by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'lights the dualsense player light while it is connected.',
    detail: 'lights the centre player light while connected. from kit 7b (larp-duelsense, rdtg native-settings with vise), on the rig build. on by default; a "0" line turns it off. type-checked, not yet tried on the pc.',
  },
  LARP_BVH_GUARD: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'stops a possible crash while ray tracing gets set up.',
    detail: 'ray tracing setup cannot call a missing function. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_RT_DECODE_BOUNDS: {
    fps: 'no change expected', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'keeps a ray tracing step from reading past its data.',
    detail: 'ray tracing index decode stays in its buffer. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_ALIAS_REVALIDATE: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes textures that sometimes look wrong.',
    detail: 'rebuilds stale texture view plans. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_HEAP_RETRY: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'after the card runs out of memory for a moment, the game gets it back.',
    detail: 'after a low memory moment, heaps return a second later. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_CRASH_PAGE_SAFE: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'makes the old amd instruction fix itself crash proof.',
    detail: 'the amd instruction handler cannot read past a page. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_MIPS_UNLOCKED_READ: {
    fps: 'not measured yet', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'texture copies stop blocking each other. may cut hitches.',
    detail: 'texture reads skip a global lock while copying. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_SUBRENDER_TLS_CACHE: {
    fps: 'not measured yet', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'each drawing thread keeps its own cache, so they wait less.',
    detail: 'a lock-free cache on each recording thread. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_FILL_BATCH: {
    fps: 'not measured yet', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'fewer locks when a batch of gpu work is finished.',
    detail: 'fewer locks when a command list closes. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_WARM_MANIFEST_INPUTS: {
    fps: 'faster starts', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'good', picture: 'good', pictureText: 'same',
    simple: 'changing input settings no longer throws away the fast start list.',
    detail: 'warm starts survive input setting changes. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_THICK_SLABS: {
    fps: 'not measured', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'meh', pictureText: 'clouds and fog may change',
    simple: 'lays out cloud and fog volumes correctly. check that clouds and fog look right.',
    detail: 'correct layout for clouds and fog volumes. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_INT16_INLINE_F32: {
    fps: 'no change expected', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes how some small numbers in shaders are read. shaders rebuild once.',
    detail: 'translator fix. rebuilds the shader cache once. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_READFIRSTLANE_ONE_SELECT: {
    fps: 'no change expected', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes a shader step when no lanes are active. shaders rebuild once.',
    detail: 'translator fix. rebuilds the shader cache once. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_LANE_UNIFORM_IMPLICIT: {
    fps: 'no change expected', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes how the translator tracks shared values. shaders rebuild once.',
    detail: 'translator fix. rebuilds the shader cache once. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_DPP_ROW_MASK_CONSOLE: {
    fps: 'no change expected', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes a lane shuffle step in shaders. shaders rebuild once.',
    detail: 'translator fix. rebuilds the shader cache once. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_DECODE_FIXES: {
    fps: 'no change expected', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes two rare shader decode cases. shaders rebuild once.',
    detail: 'translator fix. rebuilds the shader cache once. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_INLINE_F64_BITS: {
    fps: 'no change expected', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes how some large numbers in shaders are read. shaders rebuild once.',
    detail: 'translator fix. rebuilds the shader cache once. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_PAIRS_FIXES: {
    fps: 'no change expected', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes a lane pair step in shaders. shaders rebuild once.',
    detail: 'translator fix. rebuilds the shader cache once. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_LANE_PAIRS_NVIDIA: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes the tiled shadow filter on nvidia. needs the local fix list.',
    detail: 'fixes tiled shadows on nvidia. needs the hash list. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_WIDEN_BARRIER_REFUSE: {
    fps: 'no change expected', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'avoids a pattern that can hang the graphics card.',
    detail: 'avoids a gpu hang pattern around barriers. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_OPT_CANON_CMP: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'shaders do a little less work. shaders rebuild once.',
    detail: 'the optimizer merges equal comparisons. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_SAVE_COPY_SPACE: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'a save checks there is room first, so it never gets half written.',
    detail: 'saves check free space first. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_SAVE_BLOB_SIZE: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'refuses a broken save size instead of writing it.',
    detail: 'refuses absurd save sizes. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_STORAGE_USAGE_ERR: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'storage checks report a real error instead of zero.',
    detail: 'storage query fails honestly. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_STORAGE_PROMPT_WRITABLE: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'the game sees your real free disk space.',
    detail: 'storage grant matches real free disk. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_MANIFEST_SIZE_SAT: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'stops a huge number turning into a tiny storage quota.',
    detail: 'no tiny quota from a huge number. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_XMEM_MAP_OVERFLOW: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'guards against a memory mapping crash.',
    detail: 'crash hardening for memory maps. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_DSTORAGE_READ_RANGE: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'a bad streaming read fails at once instead of grabbing 4 gb.',
    detail: 'a bad streaming read fails fast. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_DSTORAGE_STAGING_CLAMP: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'a wrong streaming buffer setting is corrected.',
    detail: 'a bad staging size setting clamps. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_BUFFER_EXTENT: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'refuses buffer sizes that would overflow.',
    detail: 'overflowing buffer sizes refused. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_IMAGE_TMP_UNIQUE: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'starting twice can no longer break the cached game files.',
    detail: 'two launches cannot corrupt the cached image. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_MOUSE_PACKET_ATOMIC: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'diagonal mouse moves feel smoother.',
    detail: 'diagonal mouse moves stay in one frame. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_PS_SLOT_KEEP: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'your dualsense keeps working when another pad disconnects.',
    detail: 'keeps the slot and rumble when another pad drops. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_XG_TILING_NULL: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'guards against a crash in a texture layout query.',
    detail: 'crash hardening for a tiling query. from upstream kit 3 (larpcity), ab-1228. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_CARD_WAIT_BOUNDED: {
    fps: 'no change expected', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'if the graphics card drops out, the game closes with a message instead of freezing.',
    detail: 'a lost gpu ends the game with a message, no hang. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_BARRIER_HOLD: {
    fps: 'no change expected', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'fixes a crash when the game frees a texture that is still in use.',
    detail: 'fixes a crash when a texture is freed too early. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_FINALS_FAST: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'does the per-frame memory upkeep with less cpu work.',
    detail: 'cheaper per-frame memory bookkeeping. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_RT_COUNTS_VRAM: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'keeps ray tracing counters on the graphics card instead of going back and forth.',
    detail: 'ray tracing counters live in video memory. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_COMMIT_GUARD_RESUME: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'pipeline caching starts again after the pc runs low on memory.',
    detail: 'caching resumes after a low memory moment. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_SL_PICTURE_EXTENT: {
    fps: 'no change here', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'frame generation leaves black bars alone. no change on your screen.',
    detail: 'frame gen ignores black bars. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_INDIRECT_SPLIT4: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes patches of stale lighting when rendering above 2560x1440.',
    detail: 'fixes stale lighting tiles above 1440p render. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_COMPACT_EXPORTS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes faces turning dark and glossy in mirrors. the shader cache rebuilds once.',
    detail: 'fixes dark glossy faces in mirrors. rebuilds the shader cache. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_BOUNDED_SCALAR_READS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes blurry makeup. only works with the local fix list in bin\\by-hash.',
    detail: 'fixes makeup blur. needs the local hash list. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_ROUNDED_POINT_SAMPLES: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes dark squares in soft sun shadows on nvidia. needs the local fix list.',
    detail: 'fixes dark squares in sun shadows. needs the hash list. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_IDLE_LDS_LOCAL: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes water and plane shot glitches. needs the local fix list.',
    detail: 'fixes water culling glitches. needs the hash list. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_STACKS_SAFE: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'makes the crash report tool itself crash proof.',
    detail: 'the crash dumper cannot crash itself. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_DS_FULL_PRESS: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'dualsense triggers count as fully pressed a bit earlier.',
    detail: 'dualsense triggers read full at 95% press. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_MENU_TAB_SOLID: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'the selected tab in the f10 menu is easier to see.',
    detail: 'the selected f10 tab is painted solid. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_F10_STICK_RELEASE: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'closing the f10 menu while holding a stick no longer eats your input.',
    detail: 'closing f10 with a stick held keeps your input. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_MENU_KEEP_SCROLL: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'the f10 menu list no longer jumps when you move up.',
    detail: 'the f10 list stops jumping when you move up. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_CAP_LIVE: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'changing the fps cap in f10 works right away.',
    detail: 'an fps cap changed in f10 applies at once. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_FOLDER_UNQUOTE: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'folder settings work even when they have quotes.',
    detail: 'folder settings with quotes work. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_ZIPLOGS_CONTROLS: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'the f6 log zip also packs your controls file.',
    detail: 'f6 log zip includes the controls file. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_AGILITY_SCAN: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'fixes a rare case where the game refuses to start.',
    detail: 'fixes d3d12 refusing to start. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_LOG_WARN: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'warns you when the log setting is wrong.',
    detail: 'warns about a bad log setting. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_DSTORAGE_WORKERS_CHECK: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'stops a hang when texture streaming could not start.',
    detail: 'no hang when directstorage workers fail. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_MAP_DRAG_WIDE: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'fixes a glitch when dragging the map far.',
    detail: 'fixes a map drag overflow. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_RAM_GUARD: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'shader building pauses when the pc is low on memory, so it does not run out.',
    detail: 'shader builds pause under 2 gb free ram. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_DSTORAGE_NORMAL: {
    fps: 'not measured yet', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'texture streaming runs at normal priority. may change hitches while driving.',
    detail: 'texture streaming at normal priority. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_SYSTEM_SHADER_CACHE: {
    fps: 'not measured yet', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'lets windows keep its own second copy of the shaders. measured the same fps (34.8 vs 34.7). off by default.',
    detail: 'windows keeps no second shader copy. 1 keeps it. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_ALIAS_OVERLAP_LIMIT: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes coloured outlines at water edges. may use a bit more video memory.',
    detail: 'fixes coloured outlines at water edges. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_WARM_MANIFEST: {
    fps: 'faster second start', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'good', picture: 'good', pictureText: 'same',
    simple: 'later starts skip pipelines already built, so they load faster.',
    detail: 'warm starts skip pipelines already built. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_RESOURCE_DESC1: {
    fps: 'no change', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'fixes a small memory read bug.',
    detail: 'fixes a too-long read in resource info. from upstream kit 2 (larpcity, vodka, somerandomgame), ab-1227. on by default in the build; a "0" line restores the old behaviour. ported and type-checked, not measured on hardware yet.',
  },
  LARP_HIDE_PIPELINE_BANNER: {
    fps: 'no change', risk: 'safe', why: 'off: a matter of taste.',
    speed: 'meh', picture: 'good', pictureText: 'no banner',
    simple: 'hides the banner that shows while shaders are being built.',
    detail: 'hides the pipeline compile banner. from upstream kit 2, ab-1227. off by default because the banner tells you why a first start is slow.',
  },
  LARP_BY_HASH_DIR: {
    risk: 'safe', why: 'set: points at bin\\by-hash.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'the folder where three shader fixes find their lists.',
    detail: 'the makeup blur, soft shadow and water fixes only act on shaders listed in this folder. the lists stay on this pc, nothing is shipped.',
  },
  LARP_LAND_SPLIT: {
    fps: 'not worse', risk: 'safe', why: 'on: measured not slower.',
    speed: 'meh', ...SAME,
    simple: 'draws the land in smaller pieces. measured no slower here.',
    detail: 'splits land drawing into smaller pieces. 12-10 runs: 37.5 and 36.8 base fps vs 33.6 to 37.9 without, so not worse. on by default.',
  },
  LARP_SCOPED_COPY_BARRIER: {
    fps: 'not worse', risk: 'safe', why: 'on: measured not slower.',
    speed: 'meh', ...SAME,
    simple: 'copies only wait for their own data instead of everything.',
    detail: 'a copy waits only on its own buffer, not a full gpu barrier. measured with land split on 12-10: not worse. on by default.',
  },
  LARP_PATCH_INSERTQ: {
    fps: 'about the same', risk: 'safe', why: 'on: fixes a crash at no cost.',
    speed: 'good', ...SAME,
    simple: 'fixes a crash from two old amd-only cpu instructions.',
    detail: 'two places in the game use insertq, an old amd instruction, and run it natively instead. 12-10: 31.6 vs 30.7 to 33.3 base fps and no crash. on because it removes a crash.',
  },
  LARP_DS_LIGHTBAR_TITLE: {
    fps: 'no cost', risk: 'safe', why: 'on: free.',
    speed: 'good', ...SAME,
    simple: 'the dualsense light bar changes with the game.',
    detail: 'the light bar follows what the game asks for. measured no fps cost on 12-10. on by default.',
  },
  LARP_DS_RUMBLE_CURVE: {
    fps: 'no cost', risk: 'safe', why: 'on: free.',
    speed: 'good', ...SAME,
    simple: 'rumble feels like on a ps5.',
    detail: 'splits rumble over the two dualsense motors like a ps5 does. no fps cost on 12-10. on by default.',
  },
  LARP_LATENCY_REPORT: {
    fps: 'no cost', risk: 'safe', why: 'on: free, helps tests.',
    speed: 'good', ...SAME,
    simple: 'writes your input lag to the log every 5 seconds.',
    detail: 'adds a pc latency line to play.log every 5 s, which the a/b tests read. no fps cost. on by default.',
  },
  LARP_BCPACK_AVX2: {
    fps: 'faster loading', risk: 'safe', why: 'on: same result, 3 clean runs.',
    speed: 'good', ...SAME,
    simple: 'decodes textures faster with your cpu, same picture.',
    detail: 'texture decoding uses avx2. output is byte identical. 12-10: 3 runs, no crash, picture clean. on by default.',
  },
  LARP_JOIN_WAKE: {
    fps: 'on: about -6% fps', lag: 'on: 51 vs 48 ms', risk: 'watch', why: 'off: slower here.',
    speed: 'bad', ...SAME,
    simple: 'a thread wake up tweak that made the game a bit slower here.',
    detail: 'changes how waiting job threads wake. crashed in ab-1224; fixed in ab-1225. 12-11: 31.6 on vs 33.6 off base fps, 51 vs 48 ms lag. the build has it on, so the usual script turns it off with 0.',
  },
  LARP_FEED_DIRECT: {
    fps: 'about -17% fps', risk: 'watch', why: 'off: slower here.',
    speed: 'bad', ...SAME,
    simple: 'a feed shortcut that made the game slower here.',
    detail: '12-10: 31.5 and 31.7 vs 37.9 base fps, slow frames 35 vs 28 ms, lock contention. off.',
  },
  LARP_DRAW_FAST: {
    fps: 'no gain', risk: 'watch', why: 'off: no gain, worse hitches.',
    speed: 'bad', ...SAME,
    simple: 'a draw shortcut that did not help and made hitches worse.',
    detail: '12-10: 30.2 base fps, slow frames 33.9 vs 28.2 ms. off.',
  },
  LARP_JOB_FUTEX: {
    fps: 'slower', risk: 'watch', why: 'off: slower here.',
    speed: 'bad', ...SAME,
    simple: 'another way for job threads to wait. slower here.',
    detail: '12-10: 31.2 base fps, slow frames 35.3 vs 28.2 ms, latency p95 57 ms. off.',
  },
  LARP_REFLEX_LIMIT: {
    fps: 'no gain', lag: '61 ms', risk: 'safe', why: 'off: caps fps, no gain.',
    speed: 'meh', ...SAME,
    simple: 'lets reflex cap the frame rate at 35. no gain here.',
    detail: 'with the 35 fps limit: 35.0 base fps and 61 ms lag on 12-10, no gain. off.',
  },
  LARP_ASYNC_COMPUTE: {
    fps: 'no gain', risk: 'watch', why: 'off: no gain.',
    speed: 'meh', ...SAME,
    simple: 'runs some gpu work side by side. no gain here.',
    detail: 'with merged sends on 12-10: 30.4 and 33.5 vs 33.6 base fps. off.',
  },
  LARP_COALESCE_SENDS: {
    fps: 'no gain', risk: 'watch', why: 'off: no gain.',
    speed: 'meh', ...SAME,
    simple: 'sends gpu work in fewer batches. no gain here.',
    detail: 'tested with async compute on 12-10: no fps gain. off.',
  },
  LARP_OPT_FENCE_WAIT: {
    fps: '0: about -10% fps', risk: 'safe', why: 'on: turning it off measured slower.',
    speed: 'good', ...SAME,
    simple: 'a smarter gpu wait. turning it off made the game slower.',
    detail: 'on by default in the build. with 0 on 12-10: 32.9 vs 36.6 base fps. leave it on.',
  },
  LARP_WAIT_SPIN_US: {
    fps: '50: about -17% fps', risk: 'watch', why: 'off: spinning measured slower.',
    speed: 'bad', ...SAME,
    simple: 'spins the cpu briefly while waiting. slower here.',
    detail: 'with 50 µs on 12-10: 30.4 vs 36.6 base fps. off.',
  },
  LARP_SL_BUFFERS: {
    fps: 'no gain', risk: 'safe', why: 'off: 6 gave no gain.',
    speed: 'meh', ...SAME,
    simple: 'more frame generation buffers. no gain here.',
    detail: 'with 6 on 12-10: 35.9 vs 36.6 base fps. off.',
  },
  LARP_CORES: {
    fps: 'no gain', risk: 'safe', why: 'off: no gain.',
    speed: 'meh', ...SAME,
    simple: 'frees up cpu cores for the game. no gain here.',
    detail: 'with free on 12-10: 37.8 vs 37.7 base fps. off.',
  },
  LARP_SHADER_FAST: {
    fps: 'not measured', risk: 'watch', why: 'off: rebuilds the shader cache.',
    speed: 'meh', picture: 'meh', pictureText: 'may change slightly',
    simple: 'faster shader math. needs a full shader rebuild, not measured yet.',
    detail: 'turning it on re-translates the whole shader cache, so it was not measured on 12-10. off.',
  },
  LARP_HOST_FLOAT: {
    fps: 'not measured', risk: 'watch', why: 'off: rebuilds the shader cache.',
    speed: 'meh', picture: 'meh', pictureText: 'may change slightly',
    simple: 'pc style float math in shaders. not measured yet.',
    detail: 'turning it on re-translates the whole shader cache, so it was not measured on 12-10. off.',
  },
  LARP_SUBMIT_AHEAD: {
    fps: 'not measured', risk: 'risky', why: 'on by default in ab-1226. turn off first if it hangs.',
    speed: 'meh', ...SAME,
    simple: 'sends gpu work from its own thread so the game waits less.',
    detail: 'gpu submission runs on its own thread (dilih 1.3). high risk: a hang or crash if wrong. untested in play yet. if ab-1226 crashes or the picture breaks, turn this off first.',
  },
  LARP_VODKA_VBIB_DEDUP: {
    fps: 'not measured', risk: 'watch', why: 'on by default in ab-1226.',
    speed: 'meh', ...SAME,
    simple: 'skips setting the same model data twice.',
    detail: 'skips re-recording the same vertex and index buffers (vodka). medium risk, untested in play yet.',
  },
  LARP_VODKA_MIPS_WAVE: {
    fps: 'not measured', risk: 'watch', why: 'on by default in ab-1226.',
    speed: 'meh', ...SAME,
    simple: 'uploads texture detail in batches.',
    detail: 'batches the barriers around mip uploads (vodka). medium risk, untested in play yet.',
  },
  LARP_VODKA_SCRATCH_WORDS: {
    fps: 'not measured', risk: 'watch', why: 'on by default in ab-1226.',
    speed: 'meh', ...SAME,
    simple: 'uses less scratch memory per draw.',
    detail: 'a smaller descriptor scratch area (vodka). medium risk, untested in play yet.',
  },
  LARP_BARRIER_MERGE: {
    fps: 'not measured', risk: 'watch', why: 'on by default in ab-1226.',
    speed: 'meh', picture: 'meh', pictureText: 'watch for glitches',
    simple: 'merges duplicate gpu waits.',
    detail: 'merges duplicate gpu barriers (oceandrive). picture bugs if wrong. untested in play yet.',
  },
  LARP_CPU_WAVE1: {
    fps: 'not measured', risk: 'watch', why: 'on by default in ab-1226.',
    speed: 'meh', ...SAME,
    simple: 'a batch of small cpu savings from vodka.',
    detail: 'vodka cpu wave 1: shape tags and draw memo spans. untested in play yet.',
  },
  LARP_FG_RESUME: {
    fps: 'no cost', risk: 'safe', why: 'on: fixes frame gen staying off.',
    speed: 'good', ...SAME,
    simple: 'frame generation comes back after the map, pause or a skipped cutscene.',
    detail: 'before, frame generation could stay off after the map or pause menu (dilih). untested in play yet. on by default.',
  },
  LARP_AUDIO_MMCSS: {
    fps: 'no cost', risk: 'safe', why: 'on: steadier sound.',
    speed: 'good', ...SAME,
    simple: 'gives game audio top priority so it crackles less.',
    detail: 'game audio threads get the windows pro audio priority (dilih). untested in play yet. on by default.',
  },
  LARP_RT_PRESET: {
    fps: '+16% fps', risk: 'safe', why: 'on: cheaper ray tracing settings, picture checked by eye.',
    speed: 'good', picture: 'good', pictureText: 'same, checked',
    simple: 'makes ray traced shadows and lighting cheaper so the game runs faster.',
    detail: 'uses lighter ray tracing settings: soft shadows and ray tracing structures at low, sun shadows at medium. taken from the DILIH ray tracing defaults. a/b with 2+2 runs: 34.3 vs 29.7 base fps (+16%), and the picture was checked by eye. on by default; remove the line for the title\'s high setting.',
  },
  LARP_DLSS_PRESET: {
    fps: '+15% fps', risk: 'safe', why: 'k: faster model on rtx 50. m is a touch sharper.',
    speed: 'good', picture: 'meh', pictureText: 'a touch softer',
    simple: 'picks a faster dlss upscaler model: more frames for a slightly softer picture.',
    detail: 'switches the DLSS upscaler from model M to model K, which NVIDIA lists as cheaper on RTX 50 cards. a/b with 2+2 runs: 34.2 vs 29.7 base fps (+15%). model M is a touch sharper. K is the usual pick because the gain is large and the difference is small.',
  },
  LARP_UPSCALER: {
    fps: 'about the same', risk: 'safe', why: 'off by default: cleaner rt reflections at almost no cost, try it.',
    speed: 'meh', picture: 'good', pictureText: 'cleaner rt',
    simple: 'uses nvidia\'s ai denoiser so ray traced reflections and shadows look cleaner.',
    detail: 'with "dlss-rr" the upscaler becomes DLSS Ray Reconstruction, NVIDIA\'s AI denoiser for ray traced reflections and shadows. measured cost on this pc: about 0 fps, with cleaner ray traced surfaces. off by default only because it is newer; LARP_DLSS_RR_PRESET picks its model.',
  },
  LARP_FRAME_GENERATION: {
    fps: '4x: about 138 shown', lag: 'a little more than 2x', risk: 'safe', why: '4x: tested with no resets on this card.',
    speed: 'good', picture: 'meh', pictureText: 'generated frames',
    simple: 'adds generated frames between real ones so motion looks much smoother.',
    detail: 'frame generation shows 2, 3 or 4 frames for each frame the game draws; 4x needs an RTX 50 card. bot run on 12-10: 4 frames shown per game frame, 0 resets, base fps 34.5 vs 35.9 at 2x, so about 138 shown on the 240 Hz screen. generated frames can show small artifacts in fast motion and add a little lag. 4x is the usual pick; remove the line to choose in the f10 menu.',
  },
  LARP_REFLEX_SLEEP: {
    fps: 'skip: +9% fps', lag: 'skip: 92 ms vs 50 ms', risk: 'safe', why: 'on: low input lag matters more than 9%.',
    speed: 'good', ...SAME,
    simple: 'skipping the reflex wait gives a few more frames, but the controls feel slower.',
    detail: 'NVIDIA Reflex makes the cpu wait so frames do not queue up, which keeps input lag low. skipping that wait measured +9% fps, but input lag went from 50 ms to 92 ms. the usual setup keeps the wait on, because that lag is easy to feel.',
  },
  LARP_DRAW_SCRATCH: cpuOff('reuses each list\'s draw staging buffers', 'thanos-larp'),
  LARP_CONST_WORDS: cpuOff('keeps root constants up to 16 words inline', 'thanos-larp'),
  LARP_BARRIER_BATCH: cpuOff('sends two back to back barriers as one call', 'thanos-larp'),
  LARP_CLAMP_SCOPED: cpuOff('makes the indirect draw clamp order only its own buffer', 'OceanDrive'),
  LARP_ROOTSIG_CACHE: cpuOff('shares one root signature between pipelines with the same layout', 'OceanDrive'),
  LARP_MAINT_BATCH: cpuOff('sends the two per-submission upkeep lists in one call', 'OceanDrive'),
  LARP_FG_ONE_LIST: {
    fps: 'no change', risk: 'safe', why: 'off: neutral on this pc.',
    speed: 'meh', ...SAME,
    simple: 'a frame generation detail that made no difference here.',
    detail: 'puts frame generation\'s evaluation and the first shown picture in one command list and one present. a/b on a gpu bound scene: neutral. off by default; remove the # to try it.',
  },
  LARP_CARD_RESERVE_MB: {
    fps: '4 gb: about 25 freezes', risk: 'watch', why: '0: reserving memory made it worse.',
    speed: 'bad', ...SAME,
    simple: 'holds back graphics card memory. here that caused freezes, so it is set to 0.',
    detail: 'reserves part of the graphics card memory up front. a 4 GB reserve made it worse on this pc: 15.7 GB used and about 25 freezes. the usual value is 0, which means off.',
  },
  LARP_AUDIO_BUFFER_MS: {
    risk: 'safe', why: '100: 60 ms crackled in heavy scenes.',
    speed: 'meh', ...SAME,
    simple: 'decodes sound a bit further ahead so it does not crackle in busy scenes.',
    detail: 'how many milliseconds of game audio are decoded ahead. 60 ms crackled at about 26 fps; 100 ms rides through the heavy sections. speed was not measured; the cost is a little memory.',
  },
  LARP_PAGER_BACKOFF: {
    fps: 'less stutter', risk: 'safe', why: 'on: a waiting thread stops burning a core.',
    speed: 'good', ...SAME,
    simple: 'stops a waiting thread from hogging the cpu, so less stutter while the world loads.',
    detail: 'when a memory request is refused, the thread waits 1 ms instead of spinning a core at 100%. from VODKA and larpcity. it targets stutter while streaming; no fps number was taken. on by default.',
  },
  LARP_ARENA_KEEP: {
    fps: 'fewer stalls', risk: 'safe', why: 'on: freed memory kept ready.',
    speed: 'good', ...SAME,
    simple: 'keeps some freed memory ready to reuse, so fewer stalls while the world loads.',
    detail: 'keeps up to 256 MB of given back pages committed, so there are fewer slow VirtualAlloc calls while streaming. from VODKA. no fps number was taken. on by default.',
  },
  LARP_ALIAS_DIRECT: {
    fps: 'not measured', risk: 'watch', why: 'off: waits for a look test.',
    speed: 'meh', picture: 'meh', pictureText: 'not checked',
    simple: 'copies some textures in one step instead of two. not tested yet.',
    detail: 'copies aliased textures with one gpu copy instead of two. from VODKA. not measured, and it touches textures, so it stays off until a visual a/b.',
  },
  LARP_WEATHER_ROWS: {
    risk: 'risky', why: 'on (owner): may touch your save. test on a spare save first.',
    speed: 'meh', ...SAME,
    simple: 'adds rows to pick and cycle the weather in the f10 menu.',
    detail: 'adds rows to set or cycle the weather in the f10 menu; time of day rows are always there. turned on by the owner on 12-10 after backing up the save. it may touch your save, so test on a spare save first. speed not measured.',
  },
  LARP_VIEWPASS_AHEAD: {
    fps: 'not measured', risk: 'risky', why: 'off: may show stale geometry.',
    speed: 'meh', picture: 'meh', pictureText: 'may show old geometry',
    simple: 'an experiment that moves some gpu prep to its own thread. it can show old geometry.',
    detail: 'runs the heap view pass at present time on its own thread. experimental and not measured. it may show stale geometry, so it is off.',
  },
  LARP_FEED_UNLOCKED_COPY: {
    fps: 'not measured', risk: 'watch', why: 'off: experimental.',
    speed: 'meh', ...SAME,
    simple: 'an experimental cpu tweak. not measured yet.',
    detail: 'copies fed heap bytes with the lock released, so other threads wait less. experimental and not measured. off by default.',
  },
  LARP_NO_BG_SHADER_WORK: {
    fps: 'not measured', risk: 'watch', why: 'off: may need windows developer mode.',
    speed: 'meh', ...SAME,
    simple: 'stops windows from re-optimising shaders in the background. not measured yet.',
    detail: 'stops the D3D12 runtime from re-optimising shaders in the background, which frees some cpu. not measured. it may need Windows developer mode, so it is off.',
  },
  LARP_NO_TEARING: {
    lag: 'a little more', risk: 'safe', why: 'off: tearing is rare at the frame cap, less lag without it.',
    speed: 'meh', picture: 'good', pictureText: 'no tearing',
    simple: 'stops screen tearing, for a little more input lag.',
    detail: 'presents in a vsync style, so the screen never shows parts of two frames at once. it adds a little input lag. off by default because tearing is rare at the frame cap. speed not measured.',
  },
  LARP_KEEP_AWAKE: {
    risk: 'safe', why: 'on: no sleep or screen saver mid game.',
    speed: 'meh', ...SAME,
    simple: 'keeps the pc and screen awake while you play.',
    detail: 'tells Windows not to sleep or start the screen saver while the game runs. no effect on speed. on by default.',
  },
  LARP_HOLD_CLOCKS: {
    fps: 'steadier in back', risk: 'safe', why: 'on: windows keeps full cpu speed for the game.',
    speed: 'good', ...SAME,
    simple: 'keeps the cpu at full speed for the game even when its window is not in front.',
    detail: 'asks Windows to keep full cpu clocks for the game and its shader compilers when the window is not in front. from VODKA. no fps number was taken. on by default.',
  },
  LARP_MESH_WARM: {
    fps: 'fewer stalls', risk: 'safe', why: 'on: fewer first-use stalls.',
    speed: 'good', ...SAME,
    simple: 'prepares mesh shaders ahead of time, so fewer hitches the first time you see things.',
    detail: 'warms mesh pipelines on their worker thread, so there are fewer stalls the first time they are used. from Bandaid. no fps number was taken. on by default.',
  },
  LARP_MIPS_PRECREATE: {
    fps: 'fewer stalls', risk: 'safe', why: 'on: fewer streaming stalls.',
    speed: 'good', ...SAME,
    simple: 'prepares textures in the background, so fewer stalls while the world loads.',
    detail: 'makes mip textures on the DirectStorage worker, so there are fewer streaming stalls. from LarpCeption. no fps number was taken. on by default.',
  },
  LARP_FRAME_SPIN: {
    fps: 'steadier timing', risk: 'safe', why: 'on: costs a little cpu.',
    speed: 'good', ...SAME,
    simple: 'waits for the next frame more precisely, so motion is a bit steadier.',
    detail: 'spins the last 1.5 ms of a frame wait instead of sleeping, for steadier frame timing. from VODKA. it costs a little cpu; no fps number was taken. on by default.',
  },
  LARP_NATIVE_MODS: {
    fps: 'not measured', risk: 'watch', why: 'off: experimental, not tried on this pc yet.',
    speed: 'meh', ...SAME,
    simple: 'experimental multiplayer: play with a friend, with the sixm mod running underneath.',
    detail: 'loads sixm, the community multiplayer mod, from the mods folder. the pinned version is fetched on the first start and put back if it changes, so everyone runs the same one. causeway runs it: its server browser and console stay closed (insert and end open them if you need them), it does not ask for a name, and you invite or join from here or from the causeway tab of the game settings. t opens chat, n is talk, first person stays on f8. sixm still shows its own short note when the game starts. off by default: experimental, no game was run with it on this layer yet. off = the game starts as always.',
  },
  LARP_COOP: {
    fps: 'not measured', risk: 'watch', why: 'off: experimental, not tried on this pc yet.',
    speed: 'meh', ...SAME,
    simple: 'co-op with a friend: host a game, or join one with their invite code.',
    detail: 'host starts the co-op server with no window, puts its invite code on the clipboard and in play\\coop-invite.txt, then joins it. a friend\'s invite code joins their game instead. turns on experimental multiplayer by itself. off by default: experimental, and missions are not shared.',
  },
  LARP_COOP_NAME: {
    fps: 'no change', risk: 'safe', why: 'not set: a Player number, picked once and kept.',
    speed: 'meh', ...SAME,
    simple: 'the name your friends see in co-op.',
    detail: 'written to sixm before the game starts, so sixm never stops to ask for one. 3 to 16 letters, digits, spaces, _ or -, starting and ending with a letter or digit. empty keeps the name you had, or picks a Player number once.',
  },
  LARP_SIXM_UI: {
    fps: 'no change', risk: 'watch', why: 'off: causeway runs sixm and keeps its own screens closed.',
    speed: 'meh', ...SAME,
    simple: 'shows sixm as it comes: its own server browser, console, keys and updates.',
    detail: 'for players who want sixm itself. on: its browser opens on start and on home, its console is on f8, it updates itself (the next start with this off puts the pinned one back), and first person moves to f12 again. off: causeway runs it underneath.',
  },
  LARP_MODS: {
    fps: 'no change', risk: 'watch', why: 'not set: the mods beside the game are used.',
    speed: 'meh', ...SAME,
    simple: 'the folder native mods are loaded from. empty means the one beside the game.',
    detail: 'where the layer looks for mod dlls when experimental multiplayer is on. not set: bin\\mods, the folder the sixm download fills. a dll whose name starts with _ or . is skipped. only change it if you keep mods somewhere else.',
  },
  LARP_DSTORAGE_PANIC_GUARD: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'stops a failed file read from freezing the loading thread.',
    detail: 'a failed streaming request no longer hangs its worker. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_ALIAS_PAGES_MAX: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'reserves a bigger pool of address space for texture aliases.',
    detail: 'bigger reserved alias pool (address space only). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_CONSOLE_SAFE: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'a failed console write can no longer close the game.',
    detail: 'a console write failure cannot end the game. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_SCRATCH_MIDDLE: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'command lists keep less scratch memory around.',
    detail: 'command lists hold less scratch memory. risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_RESIDENT_ASK: {
    fps: 'not measured', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'speeds up a memory zeroing step on intel cpus. check for hitches.',
    detail: 'faster memory zeroing emulation on Intel. risk low, with a hitch A/B suggested. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_CUBE_LEAST_LEVEL: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes how cube texture levels are picked in shaders.',
    detail: 'translator correctness fixes (part of one group in the script). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_ISA_BITWISE_MODS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes bitwise shader instructions with modifiers.',
    detail: 'translator correctness fixes (part of one group in the script). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_CVT_RPI_EXACT: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes a rounding conversion in shaders.',
    detail: 'translator correctness fixes (part of one group in the script). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_GET_LOD_COORDS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes the texture level of detail query in shaders.',
    detail: 'translator correctness fixes (part of one group in the script). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_SCALAR_ADD_SCC: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes a scalar add carry flag in shaders.',
    detail: 'translator correctness fixes (part of one group in the script). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_IMAGE_G16_ADDR: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes an image address step in shaders.',
    detail: 'translator correctness fixes (part of one group in the script). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_DS_WRAP_DATA: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes a wrapped data share step in shaders.',
    detail: 'translator correctness fixes (part of one group in the script). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_TYPED_HEAP_ATOMICS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes typed memory atomic steps in shaders.',
    detail: 'translator correctness fixes (part of one group in the script). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_INT_MEDIAN_BOUNDS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes integer median bounds in shaders.',
    detail: 'translator correctness fixes (part of one group in the script). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_RAY_TMIN_CLAMP: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes the nearest hit distance of ray tracing queries.',
    detail: 'ray tracing query fixes (two switches in one group). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_RAY_EXTENT_BITS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes how far ray tracing queries reach.',
    detail: 'ray tracing query fixes (two switches in one group). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_F16_RNE_FAST: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'a cheaper way to convert half floats, fewer shader steps.',
    detail: 'cheaper half-float conversion (upstream counts 17 ops against 42). risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_FENCE_NO_INIT: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'cpu waits no longer wake the graphics device early.',
    detail: 'CPU fence waits do not start the GPU device early. risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_TEX_BLOCK_STREAMING: {
    fps: 'not measured', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'bigger texture heaps on 16 gb cards, fewer stalls, more video memory.',
    detail: 'bigger texture streaming heaps on 16 GB cards (fewer stalls). risk low, uses more VRAM. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_UPLOAD_ARENA_SHARED: {
    fps: 'not measured', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'texture upload buffers are shared and made ahead, fewer stalls when aiming.',
    detail: 'texture upload buffers shared and made ahead (also the _AHEAD switch), fewer stalls when aiming. risk low to medium. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_PRELOAD_NO_DEPTH: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'shadow pipelines stay loaded from the start, so the start is longer.',
    detail: 'shadow pipelines stay loaded from startup. risk low, longer start and more RAM. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_ALIAS_FLOAT_SPLIT: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes a blue fringe along shorelines.',
    detail: 'fixes the shoreline blue fringe. risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_MIPS_READ_POOL: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'reuses texture read buffers instead of making new ones.',
    detail: 'reuses texture read buffers. risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_TEXTURE_ALLOC_INFO_CACHE: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'remembers texture size answers from the driver.',
    detail: 'caches texture size answers from the driver. risk low. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_ASYNC_RESIDENT: {
    fps: 'not measured', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'meh', pictureText: 'pop-in or flicker if wrong',
    simple: 'makes new textures resident off the frame. can pop in or flicker if wrong.',
    detail: 'new textures made resident on the paging queue, off the frame. MEDIUM risk: the riskiest of this kit, pop-in or flicker if it goes wrong. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_GPU_DETILE: {
    fps: 'not measured', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'meh', pictureText: 'check textures',
    simple: 'big compressed textures are untiled on the graphics card, not the cpu.',
    detail: 'big compressed textures detiled on the GPU, not the CPU. risk medium, needs a visual check. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_ICACHE_FLUSH: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'flushes the cpu code cache after the layer patches code.',
    detail: 'flushes the CPU instruction cache after patching code. no stated risk. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_CRASH_STDERR_SAFE: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'a crash report always reaches the crash log.',
    detail: 'the crash report always reaches the crash log. no stated risk. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_CRASH_REGS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'the crash log shows code bytes and memory near the registers.',
    detail: 'the crash log shows instruction bytes and memory near registers. no stated risk. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_SETTINGS_BOM: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'settings files saved with a byte order mark read correctly.',
    detail: 'settings files saved with a BOM read correctly. no stated risk. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_WHEEL_KEYS_LB: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'on keyboard and mouse, tab and q switch the weapon wheel in a car.',
    detail: 'KB/M: Tab + Q switches the weapon wheel in a car. no stated risk. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_LEAN_GAMEPLAY_CAM: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'the lean keys only work in the gameplay camera.',
    detail: 'KB/M: lean keys only in the gameplay camera. risk low, a matter of feel. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_PROMPTS_PAD: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'choosing pad for button prompts shows the stock xbox prompts.',
    detail: 'LARP_PROMPTS=pad means stock Xbox prompts. no stated risk. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_ACHIEVEMENTS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'offline achievement progress is kept in a text file.',
    detail: 'offline achievement progress kept in achievements.txt. no stated risk. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_ZIPLOGS_DECODE: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'the f6 zip includes every log and the build info.',
    detail: 'the F6 zip (and the _EXTRA zip) includes all logs and the build info. no stated risk. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_VEHICLE_LOG_INFO: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'vehicle seat and camera changes are written to the log.',
    detail: 'vehicle seat and camera changes logged at info. no stated risk. from kit 4, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_LIT_TILES: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'lighting covers the edge',
    simple: 'keeps lighting right to the edge of an ultrawide screen at native.',
    detail: 'native or DLAA at 5120x1440: render width held to 4096 so lighting covers the right edge (DLSS Quality unaffected). from kit 5, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_DSTORAGE_LEN_ONCE: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'streaming asks for a file\'s length once instead of on every read.',
    detail: 'streaming asks a file\'s length once, not every read. no stated risk. from kit 5, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_UPLOAD_EPOCH: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'the texture upload byte count stays right when a buffer is released.',
    detail: 'texture upload byte count stays right across a release. risk low. from kit 5, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_PANIC_RECOVER: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'a failure while making one shader fails only that shader, not the game.',
    detail: 'a crash inside shader translation or pipeline making fails that one shader instead of hanging the game. risk low. from kit 5, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_BLAS_BUFFERS_ONCE: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'fewer reference count calls while building ray tracing data.',
    detail: 'fewer refcount calls building ray tracing arrays. risk low. from kit 5, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_DOT4_I8: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'translates two int8 dot instructions instead of refusing the shader.',
    detail: 'translates two int8 dot instructions instead of refusing the shader. risk low, and the shader cache rebuilds. from kit 5, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_WARM_MANIFEST_ALIAS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'changing the alias share switch keeps the fast start list.',
    detail: 'flipping LARP_ALIAS_SHARE keeps the warm manifest. no stated risk. from kit 5, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_DIRECT_BITCODE: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'a faster shader writer that makes the same output.',
    detail: 'faster shader writer with identical output. no stated risk. from kit 5, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_FMA_SPLIT: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes hard square blocks in shadows on nvidia cards.',
    detail: 'fixes hard 16x16 shadow blocks on NVIDIA (a fused multiply-add split). risk low, and the shader cache rebuilds once. from kit 12-13, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_D3D_BG_IDLE: {
    fps: 'not measured', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'the driver\'s background shader threads run at idle priority.',
    detail: 'the driver\'s background shader compile threads at idle priority. MEDIUM risk: vodka hit a 3.9 s stall when lowering this priority. from kit 12-13, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_PERMLANE_LANES: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes the permlane lane shuffle step in shaders.',
    detail: 'translator fix for v_permlane. risk low, and the shader cache rebuilds. from kit 12-13, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_MENU_FAST_PAINT: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'the f10 menu draws faster.',
    detail: 'the F10 menu paints faster (upstream says 3.5x at 4K, not measured here). no stated risk. from kit 12-13, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_COMPARE_COALESCE: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'fewer small graphics jobs when a buffer write is split.',
    detail: 'fewer GPU compare dispatches for split buffer writes. risk low. from kit 12-13, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_LOOP_EXIT: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'shader loops end cleanly at their limit on every card.',
    detail: 'shader loops exit cleanly at their limit on every card (it was AMD only). risk low, and shaders retranslate once. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_JOIN_EDGES: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'drops empty blocks from translated shaders.',
    detail: 'drops empty blocks from translated shaders (it was AMD only). risk low. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_VODKA_SHADERS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'reads replacement shader files when the replace folder has any.',
    detail: 'reads vodka replacement shader files if any are in the replace folder. no risk if the folder has none. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_NARROW_INDIRECT: {
    fps: 'not measured', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'indirect draw waits stop covering all compute work. a speed lever to test.',
    detail: 'indirect draw barriers stop widening to all compute work. MEDIUM risk, A/B it as an fps lever. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_CARDED_FIRST: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'fixes a crash and a race by copying before publishing.',
    detail: 'crash and race fix: the copy is listed before it is published. risk low. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_SPARSE_UNMAP_ORDER: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'fixes a race when streamed geometry is unmapped.',
    detail: 'race fix for streamed geometry unmaps. risk low. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_BARRIER_RANGE: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'fixes a barrier range that could wrap around.',
    detail: 'barrier subresource range fix (no wrap). risk low. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_RECT_PIECE_LIVE: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'fixes rectangles that read from a reused data block.',
    detail: 'fix for rectangle vertices read from a reused stream block. risk low. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_ROOT_CBV_ZEROS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'unset constant views read zeros instead of old data.',
    detail: 'unset root constant views read zeros instead of stale data. risk low. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_VIEW_CUT: {
    fps: 'not measured', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'meh', pictureText: 'could hide a draw',
    simple: 'vertex and index views are cut to their real size.',
    detail: 'vertex and index views are cut to their real size, and an empty index view drops the draw. risk low, but it could hide a draw. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_RECORD_PRIORITY: {
    fps: 'not measured', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'list recording threads run at top priority, may starve other threads.',
    detail: 'list recording threads at top priority (clancy claims +11% in a 4-core mode, not measured here). MEDIUM risk, it may starve other threads. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_TARGETED_BARRIERS: {
    fps: 'not measured', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'copy waits and barriers cover only their own buffers. a speed lever to test.',
    detail: 'copy waits and UAV barriers scoped to their buffers (larpcity PR 3569 via LarpRTX). MEDIUM risk, A/B it as an fps lever. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_WINDOW_CLEAR_OF_TAKEN: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'memory windows stay clear of buffers the graphics card owns.',
    detail: 'memory windows clamped clear of GPU-owned buffers (larpcity PR 392). risk low. from kit 6, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_FAST_FP: {
    fps: 'not measured', risk: 'watch', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'meh', pictureText: 'may change',
    simple: 'turns on fast math flags in shaders. the likeliest speed lever of its kit.',
    detail: 'vodka fast-math flags on shaders (it was the opt-in LARP_SHADER_FAST=1). The comment calls it the likeliest fps lever in its kit, and it can change the picture. from kit 7a, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_FEED_OUTSIDE_FAST: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'a faster path for heap writes outside card ranges.',
    detail: 'heap feed fast path for writes outside card ranges (funk-larp). risk low. from kit 7a, on by default in the build; a "0" line turns it off. not measured on hardware.',
  },
  LARP_PIPELINE_WAIT_MS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'how long a frame waits for pipelines to build.',
    detail: 'how long a frame may wait for pipeline builds. The script lists it with the other kit 7a defaults (8 in the line\'s note); 0 turns it off. from kit 7a, on by default in the build; see the line in the script. not measured on hardware.',
  },
  LARP_DSTORAGE_STAGING_MB: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'size of the streaming staging buffer.',
    detail: 'size of the streaming staging buffer (48 in the line\'s note). 0 turns it off. one of the kit 7a defaults. from kit 7a, on by default in the build; see the line in the script. not measured on hardware.',
  },
  LARP_XMA_HOLD_MS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'how long the audio decoder holds before it plays.',
    detail: 'how long the XMA audio decoder holds (120 in the line\'s note). 0 turns it off. one of the kit 7a defaults. from kit 7a, on by default in the build; see the line in the script. not measured on hardware.',
  },
  LARP_HITCH_MS: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'logs what a long frame spent its time on. 0 turns it off.',
    detail: 'logs what a long frame spent its time on, from 65 ms by default. 0 = off. from kit 4, on by default in the build; see the line in the script. not measured on hardware.',
  },
  LARP_CRASH_DUMP: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'how big a crash dump is. small by default, full or none.',
    detail: 'minidump on a crash, small by default (about 250 MB, newest 3 kept). full = full dump, 0 = none. from kit 5, on by default in the build; see the line in the script. not measured on hardware.',
  },
  LARP_HEAP: {
    fps: 'not measured', risk: 'safe', why: 'on: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'which memory allocator the layer uses. mimalloc by default.',
    detail: 'the layer allocator, mimalloc by default. system = the OS heap. from kit 7a, on by default in the build; see the line in the script. not measured on hardware.',
  },
}

/** switches with no measurement: a plain sentence, and a fix where reading the comment alone
 * would grade them wrong. no numbers here. */
export const PLAIN: Record<string, Partial<Impact>> = {
  LARP_RESOLUTION: { simple: 'the screen size the game draws at, here the full ultrawide monitor.' },
  LARP_CARD_WAIT_WATCH: { simple: 'writes a log line when the graphics card makes the game wait long. logging only.' },
  LARP_ALIAS_SHARE: { simple: 'packs some texture copies together to save video memory.' },
  LARP_KEPT_MIPS_MB: { simple: 'caps how much texture detail is kept in video memory, so the card does not run out.' },
  LARP_STALL_S: { fps: 'not measured', speed: 'meh', simple: 'writes a report when the game hangs for a few seconds. logging only.' },
  LARP_LONG_FRAME_MS: { simple: 'writes a log line for each very slow frame. logging only.' },
  LARP_AUDIO_LOCK: { simple: 'keeps the game\'s sound memory loaded, against crackle in long sessions.' },
  LARP_MEM_ACCOUNT: { simple: 'logs graphics card memory use while it is over the target. logging only.' },
  LARP_FULLSCREEN: { simple: 'runs the game as a borderless window over the whole monitor.' },
  LARP_HDR: { picture: 'good', pictureText: 'hdr', simple: 'turns on hdr output when windows hdr is on, for brighter highlights.' },
  LARP_HDR_PAPER_WHITE: { simple: 'how bright menus and the hud are in hdr.' },
  LARP_RAY_TRACING: { pictureText: 'no rt shadows', simple: 'turns off ray traced moving shadows and keeps ray traced lighting, for speed.' },
  LARP_RT_FAST_TRACE: { simple: 'builds ray tracing data so it is quicker to trace. same picture.' },
  LARP_F16_NATIVE: { picture: 'good', pictureText: 'same, bit exact', simple: 'shorter shader code with the exact same result.' },
  LARP_MESH_EXACT: { simple: 'mesh shaders tell the card their real sizes instead of the maximum.' },
  LARP_WEATHER_FIX: { simple: 'makes weather and seasons change again.' },
  LARP_RAIN_FIX: { simple: 'makes rainy weather actually rain, without a hitch.' },
  LARP_BUFFER_AHEAD: { simple: 'part of the extras pack from a fork author: prepares buffers ahead of time.' },
  LARP_HEAP_AHEAD: { simple: 'part of the extras pack from a fork author: prepares memory heaps ahead of time.' },
  LARP_COPY_SLABS: { simple: 'part of the extras pack: how memory copies are grouped. verify is the proven value.' },
  LARP_ONE_MAKER: { simple: 'part of the extras pack: one thread makes resources. goes with copy slabs.' },
  LARP_VIEW_SHAPES: { simple: 'part of the extras pack: reuses resource view shapes.' },
  LARP_RECORD_SIDE: { simple: 'part of the extras pack: records gpu commands on a side thread.' },
  LARP_RECORD_SIDE_PARTS: { simple: 'part of the extras pack: which parts the side thread records first.' },
  LARP_VIEW_FINISH_GUARD: { simple: 'skips a missing entry instead of crashing.' },
  LARP_HEAPFEED_PRUNE: { simple: 'skips memory copies that a later copy replaces anyway.' },
  LARP_UPSCALER_SCALE: { pictureText: 'upscaled', simple: 'how much the picture is upscaled. 0.5 is dlss performance, the fast choice.' },
  LARP_WIDE_FILLS: { simple: 'groups small memory fills on the cpu instead of doing them one by one.' },
  LARP_TEXTURE_AT_CACHE: { simple: 'each thread remembers texture lookups, so the cpu does less work.' },
  LARP_KEEP_DRAWN_PIPELINES: { simple: 'prepares the shaders the game drew before while you are in the menu.' },
  LARP_QUAD_VARIANT_WAIT: { simple: 'waits for some special shaders instead of drawing with the basic one meanwhile.' },
  LARP_SHADER_REPLACE: { picture: 'meh', pictureText: 'may change', simple: 'which set of rewritten shaders the game loads.' },
  LARP_STREAMLINE_DIR: { simple: 'where the nvidia streamline files are, for frame generation.' },
  LARP_FRAME_GENERATOR: { simple: 'which path makes the in-between frames. streamline is the newer one.' },
  LARP_LOG: { simple: 'how much goes into the log file. for finding problems.' },
  LARP_CACHE_DIR: { picture: 'good', pictureText: 'same', simple: 'the folder for the shader cache, so the game starts faster next time.' },
  LARP_DATA_DIR: { simple: 'the folder for your saves and settings.' },
  LARP_FRAME_RATE: { simple: 'the frame rate cap the launcher sets.' },
  LARP_DLSS_PATH: { simple: 'the folder with the dlss files.' },
  LARP_FSR_PATH: { simple: 'the folder with the fsr files.' },
  LARP_SUBMIT_EARLY_UNLOCK: { simple: 'lets other threads send work while one waits. only matters under heavy load.' },
  LARP_TWIN_SKIP: { simple: 'skips depth copies nothing reads. turn it off if depth flickers.' },
  LARP_HDR_METADATA: { simple: 'tells the monitor about the hdr picture. it may change the tone mapping.' },
  LARP_DEPTH_PSO_WAIT: { fps: 'can stutter cold', speed: 'meh', picture: 'good', pictureText: 'no missing shadows', simple: 'waits for shadow shaders so shadows are never missing, but can stutter at first.' },
  LARP_RT_BATCH: { simple: 'uploads ray tracing objects in one batch. on unless set to 0.' },
  LARP_BUFOBJ_DIFF: { risk: 'risky', simple: 'sends only the changed parts of buffers to the card. untested, may freeze geometry.' },
  LARP_WATER_TAA_SKIP: { picture: 'good', pictureText: 'no shore streaks', simple: 'removes the bright blue streaks along shore lines.' },
  LARP_PHOTO: { picture: 'good', pictureText: 'same', simple: 'photo mode, saving pictures as png files.' },
  LARP_ULTRAWIDE_HUD: { simple: 'puts the hud in the corners of a 32:9 screen.' },
  LARP_PIPELINE_BUDGET_NEWEST: { picture: 'good', pictureText: 'same', simple: 'gives the shader wait time of each frame to the newest frame.' },
  LARP_FF_DEDUP: { simple: 'skips sending settings to the card that did not change, so the cpu does less.' },
}

/** the script comment without its "#" marks and extra spaces */
export function cleanNote(note: string): string {
  return note.replace(/\s*#\s*/g, ' ').replace(/\s+/g, ' ').trim()
}

const PICTURE_RX = /picture|quality|shader|hdr|visual|surfaces|flicker|stretched|streaks|tone map|reflection|shadow|depth/

/** the measured part of a script comment, in short: "+16%", "34.3 vs 29.7 base fps", "no fps gain", "crash" */
export function impactFromNote(note: string): Impact | undefined {
  const n = note.toLowerCase()
  const parts: string[] = []
  const pct = /([+-]\d+(?:\.\d+)?)\s*%/.exec(n)?.[1]
  if (pct) parts.push(`${pct}% fps`)
  else {
    const vs = /(\d+(?:\.\d+)?)\s*vs\s*(\d+(?:\.\d+)?)\s*(?:base\s*)?fps/.exec(n)
    if (vs) {
      const d = ((Number(vs[1]) - Number(vs[2])) / Number(vs[2])) * 100
      parts.push(`${d >= 0 ? '+' : ''}${d.toFixed(0)}% fps`)
    }
  }
  if (!parts.length && /no fps gain|neutral|no gain/.test(n)) parts.push('no change')
  const crash = /\bcrash/.test(n) && !/instead of crashing|no crash/.test(n)
  const off = /\boff\b|experimental|untested/.test(n)
  if (!parts.length && !crash && !/\bfps\b|stall|stutter|freeze/.test(n)) return undefined
  const fps = parts[0] ?? (/stall|stutter|freeze/.test(n) ? 'less stutter' : 'not measured')
  const gain = /^\+/.test(fps) || fps === 'less stutter'
  const loss = /^-/.test(fps) || crash || /long frames on/.test(n)
  const pic = PICTURE_RX.test(n) ? 'meh' : 'good'
  return {
    fps,
    risk: crash ? 'risky' : off ? 'watch' : 'safe',
    why: crash ? 'crashed in tests.' : off ? 'off for now.' : 'from the usual script.',
    speed: loss ? 'bad' : gain ? 'good' : 'meh',
    picture: pic,
    pictureText: pic === 'good' ? 'same' : 'may change',
    simple: (crash ? 'this crashed the game in tests. leave it off.' : `a tweak from the usual script: ${fps}.`).toLowerCase(),
    detail: cleanNote(note),
  }
}

export function impactOf(name: string, note: string): Impact | undefined {
  return IMPACT[name] ?? impactFromNote(note)
}

/** always an answer: the table, the script comment's numbers, or a "not measured" reading of the
 * comment. `hint` is the switch's short hint from features.ts META, used as the plain sentence. */
export function explain(name: string, note: string, hint = ''): Impact {
  const table = IMPACT[name]
  if (table) return table
  return { ...guess(name, note, hint), ...PLAIN[name] }
}

function guess(name: string, note: string, hint: string): Impact {
  const plain = hint ? `${hint.replace(/[.\s]+$/, '')}.`.toLowerCase() : ''
  const fromNote = impactFromNote(note)
  if (fromNote) return fromNote.risk === 'risky' || !plain ? fromNote : { ...fromNote, simple: plain.toLowerCase() }
  const clean = cleanNote(note)
  const n = note.toLowerCase()
  const pic = PICTURE_RX.test(n)
  const first = clean.replace(/^(?:[\w-]+:\s*)?(?:ab-\d+\s*(?:\w+\s*)?(?:\([^)]*\))?:?\s*)?/i, '').split(/[;(]/)[0].trim().toLowerCase()
  return {
    fps: 'not measured',
    risk: /experimental|picture risk|stutter/.test(n) ? 'watch' : 'safe',
    why: clean ? 'as the usual script has it.' : 'no note in the usual script.',
    speed: 'meh',
    picture: pic ? 'meh' : 'good',
    pictureText: pic ? 'may change' : 'same',
    simple: plain || (first ? `${first.replace(/[.\s]+$/, '').toLowerCase()}.` : `sets ${name.replace(/^LARP_/, '').toLowerCase().replace(/_/g, ' ')}.`),
    detail: clean ? `${clean} not measured.` : 'the usual script has no comment for this switch. not measured.',
  }
}

/** "speed +16%" / "speed not measured" */
export function speedTag(im: Impact): string {
  const f = im.fps ?? 'not measured'
  const pct = /^([+-]?\d+(?:\.\d+)?%)/.exec(f)?.[1]
  return `speed ${pct ?? f}`
}

export function pictureTag(im: Impact): string {
  return `picture ${im.pictureText}`
}
