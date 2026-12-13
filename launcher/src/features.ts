/* The feature layer of the all-switches page.
 *
 * The daily script has lines (`$env:LARP_X = "1"`, on or commented out). A person thinks in
 * features: "photo mode is on". This file maps one to the other, both ways, and nothing else:
 * no DOM, no backend. launcher.json keeps its format (a choice is still {on, val} per LARP name).
 *
 * `on` below always means "the line is active"; `val` in an Op is the raw script value (quoted). */

import type { ShaderPack, SwitchValue, SwitchView } from './types'

export type Op = { name: string; on: boolean; val?: string | null }

export type GroupId =
  | 'new'
  | 'picture'
  | 'display'
  | 'performance'
  | 'frames'
  | 'input'
  | 'audio'
  | 'game'
  | 'diagnostics'

/** one pick of an enumeration. `val` is unquoted; `raw` (a script value as written) wins over it.
 * on false = the line is commented out. */
export interface Choice {
  label: string
  on: boolean
  val?: string
  raw?: string
  /** a known problem with this pick, shown with it */
  warn?: string
}

export type Control =
  /* inverted: the feature is on while the line is OFF; the line (= "0") turns it off.
   * zeroOff: the script documents "0" as off, so off writes "0" instead of removing the line. */
  | { kind: 'bool'; inverted?: boolean; zeroOff?: boolean }
  /* unset: what the game uses while the line is off; an empty field then means "line off" */
  | { kind: 'number'; unit: string; min?: number; max?: number; step?: number; slider?: boolean; unset?: string }
  | { kind: 'enum'; choices: Choice[] }
  /* one choice per line the script has for the name, plus off */
  | { kind: 'variants' }
  | { kind: 'text'; unset?: string }
  | { kind: 'path' }
  /* not understood: the line's own on/off and value */
  | { kind: 'raw' }

export interface Feature {
  name: string
  label: string
  hint: string
  /** where it lives when it is not new */
  home: GroupId
  /** the section it is listed in */
  group: GroupId
  isNew: boolean
  /** false: not in the table below (a switch added to the script after this build) */
  known: boolean
  control: Control
}

export const GROUPS: { id: GroupId; label: string; hint: string }[] = [
  { id: 'new', label: 'new', hint: 'added lately, and switches this launcher does not know yet' },
  { id: 'picture', label: 'picture', hint: 'hdr, ray tracing, upscaling, camera' },
  { id: 'display', label: 'display', hint: 'resolution, window, monitor, hud shape' },
  { id: 'performance', label: 'performance', hint: 'speed, memory and stutter' },
  { id: 'frames', label: 'frame generation and shaders', hint: 'streamline, dlss, shader sets' },
  { id: 'input', label: 'input and controller', hint: 'keyboard, dualsense, prompts' },
  { id: 'audio', label: 'audio', hint: 'volume, reverb, buffer' },
  { id: 'game', label: 'game and world', hint: 'weather, photo mode, add-ons' },
  { id: 'diagnostics', label: 'diagnostics and folders', hint: 'logging, reports, where files go' },
]

/** switches tagged ab-NNNN from this number on are "new" */
export const NEW_FROM = 1214

const B: Control = { kind: 'bool' }
const INV: Control = { kind: 'bool', inverted: true }
const ZERO: Control = { kind: 'bool', zeroOff: true }
const PATH: Control = { kind: 'path' }
const num = (unit: string, more: Partial<Extract<Control, { kind: 'number' }>> = {}): Control => ({ kind: 'number', unit, ...more })
const pick = (...choices: Choice[]): Control => ({ kind: 'enum', choices })
const is = (label: string, val: string): Choice => ({ label, on: true, val })
const unset = (label: string): Choice => ({ label, on: false })

type Meta = [label: string, home: GroupId, hint: string, control: Control]

/* every switch of the daily script (launch-200-fix.ps1 as of ab-1220), read from its lines and
 * their comments. A name that is not here gets a generic row and lands in "new". */
export const META: Record<string, Meta> = {
  // display
  LARP_RESOLUTION: ['resolution', 'display', 'the display mode the game asks for, like 5120x1440', { kind: 'text' }],
  LARP_FULLSCREEN: ['window', 'display', 'borderless covers the whole monitor', pick(is('borderless', 'on'), unset('window'))],
  LARP_MONITOR: ['monitor', 'display', 'a number or a device name. empty = the primary monitor', { kind: 'text', unset: 'primary' }],
  LARP_ULTRAWIDE_HUD: ['ultrawide hud', 'display', 'hud in the corners of a 32:9 screen. turn off if it looks stretched', B],
  LARP_BORDERLESS_EXACT: ['borderless covers the monitor', 'display', 'the borderless window always covers the whole monitor', B],
  LARP_NO_TEARING: ['no tearing', 'display', 'vsync-style presents', B],

  // picture
  LARP_HDR: ['hdr10', 'picture', 'hdr output when windows hdr is on', B],
  LARP_HDR_PAPER_WHITE: ['hdr menu brightness', 'picture', 'how bright menus and hud are in hdr', num('nits', { min: 80, max: 500, step: 10, slider: true })],
  LARP_HDR_METADATA: ['hdr mastering info', 'picture', 'sent to the monitor, which may tone map differently. compare', B],
  LARP_RAY_TRACING: ['ray tracing', 'picture', 'lighter = no ray-traced shadows, ray-traced lighting stays', pick(is('lighter', 'reduced'), unset('full'))],
  LARP_UPSCALER_SCALE: ['dlss render scale', 'picture', '0.5 = dlss performance. lower is faster and softer', num('x', { step: 0.01 })],
  LARP_DEPTH_PSO_WAIT: ['shadows wait for their shaders', 'picture', 'no missing shadows early on. can stutter on a cold cache', B],
  LARP_QUAD_VARIANT_WAIT: ['wait for quad shader variants', 'picture', 'off = draw with the base shader meanwhile', B],
  LARP_FIRST_PERSON: ['first person', 'picture', 'also in the f10 menu, display > camera', B],
  LARP_WATER_TAA_SKIP: ['no blue streaks on shore lines', 'picture', 'skips the water reflection resolve', B],

  // performance
  LARP_CARD_RESERVE_MB: ['video memory reserve', 'performance', 'memory kept free on the card. 0 = none', num('MB', { step: 256 })],
  LARP_ALIAS_SHARE: ['pack alias copies', 'performance', 'saves video memory. turn off if surfaces look wrong', ZERO],
  LARP_KEPT_MIPS_MB: ['kept texture cache', 'performance', 'cap on kept texture detail levels. 0 = no cap', num('MB', { step: 256 })],
  LARP_RT_FAST_TRACE: ['ray tracing structures', 'performance', 'how they are built. same picture either way', pick(is("game's own", '0'), is('fast to trace', '1'), is('every build', '2'))],
  LARP_F16_NATIVE: ['short 16-bit math', 'performance', 'same result, shorter shaders. a change rebuilds the shader cache', B],
  LARP_MESH_EXACT: ['exact mesh counts', 'performance', 'mesh shaders pass their real vertex and primitive counts', B],
  LARP_BUFFER_AHEAD: ['buffers ahead', 'performance', 'extras pack', B],
  LARP_HEAP_AHEAD: ['heaps ahead', 'performance', 'extras pack', B],
  LARP_COPY_SLABS: ['copy slabs', 'performance', 'extras pack. verify is the proven value, with one maker on', pick(is('verify', 'verify'), unset('off'))],
  LARP_ONE_MAKER: ['one maker', 'performance', 'extras pack. goes with copy slabs', B],
  LARP_VIEW_SHAPES: ['view shapes', 'performance', 'extras pack', B],
  LARP_RECORD_SIDE: ['record side', 'performance', 'extras pack', B],
  LARP_RECORD_SIDE_PARTS: ['record side parts', 'performance', 'extras pack', pick(is('priority', 'priority'), unset('off'))],
  LARP_VIEW_FINISH_GUARD: ['view finish guard', 'performance', 'extras pack. leaves a missing entry out instead of crashing', B],
  LARP_HEAPFEED_PRUNE: ['drop covered heap copies', 'performance', 'skips copies that a later copy covers whole', B],
  LARP_WIDE_FILLS: ['batched upload fills', 'performance', 'cpu saver. off = one fill at a time', ZERO],
  LARP_TEXTURE_AT_CACHE: ['texture lookup cache', 'performance', 'cpu saver. off = the shared map each time', ZERO],
  LARP_KEEP_DRAWN_PIPELINES: ['keep drawn shaders warm', 'performance', 'turn off if the warmup in the menu feels too slow', INV],
  LARP_HOLD_CLOCKS: ['full cpu speed in the background', 'performance', 'windows keeps the game fast while its window is not in front', B],
  LARP_SUBMIT_EARLY_UNLOCK: ['submit without waiting', 'performance', 'other threads submit while one waits. only acts under heavy load', B],
  LARP_MESH_WARM: ['warm mesh shaders', 'performance', 'fewer first-use stalls', B],
  LARP_MIPS_PRECREATE: ['textures made ahead', 'performance', 'fewer streaming stalls', B],
  LARP_FRAME_SPIN: ['frame pacing spin', 'performance', 'spins the end of each frame wait for steadier timing. costs a little cpu', num('µs', { step: 100 })],
  LARP_TWIN_SKIP: ['skip unused depth copies', 'performance', 'picture risk: turn off if depth flickers', B],
  LARP_RT_BATCH: ['batched ray tracing upload', 'performance', 'off = the old upload', INV],
  LARP_DRAW_SCRATCH: ['reuse draw buffers', 'performance', 'cpu side: draw staging is reused, not made per draw', B],
  LARP_CONST_WORDS: ['inline root constants', 'performance', 'cpu side: small root constants kept inline', B],
  LARP_BARRIER_BATCH: ['batched barriers', 'performance', 'cpu side: back-to-back barriers sent as one call', B],
  LARP_BUFOBJ_DIFF: ['upload only changed buffer chunks', 'performance', 'untested: may freeze or break geometry', B],
  LARP_CLAMP_SCOPED: ['scoped indirect-draw clamp', 'performance', 'off by default: no fps gain and more long frames in tests', B],
  LARP_ROOTSIG_CACHE: ['shared root signatures', 'performance', 'off by default: no fps gain and more long frames in tests', B],
  LARP_MAINT_BATCH: ['batched upkeep lists', 'performance', 'off by default: no fps gain and more long frames in tests', B],
  LARP_PAGER_BACKOFF: ['calmer memory waits', 'performance', 'waits 1 ms instead of spinning a core. less streaming stutter', B],
  LARP_ARENA_KEEP: ['kept freed memory', 'performance', 'freed pages kept ready. fewer streaming stalls', num('MB', { min: 64, max: 1024, step: 64, slider: true })],
  LARP_ALIAS_DIRECT: ['one-step texture copies', 'performance', 'off by default: waits for a look test', B],
  LARP_FF_DEDUP: ['skip unchanged draw state', 'performance', 'cpu side: unchanged viewport, scissor and blend state is not sent again', B],
  LARP_FEED_UNLOCKED_COPY: ['unlocked heap copies', 'performance', 'cpu side, experimental: fed-heap bytes copied with the lock released', B],
  LARP_NO_BG_SHADER_WORK: ['no background shader work', 'performance', 'cpu side: stops d3d12 re-optimising shaders. may need developer mode', B],
  LARP_VIEWPASS_AHEAD: ['view pass on its own thread', 'performance', 'experimental: may show stale geometry', B],
  LARP_PIPELINE_BUDGET_NEWEST: ['shader wait goes to the newest frame', 'performance', 'the per-frame shader wait budget belongs to the newest frame', B],

  // frame generation and shaders
  LARP_FG_ONE_LIST: ['frame generation in one pass', 'frames', 'tested neutral on this pc. try it', B],
  LARP_RT_PRESET: ['faster ray tracing', 'picture', 'fast = cheaper rt settings for more fps. off by default while it is tested', pick(is('fast', 'fast'), unset('normal'))],
  LARP_UPSCALER: ['ray reconstruction', 'picture', "cleaner rt reflections and shadows. costs a little fps", pick(is('on', 'dlss-rr'), unset('off'))],
  LARP_DLSS_RR_PRESET: ['ray reconstruction model', 'picture', 'which model ray reconstruction uses. empty = the default', { kind: 'text', unset: 'default' }],
  LARP_DLSS_PRESET: ['dlss model', 'picture', 'k is faster on rtx 50, m a touch sharper', pick(is('k', 'K'), unset('m'))],
  LARP_REFLEX_SLEEP: ['reflex wait', 'frames', 'on = 50 ms lag. skip = +9% fps, 92 ms lag', pick(is('skip', '0'), unset('on'))],
  // ab-1224..1226 (12-10)
  LARP_LAND_SPLIT: ['split land drawing', 'performance', 'land drawn in smaller pieces. not slower here', B],
  LARP_SCOPED_COPY_BARRIER: ['narrower copy waits', 'performance', 'copies wait only for their own buffer', B],
  LARP_PATCH_INSERTQ: ['insertq crash fix', 'performance', 'runs two old amd cpu steps natively. fixes a crash', B],
  LARP_DS_LIGHTBAR_TITLE: ['dualsense light bar', 'input', 'the light bar follows the game', B],
  LARP_DS_RUMBLE_CURVE: ['dualsense rumble', 'input', 'ps5 style motor split on a dualsense', B],
  LARP_LATENCY_REPORT: ['latency in the log', 'diagnostics', 'a pc latency line in play.log every 5 s', B],
  LARP_BCPACK_AVX2: ['faster texture decode', 'performance', 'avx2 texture decoding. same result', B],
  LARP_JOIN_WAKE: ['job wake up', 'performance', 'off: slower here (31.6 vs 33.6 fps)', INV],
  LARP_FEED_DIRECT: ['direct feed', 'performance', 'off: slower here', B],
  LARP_DRAW_FAST: ['fast draws', 'performance', 'off: no gain, more hitches', B],
  LARP_JOB_FUTEX: ['job waits', 'performance', 'off: slower here', B],
  LARP_REFLEX_LIMIT: ['reflex fps limit', 'frames', 'off: caps at 35 fps, no gain', B],
  LARP_ASYNC_COMPUTE: ['async compute', 'performance', 'off: no gain here', B],
  LARP_COALESCE_SENDS: ['merged sends', 'performance', 'off: no gain here', B],
  LARP_OPT_FENCE_WAIT: ['fence wait', 'performance', 'on by default. 0 measured slower', INV],
  LARP_WAIT_SPIN_US: ['wait spin', 'performance', 'off: 50 measured slower', num('µs', { step: 10 })],
  LARP_SL_BUFFERS: ['streamline buffers', 'frames', 'off: 6 gave no gain', num('', { step: 1 })],
  LARP_CORES: ['cpu cores', 'performance', 'off: free gave no gain', pick(is('free', 'free'), unset('game decides'))],
  LARP_SHADER_FAST: ['fast shaders', 'frames', 'off: rebuilds the shader cache, not measured', B],
  LARP_HOST_FLOAT: ['host float math', 'frames', 'off: rebuilds the shader cache, not measured', B],
  LARP_SUBMIT_AHEAD: ['submit ahead', 'performance', 'on by default. gpu work sent from its own thread', INV],
  LARP_VODKA_VBIB_DEDUP: ['skip repeat buffers', 'performance', 'on by default. from vodka', INV],
  LARP_VODKA_MIPS_WAVE: ['batched mip uploads', 'performance', 'on by default. from vodka', INV],
  LARP_VODKA_SCRATCH_WORDS: ['smaller scratch', 'performance', 'on by default. from vodka', INV],
  LARP_BARRIER_MERGE: ['merged barriers', 'performance', 'on by default. from oceandrive', INV],
  LARP_CPU_WAVE1: ['vodka cpu wave 1', 'performance', 'on by default. from vodka', INV],
  LARP_FG_RESUME: ['frame gen comes back', 'frames', 'on by default. after map, pause or a skipped cutscene', INV],
  LARP_AUDIO_MMCSS: ['audio priority', 'audio', 'on by default. game audio gets pro audio priority', INV],
  // ab-1227 (12-11): on in the build, the "0" line turns them off
  LARP_RT_BUILD_BARRIERS: ['rt build barriers', 'performance', 'off: tested with merged barriers', INV],
  LARP_VODKA_HOSTED_LOCKFREE: ['lock-free hosted memory', 'performance', 'off: no gain as a group (vodka waves 5 to 8)', INV],
  LARP_VODKA_STAGE_QUICK: ['quick staging', 'performance', 'off: no gain as a group (vodka waves 5 to 8)', INV],
  LARP_VODKA_ARENA_CACHE: ['arena cache', 'performance', 'off: no gain as a group (vodka waves 5 to 8)', INV],
  LARP_VODKA_VAS_SKIP: ['address space skip', 'performance', 'off: no gain as a group (vodka waves 5 to 8)', INV],
  LARP_VODKA_BYTE_VIEWS: ['byte views', 'performance', 'off: no gain as a group (vodka waves 5 to 8)', INV],
  LARP_VODKA_AVX2_COPY: ['avx2 copies', 'performance', 'off: no gain as a group (vodka waves 5 to 8)', INV],
  LARP_VODKA_MIPS_TRIM_ONCE: ['mip trim once', 'performance', 'off: no gain as a group (vodka waves 5 to 8)', INV],
  LARP_VODKA_SKIP_USED_BY: ['skip used-by', 'performance', 'off: no gain as a group (vodka waves 5 to 8)', INV],
  // ab-1227 kit 2: on in the build, a "0" line turns them off
  LARP_CARD_WAIT_BOUNDED: ['gpu loss message', 'performance', 'a lost gpu ends the game with a message, no hang', INV],
  LARP_BARRIER_HOLD: ['freed texture crash fix', 'performance', 'fixes a crash when a texture is freed too early', INV],
  LARP_FINALS_FAST: ['cheaper memory upkeep', 'performance', 'cheaper per-frame memory bookkeeping', INV],
  LARP_RT_COUNTS_VRAM: ['rt counters on the card', 'performance', 'ray tracing counters live in video memory', INV],
  LARP_COMMIT_GUARD_RESUME: ['pipeline cache comes back', 'performance', 'caching resumes after a low memory moment', INV],
  LARP_SL_PICTURE_EXTENT: ['frame gen skips black bars', 'frames', 'frame gen ignores black bars', INV],
  LARP_INDIRECT_SPLIT4: ['indirect light tiles fix', 'picture', 'fixes stale lighting tiles above 1440p render', INV],
  LARP_COMPACT_EXPORTS: ['mirror makeup fix', 'picture', 'fixes dark glossy faces in mirrors. rebuilds the shader cache', INV],
  LARP_BOUNDED_SCALAR_READS: ['makeup blur fix', 'picture', 'fixes makeup blur. needs the local hash list', INV],
  LARP_ROUNDED_POINT_SAMPLES: ['soft shadow squares fix', 'picture', 'fixes dark squares in sun shadows. needs the hash list', INV],
  LARP_IDLE_LDS_LOCAL: ['water glitch fix', 'picture', 'fixes water culling glitches. needs the hash list', INV],
  LARP_STACKS_SAFE: ['safe crash dumper', 'diagnostics', 'the crash dumper cannot crash itself', INV],
  LARP_DS_FULL_PRESS: ['full trigger at 95%', 'input', 'dualsense triggers read full at 95% press', INV],
  LARP_MENU_TAB_SOLID: ['solid f10 tab', 'game', 'the selected f10 tab is painted solid', INV],
  LARP_F10_STICK_RELEASE: ['f10 stick fix', 'input', 'closing f10 with a stick held keeps your input', INV],
  LARP_MENU_KEEP_SCROLL: ['steady f10 list', 'game', 'the f10 list stops jumping when you move up', INV],
  LARP_CAP_LIVE: ['live fps cap', 'frames', 'an fps cap changed in f10 applies at once', INV],
  LARP_FOLDER_UNQUOTE: ['quoted folders work', 'diagnostics', 'folder settings with quotes work', INV],
  LARP_ZIPLOGS_CONTROLS: ['controls in log zip', 'diagnostics', 'f6 log zip includes the controls file', INV],
  LARP_AGILITY_SCAN: ['d3d12 start fix', 'performance', 'fixes d3d12 refusing to start', INV],
  LARP_LOG_WARN: ['log setting warning', 'diagnostics', 'warns about a bad log setting', INV],
  LARP_DSTORAGE_WORKERS_CHECK: ['directstorage hang fix', 'performance', 'no hang when directstorage workers fail', INV],
  LARP_MAP_DRAG_WIDE: ['map drag fix', 'input', 'fixes a map drag overflow', INV],
  LARP_RAM_GUARD: ['pause shaders on low ram', 'performance', 'shader builds pause under 2 gb free ram', INV],
  LARP_DSTORAGE_NORMAL: ['normal streaming priority', 'performance', 'texture streaming at normal priority', INV],
  LARP_SYSTEM_SHADER_CACHE: ['keep the windows shader copy', 'performance', 'off: windows keeps no second copy. same fps', B],
  LARP_ALIAS_OVERLAP_LIMIT: ['water edge outline fix', 'picture', 'fixes coloured outlines at water edges', INV],
  LARP_WARM_MANIFEST: ['faster warm starts', 'performance', 'warm starts skip pipelines already built', INV],
  LARP_RESOURCE_DESC1: ['resource info read fix', 'performance', 'fixes a too-long read in resource info', INV],
  LARP_HIDE_PIPELINE_BANNER: ['hide the shader banner', 'game', 'hides the pipeline compile banner. off by default', B],
  LARP_BY_HASH_DIR: ['shader fix lists', 'diagnostics', 'folder with the local fix lists for three shader fixes', { kind: 'text' }],
  // ab-1228 kit 3: on in the build, a "0" line turns them off
  LARP_BVH_GUARD: ['rt setup guard', 'performance', 'ray tracing setup cannot call a missing function', INV],
  LARP_RT_DECODE_BOUNDS: ['rt decode bounds', 'performance', 'ray tracing index decode stays in its buffer', INV],
  LARP_ALIAS_REVALIDATE: ['stale texture view fix', 'picture', 'rebuilds stale texture view plans', INV],
  LARP_HEAP_RETRY: ['memory comes back', 'performance', 'after a low memory moment, heaps return a second later', INV],
  LARP_CRASH_PAGE_SAFE: ['amd step page guard', 'performance', 'the amd instruction handler cannot read past a page', INV],
  LARP_MIPS_UNLOCKED_READ: ['unlocked texture reads', 'performance', 'texture reads skip a global lock while copying', INV],
  LARP_SUBRENDER_TLS_CACHE: ['per-thread draw cache', 'performance', 'a lock-free cache on each recording thread', INV],
  LARP_FILL_BATCH: ['fewer locks per list', 'performance', 'fewer locks when a command list closes', INV],
  LARP_WARM_MANIFEST_INPUTS: ['warm start keeps input changes', 'performance', 'warm starts survive input setting changes', INV],
  LARP_THICK_SLABS: ['volume texture layout', 'picture', 'correct layout for clouds and fog volumes', INV],
  LARP_INT16_INLINE_F32: ['shader fix: 16-bit constants', 'frames', 'translator fix. rebuilds the shader cache once', INV],
  LARP_READFIRSTLANE_ONE_SELECT: ['shader fix: empty lanes', 'frames', 'translator fix. rebuilds the shader cache once', INV],
  LARP_LANE_UNIFORM_IMPLICIT: ['shader fix: lane analysis', 'frames', 'translator fix. rebuilds the shader cache once', INV],
  LARP_DPP_ROW_MASK_CONSOLE: ['shader fix: row mask', 'frames', 'translator fix. rebuilds the shader cache once', INV],
  LARP_DECODE_FIXES: ['shader fix: decode', 'frames', 'translator fix. rebuilds the shader cache once', INV],
  LARP_INLINE_F64_BITS: ['shader fix: 64-bit constants', 'frames', 'translator fix. rebuilds the shader cache once', INV],
  LARP_PAIRS_FIXES: ['shader fix: lane pairs', 'frames', 'translator fix. rebuilds the shader cache once', INV],
  LARP_LANE_PAIRS_NVIDIA: ['tiled shadow fix', 'picture', 'fixes tiled shadows on nvidia. needs the hash list', INV],
  LARP_WIDEN_BARRIER_REFUSE: ['gpu hang guard', 'frames', 'avoids a gpu hang pattern around barriers', INV],
  LARP_OPT_CANON_CMP: ['merged comparisons', 'frames', 'the optimizer merges equal comparisons', INV],
  LARP_SAVE_COPY_SPACE: ['save space check', 'game', 'saves check free space first', INV],
  LARP_SAVE_BLOB_SIZE: ['save size check', 'game', 'refuses absurd save sizes', INV],
  LARP_STORAGE_USAGE_ERR: ['honest storage errors', 'game', 'storage query fails honestly', INV],
  LARP_STORAGE_PROMPT_WRITABLE: ['real free space', 'game', 'storage grant matches real free disk', INV],
  LARP_MANIFEST_SIZE_SAT: ['quota fix', 'game', 'no tiny quota from a huge number', INV],
  LARP_XMEM_MAP_OVERFLOW: ['memory map guard', 'performance', 'crash hardening for memory maps', INV],
  LARP_DSTORAGE_READ_RANGE: ['bad read guard', 'performance', 'a bad streaming read fails fast', INV],
  LARP_DSTORAGE_STAGING_CLAMP: ['staging size clamp', 'performance', 'a bad staging size setting clamps', INV],
  LARP_BUFFER_EXTENT: ['buffer size guard', 'performance', 'overflowing buffer sizes refused', INV],
  LARP_IMAGE_TMP_UNIQUE: ['safe game image cache', 'game', 'two launches cannot corrupt the cached image', INV],
  LARP_MOUSE_PACKET_ATOMIC: ['smoother diagonal mouse', 'input', 'diagonal mouse moves stay in one frame', INV],
  LARP_PS_SLOT_KEEP: ['dualsense keeps its slot', 'input', 'keeps the slot and rumble when another pad drops', INV],
  LARP_XG_TILING_NULL: ['tiling query guard', 'performance', 'crash hardening for a tiling query', INV],
  // kit 7b: on in the build, a "0" line turns them off
  LARP_MENU: ['f10 overlay', 'game', 'the old in-game menu on f10. off: the causeway tab in the game settings is the menu', B],
  LARP_SETTINGS_REREAD: ['keep game screen changes', 'game', 'settings changed in the game screen are not overwritten', INV],
  LARP_VISE: ['plugin host (vise)', 'game', 'loads vise from bin\\vise when its files are there', INV],
  LARP_NS_XML: ['causeway settings tab', 'game', 'a causeway tab in the game settings screen', INV],
  LARP_DS_HID_RETRY: ['dualsense resend', 'input', 'resends a missed rumble stop or trigger release', INV],
  LARP_DS_PLAYER_LED: ['dualsense player light', 'input', 'lights the centre player light while connected', INV],

  // kits 4 to 7b: on in the build, a "0" line turns them off (the last six take a value)
  LARP_DSTORAGE_PANIC_GUARD: ['streaming hang guard', 'performance', 'a failed streaming request no longer hangs its worker', INV],
  LARP_ALIAS_PAGES_MAX: ['bigger texture alias pool', 'performance', 'bigger reserved alias pool, address space only', INV],
  LARP_CONSOLE_SAFE: ['console write guard', 'diagnostics', 'a console write failure cannot end the game', INV],
  LARP_SCRATCH_MIDDLE: ['less scratch memory', 'performance', 'command lists hold less scratch memory', INV],
  LARP_RESIDENT_ASK: ['faster memory zeroing', 'performance', 'faster memory zeroing emulation on intel', INV],
  LARP_CUBE_LEAST_LEVEL: ['shader fix: cube levels', 'frames', 'translator correctness fix', INV],
  LARP_ISA_BITWISE_MODS: ['shader fix: bitwise mods', 'frames', 'translator correctness fix', INV],
  LARP_CVT_RPI_EXACT: ['shader fix: exact rounding', 'frames', 'translator correctness fix', INV],
  LARP_GET_LOD_COORDS: ['shader fix: lod coords', 'frames', 'translator correctness fix', INV],
  LARP_SCALAR_ADD_SCC: ['shader fix: scalar add', 'frames', 'translator correctness fix', INV],
  LARP_IMAGE_G16_ADDR: ['shader fix: image address', 'frames', 'translator correctness fix', INV],
  LARP_DS_WRAP_DATA: ['shader fix: wrapped data', 'frames', 'translator correctness fix', INV],
  LARP_TYPED_HEAP_ATOMICS: ['shader fix: typed atomics', 'frames', 'translator correctness fix', INV],
  LARP_INT_MEDIAN_BOUNDS: ['shader fix: median bounds', 'frames', 'translator correctness fix', INV],
  LARP_RAY_TMIN_CLAMP: ['ray query min clamp', 'performance', 'ray tracing query fix', INV],
  LARP_RAY_EXTENT_BITS: ['ray query extent bits', 'performance', 'ray tracing query fix', INV],
  LARP_F16_RNE_FAST: ['cheaper half-float convert', 'frames', 'cheaper half-float conversion', INV],
  LARP_FENCE_NO_INIT: ['fence waits keep gpu asleep', 'performance', 'cpu fence waits do not start the gpu device early', INV],
  LARP_TEX_BLOCK_STREAMING: ['bigger texture heaps', 'performance', 'bigger texture streaming heaps on 16 gb cards', INV],
  LARP_UPLOAD_ARENA_SHARED: ['shared upload buffers', 'performance', 'texture upload buffers shared and made ahead', INV],
  LARP_PRELOAD_NO_DEPTH: ['keep shadow pipelines loaded', 'performance', 'shadow pipelines stay loaded from startup', INV],
  LARP_ALIAS_FLOAT_SPLIT: ['shoreline fringe fix', 'picture', 'fixes the blue fringe on shorelines', INV],
  LARP_MIPS_READ_POOL: ['reuse texture read buffers', 'performance', 'reuses texture read buffers', INV],
  LARP_TEXTURE_ALLOC_INFO_CACHE: ['texture size cache', 'performance', 'caches texture size answers from the driver', INV],
  LARP_ASYNC_RESIDENT: ['async texture residency', 'performance', 'new textures made resident off the frame. riskiest here', INV],
  LARP_GPU_DETILE: ['gpu texture detiling', 'picture', 'big compressed textures detiled on the gpu', INV],
  LARP_ICACHE_FLUSH: ['cpu cache flush after patch', 'performance', 'flushes the cpu instruction cache after patching code', INV],
  LARP_CRASH_STDERR_SAFE: ['crash report always logged', 'diagnostics', 'the crash report always reaches the crash log', INV],
  LARP_CRASH_REGS: ['crash log registers', 'diagnostics', 'crash log shows bytes and memory near registers', INV],
  LARP_SETTINGS_BOM: ['settings with bom read', 'game', 'settings files saved with a bom read correctly', INV],
  LARP_WHEEL_KEYS_LB: ['tab and q weapon wheel', 'input', 'kb/m: tab + q switches the weapon wheel in a car', INV],
  LARP_LEAN_GAMEPLAY_CAM: ['lean keys in gameplay cam', 'input', 'kb/m: lean keys only in the gameplay camera', INV],
  LARP_PROMPTS_PAD: ['pad prompts mean xbox', 'input', 'pad prompts means stock xbox prompts', INV],
  LARP_ACHIEVEMENTS: ['offline achievements', 'game', 'offline achievement progress kept in achievements.txt', INV],
  LARP_ZIPLOGS_DECODE: ['f6 zip has all logs', 'diagnostics', 'the f6 zip includes all logs and the build info', INV],
  LARP_VEHICLE_LOG_INFO: ['vehicle changes logged', 'diagnostics', 'vehicle seat and camera changes logged at info', INV],
  LARP_LIT_TILES: ['lighting reaches right edge', 'picture', 'native or dlaa at 5120x1440 keeps render width at 4096', INV],
  LARP_DSTORAGE_LEN_ONCE: ['ask file length once', 'performance', 'streaming asks a file\'s length once, not every read', INV],
  LARP_UPLOAD_EPOCH: ['upload byte count fix', 'performance', 'texture upload byte count stays right across a release', INV],
  LARP_PANIC_RECOVER: ['shader panic recovery', 'performance', 'a crash in shader or pipeline making fails one shader', INV],
  LARP_BLAS_BUFFERS_ONCE: ['fewer ray array refcounts', 'performance', 'fewer refcount calls building ray tracing arrays', INV],
  LARP_DOT4_I8: ['int8 dot shaders', 'frames', 'translates two int8 dot instructions', INV],
  LARP_WARM_MANIFEST_ALIAS: ['warm start keeps alias flip', 'performance', 'flipping the alias share switch keeps the warm manifest', INV],
  LARP_DIRECT_BITCODE: ['faster shader writer', 'frames', 'faster shader writer, identical output', INV],
  LARP_FMA_SPLIT: ['shadow block fix', 'picture', 'fixes hard 16x16 shadow blocks on nvidia', INV],
  LARP_D3D_BG_IDLE: ['driver compile at idle', 'performance', 'the driver\'s background shader threads run at idle priority', INV],
  LARP_PERMLANE_LANES: ['shader fix: permlane', 'frames', 'translator fix for v_permlane', INV],
  LARP_MENU_FAST_PAINT: ['faster f10 menu', 'game', 'the f10 menu paints faster', INV],
  LARP_COMPARE_COALESCE: ['fewer compare dispatches', 'performance', 'fewer gpu compare dispatches for split buffer writes', INV],
  LARP_LOOP_EXIT: ['shader loops exit cleanly', 'frames', 'shader loops exit at their limit on every card', INV],
  LARP_JOIN_EDGES: ['drop empty shader blocks', 'frames', 'drops empty blocks from translated shaders', INV],
  LARP_VODKA_SHADERS: ['read vodka shaders', 'frames', 'reads vodka replacement shader files if any are there', INV],
  LARP_NARROW_INDIRECT: ['narrower indirect barriers', 'frames', 'indirect draw barriers stop widening to all compute work', INV],
  LARP_CARDED_FIRST: ['copy before publish fix', 'performance', 'crash and race fix, copy listed before published', INV],
  LARP_SPARSE_UNMAP_ORDER: ['streamed geometry unmap fix', 'performance', 'race fix for streamed geometry unmaps', INV],
  LARP_BARRIER_RANGE: ['barrier range fix', 'performance', 'barrier subresource range fix, no wrap', INV],
  LARP_RECT_PIECE_LIVE: ['rectangle vertex fix', 'picture', 'rectangle verts read from a reused stream block fixed', INV],
  LARP_ROOT_CBV_ZEROS: ['unset constants read zero', 'performance', 'unset root constant views read zeros, not stale data', INV],
  LARP_VIEW_CUT: ['cut vertex and index views', 'performance', 'views cut to real size, empty index view drops the draw', INV],
  LARP_RECORD_PRIORITY: ['recording threads top priority', 'performance', 'list recording threads at top priority', INV],
  LARP_TARGETED_BARRIERS: ['buffer scoped barriers', 'frames', 'copy waits and uav barriers scoped to their buffers', INV],
  LARP_WINDOW_CLEAR_OF_TAKEN: ['memory windows avoid gpu buffers', 'performance', 'memory windows clamped clear of gpu-owned buffers', INV],
  LARP_FAST_FP: ['fast math shaders', 'frames', 'vodka fast-math flags on shaders', INV],
  LARP_FEED_OUTSIDE_FAST: ['fast heap feed outside cards', 'performance', 'heap feed fast path for writes outside card ranges', INV],
  LARP_PIPELINE_WAIT_MS: ['pipeline wait budget', 'performance', 'how long a frame waits for pipelines. 0 turns the default off', num('ms', { unset: '8' })],
  LARP_DSTORAGE_STAGING_MB: ['streaming staging size', 'performance', 'size of the streaming staging buffer. 0 turns the default off', num('MB', { unset: '48' })],
  LARP_XMA_HOLD_MS: ['audio decode hold', 'audio', 'how long audio decode holds. 0 turns the default off', num('ms', { unset: '120' })],
  LARP_HITCH_MS: ['long frame log limit', 'diagnostics', 'logs what a long frame spent its time on. 0 = off', num('ms', { unset: '65' })],
  LARP_CRASH_DUMP: ['crash dump size', 'diagnostics', 'small by default. full = full dump. 0 = none', { kind: 'text', unset: 'small' }],
  LARP_HEAP: ['memory allocator', 'performance', 'mimalloc by default. system = the os heap', { kind: 'text', unset: 'mimalloc' }],
  LARP_FRAME_GENERATION: ['smoother motion', 'frames', 'frame generation: 2x, 3x or 4x the frames', pick(is('2x', '2'), is('3x', '3'), is('4x', '4'), unset('in game'))],
  LARP_FRAME_GENERATOR: ['frame generation', 'frames', 'streamline is the newer path', pick(is('streamline', 'streamline'), unset('ngx'))],
  LARP_STREAMLINE_DIR: ['streamline folder', 'frames', 'where the streamline files are', PATH],
  LARP_SHADER_REPLACE: ['shader set', 'frames', 'which rewritten shaders load. a change recompiles them on the first run', { kind: 'variants' }],
  LARP_DLSS_PATH: ['dlss folder', 'frames', 'where the dlss files are', PATH],
  LARP_FSR_PATH: ['fsr folder', 'frames', 'where the fsr files are', PATH],

  // input and controller
  LARP_KEYBOARD: ['mouse and keyboard', 'input', 'wasd and mouse look. f2 frees the pointer', B],
  LARP_PROMPTS: ['button prompts', 'input', 'live follows the device used last. auto picks once at start', pick(is('live', 'live'), is('auto', 'auto'), is('playstation', 'playstation'), is('xbox', 'xbox'))],
  LARP_DS_TRIGGERS: ['dualsense triggers', 'input', "the game's adaptive trigger effects", B],
  LARP_DS_TRIGGER_STRENGTH: ['trigger strength', 'input', '100 = as the game asks', num('%', { min: 10, max: 100, step: 5, slider: true, unset: '100' })],
  LARP_DS_HAPTICS: ['dualsense haptics', 'input', 'audio haptics on the actuators', B],
  LARP_DS_TOUCHPAD: ['dualsense touchpad', 'input', 'map = pan and pinch on the map. swipes = also the d-pad. split = also menu', pick(unset('click opens the map'), is('off', '0'), is('map', 'map'), is('map and swipes', 'on'), is('split', 'split'))],
  LARP_DS_TRIGGER_RUMBLE: ['trigger rumble', 'input', 'wall = a firm trigger wall instead of vibration. also an f10 row', pick(unset('vibration'), is('wall', 'wall'))],
  LARP_RUMBLE: ['pad motors', 'input', 'also an f10 row', pick(unset('on'), is('off', 'off'))],
  LARP_DS_PLAYER_INDEX: ['dualsense player lights', 'input', 'the player leds show the slot', INV],
  LARP_PAD_HIDES_CURSOR: ['pad hides the cursor', 'input', 'moving the mouse shows it again', B],
  LARP_PAD_DEADZONE: ['pad dead zone', 'input', 'sticks and triggers. 1 = the xinput default, or 0 to 0.9', num('', { min: 0, max: 1, step: 0.05 })],
  LARP_PAD_WAKE: ['resting pad stays quiet', 'input', 'a resting pad no longer steals control from keyboard and mouse', B],
  LARP_KBM_RETURN: ['keyboard takes control back', 'input', '1.5 s after the pad goes idle', B],
  LARP_IGNORE_PADS: ['hide pads from the game', 'input', 'physical pads are hidden from the game', B],
  // mouse and keyboard play (ab-1219). the two multipliers show 1 while their line is off: a multiplier's neutral value
  LARP_NATIVE_ACTIONS: ["the game's own pc actions", 'input', 'wheel = weapons, h headlights, g throw, x shoulder swap, ctrl dive', B],
  LARP_KEYBOARD_DRIVING: ['keyboard driving', 'input', 'wasd pedals and steering, space handbrake, g q h horn, radio, lights', B],
  LARP_FLIGHT_KEYS: ['keyboard flight controls', 'input', 'in the pilot seat', B],
  LARP_FLIGHT_MOUSE: ['mouse flies aircraft', 'input', 'the mouse pitches and rolls planes and helis', B],
  LARP_WALK_KEY: ['walk key', 'input', 'hold to walk. a key like l, or mouse4', { kind: 'text' }],
  LARP_ADS_SENS: ['aim sensitivity', 'input', 'mouse look multiplier while aiming on foot. 0.1 to 2', num('x', { min: 0.1, max: 2, step: 0.05, unset: '1' })],
  LARP_MOUSE_SENS_VEHICLE: ['mouse sensitivity in cars', 'input', 'mouse look multiplier in cars. 0.05 to 10', num('x', { min: 0.05, max: 10, step: 0.05, unset: '1' })],
  LARP_MOUSE_SWIPE: ['fast mouse swipes', 'input', 'fast swipes are no longer dropped', B],
  LARP_LMB_MELEE: ['left click melee', 'input', 'left click melees when unarmed', B],
  LARP_STICK_DRAG: ['mouse moves the sticks in puzzles', 'input', 'hold r or mouse5 (right stick) or mouse4 (left stick) and move the mouse', B],
  LARP_MAP_MOUSE: ['map mouse', 'input', 'wheel = the wheel zooms the map and the mouse stays captured', pick(is('wheel', 'wheel'), unset('not set'))],
  LARP_FIRST_PERSON_KEY: ['first person key', 'input', 'the key that toggles first person. empty = f8. off disables it', { kind: 'text', unset: 'F8' }],

  // audio
  LARP_AUDIO_BUFFER_MS: ['audio buffer', 'audio', 'sound decoded ahead. more rides heavy scenes without crackle', num('ms', { step: 10 })],
  LARP_AUDIO_LOCK: ['keep audio memory loaded', 'audio', 'against crackle in long sessions', B],
  LARP_AUDIO_GAIN: ['game volume', 'audio', 'a multiplier. 1 = as the game mixes it', num('x', { step: 0.05, unset: '1' })],
  LARP_AUDIO_REVERB: ['reverb', 'audio', "the game's reverb", INV],

  // game and world
  LARP_WEATHER_FIX: ['weather and seasons', 'game', 'weather moves again', B],
  LARP_RAIN_FIX: ['rain', 'game', 'rainy weather really rains', B],
  LARP_WEATHER_ROWS: ['weather rows in the f10 menu', 'game', 'set or cycle the weather. test on a spare save first', B],
  LARP_KEEP_AWAKE: ['keep the pc awake', 'game', 'the pc and screen never sleep while the game runs', B],
  LARP_PHOTO: ['photo mode', 'game', 'saves pngs to pictures\\larp photos', INV],
  LARP_EXIT_GAME: ['exit game in the pause menu', 'game', 'adds the entry to the pause menu', B],
  LARP_OWNED: ['add-ons you own', 'game', 'store ids with commas between. the log names the ones asked for', { kind: 'text', unset: 'none' }],
  // experimental multiplayer (Causeway docs/multiplayer.md): off = as always
  LARP_NATIVE_MODS: ['experimental multiplayer', 'game', 'sixm underneath, run by causeway: invites here and on the causeway tab', B],
  LARP_COOP: ['co-op with a friend', 'game', 'host, paste a friend\'s invite code, or rejoin. other builds: update first', { kind: 'text', unset: 'off' }],
  LARP_COOP_NAME: ['your name in co-op', 'game', 'what friends see. 3 to 16 letters or digits. empty: a Player number', { kind: 'text', unset: 'random' }],
  LARP_SIXM_UI: ['sixm as it comes', 'game', 'its own server browser, console, keys and updates. off: causeway runs it', B],
  LARP_NS_MULTIPLAYER: ['multiplayer in game settings', 'game', 'multiplayer rows on the game settings screen (causeway tab, native-settings)', B],
  LARP_MODS: ['mods folder', 'game', 'where native mods are. empty = mods beside larp.exe', PATH],

  // diagnostics and folders
  LARP_LOG: ['log detail', 'diagnostics', 'what goes into play.log', { kind: 'text' }],
  LARP_CARD_WAIT_WATCH: ['log long card waits', 'diagnostics', 'logging only', B],
  LARP_MEM_ACCOUNT: ['log the video memory account', 'diagnostics', 'while over the memory target', B],
  LARP_STALL_S: ['stall report after', 'diagnostics', 'a report when the game hangs this long', num('s', { min: 1, step: 1 })],
  LARP_LONG_FRAME_MS: ['long frame log', 'diagnostics', 'a line for each frame longer than this. 0 = off', num('ms', { step: 50 })],
  LARP_CACHE_DIR: ['shader cache folder', 'diagnostics', 'where the shader and pipeline cache is', PATH],
  LARP_DATA_DIR: ['saves and settings folder', 'diagnostics', 'where saves and settings are', PATH],
}

/* ---------------------------------------------------------------------------
 * values
 * ------------------------------------------------------------------------ */

/** a script value without its quotes */
export function unq(val: string): string {
  const m = /^"(.*)"$/.exec(val)
  return m ? m[1] : val
}

/** a script value from typed text. Quotes, backticks and $ are dropped: inside a PowerShell
 * double-quoted string they would end the string or expand. */
export function quote(text: string): string {
  return '"' + text.replace(/["`$]/g, '').trim() + '"'
}

/** what a value looks like in the ui: quotes dropped, Join-Path $bin 'x' as bin\x */
export function showVal(val: string): string {
  const j = /^Join-Path\s+\$(\w+)\s+'([^']*)'$/.exec(val)
  if (j) return `${j[1]}\\${j[2]}`
  return unq(val)
}

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase()

/* ---------------------------------------------------------------------------
 * which feature a switch is
 * ------------------------------------------------------------------------ */

function abOf(text: string): number | null {
  const m = /^\s*ab-(\d+)\b/i.exec(text)
  return m ? Number(m[1]) : null
}

/** the ab-NNNN a switch came with: the tag of its own comment, else of the header it sits under */
export function abTag(s: Pick<SwitchView, 'note' | 'section' | 'lines'>): number | null {
  for (const text of [s.note, ...s.lines.map(l => l.note)]) {
    const n = abOf(text)
    if (n !== null) return n
  }
  return abOf(s.section ?? '')
}

function shortName(name: string): string {
  return name.replace(/^LARP_/, '').toLowerCase().replace(/_/g, ' ')
}

/** a switch that is not in the table: read what its line and comment safely say */
function derive(s: SwitchView): Control {
  const vals = s.lines.map(l => unq(l.val))
  if (vals.every(v => v === '1')) return B
  if (
    s.lines.length === 1 &&
    s.lines[0].off &&
    vals[0] === '0' &&
    /on by default|\b0\s*(=|turns|switches)[^.;]*\b(off|old)\b/i.test(s.note)
  ) {
    return INV
  }
  return { kind: 'raw' }
}

export function featureOf(s: SwitchView): Feature {
  const meta = META[s.name]
  const tag = abTag(s)
  const isNew = !meta || (tag !== null && tag >= NEW_FROM)
  const home: GroupId = meta ? meta[1] : 'new'
  return {
    name: s.name,
    label: meta ? meta[0] : shortName(s.name),
    hint: meta ? meta[2] : s.note || 'new in the script. no description yet',
    home,
    group: isNew ? 'new' : home,
    isNew,
    known: !!meta,
    control: meta ? meta[3] : derive(s),
  }
}

/* ---------------------------------------------------------------------------
 * on/off features
 * ------------------------------------------------------------------------ */

/** is the FEATURE on (not the line) */
export function boolOn(c: Extract<Control, { kind: 'bool' }>, v: SwitchValue): boolean {
  const lineSaysOff = v.on && unq(v.val) === '0'
  return c.inverted ? !lineSaysOff : v.on && !lineSaysOff
}

/** the line state that turns the FEATURE on or off */
export function boolOp(name: string, c: Extract<Control, { kind: 'bool' }>, want: boolean): Op {
  if (c.inverted) return want ? { name, on: false } : { name, on: true, val: '"0"' }
  if (want) return { name, on: true, val: '"1"' }
  return c.zeroOff ? { name, on: true, val: '"0"' } : { name, on: false }
}

/* ---------------------------------------------------------------------------
 * enumerations
 * ------------------------------------------------------------------------ */

function matches(ch: Choice, v: SwitchValue): boolean {
  if (!ch.on) return !v.on
  if (!v.on) return false
  return ch.raw !== undefined ? same(ch.raw, v.val) : same(ch.val ?? '', unq(v.val))
}

/** the picks of an enum or variants switch. The state the switch is in is always one of them:
 * a value the table does not name (a profile, a newer script) is added as its own pick. */
export function choicesOf(s: SwitchView, c: Control): Choice[] {
  let out: Choice[] = []
  if (c.kind === 'enum') {
    out = [...c.choices]
  } else if (c.kind === 'variants') {
    for (const l of s.lines) {
      if (!out.some(o => same(o.raw!, l.val))) out.push({ label: showVal(l.val), on: true, raw: l.val })
    }
    out.push({ label: 'off', on: false })
  }
  for (const v of [s.def, s.eff]) {
    if (!out.some(ch => matches(ch, v))) {
      out.push(v.on ? { label: showVal(v.val), on: true, raw: v.val } : { label: 'not set', on: false })
    }
  }
  return out
}

export function choiceIndex(choices: Choice[], v: SwitchValue): number {
  return choices.findIndex(ch => matches(ch, v))
}

export function choiceOp(name: string, ch: Choice): Op {
  if (!ch.on) return { name, on: false }
  return { name, on: true, val: ch.raw ?? quote(ch.val ?? '') }
}

/* ---------------------------------------------------------------------------
 * numbers and text
 * ------------------------------------------------------------------------ */

/** the op for a typed number; null when it is no usable number (the field is put back) */
export function numberOp(name: string, c: Extract<Control, { kind: 'number' }>, text: string): Op | null {
  const t = text.trim().replace(',', '.')
  if (!t) return c.unset !== undefined ? { name, on: false } : null
  if (!/^\d+(\.\d+)?$/.test(t)) return null
  let n = Number(t)
  if (!Number.isFinite(n)) return null
  if (c.min !== undefined) n = Math.max(c.min, n)
  if (c.max !== undefined) n = Math.min(c.max, n)
  return { name, on: true, val: `"${n}"` }
}

/** the number a field or slider shows: the line's value, else what the game uses unset */
export function numberShown(c: Extract<Control, { kind: 'number' }>, v: SwitchValue): string {
  return v.on ? unq(v.val) : (c.unset ?? '')
}

export function textOp(name: string, c: Extract<Control, { kind: 'text' }>, text: string): Op | null {
  const val = quote(text)
  if (val === '""') return c.unset !== undefined ? { name, on: false } : null
  return { name, on: true, val }
}

/** a friend's invite code as typed into the join field: trimmed, at most 200 characters, no spaces
 * or quotes (nor ` and $, which a PowerShell string would read). null when it is not usable;
 * "host" is the host mode, not a code. */
export function coopCode(text: string): string | null {
  const t = text.trim()
  if (!t || t.length > 200 || /[\s"'`$]/.test(t) || t.toLowerCase() === 'host') return null
  return t
}

/** a co-op name as typed: trimmed, 3 to 16 letters, digits, spaces, _ or -, starting and ending
 * with a letter or digit (the check multiplayer.ps1 makes). null when it is not usable */
export function coopName(text: string): string | null {
  const t = text.trim()
  return /^[A-Za-z0-9][A-Za-z0-9 _-]{1,14}[A-Za-z0-9]$/.test(t) ? t : null
}

/** the co-op mode the LARP_COOP value stands for: unset is play alone */
export function coopMode(v: SwitchValue): 'alone' | 'host' | 'join' {
  if (!v.on) return 'alone'
  const t = unq(v.val).trim()
  if (!t) return 'alone'
  return t.toLowerCase() === 'host' ? 'host' : 'join'
}

/* ---------------------------------------------------------------------------
 * words
 * ------------------------------------------------------------------------ */

/** a state in the feature's own words, for "daily: ..." */
export function stateText(s: SwitchView, f: Feature, v: SwitchValue): string {
  const c = f.control
  switch (c.kind) {
    case 'bool':
      return boolOn(c, v) ? 'on' : 'off'
    case 'enum':
    case 'variants': {
      const all = choicesOf(s, c)
      return all[choiceIndex(all, v)]?.label ?? (v.on ? showVal(v.val) : 'not set')
    }
    case 'number':
      return v.on ? `${unq(v.val)} ${c.unit}` : c.unset !== undefined ? `${c.unset} ${c.unit}` : 'not set'
    case 'text':
      return v.on ? unq(v.val) : (c.unset ?? 'not set')
    default:
      return v.on ? showVal(v.val) : 'off'
  }
}

/** what the script line does, small under the row: `LARP_PHOTO = 0` or `LARP_PHOTO not set` */
export function lineText(name: string, v: SwitchValue): string {
  return v.on ? `${name} = ${showVal(v.val)}` : `${name} not set`
}

/* ---------------------------------------------------------------------------
 * shader sets
 * ------------------------------------------------------------------------ */

export const SHADER_SWITCH = 'LARP_SHADER_REPLACE'

export interface ShaderOpt {
  /** the script value */
  val: string
  /** its folder under play\shader-packs ("" for the default set in bin) */
  dir: string
  label: string
  easyLabel: string
  /** a known problem ("" if none) */
  warn: string
  experimental: boolean
  tip: string
  /** offered in easy mode */
  easy: boolean
  /** the set the launch uses now */
  current: boolean
}

/** the folder a shader-packs value points at, "" for anything else */
export function packDir(val: string): string {
  const m = /shader-packs[\\/]+([^'"\\/]+)[\\/]*['"]?\s*$/i.exec(val)
  return m ? m[1] : ''
}

function describePack(val: string, about: string): Omit<ShaderOpt, 'current'> {
  const dir = packDir(val)
  const d = dir.toLowerCase()
  const base = { val, dir, warn: '', experimental: false, easy: false }
  if (!dir) {
    return { ...base, label: 'default', easyLabel: 'standard', tip: 'the tested everyday shaders', easy: true }
  }
  if (d === 'safe-guess') {
    return { ...base, label: 'safe guess', easyLabel: 'other: safe guess', warn: 'broken in game', tip: about || 'white skin and smeared terrain in game. default + the low-risk rewritten shaders' }
  }
  if (d === 'forks' || d === 'forks-oceanfix') {
    const label = d === 'forks' ? 'forks' : 'oceanfix'
    return { ...base, label, easyLabel: `other: ${label}`, warn: 'broken indoors', tip: 'the whole fork pack. corrupts the picture indoors' }
  }
  if (d.startsWith('grp-')) {
    const group = d.slice(4).replace(/[-_]+/g, ' ')
    return {
      ...base,
      label: `experimental: ${group}`,
      easyLabel: `test: ${group}`,
      warn: d === 'grp-gi-lighting' ? 'likely broken' : '',
      experimental: true,
      tip: about || `default + the ${group} group of the fork pack`,
    }
  }
  // any other pack folder the rig adds (e.g. narrow-try): untested until the owner says otherwise
  const name = d.replace(/[-_]+/g, ' ')
  return { ...base, label: `experimental: ${name}`, easyLabel: `test: ${name}`, experimental: true, tip: about || 'a newer test pack, untested in game' }
}

/** every shader set that can be picked: one per distinct line of the script, then the test
 * folders the backend found (safe-guess, grp-*) that have no line, then the saved pick if it is
 * none of those. Order: default, safe guess, test groups, the rest. */
export function shaderOptions(s: SwitchView, packs: ShaderPack[]): ShaderOpt[] {
  const found: { val: string; about: string }[] = []
  const key = (val: string) => (packDir(val) || val).toLowerCase()
  const add = (val: string, about = '') => {
    const at = found.findIndex(f => key(f.val) === key(val))
    if (at < 0) found.push({ val, about })
    else if (about && !found[at].about) found[at].about = about
  }
  for (const l of s.lines) add(l.val)
  for (const p of packs) add(p.val, p.about)
  if (s.eff.on) add(s.eff.val)
  const rank = (o: Omit<ShaderOpt, 'current'>) => {
    const d = o.dir.toLowerCase()
    return !d ? 0 : o.experimental && !o.warn ? 1 : o.experimental ? 2 : 3
  }
  return found
    .map(f => describePack(f.val, f.about))
    .map((o, i) => ({ o, i }))
    .sort((a, b) => rank(a.o) - rank(b.o) || a.i - b.i)
    .map(({ o }) => ({ ...o, current: s.eff.on && key(o.val) === key(s.eff.val) }))
}

/** what easy mode lists: standard, and the saved pick whatever it is */
export function easyShaderOptions(all: ShaderOpt[]): ShaderOpt[] {
  return all.filter(o => o.easy || o.current)
}
